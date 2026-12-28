//! Typed wrappers for the controls of the built-in game plugins.
//!
//! The plugin of a game has a service of the game itself (`mai2`, `mu3`, `chusan`, `chuni`), which
//! is there while the game is, and the controls of its cabinet in services of their own: those on
//! its IO board (`mai2/io`, `mu3/io`, `chuni/io`) and those on its slider (`chuni/slider`), each
//! there while the plugin has the device for it. Their states are mapped directly onto the
//! channels of that device under the calling plugin's own priority, and are known under the name
//! of the cabinet whichever device it is: `mai2.test`, `chuni.slider.1.up`. Both CHUNITHMs have
//! one cabinet, and so one name for its controls.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

use srs_plugin::{Import, Interface, Result, State, Subscription};

use crate::devices::Button;

/// What every cabinet has, whatever its game (`Service("cabinet/io")`): the switches of the
/// operator and the coins. The plugin of the game has them there, on the board that its cabinet
/// has them on, so what is for any cabinet goes by these names and is written once.
#[derive(Clone, Copy)]
pub struct Cabinet {
    pub interface: Interface,
}

impl Import for Cabinet {
    const INTERFACE: &'static str = "cabinet/io";
    fn new(interface: Interface) -> Result<Self> {
        Ok(Self { interface })
    }
}

impl Cabinet {
    /// The TEST switch (`test`), under `label` (see `Interface::state_as`).
    pub fn test(&self, label: &str) -> Result<Button> {
        self.interface.state_as("test", label).map(Button)
    }

    /// The SERVICE switch (`service`), under `label`.
    pub fn service(&self, label: &str) -> Result<Button> {
        self.interface.state_as("service", label).map(Button)
    }

    /// The switch that a coin closes (`coin`), under `label`: a coin goes in when it closes.
    pub fn coin(&self, label: &str) -> Result<Button> {
        self.interface.state_as("coin", label).map(Button)
    }

    /// For who counts coins itself (`coin.add`), under `label`: the chute and how many, as
    /// `Io4::insert_coin` sets it.
    pub fn coins(&self, label: &str) -> Result<State> {
        self.interface.state_as("coin.add", label)
    }

    /// The game takes coins or no longer does (`coin.block`): true while it takes none, which is
    /// when a cabinet holds them back. An error on a cabinet whose game has no such output.
    pub fn on_coin_block(&self, f: impl Fn(bool) + Send + Sync + 'static) -> Result<Subscription> {
        self.interface.state("coin.block")?.subscribe(false, move |u| {
            if let Some(&[blocked, ..]) = u.data {
                f(blocked != 0);
            }
        })
    }
}

/// Several buttons of a cabinet that a source reads at once, such as those a legacy DLL reports
/// as bits. Each is written as the button it is, so that each has its own sources on the bus.
#[must_use]
pub struct Buttons {
    buttons: Vec<Button>,
    last: Option<u32>,
}

impl Buttons {
    fn open(interface: &Interface, names: &[&str], label: &str) -> Result<Self> {
        let buttons = names
            .iter()
            .map(|name| interface.state_as(name, label).map(Button))
            .collect::<Result<_>>()?;
        Ok(Self { buttons, last: None })
    }

    /// Bit `i` of `mask` is button `i`. Only those that changed since the last call are written.
    pub fn set(&mut self, mask: u32) {
        let changed = self.last.map_or(u32::MAX, |last| last ^ mask);
        for (i, button) in self.buttons.iter().enumerate() {
            if changed & (1 << i) != 0 {
                button.set(mask & (1 << i) != 0);
            }
        }
        self.last = Some(mask);
    }

    /// Withdraws all of them.
    pub fn release(&mut self) {
        for button in &self.buttons {
            button.release();
        }
        self.last = None;
    }
}

/// maimai DX (`SDEZ`, `SDGA`, `SDGB`) cabinet controls (`Service("mai2/io")`).
#[derive(Clone, Copy)]
pub struct Mai2 {
    pub interface: Interface,
}

impl Import for Mai2 {
    const INTERFACE: &'static str = "mai2/io";
    fn new(interface: Interface) -> Result<Self> {
        Ok(Self { interface })
    }
}

impl Mai2 {
    /// Player 1, then player 2: the eight buttons around the screen, then select.
    pub const BUTTONS: [&'static str; 18] = [
        "p1_button1",
        "p1_button2",
        "p1_button3",
        "p1_button4",
        "p1_button5",
        "p1_button6",
        "p1_button7",
        "p1_button8",
        "p1_select",
        "p2_button1",
        "p2_button2",
        "p2_button3",
        "p2_button4",
        "p2_button5",
        "p2_button6",
        "p2_button7",
        "p2_button8",
        "p2_select",
    ];

    /// Reads or writes a button control by member name.
    pub fn button(&self, name: &str) -> Result<Button> {
        self.interface.state(name).map(Button)
    }

    /// The buttons in the order of [`Self::BUTTONS`], under `label` (see `Interface::state_as`).
    pub fn buttons(&self, label: &str) -> Result<Buttons> {
        Buttons::open(&self.interface, &Self::BUTTONS, label)
    }

    pub fn p1_button(&self, index: u8) -> Result<Button> {
        self.button(&format!("p1_button{index}"))
    }

    pub fn p2_button(&self, index: u8) -> Result<Button> {
        self.button(&format!("p2_button{index}"))
    }

    pub fn p1_select(&self) -> Result<Button> {
        self.button("p1_select")
    }

    pub fn p2_select(&self) -> Result<Button> {
        self.button("p2_select")
    }

    /// The lamps at the code readers and the camera, a byte each, 1 while it is on: that of the
    /// code reader of 1P, that of 2P, the ring of the camera and its recording lamp.
    pub const CAM_LAMPS: [&'static str; 4] =
        ["led.reader.1p", "led.reader.2p", "led.camera.ring", "led.camera.rec"];

    /// One of the lamps at the camera and the code readers changes ([`Self::CAM_LAMPS`]): all of
    /// them as bits, bit 0 the first, as a legacy IO DLL takes them. One that the cabinet does
    /// not have stays off.
    pub fn on_cam(&self, f: impl Fn(u8) + Send + Sync + 'static) -> Result<Vec<Subscription>> {
        let (lit, f) = (Arc::new(AtomicU8::new(0)), Arc::new(f));
        let mut all = Vec::new();
        for (bit, name) in Self::CAM_LAMPS.into_iter().enumerate() {
            let Ok(lamp) = self.interface.state(name) else { continue };
            let (lit, f) = (lit.clone(), f.clone());
            all.push(lamp.subscribe(false, move |u| {
                let on = u.data.and_then(|data| data.first()).is_some_and(|&on| on != 0);
                let before = match on {
                    true => lit.fetch_or(1 << bit, Ordering::AcqRel),
                    false => lit.fetch_and(!(1 << bit), Ordering::AcqRel),
                };
                let now = if on { before | 1 << bit } else { before & !(1 << bit) };
                if now != before {
                    f(now);
                }
            })?);
        }
        Ok(all)
    }

    /// The lights above the players change (`led.billboard`): R, G and B of that above 1P, then
    /// of that above 2P.
    pub fn on_billboard(
        &self,
        f: impl Fn(&[[u8; 3]]) + Send + Sync + 'static,
    ) -> Result<Subscription> {
        self.interface.state("led.billboard")?.subscribe(false, move |u| {
            if let Some(data) = u.data {
                f(data.as_chunks().0);
            }
        })
    }
}

/// O.N.G.E.K.I. lever handle (`i16::MIN` left to `i16::MAX` right), mapped onto `io4.adc.0`.
#[must_use]
#[derive(Clone)]
pub struct Lever(pub State);

impl Lever {
    /// From `i16::MIN` (left) to `i16::MAX` (right).
    pub fn set(&self, position: i16) {
        self.0.set(&position.to_le_bytes());
    }

    /// Withdraws this plugin's lever input so lower-priority plugins or the mouse take over.
    pub fn release(&self) {
        self.0.release();
    }
}

/// O.N.G.E.K.I. (`SDDT`) cabinet controls (`Service("mu3/io")`).
#[derive(Clone, Copy)]
pub struct Mu3 {
    pub interface: Interface,
}

impl Import for Mu3 {
    const INTERFACE: &'static str = "mu3/io";
    fn new(interface: Interface) -> Result<Self> {
        Ok(Self { interface })
    }
}

impl Mu3 {
    pub const BUTTONS: [&'static str; 10] = [
        "left1",
        "left2",
        "left3",
        "right1",
        "right2",
        "right3",
        "left_side",
        "right_side",
        "left_menu",
        "right_menu",
    ];

    /// Reads or writes a button control by member name.
    pub fn button(&self, name: &str) -> Result<Button> {
        self.interface.state(name).map(Button)
    }

    /// The buttons in the order of [`Self::BUTTONS`], under `label` (see `Interface::state_as`).
    pub fn buttons(&self, label: &str) -> Result<Buttons> {
        Buttons::open(&self.interface, &Self::BUTTONS, label)
    }

    pub fn lever(&self) -> Result<Lever> {
        self.interface.state("lever").map(Lever)
    }

    /// The lights of the six buttons change (`led.buttons`): R, G and B of each, the three left
    /// ones first, 255 for a color that is on and 0 for one that is off.
    pub fn on_button_lights(
        &self,
        f: impl Fn(&[[u8; 3]]) + Send + Sync + 'static,
    ) -> Result<Subscription> {
        self.interface.state("led.buttons")?.subscribe(false, move |u| {
            if let Some(data) = u.data {
                f(data.as_chunks().0);
            }
        })
    }
}

/// The AIR sensors of both CHUNITHMs.
const IRS: [&str; 6] = ["ir1", "ir2", "ir3", "ir4", "ir5", "ir6"];

/// The slider of the CHUNITHM cabinet (`Service("chuni/slider")`): its cells as the cabinet has
/// them, in 16 columns of an upper and a lower one, and the lights that the game has on it.
#[derive(Clone, Copy)]
pub struct ChuniSlider {
    pub interface: Interface,
}

impl Import for ChuniSlider {
    const INTERFACE: &'static str = "chuni/slider";
    fn new(interface: Interface) -> Result<Self> {
        Ok(Self { interface })
    }
}

impl ChuniSlider {
    /// How many columns the cabinet has its cells in, of an upper and a lower one each.
    pub const COLUMNS: usize = 16;

    /// The cell of the slider ([`crate::Slider::cell`]) that is the upper (`lower` false) or the
    /// lower one of column `1..=16`, counted from the left as the player sees it: the board
    /// counts its cells from the right, the upper one of a column first.
    pub const fn cell(column: usize, lower: bool) -> usize {
        (Self::COLUMNS - column) * 2 + 1 + lower as usize
    }

    /// All of its cells (`slider.touch`), as [`crate::Slider::touch`].
    pub fn touch(&self) -> Result<State> {
        self.interface.state("slider.touch")
    }

    /// The game shows new colors on it (`slider.lights`): B, R and G of each of its 31 lights,
    /// from the right, the keys and the dividers between them in turn, as the game sends them.
    pub fn on_lights(
        &self,
        f: impl Fn(&[[u8; 3]]) + Send + Sync + 'static,
    ) -> Result<Subscription> {
        self.interface.state("slider.lights")?.subscribe(false, move |u| {
            if let Some(data) = u.data {
                f(data.as_chunks().0);
            }
        })
    }

    /// The upper cell of column `1..=16` from the left (`slider.<n>.up`): `u8`, how hard it is
    /// pressed, 0 for not at all.
    pub fn up(&self, column: u8) -> Result<State> {
        self.interface.state(&format!("slider.{column}.up"))
    }

    /// The lower cell of column `1..=16` (`slider.<n>.down`).
    pub fn down(&self, column: u8) -> Result<State> {
        self.interface.state(&format!("slider.{column}.down"))
    }
}

/// What a game shows on one of its light boards, as `name` of `interface` has it, now and
/// whenever it shows something else: `N` bytes for each of the lights of the board.
fn on_board<const N: usize>(
    interface: &Interface,
    name: &str,
    f: impl Fn(&[[u8; N]]) + Send + Sync + 'static,
) -> Result<Subscription> {
    interface.state(name)?.subscribe(true, move |u| {
        if let Some(leds) = u.data {
            f(leds.as_chunks().0);
        }
    })
}

/// The name of board `board` among `names`, which are those of the boards of a cabinet.
fn board_of<'a>(names: &[&'a str], board: usize) -> Result<&'a str> {
    let none = || srs_plugin::Error(format!("the cabinet has no light board {board}"));
    names.get(board).copied().ok_or_else(none)
}

/// The lights of CHUNITHM NEW that are on its light boards (`Service("chusan/led")`): the
/// billboard and the air towers. The first CHUNITHM has no such boards, so these are of this
/// game and not of the cabinet that both have.
#[derive(Clone, Copy)]
pub struct ChusanLed {
    pub interface: Interface,
}

impl Import for ChusanLed {
    const INTERFACE: &'static str = "chusan/led";
    fn new(interface: Interface) -> Result<Self> {
        Ok(Self { interface })
    }
}

impl ChusanLed {
    /// The states of the two boards: the left one, with the left half of the billboard and then
    /// the left air tower, and the right one.
    pub const BOARDS: [&'static str; 2] = ["led.left", "led.right"];

    /// What board `board` of [`Self::BOARDS`] shows, now and whenever the game shows new colors:
    /// R, G and B of each of its lights, in the order that the board drives them.
    pub fn on_lights(
        &self,
        board: usize,
        f: impl Fn(&[[u8; 3]]) + Send + Sync + 'static,
    ) -> Result<Subscription> {
        on_board(&self.interface, board_of(&Self::BOARDS, board)?, f)
    }
}

/// The lights of O.N.G.E.K.I. that are on its light board (`Service("mu3/led")`).
#[derive(Clone, Copy)]
pub struct Mu3Led {
    pub interface: Interface,
}

impl Import for Mu3Led {
    const INTERFACE: &'static str = "mu3/led";
    fn new(interface: Interface) -> Result<Self> {
        Ok(Self { interface })
    }
}

impl Mu3Led {
    /// What the board shows (`led.lights`), now and whenever the game shows new colors: R, G and
    /// B of each of its lights, in the order that the board drives them.
    pub fn on_lights(
        &self,
        f: impl Fn(&[[u8; 3]]) + Send + Sync + 'static,
    ) -> Result<Subscription> {
        on_board(&self.interface, "led.lights", f)
    }
}

/// The lights of maimai DX that are on its light boards (`Service("mai2/led")`): those of the
/// buttons and of the body, of each player, a board each. Besides `led.1p.gs` and `led.2p.gs`
/// there are `led.<player>.fet` and `led.<player>.dc`, as the boards say them (see `led15070`).
#[derive(Clone, Copy)]
pub struct Mai2Led {
    pub interface: Interface,
}

impl Import for Mai2Led {
    const INTERFACE: &'static str = "mai2/led";
    fn new(interface: Interface) -> Result<Self> {
        Ok(Self { interface })
    }
}

impl Mai2Led {
    /// The boards, that of 1P and that of 2P: `led.<this>.gs` and so on are their states.
    pub const BOARDS: [&'static str; 2] = ["1p", "2p"];

    /// What the board of player `player`, 0 for 1P, shows on its 32 lights (`led.1p.gs`), now
    /// and whenever the game shows new colors: R, G, B and the speed at which each fades to
    /// them, 0 for at once.
    pub fn on_gs(
        &self,
        player: usize,
        f: impl Fn(&[[u8; 4]]) + Send + Sync + 'static,
    ) -> Result<Subscription> {
        let board = board_of(&Self::BOARDS, player)?;
        on_board(&self.interface, &format!("led.{board}.gs"), f)
    }
}

/// The controls on the IO board of the CHUNITHM cabinet (`Service("chuni/io")`), which is that of
/// CHUNITHM (`SDBT`) and of CHUNITHM NEW (`SDHD`, `SDGS`) alike.
#[derive(Clone, Copy)]
pub struct Chuni {
    pub interface: Interface,
}

impl Import for Chuni {
    const INTERFACE: &'static str = "chuni/io";
    fn new(interface: Interface) -> Result<Self> {
        Ok(Self { interface })
    }
}

impl Chuni {
    /// AIR IR beam sensor `1..=6` (`ir1`..`ir6`).
    pub fn ir(&self, index: u8) -> Result<Button> {
        self.interface.state(&format!("ir{index}")).map(Button)
    }

    /// All six IR sensors, `ir1` first, under `label` (see `Interface::state_as`).
    pub fn irs(&self, label: &str) -> Result<Buttons> {
        Buttons::open(&self.interface, &IRS, label)
    }
}
