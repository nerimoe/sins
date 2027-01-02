use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{c_void, CStr, CString};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use windows_sys::core::HRESULT;
use windows_sys::Win32::Foundation::{GetLastError, HMODULE, S_OK};
use windows_sys::Win32::System::LibraryLoader::{
    AddDllDirectory, GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
    LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
};

use bus::{Bus, PluginOrder};
use sins_plugin::abi::{Api, Handle, InitFn, RegisterFn, Str, E_FAIL};
use sins_plugin::interface::{self, CInterface};
use sins_plugin::plugin::register;
use sins_plugin::Registrar;
use winhook::dprintf;
use winhook::toml::TomlDoc;

use crate::core::{self, Core, CoreBridge};
use crate::exports::{exported, inspect, Dll};
use crate::host::{Context, Loader, UserData, Version};
use crate::instances::{self, Spec};
use crate::{
    allnet, amdaemon, amvideo, auto, bepinex, clock, config, crackproof, data, devices, display,
    dns, dvd, emulate, frame, game_folder, games, http, keyboard, keychip, launch, legacy, manage,
    manifest, migrate, mux, netenv, patch, pcbid, real, relay, system, system_info, update, vfs,
    webui, windows,
};

/// What a DLL exports that is a plugin of sins.
pub const REGISTER: &str = "sins_plugin_register";

/// A loaded plugin DLL. Never unloaded: it may have threads running, or callbacks in flight.
pub struct Library(HMODULE);

impl Library {
    /// Loads a copy of `path`, so that it can be replaced while it runs. DLLs next to `path` are
    /// found, too. The copy stays, as the DLL is never unloaded.
    pub fn load_copy(path: &Path) -> Result<Self, String> {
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

/// Where the copies of [`Library::load_copy`] are, for this sins. Those of earlier ones are removed,
/// as far as they are not in use.
fn copies() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let all = std::env::temp_dir().join("sins-plugins");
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

/// A table of the functions of sins that the plugin DLL `file` lists in what it exports, in the
/// order of its list. `Err` says why it cannot have them, for the user. All of this is read from
/// the file, so that nothing of a DLL runs that uses a function that is not there, or that is
/// another than it takes it for.
pub fn fits(file: &[u8]) -> Result<Vec<usize>, String> {
    let said = exported(file, interface::EXPORT).and_then(CInterface::read);
    let Some(said) = said else {
        return Err("it does not say what it is in what it exports, as plugins made for an \
                    earlier sins do not: it needs to be updated"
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
            "{what} not say which functions of sins it uses, as plugins made for an earlier sins \
             do not: it needs to be updated"
        ));
    };
    interface::table(&list)
}

/// Lets the plugin DLL at `path` register with `reg`, from a copy that is loaded for it. `Err`
/// says why it does not, and then nothing of the DLL has run unless it is what it registers with
/// that fails.
fn register_dll(path: &Path, reg: *mut Handle) -> Result<(), String> {
    let file = std::fs::read(path).map_err(|e| format!("cannot read it: {e}"))?;
    if !matches!(inspect(&file), Dll::Exports { native: true, .. }) {
        return Err("it is not a 64-bit DLL".into());
    }
    // Never freed: the DLL is never unloaded, and has it for as long as sins runs.
    let api = Vec::leak(fits(&file)?).as_ptr().cast::<Api>();
    let lib = Library::load_copy(path)?;
    let register = unsafe { lib.symbol::<RegisterFn>(REGISTER) }.ok_or("it has no register")?;
    match unsafe { register(api, reg) } {
        S_OK => Ok(()),
        hr => Err(format!("register returned 0x{:08x}", hr as u32)),
    }
}

/// What sins itself makes of `file`: the plugin that registers, if the file is a plugin DLL of sins
/// (it exports [`REGISTER`]) for the functions that this sins has. Else the file is back, for the
/// loaders, with why sins does not load it if it is such a DLL. sins knows the plugins that are
/// made for it as it is; of everything else, a loader may know what to do.
pub fn own(mut file: Unknown) -> Result<Spec, Box<Unknown>> {
    if !file.exports.iter().any(|export| export == REGISTER) {
        return Err(Box::new(file));
    }
    let path = file.path.clone();
    match made_of(&file, |reg| register_dll(&path, reg).map(|()| true)) {
        Made::Plugin(spec) => return Ok(*spec),
        Made::Nothing => file.left(Some("it registers nothing".into())),
        Made::Left(why) => file.left(why),
    }
    Err(Box::new(file))
}

/// What the plugin DLL at `path` registers, from a copy that is loaded but not started: also for
/// a new version of a DLL, before it takes the place of the old one (`sins.exe --check-plugin`).
/// Nothing of a DLL that is not for the functions of this sins is loaded.
pub fn register_copy(path: &Path, order: PluginOrder) -> Result<Spec, String> {
    crate::host::bind();
    own(look(path.to_path_buf(), order)?).map_err(|file| file.why().to_string())
}

/// When a file was last written, and how long it is.
pub type Stamp = Option<(SystemTime, u64)>;

pub fn stamp(path: &Path) -> Stamp {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// The file that a loader has made a plugin of, as it was then. Once it changes, the loaders are
/// asked about it again, and the plugin starts again from what they make of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub path: PathBuf,
    pub stamp: Stamp,
}

/// DLLs that have been replaced for the next start of sins, as they are now: until then, the
/// plugins from them go on as they are, instead of starting again from the new one.
static DEFERRED: Mutex<Vec<(PathBuf, Stamp)>> = Mutex::new(Vec::new());

/// The DLL at `path` is about to be replaced by one with `stamp`, for the next start of sins. Say so
/// before replacing it, so that sins never starts the new one before then.
pub fn defer(path: &Path, stamp: Stamp) {
    let mut deferred = DEFERRED.lock().unwrap();
    deferred.retain(|(p, _)| p != path);
    deferred.push((path.to_path_buf(), stamp));
}

/// The DLL at `path` has not been replaced after all.
pub fn undefer(path: &Path) {
    DEFERRED.lock().unwrap().retain(|(p, _)| p != path);
}

/// Whether the DLL at `path`, as it is at `stamp`, is for the next start of sins.
pub fn deferred(path: &Path, stamp: Stamp) -> bool {
    DEFERRED.lock().unwrap().iter().any(|(p, s)| p == path && *s == stamp)
}

/// A file of the plugins folder. sins makes plugins of the DLLs that are made for it ([`own`]),
/// and loaders are asked about all others.
#[derive(Clone)]
pub struct Unknown {
    path: PathBuf,
    /// The file as it was when it was looked at: once it is another, it is looked at anew.
    stamp: Stamp,
    exports: Vec<String>,
    order: PluginOrder,
    /// For a plugin DLL of sins that sins does not load, why not.
    why: Option<String>,
    /// What it says of itself in what it exports, if it is a DLL that does
    /// ([`sins_plugin::interface`]): sins reads that without running anything of it.
    said: Option<CInterface>,
    /// The loaders that have been asked about it, each as the plugin that it runs as.
    asked: Vec<usize>,
}

impl Unknown {
    #[cfg(test)]
    pub fn for_test(path: impl Into<PathBuf>, exports: Vec<String>) -> Self {
        let order = PluginOrder::external(0, 0);
        let (path, stamp) = (path.into(), None);
        Self { path, stamp, exports, order, why: None, said: None, asked: Vec::new() }
    }

    /// A plugin of sins that no loader takes, which says this of itself in its file.
    #[cfg(test)]
    pub fn plugin_for_test(path: impl Into<PathBuf>, said: CInterface) -> Self {
        let why = Some("it is for another interface".to_string());
        Self { why, said: Some(said), ..Self::for_test(path, vec![REGISTER.into()]) }
    }

    /// A plugin that no loader takes, if it says in its file what it is called and where its
    /// updates are: a later version may be one that a loader does take.
    pub fn updatable(&self) -> Option<instances::Updatable> {
        let said =
            self.said.as_ref().filter(|s| !s.name().is_empty() && !s.update_url().is_empty())?;
        Some(instances::Updatable {
            name: said.name().to_string(),
            version: said.version().to_string(),
            url: said.update_url().to_string(),
            path: self.path.clone(),
            unused: true,
        })
    }

    /// Why it is not used, if no loader takes it.
    pub fn why(&self) -> &str {
        self.why.as_deref().unwrap_or(NO_PLUGIN)
    }

    /// Whether the loader that runs as the plugin `id` has been asked about it; it has now.
    pub fn ask(&mut self, id: usize) -> bool {
        let asked = self.asked.contains(&id);
        if !asked {
            self.asked.push(id);
        }
        asked
    }

    /// Nothing is made of it, because of `why` if that is known: what is said first stays.
    pub fn left(&mut self, why: Option<String>) {
        self.why = self.why.take().or(why);
    }

    pub fn order(&self) -> PluginOrder {
        self.order
    }

    /// What a loader is asked about it with: its path, and then what it exports, in lines.
    pub fn asked(&self) -> String {
        let path = self.path.to_string_lossy().into_owned();
        std::iter::once(path).chain(self.exports.clone()).collect::<Vec<_>>().join("\n")
    }

    /// Others may be anything, so there is no need to mention them.
    pub fn is_dll(&self) -> bool {
        self.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("dll"))
    }

    pub fn file_name(&self) -> String {
        file_name(&self.path)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// What is made of a file of the plugins folder, by sins or by a loader.
pub enum Made {
    Plugin(Box<Spec>),
    /// A loader knows the file and makes nothing of it on purpose: nobody else is asked.
    Nothing,
    /// Nothing is made of it here, and others may know what to do with it. sins says why it does
    /// not load a plugin DLL of its own.
    Left(Option<String>),
}

unsafe fn text(s: Str) -> String {
    match s.is_null() {
        true => String::new(),
        false => CStr::from_ptr(s).to_string_lossy().into_owned(),
    }
}

/// What a plugin has registered: what it says of itself, and how it starts.
#[derive(Default)]
struct Registered {
    manifest: String,
    init: Option<(InitFn, UserData)>,
}

/// `Api::add_plugin`: `reg` is the [`Registered`] that whoever registers was called with.
pub(crate) unsafe extern "C" fn add_plugin(
    reg: *mut Handle,
    manifest: Str,
    init: Option<InitFn>,
    init_data: *mut c_void,
) -> HRESULT {
    // One plugin is registered at a time, and it can start.
    let (Some(state), Some(init)) = (reg.cast::<Registered>().as_mut(), init) else {
        return E_FAIL;
    };
    if state.init.is_some() {
        return E_FAIL;
    }
    state.manifest = text(manifest);
    state.init = Some((init, UserData(init_data)));
    S_OK
}

/// The plugin that `state` has, which comes from `file`.
fn spec_from_state(order: PluginOrder, file: String, state: Registered) -> Result<Spec, String> {
    let (init, init_data) = state.init.ok_or("it has no init")?;
    let said = manifest::read(&state.manifest)?;
    if parse_version(&said.min_sins) > crate::host::SINS_VERSION {
        return Err(format!("it needs sins {} or newer", said.min_sins));
    }
    let file = if file.is_empty() { said.name.clone() } else { file };
    for key in &said.unknown {
        dprintf!("Plugins: {file} says '{key}' of itself, which this sins does not know\n");
    }
    Ok(Spec {
        order,
        file,
        name: said.name,
        copy_of: None,
        settings: said.settings.into(),
        version: said.version,
        min_sins: said.min_sins,
        provides: said.provides,
        uses: said.uses,
        resident: said.resident,
        update_url: said.update_url,
        category: said.category,
        source: None,
        init,
        init_data,
    })
}

fn collect_registration(
    order: PluginOrder,
    file: String,
    run: impl FnOnce(*mut Handle) -> HRESULT,
) -> Result<Spec, String> {
    let mut state = Registered::default();
    let hr = run((&raw mut state).cast());
    if hr != S_OK {
        return Err(format!("register returned 0x{:08x}", hr as u32));
    }
    spec_from_state(order, file, state)
}

/// How to start a plugin that is part of this program.
pub fn builtin_spec(register: impl FnOnce(&mut Registrar<'_>)) -> Spec {
    collect_builtin(PluginOrder::builtin(0, 0), register)
}

pub(crate) fn collect_builtin(
    order: PluginOrder,
    register: impl FnOnce(&mut Registrar<'_>),
) -> Spec {
    crate::host::bind();
    collect_registration(order, String::new(), |reg| {
        let mut reg = unsafe { Registrar::from_raw(reg) };
        register(&mut reg);
        reg.finish()
    })
    .expect("built-in plugin registration failed")
}

/// What the plugin DLL `file` says of itself in what it exports, read from the file.
fn said(file: &[u8]) -> Option<CInterface> {
    exported(file, interface::EXPORT).and_then(CInterface::read)
}

/// `spec` with what the DLL says of itself in what it exports: its name, its version and where
/// its updates are. sins reads them there without running anything of the DLL, so that is where
/// they are said; what it registers may say them too, and then the same.
fn identified(mut spec: Spec, said: &CInterface) -> Result<Spec, String> {
    if said.name().is_empty() {
        return Err("it does not say its name in what it exports".into());
    }
    let same = |what: &str, registered: &mut String, exported: &str| {
        if registered.is_empty() {
            *registered = exported.to_string();
        }
        match registered == exported {
            true => Ok(()),
            false => Err(format!(
                "it registers with the {what} '{registered}', and says '{exported}' in what it \
                 exports"
            )),
        }
    };
    same("name", &mut spec.name, said.name())?;
    same("version", &mut spec.version, said.version())?;
    same("update address", &mut spec.update_url, said.update_url())?;
    Ok(spec)
}

/// What whoever `ask` calls makes of `file`, with what it is called with (`Api::add_plugin`): it
/// says whether it has made something of the file, or why it makes nothing of it. The
/// plugin has what the file says of itself in what it exports, if it does, and the file as the
/// one that it is from.
pub(crate) fn made_of(
    file: &Unknown,
    ask: impl FnOnce(*mut Handle) -> Result<bool, String>,
) -> Made {
    let stamp = file.stamp;
    let mut state = Registered::default();
    match ask((&raw mut state).cast()) {
        Ok(true) => {}
        Ok(false) => return Made::Left(None),
        Err(why) => return Made::Left(Some(why)),
    }
    if state.init.is_none() {
        return Made::Nothing;
    }
    let spec = spec_from_state(file.order, file_name(&file.path), state);
    let spec = spec.and_then(|spec| match &file.said {
        Some(said) => identified(spec, said),
        // Where updates are counts as the file says it, which sins reads without running it.
        None => Ok(Spec { update_url: String::new(), ..spec }),
    });
    match spec {
        Ok(spec) => {
            let source = Some(Source { path: file.path.clone(), stamp });
            Made::Plugin(Box::new(Spec { source, ..spec }))
        }
        Err(why) => Made::Left(Some(why)),
    }
}

/// Asks a loader whether it can make a plugin out of a file.
pub fn load_hosted(loader: &Loader, file: &Unknown) -> Made {
    let Ok(said) = CString::new(file.asked()) else {
        return Made::Left(None);
    };
    made_of(file, |reg| {
        // As every call into a plugin: not once it stops, and it does not stop meanwhile.
        let Some(_entered) = loader.plugin.enter() else {
            return Ok(false);
        };
        let hr = unsafe { (loader.callback)(loader.user_data.get(), said.as_ptr(), reg) };
        Ok(hr == S_OK)
    })
}

pub(crate) fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

pub fn parse_version(text: &str) -> Version {
    let mut parts = text.split('.').map(|part| part.parse().unwrap_or(0));
    let mut next = || parts.next().unwrap_or(0);
    (next(), next(), next())
}

/// Says why a plugin should not run here, if so.
pub fn objection(context: &Context, plugin: &Spec) -> Option<String> {
    objection_by(plugin, &context.doc())
}

/// Whether the player wants `plugin`: `enable` of its section, else of one that its name is under,
/// else what it says itself.
pub fn enabled(plugin: &Spec, doc: &TomlDoc) -> bool {
    let mut wanted = plugin
        .settings
        .iter()
        .find(|s| s.key == "enable")
        .and_then(|s| match s.default {
            Some(winhook::toml::TomlValue::Bool(b)) => Some(b),
            _ => None,
        })
        .unwrap_or(true);
    let mut prefix = String::new();
    for seg in plugin.name.split('.') {
        if !prefix.is_empty() {
            prefix.push('.');
        }
        prefix.push_str(seg);
        wanted = doc.get_bool(&format!("{prefix}.enable"), wanted);
    }
    wanted
}

/// Why a plugin is off that the user has turned off, or that is off until it is turned on.
pub(crate) const DISABLED: &str = "it is disabled";

pub(crate) fn objection_by(plugin: &Spec, doc: &TomlDoc) -> Option<String> {
    let valid = !plugin.name.is_empty()
        && !plugin.name.contains(' ')
        && plugin.name.split('.').all(|seg| !seg.is_empty());
    if !valid {
        return Some(format!("'{}' is not a valid name", plugin.name));
    }
    // `[sins.*]` are the settings of sins itself.
    if plugin.order.external && config::is_core(&plugin.name) {
        return Some(format!("the name '{}' belongs to sins itself", plugin.name));
    }
    if !enabled(plugin, doc) {
        return Some(DISABLED.into());
    }
    None
}

/// Everything in the plugins folder `dir`, by name.
pub fn files(dir: &Path) -> Vec<PathBuf> {
    let Ok(dir) = std::path::absolute(dir) else {
        return Vec::new();
    };
    let entries = std::fs::read_dir(&dir).into_iter().flatten().flatten();
    let mut paths: Vec<PathBuf> = entries.map(|e| e.path()).filter(|p| p.is_file()).collect();
    paths.sort_by_key(|p| p.to_string_lossy().to_lowercase());
    paths
}

/// What is said of a DLL that no loader takes.
pub const NO_PLUGIN: &str =
    "it is not a plugin; a DLL for the game itself goes into the folder 'game' next to this one";

/// The file at `path` in the plugins folder, for the loaders to be asked about, or `Err` with
/// why it is nothing that can be used. `order` is its place among the files, which the plugins
/// from it have among plugins.
pub fn look(path: PathBuf, order: PluginOrder) -> std::result::Result<Unknown, String> {
    // Before it is read: what is written after that is another file to whoever compares.
    let stamp = stamp(&path);
    let is_dll = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("dll"));
    let bytes = if is_dll { std::fs::read(&path).unwrap_or_default() } else { Vec::new() };
    let exports = match is_dll {
        true => match inspect(&bytes) {
            Dll::Exports { names, .. } => names,
            Dll::Invalid => return Err("it is not a DLL".to_string()),
        },
        false => Vec::new(),
    };
    let said = said(&bytes);
    Ok(Unknown { path, stamp, exports, order, why: None, said, asked: Vec::new() })
}

/// The files of the plugins folder as they were when sins looked at them, and those among them
/// that were no use as they were, which may have been half written.
#[derive(Default)]
pub struct Seen {
    pub files: BTreeMap<PathBuf, Stamp>,
    pub useless: BTreeSet<PathBuf>,
}

/// Looks at everything in the plugins folder, which has `files`: the plugins that sins makes of
/// them itself, and the files that loaders may know.
fn scan(files: &[PathBuf]) -> (Vec<Spec>, Vec<Unknown>, Seen) {
    let (mut plugins, mut unknown, mut seen) = (Vec::new(), Vec::new(), Seen::default());
    for (position, path) in files.iter().enumerate() {
        seen.files.insert(path.clone(), stamp(path));
        match look(path.clone(), PluginOrder::external(0, position)).map(own) {
            Ok(Ok(plugin)) => plugins.push(plugin),
            Ok(Err(file)) => unknown.push(*file),
            Err(why) => {
                dprintf!("Plugins: {} is not used: {why}\n", file_name(path));
                seen.useless.insert(path.clone());
            }
        }
    }
    (plugins, unknown, seen)
}

/// The plugins that are part of sins, in no particular order: what starts when is only a matter of the
/// services they use.
fn builtin() -> impl Iterator<Item = fn(&mut Registrar<'_>)> {
    let all: [&[fn(&mut Registrar<'_>)]; 12] = [
        &[
            register::<core::Sins>,
            register::<auto::Auto>,
            register::<update::Updater>,
            register::<crackproof::CrackProof>,
            register::<bepinex::BepInEx>,
            register::<game_folder::GameFolder>,
            register::<patch::Patch>,
            register::<devices::DeviceTable>,
            register::<launch::Launch>,
            register::<amdaemon::Amdaemon>,
            register::<dns::Dns>,
            register::<netenv::Netenv>,
            register::<keychip::Keychip>,
            register::<system_info::SystemInfo>,
            register::<system::System>,
            register::<amvideo::Amvideo>,
            register::<allnet::Allnet>,
            register::<pcbid::Pcbid>,
            register::<clock::Clock>,
            register::<display::DisplayPlugin>,
            register::<dvd::Dvd>,
            register::<windows::Windows>,
            register::<vfs::Vfs>,
        ],
        frame::ALL,
        mux::ALL,
        &emulate::ALL,
        &games::ALL,
        &keyboard::ALL,
        &real::ALL,
        &relay::ALL,
        &http::ALL,
        webui::ALL,
        &migrate::ALL,
        &[legacy::register, data::register],
    ];
    all.into_iter().flatten().copied()
}

/// sins, as far as plugins are concerned.
#[derive(Clone, Copy)]
pub struct Host {
    context: &'static Context,
    config: &'static Path,
    bridge: &'static Arc<CoreBridge>,
}

impl Host {
    /// Reads the settings. Plugins wait for [`Self::start`].
    pub fn new(bus: &'static Bus, core: Core) -> Self {
        let config: &'static Path = Box::leak(core.config.clone().into_boxed_path());
        let bridge: &'static Arc<CoreBridge> =
            Box::leak(Box::new(Arc::new(CoreBridge::new(core).on(bus))));
        let context: &'static Context =
            Box::leak(Box::new(Context::new(bus, Arc::new(TomlDoc::default()))));
        let settled_bridge = Arc::clone(bridge);
        context.set_on_settled(move |ctx| {
            let lang = config::language(&ctx.doc().get_str("sins.language", ""));
            settled_bridge.settings_unused(&ctx.instances.unused(ctx));
            settled_bridge.settings_dropped(&ctx.instances.dropped(ctx));
            settled_bridge.settings_declared(&ctx.instances.declared(lang));
            settled_bridge.plugins_updatable(&ctx.instances.updatable());
        });
        let host = Self { context, config, bridge };
        host.read();
        host
    }

    /// A file that cannot be read now is read when it can be, as one that has changed.
    fn read(&self) {
        let _ = config::reload(self.context, self.config);
    }

    /// The settings as they are now.
    pub fn doc(&self) -> Arc<TomlDoc> {
        self.context.doc()
    }

    /// The settings of the plugin `name` as it gets them, with defaults where the config has none.
    pub fn settings_of(&self, name: &str) -> TomlDoc {
        let values = self.context.instances.settings_of(self.context, name).unwrap_or_default();
        TomlDoc::from_entries(values)
    }

    /// Lets plugins tell a process with the hook what it needs to know, before it asks.
    pub fn handshake(&self) {
        // The game learns its devices now, and for good. Plugins hear of it with everything
        // in place that was on its way, and what they do for it is in place too by the time the
        // game is told what it has.
        self.context.instances.quiesce(self.context);
        {
            let _follows = bus::Following::begin();
            self.bridge.handshake();
        }
        self.context.instances.quiesce(self.context);
    }

    /// Tells plugins that a process with the hook has read its settings.
    pub fn hook_ready(&self) {
        self.bridge.hook_ready();
    }

    /// Tells plugins that a process with the hook has written to a file that they watch.
    pub fn file_written(&self, path: &str) {
        self.bridge.file_written(path);
    }

    /// What a process with the hook gets: the settings of `sins`, and what plugins say of the
    /// cabinet, such as its DIP switches.
    pub fn hook_settings(&self) -> TomlDoc {
        let values = self.context.instances.settings_of(self.context, "sins").unwrap_or_default();
        TomlDoc::from_entries(self.bridge.hook_settings(values))
    }

    /// Loads all built-in plugins and those in the plugins folder, and starts those that can run.
    /// From then on they follow changes of the settings, and files that come into the folder are
    /// taken like those that were there.
    pub fn start(&self) {
        let context = self.context;
        // Whoever waits for plugins, such as the game, waits for all of them.
        let _changing = context.changing();
        let folder = self.bridge.plugins_dir(&self.doc().get_str("sins.plugins", ""));
        let folder = std::path::absolute(&folder).unwrap_or(folder);
        dprintf!("Plugins: looking in {}\n", folder.display());
        // As it is before any plugin runs: what comes later is taken when it comes.
        let (mut plugins, unknown, seen) = scan(&files(&folder));
        for (position, register) in builtin().enumerate() {
            let spec = if position == 0 {
                core::spec(PluginOrder::builtin(0, position), Arc::clone(self.bridge))
            } else {
                collect_builtin(PluginOrder::builtin(0, position), register)
            };
            plugins.push(spec);
        }
        // Like `sins`, more than a plugin of its own: it can see and change the settings of all.
        let position = plugins.len();
        let config = self.config;
        plugins.push(webui::settings_page(PluginOrder::builtin(0, position), move |request| {
            manage::answer(context, config, request)
        }));
        context.instances.add(plugins);
        context.instances.add_unknown(unknown);
        context.instances.configure_quietly(context);
        // Plugins may write the file as they start, such as `auto`, also for what they hear of
        // each other then, which they hear now. Nothing runs the game yet, so everything may
        // change.
        context.tell_said_so_far();
        context.instances.quiesce(context);
        if stamp(self.config) != context.config_read() {
            self.read();
            context.instances.configure_quietly(context);
        }
        context.instances.complain(context);
        if !self.config.exists() {
            dprintf!("Config: there is no {}, using defaults\n", self.config.display());
        }
        for (file, why) in context.instances.unknown_files() {
            dprintf!("Plugins: {file} is not used: {why}\n");
        }

        context.bus.log_handlers();
        instances::watch(context, self.config.to_path_buf(), folder, seen);
    }

    /// Lets plugins clean up before sins exits.
    pub fn stop(&self) {
        self.context.instances.stop_all(self.context);
    }

    #[cfg(test)]
    pub(crate) fn context(&self) -> &'static Context {
        self.context
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plugin(name: &str) -> Spec {
        builtin_spec(|reg| {
            reg.name(name);
            reg.on_init(|_| Ok(()));
        })
    }

    /// A plugin says from which sins on it runs, and one that is for a later sins is not taken:
    /// like a DLL that uses a function that is not there, it may come back as an update.
    #[test]
    fn a_plugin_that_needs_a_later_sins_is_not_taken() {
        crate::host::bind();
        let registered = |min_sins: &str| {
            collect_registration(PluginOrder::external(0, 0), "x.dll".into(), |reg| {
                let mut reg = unsafe { Registrar::from_raw(reg) };
                reg.name("x").min_sins(min_sins);
                reg.on_init(|_| Ok(()));
                reg.finish()
            })
        };
        assert_eq!(registered("99.0.0").err().as_deref(), Some("it needs sins 99.0.0 or newer"));
        assert_eq!(registered(env!("CARGO_PKG_VERSION")).map(|spec| spec.name), Ok("x".into()));
        assert!(registered("").is_ok());
    }

    /// Users read about every setting that is written to their config, in their language.
    #[test]
    fn built_in_settings_are_told_about_in_every_language() {
        use crate::config::Level;
        let (mut missing, mut checked) = (Vec::new(), 0);
        for register in builtin() {
            let spec = collect_builtin(PluginOrder::builtin(0, 0), register);
            let shown = spec.settings.iter().filter(|s| s.level != Level::Hidden && s.key != "*");
            for setting in shown.filter(|s| s.default.is_some() || s.kind == crate::config::SECTION)
            {
                let text = |lang: &str| setting.texts.iter().find(|t| t.lang == lang);
                let any_doc = setting.texts.iter().any(|t| !t.doc.is_empty());
                checked += 1;
                for lang in ["en", "zh", "ja"] {
                    let ok = text(lang)
                        .is_some_and(|t| !t.name.is_empty() && (!any_doc || !t.doc.is_empty()));
                    if !ok {
                        missing.push(format!("{}.{} {lang}", spec.name, setting.key));
                    }
                }
            }
        }
        assert_eq!(missing, [] as [String; 0]);
        assert!(checked > 80, "{checked}");
    }

    #[test]
    fn namespace_enable_cascades_and_allows_child_override() {
        let check = |p: &Spec, cfg: &str| {
            let doc = TomlDoc::parse(cfg);
            objection_by(p, &doc).is_none()
        };
        let p_nfc = plugin("emulate.nfc");
        let p_io4 = plugin("emulate.io4");
        let p_nested = plugin("emulate.ext.nfc");
        let p_other = plugin("game.mai2");

        // Disabled at parent namespace cascades to all descendants.
        let cfg = "[emulate]\nenable = false\n";
        assert!(!check(&p_nfc, cfg));
        assert!(!check(&p_io4, cfg));
        assert!(!check(&p_nested, cfg));
        assert!(check(&p_other, cfg));

        // Child re-enable overrides parent disable; sibling remains disabled.
        let cfg = "[emulate]\nenable = false\n[emulate.nfc]\nenable = true\n";
        assert!(check(&p_nfc, cfg));
        assert!(!check(&p_io4, cfg));

        // Intermediate namespace disable cascades to its subtree only.
        let cfg = "[emulate.ext]\nenable = false\n";
        assert!(!check(&p_nested, cfg));
        assert!(check(&p_nfc, cfg));

        // Invalid dotted names are rejected.
        assert!(!check(&plugin(".leading"), ""));
        assert!(!check(&plugin("trailing."), ""));
        assert!(!check(&plugin("empty..seg"), ""));
    }
}
