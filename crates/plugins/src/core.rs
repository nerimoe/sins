//! The service `sins`: what sins.exe itself knows, for plugins such as `launch` and `auto`. Its
//! settings, `[sins.*]`, are for the hook in the game.
//!
//! - `State`: `config`, `plugins`, `version`, `commit`, `command`, `hooks` and `dlls` (one per
//!   line), `debug` (`1` or nothing), `describe` (`1` when sins only says what plugins say, and starts
//!   nothing)
//! - `State`: `exit`, with a `u32` exit code (`MergeMode::Latest`)
//! - `State`: `sins.hook.ready`, when a process with the hook has read its settings (`MergeMode::Latest`)
//! - `State`: `language` of what sins writes to the config, e.g. `zh`
//! - `State`: `game`, `game_id` and `platform_id`, what the cabinet is of: the family of the game
//!   (such as `mai2`), its ID and the kind of cabinet. Each is what `[sins.platform]` says, or else
//!   what the plugin of a game proposes, empty if there is neither. sins itself does not know what
//!   any of them means, and no plugin runs or not by them
//! - `State`: `platform.game`, `platform.game_id` and `platform.platform_id`, what `[sins.platform]`
//!   itself says of them, empty where it says nothing: plugins of games go by the first
//! - `State`: `proposed.game`, `proposed.game_id` and `proposed.platform_id`, which the plugin of
//!   a game sets while it takes the game for its own, see `sins_plugin::game`. Of several, the
//!   plugin loaded last counts, and sins says so
//! - `State`: `game_version`, such as `2.55.00`, set by whoever knows the game, such as its
//!   plugin. Not set if nobody does
//! - `State`: `registry` (`MergeMode::Keyed`), values that games find in the registry of Windows in
//!   place of what is really there, one per line, see `sins_plugin::sins::RegValue`. The hook gets
//!   them when a game starts, and knows none by itself
//! - `State`: `paths` (`MergeMode::Keyed`), where games find files and folders instead of where
//!   they look, one `<from> <to>` per line, see `Sins::set_paths`. The same goes for them
//! - `State`: `names` (`MergeMode::Keyed`), where the names that games look up lead instead, one
//!   `<name> <where>` per line, see `Sins::set_names`. The same goes for them
//! - `State`: `addresses` (`MergeMode::Keyed`), where connections of games to an address go instead,
//!   one `<from> <to>` per line, see `Sins::set_addresses`. The same goes for them
//! - `State`: `certificates` (`MergeMode::Keyed`), root certificates that games trust besides those
//!   that Windows does, one per line (DER, in base64), see `Sins::set_certificates`. The same goes
//!   for them
//! - `State`: `ignored` (`MergeMode::Latest`), the sources that states do not hear, one
//!   `<state> <plugin> [<label>]` per line, see [`bus::Ignore`]. Those of every plugin count, and
//!   at once
//! - `State`: `network` (`MergeMode::Keyed`), the network that games believe the PC to be in, see
//!   `Sins::set_network`. The same goes for it
//! - `State`: `pc` (`MergeMode::Keyed`), what else the PC is like to games: its name, its time and
//!   what they may do to it, see `Sins::set_pc`. The same goes for it
//! - `State`: `functions` (`MergeMode::Keyed`), what functions of DLLs answer games, see
//!   `Sins::set_functions`. The same goes for them
//! - `State`: `sins.settings.declared`, what running plugins say about their settings: a TOML array
//!   of `[key, [default], comment]` for settings, or `[key, [], comment]` for those without a default,
//!   and `[table, comment]` for sections (`MergeMode::Latest`)
//! - `State`: `sins.settings.unused`, the keys of the config that nothing uses, and
//!   `sins.settings.dropped`, those that are to be removed from it, one per line: set before
//!   `sins.settings.declared`, for whoever writes the config
//! - `Hook`: `tables`, which changes those above that games get as all plugins together have them, before a game
//!   gets them: lines of `<table> <line>`, see `Sins::on_tables`
//! - `Hook`: `handshake`, run when a process with the hook connects, before it learns its devices
//!   and settings, for those who tell it something then, such as `devices`
//! - `State`: `setup`, `1` if sins was started to set it up and not to play (`sins.exe --setup`)
//! - `State`: `dipsw.1` to `dipsw.8`, the DIP switches of the cabinet, `[1]` for on and `[0]` for
//!   off. Plugins that know the cabinet set them; the plugin `system` gives them to the game when it
//!   connects, so a change applies the next time the game starts, as on a real cabinet. Unset ones
//!   are off, but for switch 1, which is on.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};

use sins_plugin::settings::{Config as _, Section};
use sins_plugin::sins::{Tables, UNUSED};
use sins_plugin::{config, Ctx, Hook, MergeMode, Plugin, Result, State, Update};
use winhook::dprintf;
use winhook::toml::TomlValue;

use crate::config;
use crate::instances::{Declared, Spec, Updatable};

/// What sins.exe was started with.
#[derive(Clone, Default)]
pub struct Core {
    pub config: PathBuf,
    /// Where plugins are unless the config or `SINS_PLUGINS` say otherwise: `sins\plugins` next to
    /// sins.exe.
    pub plugins: PathBuf,
    pub version: String,
    pub commit: String,
    /// What to start, from the command line. Empty for whatever the config says.
    pub command: String,
    /// The DLLs that connect a process to sins, one for each kind of process (x64 and x86).
    pub hooks: Vec<String>,
    /// More DLLs to load into every process.
    pub dlls: Vec<String>,
    pub debug: bool,
    /// Only to say what plugins say, see `sins.exe --describe`. Nothing is started.
    pub describe: bool,
    /// Not to play but to set sins up, see `sins.exe --setup`: no game is started.
    pub setup: bool,
    /// Ends sins with an exit code.
    pub exit: Option<Arc<dyn Fn(u32) + Send + Sync>>,
}

/// The folder of plugins. In one of sins, as MelonLoader and others have a `plugins`, too.
pub const PLUGINS: &str = r"sins\plugins";

/// The DIP switches there are.
pub const DIPSW: u8 = 8;

static HOOKS: RwLock<Vec<String>> = RwLock::new(Vec::new());

/// Where plugins are: `SINS_PLUGINS`, else `setting` (`[sins] plugins`), else next to sins.exe.
pub(crate) fn plugins(core: &Core, setting: &str) -> PathBuf {
    if let Some(dir) = std::env::var_os("SINS_PLUGINS") {
        return dir.into();
    }
    if !setting.trim().is_empty() {
        return setting.trim().into();
    }
    if !core.plugins.as_os_str().is_empty() {
        return core.plugins.clone();
    }
    PLUGINS.into()
}

/// The x86 hook, which also hosts x86 DLLs of segatools.
pub(crate) fn x86_hook() -> Option<PathBuf> {
    let hooks = HOOKS.read().unwrap();
    hooks
        .iter()
        .find(|hook| winhook::pe::Arch::of_dll(hook) == Some(winhook::pe::Arch::X86))
        .map(PathBuf::from)
}

pub(crate) fn set_hooks(hooks: &[String]) {
    if !hooks.is_empty() {
        *HOOKS.write().unwrap() = hooks.to_vec();
    }
}

/// What plugins tell games of the cabinet: a state of `sins` each, which a game gets as it starts.
const TABLES: [&str; 10] = [
    "registry",
    "paths",
    "names",
    "addresses",
    "certificates",
    "network",
    "pc",
    "functions",
    "watched",
    "d3d9",
];

struct SinsHandles {
    hook_ready: State,
    file_written: State,
    settings_declared: State,
    settings_unused: State,
    settings_dropped: State,
    /// One for each of [`TABLES`].
    said: [State; TABLES.len()],
    updatable: State,
    handshake: Hook,
    tables: Hook,
}

/// Bridge between the host and the running `sins` plugin's SDK handles.
pub(crate) struct CoreBridge {
    core: Core,
    handles: Mutex<Option<SinsHandles>>,
    /// Where plugins meet. Without it nothing is ignored, see [`Self::ignore`].
    bus: Option<&'static bus::Bus>,
}

impl CoreBridge {
    pub(crate) fn new(core: Core) -> Self {
        set_hooks(&core.hooks);
        Self { core, handles: Mutex::default(), bus: None }
    }

    pub(crate) fn on(mut self, bus: &'static bus::Bus) -> Self {
        self.bus = Some(bus);
        self
    }

    /// Tells the bus which sources states do not hear, from the lines of `ignored`.
    fn ignore(&self, lines: &[String]) {
        let Some(bus) = self.bus else { return };
        let mut rules = Vec::new();
        for line in lines {
            let mut words = line.split_whitespace();
            let (Some(state), Some(plugin)) = (words.next(), words.next()) else {
                if !line.trim().is_empty() {
                    dprintf!(
                        "sins: '{line}' names no source to ignore: <state> <plugin> [<label>]\n"
                    );
                }
                continue;
            };
            let label: Vec<&str> = words.collect();
            let rule = bus::Ignore {
                state: state.into(),
                plugin: plugin.into(),
                label: (!label.is_empty()).then(|| label.join(" ")),
            };
            if !rules.contains(&rule) {
                rules.push(rule);
            }
        }
        if bus.ignored() != rules {
            bus.set_ignored(rules);
        }
    }

    pub(crate) fn plugins_dir(&self, setting: &str) -> PathBuf {
        plugins(&self.core, setting)
    }

    /// Lets plugins tell a process with the hook what it needs to know, before it asks.
    pub(crate) fn handshake(&self) {
        let hook = self.handles.lock().unwrap().as_ref().map(|h| h.handshake);
        if let Some(hook) = hook {
            hook.run(&[]);
        }
    }

    /// What a process with the hook gets: the settings of `sins`, and what plugins say of the
    /// cabinet.
    pub(crate) fn hook_settings(&self, mut settings: config::Values) -> config::Values {
        let handles = self.handles.lock().unwrap();
        let said = handles.as_ref().map(|h| (h.said.clone(), h.tables));
        drop(handles);
        // One thing per line. Some plugins change what others say.
        if let Some((states, hook)) = said {
            let mut tables = Tables::default();
            for (name, state) in TABLES.iter().zip(&states) {
                let text = state.value(|v| String::from_utf8_lossy(v.unwrap_or(&[])).into_owned());
                for line in text.lines().filter(|l| !l.trim().is_empty()) {
                    tables.push(name, line);
                }
            }
            if !hook.is_empty() {
                tables = Tables::decode(&hook.run(&tables.encode()).1);
            }
            for name in TABLES {
                let lines = tables.lines(name).iter().cloned().map(TomlValue::Str).collect();
                settings.insert(name.into(), TomlValue::Array(lines));
            }
        }
        settings
    }

    /// Tells plugins that a process with the hook has read its settings.
    pub(crate) fn hook_ready(&self) {
        let state = self.handles.lock().unwrap().as_ref().map(|h| h.hook_ready.clone());
        if let Some(state) = state {
            state.set(&[]);
        }
    }

    /// Tells plugins that a process with the hook has written to a file that they watch.
    pub(crate) fn file_written(&self, path: &str) {
        let state = self.handles.lock().unwrap().as_ref().map(|h| h.file_written.clone());
        if let Some(state) = state {
            state.set(path.as_bytes());
        }
    }

    /// Tells plugins, such as `auto`, what running plugins say about their settings: what they are
    /// called and what they do, in `lang`, and their defaults.
    /// The keys of the config that nothing uses, one per line. Before `settings_declared`, which
    /// is what `auto` waits for.
    pub(crate) fn settings_unused(&self, keys: &[String]) {
        let state = self.handles.lock().unwrap().as_ref().map(|h| h.settings_unused.clone());
        if let Some(state) = state {
            state.set(keys.join("\n").as_bytes());
        }
    }

    /// The keys of the config that are to be removed from it, one per line. Before
    /// `settings_declared`, too.
    pub(crate) fn settings_dropped(&self, keys: &[String]) {
        let state = self.handles.lock().unwrap().as_ref().map(|h| h.settings_dropped.clone());
        if let Some(state) = state {
            state.set(keys.join("\n").as_bytes());
        }
    }

    pub(crate) fn settings_declared(&self, declared: &[Declared]) {
        let state = self.handles.lock().unwrap().as_ref().map(|h| h.settings_declared.clone());
        let Some(state) = state else { return };
        let items = declared.iter().map(|item| match item {
            Declared::Setting { key, default, comment } => TomlValue::Array(vec![
                TomlValue::Str(key.clone()),
                TomlValue::Array(default.iter().cloned().collect()),
                TomlValue::Str(comment.clone()),
            ]),
            Declared::Section { table, comment } => TomlValue::Array(vec![
                TomlValue::Str(table.clone()),
                TomlValue::Str(comment.clone()),
            ]),
        });
        state.set(&TomlValue::Array(items.collect()).encode());
    }

    /// Tells plugins, such as `update`, which plugins say where their updates are: one per line,
    /// name, version, update URL and DLL, separated by tabs, and then `unused` for one that sins
    /// does not load.
    pub(crate) fn plugins_updatable(&self, plugins: &[Updatable]) {
        let state = self.handles.lock().unwrap().as_ref().map(|h| h.updatable.clone());
        let Some(state) = state else { return };
        let mut text = String::new();
        for plugin in plugins {
            let path = plugin.path.to_string_lossy();
            let mut fields = vec![&*plugin.name, &*plugin.version, &*plugin.url, &*path];
            fields.extend(plugin.unused.then_some(UNUSED));
            // Nothing that would end a field early.
            if fields.iter().any(|f| f.contains(['\t', '\n', '\r'])) {
                continue;
            }
            text.push_str(&fields.join("\t"));
            text.push('\n');
        }
        state.set(text.as_bytes());
    }
}

config! {
    #[name(en = "sins", zh = "sins", ja = "sins")]
    #[doc(
        en = "The settings of sins itself. Changes take effect when the game starts again.",
        zh = "sins 本身的设置。修改后在重新启动游戏时生效。",
        ja = "sins 本体の設定。変更はゲームの再起動後に反映されます。",
    )]
    pub struct Settings {
        #[name(en = "Language", zh = "语言", ja = "言語")]
        #[doc(
            en = "The language of the notes in the config file and of the web pages: en, zh or ja. Empty for that of Windows.
                  The notes in the config file are written anew whenever sins starts. Comments of your own stay, unless they are above a setting that sins knows.",
            zh = "配置文件中的说明和网页界面使用的语言：en、zh 或 ja。留空则跟随 Windows。
                  配置文件中的说明在每次启动时重新生成。自行添加的注释会保留，位于已知设置上方的除外。",
            ja = "設定ファイルの説明と Web 画面の言語：en、zh、ja のいずれか。空欄なら Windows に合わせます。
                  設定ファイルの説明は起動のたびに書き直されます。自分で書いたコメントは、既知の設定の上にあるもの以外は残ります。",
        )]
        language: String = "",
        #[name(en = "Plugin folder", zh = "插件文件夹", ja = "プラグインのフォルダー")]
        #[doc(
            en = "The folder that contains the plugins. Relative paths start at the game's folder. Empty: sins\\plugins next to sins.exe. Takes effect when sins starts again.",
            zh = "存放插件的文件夹，相对路径以游戏所在目录为基准。留空则为 sins.exe 同目录下的 sins\\plugins。重新启动 sins 后生效。",
            ja = "プラグインを置くフォルダー。相対パスはゲームのフォルダーが基準です。空欄なら sins.exe と同じ場所の sins\\plugins。sins の再起動後に反映されます。",
        )]
        plugins: String = "",
        #[name(en = "Ignored sources", zh = "不采用的来源", ja = "無視する入力元")]
        #[doc(
            en = "Ignores values set by a plugin, one \"<name> <plugin>\" per entry. A segatools IO DLL is a plugin named after its file: \"cabinet.test chuniio\" prevents chuniio.dll from pressing Test without affecting the keyboard. With a third word, only values the plugin sets under that label are ignored. `sins.exe --describe` shows the source of each value. Takes effect at once.",
            zh = "忽略指定插件给出的值，每条格式为 \"<名字> <插件>\"。segatools 的 IO DLL 以文件名（不含 .dll）作为插件名：\"cabinet.test chuniio\" 使 chuniio.dll 无法按下 Test，键盘不受影响。加上第三项时，只忽略该插件以此标签给出的值。各值的来源可用 `sins.exe --describe` 查看。立即生效。",
            ja = "プラグインが出す値を使わないようにします。1 件ずつ \"<名前> <プラグイン>\" と書きます。segatools の IO DLL は、ファイル名（.dll を除く）がプラグイン名です：\"cabinet.test chuniio\" なら chuniio.dll は Test を押せず、キーボードからは押せます。3 語目を書くと、そのラベルで出された値だけが対象です。誰が何を出しているかは `sins.exe --describe` で確認できます。すぐに反映されます。",
        )]
        ignore: Vec<String> = [] as [&str; 0],
        platform: Section<PlatformSettings>,
        openssl: Section<Openssl>,
    }
}

config! {
    #[name(en = "Game", zh = "游戏", ja = "ゲーム")]
    #[doc(
        en = "The game and the type of cabinet. Empty: sins recognizes the game in its folder each time it starts.",
        zh = "游戏和机台的型号。留空时，sins 每次启动都按所在文件夹里的游戏识别。",
        ja = "ゲームと筐体の種類。空欄なら、sins は起動のたびにフォルダー内のゲームから判別します。",
    )]
    struct PlatformSettings {
        #[name(en = "Game", zh = "游戏", ja = "ゲーム")]
        #[doc(
            en = "Which game plugin to use: mai2, mu3, chusan or chuni. When set, that plugin is used without looking at the folder.",
            zh = "使用哪个游戏的插件：mai2、mu3、chusan 或 chuni。填写后直接使用该插件，不再查看文件夹。",
            ja = "どのゲームのプラグインを使うか：mai2、mu3、chusan、chuni のいずれか。指定すると、フォルダーを確認せずそのプラグインを使います。",
        )]
        #[advanced]
        game: String = "",
        #[name(en = "Game ID", zh = "游戏 ID", ja = "ゲーム ID")]
        #[doc(
            en = "A four-letter code, e.g. SDEZ for maimai DX. Empty: the one the game plugin finds. The game reports an error if it does not match.",
            zh = "四位代码，例如 maimai DX 为 SDEZ。留空则使用游戏插件识别出的代码。与游戏不符时游戏会报错。",
            ja = "4 文字のコード。例えば maimai DX は SDEZ。空欄ならゲームのプラグインが判別したコードを使います。ゲームと合わないとエラーになります。",
        )]
        #[advanced]
        game_id: String = "",
        #[name(en = "Platform ID", zh = "平台 ID", ja = "プラットフォーム ID")]
        #[doc(
            en = "The type of cabinet, e.g. ACA1 for ALLS HX. Empty: the one the game plugin finds.",
            zh = "机台类型，例如 ALLS HX 为 ACA1。留空则使用游戏插件识别出的类型。",
            ja = "筐体の種類。例えば ALLS HX は ACA1。空欄ならゲームのプラグインが判別した種類を使います。",
        )]
        #[advanced]
        platform_id: String = "",
    }
}

impl PlatformSettings {
    /// In the order of [`PLATFORM`].
    fn values(&self) -> [&str; 3] {
        [self.game.trim(), self.game_id.trim(), self.platform_id.trim()]
    }
}

config! {
    #[name(en = "OpenSSL fix", zh = "OpenSSL 修复", ja = "OpenSSL の修正")]
    #[doc(
        en = "The OpenSSL bundled with some games fails on newer Intel CPUs, which prevents them from going online. This works around the problem.",
        zh = "部分游戏自带的 OpenSSL 在较新的 Intel CPU 上出错，导致无法联网。开启后规避该问题。",
        ja = "一部のゲームに付属する OpenSSL は新しい Intel CPU で失敗し、オンラインに接続できません。オンにするとこの問題を回避します。",
    )]
    struct Openssl {
        #[name(en = "On", zh = "启用", ja = "有効")]
        #[doc(
            en = "Applies only on affected CPUs.",
            zh = "仅在受影响的 CPU 上生效。",
            ja = "該当する CPU でのみ有効です。",
        )]
        #[advanced]
        enable: bool = true,
        #[name(en = "On any CPU", zh = "所有 CPU 都启用", ja = "どの CPU でも")]
        #[advanced]
        force_override: bool = false,
    }
}

/// What the cabinet is of, each a state of `sins`: the family of the game, its ID, and the kind
/// of cabinet. sins keeps them, and knows what none of them means.
const PLATFORM: [&str; 3] = ["game", "game_id", "platform_id"];

/// What the cabinet is of, see [`PLATFORM`].
#[derive(Clone)]
struct Platform {
    /// What `[sins.platform]` says, empty where it says nothing.
    written: [State; 3],
    /// What plugins of games propose.
    proposed: [State; 3],
    /// What counts: what is written, or else what is proposed.
    counts: [State; 3],
    /// The plugins that were last said to take the game for theirs at once. Held while what
    /// counts is made up, see [`Platform::settle`].
    rivals: Arc<Mutex<Vec<String>>>,
}

impl Platform {
    fn new(svc: &sins_plugin::Export) -> Result<Self> {
        let states = |prefix: &str, mode: MergeMode| -> Result<[State; 3]> {
            let states = PLATFORM.map(|name| svc.state(&format!("{prefix}{name}"), mode));
            let states: Vec<State> = states.into_iter().collect::<Result<_>>()?;
            Ok(states.try_into().unwrap_or_else(|_| unreachable!("one for each")))
        };
        let platform = Self {
            written: states("platform.", MergeMode::Highest)?,
            proposed: states("proposed.", MergeMode::Highest)?,
            counts: states("", MergeMode::Highest)?,
            rivals: Arc::default(),
        };
        for proposed in &platform.proposed {
            let all = platform.clone();
            proposed.subscribe(move |_| all.settle())?;
        }
        Ok(platform)
    }

    fn write(&self, settings: &PlatformSettings) {
        for (state, value) in self.written.iter().zip(settings.values()) {
            state.set(value.as_bytes());
        }
        self.settle();
    }

    /// Says what counts, as it is now. One at a time, as the config and the plugins of games come
    /// on threads of their own: who has looked before the other must not have the last word.
    fn settle(&self) {
        let mut told = self.rivals.lock().unwrap();
        let text = |state: &State| {
            state.value(|v| String::from_utf8_lossy(v.unwrap_or(&[])).trim().to_string())
        };
        for ((written, proposed), counts) in
            self.written.iter().zip(&self.proposed).zip(&self.counts)
        {
            let value = Some(text(written)).filter(|w| !w.is_empty());
            let value = value.unwrap_or_else(|| text(proposed));
            if counts.value(|now| now != Some(value.as_bytes())) {
                counts.set(value.as_bytes());
            }
        }
        // Each plugin of a game tells by itself whether the game is its own.
        let mut rivals = Vec::new();
        self.proposed[0].sources(|source| rivals.push(source.plugin_name.to_string()));
        rivals.sort();
        if *told != rivals {
            if rivals.len() > 1 {
                dprintf!(
                    "sins: WARNING: {} all take the game for theirs, and that of '{}' counts: \
                     game in [sins.platform] says which plugin of a game to use\n",
                    rivals.join(", "),
                    text(&self.counts[0])
                );
            }
            *told = rivals;
        }
    }
}

pub struct Sins {
    /// What `[sins] ignore` has, among what other plugins add.
    ignored: State,
    language: State,
    platform: Platform,
    #[allow(dead_code)]
    states: Vec<State>,
    bridge: Option<Arc<CoreBridge>>,
}

impl Drop for Sins {
    fn drop(&mut self) {
        if let Some(bridge) = &self.bridge {
            *bridge.handles.lock().unwrap() = None;
            bridge.ignore(&[]);
        }
    }
}

impl Sins {
    fn start_with(ctx: Ctx, settings: Settings, bridge: Option<Arc<CoreBridge>>) -> Result<Self> {
        let core = bridge.as_ref().map(|b| b.core.clone()).unwrap_or_default();
        let svc = ctx.provide("sins")?;
        let language = svc.state("language", MergeMode::Highest)?;
        language.set(config::language(&settings.language).as_bytes());
        let platform = Platform::new(&svc)?;
        platform.write(&settings.platform);
        let said = TABLES.map(|name| svc.state(name, MergeMode::Keyed));
        let said: Vec<State> = said.into_iter().collect::<Result<_>>()?;
        let said = said.try_into().unwrap_or_else(|_| unreachable!("one for each table"));
        let ignored = svc.state("ignored", MergeMode::Latest)?;
        if let Some(bridge) = bridge.clone() {
            // What every plugin names, together.
            let all = ignored.clone();
            ignored.subscribe(move |_| {
                let mut lines = Vec::new();
                all.sources(|source| {
                    lines.extend(String::from_utf8_lossy(source.data).lines().map(String::from));
                });
                bridge.ignore(&lines);
            })?;
        }
        ignored.set(settings.ignore.join("\n").as_bytes());
        // Before any other plugin starts, so that nothing of what they set is heard meanwhile.
        if let Some(bridge) = &bridge {
            bridge.ignore(&settings.ignore);
        }
        let mut states = Vec::new();
        for (name, val) in [
            ("config", core.config.to_string_lossy().as_bytes().to_vec()),
            ("plugins", plugins(&core, &settings.plugins).to_string_lossy().as_bytes().to_vec()),
            (
                "version",
                if core.version.is_empty() { env!("CARGO_PKG_VERSION") } else { &core.version }
                    .as_bytes()
                    .to_vec(),
            ),
            ("commit", core.commit.as_bytes().to_vec()),
            ("command", core.command.as_bytes().to_vec()),
            ("hooks", core.hooks.join("\n").as_bytes().to_vec()),
            ("dlls", core.dlls.join("\n").as_bytes().to_vec()),
            ("debug", if core.debug { b"1".to_vec() } else { Vec::new() }),
            ("setup", if core.setup { b"1".to_vec() } else { Vec::new() }),
            ("describe", if core.describe { b"1".to_vec() } else { Vec::new() }),
        ] {
            let st = svc.state(name, MergeMode::Highest)?;
            st.set(&val);
            states.push(st);
        }
        states.push(svc.state("game_version", MergeMode::Highest)?);
        // How games are to show, for the plugins of games: no game is told this as it is.
        states.push(svc.state("display", MergeMode::Keyed)?);
        let hook_ready = svc.state("sins.hook.ready", MergeMode::Event)?;
        let file_written = svc.state("sins.file.written", MergeMode::Event)?;
        let settings_declared = svc.state("sins.settings.declared", MergeMode::Latest)?;
        let settings_unused = svc.state("sins.settings.unused", MergeMode::Latest)?;
        let settings_dropped = svc.state("sins.settings.dropped", MergeMode::Latest)?;
        let updatable = svc.state("sins.plugins.updatable", MergeMode::Latest)?;
        let handshake = svc.hook("handshake")?;
        let tables = svc.hook("tables")?;
        for n in 1..=DIPSW {
            states.push(svc.state(&format!("dipsw.{n}"), MergeMode::Highest)?);
        }
        svc.state("exit", MergeMode::Event)?.subscribe(move |u| {
            let Some(data) = u.data else { return };
            let code = data.try_into().map_or(0, u32::from_le_bytes);
            match &core.exit {
                Some(exit) => exit(code),
                None => dprintf!("sins: asked to exit with {code}, but nobody listens\n"),
            }
        })?;
        if let Some(bridge) = &bridge {
            *bridge.handles.lock().unwrap() = Some(SinsHandles {
                hook_ready,
                file_written,
                settings_declared,
                settings_unused,
                settings_dropped,
                said,
                updatable,
                handshake,
                tables,
            });
        }
        Ok(Self { ignored, language, platform, states, bridge })
    }
}

pub(crate) fn spec(order: bus::PluginOrder, bridge: Arc<CoreBridge>) -> Spec {
    crate::loader::collect_builtin(order, |reg| {
        sins_plugin::plugin::register::<Sins>(reg);
        reg.on_init(move |ctx| {
            let running: Arc<Mutex<Option<Sins>>> = Arc::default();
            let last = Arc::clone(&running);
            ctx.on_stop(move || drop(last.lock().unwrap().take()));
            let plugin =
                Sins::start_with(ctx, Settings::read(&ctx.settings()), Some(Arc::clone(&bridge)))?;
            *running.lock().unwrap() = Some(plugin);
            ctx.on_update(move || match running.lock().unwrap().as_mut() {
                Some(plugin) => plugin.update(ctx, Settings::read(&ctx.settings())),
                None => Ok(Update::Restart),
            })
        });
    })
}

impl Plugin for Sins {
    const NAME: &'static str = "sins";
    const CATEGORY: sins_plugin::Category = sins_sega::category::SINS;
    const PROVIDES: &'static [&'static str] = &["sins"];
    type Config = Settings;
    type Uses = ();

    /// The hook gets its settings when a game process starts, and the others don't change.
    fn update(&mut self, _: Ctx, settings: Settings) -> Result<Update> {
        self.ignored.set(settings.ignore.join("\n").as_bytes());
        self.language.set(config::language(&settings.language).as_bytes());
        self.platform.write(&settings.platform);
        dprintf!("sins: new [sins.*] settings apply to game processes that start from now on\n");
        Ok(Update::Applied)
    }

    fn start(ctx: Ctx, settings: Settings, (): ()) -> Result<Self> {
        Self::start_with(ctx, settings, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::test::TestBus;
    use bus::{Bus, Member};

    /// The config is read again on one thread while the plugin of the game says its own on another.
    #[test]
    fn what_a_plugin_proposes_is_not_lost_to_the_config_that_is_read_meanwhile() {
        let t = TestBus::new("");
        let (_, sins) = t.plugin_with("sins", &["sins"], &[]);
        let platform = Platform::new(&sins.provide("sins").unwrap()).unwrap();
        for round in 0..5000 {
            let game = format!("game{round}");
            let start = std::sync::Barrier::new(2);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    start.wait();
                    platform.settle();
                });
                scope.spawn(|| {
                    start.wait();
                    platform.proposed[0].set(game.as_bytes());
                    platform.settle();
                });
            });
            platform.counts[0].value(|now| assert_eq!(now, Some(game.as_bytes())));
        }
    }

    #[test]
    fn hook_ready_is_told_whoever_listens_and_bridge_clears_on_stop() {
        let dir = std::env::temp_dir().join(format!("sins_core_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = dir.join("sins.toml");
        std::fs::write(&cfg, "").unwrap();

        let bus: &'static Bus = Box::leak(Box::default());
        let host = crate::Host::new(bus, Core { config: cfg, ..Default::default() });
        let ctx = host.context();
        let bridge = CoreBridge::new(Core::default());
        let bridge = Arc::new(bridge);
        ctx.instances.add([spec(bus::PluginOrder::builtin(0, 0), Arc::clone(&bridge))]);
        ctx.instances.configure_quietly(ctx);

        // Nobody listens yet, and nothing is kept of it for those that come later.
        bridge.hook_ready();
        let ready = match bus.service("sins").unwrap().member("sins.hook.ready").unwrap() {
            Member::State(s) => s,
            Member::Hook(_) => panic!("expected State"),
        };
        assert!(!ready.has_subscribers());
        assert_eq!(ready.value_bytes(), None);
        let watcher = bus.add_plugin("watcher", "watcher").unwrap();
        let (told, heard) = std::sync::mpsc::channel();
        let _sub = ready.subscribe(&watcher, Arc::new(move |_| _ = told.send(()))).unwrap();
        watcher.flush();
        assert!(heard.try_recv().is_err());
        bridge.hook_ready();
        heard.recv_timeout(std::time::Duration::from_secs(2)).unwrap();

        ctx.instances.stop_all(ctx);
        assert!(bridge.handles.lock().unwrap().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The plugins from DLLs that say where their updates are reach `update` through `sins`, each
    /// DLL once.
    #[test]
    fn sources_named_in_the_settings_or_by_plugins_are_not_heard() {
        use crate::loader::builtin_spec;

        let dir = std::env::temp_dir().join(format!("sins_core_ignore_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = dir.join("sins.toml");
        std::fs::write(&cfg, "[sins]\nignore = [\"board.test dll\"]\n").unwrap();
        let bus: &'static Bus = Box::leak(Box::default());
        let host = crate::Host::new(bus, Core { config: cfg, ..Default::default() });
        let ctx = host.context();
        let bridge = Arc::new(CoreBridge::new(Core::default()).on(bus));

        let board = builtin_spec(|reg| {
            reg.name("board").provides("board").on_init(|ctx| {
                let svc = ctx.provide("board")?;
                std::mem::forget(svc.state("test", MergeMode::Or)?);
                std::mem::forget(svc.state("coin", MergeMode::Or)?);
                Ok(())
            });
        });
        // Sets both, and stays as it is.
        let presses = |name: &'static str, also: &'static str| {
            builtin_spec(move |reg| {
                reg.name(name).uses("board").uses("sins").on_init(move |ctx| {
                    let board = ctx.service("board")?;
                    for state in ["test", "coin"] {
                        let state = Box::leak(Box::new(board.state_as(state, "io")?));
                        state.set(&[1]);
                    }
                    if !also.is_empty() {
                        let ignored = Box::leak(Box::new(ctx.service("sins")?.state("ignored")?));
                        ignored.set(also.as_bytes());
                    }
                    Ok(())
                });
            })
        };
        ctx.instances.add([
            spec(bus::PluginOrder::builtin(0, 0), Arc::clone(&bridge)),
            board,
            presses("dll", ""),
            presses("pad", "board.coin pad io\nboard.coin dll other"),
        ]);
        ctx.instances.configure_quietly(ctx);

        let value = |name: &str| {
            let Some(Member::State(state)) = bus.service("board").unwrap().member(name) else {
                panic!("no {name}")
            };
            let mut heard = Vec::new();
            state.for_each_source(|s| heard.push(s.plugin_name.to_str().unwrap().to_string()));
            heard.sort();
            heard
        };
        assert_eq!(value("test"), ["pad"]);
        // What a plugin names counts once sins has learnt of it.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while value("coin") != ["dll"] {
            assert!(std::time::Instant::now() < deadline, "{:?}", value("coin"));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(value("test"), ["pad"]);
        ctx.instances.stop_all(ctx);
        assert_eq!(bus.ignored(), []);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn plugins_learn_which_plugins_say_where_their_updates_are() {
        use crate::loader::{builtin_spec, Source};
        use sins_plugin::sins::{Sins as SinsService, Updatable};

        let dir = std::env::temp_dir().join(format!("sins_core_updatable_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = dir.join("sins.toml");
        std::fs::write(&cfg, "[ext2]\nuse = \"ext\"\n").unwrap();
        let bus: &'static Bus = Box::leak(Box::default());
        let host = crate::Host::new(bus, Core { config: cfg, ..Default::default() });
        let ctx = host.context();
        let bridge = Arc::new(CoreBridge::new(Core::default()));

        let from_dll = |name: &str, url: &str, position: usize| {
            let url = url.to_string();
            let mut spec = builtin_spec(|reg| {
                reg.name(name).version("1.2.3").on_init(|_| Ok(()));
                if !url.is_empty() {
                    reg.update_url(&url);
                }
            });
            spec.order = bus::PluginOrder::external(0, position);
            spec.source = Some(Source { path: dir.join(format!("{name}.dll")), stamp: None });
            spec
        };
        let sins: Arc<std::sync::OnceLock<SinsService>> = Arc::default();
        let reader = {
            let sins = Arc::clone(&sins);
            builtin_spec(move |reg| {
                reg.name("reader").uses("sins").on_init(move |ctx| {
                    let _ = sins.set(ctx.service_as::<SinsService>()?);
                    Ok(())
                });
            })
        };
        ctx.instances.add([
            spec(bus::PluginOrder::builtin(0, 0), Arc::clone(&bridge)),
            from_dll("ext", "https://example.com/ext.json", 0),
            from_dll("plain", "", 1),
            reader,
        ]);
        // DLLs of plugins that sins does not load, as they are for another interface.
        let unused = |file: &str, name: &str, url: &str| {
            let said = sins_plugin::interface::CInterface::of(name, "0.9.0", url);
            crate::loader::Unknown::plugin_for_test(dir.join(file), said)
        };
        ctx.instances.add_unknown(vec![
            unused("old.dll", "old", "https://example.com/old.json"),
            unused("ext_old.dll", "ext", "https://example.com/ext.json"),
            unused("silent.dll", "silent", ""),
            crate::loader::Unknown::for_test(dir.join("other.dll"), vec!["other".into()]),
        ]);
        ctx.instances.configure_quietly(ctx);
        bridge.plugins_updatable(&ctx.instances.updatable());

        let sins = sins.get().expect("reader runs");
        let ext = [
            Updatable {
                name: "ext".into(),
                version: "1.2.3".into(),
                url: "https://example.com/ext.json".into(),
                path: dir.join("ext.dll").to_string_lossy().into_owned(),
                unused: false,
            },
            // What it says in its file, as nothing of it runs. Not `ext_old.dll`, which is a
            // plugin that is there, nor `silent.dll`, which does not say where its updates are.
            Updatable {
                name: "old".into(),
                version: "0.9.0".into(),
                url: "https://example.com/old.json".into(),
                path: dir.join("old.dll").to_string_lossy().into_owned(),
                unused: true,
            },
        ];
        // Not `ext2`, another instance of the same DLL, nor `plain`, which says nothing.
        assert_eq!(sins.updatable().unwrap(), ext);
        // Nor what another plugin says, which would name the file that is replaced.
        let forged = "ext\t9.9.9\thttps://example.com/ext.json\tC:\\Windows\\ext.dll\n";
        sins.interface.state("sins.plugins.updatable").unwrap().set(forged.as_bytes());
        assert_eq!(sins.updatable().unwrap(), ext);

        ctx.instances.stop_all(ctx);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
