//! Built-in game plugins (`game.mai2`, `game.mu3`, `game.chusan`, `game.chuni`): what they know of
//! their cabinet.
//!
//! - Whether the cabinet is of its game, and then which ID and version the game has and what its
//!   program is called (to `sins` and `launch`), see [`crate::recognize`]. The rest is what it does
//!   while the game is its own, and none of it before.
//! - What its controls are called. Each has them in services of the cabinet, one for each part of
//!   it that is there on its own: those on its IO board (`mai2/io`, `chuni/io`) and those on its
//!   slider (`chuni/slider`). Their members are self-describing references onto the device that
//!   the plugin has them on, under the caller's own identity and priority, and are known under
//!   the name of the cabinet whichever device that is (`mai2.p1_button1`, `chuni.ir1`,
//!   `chuni.slider.1.up`), see `bus::known_as`. Both CHUNITHMs have one cabinet, so their
//!   controls have one name, that of the first. What every cabinet has, `test`, `service` and
//!   the coins, has one name in all of them: the plugin of each game has these in `cabinet/io`
//!   (`cabinet.test`), on the board that its cabinet has them on.
//! - Which switch of the IO board each of them is, it does not know: the game has a name for
//!   each, and its files for amdaemon say where on the board that is, see [`Wiring`]. The plugin
//!   knows what the game calls them, how they read while pressed and what they are to a player.
//! - Which devices it has beyond those of every cabinet, and where (to `devices`), its DIP
//!   switches (to `sins`), what amdaemon needs changed for it to run outside a shop (to
//!   `amdaemon`), and whether the game talks to devices itself (to `launch`).
//! - What it looks like, for pages (to `webui`), see [`crate::panels`].
//!
//! CHUNITHM comes in two kinds of cabinet, `[game.chusan] cabinet`, which tell all of that apart.

use crate::panels;
use crate::recognize::recognize;
use sins_plugin::control::Control;
use sins_plugin::device::{Declared, Devices, Transport};
use sins_plugin::game::{self, Place};
use sins_plugin::plugin::register;
use sins_plugin::settings::{Config, Level};
use sins_plugin::sins::{DipSwitch, Display, Sins};
use std::sync::{Arc, Mutex};

use serde_json::Value as Json;
use sins_plugin::{
    config, Ctx, Export, Import, Interface, MergeMode, Plugin, RefTransform, Registrar, Result,
    State, Subscription, When,
};
use sins_sega::games::ChuniSlider;
use sins_sega::{Adc, Io4, Slider};

pub const ALL: [fn(&mut Registrar<'_>); 4] =
    [register::<Mai2Game>, register::<Mu3Game>, register::<ChusanGame>, register::<ChuniGame>];

/// The controls of a cabinet. Becomes a plugin through [`game!`].
trait Game {
    /// What the controls of its cabinet are known under: `<this>/io` is the service of those on
    /// its IO board. The name of the game, unless the game has the cabinet of another.
    const CONTROLS: &'static str;
    const BUTTONS: &'static [ButtonSpec];
    /// Where on the IO board all of that is, for a game that has no files for amdaemon to say
    /// it, written as these have it.
    const WIRING: Option<&'static str> = None;
    /// What the game calls its lever, like that of O.N.G.E.K.I., among the inputs of its first
    /// player.
    const LEVER: Option<&'static str> = None;
    /// What the game calls the TEST and the SERVICE switch, and among the inputs of which
    /// player, or else of `system`.
    const SWITCHES: [(Option<usize>, &'static str); 2] = [(None, "test"), (None, "service")];
    /// The output that the game holds on while it takes coins, which opens the way of the coins
    /// on a cabinet.
    const COIN_BLOCK: Output = ("coin_block", 0);
    /// Whether there is a slider, like that of CHUNITHM.
    const SLIDER: bool = false;
    /// The light boards whose lights plugins may want to show too: the billboard and the air
    /// towers of CHUNITHM NEW, the buttons and the body of maimai. They are in a service of the
    /// name of the game, `<game>/led`, as what they light is of that game alone, each board by
    /// what it is on this cabinet.
    const LEDS: Option<Leds> = None;
    /// What tells the lights that the cabinet has on its IO board from the outputs of that board
    /// which the game sets, as states of `<cabinet>/io`: see [`mai2_lamps`] and [`mu3_lamps`].
    const LAMPS: Option<Lamps> = None;
    /// What `[sins.platform] game` names the game by, and the service that is there while the
    /// game is the plugin's own.
    const FAMILY: &'static str;
    /// Ordering offset after the game's own controls (`cabinet` group follows).
    const CABINET_ORDER: u16;
    type Config;
    fn cabinet(config: &Self::Config) -> Cabinet;
    /// The cabinet as pages show it, see [`panels`].
    fn panel() -> String;
}

/// What a game knows of its cabinet beyond the controls.
#[derive(Clone)]
struct Cabinet {
    /// Beyond those of every cabinet.
    devices: Vec<Declared>,
    dipsw: &'static [(u8, bool)],
    /// The files of the game for amdaemon, in the order that the game has them read in. Which of
    /// them are for this cabinet, `amdaemon` tells.
    files: &'static [&'static str],
    /// For amdaemon, `key = <JSON>`.
    changes: &'static [&'static str],
    /// The devices that the game opens itself, where it leaves all else to amdaemon: it gets
    /// these of sins and nothing more. `None` for a game that needs all of sins, as amdaemon does.
    game_devices: Option<&'static [&'static str]>,
    /// What its boards of model 15093 say they are, where the game does not take the usual
    /// one: see the state `board` of `led15093`.
    led15093: Option<&'static str>,
    /// The model of its card reader, where it is not the current one: see the state `model` of
    /// `nfc`.
    reader: Option<u8>,
    shows: Shows,
}

/// How a game is made to show as `display` of `sins` says. The plugin of a game knows which way
/// its game takes.
#[derive(Clone, Copy)]
enum Shows {
    /// It is told as it starts: a game made with Unity, which is this big on a cabinet, for when
    /// nobody says another size.
    Unity(u32, u32),
    /// The hook in its process changes its windows: a game with Direct3D 9.
    D3d9,
}

/// What a game made with Unity is started with to show as `display` says, at `size` unless that
/// says another one.
fn unity_args(display: &Display, size: (u32, u32)) -> String {
    let (width, height) = display.size.unwrap_or(size);
    let window = match (display.windowed, display.framed) {
        (false, _) => "-screen-fullscreen 1",
        (true, true) => "-screen-fullscreen 0",
        (true, false) => "-screen-fullscreen 0 -popupwindow",
    };
    // Unity counts monitors from 1.
    let monitor = match display.monitor {
        0 => String::new(),
        n => format!(" -monitor {}", n + 1),
    };
    format!("{window} -screen-width {width} -screen-height {height}{monitor}")
}

/// `launch`, with a type so that it can be asked for together with others.
#[derive(Clone, Copy)]
pub(crate) struct Launch(pub(crate) Interface);

impl Import for Launch {
    const INTERFACE: &'static str = "launch";
    fn new(interface: Interface) -> Result<Self> {
        Ok(Self(interface))
    }
}

/// `amdaemon`, likewise.
#[derive(Clone, Copy)]
struct Amdaemon(Interface);

impl Import for Amdaemon {
    const INTERFACE: &'static str = "amdaemon";
    fn new(interface: Interface) -> Result<Self> {
        Ok(Self(interface))
    }
}

/// The files for amdaemon that the games of ALLS come with.
const AMDAEMON_FILES: &[&str] = &["config_common.json", "config_server.json", "config_client.json"];
/// Those of CHUNITHM, which has two kinds of cabinet.
const CHUSAN_FILES: &[&str] = &[
    "config_common.json",
    "config_server.json",
    "config_client.json",
    "config_cvt.json",
    "config_sp.json",
];

/// What amdaemon needs changed for a game to run outside a shop. Later games authenticate in a
/// way that servers outside SEGA don't know, unless told to use the old one, which segatools
/// tells them as well. A later amdaemon takes the old way only without the AWS signature on what
/// the server of the shop hands out: `"allnet_auth.type" and "net_delivery.use_aws_signature" are
/// inconsistent`, and it does not go on. An earlier one does not know that key and takes no
/// notice of it.
const OUTSIDE_A_SHOP: &[&str] =
    &[r#"allnet_auth.type = "1.0""#, "net_delivery.use_aws_signature = false"];

/// Where lights and the like are.
fn serial(port: u32) -> Option<Transport> {
    Some(Transport::Serial { port, baud_rate: 115200 })
}

/// A light board of the cabinet, under the name that the user knows it by. Of several of a
/// `kind`, the first is number 0 to those that take its lights.
fn lights(id: &str, kind: &str, port: u32) -> Declared {
    Declared::new(id, serial(port)).kind(kind)
}

macro_rules! game {
    (@flag LEDS = $boards:expr) => {
        const LEDS: Option<Leds> = Some($boards);
    };
    (@flag LAMPS = $lamps:expr) => {
        const LAMPS: Option<Lamps> = Some($lamps);
    };
    (@flag WIRING = $wiring:expr) => {
        const WIRING: Option<&'static str> = Some($wiring);
    };
    (@flag LEVER = $lever:expr) => {
        const LEVER: Option<&'static str> = Some($lever);
    };
    (@flag SWITCHES = $switches:expr) => {
        const SWITCHES: [(Option<usize>, &'static str); 2] = $switches;
    };
    (@flag COIN_BLOCK = $output:expr) => {
        const COIN_BLOCK: Output = $output;
    };
    (@flag $flag:ident) => {
        const $flag: bool = true;
    };
    (
        $game:ident, $name:literal, $family:literal, $provides:expr,
        $controls:literal, $buttons:expr,
        $cabinet_order:expr, $config:ty, $files:expr, $panel:path, $cabinet:expr
        $(, $flag:ident $(= $value:expr)?)*
    ) => {
        struct $game;

        impl Game for $game {
            const CONTROLS: &'static str = $controls;
            const BUTTONS: &'static [ButtonSpec] = $buttons;
            const CABINET_ORDER: u16 = $cabinet_order;
            $(game!(@flag $flag $(= $value)?);)*
            const FAMILY: &'static str = $family;
            type Config = $config;
            fn cabinet(config: &$config) -> Cabinet {
                let cabinet: fn(&$config) -> Cabinet = $cabinet;
                cabinet(config)
            }
            fn panel() -> String {
                $panel()
            }
        }

        impl Plugin for $game {
            const NAME: &'static str = $name;
            const CATEGORY: sins_plugin::Category = sins_sega::category::GAME;
            const PROVIDES: &'static [&'static str] = $provides;
            type Config = $config;
            type Uses = ();

            fn start(ctx: Ctx, config: $config, (): ()) -> Result<Self> {
                recognize(ctx, $family, $files)?;
                // All that it does for its game, while the game is its own.
                ctx.when_service($family, move |ctx, _| {
                    describe_settings::<$config>(ctx)?;
                    start::<Self>(ctx, Self::cabinet(&config))
                })?;
                Ok(Self)
            }
        }
    };
}

/// The version in the data that comes with a game made with Unity.
const UNITY_VERSION: &[&str] = &["version/major", "version/minor", "version/release"];
const CHUNITHM_VERSION: &[&str] = &["version.vermajor", "version.verminor", "version.verrelease"];
const CHUNITHM_ID: &[Place] = &[Place::Conf { file: "project.conf", keys: &["project.gameid"] }];
const CHUNITHM_VERSIONS: &[Place] = &[
    Place::Conf { file: "project.conf", keys: CHUNITHM_VERSION },
    Place::Conf { file: "../data/A000/data.conf", keys: CHUNITHM_VERSION },
];

game!(
    Mai2Game,
    "game.mai2",
    "mai2",
    &["mai2", "mai2/*", "cabinet/*"],
    "mai2",
    MAI2_BUTTONS,
    18,
    (),
    game::Game {
        ids: &["SDEZ", "SDGA", "SDGB"],
        exe: "Sinmai.exe",
        args: "",
        platform: "ACA1",
        // The regions share the name of the exe.
        id: &[Place::Literal { file: "Sinmai_Data/Managed/Assembly-CSharp.dll" }],
        version: &[Place::Xml {
            file: "Sinmai_Data/StreamingAssets/A000/DataConfig.xml",
            keys: UNITY_VERSION,
        }],
    },
    panels::mai2,
    |()| {
        Cabinet {
            devices: vec![lights("led_1p", "led15070", 21), lights("led_2p", "led15070", 23)],
            dipsw: &[],
            files: AMDAEMON_FILES,
            changes: OUTSIDE_A_SHOP,
            // The game drives the lights of the buttons and of the cabinet itself.
            game_devices: Some(&["led_1p", "led_2p"]),
            led15093: None,
            reader: None,
            shows: Shows::Unity(2160, 1920),
        }
    },
    LEDS = MAI2_LEDS,
    LAMPS = mai2_lamps
);
game!(
    Mu3Game,
    "game.mu3",
    "mu3",
    &["mu3", "mu3/*", "cabinet/*"],
    "mu3",
    MU3_BUTTONS,
    11,
    (),
    game::Game {
        ids: &["SDDT"],
        exe: "mu3.exe",
        args: "",
        platform: "ACA1",
        id: &[],
        version: &[Place::Xml {
            file: "mu3_Data/StreamingAssets/GameData/A000/DataConfig.xml",
            keys: UNITY_VERSION,
        }],
    },
    panels::mu3,
    |()| {
        Cabinet {
            // The board of the lights of the side buttons, which the game drives itself.
            devices: vec![lights("led", "led15093", 3)],
            dipsw: &[],
            files: AMDAEMON_FILES,
            changes: OUTSIDE_A_SHOP,
            game_devices: Some(&["led"]),
            // The game calls the firmware of any other out of date.
            led15093: Some("15093-06\t6710A\t6709 \tA0\tAA53"),
            reader: None,
            shows: Shows::Unity(1080, 1920),
        }
    },
    LEVER = "analog_00",
    LEDS = MU3_LEDS,
    LAMPS = mu3_lamps,
    // It has no names for them either: the first switch of the board itself, and one among
    // those of the player.
    SWITCHES = [(None, "switch_system_00"), (Some(0), "switch_player_0_06")],
    COIN_BLOCK = ("switch_20_23", 1)
);
game!(
    ChusanGame,
    "game.chusan",
    "chusan",
    &["chusan", "chusan/*", "chuni/*", "cabinet/*"],
    // It has the cabinet of the first CHUNITHM.
    "chuni",
    CHUNI_IR_BUTTONS,
    22,
    ChusanSettings,
    game::Game {
        ids: &["SDHD", "SDGS"],
        exe: "ChusanApp.exe",
        args: "",
        platform: "ACA2",
        id: CHUNITHM_ID,
        version: CHUNITHM_VERSIONS,
    },
    panels::chusan,
    ChusanSettings::cabinet,
    SLIDER,
    LEDS = CHUSAN_LEDS
);
game!(
    ChuniGame,
    "game.chuni",
    "chuni",
    &["chuni", "chuni/*", "cabinet/*"],
    "chuni",
    CHUNI_IR_BUTTONS,
    6,
    (),
    game::Game {
        ids: &["SDBT"],
        exe: "chuniApp.exe",
        args: "",
        platform: "ACA1",
        id: CHUNITHM_ID,
        version: CHUNITHM_VERSIONS,
    },
    panels::chuni,
    |()| {
        Cabinet {
            devices: vec![],
            dipsw: &[],
            // It has no amdaemon.
            files: &[],
            changes: &[],
            game_devices: None,
            led15093: None,
            // The first model.
            reader: Some(1),
            shows: Shows::D3d9,
        }
    },
    WIRING = CHUNI_WIRING
);

config! {
    #[hidden]
    #[name(en = "CHUNITHM", zh = "中二节奏", ja = "CHUNITHM")]
    #[doc(
        en = "The layout and the controls of the CHUNITHM cabinet.",
        zh = "中二节奏的机台布局和操作。",
        ja = "CHUNITHM の筐体の配置と操作。",
    )]
    struct ChusanSettings {
        #[hidden]
        #[name(en = "Kind of cabinet", zh = "机台类型", ja = "筐体の種類")]
        #[doc(
            en = "sp: 120 Hz, with the VFD and e-money. cvt: 60 Hz, without either.
                  Determines the DIP switches, the ports of the light boards and the configuration amdaemon uses. Takes effect when the game starts again.",
            zh = "sp：120 Hz，带 VFD 和电子支付。cvt：60 Hz，两者皆无。
                  决定 DIP 开关、灯光板端口和 amdaemon 使用的配置。重新启动游戏后生效。",
            ja = "sp：120 Hz、VFD と電子マネーあり。cvt：60 Hz、どちらもなし。
                  DIP スイッチ、ライトボードのポート、amdaemon が使う設定を決定します。ゲームの再起動後に反映されます。",
        )]
        cabinet: String = "sp",
    }
}

impl ChusanSettings {
    fn cabinet(&self) -> Cabinet {
        let cvt = self.cabinet.trim().eq_ignore_ascii_case("cvt");
        let ports = if cvt { [2, 3] } else { [20, 21] };
        // The left one has the left half of the billboard and the left air tower.
        let mut devices = vec![
            lights("led_left", "led15093", ports[0]),
            lights("led_right", "led15093", ports[1]),
            Declared::new("slider", serial(1)),
        ];
        if cvt {
            devices.push(Declared::new("vfd", None));
        }
        let dipsw: &[(u8, bool)] =
            if cvt { &[(2, true), (3, true)] } else { &[(2, false), (3, false)] };
        Cabinet {
            devices,
            dipsw,
            files: CHUSAN_FILES,
            changes: OUTSIDE_A_SHOP,
            game_devices: None,
            led15093: None,
            // The CVT cabinet has the model before the current one.
            reader: cvt.then_some(2),
            shows: Shows::D3d9,
        }
    }
}

type GroupTexts = &'static [(&'static str, &'static str)];

const GROUP_1P: GroupTexts = &[("en", "Player 1"), ("zh", "1P 玩家"), ("ja", "1P")];
const GROUP_2P: GroupTexts = &[("en", "Player 2"), ("zh", "2P 玩家"), ("ja", "2P")];
const GROUP_CABINET: GroupTexts = &[("en", "Cabinet"), ("zh", "机台"), ("ja", "筐体")];
const GROUP_IR: GroupTexts = &[("en", "AIR Sensors"), ("zh", "红外感应"), ("ja", "AIR センサー")];
const GROUP_SLIDER: GroupTexts = &[("en", "Slider"), ("zh", "滑条"), ("ja", "スライダー")];
const GROUP_LEVER: GroupTexts = &[("en", "Lever"), ("zh", "摇杆"), ("ja", "レバー")];

struct ButtonSpec {
    name: &'static str,
    /// Whose it is to the game, the first player being 0, and what the game calls it: by these
    /// the files for amdaemon say where it is.
    player: usize,
    id: &'static str,
    active_low: bool,
    section: &'static str,
    section_texts: GroupTexts,
    order: u16,
    /// The one of the keyboard that it has unless the user says another.
    key: &'static str,
    en: &'static str,
    zh: &'static str,
    ja: &'static str,
}

macro_rules! btn {
    ($name:literal, $player:expr, $id:literal, $al:expr, $sec:literal, $sec_texts:expr, $ord:expr, $key:literal, $en:literal, $zh:literal, $ja:literal) => {
        ButtonSpec {
            name: $name,
            player: $player,
            id: $id,
            active_low: $al,
            section: $sec,
            section_texts: $sec_texts,
            order: $ord,
            key: $key,
            en: $en,
            zh: $zh,
            ja: $ja,
        }
    };
}

const MAI2_BUTTONS: &[ButtonSpec] = &[
    btn!(
        "p1_button1",
        0,
        "button_01",
        true,
        "1P",
        GROUP_1P,
        0,
        "W",
        "P1 Button 1",
        "1P 按键 1",
        "1P ボタン 1"
    ),
    btn!(
        "p1_button2",
        0,
        "button_02",
        true,
        "1P",
        GROUP_1P,
        1,
        "E",
        "P1 Button 2",
        "1P 按键 2",
        "1P ボタン 2"
    ),
    btn!(
        "p1_button3",
        0,
        "button_03",
        true,
        "1P",
        GROUP_1P,
        2,
        "D",
        "P1 Button 3",
        "1P 按键 3",
        "1P ボタン 3"
    ),
    btn!(
        "p1_button4",
        0,
        "button_04",
        true,
        "1P",
        GROUP_1P,
        3,
        "C",
        "P1 Button 4",
        "1P 按键 4",
        "1P ボタン 4"
    ),
    btn!(
        "p1_button5",
        0,
        "button_05",
        true,
        "1P",
        GROUP_1P,
        4,
        "X",
        "P1 Button 5",
        "1P 按键 5",
        "1P ボタン 5"
    ),
    btn!(
        "p1_button6",
        0,
        "button_06",
        true,
        "1P",
        GROUP_1P,
        5,
        "Z",
        "P1 Button 6",
        "1P 按键 6",
        "1P ボタン 6"
    ),
    btn!(
        "p1_button7",
        0,
        "button_07",
        true,
        "1P",
        GROUP_1P,
        6,
        "A",
        "P1 Button 7",
        "1P 按键 7",
        "1P ボタン 7"
    ),
    btn!(
        "p1_button8",
        0,
        "button_08",
        true,
        "1P",
        GROUP_1P,
        7,
        "Q",
        "P1 Button 8",
        "1P 按键 8",
        "1P ボタン 8"
    ),
    btn!(
        "p1_select",
        0,
        "select",
        false,
        "1P",
        GROUP_1P,
        8,
        "3",
        "P1 Select",
        "1P 选择键",
        "1P セレクト"
    ),
    btn!(
        "p2_button1",
        1,
        "button_01",
        true,
        "2P",
        GROUP_2P,
        9,
        "Numpad8",
        "P2 Button 1",
        "2P 按键 1",
        "2P ボタン 1"
    ),
    btn!(
        "p2_button2",
        1,
        "button_02",
        true,
        "2P",
        GROUP_2P,
        10,
        "Numpad9",
        "P2 Button 2",
        "2P 按键 2",
        "2P ボタン 2"
    ),
    btn!(
        "p2_button3",
        1,
        "button_03",
        true,
        "2P",
        GROUP_2P,
        11,
        "Numpad6",
        "P2 Button 3",
        "2P 按键 3",
        "2P ボタン 3"
    ),
    btn!(
        "p2_button4",
        1,
        "button_04",
        true,
        "2P",
        GROUP_2P,
        12,
        "Numpad3",
        "P2 Button 4",
        "2P 按键 4",
        "2P ボタン 4"
    ),
    btn!(
        "p2_button5",
        1,
        "button_05",
        true,
        "2P",
        GROUP_2P,
        13,
        "Numpad2",
        "P2 Button 5",
        "2P 按键 5",
        "2P ボタン 5"
    ),
    btn!(
        "p2_button6",
        1,
        "button_06",
        true,
        "2P",
        GROUP_2P,
        14,
        "Numpad1",
        "P2 Button 6",
        "2P 按键 6",
        "2P ボタン 6"
    ),
    btn!(
        "p2_button7",
        1,
        "button_07",
        true,
        "2P",
        GROUP_2P,
        15,
        "Numpad4",
        "P2 Button 7",
        "2P 按键 7",
        "2P ボタン 7"
    ),
    btn!(
        "p2_button8",
        1,
        "button_08",
        true,
        "2P",
        GROUP_2P,
        16,
        "Numpad7",
        "P2 Button 8",
        "2P 按键 8",
        "2P ボタン 8"
    ),
    btn!(
        "p2_select",
        1,
        "select",
        false,
        "2P",
        GROUP_2P,
        17,
        "NumpadMultiply",
        "P2 Select",
        "2P 选择键",
        "2P セレクト"
    ),
];

/// The files of O.N.G.E.K.I. name each switch of the board by where it is, and all of them among
/// those of its one player: what each is, only the game knows.
const MU3_BUTTONS: &[ButtonSpec] = &[
    btn!("left1", 0, "switch_player_0_00", false, "1P", GROUP_1P, 0, "A", "Left 1", "左 1", "左 1"),
    btn!("left2", 0, "switch_player_0_05", false, "1P", GROUP_1P, 1, "S", "Left 2", "左 2", "左 2"),
    btn!("left3", 0, "switch_player_0_04", false, "1P", GROUP_1P, 2, "D", "Left 3", "左 3", "左 3"),
    btn!(
        "right1",
        0,
        "switch_player_0_01",
        false,
        "1P",
        GROUP_1P,
        3,
        "J",
        "Right 1",
        "右 1",
        "右 1"
    ),
    btn!(
        "right2",
        0,
        "switch_player_1_00",
        false,
        "1P",
        GROUP_1P,
        4,
        "K",
        "Right 2",
        "右 2",
        "右 2"
    ),
    btn!(
        "right3",
        0,
        "switch_player_0_15",
        false,
        "1P",
        GROUP_1P,
        5,
        "L",
        "Right 3",
        "右 3",
        "右 3"
    ),
    btn!(
        "left_side",
        0,
        "switch_player_1_15",
        true,
        "1P",
        GROUP_1P,
        6,
        "Q",
        "Left Side",
        "左侧键",
        "左サイド"
    ),
    btn!(
        "right_side",
        0,
        "switch_player_0_14",
        true,
        "1P",
        GROUP_1P,
        7,
        "E",
        "Right Side",
        "右侧键",
        "右サイド"
    ),
    btn!(
        "left_menu",
        0,
        "switch_player_1_14",
        false,
        "1P",
        GROUP_1P,
        8,
        "U",
        "Left Menu",
        "左菜单",
        "左メニュー"
    ),
    btn!(
        "right_menu",
        0,
        "switch_player_0_13",
        false,
        "1P",
        GROUP_1P,
        9,
        "O",
        "Right Menu",
        "右菜单",
        "右メニュー"
    ),
];

const CHUNI_IR_BUTTONS: &[ButtonSpec] = &[
    btn!("ir1", 0, "photo_sensor_6", true, "ir", GROUP_IR, 0, "4", "AIR 1", "红外 1", "AIR 1"),
    btn!("ir2", 0, "photo_sensor_5", true, "ir", GROUP_IR, 1, "5", "AIR 2", "红外 2", "AIR 2"),
    btn!("ir3", 0, "photo_sensor_4", true, "ir", GROUP_IR, 2, "6", "AIR 3", "红外 3", "AIR 3"),
    btn!("ir4", 0, "photo_sensor_3", true, "ir", GROUP_IR, 3, "7", "AIR 4", "红外 4", "AIR 4"),
    btn!("ir5", 0, "photo_sensor_2", true, "ir", GROUP_IR, 4, "8", "AIR 5", "红外 5", "AIR 5"),
    btn!("ir6", 0, "photo_sensor_1", true, "ir", GROUP_IR, 5, "9", "AIR 6", "红外 6", "AIR 6"),
];

/// Where the controls of the first CHUNITHM are, which has no amdaemon and so no files for it:
/// as those of CHUNITHM NEW have it, whose cabinet it is.
const CHUNI_WIRING: &str = r#"{"input": {
    "system": [
        {"id": "test", "type": "usb_switch", "usb_player": -1, "index": 0},
        {"id": "service", "type": "usb_switch", "usb_player": 0, "index": 6}
    ],
    "players": [[
        {"id": "photo_sensor_6", "type": "usb_switch", "usb_player": 0, "index": 13},
        {"id": "photo_sensor_5", "type": "usb_switch", "usb_player": 1, "index": 13},
        {"id": "photo_sensor_4", "type": "usb_switch", "usb_player": 0, "index": 12},
        {"id": "photo_sensor_3", "type": "usb_switch", "usb_player": 1, "index": 12},
        {"id": "photo_sensor_2", "type": "usb_switch", "usb_player": 0, "index": 11},
        {"id": "photo_sensor_1", "type": "usb_switch", "usb_player": 1, "index": 11}
    ]]
}}"#;

/// Which switch of the IO board is which button, and which of its outputs is which lamp: the
/// game knows each by a name, and its files for amdaemon say where on the board that is (`input`
/// and `output` in them). They say neither how a switch reads while it is pressed nor what it is
/// to a player, which is what the plugin of the game knows.
#[derive(Clone, Debug, Default, PartialEq)]
struct Wiring {
    /// Each with the list that it is in, that of a player or else `system`, and its name.
    inputs: Vec<(Option<usize>, String, Input)>,
    /// The number of the first among the outputs of the board that each name is for, and how
    /// many it is for.
    outputs: Vec<(String, u8, u8)>,
}

/// An output of the board as the game has it: what its files call it, and which it is among
/// those that this name is for. They name most outputs one by one, and those of O.N.G.E.K.I.
/// several at once (`switch_00_15`).
type Output = (&'static str, u8);

/// Where an input is on the IO board.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Input {
    /// A switch of a player of the board, or with none one of the board itself.
    Switch(Option<u8>, u8),
    Analog(u8),
}

impl Input {
    /// What `io4` has it as. `None` for what that has not.
    fn member(self) -> Option<String> {
        match self {
            Self::Switch(Some(player), bit) if player < 2 && bit < 16 => {
                Some(format!("switch.{player}.{bit}"))
            }
            // The first of the two that the board has for itself, which amdaemon reads where the
            // tenth switch of the first player would be.
            Self::Switch(None, 0) => Some("switch.0.9".into()),
            Self::Analog(channel) if channel < 8 => Some(format!("adc.{channel}")),
            _ => None,
        }
    }
}

impl Wiring {
    /// What `settings` say, which are what amdaemon is started with. Of what is on another
    /// board than the first one, or on none that is on USB, nothing is taken.
    fn of(settings: &Json) -> Self {
        let number = |relation: &Json, key: &str| relation.get(key).and_then(Json::as_i64);
        let first = |relation: &Json| number(relation, "usb_node").unwrap_or(0) == 0;
        let named = |relation: &Json| Some(relation.get("id")?.as_str()?.to_string());
        let lists = |section: &str| {
            let section = settings.get(section);
            let list = |list: Option<&Json>| list.and_then(Json::as_array).cloned();
            let system = list(section.and_then(|s| s.get("system"))).unwrap_or_default();
            let players = list(section.and_then(|s| s.get("players"))).unwrap_or_default();
            let players = players.into_iter().map(move |player| list(Some(&player)));
            let players = players.enumerate().map(|(n, list)| (Some(n), list.unwrap_or_default()));
            [(None, system)].into_iter().chain(players)
        };
        let mut wiring = Self::default();
        for (list, relations) in lists("input") {
            for relation in relations.iter().filter(|relation| first(relation)) {
                let index = number(relation, "index").and_then(|index| u8::try_from(index).ok());
                let input = match relation.get("type").and_then(Json::as_str) {
                    Some("usb_switch") => {
                        let player = number(relation, "usb_player").unwrap_or(-1);
                        index.map(|index| Input::Switch(u8::try_from(player).ok(), index))
                    }
                    Some("usb_analog") => index.map(Input::Analog),
                    _ => None,
                };
                if let (Some(id), Some(input)) = (named(relation), input) {
                    wiring.inputs.push((list, id, input));
                }
            }
        }
        for (_, relations) in lists("output") {
            for relation in relations.iter().filter(|relation| first(relation)) {
                let general = relation.get("type").and_then(Json::as_str) == Some("usb_general");
                let index = u8::try_from(number(relation, "index").unwrap_or(0));
                let count = u8::try_from(number(relation, "count").unwrap_or(1));
                if let (true, Some(id), Ok(index), Ok(count)) =
                    (general, named(relation), index, count)
                {
                    wiring.outputs.push((id, index, count));
                }
            }
        }
        wiring
    }

    /// Where the input is that the game calls `id`, among those of `player` or else of `system`.
    fn input(&self, player: Option<usize>, id: &str) -> Option<Input> {
        let found = self.inputs.iter().find(|(list, name, _)| *list == player && name == id);
        found.map(|(.., input)| *input)
    }

    /// The number of `output` among the outputs of the board.
    fn output(&self, (id, nth): Output) -> Option<u8> {
        let &(_, index, count) = self.outputs.iter().find(|(name, ..)| name == id)?;
        index.checked_add(nth).filter(|_| nth < count)
    }

    /// Which switches of `specs` are low while pressed, as `io4` takes it.
    fn active_low(&self, specs: &[ButtonSpec]) -> [u16; 2] {
        let mut masks = [0u16; 2];
        for spec in specs.iter().filter(|spec| spec.active_low) {
            if let Some(Input::Switch(Some(player), bit)) = self.input(Some(spec.player), spec.id) {
                if player < 2 && bit < 16 {
                    masks[player as usize] |= 1 << bit;
                }
            }
        }
        masks
    }
}

/// Whether the output of number `index` is on in `set`, which is what the game sets the outputs
/// of the board to: the first of them is the lowest bit of the first byte.
fn is_on(set: &[u8], index: u8) -> bool {
    set.get(usize::from(index / 8)).is_some_and(|byte| byte & (1 << (index % 8)) != 0)
}

/// Tells the others what the game knows of its cabinet, whenever they are there.
fn describe(ctx: Ctx, cabinet: Cabinet) -> Result<()> {
    let known = cabinet.clone();
    ctx.when(move |_, devices: Devices| devices.declare(&known.devices))?;
    ctx.when(move |_, sins: Sins| {
        cabinet
            .dipsw
            .iter()
            .map(|&(n, on)| {
                let sw = sins.dipsw(n)?;
                sw.set(on);
                Ok(sw)
            })
            .collect::<Result<Vec<DipSwitch>>>()
    })?;
    let said = [("files", cabinet.files.join("\n")), ("change", cabinet.changes.join("\n"))];
    ctx.when_service("amdaemon", move |_, amdaemon| {
        let said = said.iter().filter(|(_, text)| !text.is_empty());
        let tell = said.map(|(name, text)| {
            let state = amdaemon.state(name)?;
            state.set(text.as_bytes());
            Ok(state)
        });
        tell.collect::<Result<Vec<State>>>()
    })?;
    if let Some(devices) = cabinet.game_devices {
        ctx.when_service("launch", move |_, launch| {
            let state = launch.state("game_devices")?;
            state.set(devices.join("\n").as_bytes());
            Ok(state)
        })?;
    }
    if let Some(board) = cabinet.led15093 {
        ctx.when_service("led15093", move |_, boards| {
            let state = boards.state("board")?;
            state.set(board.as_bytes());
            Ok(state)
        })?;
    }
    if let Some(model) = cabinet.reader {
        ctx.when_service("nfc", move |_, reader| {
            let state = reader.state("model")?;
            state.set(model.to_string().as_bytes());
            Ok(state)
        })?;
    }
    // How the game shows is what plugins say of it (`display` of `sins`), as the game takes it.
    match cabinet.shows {
        Shows::Unity(width, height) => {
            ctx.when(move |_, (sins, launch): (Sins, Launch)| {
                let args = launch.0.state("game_args")?;
                let tell = move || match sins.display() {
                    Ok(Some(display)) => {
                        _ = args.set(unity_args(&display, (width, height)).as_bytes())
                    }
                    _ => args.release(),
                };
                // Heard first and told then, so that nothing falls in between.
                let again = tell.clone();
                let heard = sins.state("display")?.subscribe(move |_| again())?;
                tell();
                Ok(heard)
            })?;
        }
        Shows::D3d9 => {
            ctx.when(move |_, sins: Sins| {
                let tell = move || _ = sins.set_d3d9_window(sins.display().ok().flatten().as_ref());
                let heard = sins.state("display")?.subscribe(move |_| tell())?;
                tell();
                Ok(heard)
            })?;
        }
    }
    Ok(())
}

/// The controls of a game, each part of them while the device that it is on is there: the plugin
/// of the game says itself which devices the cabinet has, and the user may leave one to the game.
struct Controls {
    #[allow(dead_code)]
    io4: When<Wired>,
    #[allow(dead_code)]
    slider: Option<When<()>>,
    #[allow(dead_code)]
    leds: Option<When<()>>,
}

/// The controls on the IO board as it is wired now, with how that is. None while nothing says
/// how it is wired.
type Wired = Arc<Mutex<Option<(Wiring, Handles)>>>;

/// What a game has of its controls on `io4` while they are there.
struct Handles {
    /// `<cabinet>/io`, and `cabinet/io`.
    services: [Export; 2],
    active_low: State,
    lever_default: Option<Adc>,
    /// To what the game sets on the board, of which the lights are told.
    outputs: Vec<Subscription>,
}

impl Handles {
    /// Takes them back, as when the board is wired another way.
    fn close(self) {
        self.outputs.into_iter().for_each(Subscription::cancel);
        self.services.into_iter().for_each(|service| _ = service.withdraw());
        self.active_low.release();
        if let Some(lever) = self.lever_default {
            lever.release();
        }
    }
}

/// Has the controls on the IO board as `settings` of `amdaemon` say that it is wired, and again
/// whenever they say another way.
fn follow<G: Game>(ctx: Ctx, io4: Io4, amdaemon: Amdaemon) -> Result<Wired> {
    let wired = Wired::default();
    let now = wired.clone();
    amdaemon.0.state("settings")?.subscribe(move |settings| {
        let settings = settings.value.and_then(|text| serde_json::from_slice::<Json>(text).ok());
        let wiring = settings.as_ref().map(Wiring::of);
        let mut now = now.lock().unwrap();
        if now.as_ref().map(|(wiring, _)| wiring) == wiring.as_ref() {
            return;
        }
        if let Some((_, handles)) = now.take() {
            handles.close();
        }
        *now = wiring.and_then(|wiring| match on_io4::<G>(ctx, io4, &wiring) {
            Ok(handles) => Some((wiring, handles)),
            Err(e) => {
                ctx.log(format!("the controls on the IO board are not there: {e}"));
                None
            }
        });
    })?;
    Ok(wired)
}

/// Has the settings of the plugin of a game in the config while the game is its own. They are
/// registered as hidden, so that they count and are checked whichever game is there, and nobody
/// finds those of a game that is not in the config.
fn describe_settings<C: Config>(ctx: Ctx) -> Result<()> {
    let mut settings = C::describe();
    settings.iter_mut().for_each(|setting| setting.about.level = Level::Normal);
    ctx.describe_settings(&settings)
}

/// What the plugin of a game does while the game is its own.
fn start<G: Game>(ctx: Ctx, cabinet: Cabinet) -> Result<Controls> {
    describe(ctx, cabinet)?;
    ctx.when_service("webui", |_, webui| {
        let state = webui.state("panels")?;
        state.set(G::panel().as_bytes());
        Ok(state)
    })?;
    let io4 = match G::WIRING {
        Some(written) => {
            let wiring = Wiring::of(&serde_json::from_str(written).expect("JSON, written here"));
            ctx.when(move |ctx, io4: Io4| {
                let handles = on_io4::<G>(ctx, io4, &wiring)?;
                Ok(Arc::new(Mutex::new(Some((wiring.clone(), handles)))))
            })?
        }
        None => {
            ctx.when(|ctx, (io4, amdaemon): (Io4, Amdaemon)| follow::<G>(ctx, io4, amdaemon))?
        }
    };
    let slider = match G::SLIDER {
        true => Some(ctx.when(|ctx, slider: Slider| on_slider::<G>(ctx, slider))?),
        false => None,
    };
    let leds = match G::LEDS {
        Some((boards, states)) => Some(ctx.when_service(boards, move |ctx, boards| {
            // What the game shows on each of them, as the board says it.
            let svc = ctx.provide(&format!("{}/led", G::FAMILY))?;
            for (name, state) in states {
                svc.reference(name, boards.target(state), RefTransform::Identity)?;
            }
            Ok(())
        })?),
        None => None,
    };
    Ok(Controls { io4, slider, leds })
}

/// The light boards of a cabinet: the service of their model, and what each of their states is
/// in `<game>/led`, with the state that it is of the board. The boards of a model are counted
/// from 0, in the order in which the cabinet has them (see [`lights`]).
type Leds = (&'static str, &'static [(&'static str, &'static str)]);

/// The two boards of CHUNITHM NEW, of model 15093: the left half of the billboard with the left
/// air tower, and the right one.
const CHUSAN_LEDS: Leds = ("led15093", &[("led.left", "0.lights"), ("led.right", "1.lights")]);
/// The one board of O.N.G.E.K.I., of model 15093.
const MU3_LEDS: Leds = ("led15093", &[("led.lights", "0.lights")]);
/// The two boards of maimai, of model 15070: that of 1P and that of 2P.
const MAI2_LEDS: Leds = (
    "led15070",
    &[
        ("led.1p.fet", "0.fet"),
        ("led.1p.dc", "0.dc"),
        ("led.1p.gs", "0.gs"),
        ("led.2p.fet", "1.fet"),
        ("led.2p.dc", "1.dc"),
        ("led.2p.gs", "1.gs"),
    ],
);

/// Tells lights from the outputs of `io4`, as states of the service given, on a board that is
/// wired as said.
type Lamps = fn(&Board, &Export) -> Result<Vec<Subscription>>;

/// The IO board of the cabinet as it is wired, and what was asked of it that no file says.
struct Board<'a> {
    io4: Io4,
    wiring: &'a Wiring,
    missing: std::cell::RefCell<Vec<String>>,
}

impl Board<'_> {
    /// What `io4` has the input as that the game calls `id`, which `name` is to be. `None` if
    /// no file says where it is, which is kept to be said.
    fn input(&self, name: &str, player: Option<usize>, id: &str) -> Option<String> {
        let member = self.wiring.input(player, id).and_then(Input::member);
        if member.is_none() {
            self.missing.borrow_mut().push(format!("{name} ({id})"));
        }
        member
    }

    /// The number of `output` among the outputs of the board, which `name` is to tell. `None` as
    /// with [`Self::input`].
    fn output(&self, name: &str, output: Output) -> Option<u8> {
        let index = self.wiring.output(output);
        let missing = format!("{name} ({})", output.0);
        if index.is_none() && !self.missing.borrow().contains(&missing) {
            self.missing.borrow_mut().push(missing);
        }
        index
    }
}

const GROUP_LIGHTS: GroupTexts = &[("en", "Lights"), ("zh", "灯光"), ("ja", "ライト")];

/// The lights of the six buttons of O.N.G.E.K.I., which the game has on its IO board, as a state
/// of the cabinet: `led.buttons`, R, G and B of each, the three left ones first, 255 for a color
/// that is on and 0 for one that is off.
///
/// The files of the game name these outputs several at once, so which of them is which light is
/// not in them: the game has a table of its own for that, which is this one. Without one of them
/// on the board as it is wired, there is no such state.
fn mu3_lamps(board: &Board, svc: &Export) -> Result<Vec<Subscription>> {
    const LOW: &str = "switch_00_15";
    const HIGH: &str = "switch_20_23";
    // The red, the green and the blue of each button.
    #[rustfmt::skip]
    const LIGHTS: [Output; 18] = [
        (LOW, 7), (LOW, 4), (LOW, 6),
        (LOW, 3), (LOW, 5), (LOW, 2),
        (LOW, 1), (LOW, 0), (LOW, 15),
        (LOW, 14), (LOW, 13), (LOW, 12),
        (LOW, 11), (LOW, 10), (LOW, 9),
        (LOW, 8), (HIGH, 3), (HIGH, 2),
    ];
    let at = LIGHTS.map(|light| board.output("mu3.led.buttons", light));
    let Some(at) = at.into_iter().collect::<Option<Vec<u8>>>() else { return Ok(Vec::new()) };
    let buttons = svc.state("led.buttons", MergeMode::Latest)?;
    let about = Control::colors().group("lights").group_texts(GROUP_LIGHTS);
    let about = about
        .text("en", "Button lights", "R, G and B of each button, the three left ones first.")
        .text("zh", "按键灯", "每个按键的 R、G、B，先是左边三个。")
        .text("ja", "ボタンのライト", "各ボタンの R、G、B。左の 3 つが先です。");
    svc.describe("led.buttons", &about)?;
    let set = board.io4.on_gpio_changed(move |set| {
        let lights = at.iter().map(|&at| if is_on(set, at) { 255 } else { 0 });
        buttons.set(&lights.collect::<Vec<u8>>());
    })?;
    Ok(vec![set])
}

/// The lamps that the cabinet of maimai has on its IO board, as states of the cabinet: the game
/// sets outputs of the board, each of which it has a name for.
///
/// - `led.reader.1p` and `led.reader.2p`, the lamp of the code reader of each player, and
///   `led.camera.ring` and `led.camera.rec`, the ring of the camera and its recording lamp: a
///   byte each, 1 while it is on.
/// - `led.billboard`: R, G and B of the light above 1P, then of that above 2P. The game sets
///   these with a command of the board that is its own, so no file says where they are.
fn mai2_lamps(board: &Board, svc: &Export) -> Result<Vec<Subscription>> {
    const LAMPS: [(&str, &str, [&str; 3]); 4] = [
        (
            "led.reader.1p",
            "left_reader_led",
            ["P1 code reader lamp", "1P 读码器灯", "1P コードリーダーのランプ"],
        ),
        (
            "led.reader.2p",
            "right_reader_led",
            ["P2 code reader lamp", "2P 读码器灯", "2P コードリーダーのランプ"],
        ),
        (
            "led.camera.ring",
            "camera_led_circle",
            ["Camera ring light", "摄像头环形灯", "カメラのリングライト"],
        ),
        (
            "led.camera.rec",
            "camera_led_red",
            ["Camera recording lamp", "摄像头录制灯", "カメラの録画ランプ"],
        ),
    ];
    let mut outputs = Vec::new();
    for (order, (name, id, [en, zh, ja])) in LAMPS.into_iter().enumerate() {
        outputs.extend(lamp(board, svc, "mai2", name, ((id, 0), true), |about| {
            let about = about.group("lights").group_texts(GROUP_LIGHTS).order(order as u16);
            about.text("en", en, "").text("zh", zh, "").text("ja", ja, "")
        })?);
    }
    let billboard = svc.state("led.billboard", MergeMode::Latest)?;
    let about = Control::colors().group("lights").group_texts(GROUP_LIGHTS).order(4);
    let about = about
        .text("en", "Top lights", "R, G and B of the light above 1P, then of that above 2P.")
        .text("zh", "顶部灯", "1P 上方那盏灯的 R、G、B，然后是 2P 上方那盏。")
        .text("ja", "トップライト", "1P 上のライトの R、G、B、続いて 2P 上のライト。");
    svc.describe("led.billboard", &about)?;
    outputs.push(board.io4.state("io4.unique.changed")?.subscribe(move |u| {
        if let Some(&[_, _, r1, r2, g1, g2, b1, b2, ..]) = u.value {
            billboard.set(&[r1, g1, b1, r2, g2, b2]);
        }
    })?);
    Ok(outputs)
}

/// Has the state `name` of `svc`, whose members are known under `known`, say whether `output` of
/// the board is `on`: a byte, 1 while it is. Without that output on the board as it is wired,
/// there is no such state.
fn lamp(
    board: &Board,
    svc: &Export,
    known: &str,
    name: &str,
    (output, on): (Output, bool),
    about: impl FnOnce(Control) -> Control,
) -> Result<Option<Subscription>> {
    let Some(index) = board.output(&format!("{known}.{name}"), output) else { return Ok(None) };
    let state = svc.state(name, MergeMode::Latest)?;
    svc.describe(name, &about(Control::lamp()))?;
    let told = move |set: &[u8]| _ = state.set(&[(is_on(set, index) == on).into()]);
    board.io4.on_gpio_changed(told).map(Some)
}

/// The controls of the cabinet that are on its IO board, which is `io4` here and wired as said.
fn on_io4<G: Game>(ctx: Ctx, io4: Io4, wiring: &Wiring) -> Result<Handles> {
    let svc = ctx.provide(&format!("{}/io", G::CONTROLS))?;
    // What every cabinet has, by the name that all of them have it under.
    let services = match ctx.provide("cabinet/io") {
        Ok(cabinet) => [svc, cabinet],
        Err(e) => {
            let _ = svc.withdraw();
            return Err(e);
        }
    };
    // What is there of it stays with nobody if the rest fails.
    let mut outputs = Vec::new();
    let board = Board { io4, wiring, missing: Default::default() };
    match fill::<G>(&board, services, &mut outputs) {
        Ok((active_low, lever_default)) => {
            let missing = board.missing.into_inner();
            if !missing.is_empty() {
                ctx.log(format!(
                    "the files of the game for amdaemon do not say where these are on the IO \
                     board, so they are not there: {}",
                    missing.join(", ")
                ));
            }
            Ok(Handles { services, active_low, lever_default, outputs })
        }
        Err(e) => {
            outputs.into_iter().for_each(Subscription::cancel);
            services.into_iter().for_each(|service| _ = service.withdraw());
            Err(e)
        }
    }
}

/// Fills `<cabinet>/io` and `cabinet/io` with what the cabinet has on its IO board.
fn fill<G: Game>(
    board: &Board,
    [svc, cabinet]: [Export; 2],
    outputs: &mut Vec<Subscription>,
) -> Result<(State, Option<Adc>)> {
    let io4 = board.io4;
    // For who counts the coins itself, and has no switch to close.
    cabinet.reference("coin.add", io4.target("coin.add"), RefTransform::Identity)?;
    let active_low = io4.set_active_low(board.wiring.active_low(G::BUTTONS))?;
    let own = |name: &str| format!("{}.{name}", G::CONTROLS);

    for spec in G::BUTTONS {
        let at = board.input(&own(spec.name), Some(spec.player), spec.id);
        let Some(member) = at else { continue };
        svc.control(
            spec.name,
            io4.target(&member),
            RefTransform::Identity,
            Control::button()
                .group(spec.section)
                .group_texts(spec.section_texts)
                .order(spec.order)
                .key(spec.key)
                .text("en", spec.en, "")
                .text("zh", spec.zh, "")
                .text("ja", spec.ja, ""),
        )?;
    }

    let base = G::CABINET_ORDER;
    let about =
        |order: u16| Control::button().group("cabinet").group_texts(GROUP_CABINET).order(order);
    let [(test_of, test), (service_of, service)] = G::SWITCHES;
    if let Some(member) = board.input("cabinet.test", test_of, test) {
        let about = about(base).key("F1").text("en", "Test", "").text("zh", "测试", "").text(
            "ja",
            "テスト",
            "",
        );
        cabinet.control("test", io4.target(&member), RefTransform::Identity, about)?;
    }
    if let Some(member) = board.input("cabinet.service", service_of, service) {
        let about = about(base + 1)
            .key("F2")
            .text("en", "Service", "")
            .text("zh", "服务", "")
            .text("ja", "サービス", "");
        cabinet.control("service", io4.target(&member), RefTransform::Identity, about)?;
    }
    // The coin switch of the board, which the files have no name for: amdaemon counts the coins
    // of the board itself.
    cabinet.control(
        "coin",
        io4.target("coin"),
        RefTransform::Identity,
        about(base + 2).key("F3").text("en", "Insert coin", "").text("zh", "投币", "").text(
            "ja",
            "コイン投入",
            "",
        ),
    )?;
    // The game holds an output on while it takes coins, which on a cabinet opens their way, and
    // lets go of it while it takes none: before it is ready, and with no room for more than one
    // more coin. The cabinet holds the coins back while that output is off.
    outputs.extend(lamp(
        board,
        &cabinet,
        "cabinet",
        "coin.block",
        (G::COIN_BLOCK, false),
        |about| {
            about
                .group("cabinet")
                .group_texts(GROUP_CABINET)
                .order(base + 3)
                .text("en", "Coin lock", "On while the game takes no coins.")
                .text("zh", "投币锁", "游戏不收币时为开。")
                .text("ja", "コインブロッカー", "ゲームがコインを受け付けない間はオンです。")
        },
    )?);

    let lever = G::LEVER.and_then(|lever| board.input(&own("lever"), Some(0), lever));
    let lever_default = match lever {
        Some(member) => {
            svc.control(
                "lever",
                io4.target(&member),
                RefTransform::IntConvert { offset: 32768, invert: true },
                Control::axis()
                    .group("lever")
                    .group_texts(GROUP_LEVER)
                    .order(10)
                    .key("Mouse")
                    .text("en", "Lever", "")
                    .text("zh", "摇杆", "")
                    .text("ja", "レバー", ""),
            )?;
            // Center fallback under our own low priority; any plugin writing `mu3.lever` or the
            // channel of the board overrides it automatically and falls back cleanly on
            // `release()`.
            let default = Adc(io4.interface.state(&member)?);
            default.set(lever_to_adc(0));
            Some(default)
        }
        None => None,
    };

    if let Some(lamps) = G::LAMPS {
        outputs.extend(lamps(board, &svc)?);
    }
    Ok((active_low, lever_default))
}

/// The controls of the cabinet that are on its slider.
fn on_slider<G: Game>(ctx: Ctx, slider: Slider) -> Result<()> {
    let svc = ctx.provide(&format!("{}/slider", G::CONTROLS))?;
    // All of its cells at once, and the lights that the game has on it.
    svc.reference("slider.touch", slider.target("touch"), RefTransform::Identity)?;
    svc.reference("slider.lights", slider.target("slider.lights"), RefTransform::Identity)?;
    // The upper and the lower cell of each column, from the left: how the cabinet has the cells
    // of the board laid out.
    let parts = [(".up", ", upper", " 上", " 上"), (".down", ", lower", " 下", " 下")];
    // As segatools has them: a key for two columns of the slider, both cells of each.
    const KEYS: [&str; 8] = ["S", "D", "F", "G", "H", "J", "K", "L"];
    for column in 1..=ChuniSlider::COLUMNS {
        for (at, (part, en, zh, ja)) in parts.into_iter().enumerate() {
            svc.control(
                &format!("slider.{column}{part}"),
                slider.target(&format!("cell.{}", ChuniSlider::cell(column, at == 1))),
                RefTransform::Identity,
                Control::pressure()
                    .group("slider")
                    .group_texts(GROUP_SLIDER)
                    .order((5 + column * 2 + at) as u16)
                    .key(KEYS[(column - 1) / 2])
                    .text("en", &format!("Slider {column}{en}"), "")
                    .text("zh", &format!("滑条 {column}{zh}"), "")
                    .text("ja", &format!("スライダー {column}{ja}"), ""),
            )?;
        }
    }
    Ok(())
}

fn lever_to_adc(position: i16) -> u16 {
    !((position as u16) ^ 0x8000)
}

#[cfg(test)]
fn adc_to_lever(adc: u16) -> i16 {
    ((!adc) ^ 0x8000) as i16
}

/// What the files of games for amdaemon say of their IO boards, for tests.
#[cfg(test)]
pub(crate) mod files {
    /// What the files of maimai for amdaemon say of its IO board.
    pub const MAI2: &str = r#"{
        "input": {
            "system": [
                {"id": "test", "type": "usb_switch", "usb_player": -1, "index": 0},
                {"id": "service", "type": "usb_switch", "usb_player": 0, "index": 6}
            ],
            "players": [[
                {"id": "button_01", "type": "usb_switch", "usb_player": 0, "index": 2},
                {"id": "button_02", "type": "usb_switch", "usb_player": 0, "index": 3},
                {"id": "button_03", "type": "usb_switch", "usb_player": 0, "index": 0},
                {"id": "button_04", "type": "usb_switch", "usb_player": 0, "index": 15},
                {"id": "button_05", "type": "usb_switch", "usb_player": 0, "index": 14},
                {"id": "button_06", "type": "usb_switch", "usb_player": 0, "index": 13},
                {"id": "button_07", "type": "usb_switch", "usb_player": 0, "index": 12},
                {"id": "button_08", "type": "usb_switch", "usb_player": 0, "index": 11},
                {"id": "select", "type": "usb_switch", "usb_player": 0, "index": 1}
            ], [
                {"id": "button_01", "type": "usb_switch", "usb_player": 1, "index": 2},
                {"id": "button_02", "type": "usb_switch", "usb_player": 1, "index": 3},
                {"id": "button_03", "type": "usb_switch", "usb_player": 1, "index": 0},
                {"id": "button_04", "type": "usb_switch", "usb_player": 1, "index": 15},
                {"id": "button_05", "type": "usb_switch", "usb_player": 1, "index": 14},
                {"id": "button_06", "type": "usb_switch", "usb_player": 1, "index": 13},
                {"id": "button_07", "type": "usb_switch", "usb_player": 1, "index": 12},
                {"id": "button_08", "type": "usb_switch", "usb_player": 1, "index": 11},
                {"id": "select", "type": "usb_switch", "usb_player": 1, "index": 4}
            ]]
        },
        "output": {
            "system": [
                {"id": "coin_block", "type": "usb_general", "usb_node": 0, "index": 6, "count": 1},
                {"id": "left_reader_led", "type": "usb_general", "usb_node": 0, "index": 5, "count": 1},
                {"id": "right_reader_led", "type": "usb_general", "usb_node": 0, "index": 2, "count": 1},
                {"id": "camera_led_circle", "type": "usb_general", "usb_node": 0, "index": 15, "count": 1},
                {"id": "camera_led_red", "type": "usb_general", "usb_node": 0, "index": 14, "count": 1}
            ]
        }
    }"#;

    /// And those of CHUNITHM NEW.
    pub const CHUSAN: &str = r#"{
        "input": {
            "system": [
                {"id": "test", "type": "usb_switch", "usb_player": -1, "index": 0},
                {"id": "service", "type": "usb_switch", "usb_player": 0, "index": 6}
            ],
            "players": [[
                {"id": "photo_sensor_6", "type": "usb_switch", "usb_player": 0, "index": 13},
                {"id": "photo_sensor_5", "type": "usb_switch", "usb_player": 1, "index": 13},
                {"id": "photo_sensor_4", "type": "usb_switch", "usb_player": 0, "index": 12},
                {"id": "photo_sensor_3", "type": "usb_switch", "usb_player": 1, "index": 12},
                {"id": "photo_sensor_2", "type": "usb_switch", "usb_player": 0, "index": 11},
                {"id": "photo_sensor_1", "type": "usb_switch", "usb_player": 1, "index": 11}
            ]]
        },
        "output": {
            "system": [
                {"id": "coin_block", "type": "usb_general", "usb_node": 0, "index": 7, "count": 1}
            ]
        }
    }"#;

    /// And those of O.N.G.E.K.I., which name each switch and each output by where it is.
    pub const MU3: &str = r#"{
        "input": {
            "system": [
                {"id": "switch_system_00", "type": "usb_switch", "usb_player": -1, "index": 0},
                {"id": "switch_system_01", "type": "usb_switch", "usb_player": -1, "index": 1}
            ],
            "players": [[
                {"id": "switch_player_0_00", "type": "usb_switch", "usb_player": 0, "index": 0}, {"id": "switch_player_0_01", "type": "usb_switch", "usb_player": 0, "index": 1}, {"id": "switch_player_0_02", "type": "usb_switch", "usb_player": 0, "index": 2}, {"id": "switch_player_0_03", "type": "usb_switch", "usb_player": 0, "index": 3},
                {"id": "switch_player_0_04", "type": "usb_switch", "usb_player": 0, "index": 4}, {"id": "switch_player_0_05", "type": "usb_switch", "usb_player": 0, "index": 5}, {"id": "switch_player_0_06", "type": "usb_switch", "usb_player": 0, "index": 6}, {"id": "switch_player_0_07", "type": "usb_switch", "usb_player": 0, "index": 7},
                {"id": "switch_player_0_08", "type": "usb_switch", "usb_player": 0, "index": 8}, {"id": "switch_player_0_09", "type": "usb_switch", "usb_player": 0, "index": 9}, {"id": "switch_player_0_10", "type": "usb_switch", "usb_player": 0, "index": 10}, {"id": "switch_player_0_11", "type": "usb_switch", "usb_player": 0, "index": 11},
                {"id": "switch_player_0_12", "type": "usb_switch", "usb_player": 0, "index": 12}, {"id": "switch_player_0_13", "type": "usb_switch", "usb_player": 0, "index": 13}, {"id": "switch_player_0_14", "type": "usb_switch", "usb_player": 0, "index": 14}, {"id": "switch_player_0_15", "type": "usb_switch", "usb_player": 0, "index": 15},
                {"id": "switch_player_1_00", "type": "usb_switch", "usb_player": 1, "index": 0}, {"id": "switch_player_1_01", "type": "usb_switch", "usb_player": 1, "index": 1}, {"id": "switch_player_1_02", "type": "usb_switch", "usb_player": 1, "index": 2}, {"id": "switch_player_1_03", "type": "usb_switch", "usb_player": 1, "index": 3},
                {"id": "switch_player_1_04", "type": "usb_switch", "usb_player": 1, "index": 4}, {"id": "switch_player_1_05", "type": "usb_switch", "usb_player": 1, "index": 5}, {"id": "switch_player_1_06", "type": "usb_switch", "usb_player": 1, "index": 6}, {"id": "switch_player_1_07", "type": "usb_switch", "usb_player": 1, "index": 7},
                {"id": "switch_player_1_08", "type": "usb_switch", "usb_player": 1, "index": 8}, {"id": "switch_player_1_09", "type": "usb_switch", "usb_player": 1, "index": 9}, {"id": "switch_player_1_10", "type": "usb_switch", "usb_player": 1, "index": 10}, {"id": "switch_player_1_11", "type": "usb_switch", "usb_player": 1, "index": 11},
                {"id": "switch_player_1_12", "type": "usb_switch", "usb_player": 1, "index": 12}, {"id": "switch_player_1_13", "type": "usb_switch", "usb_player": 1, "index": 13}, {"id": "switch_player_1_14", "type": "usb_switch", "usb_player": 1, "index": 14}, {"id": "switch_player_1_15", "type": "usb_switch", "usb_player": 1, "index": 15},
                {"id": "analog_00", "type": "usb_analog", "index": 0},
                {"id": "rotary_00", "type": "usb_rotary", "index": 0}
            ]]
        },
        "output": {
            "system": [
                {"id": "switch_00_15", "type": "usb_general", "usb_node": 0, "index": 0, "count": 16},
                {"id": "switch_20_23", "type": "usb_general", "usb_node": 0, "index": 20, "count": 4}
            ]
        }
    }"#;
}

#[cfg(test)]
mod tests {
    use sins_plugin::control::{ControlKind, Level};
    use sins_plugin::sins::Display;
    use sins_sega::games::{Chuni, ChuniSlider, Mai2, Mu3};
    use sins_sega::Io4;

    use super::*;
    use crate::host::test::TestBus;

    fn words(report: &[u8], at: usize) -> [u16; 2] {
        [0, 2].map(|i| u16::from_le_bytes([report[at + i], report[at + i + 1]]))
    }

    /// How the IO board of the game is wired: as its files say, or as its plugin says without.
    fn wiring<G: Game>() -> Wiring {
        let files = G::WIRING.unwrap_or(match G::FAMILY {
            "mai2" => files::MAI2,
            "mu3" => files::MU3,
            _ => files::CHUSAN,
        });
        Wiring::of(&serde_json::from_str(files).unwrap())
    }

    fn setup<G: Plugin + Game>() -> (TestBus, crate::frame::Io4Board, Handles) {
        let t = TestBus::new("");
        let ch = crate::emulate::test::init_io4_for_test(&t);
        let board = crate::frame::Io4Board::new(ch);
        if G::SLIDER {
            crate::emulate::test::init_slider_for_test(&t);
        }
        let (_, ctx) = t.plugin_with(G::NAME, G::PROVIDES, &["io4", "slider"]);
        let game = on_io4::<G>(ctx, ctx.service_as().unwrap(), &wiring::<G>()).unwrap();
        if G::SLIDER {
            on_slider::<G>(ctx, ctx.service_as().unwrap()).unwrap();
        }
        (t, board, game)
    }

    #[test]
    fn a_game_made_with_unity_is_started_to_show_as_display_says() {
        let cabinet =
            Display { windowed: true, framed: false, size: None, monitor: 0, dpi_aware: true };
        assert_eq!(
            super::unity_args(&cabinet, (1080, 1920)),
            "-screen-fullscreen 0 -popupwindow -screen-width 1080 -screen-height 1920"
        );
        let own = Display { framed: true, size: Some((540, 960)), monitor: 1, ..cabinet };
        assert_eq!(
            super::unity_args(&own, (1080, 1920)),
            "-screen-fullscreen 0 -screen-width 540 -screen-height 960 -monitor 2"
        );
        let whole = Display { windowed: false, ..cabinet };
        assert!(super::unity_args(&whole, (2160, 1920)).starts_with("-screen-fullscreen 1 "));
        // What a plugin says of it is read as it was said.
        for display in [cabinet, own, whole] {
            assert_eq!(Display::of_lines(&display.lines()), Some(display));
        }
        assert_eq!(Display::of_lines(""), None);
    }

    /// Which plugin of a game takes part is what `[sins.platform] game` says, or else which game
    /// is where `launch` looks. Its ID is another matter: what is written counts, or else what
    /// that plugin tells. All of it follows the config while sins runs.
    #[test]
    fn the_plugin_of_the_game_takes_part_and_what_is_written_counts_first() {
        use std::time::{Duration, Instant};

        let dir = std::env::temp_dir().join(format!("sins_games_part_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let game = dir.join("game");
        std::fs::create_dir_all(dir.join("plugins")).unwrap();
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("chusanapp.exe"), b"").unwrap();
        std::fs::write(game.join("amdaemon.exe"), b"").unwrap();
        std::fs::write(game.join("config_common.json"), files::CHUSAN).unwrap();
        std::fs::write(
            game.join("project.conf"),
            "[Version]\nVerMajor = 2\nVerMinor = 55\nVerRelease = 0\n[Project]\nGameID = SDGS\n",
        )
        .unwrap();
        let config = dir.join("sins.toml");
        // The game is not in the folder of sins here, so `launch` is told where it is.
        let base = format!(
            "[http]\nlisten = '127.0.0.1:0'\n[launch]\ngame = '{}'\n",
            game.join("ChusanApp.exe").display()
        );
        std::fs::write(&config, &base).unwrap();
        let bus: &'static bus::Bus = Box::leak(Box::default());
        let core = crate::Core {
            config: config.clone(),
            plugins: dir.join("plugins"),
            // Nothing is to start.
            describe: true,
            ..Default::default()
        };
        let host = crate::Host::new(bus, core);
        host.start();
        let context = host.context();
        let state = |service: &str, name: &str| {
            let states = bus.service(service).map(|service| service.states()).unwrap_or_default();
            let (_, state) = states.into_iter().find(|(state, _)| state == name)?;
            Some(String::from_utf8_lossy(&state.value_bytes()?).into_owned())
        };
        let sins = |name: &str| state("sins", name).unwrap_or_default();
        let part = |family: &str| bus.service(family).is_some();
        // What is to be once the config is as `text`, of what `sins` says and who takes part.
        let wait = |text: &str, wanted: &[&str], who: &str| {
            std::fs::write(&config, text).unwrap();
            let deadline = Instant::now() + Duration::from_secs(20);
            loop {
                context.instances.quiesce(context);
                let now = ["game", "game_id", "platform_id", "game_version"].map(sins);
                let parts: Vec<&str> =
                    ["mai2", "mu3", "chusan", "chuni"].into_iter().filter(|f| part(f)).collect();
                if now == wanted && parts == [who] {
                    return;
                }
                assert!(Instant::now() < deadline, "{now:?} {parts:?}, not {wanted:?} {who}");
                std::thread::sleep(Duration::from_millis(20));
            }
        };

        // Nothing is written: the game that is there, as its files say it.
        wait(&base, &["chusan", "SDGS", "ACA2", "2.55.00"], "chusan");
        assert_eq!(state("launch", "game").as_deref(), Some("ChusanApp.exe"));
        let files = state("amdaemon", "files").unwrap_or_default();
        assert!(files.contains("config_sp.json"), "{files}");

        // Its controls are services of their own, each there while the device that they are on
        // is: with the IO4 left to a real board, the game is the plugin's own as before, and so
        // are the controls on the slider.
        let until = |text: &str, wanted: [bool; 3]| {
            std::fs::write(&config, text).unwrap();
            let deadline = Instant::now() + Duration::from_secs(20);
            loop {
                context.instances.quiesce(context);
                let now = ["chusan", "chuni/io", "chuni/slider"]
                    .map(|service| bus.service(service).is_some());
                if now == wanted {
                    return;
                }
                assert!(Instant::now() < deadline, "{now:?}, not {wanted:?}");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        until(&base, [true, true, true]);
        // The controls of its cabinet have the name of the first CHUNITHM, and the game has not:
        // that it is there says which game this is. What is of this game alone has its name.
        assert!(bus.service("chuni").is_none());
        let leds = bus.service("chusan/led").expect("the lights of CHUNITHM NEW");
        let (_, right) = leds.states().into_iter().find(|(name, _)| name == "led.right").unwrap();
        assert_eq!(right.ref_target(), Some(("led15093".into(), "1.lights".into())));
        until(&format!("{base}[emulate.io4]\nenable = false\n"), [true, false, true]);
        until(&base, [true, true, true]);

        // Where its controls are on that board is what its files for amdaemon say, and as they
        // are then, also when they say another way later.
        let leads = |name: &str| {
            let io = bus.service("chuni/io")?;
            let (_, state) = io.states().into_iter().find(|(state, _)| state == name)?;
            state.ref_target().map(|(_, member)| member)
        };
        assert_eq!(leads("ir1").as_deref(), Some("switch.0.13"));
        assert_eq!(leads("ir6").as_deref(), Some("switch.1.11"));
        let moved = files::CHUSAN.replace(
            r#""photo_sensor_6", "type": "usb_switch", "usb_player": 0, "index": 13"#,
            r#""photo_sensor_6", "type": "usb_switch", "usb_player": 0, "index": 10"#,
        );
        assert_ne!(moved, files::CHUSAN);
        std::fs::write(game.join("config_common.json"), moved).unwrap();
        // The files are read again when what they are read for changes, as a DIP switch does.
        let again = |wanted: Option<&str>, name: &str| {
            let deadline = Instant::now() + Duration::from_secs(30);
            for turn in 0.. {
                let delivery = ["client", "server"][turn % 2];
                let other = format!("{base}[amdaemon]\ndelivery = '{delivery}'\n");
                std::fs::write(&config, other).unwrap();
                // The config is taken once it has been left alone for a moment.
                let taken = Instant::now() + Duration::from_secs(3);
                while leads(name).as_deref() != wanted && Instant::now() < taken {
                    context.instances.quiesce(context);
                    std::thread::sleep(Duration::from_millis(20));
                }
                if leads(name).as_deref() == wanted {
                    break;
                }
                assert!(Instant::now() < deadline, "{name} leads to {:?}", leads(name));
            }
        };
        again(Some("switch.0.10"), "ir1");
        // Of a button that the files have no place for, there is none.
        std::fs::write(game.join("config_common.json"), r#"{"input": {"players": [[]]}}"#).unwrap();
        again(None, "ir1");
        assert!(bus.service("chuni/io").is_some() && leads("ir2").is_none());
        std::fs::write(game.join("config_common.json"), files::CHUSAN).unwrap();
        again(Some("switch.0.13"), "ir1");
        std::fs::write(&config, &base).unwrap();

        // An ID that is written counts, and the plugin stays the one of the game that is there.
        let with_id = format!("{base}[sins.platform]\ngame_id = 'SDHD'\n");
        wait(&with_id, &["chusan", "SDHD", "ACA2", "2.55.00"], "chusan");
        assert_eq!(sins("proposed.game_id"), "SDGS");

        // A family that is written counts, whatever game is there: its plugin goes by what it
        // has, and the files of another game are none of its own.
        let with_game = format!("{base}[sins.platform]\ngame = 'mai2'\n");
        wait(&with_game, &["mai2", "SDEZ", "ACA1", ""], "mai2");
        assert_eq!(state("launch", "game").as_deref(), Some("Sinmai.exe"));
        let files = state("amdaemon", "files").unwrap_or_default();
        assert!(!files.contains("config_sp.json"), "{files}");
        // An ID that the plugin does not know is none that it refuses.
        let both = format!("{base}[sins.platform]\ngame = 'mai2'\ngame_id = 'SDXX'\n");
        wait(&both, &["mai2", "SDXX", "ACA1", ""], "mai2");

        // With nothing written again, it is the game that is there again.
        wait(&base, &["chusan", "SDGS", "ACA2", "2.55.00"], "chusan");
        host.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn game_tables_have_unique_names_and_places() {
        fn check<G: Game>() {
            let (specs, wiring) = (G::BUTTONS, wiring::<G>());
            let at = |spec: &ButtonSpec| wiring.input(Some(spec.player), spec.id);
            for (i, a) in specs.iter().enumerate() {
                // All of them are where the files of the game say.
                assert!(at(a).and_then(Input::member).is_some(), "{}: {}", G::FAMILY, a.name);
                for b in &specs[..i] {
                    assert_ne!(a.name, b.name, "{}: duplicate name", G::FAMILY);
                    assert_ne!(at(a), at(b), "{}: {} and {}", G::FAMILY, a.name, b.name);
                }
            }
        }
        check::<Mai2Game>();
        check::<Mu3Game>();
        check::<ChusanGame>();
        check::<ChuniGame>();
    }

    /// The files of a game for amdaemon say where on the IO board each thing is that the game
    /// has a name for.
    #[test]
    fn the_files_for_amdaemon_say_how_the_io_board_is_wired() {
        let wiring = Wiring::of(&serde_json::from_str(files::MAI2).unwrap());
        let member = |player, id| wiring.input(player, id).and_then(Input::member);
        assert_eq!(member(Some(0), "button_04").as_deref(), Some("switch.0.15"));
        assert_eq!(member(Some(1), "select").as_deref(), Some("switch.1.4"));
        // The switches of the board itself, and those of the players that are of the cabinet.
        assert_eq!(member(None, "test").as_deref(), Some("switch.0.9"));
        assert_eq!(member(None, "service").as_deref(), Some("switch.0.6"));
        assert_eq!(member(Some(0), "test"), None);
        assert_eq!(member(Some(2), "button_01"), None);
        assert_eq!(
            (wiring.output(("coin_block", 0)), wiring.output(("camera_led_circle", 0))),
            (Some(6), Some(15))
        );
        assert_eq!((wiring.output(("none", 0)), wiring.output(("coin_block", 1))), (None, None));
        // A name that is for several outputs: each of them counts on from the first.
        let several = Wiring::of(&serde_json::from_str(files::MU3).unwrap());
        let output = |id, nth| several.output((id, nth));
        assert_eq!((output("switch_00_15", 0), output("switch_00_15", 15)), (Some(0), Some(15)));
        assert_eq!((output("switch_20_23", 1), output("switch_20_23", 3)), (Some(21), Some(23)));
        assert_eq!((output("switch_00_15", 16), output("switch_20_23", 4)), (None, None));
        // The lowest bit of the first byte is the first output.
        assert!(is_on(&[0x40, 0], 6) && !is_on(&[0x40, 0], 7) && is_on(&[0, 0x80], 15));
        assert!(!is_on(&[0xFF], 8));
        assert_eq!(wiring.active_low(MAI2_BUTTONS), [0xF80D, 0xF80D]);

        // What is on another board, or of a kind that the board on USB has not, is none of it.
        let other = serde_json::json!({
            "input": {"players": [[
                {"id": "a", "type": "usb_switch", "usb_node": 1, "usb_player": 0, "index": 1},
                {"id": "b", "type": "jvs_switch", "jvs_player": 0, "index": 1},
                {"id": "c", "type": "usb_analog", "index": 3},
                {"id": "d", "type": "usb_switch", "usb_player": 0, "index": 40},
            ]]},
            "output": {"system": [{"id": "e", "type": "usb_pwm", "index": 1}]},
        });
        let wiring = Wiring::of(&other);
        let member = |id| wiring.input(Some(0), id).and_then(Input::member);
        assert_eq!([member("a"), member("b"), member("d")], [None, None, None]);
        assert_eq!(member("c").as_deref(), Some("adc.3"));
        assert_eq!(wiring.output(("e", 0)), None);
        assert_eq!(Wiring::of(&serde_json::json!({})), Wiring::default());
    }

    #[test]
    fn a_game_declares_each_of_its_services_once() {
        fn check<G: Plugin + Game>() {
            let (controls, lights) = (format!("{}/io", G::CONTROLS), format!("{}/led", G::FAMILY));
            for service in [G::FAMILY, &controls, &lights, "cabinet/io"] {
                let of_it = |s: &&&str| crate::instances::offers(s, service);
                let count = G::PROVIDES.iter().filter(of_it).count();
                assert_eq!(count, 1, "{service} in {:?}", G::PROVIDES);
            }
        }
        check::<Mai2Game>();
        check::<Mu3Game>();
        check::<ChusanGame>();
        check::<ChuniGame>();
    }

    #[test]
    fn what_the_dashboard_shows_is_there() {
        fn check<G: Plugin + Game>() {
            let (t, _board, _g) = setup::<G>();
            let (_, viewer) = t.plugin("viewer");
            let graph = viewer.graph();
            let (_, panel) =
                G::panel().split_once(' ').map(|(a, b)| (a.to_string(), b.to_string())).unwrap();
            let panel: serde_json::Value = serde_json::from_str(&panel).unwrap();
            let mut controls = Vec::new();
            for shape in panel["shapes"].as_array().unwrap() {
                let shows = shape["shows"].as_array().into_iter().flatten().map(|s| &s["id"]);
                for id in shows.chain([&shape["control"]]).filter_map(|id| id.as_str()) {
                    assert!(graph.find(id).is_some(), "there is no {id}");
                }
                controls.extend(shape["control"].as_str().map(String::from));
            }
            // All of the game's own, once.
            for spec in G::BUTTONS {
                let name = format!("{}.{}", G::CONTROLS, spec.name);
                assert_eq!(controls.iter().filter(|c| **c == name).count(), 1, "{name}");
            }
        }
        check::<Mai2Game>();
        check::<Mu3Game>();
        check::<ChusanGame>();
        check::<ChuniGame>();
    }

    #[test]
    fn game_controls_describe_player_inputs_and_hide_internal_refs() {
        let (t, _board, _g) = setup::<ChusanGame>();
        let (_, viewer) = t.plugin("viewer");
        let graph = viewer.graph();
        assert_eq!(graph.find("chuni.ir1").unwrap().control().unwrap().level, Level::Normal);
        assert_eq!(
            graph.find("chuni.ir1").unwrap().control().unwrap().pick_group_text("zh").unwrap().name,
            "红外感应"
        );
        assert_eq!(
            graph.find("chuni.slider.1.up").unwrap().control().unwrap().kind,
            ControlKind::Pressure
        );
        assert_eq!(graph.find("cabinet.coin").unwrap().kind, sins_plugin::graph::MemberKind::State);
        assert_eq!(
            graph.find("cabinet.coin").unwrap().control().unwrap().kind,
            ControlKind::Button
        );
        assert!(graph.find("chuni.buttons").is_none());
        assert!(graph.find("chuni.slider.touch").unwrap().control().is_none());
    }

    #[test]
    fn mai2_controls_map_active_low_ring_buttons() {
        let (t, board, _g) = setup::<Mai2Game>();
        let (_, user) = t.plugin_with("pad", &[], &["mai2/io"]);
        let mai2 = user.service_as::<Mai2>().unwrap();
        assert_eq!(words(&board.poll().unwrap(), 29), [0xF80D, 0xF80D]);

        let b1 = mai2.p1_button(1).unwrap();
        b1.set(true);
        assert_eq!(words(&board.poll().unwrap(), 29)[0], 0xF809);
        b1.set(false);
        assert_eq!(words(&board.poll().unwrap(), 29)[0], 0xF80D);
    }

    /// The game sets outputs of its IO board, and the cabinet says which lamp each is.
    #[test]
    fn the_lamps_of_maimai_are_what_the_game_sets_on_its_io_board() {
        let (t, board, _g) = setup::<Mai2Game>();
        let (_, user) = t.plugin_with("lights", &[], &["mai2/io"]);
        let mai2 = user.service_as::<Mai2>().unwrap();
        let (told, seen) = std::sync::mpsc::channel();
        let (cam, billboard) = (told.clone(), told);
        let _cam = mai2.on_cam(move |lit| _ = cam.send(vec![lit])).unwrap();
        let _billboard = mai2
            .on_billboard(move |lights| _ = billboard.send(lights.as_flattened().to_vec()))
            .unwrap();
        let next = || seen.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        // The code reader of 2P and the ring of the camera, which the game has other outputs of
        // the board for: each is a lamp of its own, and they are bits for a legacy IO DLL.
        assert_eq!(board.write_report(&[0x10, 0x04, 0x04, 0x80]), 0);
        assert_eq!((next(), next()), (vec![0b0010], vec![0b0110]));
        let lamp =
            |name: &str| mai2.interface.state(name).unwrap().value(|v| v.map(<[u8]>::to_vec));
        assert_eq!(Mai2::CAM_LAMPS.map(lamp), [0, 1, 1, 0].map(|on| Some(vec![on])));
        let (_, viewer) = t.plugin("viewer");
        let about = viewer.graph().find("mai2.led.camera.ring").unwrap().control().unwrap();
        assert!(about.kind.is_output() && about.kind == ControlKind::Lamp);
        assert_eq!(about.pick_text("zh").unwrap().name, "摄像头环形灯");
        let about = viewer.graph().find("mai2.led.billboard").unwrap().control().unwrap();
        assert_eq!(about.kind, ControlKind::Colors);
        // The red, green and blue of both lights above the players, each of 1P first.
        assert_eq!(board.write_report(&[0x10, 0x41, 0, 0, 1, 2, 3, 4, 5, 6]), 0);
        assert_eq!(next(), [1, 3, 5, 2, 4, 6]);
    }

    #[test]
    fn the_lights_of_the_buttons_of_ongeki_are_what_the_game_sets_on_its_io_board() {
        let (t, board, _g) = setup::<Mu3Game>();
        let (_, user) = t.plugin_with("lights", &[], &["mu3/io"]);
        let mu3 = user.service_as::<Mu3>().unwrap();
        let (told, seen) = std::sync::mpsc::channel();
        let _lights = mu3.on_button_lights(move |lights| _ = told.send(lights.to_vec())).unwrap();
        // The red of the first left button and the green of the second, then the blue of the
        // last right one: the game has them in an order of its own.
        assert_eq!(board.write_report(&[0x10, 0x04, 0b1010_0000, 0, 0b0100_0000]), 0);
        let lights = seen.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        let on = [255, 0];
        assert_eq!(lights[0], [on[0], on[1], on[1]]);
        assert_eq!(lights[1], [on[1], on[0], on[1]]);
        assert_eq!(lights[2..5], [[0; 3]; 3]);
        assert_eq!(lights[5], [on[1], on[1], on[0]]);
    }

    /// What the game holds on while it takes coins is an output of the board that its files have
    /// a name for, and not the same one in every game: the cabinet holds the coins back while it
    /// is off.
    #[test]
    fn the_cabinet_tells_whether_the_game_takes_coins() {
        fn check<G: Plugin + Game>(set: [u8; 3]) {
            let (t, board, _g) = setup::<G>();
            let (_, user) = t.plugin_with("lock", &[], &["cabinet/io"]);
            let cabinet = user.service_as::<sins_sega::games::Cabinet>().unwrap();
            let (told, seen) = std::sync::mpsc::channel();
            let _block = cabinet.on_coin_block(move |blocked| _ = told.send(blocked)).unwrap();
            let next = || seen.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
            let [a, b, c] = set;
            assert_eq!(board.write_report(&[0x10, 0x04, a, b, c]), 0);
            assert!(!next(), "{}", G::NAME);
            assert_eq!(board.write_report(&[0x10, 0x04, !a, !b, !c]), 0);
            assert!(next(), "{}", G::NAME);
            let (_, viewer) = t.plugin("viewer");
            let about = viewer.graph().find("cabinet.coin.block").unwrap().control().unwrap();
            assert_eq!((about.kind, about.group.as_str()), (ControlKind::Lamp, "cabinet"));
        }
        check::<Mai2Game>([0x40, 0, 0]);
        check::<ChusanGame>([0x80, 0, 0]);
        // The files of O.N.G.E.K.I. name it together with three more.
        check::<Mu3Game>([0, 0, 0x20]);
    }

    /// What every cabinet has is there by one name, whatever the game.
    #[test]
    fn every_cabinet_has_its_switches_and_coins_by_one_name() {
        fn check<G: Plugin + Game>() {
            let (t, board, _g) = setup::<G>();
            let (_, user) = t.plugin_with("panel", &[], &["cabinet/io"]);
            let cabinet = user.service_as::<sins_sega::games::Cabinet>().unwrap();
            let test = cabinet.test("panel").unwrap();
            let before = board.poll().unwrap();
            test.set(true);
            assert_ne!(board.poll().unwrap(), before, "{}", G::NAME);
            let (_, viewer) = t.plugin("viewer");
            let graph = viewer.graph();
            for name in ["test", "service", "coin", "coin.add"] {
                assert!(graph.find(&format!("cabinet.{name}")).is_some(), "{name}");
                assert!(graph.find(&format!("{}.{name}", G::CONTROLS)).is_none(), "{name}");
            }
        }
        check::<Mai2Game>();
        check::<Mu3Game>();
        check::<ChusanGame>();
        check::<ChuniGame>();
    }

    #[test]
    fn mu3_lever_roundtrips_bidirectionally_and_preserves_priority() {
        for pos in [i16::MIN, -12345, -1, 0, 100, 12345, i16::MAX] {
            assert_eq!(adc_to_lever(lever_to_adc(pos)), pos);
        }
        let (t, board, _g) = setup::<Mu3Game>();
        // Default center value (0x7FFF) from mu3 plugin.
        assert_eq!(words(&board.poll().unwrap(), 1)[0], 0x7FFF);

        let (_, raw_plug) = t.plugin_with("raw_plug", &[], &["io4"]);
        let (_, xbox_plug) = t.plugin_with("xbox_plug", &[], &["mu3/io"]);
        let raw_adc0 = raw_plug.service_as::<Io4>().unwrap().adc(0).unwrap();
        let lever = xbox_plug.service_as::<Mu3>().unwrap().lever().unwrap();

        raw_adc0.set(0x1111);
        assert_eq!(words(&board.poll().unwrap(), 1)[0], 0x1111);

        lever.set(i16::MIN);
        assert_eq!(words(&board.poll().unwrap(), 1)[0], 0xFFFF);
        assert_eq!(lever.0.value(|d| i16::from_le_bytes(d.unwrap().try_into().unwrap())), i16::MIN);

        lever.set(100);
        assert_eq!(words(&board.poll().unwrap(), 1)[0], 0x7FFF - 100);
        assert_eq!(lever.0.value(|d| i16::from_le_bytes(d.unwrap().try_into().unwrap())), 100);

        lever.release();
        assert_eq!(words(&board.poll().unwrap(), 1)[0], 0x1111);
        raw_adc0.release();
        assert_eq!(words(&board.poll().unwrap(), 1)[0], 0x7FFF);
    }

    #[test]
    fn chusan_and_chuni_ir_beams_are_active_low() {
        let (t, board, _g) = setup::<ChusanGame>();
        let (_, user) = t.plugin_with("slider", &[], &["chuni/io"]);
        let chuni = user.service_as::<Chuni>().unwrap();
        assert_eq!(words(&board.poll().unwrap(), 29), [0x3800, 0x3800]);
        let _ir1 = chuni.ir(1).unwrap();
        let _ir2 = chuni.ir(2).unwrap();
        _ir1.set(true);
        _ir2.set(true);
        assert_eq!(words(&board.poll().unwrap(), 29), [0x1800, 0x1800]);

        let (t2, board2, _g2) = setup::<ChuniGame>();
        let (_, user2) = t2.plugin_with("slider", &[], &["chuni/io"]);
        let chuni_old = user2.service_as::<Chuni>().unwrap();
        let _ir1_old = chuni_old.ir(1).unwrap();
        _ir1_old.set(true);
        assert_eq!(words(&board2.poll().unwrap(), 29), [0x1800, 0x3800]);
    }

    #[test]
    fn the_slider_of_the_cabinet_is_that_of_the_device_with_its_cells_and_its_lights() {
        use crate::frame::slider::{frames, request, Slider as Frame};
        use sins_plugin::device::RawDevice;

        let t = TestBus::new("");
        crate::emulate::test::init_io4_for_test(&t);
        let slider = Frame::new(crate::emulate::test::init_slider_for_test(&t));
        let (_, ctx) = t.plugin_with("game.chusan", &["chuni/*"], &["slider"]);
        on_slider::<ChusanGame>(ctx, ctx.service_as().unwrap()).unwrap();

        let (_, user) = t.plugin_with("user", &[], &["chuni/slider"]);
        let chusan = user.service_as::<ChuniSlider>().unwrap();
        let mut cells = [0u8; sins_sega::SLIDER_CELLS];
        cells[5] = 200;
        let _touch = chusan.touch().unwrap();
        _touch.set(&cells);
        let _s1 = [chusan.up(1).unwrap(), chusan.down(1).unwrap()];
        _s1.iter().for_each(|cell| {
            cell.set(&[128]);
        });
        slider.process(&request(0x03, &[]));
        let mut out = [0u8; 64];
        let n = slider.on_read(&mut out).unwrap();
        cells[30..32].fill(128);
        assert_eq!(frames(&out[..n])[0].1, cells);

        // What the game shows on it is there by the name of the cabinet.
        let (told, seen) = std::sync::mpsc::channel();
        let _lights = chusan.on_lights(move |leds| _ = told.send(leds.to_vec())).unwrap();
        let mut colors = vec![0x28];
        colors.extend((0..96).map(|i| i as u8));
        slider.process(&request(0x02, &colors));
        let leds = seen.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert_eq!((leds.len(), leds[0], leds[31]), (32, [0, 1, 2], [93, 94, 95]));
    }

    #[test]
    fn buttons_read_at_once_are_written_one_by_one_in_the_order_of_the_game() {
        let names = |specs: &[ButtonSpec]| specs.iter().map(|s| s.name).collect::<Vec<_>>();
        assert_eq!(names(MAI2_BUTTONS), Mai2::BUTTONS);
        assert_eq!(names(MU3_BUTTONS), sins_sega::Mu3::BUTTONS);

        let (t, board, _g) = setup::<Mai2Game>();
        let (_, user) = t.plugin_with("pad", &[], &["mai2/io"]);
        let mai2 = user.service_as::<Mai2>().unwrap();
        let mut buttons = mai2.buttons("dll").unwrap();
        buttons.set((1 << 0) | (1 << 7) | (1 << 17));
        assert_eq!(words(&board.poll().unwrap(), 29), [0xF80D ^ 0x0804, 0xF80D ^ 0x0010]);
        // Each is a source of the button it is, and so can be told apart from the others.
        let pressed = |name: &str| mai2.button(name).unwrap().0.value(|d| d == Some(&[1][..]));
        assert!(pressed("p1_button1") && pressed("p1_button8") && pressed("p2_select"));
        assert!(!pressed("p1_button2"));
        buttons.set(1 << 1);
        assert_eq!(words(&board.poll().unwrap(), 29), [0xF80D ^ 0x0008, 0xF80D]);
        buttons.release();
        assert_eq!(words(&board.poll().unwrap(), 29), [0xF80D, 0xF80D]);

        let (t2, board2, _g2) = setup::<ChusanGame>();
        let (_, user2) = t2.plugin_with("slider", &[], &["chuni/io"]);
        let chusan = user2.service_as::<Chuni>().unwrap();
        let mut irs = chusan.irs("").unwrap();
        irs.set(0x0011); // ir1 + ir5
        assert_eq!(words(&board2.poll().unwrap(), 29), [0x3800 ^ 0x2800, 0x3800]);
    }
}
