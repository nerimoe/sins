use std::collections::BTreeSet;
use std::ffi::{c_void, CStr};
use std::ptr;
use std::sync::{Mutex, Once};

use windows_sys::core::HRESULT;
use windows_sys::Win32::Foundation::{FreeLibrary, GetLastError, E_FAIL, HANDLE, HMODULE, S_OK};
use windows_sys::Win32::System::Diagnostics::Debug::{
    FlushInstructionCache, IMAGE_DIRECTORY_ENTRY_DELAY_IMPORT, IMAGE_DIRECTORY_ENTRY_IMPORT,
};
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleHandleA, GetModuleHandleExW, GetModuleHandleW, GetProcAddress,
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
};
use windows_sys::Win32::System::Memory::{VirtualProtect, PAGE_EXECUTE_READWRITE};
use windows_sys::Win32::System::ProcessStatus::K32EnumProcessModules;
use windows_sys::Win32::System::SystemServices::{
    IMAGE_DOS_HEADER, IMAGE_DOS_SIGNATURE, IMAGE_IMPORT_BY_NAME, IMAGE_IMPORT_DESCRIPTOR,
    IMAGE_NT_SIGNATURE,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;
use windows_sys::Win32::System::WindowsProgramming::IMAGE_DELAYLOAD_DESCRIPTOR;

use crate::iobuf::hr_from_win32;

/// The headers of modules of this process, which are as wide as its pointers.
#[cfg(target_pointer_width = "64")]
pub type NtHeaders = windows_sys::Win32::System::Diagnostics::Debug::IMAGE_NT_HEADERS64;
#[cfg(target_pointer_width = "32")]
pub type NtHeaders = windows_sys::Win32::System::Diagnostics::Debug::IMAGE_NT_HEADERS32;

/// Descriptor for a single IAT hook symbol.
#[derive(Clone, Copy)]
pub struct HookSymbol {
    pub name: &'static str,
    pub ordinal: u16,
    pub patch: *const c_void,
    pub link: Option<*mut *const c_void>,
}

unsafe impl Sync for HookSymbol {}
unsafe impl Send for HookSymbol {}

impl HookSymbol {
    pub const fn new(
        name: &'static str,
        patch: *const c_void,
        link: Option<*mut *const c_void>,
    ) -> Self {
        Self { name, ordinal: 0, patch, link }
    }

    pub const fn with_ordinal(
        name: &'static str,
        ordinal: u16,
        patch: *const c_void,
        link: Option<*mut *const c_void>,
    ) -> Self {
        Self { name, ordinal, patch, link }
    }
}

/// Held while memory of a module is changed. A page is made writable for that and then gets back
/// what it had: were two threads at one page, the first would take it from the second in the
/// middle of its write. DLLs are loaded on any thread, so that can be whenever.
///
/// Nothing of the loader is called with it held: who has the loader's own locks waits for it, in
/// [`dll_loaded`].
static CHANGING: Mutex<()> = Mutex::new(());

/// Makes `len` bytes at `target` writable while `write` runs. Only with [`CHANGING`] held.
unsafe fn while_writable(target: *mut u8, len: usize, write: impl FnOnce()) -> HRESULT {
    let mut old_protect: u32 = 0;
    if VirtualProtect(target.cast(), len, PAGE_EXECUTE_READWRITE, &mut old_protect) == 0 {
        return hr_from_win32(GetLastError());
    }
    write();
    FlushInstructionCache(GetCurrentProcess(), target.cast(), len);
    VirtualProtect(target.cast(), len, old_protect, &mut old_protect);
    S_OK
}

/// Safely patches read-only/executable memory in-process using `VirtualProtect`.
pub unsafe fn pe_patch(target: *mut u8, data: &[u8]) -> HRESULT {
    if target.is_null() || data.is_empty() {
        return E_FAIL;
    }
    let _changing = CHANGING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    while_writable(target, data.len(), || {
        ptr::copy_nonoverlapping(data.as_ptr(), target, data.len())
    })
}

/// Returns the base address and NT headers of `target`, or of the host EXE if null.
pub unsafe fn get_nt_headers(target: HMODULE) -> Option<(*const u8, *const NtHeaders)> {
    let hmod = if target.is_null() { GetModuleHandleW(ptr::null()) } else { target };
    if hmod.is_null() {
        return None;
    }

    let base = hmod as *const u8;
    let dos = &*(base as *const IMAGE_DOS_HEADER);
    if dos.e_magic != IMAGE_DOS_SIGNATURE {
        return None;
    }

    let nt = base.offset(dos.e_lfanew as isize) as *const NtHeaders;
    if (*nt).Signature != IMAGE_NT_SIGNATURE {
        return None;
    }

    Some((base, nt))
}

/// Where `module` has the function `name` in its import table.
///
/// # Safety
/// `module` is loaded, and stays so.
pub unsafe fn import_slot(module: HMODULE, name: &str) -> Option<*mut usize> {
    let (base, nt) = get_nt_headers(module)?;
    let dir = (*nt).OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_IMPORT as usize];
    let mut desc = base.add(dir.VirtualAddress as usize) as *const IMAGE_IMPORT_DESCRIPTOR;
    while (*desc).Name != 0 {
        let import = &*desc;
        desc = desc.add(1);
        let mut ilt = base.add(import.Anonymous.OriginalFirstThunk as usize) as *const usize;
        let mut iat = base.add(import.FirstThunk as usize) as *mut usize;
        while *ilt != 0 {
            if *ilt & (1 << (usize::BITS - 1)) == 0 {
                let by_name = base.add(*ilt) as *const IMAGE_IMPORT_BY_NAME;
                let found = CStr::from_ptr(ptr::addr_of!((*by_name).Name).cast());
                if found.to_bytes() == name.as_bytes() {
                    return Some(iat);
                }
            }
            (ilt, iat) = (ilt.add(1), iat.add(1));
        }
    }
    None
}

/// Every module loaded right now, except our own: the hooks rely on calling the real functions.
unsafe fn other_modules() -> Vec<HMODULE> {
    let process = GetCurrentProcess();
    let mut modules: Vec<HMODULE> = vec![ptr::null_mut(); 256];
    loop {
        let size = std::mem::size_of_val(&modules[..]) as u32;
        let mut needed = 0;
        if K32EnumProcessModules(process, modules.as_mut_ptr(), size, &mut needed) == 0 {
            // At least the host EXE, as that is what matters most.
            return vec![GetModuleHandleW(ptr::null())];
        }
        modules.resize(needed as usize / std::mem::size_of::<HMODULE>(), ptr::null_mut());
        if needed <= size {
            break;
        }
    }
    let mut own = ptr::null_mut();
    GetModuleHandleExW(
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        other_modules as *const u16,
        &mut own,
    );
    modules.retain(|m| *m != own);
    modules
}

/// A module that stays loaded while this exists, whoever else lets go of it meanwhile.
struct Held(HMODULE);

impl Held {
    /// None if there is no module at `module` any more.
    unsafe fn of(module: HMODULE) -> Option<Self> {
        let mut held = ptr::null_mut();
        let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS;
        (GetModuleHandleExW(flags, module as *const u16, &mut held) != 0).then_some(Self(held))
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        unsafe { FreeLibrary(self.0) };
    }
}

/// Every function that sins has put into import tables.
static OURS: Mutex<BTreeSet<usize>> = Mutex::new(BTreeSet::new());

/// Whether what an import table has for a function, `value`, was put there by somebody else:
/// it is neither the function that the DLL `import_name` has under that name (`entry` of the
/// table of names, in the module at `base`), nor one of sins. Such an entry is left to them. They
/// were there first, as the loader of BepInEx is in a game made with Unity, and they go on to the
/// function by their own import table, which has the hooks of sins: so both work. Taking the entry
/// from them would leave them out for good.
unsafe fn theirs(import_name: *const u8, base: *const u8, entry: usize, value: usize) -> bool {
    if OURS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).contains(&value) {
        return false;
    }
    let dll = GetModuleHandleA(import_name);
    if dll.is_null() {
        return false;
    }
    let is_ordinal = entry & (1 << (usize::BITS - 1)) != 0;
    let name = match is_ordinal {
        true => (entry & 0xFFFF) as *const u8,
        false => ptr::addr_of!((*(base.add(entry) as *const IMAGE_IMPORT_BY_NAME)).Name).cast(),
    };
    let Some(real) = GetProcAddress(dll, name) else {
        return false;
    };
    if real as usize == value {
        return false;
    }
    // Said once for each function of theirs.
    static SAID: Mutex<BTreeSet<usize>> = Mutex::new(BTreeSet::new());
    if SAID.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(value) {
        let what = match is_ordinal {
            true => format!("#{}", entry & 0xFFFF),
            false => CStr::from_ptr(name.cast()).to_string_lossy().into_owned(),
        };
        let mut by = ptr::null_mut();
        let flags =
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
        GetModuleHandleExW(flags, value as *const u16, &mut by);
        let by = crate::procaddr::module_basename_lower(by).unwrap_or_else(|| "a program".into());
        crate::dprintf!("Hooks: {what} is hooked by {by} already: it goes on to sins from there\n");
    }
    true
}

/// Whether an import from `import_name` should get the hooks meant for `dll_name`. System DLLs
/// import kernel32 functions through API sets. Kernel32 itself must not be patched that way, as
/// the real functions would end up in our hooks again.
fn import_matches(import_name: &str, dll_name: &str, is_kernel32: bool) -> bool {
    const API_SET: &str = "api-ms-win-core-";
    import_name.eq_ignore_ascii_case(dll_name)
        || dll_name.eq_ignore_ascii_case("kernel32.dll")
            && !is_kernel32
            && import_name
                .get(..API_SET.len())
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(API_SET))
}

/// The hooks that are for every module, for the modules that come later.
static FOR_ALL: Mutex<Vec<(String, Vec<HookSymbol>)>> = Mutex::new(Vec::new());

/// The same for the imports of a module that come when it first uses them, see
/// [`hook_delayed_apply`].
static DELAYED_FOR_ALL: Mutex<Vec<(String, Vec<HookSymbol>)>> = Mutex::new(Vec::new());

/// What the loader tells of a DLL, to those who asked with `LdrRegisterDllNotification`.
#[repr(C)]
struct DllNotification {
    flags: u32,
    full_name: *const c_void,
    base_name: *const c_void,
    base: HMODULE,
    size: u32,
}

const DLL_LOADED: u32 = 1;

// ntdll exports it under its plain name, also for x86.
#[cfg_attr(
    target_arch = "x86",
    link(name = "ntdll", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "ntdll", kind = "raw-dylib"))]
extern "system" {
    fn LdrRegisterDllNotification(
        flags: u32,
        told: unsafe extern "system" fn(u32, *const DllNotification, *const c_void),
        context: *const c_void,
        cookie: *mut *mut c_void,
    ) -> i32;
}

/// The loader calls this for each DLL when its imports are resolved and before any of its code
/// runs, so the DLL never calls past the hooks.
unsafe extern "system" fn dll_loaded(reason: u32, dll: *const DllNotification, _: *const c_void) {
    if reason != DLL_LOADED {
        return;
    }
    let tables = FOR_ALL.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    apply((*dll).base, &tables, changes);
    drop(tables);
    let tables = DELAYED_FOR_ALL.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    apply((*dll).base, &tables, delayed_changes);
}

/// Has the loader tell [`dll_loaded`] from now on.
unsafe fn hear_of_dlls() {
    static ASKED: Once = Once::new();
    ASKED.call_once(|| {
        let mut cookie = ptr::null_mut();
        LdrRegisterDllNotification(0, dll_loaded, ptr::null(), &mut cookie);
    });
}

/// Patches the imports from `dll_name` in `target`, or in every module if null: those loaded so
/// far, and each that is loaded later, e.g. the DLLs of a game made with Unity.
/// Games reach many functions through other DLLs, e.g. `DeviceIoControl` through hid.dll.
pub unsafe fn hook_table_apply(target: HMODULE, dll_name: &str, syms: &[HookSymbol]) -> usize {
    OURS.lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .extend(syms.iter().map(|sym| sym.patch as usize));
    if target.is_null() {
        // Kept before the modules are listed: one that is loaded meanwhile gets them either way.
        {
            let mut tables = FOR_ALL.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let same = |a: &HookSymbol, b: &HookSymbol| a.name == b.name && a.patch == b.patch;
            let kept = tables.iter().any(|(name, kept)| {
                name == dll_name
                    && kept.len() == syms.len()
                    && kept.iter().zip(syms).all(|(a, b)| same(a, b))
            });
            if !kept {
                tables.push((dll_name.to_string(), syms.to_vec()));
            }
        }
        hear_of_dlls();
        // Other threads may unload some of them before it is their turn.
        let held = other_modules().into_iter().filter_map(|module| Held::of(module));
        return held.map(|module| apply(module.0, &[(dll_name, syms)], changes)).sum();
    }
    apply(target, &[(dll_name, syms)], changes)
}

/// Patches what every module imports from `dll_name` with delay, now and later: a module of Windows
/// that few programs need all of gets most of its imports when it first uses them. Only for what is
/// called by such modules, as the hook is then between parts of Windows. They cannot be hooked by
/// others, so hooks with a link are not for this: a hook calls the function itself.
///
/// # Safety
/// `syms` fit the functions that they replace.
pub unsafe fn hook_delayed_apply(dll_name: &str, syms: &[HookSymbol]) -> usize {
    debug_assert!(syms.iter().all(|sym| sym.link.is_none()));
    DELAYED_FOR_ALL
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .push((dll_name.to_string(), syms.to_vec()));
    hear_of_dlls();
    let held = other_modules().into_iter().filter_map(|module| Held::of(module));
    held.map(|module| apply(module.0, &[(dll_name, syms)], delayed_changes)).sum()
}

/// An entry of an import table that is to be changed.
struct Change {
    at: *mut usize,
    from: usize,
    to: usize,
    /// Where hooks keep what they go on to, with what that is.
    links: Vec<(*mut *const c_void, usize)>,
}

/// Patches the imports of `target` that `changes` finds with all of `tables`, each a DLL and what to
/// put in place of its functions, one table after the other. Returns how many entries were changed.
///
/// A page at a time, as that takes few calls of the system: some games load and unload a DLL many
/// times a second (CHUNITHM does it 90 times with d3dcompiler_43.dll).
unsafe fn apply<N: AsRef<str>, S: AsRef<[HookSymbol]>>(
    target: HMODULE,
    tables: &[(N, S)],
    changes: unsafe fn(HMODULE, &[(N, S)]) -> Vec<Change>,
) -> usize {
    const PAGE: usize = 0x1000;
    loop {
        let mut changes = changes(target, tables);
        if changes.is_empty() {
            return 0;
        }
        changes.sort_by_key(|change| change.at);

        let _changing = CHANGING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        // Another thread has put a hook there meanwhile: this one is to go on to that.
        if changes.iter().any(|change| *change.at != change.from) {
            continue;
        }
        let mut done = 0;
        for page in changes.chunk_by(|a, b| a.at as usize / PAGE == b.at as usize / PAGE) {
            let (first, last) = (page[0].at as usize, page[page.len() - 1].at as usize);
            let len = last - first + std::mem::size_of::<usize>();
            let written = while_writable(first as *mut u8, len, || {
                for change in page {
                    for (link, next) in &change.links {
                        if (**link).is_null() {
                            **link = *next as *const c_void;
                        }
                    }
                    *change.at = change.to;
                }
            });
            if written == S_OK {
                done += page.len();
            }
        }
        return done;
    }
}

/// What [`apply`] has to change.
unsafe fn changes<N: AsRef<str>, S: AsRef<[HookSymbol]>>(
    target: HMODULE,
    tables: &[(N, S)],
) -> Vec<Change> {
    let mut changes = Vec::new();
    let Some((base, nt)) = get_nt_headers(target) else {
        return changes;
    };
    let import_dir = (*nt).OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_IMPORT as usize];
    if import_dir.VirtualAddress == 0 || import_dir.Size == 0 {
        return changes;
    }
    let is_kernel32 = target == GetModuleHandleA(c"kernel32.dll".as_ptr().cast());

    let mut desc = base.add(import_dir.VirtualAddress as usize) as *const IMAGE_IMPORT_DESCRIPTOR;
    while (*desc).Name != 0 {
        let import = &*desc;
        desc = desc.add(1);
        let names = import.Anonymous.OriginalFirstThunk;
        // Without the name table there is no telling which function is which.
        if names == 0 || import.FirstThunk == 0 {
            continue;
        }
        let import_name = CStr::from_ptr(base.add(import.Name as usize).cast()).to_string_lossy();
        let wanted: Vec<&[HookSymbol]> = tables
            .iter()
            .filter(|(dll_name, _)| import_matches(&import_name, dll_name.as_ref(), is_kernel32))
            .map(|(_, syms)| syms.as_ref())
            .collect();
        if wanted.is_empty() {
            continue;
        }
        let mut ilt = base.add(names as usize) as *const usize;
        let mut iat = base.add(import.FirstThunk as usize) as *mut usize;
        while *ilt != 0 {
            let entry = *ilt;
            let is_ordinal = entry & (1 << (usize::BITS - 1)) != 0;
            let name = (!is_ordinal).then(|| {
                let by_name = base.add(entry) as *const IMAGE_IMPORT_BY_NAME;
                CStr::from_ptr(ptr::addr_of!((*by_name).Name).cast()).to_bytes()
            });
            // Each table after the other, so that a later hook goes on to an earlier one.
            let from = *iat;
            let mut value = from;
            let mut links = Vec::new();
            let mut asked = None;
            for sym in wanted.iter().flat_map(|syms| syms.iter()) {
                let matched = match name {
                    Some(name) => name == sym.name.as_bytes(),
                    None => sym.ordinal != 0 && sym.ordinal == entry as u16,
                };
                if matched && value != sym.patch as usize {
                    let import_name = base.add(import.Name as usize);
                    if *asked.get_or_insert_with(|| theirs(import_name, base, entry, from)) {
                        break;
                    }
                    links.extend(sym.link.map(|link| (link, value)));
                    value = sym.patch as usize;
                }
            }
            if value != from {
                changes.push(Change { at: iat, from, to: value, links });
            }
            ilt = ilt.add(1);
            iat = iat.add(1);
        }
    }
    changes
}

/// What [`apply`] has to change of the imports that come with delay. Until one is first used, its
/// place has code that finds the function and puts it there: with a hook there, that never runs.
unsafe fn delayed_changes<N: AsRef<str>, S: AsRef<[HookSymbol]>>(
    target: HMODULE,
    tables: &[(N, S)],
) -> Vec<Change> {
    let mut changes = Vec::new();
    let Some((base, nt)) = get_nt_headers(target) else {
        return changes;
    };
    let dir = (*nt).OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_DELAY_IMPORT as usize];
    if dir.VirtualAddress == 0 || dir.Size == 0 {
        return changes;
    }
    let mut desc = base.add(dir.VirtualAddress as usize) as *const IMAGE_DELAYLOAD_DESCRIPTOR;
    while (*desc).DllNameRVA != 0 {
        let import = &*desc;
        desc = desc.add(1);
        // Without this, it is from the days of Visual C++ 6, with addresses in place of offsets.
        if import.Attributes.AllAttributes & 1 == 0 {
            continue;
        }
        let import_name = CStr::from_ptr(base.add(import.DllNameRVA as usize).cast());
        let import_name = import_name.to_string_lossy();
        for (_, syms) in
            tables.iter().filter(|(dll, _)| import_name.eq_ignore_ascii_case(dll.as_ref()))
        {
            let mut ilt = base.add(import.ImportNameTableRVA as usize) as *const usize;
            let mut iat = base.add(import.ImportAddressTableRVA as usize) as *mut usize;
            while *ilt != 0 {
                if *ilt & (1 << (usize::BITS - 1)) == 0 {
                    let by_name = base.add(*ilt) as *const IMAGE_IMPORT_BY_NAME;
                    let name = CStr::from_ptr(ptr::addr_of!((*by_name).Name).cast()).to_bytes();
                    let sym = syms.as_ref().iter().find(|sym| sym.name.as_bytes() == name);
                    if let Some(to) = sym.map(|sym| sym.patch as usize).filter(|to| *to != *iat) {
                        changes.push(Change { at: iat, from: *iat, to, links: Vec::new() });
                    }
                }
                (ilt, iat) = (ilt.add(1), iat.add(1));
            }
        }
    }
    changes
}

/// What kind of code a process or DLL runs. sins runs the hook in both, e.g. in the x64 amdaemon
/// and the x86 game of CHUNITHM.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Arch {
    X64,
    X86,
}

impl std::fmt::Display for Arch {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Arch::X64 => "x64",
            Arch::X86 => "x86",
        })
    }
}

impl Arch {
    /// That of this process.
    #[cfg(target_pointer_width = "64")]
    pub const NATIVE: Arch = Arch::X64;
    #[cfg(target_pointer_width = "32")]
    pub const NATIVE: Arch = Arch::X86;

    fn of_machine(machine: u16) -> Option<Arch> {
        match machine {
            0x8664 => Some(Arch::X64),
            0x014c => Some(Arch::X86),
            _ => None,
        }
    }

    /// From the headers of the file, `None` if it can't be read.
    pub fn of_dll(path: impl AsRef<std::path::Path>) -> Option<Arch> {
        use std::io::{Read, Seek, SeekFrom};
        let mut file = std::fs::File::open(path).ok()?;
        let mut dos = [0u8; 64];
        file.read_exact(&mut dos).ok()?;
        let nt = u32::from_le_bytes(dos[60..64].try_into().ok()?);
        let mut head = [0u8; 6];
        file.seek(SeekFrom::Start(nt.into())).ok()?;
        file.read_exact(&mut head).ok()?;
        if head[..4] != *b"PE\0\0" {
            return None;
        }
        Self::of_machine(u16::from_le_bytes([head[4], head[5]]))
    }

    /// For a process of sins.exe, which is x64.
    pub fn of_process(hproc: HANDLE) -> Arch {
        use windows_sys::Win32::System::Threading::IsWow64Process;
        let mut wow64 = 0;
        if unsafe { IsWow64Process(hproc, &mut wow64) } != 0 && wow64 != 0 {
            return Arch::X86;
        }
        Arch::NATIVE
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::PAGE_READONLY;

    /// A module of the test alone: a copy of one that calls `CloseHandle`, and where it has that
    /// in its import table. Other tests hook all that is loaded, which this is not.
    unsafe fn module_of_our_own() -> (HMODULE, *mut usize) {
        use windows_sys::Win32::System::LibraryLoader::LoadLibraryA;
        use windows_sys::Win32::System::Memory::{
            VirtualAlloc, MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE,
        };
        let dlls = [c"version.dll", c"winhttp.dll", c"dbghelp.dll", c"setupapi.dll"];
        let found = dlls.iter().find_map(|dll| {
            let module = LoadLibraryA(dll.as_ptr().cast());
            Some((module, import_slot(module, "CloseHandle")?))
        });
        let (module, at) = found.expect("one of them closes handles");
        let (base, nt) = get_nt_headers(module).unwrap();
        let size = (*nt).OptionalHeader.SizeOfImage as usize;
        let copy = VirtualAlloc(ptr::null(), size, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
        assert!(!copy.is_null());
        ptr::copy_nonoverlapping(base, copy.cast::<u8>(), size);
        let at = copy.cast::<u8>().add(at as usize - base as usize).cast::<usize>();
        protect(at, PAGE_READONLY);
        (copy, at)
    }

    unsafe fn protect(at: *mut usize, how: u32) {
        let mut old = 0;
        assert_ne!(VirtualProtect(at.cast(), std::mem::size_of::<usize>(), how, &mut old), 0);
    }

    extern "system" fn first(_: *mut c_void) -> i32 {
        1
    }
    extern "system" fn second(_: *mut c_void) -> i32 {
        2
    }

    #[test]
    fn an_entry_that_somebody_else_has_hooked_is_left_to_them() {
        type Closes = extern "system" fn(*mut c_void) -> i32;
        extern "system" fn theirs_is(_: *mut c_void) -> i32 {
            3
        }
        unsafe {
            let (module, at) = module_of_our_own();
            let real = *at;
            let hook =
                |patch: Closes| [HookSymbol::new("CloseHandle", patch as *const c_void, None)];
            let put = |value: usize| pe_patch(at as *mut u8, &value.to_ne_bytes());

            // Somebody was there first: it stays theirs.
            put(theirs_is as usize);
            assert_eq!(hook_table_apply(module, "kernel32.dll", &hook(first)), 0);
            assert_eq!(*at, theirs_is as usize);

            // As the loader left it, it gets the hook, and a later hook of sins goes over it.
            put(real);
            assert_eq!(hook_table_apply(module, "kernel32.dll", &hook(first)), 1);
            assert_eq!(*at, first as usize);
            assert_eq!(hook_table_apply(module, "kernel32.dll", &hook(second)), 1);
            assert_eq!(*at, second as usize);

            // So it does when they come together, as for a DLL that is loaded later.
            put(real);
            assert_eq!(
                apply(
                    module,
                    &[("kernel32.dll", hook(first)), ("kernel32.dll", hook(second))],
                    changes
                ),
                1
            );
            assert_eq!(*at, second as usize);
        }
    }

    /// A DLL is loaded on one thread, while another puts hooks into what is there.
    #[test]
    fn hooks_that_threads_put_into_one_page_at_once_all_get_there() {
        unsafe {
            let (module, at) = module_of_our_own();
            let (module, at, real) = (module as usize, at as usize, *at);
            for _ in 0..500 {
                pe_patch(at as *mut u8, &real.to_ne_bytes());
                let mut next: [*const c_void; 2] = [ptr::null(); 2];
                let links = next.each_mut().map(|link| ptr::from_mut(link) as usize);
                let start = std::sync::Barrier::new(2);
                std::thread::scope(|scope| {
                    for (patch, link) in [first as usize, second as usize].into_iter().zip(links) {
                        let start = &start;
                        scope.spawn(move || {
                            let link = Some(link as *mut *const c_void);
                            let sym = HookSymbol::new("CloseHandle", patch as *const c_void, link);
                            start.wait();
                            let done = hook_table_apply(module as HMODULE, "kernel32.dll", &[sym]);
                            assert_eq!(done, 1);
                        });
                    }
                });
                // Whichever came last goes on to the other, and that to the function itself.
                let (first, second) = (first as usize, second as usize);
                let next = next.map(|next| next as usize);
                match *(at as *const usize) {
                    last if last == first => assert_eq!(next, [second, real]),
                    last => assert_eq!((last, next), (second, [real, first])),
                }
            }
        }
    }

    /// The modules are listed and then gone through, while another thread unloads one.
    #[test]
    fn a_module_that_is_unloaded_meanwhile_is_no_harm() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use windows_sys::Win32::System::LibraryLoader::LoadLibraryA;
        // Nothing has it, so nothing is changed: all are only looked at.
        let sym = HookSymbol::new("NoSuchFunction", first as *const c_void, None);
        let done = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                while !done.load(Ordering::Relaxed) {
                    // One that nothing else here uses, so that it goes each time.
                    unsafe { FreeLibrary(LoadLibraryA(c"cabinet.dll".as_ptr().cast())) };
                }
            });
            for _ in 0..300 {
                assert_eq!(unsafe { hook_table_apply(ptr::null_mut(), "kernel32.dll", &[sym]) }, 0);
            }
            done.store(true, Ordering::Relaxed);
        });
        // Nor is it kept loaded.
        assert!(unsafe { GetModuleHandleA(c"cabinet.dll".as_ptr().cast()) }.is_null());
    }

    #[test]
    fn api_sets_count_as_kernel32_except_in_kernel32() {
        let file_set = "api-ms-win-core-file-l1-1-0.dll";
        assert!(import_matches("KERNEL32.dll", "kernel32.dll", false));
        assert!(import_matches(file_set, "kernel32.dll", false));
        assert!(!import_matches(file_set, "kernel32.dll", true));
        assert!(!import_matches(file_set, "advapi32.dll", false));
        assert!(!import_matches("ntdll.dll", "kernel32.dll", false));
    }

    /// Schannel gets crypt32 with delay, in every Windows that sins runs on.
    #[test]
    fn imports_that_come_with_delay_are_hooked_before_and_after_their_first_use() {
        use windows_sys::Win32::System::LibraryLoader::LoadLibraryA;
        unsafe extern "system" fn first() {}
        unsafe extern "system" fn second() {}
        unsafe {
            let schannel = LoadLibraryA(c"schannel.dll".as_ptr().cast());
            assert!(!schannel.is_null());
            for patch in [first as *const c_void, second as *const c_void] {
                // One that nobody calls here.
                let syms = [HookSymbol::new("CertFindChainInStore", patch, None)];
                assert_eq!(apply(schannel, &[("CRYPT32.dll", syms)], delayed_changes), 1);
                assert_eq!(apply(schannel, &[("crypt32.dll", syms)], delayed_changes), 0);
                assert_eq!(apply(schannel, &[("other.dll", syms)], delayed_changes), 0);
            }
        }
    }
}
