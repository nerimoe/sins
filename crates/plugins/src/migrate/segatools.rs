//! Built-in `migrate.segatools`: makes a folder that is set up for segatools one of sins, when
//! `auto` makes its `sins.toml` (hook `import`).
//! - What the user has set in `segatools.ini` goes into the new file. The first one counts in the
//!   folders where `launch` looks for programs, and then the working folder.
//! - The IO DLLs that it names go into the plugins folder.
//! - What was there for segatools only goes into `segatools_backup`: the scripts that start the game
//!   with its `inject`, `inject` itself, its hook DLLs, and `segatools.ini`. With an IO DLL there is
//!   a copy of that in the working folder, next to `sins.toml`: that is where such a DLL looks for
//!   its own settings.
//!
//! Nothing is deleted or overwritten, and what it did is said at the top of `sins.toml`.
//!
//! The keys that a cabinet is played with are not settings of segatools itself, but of the IO DLL
//! that comes with it, for which the keyboard of sins stands in. Another IO DLL may read them or
//! not, and may take them for something else: with one, they are left to it.

use std::path::{Path, PathBuf};

use sins_plugin::sins::Sins;
use sins_plugin::{config, text, Ctx, Flow, Plugin, Registrar, Result, Update};
use sins_sega::games::ChuniSlider;
use winhook::toml::TomlValue;

pub fn register(reg: &mut Registrar<'_>) {
    sins_plugin::plugin::register::<Segatools>(reg);
}

config! {
    #[name(en = "Import from segatools", zh = "从 segatools 迁移", ja = "segatools からの移行")]
    #[doc(
        en = "When sins.toml is created, imports segatools.ini, puts the IO DLLs it names into the plugins folder, and moves files used only by segatools to segatools_backup. Does nothing after that.",
        zh = "生成 sins.toml 时导入 segatools.ini，把其中指定的 IO DLL 放入插件文件夹，并把仅 segatools 使用的文件移至 segatools_backup。此后不再起作用。",
        ja = "sins.toml の生成時に segatools.ini を取り込み、指定された IO DLL をプラグインフォルダーに入れ、segatools だけが使うファイルを segatools_backup に移します。その後は何もしません。",
    )]
    pub struct Settings {}
}

struct Segatools;

impl Plugin for Segatools {
    const NAME: &'static str = "migrate.segatools";
    const CATEGORY: sins_plugin::Category = sins_sega::category::SINS;
    type Config = Settings;
    type Uses = Sins;

    fn start(ctx: Ctx, _: Settings, sins: Sins) -> Result<Self> {
        let places = ctx.when_service("launch", |_, launch| launch.state("places"))?;
        let plugins = sins.plugins()?;
        ctx.when_service("auto", move |ctx, auto| {
            let (places, plugins) = (places.clone(), plugins.clone());
            auto.hook("import")?.attach(move |config| {
                let home = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
                let places = places.get().map(|places| {
                    places.value(|v| String::from_utf8_lossy(v.unwrap_or(&[])).into_owned())
                });
                let mut dirs: Vec<PathBuf> =
                    places.iter().flat_map(|places| places.lines()).map(PathBuf::from).collect();
                dirs.push(home.clone());
                let dirs: Vec<&Path> = dirs.iter().map(PathBuf::as_path).collect();
                let Some(mut import) = find(&dirs).and_then(|path| import(&path)) else {
                    return Flow::Continue;
                };
                if !plugins.is_empty() {
                    for line in import.tidy(&home.join(&plugins), &home) {
                        ctx.log(line);
                    }
                }
                let lang = sins.language().unwrap_or_default();
                let before = config.data().to_vec();
                config.set(&[&before, import.lines(&lang).as_bytes()].concat());
                Flow::Continue
            })
        })?;
        Ok(Self)
    }

    /// It only does something when the config is made.
    fn update(&mut self, _: Ctx, _: Settings) -> Result<Update> {
        Ok(Update::Applied)
    }
}

/// Settings of `segatools.ini` in the terms of sins, and what had no place.
#[derive(Debug, Default, PartialEq)]
pub struct Import {
    pub file: PathBuf,
    /// Keys of `sins.toml` and their values.
    pub settings: Vec<(String, TomlValue)>,
    /// `[section] key` of what sins has nothing for.
    pub left: Vec<String>,
    /// DLLs that go into the sins\plugins folder, such as that of `[aimeio] path`.
    pub dlls: Vec<String>,
    /// `[section] key` of what is not imported but may be something to those DLLs, which read
    /// `segatools.ini` themselves.
    pub theirs: Vec<String>,
    /// Those of `dlls` that are in the plugins folder now, see [`Import::tidy`].
    pub placed: Vec<String>,
    /// The folder next to `file` that has what only segatools needed, and the names of what is in
    /// it, see [`Import::tidy`].
    pub backup: Option<(PathBuf, Vec<String>)>,
}

/// The folder for what only segatools needed, next to its `segatools.ini`.
pub const BACKUP: &str = "segatools_backup";

/// The first `segatools.ini` in `dirs`.
pub fn find(dirs: &[&Path]) -> Option<PathBuf> {
    dirs.iter().map(|dir| dir.join("segatools.ini")).find(|path| path.is_file())
}

/// What `text` says as `(section, key, value)`, both names in lower case.
pub fn parse(text: &str) -> Vec<(String, String, String)> {
    let mut section = String::new();
    let mut all = Vec::new();
    for line in text.lines() {
        let line = line.split([';', '#']).next().unwrap_or("").trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name.trim().to_ascii_lowercase();
        } else if let Some((key, value)) = line.split_once('=') {
            let (key, value) = (key.trim().to_ascii_lowercase(), value.trim().to_string());
            if !key.is_empty() && !value.is_empty() {
                all.push((section.clone(), key, value));
            }
        }
    }
    all
}

fn number(value: &str) -> Option<i64> {
    match value.strip_prefix("0x").or_else(|| value.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok(),
        None => value.parse().ok(),
    }
}

/// How a value of segatools becomes one of sins.
#[derive(Clone, Copy)]
enum As {
    Text,
    Number,
    Flag,
    /// A virtual-key code, which sins writes as `0x..`.
    Key,
}

/// `[section] key` of segatools, and where it goes in `sins.toml`. Where segatools has a device
/// off, the real one is used: that is `<id> = false` in `[devices]` of sins.
const MAP: &[(&str, &str, &str, As)] = &[
    ("vfs", "enable", "vfs.enable", As::Flag),
    ("vfs", "amfs", "vfs.amfs", As::Text),
    ("vfs", "option", "vfs.option", As::Text),
    ("vfs", "appdata", "vfs.appdata", As::Text),
    ("dns", "enable", "dns.enable", As::Flag),
    ("dns", "default", "dns.default", As::Text),
    ("dns", "router", "dns.router", As::Text),
    ("dns", "startup", "dns.startup", As::Text),
    ("dns", "billing", "dns.billing", As::Text),
    ("dns", "aimedb", "dns.aimedb", As::Text),
    ("netenv", "enable", "netenv.enable", As::Flag),
    ("netenv", "addrsuffix", "netenv.addr_suffix", As::Number),
    ("netenv", "routersuffix", "netenv.router_suffix", As::Number),
    ("netenv", "macaddr", "netenv.mac_addr", As::Text),
    ("keychip", "enable", "devices.nusec", As::Flag),
    ("keychip", "id", "keychip.id", As::Text),
    ("keychip", "subnet", "keychip.subnet", As::Text),
    ("keychip", "gameid", "keychip.game_id", As::Text),
    ("keychip", "platformid", "keychip.platform_id", As::Text),
    ("keychip", "region", "keychip.region", As::Number),
    ("keychip", "systemflag", "keychip.system_flag", As::Number),
    ("keychip", "billingca", "emulate.nusec.billing_ca", As::Text),
    ("keychip", "billingpub", "emulate.nusec.billing_pub", As::Text),
    ("keychip", "billingtype", "emulate.nusec.billing_type", As::Number),
    ("pcbid", "enable", "pcbid.enable", As::Flag),
    ("pcbid", "serialno", "pcbid.serial_no", As::Text),
    ("system", "enable", "system.enable", As::Flag),
    ("system", "freeplay", "system.freeplay", As::Flag),
    ("clock", "timezone", "clock.timezone", As::Flag),
    ("clock", "timewarp", "clock.timewarp", As::Flag),
    ("clock", "writeable", "clock.writeable", As::Flag),
    ("amvideo", "enable", "amvideo.enable", As::Flag),
    ("gfx", "enable", "display.enable", As::Flag),
    ("gfx", "windowed", "display.windowed", As::Flag),
    ("gfx", "framed", "display.framed", As::Flag),
    ("gfx", "monitor", "display.monitor", As::Number),
    ("gfx", "dpiaware", "display.dpi_aware", As::Flag),
    ("hwmon", "enable", "devices.hwmon", As::Flag),
    ("aime", "enable", "devices.nfc", As::Flag),
    ("aime", "gen", "emulate.nfc.gen", As::Number),
    ("aime", "aimepath", "emulate.nfc.card_file.aime_path", As::Text),
    ("aime", "aimegen", "emulate.nfc.card_file.aime_gen", As::Flag),
    ("aime", "felicapath", "emulate.nfc.card_file.felica_path", As::Text),
    ("aime", "scan", "keyboard.nfc.scan", As::Key),
    ("vfd", "enable", "devices.vfd", As::Flag),
    ("io4", "enable", "devices.io4", As::Flag),
];

/// Where a key that a cabinet is played with goes: a setting that the IO DLL reads which comes with
/// segatools. That of CHUNITHM has them in `[io3]` for the IO4 as well, by its old name. `None` for
/// any other setting.
fn played_with(section: &str, key: &str) -> Option<String> {
    let nth = |start: &str, last: usize| {
        key.strip_prefix(start)?.parse().ok().filter(|n| (1..=last).contains(n))
    };
    match (section, key) {
        ("io3" | "io4", "test" | "service" | "coin") => Some(format!("keyboard.cabinet.{key}")),
        ("ir", _) => nth("ir", 6).map(|n| format!("keyboard.chuni.ir{n}")),
        ("slider", _) => nth("cell", ChuniSlider::COLUMNS * 2).map(|cell| {
            let (column, lower) = (ChuniSlider::COLUMNS - (cell - 1) / 2, cell % 2 == 0);
            format!("keyboard.chuni.slider.{column}.{}", if lower { "down" } else { "up" })
        }),
        _ => None,
    }
}

/// Reads `path`. Where devices are, sins knows from the game.
pub fn import(path: &Path) -> Option<Import> {
    let text = std::fs::read(path).ok()?;
    let mut import = Import { file: path.to_path_buf(), ..Import::default() };
    let all = parse(&String::from_utf8_lossy(&text));
    // `path32` and `path64` are for games that come for both.
    let is_path = |key: &str| matches!(key, "path" | "path32" | "path64");
    let names_dll = |section: &str, key: &str| section.ends_with("io") && is_path(key);
    // One that plays the game, and not only reads cards.
    let plays = all.iter().any(|(s, k, _)| names_dll(s, k) && s != "aimeio");
    // Off, or else `[ir]` counts for nothing: one key stands for all of the sensors then, for which
    // sins has nothing.
    let one_ir = all.iter().any(|(s, k, v)| s == "io3" && k == "ir" && number(v) != Some(0));
    let one_ir = one_ir || !all.iter().any(|(s, k, _)| s == "io3" && k == "ir");
    let of_dll = |section: &str| {
        section.ends_with("io") && all.iter().any(|(s, k, _)| s == section && is_path(k))
    };
    for (section, key, value) in all.clone() {
        if of_dll(&section) && !is_path(&key) {
            import.theirs.push(format!("[{section}] {key}"));
            continue;
        }
        let flag = |value: &str| number(value).map(|n| n != 0);
        if let Some(to) = played_with(&section, &key) {
            match number(&value) {
                Some(code) if !plays && !(section == "ir" && one_ir) => {
                    import.settings.push((to, TomlValue::Str(format!("0x{code:02X}"))))
                }
                _ => import.left.push(format!("[{section}] {key}")),
            }
            continue;
        }
        let mapped = MAP.iter().find(|(s, k, ..)| *s == section && *k == key);
        let converted = match mapped {
            Some(&(_, _, to, how)) => {
                let value = match how {
                    As::Text => Some(TomlValue::Str(value.clone())),
                    As::Number => number(&value).map(TomlValue::Int),
                    As::Flag => flag(&value).map(TomlValue::Bool),
                    As::Key => number(&value).map(|code| TomlValue::Str(format!("0x{code:02X}"))),
                };
                value.map(|value| vec![(to.to_string(), value)])
            }
            None => match (section.as_str(), key.as_str()) {
                // The first DIP switch says whether this is the server of the shop.
                ("system" | "gpio", "dipsw1") => flag(&value).map(|server| {
                    let delivery = if server { "server" } else { "client" };
                    vec![("amdaemon.delivery".into(), TomlValue::Str(delivery.into()))]
                }),
                (board @ ("led15070" | "led15093"), "enable") => flag(&value).map(|on| {
                    // As the plugins of the games call the boards of that model.
                    let boards: &[&str] = match board {
                        "led15070" => &["led_1p", "led_2p"],
                        _ => &["led_left", "led_right", "led"],
                    };
                    let key = |id: &&str| (format!("devices.{id}"), TomlValue::Bool(on));
                    boards.iter().map(key).collect()
                }),
                ("slider", "enable") => {
                    flag(&value).map(|on| vec![("devices.slider".into(), TomlValue::Bool(on))])
                }
                (section, key) if names_dll(section, key) => {
                    if !import.dlls.contains(&value) {
                        import.dlls.push(value.clone());
                    }
                    continue;
                }
                _ => None,
            },
        };
        match converted {
            Some(settings) => import.settings.extend(settings),
            None => import.left.push(format!("[{section}] {key}")),
        }
    }
    // Which settings a DLL has is for it to know.
    if !import.dlls.is_empty() {
        let left = std::mem::take(&mut import.left);
        import.theirs.extend(left);
    }
    Some(import)
}

/// What a script says to run, word by word, in lower case and without quotes.
fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(|word| word.trim_matches('"').to_ascii_lowercase()).collect()
}

/// Whether `word` of a script is the `inject` of segatools, whatever it is called there.
fn is_inject(word: &str) -> bool {
    let name = word.rsplit(['\\', '/']).next().unwrap_or(word);
    let name = name.strip_suffix(".exe").unwrap_or(name);
    matches!(name, "inject" | "inject_x86" | "inject_x64")
}

/// The DLLs that `script` has `inject` put into processes, in lower case.
fn hooks_of(script: &str) -> Vec<String> {
    let mut hooks = Vec::new();
    for line in script.lines() {
        let words = words(line);
        let Some(at) = words.iter().position(|word| is_inject(word)) else { continue };
        let mut rest = words[at + 1..].iter();
        while let Some(word) = rest.next() {
            if word == "-k" {
                hooks.extend(rest.next().cloned());
            }
        }
    }
    hooks
}

/// Whether `bytes` has `text` in it, as programs for Windows keep it: in one byte or in two.
fn mentions(bytes: &[u8], text: &str) -> bool {
    let wide: Vec<u8> = text.bytes().flat_map(|b| [b, 0]).collect();
    let has = |what: &[u8]| bytes.windows(what.len()).any(|part| part.eq_ignore_ascii_case(what));
    has(text.as_bytes()) || has(&wide)
}

/// The files in `dir` that are there for segatools only: the scripts that start the game with its
/// `inject`, `inject` itself, and its hook DLLs, which are those that the scripts name and those
/// called `*hook*.dll` that read `segatools.ini`. No file of the game is among them, whatever it
/// is called.
fn of_segatools(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let mut hooks = Vec::new();
    let mut scripts = Vec::new();
    for name in &names {
        let lower = name.to_ascii_lowercase();
        if !(lower.ends_with(".bat") || lower.ends_with(".cmd")) {
            continue;
        }
        let Ok(text) = std::fs::read(dir.join(name)) else { continue };
        let text = String::from_utf8_lossy(&text).into_owned();
        if text.lines().any(|line| words(line).iter().any(|word| is_inject(word))) {
            hooks.extend(hooks_of(&text));
            scripts.push(name.clone());
        }
    }
    names.retain(|name| {
        let lower = name.to_ascii_lowercase();
        if scripts.contains(name) || (lower.ends_with(".exe") && is_inject(&lower)) {
            return true;
        }
        if !lower.ends_with(".dll") {
            return false;
        }
        hooks.contains(&lower)
            || (lower.contains("hook")
                && std::fs::read(dir.join(name))
                    .is_ok_and(|bytes| mentions(&bytes, "segatools.ini")))
    });
    names
}

/// Moves `from` to `to`, which must not be there yet.
fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if to.exists() {
        return Err(std::io::ErrorKind::AlreadyExists.into());
    }
    std::fs::rename(from, to).or_else(|_| {
        std::fs::copy(from, to)?;
        std::fs::remove_file(from)
    })
}

/// What the `segatools.ini` that DLLs read starts with. Its other text may be in any encoding.
const THEIRS: &str = "; sins does not read this file: its settings are in sins.toml. It is here for the\r\n; IO DLLs in sins\\plugins, which read their own settings from it.\r\n\r\n";

/// `ini` with [`THEIRS`] at its start, if there is a place for it.
fn for_dlls(ini: &[u8]) -> Vec<u8> {
    let utf16 = ini.starts_with(&[0xFF, 0xFE]) || ini.starts_with(&[0xFE, 0xFF]);
    if utf16 || ini.starts_with(THEIRS.as_bytes()) {
        return ini.to_vec();
    }
    [THEIRS.as_bytes(), ini.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(ini)].concat()
}

impl Import {
    /// What goes into the config: what users read about it in `lang`, and the settings.
    fn lines(&self, lang: &str) -> String {
        let note = self.note(lang);
        let note = note.lines().map(|line| format!("# {line}\n"));
        let settings = self.settings.iter().map(|(key, v)| format!("{key} = {}\n", v.to_toml()));
        note.chain(settings).collect()
    }

    /// Makes the folder of the game one of sins: the DLLs of `dlls` go into `plugins`, and what was
    /// there for segatools only goes into [`BACKUP`] next to `segatools.ini`, and that as well. If
    /// a DLL may read it, there is a copy in `home`, the working folder. Nothing is deleted or
    /// overwritten, and whatever cannot be moved stays. Says what it did.
    pub fn tidy(&mut self, plugins: &Path, home: &Path) -> Vec<String> {
        let mut said = Vec::new();
        let Some(dir) = self.file.parent().map(Path::to_path_buf) else { return said };
        let mut inside = Vec::new();
        for dll in &self.dlls {
            let from = dir.join(dll);
            let Some(name) = from.file_name() else { continue };
            let to = plugins.join(name);
            inside.push(name.to_string_lossy().to_ascii_lowercase());
            if to.is_file() {
                self.placed.push(dll.clone());
                continue;
            }
            if !from.is_file() {
                continue;
            }
            // A DLL from elsewhere may be that of another game too.
            let ours = Path::new(dll).is_relative() && !dll.contains("..");
            let done = std::fs::create_dir_all(plugins).and_then(|()| match ours {
                true => move_file(&from, &to),
                false => std::fs::copy(&from, &to).map(|_| ()),
            });
            match done {
                Ok(()) => {
                    said.push(format!("{} is in {} now", from.display(), plugins.display()));
                    self.placed.push(dll.clone());
                }
                Err(e) => said.push(format!("cannot put {} into the plugins: {e}", from.display())),
            }
        }
        let mut old = of_segatools(&dir);
        // A DLL that is still here is one that could not be moved: it is not to vanish.
        old.retain(|name| !inside.contains(&name.to_ascii_lowercase()));
        let ini = std::fs::read(&self.file).unwrap_or_default();
        // One that is a copy for DLLs already stays.
        let theirs = !self.dlls.is_empty();
        if !(theirs && ini.starts_with(THEIRS.as_bytes())) {
            old.extend(self.file.file_name().map(|name| name.to_string_lossy().into_owned()));
        }
        let backup = dir.join(BACKUP);
        let mut moved = Vec::new();
        for name in old {
            let done = std::fs::create_dir_all(&backup)
                .and_then(|()| move_file(&dir.join(&name), &backup.join(&name)));
            match done {
                Ok(()) => moved.push(name),
                Err(e) => said.push(format!("cannot put {name} into {}: {e}", backup.display())),
            }
        }
        if !moved.is_empty() {
            said.push(format!(
                "{} has what segatools needed: {}",
                backup.display(),
                moved.join(", ")
            ));
            if moved
                .iter()
                .any(|name| self.file.file_name().is_some_and(|file| file == name.as_str()))
            {
                self.file = backup.join(self.file.file_name().unwrap_or_default());
                let copy = home.join("segatools.ini");
                if theirs && copy.exists() {
                    said.push(format!("{} stays as it is", copy.display()));
                } else if theirs {
                    said.push(match std::fs::write(&copy, for_dlls(&ini)) {
                        Ok(()) => format!("{} is there for the DLLs", copy.display()),
                        Err(e) => format!("cannot write {}: {e}", copy.display()),
                    });
                }
            }
            self.backup = Some((backup, moved));
        }
        said
    }

    /// What users read about it in the config, in `lang`.
    pub fn note(&self, lang: &str) -> String {
        let file = self.file.display();
        let mut lines = vec![text!(
            lang,
            en = "These settings were imported from {file}. From now on, this file is used.",
            zh = "以下设置导入自 {file}，此后以本文件为准。",
            ja = "これらの設定は {file} から取り込みました。今後はこのファイルが使われます。"
        )];
        if !self.placed.is_empty() {
            lines.push(text!(
                lang,
                en = "These DLLs are in the sins\\plugins folder now:",
                zh = "以下 DLL 已放入 sins\\plugins 文件夹：",
                ja = "次の DLL は sins\\plugins フォルダーに入れました："
            ));
            lines.extend(self.placed.iter().map(|dll| format!("- {dll}")));
        }
        let missing: Vec<&String> =
            self.dlls.iter().filter(|dll| !self.placed.contains(dll)).collect();
        if !missing.is_empty() {
            lines.push(text!(
                lang,
                en = "Put these DLLs into the sins\\plugins folder:",
                zh = "请将以下 DLL 放入 sins\\plugins 文件夹：",
                ja = "次の DLL は sins\\plugins フォルダーに入れてください："
            ));
            lines.extend(missing.iter().map(|dll| format!("- {dll}")));
        }
        if let Some((backup, moved)) = &self.backup {
            let backup = backup.display();
            lines.push(text!(lang, en = "Files used only by segatools were moved to {backup}. To return to segatools, put them back:", zh = "仅 segatools 使用的文件已移至 {backup}。恢复使用 segatools 时，将它们放回原处：", ja = "segatools だけが使うファイルは {backup} に移しました。segatools に戻すときは元の場所に戻してください："));
            lines.push(moved.join(", "));
        }
        if !self.theirs.is_empty() {
            lines.push(text!(lang, en = "These settings were not imported. The DLLs above may read them from the segatools.ini next to sins.toml, so keep that file and change them there:", zh = "以下设置未导入。上述 DLL 可能会从 sins.toml 旁边的 segatools.ini 中自行读取，请保留该文件，并在其中修改：", ja = "次の設定は取り込んでいません。上の DLL が sins.toml の隣にある segatools.ini から自分で読むことがあるので、そのファイルは残し、変更もそこで行ってください："));
            lines.push(self.theirs.join(", "));
        }
        if !self.left.is_empty() {
            lines.push(text!(
                lang,
                en = "These settings have no equivalent in sins and were not imported:",
                zh = "以下设置在 sins 中没有对应项，未导入：",
                ja = "次の設定は sins に対応するものがなく、取り込んでいません："
            ));
            lines.push(self.left.join(", "));
        }
        lines.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segatools_settings_find_their_place() {
        let dir = std::env::temp_dir().join(format!("sins-segatools-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ini = dir.join("segatools.ini");
        std::fs::write(
            &ini,
            "; comment\n[vfs]\namfs=amfs\noption=\n[aime]\nenable=0\nscan=0x0D\nhighBaud=0\n\
             [gfx]\nwindowed=1\nframed=0\nmonitor=1\ndpiAware=0\n\
             [keychip]\nid=A69E-01A12345678 ; mine\nsubnet=192.168.123.0\n[gpio]\ndipsw1=0\n\
             [led15070]\nenable=1\n[io4]\ntest=0x70\n[aimeio]\npath=hinata.dll\nserverUrl=x\n[touch]\np1Enable=1\n",
        )
        .unwrap();
        let import = import(&ini).unwrap();
        let get =
            |key: &str| import.settings.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());
        assert_eq!(get("vfs.amfs"), Some(TomlValue::Str("amfs".into())));
        assert_eq!(get("vfs.option"), None);
        assert_eq!(get("devices.nfc"), Some(TomlValue::Bool(false)));
        assert_eq!(get("keyboard.nfc.scan"), Some(TomlValue::Str("0x0D".into())));
        assert_eq!(get("devices.nfc.baud"), None);
        assert_eq!(get("keychip.id"), Some(TomlValue::Str("A69E-01A12345678".into())));
        assert_eq!(get("keychip.subnet"), Some(TomlValue::Str("192.168.123.0".into())));
        assert_eq!(get("display.windowed"), Some(TomlValue::Bool(true)));
        assert_eq!(get("display.framed"), Some(TomlValue::Bool(false)));
        assert_eq!(get("display.monitor"), Some(TomlValue::Int(1)));
        assert_eq!(get("display.dpi_aware"), Some(TomlValue::Bool(false)));
        assert_eq!(get("amdaemon.delivery"), Some(TomlValue::Str("client".into())));
        assert_eq!(get("devices.led_2p"), Some(TomlValue::Bool(true)));
        assert_eq!(get("keyboard.cabinet.test"), Some(TomlValue::Str("0x70".into())));
        assert_eq!(import.dlls, ["hinata.dll"]);
        assert_eq!(import.theirs, ["[aimeio] serverurl", "[aime] highbaud", "[touch] p1enable"]);
        assert!(import.left.is_empty());
        assert_eq!(find(&[&dir]), Some(ini));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A folder as segatools leaves it, with `ini` as its `segatools.ini`.
    fn folder(name: &str, ini: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("sins-segatools-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("segatools.ini"), ini).unwrap();
        let wide: Vec<u8> = ".\\segatools.ini".bytes().flat_map(|b| [b, 0]).collect();
        for (file, text) in [
            ("start.bat", &b"@echo off\r\nstart \"AMDaemon\" /min inject_x64.exe -d -k chusanhook_x64.dll amdaemon.exe -c config_common.json\r\ninject_x86 -d -k \"oddname.dll\" chusanApp.exe\r\n"[..]),
            ("tools.bat", b"echo nothing of segatools here, not even injection\r\n"),
            ("inject_x64.exe", b"MZ"),
            ("inject_x86.exe", b"MZ"),
            ("chusanhook_x64.dll", b"MZ"),
            ("oddname.dll", b"MZ"),
            ("mai2hook.dll", &wide),
            ("gamehook.dll", b"MZ a DLL of the game itself"),
            ("amdaemon.exe", b"MZ"),
            ("chuniio.dll", b"MZ"),
            ("aime_x86.dll", b"MZ"),
        ] {
            std::fs::write(dir.join(file), text).unwrap();
        }
        dir
    }

    fn files(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn dlls_go_to_the_plugins_and_what_only_segatools_needed_is_set_aside() {
        let dir = folder(
            "tidy",
            "[chuniio]\npath32=aime_x86.dll\npath64=chuniio.dll\nkey=1\n[aimeio]\npath=gone.dll\n",
        );
        let plugins = dir.join(r"sins\plugins");
        let mut import = import(&dir.join("segatools.ini")).unwrap();
        assert_eq!(import.dlls, ["aime_x86.dll", "chuniio.dll", "gone.dll"]);
        assert_eq!(import.theirs, ["[chuniio] key"]);
        import.tidy(&plugins, &dir);
        assert_eq!(files(&plugins), ["aime_x86.dll", "chuniio.dll"]);
        assert_eq!(import.placed, ["aime_x86.dll", "chuniio.dll"]);
        assert_eq!(
            files(&dir.join(BACKUP)),
            [
                "chusanhook_x64.dll",
                "inject_x64.exe",
                "inject_x86.exe",
                "mai2hook.dll",
                "oddname.dll",
                "segatools.ini",
                "start.bat"
            ]
        );
        let ini = std::fs::read_to_string(dir.join("segatools.ini")).unwrap();
        assert!(
            ini.starts_with("; sins does not read this file") && ini.contains("key=1"),
            "{ini}"
        );
        // The DLLs read it, and the rest is not of segatools.
        assert_eq!(
            files(&dir),
            ["amdaemon.exe", "gamehook.dll", "segatools.ini", BACKUP, "sins", "tools.bat"]
        );
        let note = import.note("en");
        assert!(note.contains("in the sins\\plugins folder now"), "{note}");
        assert!(
            note.contains("Put these DLLs into the sins\\plugins folder:\n- gone.dll"),
            "{note}"
        );
        assert!(note.contains("start.bat"), "{note}");
        // Once more changes nothing.
        let before = (files(&dir), files(&plugins), files(&dir.join(BACKUP)));
        let mut again = super::import(&dir.join("segatools.ini")).unwrap();
        again.tidy(&plugins, &dir);
        assert_eq!(before, (files(&dir), files(&plugins), files(&dir.join(BACKUP))));
        assert_eq!(again.placed, ["aime_x86.dll", "chuniio.dll"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nothing_is_overwritten_and_the_ini_goes_too_when_no_dll_reads_it() {
        let dir = folder("keep", "[vfs]\namfs=amfs\n");
        std::fs::create_dir_all(dir.join(BACKUP)).unwrap();
        std::fs::write(dir.join(BACKUP).join("start.bat"), b"mine").unwrap();
        let mut import = import(&dir.join("segatools.ini")).unwrap();
        let said = import.tidy(&dir.join(r"sins\plugins"), &dir);
        assert!(said.iter().any(|line| line.starts_with("cannot put start.bat")), "{said:?}");
        assert_eq!(std::fs::read(dir.join(BACKUP).join("start.bat")).unwrap(), b"mine");
        assert!(dir.join("start.bat").is_file());
        assert!(!dir.join("segatools.ini").exists());
        assert_eq!(import.file, dir.join(BACKUP).join("segatools.ini"));
        // DLLs that no setting names are not plugins.
        assert!(dir.join("chuniio.dll").is_file() && !dir.join(r"sins\plugins").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn imported(name: &str, ini: &str) -> Import {
        let dir = std::env::temp_dir().join(format!("sins-keys-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("segatools.ini"), ini).unwrap();
        let import = import(&dir.join("segatools.ini")).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        import
    }

    #[test]
    fn the_keys_of_a_cabinet_are_imported_unless_another_dll_plays_it() {
        let keys = "[io3]\ncoin=0x74\nir=0\n[ir]\nir6=0x53\n[slider]\ncell1=0x41\ncell32=66\n";
        let import = imported("own", keys);
        let set: Vec<String> =
            import.settings.iter().map(|(k, v)| format!("{k} {}", v.as_str().unwrap())).collect();
        assert_eq!(
            set,
            [
                "keyboard.cabinet.coin 0x74",
                "keyboard.chuni.ir6 0x53",
                "keyboard.chuni.slider.16.up 0x41",
                "keyboard.chuni.slider.1.down 0x42"
            ]
        );
        // One key for all of the air sensors: segatools does not look at `[ir]` then.
        let one = imported("one", "[io3]\nir=0x20\n[ir]\nir1=0x53\n");
        assert!(one.settings.is_empty());
        assert_eq!(one.left, ["[io3] ir", "[ir] ir1"]);
        // A DLL for cards leaves the keys to sins, one for the cabinet has them itself.
        let cards = imported("cards", "[aimeio]\npath=a.dll\n[io4]\ntest=0x70\n");
        assert_eq!(cards.settings.len(), 1);
        let plays = imported("plays", &format!("{keys}[nico]\nport=3\n[chuniio]\npath=nico.dll\n"));
        assert!(plays.settings.is_empty() && plays.left.is_empty());
        assert_eq!(plays.theirs.len(), 6);
    }

    #[test]
    fn dlls_find_the_ini_in_the_working_folder() {
        let dir = folder("home", "[chuniio]\npath=chuniio.dll\n[io3]\nir=0xAA\n");
        let home = dir.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let mut import = import(&dir.join("segatools.ini")).unwrap();
        import.tidy(&home.join(r"sins\plugins"), &home);
        assert_eq!(files(&home), ["segatools.ini", "sins"]);
        assert!(dir.join(BACKUP).join("segatools.ini").is_file());
        assert!(!dir.join("segatools.ini").exists());
        assert_eq!(super::import(&home.join("segatools.ini")).unwrap().theirs, ["[io3] ir"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
