//! For the plugin of a game, see [`Plugin::GAME`]: what the game looks like on disk, and whether
//! the cabinet is of this game.
//!
//! The plugins of all games run, and each takes no part until the game is its own. Whether it is,
//! each tells by itself:
//!
//! - `[srs.platform] game` names a family of games (`platform.game` of `srs`): the plugin of that
//!   family takes part and the others do not, and nobody looks at files.
//! - It names none: the plugin whose game is where `launch` looks for programs (`places` of
//!   `launch`) takes part.
//!
//! A plugin that takes part tells `srs` its family, the ID and the version of the game and the
//! kind of cabinet (`proposed.*` of `srs`, which count where `[srs.platform]` says nothing), and
//! `launch` what the program of the game is called (`game` of `launch`). Only then is it started
//! as a plugin ([`Plugin::start`]), and are its settings in the config. When the game is no longer
//! its own, all of that is taken back.
//!
//! Which plugin of a game is used, and which ID the game has, are two things: a plugin does not
//! refuse an ID that it does not know.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::icf;
use crate::plugin::{Plugin, Update};
use crate::settings::{Config, Level};
use crate::srs::Srs;
use crate::{Ctx, Export, Registrar, Result, State, Subscription, Uses};

/// A game, as its plugin knows it, see [`Plugin::GAME`].
#[derive(Clone, Copy, Debug)]
pub struct Game {
    /// The family of games that it is of, such as `mai2`: what `[srs.platform] game` names it by,
    /// and by convention the name of the service that has its controls.
    pub family: &'static str,
    /// The IDs that it may have, such as `SDEZ`, the most common one first: that is what the
    /// plugin takes the game to be if nothing tells.
    pub ids: &'static [&'static str],
    /// The name of its exe, which tells it from other games. All other files are named from where
    /// the exe is.
    pub exe: &'static str,
    /// What it is started with.
    pub args: &'static str,
    /// The kind of cabinet, such as `ACA1`.
    pub platform: &'static str,
    /// Where its ID is, for a game whose exe is the same for several. The first that says one
    /// counts.
    pub id: &'static [Place],
    /// Where its version is, as three numbers. The first that says one counts.
    pub version: &'static [Place],
}

/// Something that a file says.
#[derive(Clone, Copy, Debug)]
pub enum Place {
    /// The values of keys in a `.conf` or `.ini`, such as `project.gameid` for `gameid` in
    /// `[project]`, whatever the case.
    Conf { file: &'static str, keys: &'static [&'static str] },
    /// The text of elements of an XML file, such as `version/major`.
    Xml { file: &'static str, keys: &'static [&'static str] },
    /// The one of [`Game::ids`] that is a string in .NET code.
    Literal { file: &'static str },
}

/// The version of a game, such as 2.55.00.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Version {
    pub major: u16,
    pub minor: u8,
    pub release: u8,
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{:02}.{:02}", self.major, self.minor, self.release)
    }
}

impl std::str::FromStr for Version {
    type Err = ();

    fn from_str(text: &str) -> std::result::Result<Self, ()> {
        let parts: Vec<&str> = text.split('.').map(str::trim).collect();
        let [major, minor, release] = parts[..] else { return Err(()) };
        Ok(Self {
            major: major.parse().map_err(drop)?,
            minor: minor.parse().map_err(drop)?,
            release: release.parse().map_err(drop)?,
        })
    }
}

/// Whether `s` may be the ID of a game or of a kind of cabinet.
pub fn is_id(s: &str) -> bool {
    s.len() == 4 && s.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// What `text` of a `.conf` or `.ini` says as `(section, key, value)`, both names in lower case.
fn conf(text: &str) -> Vec<(String, String, String)> {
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

/// What is in the first element `tag` of `text`.
fn within<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(&format!("<{tag}>"))?;
    Some(rest.split_once(&format!("</{tag}>"))?.0)
}

/// The one there is. With several, there is no telling.
fn only<'a>(mut found: impl Iterator<Item = &'a &'a str>) -> Option<String> {
    let first = found.next()?;
    found.next().is_none().then(|| first.to_string())
}

/// Whether .NET code has the string `text`, as a whole: in the heap of its strings, each comes
/// after its length in bytes, with one more byte at the end.
fn has_literal(code: &[u8], text: &str) -> bool {
    let mut literal = vec![text.len() as u8 * 2 + 1];
    literal.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    literal.push(0);
    code.windows(literal.len()).any(|bytes| bytes == literal)
}

impl Place {
    /// What is there in the game whose exe is in `dir`, several values with a dot between them.
    fn read(&self, dir: &Path, ids: &[&str]) -> Option<String> {
        match self {
            Self::Conf { file, keys } => {
                // These have comments in Japanese, in whatever encoding.
                let text = std::fs::read(dir.join(file)).ok()?;
                let text = String::from_utf8_lossy(&text);
                let all = conf(text.trim_start_matches('\u{feff}'));
                let get = |key: &&str| {
                    let (section, key) = key.rsplit_once('.')?;
                    let same = |s: &str, k: &str| {
                        s.eq_ignore_ascii_case(section) && k.eq_ignore_ascii_case(key)
                    };
                    all.iter().find(|(s, k, _)| same(s, k)).map(|(_, _, value)| value.clone())
                };
                Some(keys.iter().map(get).collect::<Option<Vec<_>>>()?.join("."))
            }
            Self::Xml { file, keys } => {
                let text = std::fs::read_to_string(dir.join(file)).ok()?;
                let get = |key: &&str| {
                    let within = |text: &str, tag| within(text, tag).map(str::to_string);
                    key.split('/').try_fold(text.clone(), |text, tag| within(&text, tag))
                };
                Some(keys.iter().map(get).collect::<Option<Vec<_>>>()?.join("."))
            }
            Self::Literal { file } => {
                let code = std::fs::read(dir.join(file)).ok()?;
                only(ids.iter().filter(|id| has_literal(&code, id)))
            }
        }
    }
}

/// Whether `dir` has a file called `name`, whatever the case.
pub fn has_file(dir: &Path, name: &str) -> bool {
    if dir.join(name).is_file() {
        return true;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return false };
    entries.flatten().any(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(name))
}

/// Why a plugin takes the game to have the ID that it proposes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Told {
    /// The files of the game say it.
    Files,
    /// The ICF in its `amfs` says it.
    Icf,
    /// Nothing does: it is the ID that most have.
    Guess,
}

/// What the plugin of a game tells of it, see [`Game::look`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub id: String,
    pub told: Told,
    /// The kind of cabinet, such as `ACA1`.
    pub platform: String,
    /// None if neither its files nor an ICF say it.
    pub version: Option<Version>,
}

impl Game {
    /// Where the exe of the game is, among `places`.
    pub fn find(&self, places: &[PathBuf]) -> Option<PathBuf> {
        places.iter().find(|dir| has_file(dir, self.exe)).cloned()
    }

    /// The ID that the files in `dir`, where the exe is, say.
    pub fn id(&self, dir: &Path) -> Option<String> {
        let found = self.id.iter().filter_map(|place| place.read(dir, self.ids));
        found.map(|id| id.to_ascii_uppercase()).find(|id| is_id(id))
    }

    /// The version that the files in `dir`, where the exe is, say.
    pub fn version(&self, dir: &Path) -> Option<Version> {
        self.version.iter().find_map(|place| place.read(dir, self.ids)?.parse().ok())
    }

    /// What the program of the game is started with, as `launch` takes it: it finds the exe.
    pub fn command(&self) -> String {
        let exe = match self.exe.contains(' ') {
            true => format!("\"{}\"", self.exe),
            false => self.exe.to_string(),
        };
        format!("{exe} {}", self.args).trim().to_string()
    }

    /// What there is to tell of the game whose exe is in `dir`, with `places` for where else its
    /// `amfs` may be. Without a `dir`, as when `[srs.platform] game` names the family and the
    /// game is not here, only an ICF tells anything.
    ///
    /// The ID is what the files of the game say, else what an ICF says, else the first of
    /// [`Self::ids`]. The files know better than an ICF, which stays as it is when the game is
    /// replaced.
    pub fn look(&self, dir: Option<&Path>, places: &[PathBuf]) -> Seen {
        let dirs: Vec<&Path> = dir.into_iter().chain(places.iter().map(PathBuf::as_path)).collect();
        let icf = icf::read_icf_from_dirs(&dirs);
        let own = dir.and_then(|dir| self.id(dir));
        let (id, told) = match (own, &icf) {
            (Some(own), _) => (own, Told::Files),
            (None, Some(icf)) => (icf.game_id.clone(), Told::Icf),
            (None, None) => {
                (self.ids.first().copied().unwrap_or_default().to_string(), Told::Guess)
            }
        };
        let platform = match &icf {
            Some(icf) if (1..=9).contains(&icf.platform_gen) => {
                format!("{}{}", icf.platform_prefix, icf.platform_gen)
            }
            // Those that come with games leave out the number of the platform.
            Some(icf) if !self.platform.starts_with(&icf.platform_prefix) => {
                format!("{}0", icf.platform_prefix)
            }
            _ => self.platform.to_string(),
        };
        let version =
            dir.and_then(|dir| self.version(dir)).or_else(|| icf.as_ref().and_then(|i| i.version));
        Seen { id, told, platform, version }
    }
}

/// Tells srs about the plugin of a game, see [`crate::plugin::register`].
pub(crate) fn register<P: Plugin>(reg: &mut Registrar<'_>, game: Game) {
    // The service of the game, which is there while the game is the plugin's own: what the
    // plugin does, and what others do for this game only, runs while it is there.
    reg.provides(game.family);
    // And what is of this game alone, which it opens as it has it.
    reg.provides(format!("{}/*", game.family));
    // Its settings count from the start, and are in the config once the game is its own.
    for mut setting in P::Config::describe() {
        setting.about.level = Level::Hidden;
        reg.setting(&setting);
    }
    reg.on_init(move |ctx| run::<P>(ctx, game));
}

/// What `srs` has for a plugin of a game, while it is there.
struct OfSrs {
    /// What `[srs.platform] game` says.
    wanted: State,
    /// What `[srs.platform] game_id` says.
    written_id: State,
    family: State,
    id: State,
    platform: State,
    version: State,
    _changes: [Subscription; 2],
}

/// What `launch` has for a plugin of a game, while it is there.
struct OfLaunch {
    places: Vec<PathBuf>,
    game: State,
}

struct Taking<P> {
    srs: Option<OfSrs>,
    launch: Option<OfLaunch>,
    /// The service of the game, open while the game is its own.
    game: Option<Export>,
    /// What it tells of the game, and for which folder and places.
    seen: Option<(Option<PathBuf>, Vec<PathBuf>, Seen)>,
    /// What it has said of the game in the log last.
    logged: Option<Seen>,
    /// The plugin, while it is started.
    running: Option<(P, Ctx)>,
}

struct Part<P> {
    ctx: Ctx,
    game: Game,
    taking: Mutex<Taking<P>>,
}

fn text(state: &State) -> String {
    state.value(|v| String::from_utf8_lossy(v.unwrap_or(&[])).trim().to_string())
}

impl<P: Plugin> Part<P> {
    /// Takes part or not, as `srs` and `launch` have it now, and tells them what follows.
    fn settle(&self) {
        let mut guard = self.taking.lock().unwrap();
        let taking = &mut *guard;
        let places = taking.launch.as_ref().map(|l| l.places.clone()).unwrap_or_default();
        let dir = self.game.find(&places);
        let wanted = taking.srs.as_ref().map(|srs| text(&srs.wanted));
        let wanted = match wanted.as_deref() {
            // Without `srs` there is nobody to ask.
            None => false,
            Some("") => dir.is_some(),
            Some(family) => family == self.game.family,
        };
        match (wanted, taking.game.take()) {
            (true, None) => {
                let _ = self.ctx.describe_settings(&P::Config::describe());
                taking.game = self.ctx.provide(self.game.family).ok();
                // Another plugin has the game.
                if taking.game.is_none() {
                    let _ = self.ctx.describe_settings(&[]);
                }
            }
            (false, Some(open)) => {
                let _ = open.withdraw();
                let _ = self.ctx.describe_settings(&[]);
            }
            (_, game) => taking.game = game,
        }
        let ours = taking.game.is_some();
        if !ours {
            (taking.seen, taking.logged) = (None, None);
        } else if taking.logged.is_none()
            || !taking.seen.as_ref().is_some_and(|(d, p, _)| *d == dir && *p == places)
        {
            let seen = self.game.look(dir.as_deref(), &places);
            // A guess is nothing to say where the ID is written.
            let written = taking.srs.as_ref().is_some_and(|srs| !text(&srs.written_id).is_empty());
            let worth = seen.told != Told::Guess || !written;
            if worth && taking.logged.as_ref() != Some(&seen) {
                let version = seen.version.map(|v| format!(" {v}")).unwrap_or_default();
                self.ctx.log(match seen.told {
                    Told::Files => format!("the game is {}{version}, as its files say", seen.id),
                    Told::Icf => format!("the game is {}{version}, as its ICF says", seen.id),
                    Told::Guess => format!(
                        "the game is taken to be {}{version}, as nothing says which it is: \
                         game_id in [srs.platform] says it",
                        seen.id
                    ),
                });
                taking.logged = Some(seen.clone());
            }
            taking.seen = Some((dir, places, seen));
        }
        let seen = taking.seen.as_ref().map(|(.., seen)| seen);
        if let Some(srs) = &taking.srs {
            let say = |state: &State, value: Option<String>| match value {
                Some(value) => _ = state.set(value.as_bytes()),
                None => state.release(),
            };
            say(&srs.family, ours.then(|| self.game.family.to_string()));
            say(&srs.id, seen.map(|s| s.id.clone()));
            say(&srs.platform, seen.map(|s| s.platform.clone()));
            say(&srs.version, seen.and_then(|s| Some(s.version?.to_string())));
        }
        if let Some(launch) = &taking.launch {
            match ours {
                true => _ = launch.game.set(self.game.command().as_bytes()),
                false => launch.game.release(),
            }
        }
    }
}

fn run<P: Plugin>(ctx: Ctx, game: Game) -> Result<()> {
    let part = Arc::new(Part::<P> {
        ctx,
        game,
        taking: Mutex::new(Taking {
            srs: None,
            launch: None,
            game: None,
            seen: None,
            logged: None,
            running: None,
        }),
    });
    // The first one added runs last.
    let last = part.clone();
    ctx.on_stop(move || {
        let mut taking = last.taking.lock().unwrap();
        (taking.srs, taking.launch, taking.game) = (None, None, None);
        drop(taking.running.take());
    });

    let with = part.clone();
    ctx.when(move |ctx, srs: Srs| {
        let (told, gone) = (with.clone(), with.clone());
        ctx.on_stop(move || {
            gone.taking.lock().unwrap().srs = None;
            gone.settle();
        });
        let (wanted, written_id) = (srs.state("platform.game")?, srs.state("platform.game_id")?);
        let again = told.clone();
        let changes = [
            wanted.subscribe(false, move |_| told.settle())?,
            written_id.subscribe(false, move |_| again.settle())?,
        ];
        with.taking.lock().unwrap().srs = Some(OfSrs {
            wanted,
            written_id,
            family: srs.state("proposed.game")?,
            id: srs.state("proposed.game_id")?,
            platform: srs.state("proposed.platform_id")?,
            version: srs.state("game_version")?,
            _changes: changes,
        });
        with.settle();
        Ok(())
    })?;

    let with = part.clone();
    ctx.when_service("launch", move |ctx, launch| {
        let gone = with.clone();
        ctx.on_stop(move || {
            gone.taking.lock().unwrap().launch = None;
            gone.settle();
        });
        let places = text(&launch.state("places")?).lines().map(PathBuf::from).collect();
        let of_launch = OfLaunch { places, game: launch.state("game")? };
        with.taking.lock().unwrap().launch = Some(of_launch);
        with.settle();
        Ok(())
    })?;

    // What the plugin itself does, while the game is its own.
    let mut names = vec![game.family];
    names.extend(P::Uses::names());
    let with = part.clone();
    ctx.when_names(&names, move |ctx| {
        let gone = with.clone();
        ctx.on_stop(move || drop(gone.taking.lock().unwrap().running.take()));
        let plugin = P::start(ctx, P::Config::read(&ctx.settings()), P::Uses::get(ctx)?)?;
        with.taking.lock().unwrap().running = Some((plugin, ctx));
        Ok(())
    })?;

    ctx.on_update(move || match part.taking.lock().unwrap().running.as_mut() {
        Some((plugin, ctx)) => plugin.update(*ctx, P::Config::read(&ctx.settings())),
        // It reads its settings when the game is its own.
        None => Ok(Update::Applied),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const UNITY_VERSION: &[&str] = &["version/major", "version/minor", "version/release"];
    const CONF_VERSION: &[&str] = &["version.vermajor", "version.verminor", "version.verrelease"];

    const UNITY: Game = Game {
        family: "unity",
        ids: &["SDAA", "SDAB"],
        exe: "Unity.exe",
        args: "-x",
        platform: "ACA1",
        id: &[Place::Literal { file: "Unity_Data/Managed/Assembly-CSharp.dll" }],
        version: &[Place::Xml { file: "Unity_Data/DataConfig.xml", keys: UNITY_VERSION }],
    };

    const CONF: Game = Game {
        family: "conf",
        ids: &["SDBA", "SDBB"],
        exe: "ConfApp.exe",
        args: "",
        platform: "ACA2",
        id: &[Place::Conf { file: "project.conf", keys: &["project.gameid"] }],
        version: &[
            Place::Conf { file: "project.conf", keys: CONF_VERSION },
            Place::Conf { file: "../data/A000/data.conf", keys: CONF_VERSION },
        ],
    };

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("srs-game-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The part of .NET code that has `texts` as its strings.
    fn code_with(texts: &[&str]) -> Vec<u8> {
        let mut code = vec![0];
        for text in texts {
            code.push(text.len() as u8 * 2 + 1);
            code.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
            code.push(0);
        }
        code
    }

    #[test]
    fn versions_are_written_as_the_games_have_them() {
        let version = Version { major: 2, minor: 5, release: 0 };
        assert_eq!(version.to_string(), "2.05.00");
        assert_eq!("2.05.00".parse(), Ok(version));
        for bad in ["", "2.5", "2.5.0.0", "a.b.c", "2.300.0"] {
            assert!(bad.parse::<Version>().is_err(), "{bad}");
        }
    }

    #[test]
    fn an_id_in_the_code_counts_only_as_a_whole_string_and_alone() {
        let code = code_with(&["Y:/SDEZ/bin/", "SDGA", "COM1"]);
        assert!(has_literal(&code, "SDGA"));
        assert!(!has_literal(&code, "SDEZ"), "it is only part of a path");
        let ids = ["SDGA", "SDGB"];
        assert_eq!(only(ids[..1].iter()), Some("SDGA".into()));
        assert_eq!(only(ids.iter()), None);
        assert_eq!(only([].iter()), None);
    }

    #[test]
    fn a_game_is_where_its_exe_is_whatever_the_case() {
        let root = temp("find");
        let places = [root.clone(), root.join("bin"), root.join("Package")];
        assert_eq!(UNITY.find(&places), None);
        std::fs::create_dir_all(root.join("Package")).unwrap();
        std::fs::write(root.join("Package").join("unity.EXE"), b"").unwrap();
        assert_eq!(UNITY.find(&places), Some(root.join("Package")));
        assert_eq!(CONF.find(&places), None);
        assert_eq!(UNITY.command(), "Unity.exe -x");
        assert_eq!(CONF.command(), "ConfApp.exe");
        let spaced = Game { exe: "New Game.exe", ..UNITY };
        assert_eq!(spaced.command(), "\"New Game.exe\" -x");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_conf_says_the_id_and_the_version_next_to_the_exe_or_in_the_data() {
        let root = temp("conf");
        let (bin, data) = (root.join("bin"), root.join("data").join("A000"));
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        assert_eq!(CONF.version(&bin), None);
        std::fs::write(
            data.join("data.conf"),
            "# \n[Version]\nName = CHUNITHM\nVerMajor   = 2\nVerMinor   = 30\nVerRelease = 0\n",
        )
        .unwrap();
        assert_eq!(CONF.version(&bin).unwrap().to_string(), "2.30.00");
        assert_eq!(CONF.id(&bin), None);
        // Its comments may be in Shift JIS.
        let mut conf = b"# \x83o\x81[\x83W\x83\x87\x83\x93\r\n".to_vec();
        conf.extend_from_slice(
            b"[Version]\r\nVerMajor = 2\r\nVerMinor = 55\r\nVerRelease = 1\r\n\
              [Project]\r\nGameID = SDBB\r\n[Cvt]\r\nVerMajor = 9\r\n",
        );
        std::fs::write(bin.join("project.conf"), conf).unwrap();
        assert_eq!(CONF.version(&bin).unwrap().to_string(), "2.55.01");
        assert_eq!(CONF.id(&bin).as_deref(), Some("SDBB"));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The files of the game count before an ICF, and an ICF before a guess; without the game,
    /// an ICF is all there is to go by.
    #[test]
    fn what_is_told_of_a_game_is_what_its_files_say_then_an_icf_then_a_guess() {
        let root = temp("look");
        let dir = root.join("Package");
        let (code, amfs) = (dir.join("Unity_Data/Managed"), root.join("amfs"));
        std::fs::create_dir_all(&code).unwrap();
        std::fs::create_dir_all(&amfs).unwrap();
        let places = [root.clone(), dir.clone()];
        let look = |dir: Option<&Path>| UNITY.look(dir, &places);

        // With nothing to go by, it is what most are.
        let guess = look(Some(&dir));
        assert_eq!((guess.id.as_str(), guess.told), ("SDAA", Told::Guess));
        assert_eq!((guess.platform.as_str(), guess.version), ("ACA1", None));

        let time = icf::Time { year: 2026, month: 1, day: 2, hour: 3, minute: 4, second: 5 };
        let installed = icf::make_icf("SDAB", "ACA1", "1.60.00".parse().unwrap(), time).unwrap();
        std::fs::write(amfs.join("ICF1"), installed).unwrap();
        for dir in [Some(dir.as_path()), None] {
            let seen = look(dir);
            assert_eq!((seen.id.as_str(), seen.told), ("SDAB", Told::Icf));
            assert_eq!(seen.platform, "ACA1");
            assert_eq!(seen.version.map(|v| v.to_string()).as_deref(), Some("1.60.00"));
        }

        // What the game itself says counts for more than an ICF from elsewhere.
        std::fs::write(code.join("Assembly-CSharp.dll"), code_with(&["Y:/SDAB/", "SDAA"])).unwrap();
        std::fs::write(
            dir.join("Unity_Data/DataConfig.xml"),
            "<DataConfig>\n <version><major>1</major><minor>70</minor>\n\
             <release>1</release></version>\n <other><major>9</major></other></DataConfig>",
        )
        .unwrap();
        let seen = look(Some(&dir));
        assert_eq!((seen.id.as_str(), seen.told), ("SDAA", Told::Files));
        assert_eq!(seen.version.map(|v| v.to_string()).as_deref(), Some("1.70.01"));
        // Without the game here, its files say nothing.
        assert_eq!(look(None).told, Told::Icf);
        let _ = std::fs::remove_dir_all(&root);
    }
}
