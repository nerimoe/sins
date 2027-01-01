//! Built-in `auto` plugin (`provides = ["auto"]`, config section `[auto]`), which keeps `sins.toml`
//! complete. It knows no game, and says nothing of one: which game is there, its plugin tells
//! (`game` of `sins`), each time sins starts, and that is in no file. When it starts:
//! - Creates the plugins folder if it does not exist yet.
//! - If `sins.toml` does not exist, it makes one once all plugins have started and a game is known
//!   to be there. In a folder without a game, it makes no file.
//!
//! Its hook `import` runs when it makes the file, and never again: a plugin that knows of what the
//! user has set before, such as for another tool, adds it (`migrate.segatools`). It is given and
//! gives text as in `sins.toml`: a line `<section>.<key> = <value>` for each setting, and lines
//! that start with `#` for what the user reads about it at the top of the file.
//!
//! sins reads the file again once plugins have started. Then, whenever sins starts, `auto` writes the
//! file again as plugins declare their settings (`sins.settings.declared`): in their order, with what
//! they say about them in the language of the config, and with defaults for what is missing, as comments.
//! One without a default is there as `# <key> =`, so that it is known to be there. What
//! is set stays, and so do settings that no running plugin declares, along with their comments.
//! What nothing uses (`sins.settings.unused`) is turned off at the end of the file, until
//! something uses it again, and what its plugin says can be nothing to it
//! (`sins.settings.dropped`) is removed.
//! The first line of the file, `# sins-version: <version> (<commit>)`, says which sins wrote it; a newer sins
//! changes that line and nothing else.
//!
//! Any external plugin declaring `provides = ["auto"]` replaces it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use sins_plugin::sins::Sins;

use sins_plugin::{config, Ctx, Hook, Plugin, Result, Update};
use winhook::dprintf;
use winhook::toml::{TomlDoc, TomlValue, OFF_MARK};

/// What became of the config.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoAction {
    /// It stays as it is.
    NoOp,
    /// It was brought up to date.
    Completed,
}

config! {
    pub struct Settings {
        /// Whether to write to sins.toml at all
        #[hidden]
        write_file: bool = true,
    }
}

pub struct Auto;

impl Plugin for Auto {
    const NAME: &'static str = "auto";
    const CATEGORY: sins_plugin::Category = sins_sega::category::SINS;
    const PROVIDES: &'static [&'static str] = &["auto"];
    type Config = Settings;
    type Uses = Sins;

    fn start(ctx: Ctx, settings: Settings, sins: Sins) -> Result<Self> {
        let import = ctx.provide("auto")?.hook("import")?;
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let may_write = settings.write_file && !sins.describing()?;
        let plugins = sins.plugins()?;
        if may_write && !plugins.is_empty() {
            ensure_plugins_dir(&cwd.join(&plugins));
        }
        let writer = Arc::new(Writer {
            sins,
            config: PathBuf::from(sins.config()?),
            may_write,
            import,
            kept: Mutex::default(),
        });
        let told = writer.clone();
        sins.state("sins.settings.declared")?.subscribe(move |u| {
            if let Some(data) = u.value {
                told.declared(Some(data));
            }
        })?;
        // A folder that has no config gets one when a game is known to be there.
        sins.state("game")?.subscribe(move |_| writer.declared(None))?;
        Ok(Self)
    }

    /// It only does something when sins starts.
    fn update(&mut self, _: Ctx, _: Settings) -> Result<Update> {
        Ok(Update::Applied)
    }
}

/// What was declared, by key and by table, in which language, and what was not to stay.
type Seen = (
    BTreeMap<String, (Option<TomlValue>, String)>,
    BTreeMap<String, String>,
    String,
    (BTreeSet<String>, BTreeSet<String>),
);

/// What `auto` goes by from one time that it writes the config to the next.
#[derive(Default)]
struct Kept {
    /// What plugins have declared last, as sins said it.
    declared: Option<Vec<u8>>,
    seen: Option<Seen>,
    /// What the plugins that added to the config when it was made say about it.
    note: Option<String>,
}

struct Writer {
    sins: Sins,
    config: PathBuf,
    /// Whether it may make a config where there is none.
    may_write: bool,
    /// Asks plugins what goes into a new config.
    import: Hook,
    kept: Mutex<Kept>,
}

impl Writer {
    /// Makes the config for a folder that has none, once a game is known to be there: with what
    /// plugins know that the user has set before. False if there is nothing to make.
    fn generate(&self, kept: &mut Kept) -> bool {
        if !self.may_write || self.config.exists() {
            return false;
        }
        if self.sins.game().unwrap_or_default().is_empty() {
            return false;
        }
        if let Some(parent) = self.config.parent().filter(|p| !p.as_os_str().is_empty()) {
            let _ = std::fs::create_dir_all(parent);
        }
        // It is there before plugins are asked, who may put away what they have it from.
        let header = header(crate::config::language(""));
        if !write(&self.config, &header, "generated") {
            return false;
        }
        let added = String::from_utf8_lossy(&self.import.run(&[]).1).into_owned();
        let doc = TomlDoc::parse(&added);
        let entries: Vec<Entry> = doc
            .keys()
            .iter()
            .map(|key| (key.clone(), doc.peek(key).cloned(), String::new()))
            .collect();
        let nothing = (BTreeMap::new(), BTreeSet::new());
        if let Some(text) = merge_missing_keys_into_toml(&header, &entries, &nothing.0, &nothing.1)
        {
            write(&self.config, &text, "imported settings into");
        }
        let note: Vec<&str> =
            added.lines().map(str::trim).filter(|line| line.starts_with('#')).collect();
        kept.note = (!note.is_empty()).then(|| uncomment(&note.join("\n")));
        true
    }

    /// Plugins have declared their settings anew, as `data` has it, or it has become known which
    /// game is there: the config is written as it is to be now, if that is another.
    fn declared(&self, data: Option<&[u8]>) {
        let mut kept = self.kept.lock().unwrap();
        if let Some(data) = data {
            kept.declared = Some(data.to_vec());
        }
        // Before that not all plugins have started, and one may have something for a new config.
        let Some(data) = kept.declared.clone() else { return };
        if self.generate(&mut kept) {
            kept.seen = None;
        }
        let sins = self.sins;
        let mut declared = Declared::decode(&data);
        // sins says what nothing uses, and what is to go, before it says what is declared.
        let keys = |state: &str| -> BTreeSet<String> {
            let text = sins.state(state).ok().and_then(|state| {
                state.value(|v| v.map(|data| String::from_utf8_lossy(data).into_owned()))
            });
            text.iter().flat_map(|text| text.lines()).map(str::to_string).collect()
        };
        declared.unused = keys("sins.settings.unused");
        declared.dropped = keys("sins.settings.dropped");
        let lists = (declared.unused.clone(), declared.dropped.clone());
        let lang = sins.language().unwrap_or_default();
        let should_refresh = match &mut kept.seen {
            None => {
                kept.seen = Some((
                    declared
                        .settings
                        .iter()
                        .map(|(k, v, c)| (k.clone(), (v.clone(), c.clone())))
                        .collect(),
                    declared.sections.clone(),
                    lang.clone(),
                    lists,
                ));
                true
            }
            Some((seen_settings, seen_sections, seen_lang, seen_lists)) => {
                let mut changed = *seen_lang != lang || *seen_lists != lists;
                if changed {
                    (*seen_lang, *seen_lists) = (lang.clone(), lists);
                }
                for (k, v, c) in &declared.settings {
                    if seen_settings.get(k) != Some(&(v.clone(), c.clone())) {
                        seen_settings.insert(k.clone(), (v.clone(), c.clone()));
                        changed = true;
                    }
                }
                for (t, c) in &declared.sections {
                    if seen_sections.get(t) != Some(c) {
                        seen_sections.insert(t.clone(), c.clone());
                        changed = true;
                    }
                }
                changed
            }
        };
        if !should_refresh {
            return;
        }
        let note = kept.note.clone();
        let version =
            version_line(&sins.version().unwrap_or_default(), &sins.commit().unwrap_or_default());
        let _ = refresh(&self.config, &declared, &lang, note.as_deref(), &version);
    }
}

/// A setting: key, value if there is one, and what it means.
type Entry = (String, Option<TomlValue>, String);

/// What running plugins say about their settings, see `sins.settings.declared`.
#[derive(Default)]
pub struct Declared {
    settings: Vec<Entry>,
    /// What users read about a table, by table.
    sections: BTreeMap<String, String>,
    /// The keys that nothing uses, see `sins.settings.unused`.
    unused: BTreeSet<String>,
    /// The keys that are to be removed, see `sins.settings.dropped`.
    dropped: BTreeSet<String>,
}

impl Declared {
    fn decode(data: &[u8]) -> Self {
        let mut declared = Self::default();
        let Some(TomlValue::Array(items)) = TomlValue::decode(data) else {
            return declared;
        };
        for item in items {
            let TomlValue::Array(parts) = item else { continue };
            match <[TomlValue; 3]>::try_from(parts) {
                Ok([TomlValue::Str(key), TomlValue::Array(mut default), TomlValue::Str(doc)]) => {
                    declared.settings.push((key, default.pop(), doc))
                }
                Ok(_) => {}
                Err(parts) => {
                    if let Ok([TomlValue::Str(table), TomlValue::Str(doc)]) =
                        <[_; 2]>::try_from(parts)
                    {
                        declared.sections.insert(table, doc);
                    }
                }
            }
        }
        declared
    }
}

/// Whether `[auto]` lets sins change the file it has.
fn may_change(doc: &TomlDoc) -> bool {
    doc.get_bool("auto.enable", true) && doc.get_bool("auto.write_file", true)
}

fn write(path: &Path, text: &str, what: &str) -> bool {
    let tmp = path.with_extension("toml.tmp");
    let res = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, path)).or_else(|_| {
        let _ = std::fs::remove_file(&tmp);
        std::fs::write(path, text)
    });
    match res {
        Ok(()) => {
            dprintf!("Auto: {what} {}\n", path.display());
            true
        }
        Err(e) => {
            dprintf!("Auto: failed to write {}: {e}\n", path.display());
            false
        }
    }
}

/// Creates the plugins folder if it does not exist yet.
fn ensure_plugins_dir(dir: &Path) -> bool {
    if dir.as_os_str().is_empty() || dir.exists() {
        return false;
    }
    match std::fs::create_dir_all(dir) {
        Ok(()) => {
            dprintf!("Auto: created {}\n", dir.display());
            true
        }
        Err(e) => {
            dprintf!("Auto: failed to create {}: {e}\n", dir.display());
            false
        }
    }
}

/// Comments in a file, by what they are above.
#[derive(Default)]
struct Comments {
    /// At the top, but for what sins writes there.
    top: Vec<String>,
    keys: BTreeMap<String, String>,
    tables: BTreeMap<String, String>,
}

impl Comments {
    /// `None` if there is a setting that `doc` has not understood, so that the file must stay as it
    /// is.
    fn of(text: &str, doc: &TomlDoc, declared: &BTreeSet<&str>) -> Option<Self> {
        let ours: Vec<String> = ["en", "zh", "ja"]
            .iter()
            .flat_map(|lang| header(lang).lines().map(str::to_string).collect::<Vec<_>>())
            .collect();
        let ours = |line: &String| ours.contains(line) || line.starts_with(VERSION_MARK);
        let mut comments = Self::default();
        let (mut table, mut pending, mut depth) = (None::<String>, Vec::<String>::new(), 0i32);
        for line in text.lines() {
            let trimmed = line.trim();
            if depth > 0 {
                depth += brackets(trimmed);
                continue;
            }
            if trimmed.starts_with(OFF_MARK) {
                // What is turned off, with what sins says about it above: the caller has them.
                pending.clear();
            } else if trimmed.starts_with('#') {
                // A default that sins writes, with what it says about it above.
                let default = trimmed.trim_start_matches('#').split_once('=').map(|(key, _)| {
                    let key = key.trim();
                    table.as_ref().map_or(key.to_string(), |t| format!("{t}.{key}"))
                });
                if default.is_some_and(|key| declared.contains(key.as_str())) {
                    pending.clear();
                    continue;
                }
                pending.push(trimmed.to_string());
            } else if trimmed.is_empty() {
                if table.is_none() {
                    comments.top.extend(pending.drain(..).filter(|l| !ours(l)));
                }
                pending.clear();
            } else if let Some(name) = table_name(trimmed) {
                if table.is_none() {
                    comments.top.retain(|l| !ours(l));
                }
                let block = std::mem::take(&mut pending).join("\n");
                comments.tables.insert(name.clone(), block);
                table = Some(name);
            } else if let Some((key, value)) = trimmed.split_once('=') {
                let key = key.trim();
                let full = table.as_ref().map_or(key.to_string(), |t| format!("{t}.{key}"));
                doc.peek(&full)?;
                depth = brackets(value.split('#').next().unwrap_or(""));
                comments.keys.insert(full, std::mem::take(&mut pending).join("\n"));
            } else {
                return None;
            }
        }
        Some(comments)
    }
}

/// How many more `[` than `]` there are, which says that a list goes on in the next line.
fn brackets(text: &str) -> i32 {
    text.chars()
        .map(|c| match c {
            '[' => 1,
            ']' => -1,
            _ => 0,
        })
        .sum()
}

/// Writes the file again with everything that running plugins declare: in their order, with what
/// they say about it in `lang`, and what is set or else the default. What no running plugin
/// declares stays with its comments, next to what is most alike. `note` goes to the top, below
/// `version`, the first line, which tells which sins wrote the file.
///
/// What nothing uses (`declared.unused`) is turned off: it goes to the end of the file, as
/// [`OFF_MARK`] lines, so that the file only sets what counts. It comes back by itself once
/// something uses it again, such as when its plugin is back. What its plugin says can be nothing
/// to it (`declared.dropped`) is removed, wherever it is.
fn refresh(
    config_path: &Path,
    declared: &Declared,
    lang: &str,
    note: Option<&str>,
    version: &str,
) -> AutoAction {
    if declared.settings.is_empty() {
        return AutoAction::NoOp;
    }
    let _writing = crate::config::WRITING.lock().unwrap();
    let Ok(existing) = std::fs::read_to_string(config_path) else {
        return AutoAction::NoOp;
    };
    let doc = TomlDoc::parse(&existing);
    if !may_change(&doc) {
        return AutoAction::NoOp;
    }
    let keys: BTreeSet<&str> = declared.settings.iter().map(|(key, ..)| key.as_str()).collect();
    let Some(comments) = Comments::of(&existing, &doc, &keys) else {
        dprintf!(
            "Auto: {} has what sins does not understand, so it stays as it is\n",
            config_path.display()
        );
        return AutoAction::NoOp;
    };
    let set = doc.keys_with_prefix("");
    // What nothing uses, set or turned off before, is turned off. `gone` are the keys that are set
    // now and will not be.
    let (mut off, mut back) = (BTreeMap::new(), BTreeMap::new());
    let (mut gone, mut newly, mut removed) = (BTreeSet::new(), Vec::new(), BTreeSet::new());
    let was_off = doc.off().iter().map(|(key, value)| (key.as_str(), value, false));
    let is_set = set.iter().map(|key| (*key, doc.peek(key).expect("listed"), true));
    for (key, value, set) in was_off.chain(is_set) {
        if declared.dropped.contains(key) {
            gone.extend(set.then_some(key));
            removed.insert(key);
            continue;
        }
        if !declared.unused.contains(key) {
            // In use again, unless the player has set it anew in the meantime.
            if !set && doc.peek(key).is_none() {
                back.insert(key.to_string(), value);
            }
            continue;
        }
        if set {
            gone.insert(key);
        }
        off.insert(key, value);
        newly.extend(set.then_some(key));
    }
    if !newly.is_empty() {
        dprintf!(
            "Auto: nothing uses {}: turned off in {}\n",
            newly.join(", "),
            config_path.display()
        );
    }
    if !removed.is_empty() {
        let keys: Vec<&str> = removed.into_iter().collect();
        dprintf!(
            "Auto: {} can be nothing to its plugin: removed from {}\n",
            keys.join(", "),
            config_path.display()
        );
    }
    if !back.is_empty() {
        let keys: Vec<&str> = back.keys().map(String::as_str).collect();
        dprintf!("Auto: {} in use again: back in {}\n", keys.join(", "), config_path.display());
    }
    // What is set, as far as the new file goes.
    let value_of = |key: &str| match gone.contains(key) {
        true => None,
        false => doc.peek(key).or_else(|| back.get(key).copied()),
    };
    let mut entries: Vec<Entry> = declared
        .settings
        .iter()
        .map(|(key, default, comment)| {
            let value = value_of(key).or(default.as_ref());
            (key.clone(), value.cloned(), comment.clone())
        })
        .collect();
    // What the player has not set is written as a comment, so that it is plain what they have.
    let defaults: BTreeSet<String> =
        keys.iter().filter(|key| value_of(key).is_none()).map(|key| key.to_string()).collect();
    let others = set.iter().copied().chain(back.keys().map(String::as_str));
    let others: Vec<Entry> = others
        .filter(|key| !entries.iter().any(|e| e.0 == *key))
        .filter_map(|key| {
            let comment = comments.keys.get(key).map(|c| uncomment(c)).unwrap_or_default();
            Some((key.to_string(), Some(value_of(key)?.clone()), comment))
        })
        .collect();
    for other in others {
        let alike = |(key, ..): &Entry| {
            key.split('.').zip(other.0.split('.')).take_while(|(a, b)| a == b).count()
        };
        let best = entries.iter().map(alike).max().unwrap_or(0);
        let at = entries.iter().rposition(|e| alike(e) == best).map_or(entries.len(), |at| at + 1);
        entries.insert(at, other);
    }
    let mut sections = declared.sections.clone();
    for (table, comment) in &comments.tables {
        if !sections.contains_key(table) && !comment.is_empty() {
            sections.insert(table.clone(), uncomment(comment));
        }
    }
    let mut top = format!("{version}\n{}", header(lang));
    let mut extra: Vec<String> = note
        .into_iter()
        .flat_map(|n| n.lines())
        .map(|l| format!("# {l}").trim_end().to_string())
        .collect();
    for line in &comments.top {
        if !extra.contains(line) {
            extra.push(line.clone());
        }
    }
    if !extra.is_empty() {
        top.push('\n');
        top.extend(extra.iter().map(|line| format!("{line}\n")));
    }
    let Some(mut text) = merge_missing_keys_into_toml(&top, &entries, &sections, &defaults) else {
        return AutoAction::NoOp;
    };
    if !off.is_empty() {
        text.push('\n');
        text.extend(off_header(lang).lines().map(|line| format!("# {line}\n")));
        text.extend(
            off.iter().map(|(key, value)| format!("{OFF_MARK} {key} = {}\n", value.to_toml())),
        );
    }
    let nl = if existing.contains("\r\n") { "\r\n" } else { "\n" };
    let text = text.replace("\r\n", "\n").replace('\n', nl);
    if text == existing {
        return AutoAction::NoOp;
    }
    match write(config_path, &text, "brought the settings and what they mean up to date in") {
        true => AutoAction::Completed,
        false => AutoAction::NoOp,
    }
}

/// What sins says above the settings that it has turned off.
fn off_header(lang: &str) -> String {
    sins_plugin::text!(crate::config::language(lang), en = "Not in use\nNo plugin uses these settings, so sins has turned them off. They are restored automatically when the plugin that uses them returns.\nTo restore one manually, remove the #~ and write it back into its section.", zh = "未使用\n以下设置没有任何插件使用，已由 sins 停用。使用它们的插件恢复后，设置自动恢复。\n手动恢复时，删除 #~ 并写回原来的段。", ja = "未使用\n以下の設定を使うプラグインがないため、sins が無効にしました。使うプラグインが戻れば自動で元に戻ります。\n自分で戻すには、#~ を外して元のセクションに書きます。")
}

/// A comment block without its `#`.
fn uncomment(block: &str) -> String {
    let line = |l: &str| {
        let l = l.trim_start_matches('#');
        l.strip_prefix(' ').unwrap_or(l).to_string()
    };
    block.lines().map(line).collect::<Vec<_>>().join("\n")
}

/// What a generated file starts with: what it is, and what to change for what people usually want.
/// What the line that says which sins wrote the file starts with.
const VERSION_MARK: &str = "# sins-version:";

/// The first line of the file: the version of sins, and the commit it was built from if it says.
fn version_line(version: &str, commit: &str) -> String {
    let version = if version.is_empty() { env!("CARGO_PKG_VERSION") } else { version };
    match commit.get(..7) {
        Some(short) => format!("{VERSION_MARK} {version} ({short})"),
        None => format!("{VERSION_MARK} {version}"),
    }
}

fn header(lang: &str) -> String {
    let text = sins_plugin::text!(lang, en = "Generated by the auto plugin of sins.

[sins.*] are the settings of sins itself. Every other section is a plugin, built in or third-party.
A plugin can be turned off or replaced by another one. To turn a section off means to write enable = false in it, here and below.
Plugin settings take effect immediately, those of [sins.*] when the game starts again.
A key = value after # is a default. Remove the # and change it to make it your own setting; while the # is there, it follows the default.

Common cases
- Playing with the keyboard: nothing to change. To change keys, write full control IDs under [keyboard], e.g. cabinet.test = 'F1', chuni.slider.1.up = 'S', nfc.scan = 'Enter'. `sins.exe --describe` lists all controls.
- Scanning a card: while nfc.scan (Enter by default) is held, the card from the card files is on the reader, see [emulate.nfc.card_file].
- A card reader with a plugin for sins or an aimeio DLL: put it into the sins\\plugins folder and change nothing else.
- A card reader that talks to the game directly (an original or compatible one): turn nfc off in [devices].
- A real IO4 or a compatible one: nothing to change, [real] picks it up. Turn io4 off in [devices] only if the game must talk to it directly.
- Going online: put the server address into default of [dns], and the serial number the server gave you, if any, into id of [keychip].
- Starting the game manually: turn [launch] off.", zh = "由 sins 的 auto 插件生成。

[sins.*] 是 sins 本身的设置，其余每一段对应一个插件（内置与第三方相同）。
插件可以关闭，也可以替换为其他插件。“关闭”指在该段中写入 enable = false，下文同。
插件的设置修改后立即生效，[sins.*] 的设置在重新启动游戏后生效。
以 # 开头的 键 = 值 为默认值。删除 # 并修改后成为自定义设置；保留 # 时随默认值更新。

常见用法
- 键盘游玩：无需修改。更改按键时，在 [keyboard] 中填写完整的操作 ID，例如 cabinet.test = 'F1'、chuni.slider.1.up = 'S'、nfc.scan = 'Enter'。运行 `sins.exe --describe` 可列出全部操作。
- 刷卡：按住 nfc.scan（默认 Enter）时，卡号文件中的卡视为放在读卡器上，见 [emulate.nfc.card_file]。
- 读卡器带有 sins 插件或 aimeio DLL：将其放入 sins\\plugins 文件夹，其余保持默认。
- 读卡器可直接与游戏通信（官方或兼容产品）：在 [devices] 中关闭 nfc。
- 使用真实 IO4 或兼容板：无需修改，[real] 会自动接入。仅在需要游戏直接与它通信时在 [devices] 中关闭 io4。
- 连接服务器：在 [dns] 的 default 中填写服务器地址；服务器提供了序列号时，填入 [keychip] 的 id。
- 手动启动游戏：关闭 [launch]。", ja = "sins の auto プラグインが生成しました。

[sins.*] は sins 本体の設定です。それ以外の各セクションはプラグインで（内蔵も外部も同じ）、
オフにしたり、別のプラグインに置き換えたりできます。セクションを「オフにする」とは、そこに enable = false と書くことで、以下の説明でも同じ意味です。プラグインの設定は変更するとすぐ反映され、[sins.*] はゲームの再起動が必要です。
# が付いた キー = 値 は初期値です。# を外して変えるとあなたの設定になります。付いたままなら、初期値が変わればそれに従います。

よくある使い方
- キーボードで遊ぶ：そのままで大丈夫です。変更する場合は [keyboard] に完全 ID（cabinet.test = 'F1'、chuni.slider.1.up = 'S'、nfc.scan = 'Enter' など）を書きます。一覧は `sins.exe --describe` で確認できます。
- カードをかざす：nfc.scan（初期設定は Enter）を押している間、カードファイルのカードがリーダーに置かれます。[emulate.nfc.card_file] を参照。
- カードリーダーに sins のプラグインか aimeio DLL がある：sins\\plugins フォルダーに入れ、ほかはそのままにします。
- カードリーダーがそれ自体でゲームと通信できる（純正品か互換品）：[devices] の nfc をオフにします。
- 本物の IO4 か互換ボードを使う：変更は不要で、[real] が自動で接続します。ゲームに直接通信させる場合のみ [devices] の io4 をオフにします。
- サーバーにつなぐ：[dns] の default にサーバーのアドレスを書きます。シリアル番号をもらった場合は [keychip] の id に書きます。
- sins にゲームを起動させない：[launch] をオフにします。");
    text.lines().map(|line| format!("# {line}").trim_end().to_string() + "\n").collect()
}

/// Merges missing dotted keys (`table.leaf`) into `existing` TOML without overwriting existing keys
/// or creating duplicate `[table]` headers. New tables get what `sections` say about them and about
/// the tables they are in, and the keys in `defaults` are written as comments. Returns `None` if
/// nothing needed to be added.
pub fn merge_missing_keys_into_toml(
    existing: &str,
    entries: &[Entry],
    sections: &BTreeMap<String, String>,
    defaults: &BTreeSet<String>,
) -> Option<String> {
    let mut table_order: Vec<String> = Vec::new();
    let mut grouped: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (full_key, val, doc) in entries {
        let Some((table, leaf)) = full_key.rsplit_once('.') else {
            continue;
        };
        if table.is_empty() || leaf.is_empty() {
            continue;
        }
        if !grouped.contains_key(table) {
            table_order.push(table.to_string());
        }
        let lines = grouped.entry(table.to_string()).or_default();
        if !doc.is_empty() && !lines.is_empty() {
            lines.push(String::new());
        }
        lines.extend(doc.lines().map(|line| format!("# {line}").trim_end().to_string()));
        let hash = if defaults.contains(full_key) { "# " } else { "" };
        lines.push(match val {
            Some(val) => format!("{hash}{leaf} = {}", val.to_toml()),
            // It is for the user to say: there is nothing to follow.
            None => format!("# {leaf} ="),
        });
    }
    if table_order.is_empty() {
        return None;
    }

    let nl = if existing.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> =
        existing.lines().map(|l| l.trim_end_matches('\r').to_string()).collect();
    let mut append_tables: Vec<(String, Vec<String>)> = Vec::new();

    for table in table_order {
        let pairs = grouped.remove(&table).unwrap_or_default();
        if pairs.is_empty() {
            continue;
        }
        if let Some(header_idx) = find_table_header(&lines, &table) {
            // Find the end of this table (before the next `[...]` header), skipping trailing blank lines.
            let mut end_idx = lines.len();
            for (idx, line) in lines.iter().enumerate().skip(header_idx + 1) {
                if is_table_header(line) {
                    end_idx = idx;
                    break;
                }
            }
            while end_idx > header_idx + 1 && lines[end_idx - 1].trim().is_empty() {
                end_idx -= 1;
            }
            lines.splice(end_idx..end_idx, pairs);
        } else {
            append_tables.push((table, pairs));
        }
    }

    let mut out = lines.join(nl);
    if !out.is_empty() && !out.ends_with(nl) {
        out.push_str(nl);
    }
    // Sections that have a table already, or that have been told about, are not told about again.
    let mut told: Vec<String> = lines.iter().filter_map(|line| table_name(line)).collect();
    for (table, pairs) in append_tables {
        if !out.is_empty() && !out.ends_with(&format!("{nl}{nl}")) {
            out.push_str(nl);
        }
        let parts: Vec<&str> = table.split('.').collect();
        for n in 1..=parts.len() {
            let section = parts[..n].join(".");
            if told.contains(&section) {
                continue;
            }
            if let Some(comment) = sections.get(&section).filter(|c| !c.is_empty()) {
                for line in comment.lines() {
                    out.push_str(format!("# {line}").trim_end());
                    out.push_str(nl);
                }
                // What a table is in stands apart from what the table is.
                if n < parts.len() {
                    out.push_str(nl);
                }
                told.push(section);
            }
        }
        told.push(table.clone());
        out.push_str(&format!("[{table}]{nl}"));
        for line in pairs {
            out.push_str(&format!("{line}{nl}"));
        }
    }
    Some(out)
}

fn strip_toml_comment(line: &str) -> &str {
    let trimmed = line.trim();
    if trimmed.starts_with('[') {
        trimmed.split('#').next().unwrap_or(trimmed).trim()
    } else {
        trimmed
    }
}

fn is_table_header(line: &str) -> bool {
    let s = strip_toml_comment(line);
    s.starts_with('[') && s.ends_with(']')
}

/// The table that `line` starts, if it does.
fn table_name(line: &str) -> Option<String> {
    let s = strip_toml_comment(line);
    let name = s.strip_prefix('[')?.strip_suffix(']')?;
    (!name.starts_with('[')).then(|| name.trim().to_string())
}

fn find_table_header(lines: &[String], table: &str) -> Option<usize> {
    lines.iter().position(|line| {
        let s = strip_toml_comment(line);
        s.starts_with('[')
            && s.ends_with(']')
            && !s.starts_with("[[")
            && s[1..s.len() - 1].trim() == table
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use winhook::toml::TomlDoc;

    static TMP_SEQ: AtomicU32 = AtomicU32::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let n = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("sins-auto-test-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn comments_are_new_whenever_sins_starts_and_what_users_wrote_stays() {
        let dir = temp_dir("refresh");
        let cfg = dir.join("sins.toml");
        std::fs::write(
            &cfg,
            "# Mine, at the top\n\n# Old words\n[a]\n# Old words\nport = 5\n\n# Off for now\n[gone]\n\
             # Do not forget\nx = 1\n",
        )
        .unwrap();
        let declared = Declared {
            settings: vec![
                ("a.port".into(), Some(TomlValue::Int(1)), "端口\n读卡器所在的口".into()),
                ("a.on".into(), Some(TomlValue::Bool(true)), "启用".into()),
                ("a.limit".into(), None, "上限\n不设置则没有".into()),
            ],
            sections: [("a".to_string(), "甲".to_string())].into(),
            ..Declared::default()
        };
        assert_eq!(
            refresh(&cfg, &declared, "zh", None, &version_line("1.2.3", "abcdef0123")),
            AutoAction::Completed
        );
        let text = std::fs::read_to_string(&cfg).unwrap();
        let doc = TomlDoc::parse(&text);
        assert_eq!(doc.get_u32("a.port", 0), 5);
        // What is not set is there to read, but not set.
        assert!(doc.get("a.on").is_none());
        assert_eq!(doc.get_u32("gone.x", 0), 1);
        for line in [
            "# Mine, at the top",
            "# 甲\n[a]",
            "# 端口\n# 读卡器所在的口\nport = 5",
            "# Off for now\n[gone]",
            "# Do not forget\nx = 1",
            "# 启用\n# on = true",
            "# 上限\n# 不设置则没有\n# limit =",
        ] {
            assert!(text.contains(line), "{line}\n{text}");
        }
        assert!(!text.contains("Old words"), "{text}");
        assert!(
            text.starts_with(&format!("# sins-version: 1.2.3 (abcdef0)\n{}", header("zh"))),
            "{text}"
        );
        // A new sins changes the line, and only that: the old one does not stay as a comment.
        let newer = version_line("1.3.0", "");
        assert_eq!(refresh(&cfg, &declared, "zh", None, &newer), AutoAction::Completed);
        let text = std::fs::read_to_string(&cfg).unwrap();
        assert!(text.starts_with(&format!("# sins-version: 1.3.0\n{}", header("zh"))), "{text}");
        assert_eq!(text.matches("sins-version").count(), 1, "{text}");
        let same = version_line("1.2.3", "abcdef0123");
        assert_eq!(refresh(&cfg, &declared, "zh", None, &same), AutoAction::Completed);
        // Once it is up to date, it stays as it is.
        assert_eq!(
            refresh(&cfg, &declared, "zh", None, &version_line("1.2.3", "abcdef0123")),
            AutoAction::NoOp
        );
        // What the player sets is theirs, even when it is the default.
        let set = std::fs::read_to_string(&cfg).unwrap().replace("# on = true", "on = true");
        std::fs::write(&cfg, &set).unwrap();
        assert_eq!(
            refresh(&cfg, &declared, "zh", None, &version_line("1.2.3", "abcdef0123")),
            AutoAction::NoOp
        );
        assert!(TomlDoc::parse(&std::fs::read_to_string(&cfg).unwrap()).get_bool("a.on", false));
        // So it is with what has no default, and it is there to read again once it is not set.
        for (set, now) in [("# limit =", "limit = 3"), ("limit = 3", "")] {
            let text = std::fs::read_to_string(&cfg).unwrap();
            assert!(text.contains(set), "{text}");
            std::fs::write(&cfg, text.replace(set, now)).unwrap();
            let same = version_line("1.2.3", "abcdef0123");
            refresh(&cfg, &declared, "zh", None, &same);
            let text = std::fs::read_to_string(&cfg).unwrap();
            let want = if now.is_empty() { "# limit =" } else { now };
            assert!(text.contains(&format!("# 上限\n# 不设置则没有\n{want}\n")), "{text}");
        }
        // What sins does not understand, it does not touch.
        std::fs::write(&cfg, "[a]\nport = { x = 1 }\n").unwrap();
        assert_eq!(
            refresh(&cfg, &declared, "zh", None, &version_line("1.2.3", "abcdef0123")),
            AutoAction::NoOp
        );
        assert_eq!(std::fs::read_to_string(&cfg).unwrap(), "[a]\nport = { x = 1 }\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_nothing_uses_is_turned_off_and_comes_back_with_its_plugin() {
        let dir = temp_dir("unused");
        let cfg = dir.join("sins.toml");
        std::fs::write(
            &cfg,
            "[a]\nport = 5\n\n# Mine\n[gone]\nname = \"x # y\"\nlist = [1, 2]\n\n[off]\nenable = false\n",
        )
        .unwrap();
        let settings = vec![("a.port".to_string(), Some(TomlValue::Int(1)), "Port".to_string())];
        let unused = ["gone.name", "gone.list"].map(str::to_string).into();
        let declared = Declared { settings: settings.clone(), unused, ..Declared::default() };
        let version = version_line("1.2.3", "");
        assert_eq!(refresh(&cfg, &declared, "en", None, &version), AutoAction::Completed);
        let text = std::fs::read_to_string(&cfg).unwrap();
        assert!(text.ends_with("#~ gone.list = [1, 2]\n#~ gone.name = \"x # y\"\n"), "{text}");
        assert!(text.contains("# Not in use\n# No plugin uses these settings"), "{text}");
        assert!(!text.contains("[gone]"), "{text}");
        // What belongs to a plugin that is off stays.
        assert!(text.contains("[off]\nenable = false\n"), "{text}");
        let doc = TomlDoc::parse(&text);
        assert_eq!(doc.peek("gone.name"), None);
        assert_eq!(doc.peek("a.port"), Some(&TomlValue::Int(5)));
        assert_eq!(doc.off().get("gone.name"), Some(&TomlValue::Str("x # y".into())));
        // As long as nothing uses them, they stay as they are.
        assert_eq!(refresh(&cfg, &declared, "en", None, &version), AutoAction::NoOp);

        // The plugin is back, and so are its settings: one that it declares, one that it does not.
        let mut settings = settings;
        settings.push(("gone.name".into(), Some(TomlValue::Str("default".into())), "Name".into()));
        let declared = Declared { settings, ..Declared::default() };
        assert_eq!(refresh(&cfg, &declared, "en", None, &version), AutoAction::Completed);
        let text = std::fs::read_to_string(&cfg).unwrap();
        assert!(!text.contains(OFF_MARK) && !text.contains("Not in use"), "{text}");
        let doc = TomlDoc::parse(&text);
        assert_eq!(doc.peek("gone.name"), Some(&TomlValue::Str("x # y".into())));
        assert_eq!(
            doc.peek("gone.list"),
            Some(&TomlValue::Array(vec![TomlValue::Int(1), TomlValue::Int(2)]))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What a plugin has no use for goes as the plugin says: aside, where it stays, or away.
    #[test]
    fn what_a_plugin_has_no_use_for_is_turned_off_or_removed_as_it_says() {
        let dir = temp_dir("refused");
        let cfg = dir.join("sins.toml");
        std::fs::write(
            &cfg,
            "[devices]\nnfc = false\nnfcc = false\n\n# Mine\n[devices.nfc]\nenable = true\n\n\
             #~ devices.io4.enable = true\n",
        )
        .unwrap();
        let settings: Vec<Entry> = ["io4", "nfc"]
            .map(|id| (format!("devices.{id}"), Some(TomlValue::Bool(true)), String::new()))
            .into();
        let keys = |keys: &[&str]| keys.iter().map(|key| key.to_string()).collect();
        let declared = |unused: &[&str], dropped: &[&str]| Declared {
            settings: settings.clone(),
            unused: keys(unused),
            dropped: keys(dropped),
            ..Declared::default()
        };
        let version = version_line("1.2.3", "");
        let dropped = ["devices.nfc.enable", "devices.io4.enable"];
        let said = declared(&["devices.nfcc"], &dropped);
        assert_eq!(refresh(&cfg, &said, "en", None, &version), AutoAction::Completed);
        let text = std::fs::read_to_string(&cfg).unwrap();
        let doc = TomlDoc::parse(&text);
        assert_eq!(doc.peek("devices.nfc"), Some(&TomlValue::Bool(false)), "{text}");
        assert!(doc.peek("devices.nfcc").is_none() && !text.contains(".enable"), "{text}");
        assert!(doc.peek("devices.nfc.enable").is_none() && doc.off().len() == 1, "{text}");
        assert!(
            text.ends_with("#~ devices.nfcc = false\n") && !text.contains("[devices."),
            "{text}"
        );
        // Nobody says anything of them any more, as they are not set: what is aside stays there
        // as long as nothing uses it, and what is gone is gone.
        let said = declared(&["devices.nfcc"], &[]);
        assert_eq!(refresh(&cfg, &said, "en", None, &version), AutoAction::NoOp);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn strings_keep_every_character() {
        for text in [
            "SDEZ",
            r"bin\amdaemon.exe -f",
            r"D:\Games\Maimai's\Sinmai.exe",
            "a\"b",
            "tab\there",
            "",
        ] {
            let doc =
                TomlDoc::parse(&format!("key = {}", TomlValue::Str(text.to_string()).to_toml()));
            assert_eq!(doc.get_str("key", "?"), text);
        }
        assert_eq!(TomlValue::Str(r"bin\a.exe".into()).to_toml(), r"'bin\a.exe'");
    }

    #[test]
    fn merge_missing_keys_inserts_into_existing_tables_and_appends_new_ones() {
        let existing =
            "[network_card]\nlisten = \"0.0.0.0:8765\"\n\n[dns]\ndefault = \"127.0.0.1\"\n";
        let entries = vec![
            (
                "network_card.hold_ms".to_string(),
                Some(TomlValue::Int(1000)),
                "How long\nit stays".to_string(),
            ),
            (
                "net_router.rules".to_string(),
                Some(TomlValue::Str("a=1\nb=2".to_string())),
                String::new(),
            ),
            ("net_router.log".to_string(), Some(TomlValue::Bool(false)), String::new()),
            ("net_router.sub.port".to_string(), Some(TomlValue::Int(8080)), String::new()),
        ];
        let merged =
            merge_missing_keys_into_toml(existing, &entries, &BTreeMap::new(), &BTreeSet::new())
                .unwrap();
        // Should NOT create a duplicate `[network_card]` header.
        assert_eq!(merged.matches("[network_card]").count(), 1);
        let doc = TomlDoc::parse(&merged);
        assert_eq!(doc.get_str("network_card.listen", ""), "0.0.0.0:8765");
        assert_eq!(doc.get_u32("network_card.hold_ms", 0), 1000);
        assert_eq!(doc.get_str("net_router.rules", ""), "a=1\nb=2");
        assert!(!doc.get_bool("net_router.log", true));
        assert_eq!(doc.get_u32("net_router.sub.port", 0), 8080);
        assert_eq!(doc.get_str("dns.default", ""), "127.0.0.1");
    }

    #[test]
    fn ensure_plugins_dir_creates_missing_folder_and_is_idempotent() {
        let dir = temp_dir("plugins-dir");
        let nested = dir.join("nested").join(r"sins\plugins");
        assert!(!nested.exists());
        assert!(ensure_plugins_dir(&nested));
        assert!(nested.is_dir());
        assert!(!ensure_plugins_dir(&nested));
        assert!(!ensure_plugins_dir(Path::new("")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn auto_creates_plugins_dir_from_sins_and_respects_flags() {
        let run = |tag: &str, cfg_text: &str, describe: &'static str| {
            let dir = temp_dir(tag);
            let cfg_path = dir.join("sins.toml");
            std::fs::write(&cfg_path, cfg_text).unwrap();
            let plugins_dir = dir.join(r"sins\plugins");
            let plugins_str = plugins_dir.to_string_lossy().into_owned();
            let cfg_str = cfg_path.to_string_lossy().into_owned();
            let bus: &'static bus::Bus = Box::leak(Box::default());
            let context: &'static crate::host::Context = Box::leak(Box::new(
                crate::host::Context::new(bus, std::sync::Arc::new(TomlDoc::parse(cfg_text))),
            ));
            let mock_sins = crate::loader::builtin_spec(move |reg| {
                reg.name("sins");
                let _ = reg.provides("sins");
                reg.on_init(move |ctx| {
                    let svc = ctx.provide("sins")?;
                    let mut held = Vec::new();
                    for (k, v) in [
                        ("config", cfg_str.as_bytes()),
                        ("plugins", plugins_str.as_bytes()),
                        ("describe", describe.as_bytes()),
                        ("language", b"en"),
                        ("game", b""),
                    ] {
                        let s = svc.state(k, sins_plugin::MergeMode::Highest)?;
                        s.set(v);
                        held.push(s);
                    }
                    ctx.on_stop(move || drop(held));
                    let _ = svc.state("sins.settings.declared", sins_plugin::MergeMode::Latest)?;
                    Ok(())
                });
            });
            let auto = crate::loader::builtin_spec(sins_plugin::plugin::register::<Auto>);
            context.instances.add([mock_sins, auto]);
            context.instances.configure_quietly(context);
            let created = plugins_dir.is_dir();
            context.instances.stop_all(context);
            let _ = std::fs::remove_dir_all(&dir);
            created
        };

        assert!(run("auto-plugins-default", "", ""));
        assert!(!run("auto-plugins-no-write", "[auto]\nwrite_file = false\n", ""));
        assert!(!run("auto-plugins-describe", "", "1"));
        assert!(!run("auto-plugins-disabled", "[auto]\nenable = false\n", ""));
    }

    #[test]
    fn auto_is_idempotent_across_repeated_and_shrinking_declared_updates() {
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        sins_plugin::config! {
            struct Demo1Cfg {
                #[name(en = "X")]
                #[doc(en = "Demo setting")]
                x: i64 = 1,
            }
        }
        struct Demo1;
        impl Plugin for Demo1 {
            const NAME: &'static str = "demo";
            type Config = Demo1Cfg;
            type Uses = ();
            fn start(_: Ctx, _: Demo1Cfg, (): ()) -> Result<Self> {
                Ok(Self)
            }
        }

        sins_plugin::config! {
            struct Demo2Cfg {
                #[name(en = "Y")]
                #[doc(en = "Second setting")]
                y: bool = true,
            }
        }
        struct Demo2;
        impl Plugin for Demo2 {
            const NAME: &'static str = "demo2";
            type Config = Demo2Cfg;
            type Uses = ();
            fn start(_: Ctx, _: Demo2Cfg, (): ()) -> Result<Self> {
                Ok(Self)
            }
        }

        let dir = temp_dir("auto-idempotent");
        let cfg = dir.join("sins.toml");
        std::fs::write(&cfg, "[demo]\nx = 2\n").unwrap();

        let bus: &'static bus::Bus = Box::leak(Box::default());
        let core = crate::Core {
            config: cfg.clone(),
            plugins: dir.join("plugins"),
            ..std::default::Default::default()
        };
        let host = crate::Host::new(bus, core.clone());
        let ctx = host.context();

        let bridge = std::sync::Arc::new(crate::core::CoreBridge::new(core));
        let settled_bridge = std::sync::Arc::clone(&bridge);
        ctx.set_on_settled(move |c| {
            let lang = crate::config::language(&c.doc().get_str("sins.language", ""));
            settled_bridge.settings_declared(&c.instances.declared(lang));
        });

        let demo = crate::loader::collect_builtin(
            bus::PluginOrder::builtin(0, 1),
            sins_plugin::plugin::register::<Demo1>,
        );
        let auto = crate::loader::collect_builtin(
            bus::PluginOrder::builtin(0, 2),
            sins_plugin::plugin::register::<Auto>,
        );
        ctx.instances.add([
            crate::core::spec(bus::PluginOrder::builtin(0, 0), std::sync::Arc::clone(&bridge)),
            demo,
            auto,
        ]);
        ctx.instances.configure_quietly(ctx);

        let wait_contains = |needle: &str| {
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                let text = std::fs::read_to_string(&cfg).unwrap();
                if text.contains(needle) {
                    return text;
                }
                assert!(Instant::now() < deadline, "timed out waiting for '{needle}' in:\n{text}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let initial = wait_contains("# Demo setting");
        assert!(initial.contains("x = 2"), "{initial}");

        // Overwrite with an un-alphabetized key pair; disabling `demo` must NOT rewrite the file.
        let edited = initial.replace("\nx = 2\n", "\nx = 2\nenable = false\n");
        std::fs::write(&cfg, &edited).unwrap();
        ctx.set_doc(std::sync::Arc::new(TomlDoc::parse(&edited)));
        ctx.instances.configure_quietly(ctx);

        let (tx, rx) = mpsc::channel();
        let watcher = bus.add_plugin("watcher", "").unwrap();
        let _sub = bus
            .service("sins")
            .unwrap()
            .member("sins.settings.declared")
            .and_then(|m| match m {
                bus::Member::State(s) => Some(s),
                _ => None,
            })
            .unwrap()
            .subscribe(
                &watcher,
                std::sync::Arc::new(move |_| {
                    let _ = tx.send(());
                }),
            );
        // Re-publishing identical declared content is a no-op.
        bridge.settings_declared(&ctx.instances.declared("en"));
        rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(std::fs::read_to_string(&cfg).unwrap(), edited);

        // Adding a new plugin triggers an update while preserving `x = 2\nenable = false`.
        let demo2 = crate::loader::collect_builtin(
            bus::PluginOrder::builtin(0, 3),
            sins_plugin::plugin::register::<Demo2>,
        );
        ctx.instances.add([demo2]);
        ctx.instances.configure_quietly(ctx);
        let updated = wait_contains("# Second setting");
        assert!(updated.contains("x = 2") && updated.contains("enable = false"), "{updated}");

        bus.remove_plugin(&watcher);
        ctx.instances.stop_all(ctx);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
