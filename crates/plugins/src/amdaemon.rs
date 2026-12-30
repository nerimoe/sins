//! Built-in `amdaemon` plugin: what amdaemon, SEGA's program for the cabinet and the network, is
//! started with. A game comes with JSON files for it, each changing what those before say, and
//! each only for a cabinet that its `condition` describes: `config_server.json` for the server of
//! the shop, `config_sp.json` for one kind of cabinet, others for one region. Which files those
//! are, the plugin of the game says. This one knows no game: it knows amdaemon.
//!
//! sins makes one file of them and starts amdaemon with that alone: the files that are for this
//! cabinet, key by key, each later one over the earlier ones, a list as a whole, and then the
//! changes of plugins. What amdaemon is started with and what sins takes it to be started with are
//! then the same thing.
//!
//! amdaemon reads several files nearly so (`ConfigJson::merge` in it, and tried with it): tables
//! key by key, lists as a whole. Where it differs, it is in what no file of a game was found to
//! do. Of a section that a file turns off (`enable: false`), it takes nothing else from that file,
//! so a later file that only turns it on leaves it without the rest, with which amdaemon does not
//! start; here that file's rest counts. A section in which a file does not say `enable` is on to
//! it, also where an earlier file has turned it off; here it stays off. And the lists of `input`,
//! `output`, `jvs` and `credit.coin_selector_AS6DB` it puts together in ways of their own.
//!
//! - Setting `delivery`: whether this cabinet is the server of the shop, which is DIP switch 1.
//! - Setting `path`: where amdaemon is. Without it, it is where `launch` looks for programs (its
//!   state `places`), which is where the game is, or else in the folder of sins. Nowhere, no
//!   amdaemon.
//! - State `files`: the files of the game for it, one per line, in the order that the game has
//!   them read in, as the plugin of the game says. They are next to amdaemon.
//! - State `change`: changes to what the files say, one per line, `key = <JSON>`, such as
//!   `allnet_auth.type = "1.0"`. Of several for one key, that of the plugin loaded last counts.
//! - State `settings`: what amdaemon is started with on the cabinet as it is now, as JSON, for
//!   whoever goes by what the files say: which switch of the IO board is which button, where the
//!   card reader is. It follows what the plugins say, the DIP switches and the region, and is
//!   not there without amdaemon, nor before anybody has said which files it reads.
//! - It tells `launch` how to start amdaemon, through its hook `daemon`, as the files are then.
//! - When a game connects, it tells `devices` where the card reader is and how fast, as the files
//!   say for this cabinet.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value as Json};

use std::sync::{Arc, Mutex};

use sins_plugin::device::{Declared, Devices, Transport};
use sins_plugin::game::has_file;
use sins_plugin::sins::{DipSwitch, RegValue, Sins};
use sins_plugin::{config, Ctx, Flow, MergeMode, Plugin, Result, State, Update, When};
use winhook::dprintf;

/// Where amdaemon keeps what its payment service (e-money) is set up with.
const PAYMENT_KEYS: &str = r"HKLM\SOFTWARE\TFPaymentService";

/// The regions that a file may be for, as amdaemon names them, by what the keychip says.
const REGIONS: &[(u32, &str)] = &[(1, "JPN"), (4, "EXP"), (8, "CHN")];

/// What a file may be for, as far as sins knows it of the cabinet.
#[derive(Clone, Copy)]
struct Cabinet {
    /// The DIP switches, switch 1 in bit 0.
    dipsw: u8,
    /// As the keychip says it. None without the keychip of sins.
    region: Option<u32>,
}

config! {
    #[name(en = "amdaemon", zh = "amdaemon", ja = "amdaemon")]
    #[doc(
        en = "The program of SEGA that comes with the game and talks to the cabinet and the network for it.",
        zh = "游戏附带的 SEGA 程序，负责与机台和网络通信。",
        ja = "ゲームに付属する SEGA のプログラム。筐体やネットワークとの通信を担います。",
    )]
    pub struct Settings {
        #[name(en = "Delivery", zh = "配信", ja = "配信")]
        #[doc(
            en = "server: this cabinet is the shop's server and distributes updates to the others. client: another cabinet is the server. Use server for a single cabinet.
                  Takes effect when the game starts again.",
            zh = "server：本机作为店内服务器，向其他机台分发更新。client：由另一台机台担任服务器。只有一台机台时选 server。
                  重新启动游戏后生效。",
            ja = "server：この筐体が店内サーバーとなり、ほかの筐体に更新を配信します。client：別の筐体がサーバーです。1 台のみの場合は server を選びます。
                  ゲームの再起動後に反映されます。",
        )]
        delivery: String = "server",
        #[name(en = "Location", zh = "位置", ja = "場所")]
        #[doc(
            en = "The path of amdaemon.exe. Empty: the one next to the game, or else the one next to sins. Takes effect when the game starts again.",
            zh = "amdaemon.exe 的路径。留空则使用游戏旁边的；没有时使用 sins 旁边的。重新启动游戏后生效。",
            ja = "amdaemon.exe のパス。空欄ならゲームと同じ場所のもの、なければ sins と同じ場所のものを使います。ゲームの再起動後に反映されます。",
        )]
        #[advanced]
        path: String = "",
    }
}

/// The name of the program.
const PROGRAM: &str = "amdaemon.exe";

/// Where amdaemon is among `places`, as `launch` has them, a folder per line, or else in the
/// folder of sins. Empty if it is in none of them.
fn find(places: &str) -> String {
    let mut dirs = places.lines().map(Path::new).chain([Path::new(".")]);
    let dir = dirs.find(|dir| has_file(dir, PROGRAM));
    dir.map(|dir| dir.join(PROGRAM).to_string_lossy().into_owned()).unwrap_or_default()
}

impl Settings {
    fn server(&self) -> bool {
        self.delivery.trim() != "client"
    }
}

/// Reads a UTF-8 state value from its core-merged result.
fn read_text(state: &State) -> Option<String> {
    state.value(|v| v.map(|data| String::from_utf8_lossy(data).into_owned()))
}

/// Parses the core-merged `Keyed` `change` state (`key = <JSON>`) into structured JSON entries.
fn changes(state: &State) -> BTreeMap<String, Json> {
    let mut all = BTreeMap::new();
    state.value(|data| {
        let Some(data) = data else { return };
        for line in String::from_utf8_lossy(data).lines().filter(|l| !l.trim().is_empty()) {
            let parsed = line.split_once('=').and_then(|(key, value)| {
                Some((key.trim().to_string(), serde_json::from_str(value.trim()).ok()?))
            });
            match parsed {
                Some((key, value)) => _ = all.insert(key, value),
                None => dprintf!("amdaemon: what is '{line}'? Changes are key = <JSON>\n"),
            }
        }
    });
    all
}

/// Sets what `key` names, such as `allnet_auth.type`, in `all`, and makes what is on the way.
fn set(all: &mut Json, key: &str, value: &Json) {
    let mut parts: Vec<&str> = key.split('.').collect();
    let leaf = parts.pop().unwrap_or_default();
    let mut table = all;
    for part in parts {
        if !table.is_object() {
            *table = Json::Object(Map::new());
        }
        let map = table.as_object_mut().expect("made an object above");
        table = map.entry(part).or_insert_with(|| Json::Object(Map::new()));
    }
    if !table.is_object() {
        *table = Json::Object(Map::new());
    }
    table.as_object_mut().expect("made an object above").insert(leaf.to_string(), value.clone());
}

/// What `over` says, and what `base` says that `over` does not.
fn deep(base: &mut Json, over: Json) {
    match (base, over) {
        (Json::Object(base), Json::Object(over)) => {
            for (key, value) in over {
                match base.get_mut(&key) {
                    Some(old) => deep(old, value),
                    None => _ = base.insert(key, value),
                }
            }
        }
        (base, over) => *base = over,
    }
}

/// Whether the cabinet is as a file wants it in one thing, `key` of its `condition`. `Err` names
/// what sins cannot tell of the cabinet.
fn holds(key: &str, wanted: &Json, cabinet: &Cabinet) -> std::result::Result<bool, String> {
    match key {
        "dipsw" => {
            let number = |key| wanted.get(key).and_then(Json::as_u64).unwrap_or(0);
            Ok(u64::from(cabinet.dipsw) & number("mask") == number("value"))
        }
        "region" => {
            let region = cabinet.region.ok_or("the region, without a keychip of sins")?;
            let name = REGIONS.iter().find(|(number, _)| *number == region);
            let (_, name) = name.ok_or(format!("what region {region} is to amdaemon"))?;
            Ok(wanted.as_str() == Some(name))
        }
        // `model_type` and `jvs_node`, which no file of a game was found to say.
        other => Err(format!("`{other}`")),
    }
}

/// Whether a file is for this cabinet, by its `condition`: all in it has to hold. `Err` names
/// what sins cannot tell of the cabinet, where the rest holds.
fn applies(json: &Json, cabinet: &Cabinet) -> std::result::Result<bool, String> {
    let condition = json.get("condition").and_then(Json::as_object);
    let mut unknown = Ok(true);
    for (key, wanted) in condition.into_iter().flatten() {
        match holds(key, wanted, cabinet) {
            Ok(true) => {}
            Ok(false) => return Ok(false),
            Err(what) => unknown = Err(what),
        }
    }
    unknown
}

fn quote(arg: &str) -> String {
    match arg.contains([' ', '\t']) {
        true => format!("\"{arg}\""),
        false => arg.to_string(),
    }
}

/// Where sins keeps what it makes, also the hook DLLs.
fn dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from);
    base.join("sins")
}

/// Writes what amdaemon is to read to a file named after what is in it, and removes those of
/// before.
fn write_settings(text: &str) -> std::io::Result<PathBuf> {
    let dir = dir();
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    let path = dir.join(format!("amdaemon-{:016x}.json", hasher.finish()));
    if std::fs::read_to_string(&path).ok().as_deref() != Some(text) {
        std::fs::create_dir_all(&dir)?;
        let temp = dir.join(format!("amdaemon-{}.tmp", std::process::id()));
        std::fs::write(&temp, text)?;
        std::fs::rename(&temp, &path)?;
    }
    for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("amdaemon-") && name.ends_with(".json") && entry.path() != path {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    Ok(path)
}

/// Those of `files`, which are next to amdaemon at `path`, that are for this cabinet, in their
/// order, each without what says which cabinet it is for. And what there is to say of those that
/// are not used.
fn sections(path: &str, files: &[String], cabinet: &Cabinet) -> (Vec<Json>, Vec<String>) {
    let dir = Path::new(path).parent().unwrap_or(Path::new(""));
    let (mut all, mut notes) = (Vec::new(), Vec::new());
    for name in files {
        let text = std::fs::read_to_string(dir.join(name)).map_err(|e| e.to_string());
        let json = text.and_then(|text| {
            let text = text.trim_start_matches('\u{feff}');
            serde_json::from_str::<Json>(text).map_err(|e| e.to_string())
        });
        match json.and_then(|json| Ok((applies(&json, cabinet)?, json))) {
            Ok((true, mut json)) => {
                if let Some(file) = json.as_object_mut() {
                    file.remove("condition");
                }
                all.push(json);
            }
            Ok((false, _)) => {}
            Err(e) => notes.push(format!("{name} is not used: sins cannot tell {e}")),
        }
    }
    (all, notes)
}

/// The command line that starts amdaemon at `path` with `settings`, empty without one.
fn command(path: &str, settings: &Json) -> String {
    let path = path.trim();
    if path.is_empty() {
        return String::new();
    }
    let mut args = vec![quote(path), "-f".to_string()];
    if settings.as_object().is_some_and(|sections| !sections.is_empty()) {
        let text = serde_json::to_string_pretty(settings).expect("JSON of plain values");
        match write_settings(&text) {
            Ok(file) => args.extend(["-c".to_string(), quote(&file.to_string_lossy())]),
            Err(e) => dprintf!("amdaemon: cannot write its settings, it starts without: {e}\n"),
        }
    }
    args.join(" ")
}

/// What the files say on this cabinet, with the changes: key by key, each later one over the
/// earlier ones. It is what amdaemon is started with. And what there is to say of the files that
/// are not used.
fn effective(
    path: &str,
    files: &[String],
    cabinet: &Cabinet,
    changes: &BTreeMap<String, Json>,
) -> (Json, Vec<String>) {
    let mut all = Json::Object(Map::new());
    let (sections, notes) = sections(path, files, cabinet);
    for file in sections {
        deep(&mut all, file);
    }
    for (key, value) in changes {
        set(&mut all, key, value);
    }
    (all, notes)
}

/// Where the card reader is and how fast, as amdaemon has it.
fn reader(settings: &Json) -> Option<Transport> {
    let port = settings.pointer("/aime/unit/0/port")?.as_u64()?;
    let high = settings.pointer("/aime/high_baudrate").and_then(Json::as_bool).unwrap_or(true);
    let baud_rate = if high { 115200 } else { 38400 };
    Some(Transport::Serial { port: port as u32, baud_rate })
}

/// The DIP switches of the cabinet as the hook gets them, switch 1 in bit 0.
fn dipsw(sins: &Sins) -> u8 {
    (1..=crate::core::DIPSW).fold(0, |bits, n| {
        let on = sins.dipsw(n).ok().and_then(|sw| sw.0.value(|v| v.map(|b| b.first() != Some(&0))));
        match on.unwrap_or(n == 1) {
            true => bits | 1 << (n - 1),
            false => bits,
        }
    })
}

/// What others say on the bus that amdaemon is started by.
#[derive(Clone)]
struct Said {
    /// What `[amdaemon] path` says.
    path: Arc<Mutex<String>>,
    /// `places` of `launch`, while that is there.
    places: When<State>,
    files: State,
    change: State,
    /// `region` of `keychip`, while that is there.
    region: When<State>,
    /// `sins`, while that is there: it has the DIP switches.
    sins: Arc<Mutex<Option<Sins>>>,
    /// `settings`, which is what all of the above comes to.
    settings: State,
    /// What was said in the log of the files last, which is said once.
    noted: Arc<Mutex<Vec<String>>>,
    /// Held by whoever tells `settings`: they are told from several threads, and of two the
    /// one that looks later also tells later.
    telling: Arc<Mutex<()>>,
}

impl Said {
    fn cabinet(&self, sins: &Sins) -> Cabinet {
        let number = |bytes: Option<&[u8]>| Some(u32::from_le_bytes(bytes?.try_into().ok()?));
        Cabinet { dipsw: dipsw(sins), region: self.region.get().and_then(|s| s.value(number)) }
    }

    fn files(&self) -> Vec<String> {
        let text = read_text(&self.files).unwrap_or_default();
        text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect()
    }

    /// Where amdaemon is: where the settings say, or else where it is found. Empty without one.
    fn path(&self) -> String {
        let written = self.path.lock().unwrap().trim().to_string();
        if !written.is_empty() {
            return written;
        }
        find(&self.places.get().and_then(|places| read_text(&places)).unwrap_or_default())
    }

    /// The command line that starts amdaemon on the cabinet as it is now, empty without one.
    fn command(&self, sins: &Sins) -> String {
        let settings = self.settings(sins).unwrap_or_default();
        command(&self.path(), &settings)
    }

    /// What amdaemon is started with on the cabinet as it is now. None without amdaemon.
    fn settings(&self, sins: &Sins) -> Option<Json> {
        let path = Some(self.path()).filter(|path| !path.is_empty())?;
        let (all, notes) =
            effective(&path, &self.files(), &self.cabinet(sins), &changes(&self.change));
        let mut noted = self.noted.lock().unwrap();
        if *noted != notes {
            notes.iter().for_each(|note| dprintf!("amdaemon: {note}\n"));
            *noted = notes;
        }
        Some(all)
    }

    /// Says what amdaemon is started with now, as `settings`: once somebody has said which files
    /// it reads. What it comes to before that is of no file, and nothing to go by for those who
    /// read in it how the cabinet is made, though it is what amdaemon would be started with.
    fn tell(&self) {
        let _telling = self.telling.lock().unwrap();
        let sins = *self.sins.lock().unwrap();
        let known = sins.filter(|_| !self.files().is_empty());
        match known.and_then(|sins| self.settings(&sins)) {
            Some(settings) => _ = self.settings.set(settings.to_string().as_bytes()),
            None => self.settings.release(),
        }
    }
}

pub struct Amdaemon {
    cabinet: When<(Sins, DipSwitch)>,
    said: Said,
}

impl Plugin for Amdaemon {
    const NAME: &'static str = "amdaemon";
    const CATEGORY: sins_plugin::Category = sins_sega::category::GAME;
    const PROVIDES: &'static [&'static str] = &["amdaemon"];
    type Config = Settings;
    type Uses = ();

    fn start(ctx: Ctx, settings: Settings, (): ()) -> Result<Self> {
        let svc = ctx.provide("amdaemon")?;
        // `settings` follows all that it comes of: what is said here, and what others have.
        let follows: Arc<Mutex<Option<Said>>> = Arc::default();
        let tell = {
            let follows = follows.clone();
            move || {
                let said = follows.lock().unwrap().clone();
                if let Some(said) = said {
                    said.tell();
                }
            }
        };
        let of = |service: &str, name: &'static str| {
            let tell = tell.clone();
            ctx.when_service(service, move |_, service| {
                let state = service.state(name)?;
                let tell = tell.clone();
                state.subscribe(move |_| tell())?;
                Ok(state)
            })
        };
        let said = Said {
            path: Arc::new(Mutex::new(settings.path.clone())),
            places: of("launch", "places")?,
            files: svc.state("files", MergeMode::Highest)?,
            change: svc.state("change", MergeMode::Keyed)?,
            region: of("keychip", "region")?,
            sins: Arc::default(),
            settings: svc.state("settings", MergeMode::Latest)?,
            noted: Arc::default(),
            telling: Arc::default(),
        };
        *follows.lock().unwrap() = Some(said.clone());
        let (kept, gone) = (said.clone(), follows);
        ctx.on_stop(move || *gone.lock().unwrap() = None);
        for state in [&said.files, &said.change] {
            let tell = tell.clone();
            state.subscribe(move |_| tell())?;
        }
        let with = (said.clone(), tell.clone());
        ctx.when(move |ctx, sins: Sins| {
            let (said, tell) = with.clone();
            *said.sins.lock().unwrap() = Some(sins);
            let gone = said.sins.clone();
            ctx.on_stop(move || *gone.lock().unwrap() = None);
            let switches = (1..=crate::core::DIPSW).map(|n| Ok(sins.dipsw(n)?.0));
            let switches = switches.collect::<Result<Vec<State>>>()?;
            for switch in &switches {
                let tell = tell.clone();
                switch.subscribe(move |_| tell())?;
            }
            tell();
            Ok(switches)
        })?;
        // Which of the files amdaemon gets is up to the cabinet as it is when it starts.
        let launched = said.clone();
        ctx.when(move |_, (launch, sins): (crate::games::Launch, Sins)| {
            let said = launched.clone();
            launch.0.hook("daemon")?.attach(move |h| {
                // The files may have changed since.
                said.tell();
                let command = said.command(&sins);
                match command.is_empty() {
                    true => Flow::Continue,
                    false => {
                        h.set(command.as_bytes());
                        Flow::Stop
                    }
                }
            })
        })?;
        let server = settings.server();
        let cabinet = ctx.when(move |_, (sins, devices): (Sins, Devices)| {
            let dipsw1 = sins.dipsw(1)?;
            dipsw1.set(server);
            // With e-money on, amdaemon makes keys for its payment service and writes to them,
            // which Windows only lets an administrator do: refused, it goes on with an error
            // (4105) and then neither takes coins nor spends credits. They are its own here.
            sins.set_registry(&[(PAYMENT_KEYS, "*", RegValue::Tree)])?;
            let declared: Arc<Mutex<Option<State>>> = Arc::default();
            let said = said.clone();
            sins.on_handshake(move || {
                if let Some(reader) = said.settings(&sins).as_ref().and_then(reader) {
                    if let Ok(state) = devices.declare(&[Declared::new("nfc", Some(reader))]) {
                        *declared.lock().unwrap() = Some(state);
                    }
                }
            })?;
            Ok((sins, dipsw1))
        })?;
        Ok(Self { cabinet, said: kept })
    }

    fn update(&mut self, _: Ctx, settings: Settings) -> Result<Update> {
        *self.said.path.lock().unwrap() = settings.path.clone();
        self.said.tell();
        if let Some((_, dipsw1)) = self.cabinet.get() {
            dipsw1.set(settings.server());
            dprintf!("amdaemon: the new delivery applies the next time the game starts\n");
        }
        Ok(Update::Applied)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_nest_and_keep_their_types() {
        let mut all = serde_json::json!({"credit": {"enable": true, "max_credit": 9}});
        set(&mut all, "allnet_auth.type", &Json::from("1.0"));
        set(&mut all, "net_delivery.use_aws_signature", &Json::from(false));
        set(&mut all, "credit.max_credit", &Json::from(24));
        assert_eq!(all["allnet_auth"]["type"], "1.0");
        assert_eq!(all["net_delivery"]["use_aws_signature"], false);
        assert_eq!(all["credit"], serde_json::json!({"enable": true, "max_credit": 24}));
    }

    fn cabinet(dipsw: u8) -> Cabinet {
        Cabinet { dipsw, region: Some(1) }
    }

    #[test]
    fn files_apply_by_dip_switches() {
        let sp: Json = serde_json::json!({"condition": {"dipsw": {"value": 0, "mask": 4}}});
        let cvt: Json = serde_json::json!({"condition": {"dipsw": {"value": 4, "mask": 4}}});
        let common: Json = serde_json::json!({"aime": {}});
        let applies = |json, dipsw| applies(json, &cabinet(dipsw)).unwrap();
        assert!(applies(&sp, 0b001) && !applies(&cvt, 0b001));
        assert!(!applies(&sp, 0b111) && applies(&cvt, 0b111));
        assert!(applies(&common, 0) && applies(&common, 0xFF));
    }

    /// As the files of a game with cabinets in several regions have it: each for one region, and
    /// some for a DIP switch as well.
    #[test]
    fn files_apply_by_region_and_by_all_that_they_say() {
        let file = |region: &str| serde_json::json!({"condition": {"dipsw": {"value": 2, "mask": 2}, "region": region}});
        let at = |dipsw, region| Cabinet { dipsw, region };
        for (number, name) in [(1, "JPN"), (4, "EXP"), (8, "CHN")] {
            assert_eq!(applies(&file(name), &at(0b10, Some(number))), Ok(true), "{name}");
            assert_eq!(applies(&file(name), &at(0b00, Some(number))), Ok(false), "{name}");
        }
        assert_eq!(applies(&file("EXP"), &at(0b10, Some(1))), Ok(false));
        // What sins cannot tell of the cabinet is said, not guessed.
        assert!(applies(&file("JPN"), &at(0b10, None)).is_err());
        assert!(applies(&file("JPN"), &at(0b10, Some(2))).is_err());
        let other = serde_json::json!({"condition": {"jvs_node": 1}});
        assert_eq!(applies(&other, &at(0, Some(1))), Err("`jvs_node`".to_string()));
        // A file that is not for these switches is not for the cabinet, whatever else it says.
        assert_eq!(applies(&file("JPN"), &at(0b00, None)), Ok(false));
        let both = serde_json::json!({"condition": {"a": 1, "region": "EXP", "z": 1}});
        assert_eq!(applies(&both, &at(0, Some(1))), Ok(false));
    }

    #[test]
    fn later_files_change_what_earlier_ones_say() {
        let mut all = serde_json::json!({"aime": {"enable": true, "high_baudrate": true}});
        deep(
            &mut all,
            serde_json::json!({"aime": {"high_baudrate": false, "unit": [{"port": 4}]}}),
        );
        assert_eq!(all["aime"]["enable"], true);
        assert_eq!(reader(&all), Some(Transport::Serial { port: 4, baud_rate: 38400 }));
    }

    /// amdaemon does not start with a file that turns a section on and says no more, after one
    /// that has turned it off: `"allnet_accounting.mode" ... is required`, as tried with it. It
    /// gets one file, in which that is no question.
    #[test]
    fn amdaemon_is_started_with_one_file_of_what_the_files_and_the_changes_say() {
        let dir = std::env::temp_dir().join(format!("sins_amdaemon_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let common = serde_json::json!({
            "allnet_accounting": {"enable": false, "mode": "A"},
            "allnet_auth": {"enable": true, "type": "2.0"},
            "emoney": {"enable": false, "resource_path": "tfps-res-pro", "log": {"level": 2}},
            "credit": {"enable": true, "max_credit": 24},
        });
        std::fs::write(dir.join("config_common.json"), common.to_string()).unwrap();
        // As files of others have it: on, and nothing else. And one that is for another cabinet.
        let more = serde_json::json!({"allnet_accounting": {"enable": true}});
        std::fs::write(dir.join("config_more.json"), more.to_string()).unwrap();
        let client = serde_json::json!({
            "condition": {"dipsw": {"value": 0, "mask": 1}},
            "credit": {"enable": false},
        });
        std::fs::write(dir.join("config_client.json"), client.to_string()).unwrap();
        // A file that nobody names is none of amdaemon's.
        let hook = serde_json::json!({"credit": {"max_credit": 1}});
        std::fs::write(dir.join("config_hook.json"), hook.to_string()).unwrap();
        let path = dir.join("amdaemon.exe").to_string_lossy().into_owned();
        // One that is not there is said and left out.
        let files = ["config_common.json", "config_client.json", "none.json", "config_more.json"]
            .map(str::to_string);
        let effective = |dipsw, changes| effective(&path, &files, &cabinet(dipsw), changes).0;

        let changes: BTreeMap<String, Json> = [
            ("emoney.enable".to_string(), Json::from(true)),
            ("allnet_auth.type".to_string(), Json::from("1.0")),
        ]
        .into();
        let all = serde_json::json!({
            "allnet_accounting": {"enable": true, "mode": "A"},
            "allnet_auth": {"enable": true, "type": "1.0"},
            "emoney": {"enable": true, "resource_path": "tfps-res-pro", "log": {"level": 2}},
            "credit": {"enable": true, "max_credit": 24},
        });
        assert_eq!(effective(1, &changes), all);
        // On the other kind of cabinet, the file that is for it counts as well.
        assert_eq!(effective(0, &changes)["credit"]["enable"], false);

        // The file that is not there is said, once for each time that it is asked.
        let (_, notes) = super::effective(&path, &files, &cabinet(1), &changes);
        assert!(matches!(&notes[..], [note] if note.starts_with("none.json is not used")));
        let command = command(&path, &all);
        let (_, file) = command.split_once(" -f -c ").expect("one file");
        assert!(!file.contains("config_") && file.matches(".json").count() == 1, "{command}");
        let read: Json =
            serde_json::from_str(&std::fs::read_to_string(file.trim_matches('"')).unwrap())
                .unwrap();
        assert_eq!(read, all);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn amdaemon_is_where_the_game_is_or_else_in_the_folder_of_sins() {
        let root = std::env::temp_dir().join(format!("sins_amdaemon_find_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (bin, package) = (root.join("bin"), root.join("Package"));
        std::fs::create_dir_all(&package).unwrap();
        let places = format!("{}\n{}", bin.display(), package.display());
        assert_eq!(find(&places), "");
        std::fs::write(package.join("AMDaemon.exe"), b"").unwrap();
        assert_eq!(find(&places), package.join(PROGRAM).to_string_lossy());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn no_program_means_no_command() {
        let command = |path| command(path, &Json::Object(Map::new()));
        assert_eq!(command(""), "");
        assert_eq!(command(r"my dir\amdaemon.exe"), r#""my dir\amdaemon.exe" -f"#);
    }
}
