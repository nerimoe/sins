//! Starts BepInEx in a game made with Unity and Mono: the plugin `bepinex` has this DLL loaded into
//! the game before its first instruction.
//!
//! BepInEx comes with a loader for that, Doorstop, as a `winhttp.dll` in the folder of the game.
//! Whatever else is started from that folder loads it as well, and amdaemon is; that of some versions
//! also takes the one address that a dumped `amdaemon_api.dll` can be at. This one is in the game
//! alone, and wherever there is room.
//!
//! Unity looks up the functions of Mono by their names, so the one that starts Mono is found here
//! (`get_proc_address`). Right after Mono has started, and before anything of the game is loaded,
//! the preloader of BepInEx runs, with the variables that Doorstop sets for it.

use std::ffi::{c_char, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows_sys::Win32::Foundation::{BOOL, FARPROC, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use winhook::dprintf;

type GetProcAddressFn = unsafe extern "system" fn(HMODULE, *const u8) -> FARPROC;
type JitInitFn = unsafe extern "C" fn(*const c_char, *const c_char) -> *mut c_void;

/// What Unity would have called without this, or 0 for what Windows has.
static GET_PROC_ADDRESS: AtomicUsize = AtomicUsize::new(0);
static JIT_INIT: AtomicUsize = AtomicUsize::new(0);
static MONO: AtomicUsize = AtomicUsize::new(0);

const JIT_INIT_NAME: &CStr = c"mono_jit_init_version";
/// Set by whichever loader has started BepInEx, so that another one in the game does not.
const STARTED: &str = "DOORSTOP_INITIALIZED";
/// The preloaders of BepInEx 5 and 6.
const PRELOADERS: [&str; 2] = ["BepInEx.Preloader.dll", "BepInEx.Unity.Mono.Preloader.dll"];

unsafe extern "system" fn get_proc_address(module: HMODULE, name: *const u8) -> FARPROC {
    let found = match GET_PROC_ADDRESS.load(Ordering::Acquire) {
        // By the import table of this DLL, where the hook of sins puts itself as in any other.
        0 => GetProcAddress(module, name),
        next => std::mem::transmute::<usize, GetProcAddressFn>(next)(module, name),
    }?;
    // Some are looked up by their number.
    let named = name as usize > 0xffff && CStr::from_ptr(name.cast()) == JIT_INIT_NAME;
    if !named {
        return Some(found);
    }
    MONO.store(module as usize, Ordering::Release);
    JIT_INIT.store(found as usize, Ordering::Release);
    Some(std::mem::transmute::<JitInitFn, unsafe extern "system" fn() -> isize>(jit_init))
}

unsafe extern "C" fn jit_init(name: *const c_char, version: *const c_char) -> *mut c_void {
    let next: JitInitFn = std::mem::transmute(JIT_INIT.load(Ordering::Acquire));
    let domain = next(name, version);
    if std::env::var_os(STARTED).is_none() && !domain.is_null() {
        std::env::set_var(STARTED, "TRUE");
        if let Err(why) = start(MONO.load(Ordering::Acquire) as HMODULE, domain) {
            dprintf!("BepInEx: it is not started: {why}\n");
        }
    }
    domain
}

/// The functions of Mono by their names, with what each takes and gives.
macro_rules! mono {
    ($module:expr, $($name:ident($($arg:ty),*) $(-> $ret:ty)?;)*) => {$(
        #[allow(non_snake_case)]
        let $name: unsafe extern "C" fn($($arg),*) $(-> $ret)? = {
            let name = concat!("mono_", stringify!($name), "\0");
            let found = GetProcAddress($module, name.as_ptr());
            std::mem::transmute(found.ok_or(concat!("this Mono has no mono_", stringify!($name)))?)
        };
    )*};
}

type Any = *mut c_void;

unsafe fn start(module: HMODULE, domain: Any) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let home = exe.parent().unwrap_or(Path::new("")).to_path_buf();
    let core = home.join("BepInEx").join("core");
    let preloader: PathBuf = PRELOADERS
        .iter()
        .map(|name| core.join(name))
        .find(|path| path.is_file())
        .ok_or(format!("there is no preloader in {}", core.display()))?;
    mono! { module,
        assembly_getrootdir() -> *const c_char;
        domain_assembly_open(Any, *const c_char) -> Any;
        assembly_get_image(Any) -> Any;
        method_desc_new(*const c_char, i32) -> Any;
        method_desc_search_in_image(Any, Any) -> Any;
        method_signature(Any) -> Any;
        signature_get_param_count(Any) -> u32;
        get_string_class() -> Any;
        array_new(Any, Any, usize) -> Any;
        runtime_invoke(Any, Any, *mut Any, *mut Any) -> Any;
        object_to_string(Any, *mut Any) -> Any;
        string_to_utf8(Any) -> *const c_char;
        thread_current() -> Any;
        thread_set_main(Any);
    }
    let text = |path: &Path| CString::new(&*path.to_string_lossy()).map_err(|e| e.to_string());

    let managed = CStr::from_ptr(assembly_getrootdir()).to_string_lossy().into_owned();
    std::env::set_var("DOORSTOP_INVOKE_DLL_PATH", &preloader);
    std::env::set_var("DOORSTOP_PROCESS_PATH", &exe);
    std::env::set_var("DOORSTOP_MANAGED_FOLDER_DIR", &managed);
    std::env::set_var("DOORSTOP_DLL_SEARCH_DIRS", &managed);

    thread_set_main(thread_current());
    // Without it, code finds no folder that the program is in. Mono of old versions of Unity has
    // none of this.
    if let Some(set_config) = GetProcAddress(module, c"mono_domain_set_config".as_ptr().cast()) {
        let set_config: unsafe extern "C" fn(Any, *const c_char, *const c_char) =
            std::mem::transmute(set_config);
        let mut config = exe.clone().into_os_string();
        config.push(".config");
        set_config(domain, text(&home)?.as_ptr(), text(Path::new(&config))?.as_ptr());
    }

    let assembly = domain_assembly_open(domain, text(&preloader)?.as_ptr());
    if assembly.is_null() {
        return Err(format!("Mono cannot load {}", preloader.display()));
    }
    let image = assembly_get_image(assembly);
    // That of BepInEx from 5.4.23 on, and the one before.
    let method = [(c"Doorstop.Entrypoint:Start", 1), (c"*:Main", 0)]
        .map(|(name, whole)| {
            method_desc_search_in_image(method_desc_new(name.as_ptr(), whole), image)
        })
        .into_iter()
        .find(|method| !method.is_null())
        .ok_or(format!("nothing in {} starts it", preloader.display()))?;
    let mut args = [ptr::null_mut()];
    if signature_get_param_count(method_signature(method)) == 1 {
        args[0] = array_new(domain, get_string_class(), 0);
    }
    dprintf!("BepInEx: {} starts\n", preloader.display());
    let mut thrown: Any = ptr::null_mut();
    runtime_invoke(method, ptr::null_mut(), args.as_mut_ptr(), &mut thrown);
    if thrown.is_null() {
        return Ok(());
    }
    let said = object_to_string(thrown, &mut ptr::null_mut());
    Err(match said.is_null() {
        true => "its preloader has failed".to_string(),
        false => CStr::from_ptr(string_to_utf8(said)).to_string_lossy().into_owned(),
    })
}

/// Unity is in a DLL of its own, or in the program itself in old versions.
unsafe fn attach() {
    winhook::log::init_logging();
    let unity: Vec<u16> = "UnityPlayer.dll\0".encode_utf16().collect();
    let mut module = GetModuleHandleW(unity.as_ptr());
    if module.is_null() {
        module = GetModuleHandleW(ptr::null());
    }
    let Some(slot) = winhook::pe::import_slot(module, "GetProcAddress") else {
        dprintf!("BepInEx: it is not started: this is no game made with Unity\n");
        return;
    };
    let windows = GetProcAddress as unsafe extern "system" fn(_, _) -> _ as usize;
    GET_PROC_ADDRESS.store(if *slot == windows { 0 } else { *slot }, Ordering::Release);
    let ours = get_proc_address as GetProcAddressFn as usize;
    winhook::pe::pe_patch(slot.cast(), &ours.to_ne_bytes());
}

#[no_mangle]
unsafe extern "system" fn DllMain(_: HMODULE, reason: u32, _: *mut c_void) -> BOOL {
    if reason == DLL_PROCESS_ATTACH {
        attach();
    }
    1
}
