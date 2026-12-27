//! Loads the plugin DLLs of srs: the files of the plugins folder that export
//! `srs_plugin_register`.
//!
//! It is a loader as any plugin can be one (`Ctx::add_loader`), asked about the files as `legacy`
//! is, which runs the IO DLLs of segatools: srs itself loads no DLL. Such a DLL says in its file
//! which functions of srs it uses, each by its name and what it is
//! ([`srs_plugin::interface`]). This reads that before anything of the DLL runs, and leaves the
//! file if it does not have them all, with the reason. Else it loads a copy of the DLL, so that
//! the file can be replaced while the plugin runs, and calls what the DLL exports to register,
//! with a table of those functions in the order of the list and with what the loader was called
//! with.
//!
//! What runs plugins that were built for an srs before this one is a loader beside this, which
//! gives such a DLL its functions as they were then.

use std::ffi::CString;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use bus::PluginOrder;
use srs_plugin::abi::{Api, Handle, RegisterFn};
use srs_plugin::interface::{self, CInterface};
use srs_plugin::{Ctx, Plugin, Result};
use windows_sys::Win32::Foundation::{GetLastError, HMODULE, S_OK};
use windows_sys::Win32::System::LibraryLoader::{
    AddDllDirectory, GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
    LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
};

use crate::exports::{exported, inspect, Dll};
use crate::instances::Spec;
use crate::loader::{self, file_name, Made};

/// What a DLL exports that is a plugin of srs.
pub const REGISTER: &str = "srs_plugin_register";

pub struct Native;

impl Plugin for Native {
    const NAME: &'static str = "native";
    const CATEGORY: srs_plugin::Category = srs_sega::category::SRS;
    type Config = ();
    type Uses = ();

    fn start(ctx: Ctx, (): (), (): ()) -> Result<Self> {
        ctx.add_loader(|file, reg| {
            if !file.has_export(REGISTER) {
                return false;
            }
            match register(file.path(), reg.as_raw()) {
                Ok(()) => true,
                Err(why) => {
                    reg.leave(why);
                    false
                }
            }
        })?;
        Ok(Self)
    }
}

/// A loaded plugin DLL. Never unloaded: it may have threads running, or callbacks in flight.
pub struct Library(HMODULE);

impl Library {
    /// Loads a copy of `path`, so that it can be replaced while it runs. DLLs next to `path` are
    /// found, too. The copy stays, as the DLL is never unloaded.
    pub fn load_copy(path: &Path) -> std::result::Result<Self, String> {
        static COPIES: AtomicUsize = AtomicUsize::new(0);
        static FOLDERS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
        let dir = copies();
        std::fs::create_dir_all(&dir).map_err(|e| format!("cannot copy it: {e}"))?;
        let n = COPIES.fetch_add(1, Ordering::SeqCst);
        let copy = dir.join(format!("{n}-{}", file_name(path)));
        std::fs::copy(path, &copy).map_err(|e| format!("cannot copy it: {e}"))?;
        if let Some(folder) = path.parent() {
            let mut folders = FOLDERS.lock().unwrap();
            if !folders.iter().any(|f| f == folder) {
                let wide: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
                unsafe { AddDllDirectory(wide.as_ptr()) };
                folders.push(folder.to_path_buf());
            }
        }
        let wide: Vec<u16> = copy.as_os_str().encode_wide().chain([0]).collect();
        let flags = LOAD_LIBRARY_SEARCH_DEFAULT_DIRS | LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR;
        let module = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), flags) };
        if module.is_null() {
            let code = unsafe { GetLastError() };
            return Err(format!(
                "cannot load it: {}",
                std::io::Error::from_raw_os_error(code as i32)
            ));
        }
        Ok(Self(module))
    }

    /// # Safety
    /// `F` must be the function pointer type of the exported symbol.
    pub unsafe fn symbol<F: Copy>(&self, name: &str) -> Option<F> {
        const { assert!(std::mem::size_of::<F>() == std::mem::size_of::<usize>()) };
        let c_name = CString::new(name).ok()?;
        let address = GetProcAddress(self.0, c_name.as_ptr().cast())?;
        Some(std::mem::transmute_copy(&address))
    }
}

/// Where the copies of [`Library::load_copy`] are, for this srs. Those of earlier ones are removed,
/// as far as they are not in use.
fn copies() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let all = std::env::temp_dir().join("srs-plugins");
        let stale = std::time::Duration::from_secs(60);
        for old in std::fs::read_dir(&all).into_iter().flatten().flatten() {
            let expired = old
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| t.elapsed().is_ok_and(|d| d > stale));
            if expired {
                let _ = std::fs::remove_dir_all(old.path());
            }
        }
        all.join(std::process::id().to_string())
    })
    .clone()
}

/// A table of the functions of srs that the plugin DLL `file` lists in what it exports, in the
/// order of its list. `Err` says why it cannot have them, for the user. All of this is read from
/// the file, so that nothing of a DLL runs that uses a function that is not there, or that is
/// another than it takes it for.
pub fn fits(file: &[u8]) -> std::result::Result<Vec<usize>, String> {
    let said = exported(file, interface::EXPORT).and_then(CInterface::read);
    let Some(said) = said else {
        return Err("it does not say what it is in what it exports, as plugins made for an \
                    earlier srs do not: it needs to be updated"
            .into());
    };
    let list = exported(file, interface::FUNCTIONS_EXPORT).and_then(|at| said.read_functions(at));
    let Some(list) = list else {
        let what = match (said.name(), said.version()) {
            ("", _) => "it does".to_string(),
            (name, "") => format!("it is {name}, which does"),
            (name, version) => format!("it is {name} {version}, which does"),
        };
        return Err(format!(
            "{what} not say which functions of srs it uses, as plugins made for an earlier srs \
             do not: it needs to be updated"
        ));
    };
    interface::table(&list)
}

/// Lets the plugin DLL at `path` register with `reg`, from a copy that is loaded for it. `Err`
/// says why it does not, and then nothing of the DLL has run unless it is what it registers with
/// that fails.
fn register(path: &Path, reg: *mut Handle) -> std::result::Result<(), String> {
    let file = std::fs::read(path).map_err(|e| format!("cannot read it: {e}"))?;
    if !matches!(inspect(&file), Dll::Exports { native: true, .. }) {
        return Err("it is not a 64-bit DLL".into());
    }
    // Never freed: the DLL is never unloaded, and has it for as long as srs runs.
    let api = Vec::leak(fits(&file)?).as_ptr().cast::<Api>();
    let lib = Library::load_copy(path)?;
    let register = unsafe { lib.symbol::<RegisterFn>(REGISTER) }.ok_or("it has no register")?;
    match unsafe { register(api, reg) } {
        S_OK => Ok(()),
        hr => Err(format!("register returned 0x{:08x}", hr as u32)),
    }
}

/// What the plugin DLL at `path` registers, from a copy that is loaded but not started: for
/// `srs.exe --check-plugin`, which asks this of a new version of a DLL before it takes the place
/// of the old one. No plugin runs there, so this loader is asked as it is.
pub fn register_copy(path: &Path, order: PluginOrder) -> std::result::Result<Spec, String> {
    crate::host::bind();
    let file = loader::look(path.to_path_buf(), order)?;
    match loader::made_of(&file, |reg| register(path, reg).map(|()| true)) {
        Made::Plugin(spec) => Ok(*spec),
        Made::Nothing => Err("it registers nothing".into()),
        Made::Left(why) => Err(why.unwrap_or_else(|| file.why().to_string())),
    }
}
