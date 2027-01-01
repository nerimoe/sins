use std::ffi::{c_void, CStr};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::ptr;
use std::sync::{Mutex, OnceLock};

use windows_sys::Win32::Foundation::{
    FreeLibrary, SetLastError, BOOL, ERROR_INVALID_PARAMETER, ERROR_SUCCESS, HANDLE, HMODULE,
};
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleHandleA, GetModuleHandleW, GetProcAddress, LoadLibraryA, LoadLibraryExA,
    LoadLibraryExW, LoadLibraryW,
};

use crate::path::{parse_line, redirect};
use crate::pe::{hook_table_apply, HookSymbol};

struct DllRedir {
    name_lower: String,
    redir_mod: usize,
}

static REDIRS: OnceLock<Mutex<Vec<DllRedir>>> = OnceLock::new();
static INIT: OnceLock<()> = OnceLock::new();

static mut NEXT_FREE_LIBRARY: *const c_void = ptr::null();
static mut NEXT_GET_MODULE_HANDLE_A: *const c_void = ptr::null();
static mut NEXT_GET_MODULE_HANDLE_W: *const c_void = ptr::null();
static mut NEXT_LOAD_LIBRARY_A: *const c_void = ptr::null();
static mut NEXT_LOAD_LIBRARY_W: *const c_void = ptr::null();
static mut NEXT_LOAD_LIBRARY_EX_A: *const c_void = ptr::null();
static mut NEXT_LOAD_LIBRARY_EX_W: *const c_void = ptr::null();

fn redirs() -> &'static Mutex<Vec<DllRedir>> {
    REDIRS.get_or_init(|| Mutex::new(Vec::new()))
}

fn search_redir(name: &str) -> Option<HMODULE> {
    let lower = name.to_ascii_lowercase();
    let base = lower.rsplit(['\\', '/']).next().unwrap_or(&lower);
    let guard = redirs().lock().ok()?;
    for r in guard.iter() {
        if r.name_lower == lower || r.name_lower == base {
            return Some(r.redir_mod as HMODULE);
        }
    }
    None
}

/// Files that are elsewhere, and where, see [`dll_hook_push_files`].
static FILES: OnceLock<Vec<(String, String)>> = OnceLock::new();

/// Where the DLL that a program asks for by `name` is instead, if it is one of [`FILES`].
///
/// Windows looks for one that is named without a folder in several, which a program can add to, as
/// Unity does with that of its plugins. So its name is enough, unless Windows would come to
/// another one first: one that is loaded, or one next to the program that is where it should be.
fn moved(name: &str) -> Option<Vec<u16>> {
    let files = FILES.get()?;
    let at = |path: &str| files.iter().find_map(|(from, to)| redirect(path, from, to));
    let to = if name.contains(['\\', '/']) {
        at(name)?
    } else {
        let file = if name.contains('.') { name.to_string() } else { format!("{name}.dll") };
        let is_it = |(from, _): &&(String, String)| {
            from.rsplit('\\').next().is_some_and(|last| last.eq_ignore_ascii_case(&file))
        };
        let (_, to) = files.iter().find(is_it)?;
        let wide: Vec<u16> = file.encode_utf16().chain([0]).collect();
        if !unsafe { GetModuleHandleW(wide.as_ptr()) }.is_null() {
            return None;
        }
        let near = std::env::current_exe().ok()?.with_file_name(&file);
        match near.is_file() {
            true => at(&near.to_string_lossy())?,
            false => to.clone(),
        }
    };
    Some(to.encode_utf16().chain([0]).collect())
}

fn is_redir_mod(hmod: HMODULE) -> bool {
    let val = hmod as usize;
    redirs().lock().map(|g| g.iter().any(|r| r.redir_mod == val)).unwrap_or(false)
}

unsafe fn wstr_to_string(ptr: *const u16) -> String {
    let mut len = 0usize;
    while *ptr.add(len) != 0 {
        len += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
}

unsafe extern "system" fn hook_free_library(hmod: HMODULE) -> BOOL {
    if is_redir_mod(hmod) {
        SetLastError(ERROR_SUCCESS);
        return 1;
    }
    let next: unsafe extern "system" fn(HMODULE) -> BOOL = std::mem::transmute(NEXT_FREE_LIBRARY);
    next(hmod)
}

unsafe extern "system" fn hook_get_module_handle_a(name: *const u8) -> HMODULE {
    if !name.is_null() {
        let s = CStr::from_ptr(name as *const i8).to_string_lossy();
        if let Some(m) = search_redir(&s) {
            SetLastError(ERROR_SUCCESS);
            return m;
        }
    }
    let next: unsafe extern "system" fn(*const u8) -> HMODULE =
        std::mem::transmute(NEXT_GET_MODULE_HANDLE_A);
    next(name)
}

unsafe extern "system" fn hook_get_module_handle_w(name: *const u16) -> HMODULE {
    if !name.is_null() {
        let s = wstr_to_string(name);
        if let Some(m) = search_redir(&s) {
            SetLastError(ERROR_SUCCESS);
            return m;
        }
    }
    let next: unsafe extern "system" fn(*const u16) -> HMODULE =
        std::mem::transmute(NEXT_GET_MODULE_HANDLE_W);
    next(name)
}

unsafe extern "system" fn hook_load_library_a(name: *const u8) -> HMODULE {
    if name.is_null() {
        SetLastError(ERROR_INVALID_PARAMETER);
        return ptr::null_mut();
    }
    let s = CStr::from_ptr(name as *const i8).to_string_lossy();
    if let Some(m) = search_redir(&s) {
        SetLastError(ERROR_SUCCESS);
        return m;
    }
    if let Some(path) = moved(&s) {
        let next: unsafe extern "system" fn(*const u16) -> HMODULE =
            std::mem::transmute(NEXT_LOAD_LIBRARY_W);
        return next(path.as_ptr());
    }
    let next: unsafe extern "system" fn(*const u8) -> HMODULE =
        std::mem::transmute(NEXT_LOAD_LIBRARY_A);
    next(name)
}

unsafe extern "system" fn hook_load_library_w(name: *const u16) -> HMODULE {
    if name.is_null() {
        SetLastError(ERROR_INVALID_PARAMETER);
        return ptr::null_mut();
    }
    let s = wstr_to_string(name);
    if let Some(m) = search_redir(&s) {
        SetLastError(ERROR_SUCCESS);
        return m;
    }
    if let Some(path) = moved(&s) {
        let next: unsafe extern "system" fn(*const u16) -> HMODULE =
            std::mem::transmute(NEXT_LOAD_LIBRARY_W);
        return next(path.as_ptr());
    }
    let next: unsafe extern "system" fn(*const u16) -> HMODULE =
        std::mem::transmute(NEXT_LOAD_LIBRARY_W);
    next(name)
}

unsafe extern "system" fn hook_load_library_ex_a(
    name: *const u8,
    file: HANDLE,
    flags: u32,
) -> HMODULE {
    if name.is_null() {
        SetLastError(ERROR_INVALID_PARAMETER);
        return ptr::null_mut();
    }
    let s = CStr::from_ptr(name as *const i8).to_string_lossy();
    if let Some(m) = search_redir(&s) {
        SetLastError(ERROR_SUCCESS);
        return m;
    }
    if let Some(path) = moved(&s) {
        let next: unsafe extern "system" fn(*const u16, HANDLE, u32) -> HMODULE =
            std::mem::transmute(NEXT_LOAD_LIBRARY_EX_W);
        return next(path.as_ptr(), file, flags);
    }
    let next: unsafe extern "system" fn(*const u8, HANDLE, u32) -> HMODULE =
        std::mem::transmute(NEXT_LOAD_LIBRARY_EX_A);
    next(name, file, flags)
}

unsafe extern "system" fn hook_load_library_ex_w(
    name: *const u16,
    file: HANDLE,
    flags: u32,
) -> HMODULE {
    if name.is_null() {
        SetLastError(ERROR_INVALID_PARAMETER);
        return ptr::null_mut();
    }
    let s = wstr_to_string(name);
    if let Some(m) = search_redir(&s) {
        SetLastError(ERROR_SUCCESS);
        return m;
    }
    if let Some(path) = moved(&s) {
        let next: unsafe extern "system" fn(*const u16, HANDLE, u32) -> HMODULE =
            std::mem::transmute(NEXT_LOAD_LIBRARY_EX_W);
        return next(path.as_ptr(), file, flags);
    }
    let next: unsafe extern "system" fn(*const u16, HANDLE, u32) -> HMODULE =
        std::mem::transmute(NEXT_LOAD_LIBRARY_EX_W);
    next(name, file, flags)
}

fn dll_hook_init() {
    INIT.get_or_init(|| unsafe {
        let k32: Vec<u16> = "kernel32.dll\0".encode_utf16().collect();
        let hmod = GetModuleHandleW(k32.as_ptr());
        if !hmod.is_null() {
            NEXT_FREE_LIBRARY = GetProcAddress(hmod, c"FreeLibrary".as_ptr().cast())
                .map(|f| f as *const c_void)
                .unwrap_or(FreeLibrary as *const c_void);
            NEXT_GET_MODULE_HANDLE_A = GetProcAddress(hmod, c"GetModuleHandleA".as_ptr().cast())
                .map(|f| f as *const c_void)
                .unwrap_or(GetModuleHandleA as *const c_void);
            NEXT_GET_MODULE_HANDLE_W = GetProcAddress(hmod, c"GetModuleHandleW".as_ptr().cast())
                .map(|f| f as *const c_void)
                .unwrap_or(GetModuleHandleW as *const c_void);
            NEXT_LOAD_LIBRARY_A = GetProcAddress(hmod, c"LoadLibraryA".as_ptr().cast())
                .map(|f| f as *const c_void)
                .unwrap_or(LoadLibraryA as *const c_void);
            NEXT_LOAD_LIBRARY_W = GetProcAddress(hmod, c"LoadLibraryW".as_ptr().cast())
                .map(|f| f as *const c_void)
                .unwrap_or(LoadLibraryW as *const c_void);
            NEXT_LOAD_LIBRARY_EX_A = GetProcAddress(hmod, c"LoadLibraryExA".as_ptr().cast())
                .map(|f| f as *const c_void)
                .unwrap_or(LoadLibraryExA as *const c_void);
            NEXT_LOAD_LIBRARY_EX_W = GetProcAddress(hmod, c"LoadLibraryExW".as_ptr().cast())
                .map(|f| f as *const c_void)
                .unwrap_or(LoadLibraryExW as *const c_void);
        }

        dll_hook_insert_hooks(ptr::null_mut());
    });
}

pub fn dll_hook_insert_hooks(target: HMODULE) {
    let syms = [
        HookSymbol::new(
            "FreeLibrary",
            hook_free_library as *const c_void,
            Some(std::ptr::addr_of_mut!(NEXT_FREE_LIBRARY)),
        ),
        HookSymbol::new(
            "GetModuleHandleA",
            hook_get_module_handle_a as *const c_void,
            Some(std::ptr::addr_of_mut!(NEXT_GET_MODULE_HANDLE_A)),
        ),
        HookSymbol::new(
            "GetModuleHandleW",
            hook_get_module_handle_w as *const c_void,
            Some(std::ptr::addr_of_mut!(NEXT_GET_MODULE_HANDLE_W)),
        ),
        HookSymbol::new(
            "LoadLibraryA",
            hook_load_library_a as *const c_void,
            Some(std::ptr::addr_of_mut!(NEXT_LOAD_LIBRARY_A)),
        ),
        HookSymbol::new(
            "LoadLibraryW",
            hook_load_library_w as *const c_void,
            Some(std::ptr::addr_of_mut!(NEXT_LOAD_LIBRARY_W)),
        ),
        HookSymbol::new(
            "LoadLibraryExA",
            hook_load_library_ex_a as *const c_void,
            Some(std::ptr::addr_of_mut!(NEXT_LOAD_LIBRARY_EX_A)),
        ),
        HookSymbol::new(
            "LoadLibraryExW",
            hook_load_library_ex_w as *const c_void,
            Some(std::ptr::addr_of_mut!(NEXT_LOAD_LIBRARY_EX_W)),
        ),
    ];
    unsafe {
        hook_table_apply(target, "kernel32.dll", &syms);
    }
}

/// From now on, Windows loads the DLLs that are elsewhere from there. `lines` are as
/// [`crate::path::path_hook_push_lines`] has them, one for each file, which says what is wrong with
/// any.
pub fn dll_hook_push_files<'a>(lines: impl Iterator<Item = &'a str>) {
    let files: Vec<_> = lines.filter_map(|line| parse_line(line).ok()).collect();
    if !files.is_empty() && FILES.set(files).is_ok() {
        dll_hook_init();
    }
}

/// Redirects `LoadLibrary*` / `GetModuleHandle*` requests for `name` to `redir_mod`.
pub fn dll_hook_push(redir_mod: HMODULE, name: &str) {
    dll_hook_init();
    if let Ok(mut guard) = redirs().lock() {
        guard.push(DllRedir {
            name_lower: name.to_ascii_lowercase(),
            redir_mod: redir_mod as usize,
        });
    }
}

/// `%LOCALAPPDATA%\sins\<name>-<what it is>.dll` with `dll` in it: processes can only load code from a
/// file. Those of other builds are cleaned up.
pub fn extract(name: &str, dll: &[u8]) -> Result<PathBuf, String> {
    let base = std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from);
    let dir = base.join("sins");
    let mut hasher = DefaultHasher::new();
    dll.hash(&mut hasher);
    let path = dir.join(format!("{name}-{:016x}.dll", hasher.finish()));

    // Never trust a file that merely has the right name.
    if std::fs::read(&path).ok().as_deref() != Some(dll) {
        // Renamed into place, as another sins.exe may be doing the same right now.
        let temp = dir.join(format!("{name}-{}.tmp", std::process::id()));
        std::fs::create_dir_all(&dir)
            .and_then(|()| std::fs::write(&temp, dll))
            .and_then(|()| std::fs::rename(&temp, &path))
            .or_else(|e| match std::fs::read(&path) {
                Ok(bytes) if bytes == dll => Ok(()),
                _ => Err(format!("cannot write {}: {e}", path.display())),
            })?;
    }
    for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let file = entry.file_name().to_string_lossy().into_owned();
        let other = file.strip_prefix(name).is_some_and(|rest| rest.starts_with('-'));
        if other && file.ends_with(".dll") && entry.path() != path {
            // Fails if a game is still using it.
            let _ = std::fs::remove_file(entry.path());
        }
    }
    Ok(path)
}
