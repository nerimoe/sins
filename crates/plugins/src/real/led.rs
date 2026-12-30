//! Built-in `real.led15070` and `real.led15093`: the light boards of a cabinet that are plugged
//! into this PC show what the emulated ones show.
//!
//! The game keeps talking to `emulate.led15070` or `emulate.led15093`, so that plugins and pages
//! have its lights, and never opens the real board. The real board is this plugin's to look
//! after, and what the game says to its board is not what is said to the real one:
//!
//! - The plugin looks for each board by a clock of its own, whatever the game does, so a board
//!   may come and go while sins runs.
//! - A board that comes is told how to behave by the plugin, and brought to what the emulated
//!   board shows then, which the states of that board say ([`Boards::STATES`]). A game sets some of it
//!   once as it starts, such as how bright the lights of maimai are, so what the game has sent
//!   since is not what a board needs that comes later.
//! - While a board is there, it gets the commands of the game that set what it shows, as the
//!   game sent them, so that it fades as the game has it: the plugin hears of each when it is
//!   done ([`Handlers::on_done`], which has those that were answered ahead too). Nothing else
//!   goes there: not what resets the board, writes its memory or its firmware, or asks it
//!   something.
//!
//! Which boards there are and on which ports is what `real` says, as the user has it in `[real]`
//! under the name of each board: this plugin has no setting of its own, and no port is searched.
//! Before anything else goes to a port, what is there has to say that it is such a board: on a
//! port of a PC that is no cabinet there may be anything.

use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use sins_plugin::command::{HasCommands, Mux};
use sins_plugin::device::{Real, Transport};
use sins_plugin::settings::{Config, Setting, Settings};
use sins_plugin::{Ctx, Import, Interface, Plugin, Registrar, Result};
use sins_sega::{Led15070, Led15093};
use windows_sys::Win32::Devices::Communication::{
    SetCommState, SetCommTimeouts, COMMTIMEOUTS, DCB,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{CreateFileW, ReadFile, WriteFile, OPEN_EXISTING};

use crate::frame::{led15070, led15093};

pub fn register_15070(reg: &mut Registrar<'_>) {
    sins_plugin::plugin::register::<RealLed<Boards15070>>(reg);
}

pub fn register_15093(reg: &mut Registrar<'_>) {
    sins_plugin::plugin::register::<RealLed<Boards15093>>(reg);
}

/// How long a board has to say what it is.
const ANSWER: Duration = Duration::from_millis(500);
/// How often what a board says is looked at while it is asked what it is.
const ASK: Duration = Duration::from_millis(5);
/// How long a board that is not there is left alone before it is looked for again.
const AGAIN: Duration = Duration::from_secs(2);
/// Asks a board what it is.
const OP_INFO: u8 = 0xF0;

/// What the plugin is called and what it does: it has no settings.
struct About<B>(PhantomData<fn() -> B>);

impl<B: Boards> Config for About<B> {
    fn describe() -> Vec<Setting> {
        let about = B::about().into_iter();
        vec![about.fold(Setting::section(""), |s, (lang, name, doc)| s.text(lang, name, doc))]
    }

    fn read(_: &Settings) -> Self {
        Self(PhantomData)
    }
}

/// A model of light boards.
trait Boards: 'static {
    const NAME: &'static str;
    /// The kind that the boards are declared as.
    const ID: &'static str;
    /// How its number begins in what it says it is.
    const MODEL: &'static [u8];
    type Device: HasCommands + Import + std::ops::Deref<Target = Interface>;
    /// The states of an emulated board that say what it shows, `<board>.<this>`, in the order in
    /// which a board is brought to them.
    const STATES: &'static [&'static str];
    /// What the plugin is called and what it does, in each language.
    fn about() -> [(&'static str, &'static str, &'static str); 3];
    /// A command as the game writes it.
    fn request(opcode: u8, payload: &[u8]) -> Vec<u8>;
    /// Whether a command of the game sets what the board shows: these go to a real board.
    fn shows(opcode: u8) -> bool;
    /// What a board that has come is told first, each a command as it is written: how it is to
    /// behave, which is for this plugin to say and not for the game.
    fn init() -> Vec<Vec<u8>>;
    /// The commands that bring a board to what state `which` of [`Self::STATES`] says of it.
    fn restore(which: usize, shown: &[u8]) -> Vec<Vec<u8>>;
}

struct Boards15070;

impl Boards for Boards15070 {
    const NAME: &'static str = "real.led15070";
    const ID: &'static str = "led15070";
    const MODEL: &'static [u8] = b"15070";
    type Device = Led15070;
    // How bright each light is, the three outputs for the body, then the colors: the game sets
    // the outputs before it has the board show the colors.
    const STATES: &'static [&'static str] = &["dc", "fet", "gs"];
    fn about() -> [(&'static str, &'static str, &'static str); 3] {
        [
            (
                "en",
                "Real light boards 15070",
                "Sends the game's lights to the 15070 light boards that [real] says are connected to this PC. Used by maimai DX. Hot-plugging is supported.",
            ),
            (
                "zh",
                "实体灯光板 15070",
                "把游戏的灯光同时发给 [real] 中填写了串口的 15070 灯光板。舞萌 DX 使用。支持热插拔。",
            ),
            (
                "ja",
                "実機ライトボード 15070",
                "ゲームのライトを、[real] でポートを指定した 15070 ライトボードにも送ります。maimai でらっくすが使います。ホットプラグに対応しています。",
            ),
        ]
    }
    fn request(opcode: u8, payload: &[u8]) -> Vec<u8> {
        led15070::request(opcode, payload)
    }
    fn shows(opcode: u8) -> bool {
        matches!(opcode, 0x30..=0x3F)
    }
    fn init() -> Vec<Vec<u8>> {
        Vec::new()
    }
    fn restore(which: usize, shown: &[u8]) -> Vec<Vec<u8>> {
        // Each light by itself, from one to the same: however the board counts the last of a
        // range, that is this light.
        let each = |light: usize| light as u8;
        match which {
            0 => {
                let dc = shown.as_chunks::<3>().0.iter().enumerate();
                let set = dc
                    .map(|(i, [r, g, b])| Self::request(0x3F, &[each(i), each(i), 0, *r, *g, *b]));
                set.chain([Self::request(0x3B, &[])]).collect()
            }
            1 => vec![Self::request(0x39, shown)],
            // At once, however fast the game had it fade there.
            _ => {
                let gs = shown.as_chunks::<4>().0.iter().enumerate();
                let set = gs.map(|(i, [r, g, b, _])| Self::request(0x31, &[each(i), *r, *g, *b]));
                set.chain([Self::request(0x3C, &[])]).collect()
            }
        }
    }
}

struct Boards15093;

impl Boards for Boards15093 {
    const NAME: &'static str = "real.led15093";
    const ID: &'static str = "led15093";
    const MODEL: &'static [u8] = b"15093";
    type Device = Led15093;
    const STATES: &'static [&'static str] = &["lights"];
    fn about() -> [(&'static str, &'static str, &'static str); 3] {
        [
            (
                "en",
                "Real light boards 15093",
                "Sends the game's lights to the 15093 light boards that [real] says are connected to this PC. Used by CHUNITHM and ONGEKI. Hot-plugging is supported.",
            ),
            (
                "zh",
                "实体灯光板 15093",
                "把游戏的灯光同时发给 [real] 中填写了串口的 15093 灯光板。中二节奏和音击使用。支持热插拔。",
            ),
            (
                "ja",
                "実機ライトボード 15093",
                "ゲームのライトを、[real] でポートを指定した 15093 ライトボードにも送ります。CHUNITHM とオンゲキが使います。ホットプラグに対応しています。",
            ),
        ]
    }
    fn request(opcode: u8, payload: &[u8]) -> Vec<u8> {
        led15093::request(led15093::BOARD_ADDR, opcode, payload)
    }
    fn shows(opcode: u8) -> bool {
        matches!(opcode, 0x3F | 0x80..=0x86)
    }
    fn init() -> Vec<Vec<u8>> {
        // It keeps its lights however long nothing comes, and answers nothing to what sets
        // them, as nobody reads that: what the games tell their boards too.
        vec![Self::request(0x11, &[0, 0]), Self::request(0x14, &[1])]
    }
    fn restore(_: usize, shown: &[u8]) -> Vec<Vec<u8>> {
        vec![Self::request(0x82, shown)]
    }
}

/// A serial port as this plugin needs it.
trait Line: Send {
    fn write(&mut self, data: &[u8]) -> bool;
    /// What has come so far, without waiting.
    fn read(&mut self) -> Vec<u8>;
}

struct Port(HANDLE);

// A handle of a port may be used from any thread.
unsafe impl Send for Port {}

impl Port {
    fn open(port: u32, baud_rate: u32) -> std::result::Result<Self, String> {
        let name: Vec<u16> = format!(r"\\.\COM{port}").encode_utf16().chain([0]).collect();
        let access = GENERIC_READ | GENERIC_WRITE;
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                access,
                0,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let port = Self(handle);
        let mut state: DCB = unsafe { std::mem::zeroed() };
        state.DCBlength = std::mem::size_of::<DCB>() as u32;
        state.BaudRate = baud_rate;
        state.ByteSize = 8;
        // Binary, as Windows wants it, and nothing else of the bits: no flow control.
        state._bitfield = 1;
        // What is there is read at once, and a write does not hang on a board that takes nothing.
        let timeouts = COMMTIMEOUTS {
            ReadIntervalTimeout: u32::MAX,
            ReadTotalTimeoutMultiplier: 0,
            ReadTotalTimeoutConstant: 0,
            WriteTotalTimeoutMultiplier: 1,
            WriteTotalTimeoutConstant: 100,
        };
        let set =
            unsafe { SetCommState(port.0, &state) != 0 && SetCommTimeouts(port.0, &timeouts) != 0 };
        match set {
            true => Ok(port),
            false => Err(std::io::Error::last_os_error().to_string()),
        }
    }
}

impl Drop for Port {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

impl Line for Port {
    fn write(&mut self, data: &[u8]) -> bool {
        let mut written = 0;
        let done = unsafe {
            WriteFile(self.0, data.as_ptr(), data.len() as u32, &mut written, std::ptr::null_mut())
        };
        done != 0 && written as usize == data.len()
    }

    fn read(&mut self) -> Vec<u8> {
        let (mut buf, mut n) = ([0u8; 512], 0);
        let done = unsafe {
            ReadFile(self.0, buf.as_mut_ptr(), buf.len() as u32, &mut n, std::ptr::null_mut())
        };
        match done {
            0 => Vec::new(),
            _ => buf[..n as usize].to_vec(),
        }
    }
}

/// Opens the line to the board of a number, or says why not.
type Open = Box<dyn FnMut(u32) -> std::result::Result<Box<dyn Line>, String> + Send>;

/// What the board at one place is found to be.
enum Found {
    /// Not there, and not looked for before this time.
    Away(Instant),
    /// Asked what it is at this time, with what it has said since.
    Asked(Box<dyn Line>, Instant, Vec<u8>),
    There(Box<dyn Line>),
}

/// The real boards, each by its number, and what the emulated ones show.
struct Wires<B> {
    boards: BTreeMap<u32, Found>,
    /// What each emulated board shows, by which of [`Boards::STATES`] says it: what a board that
    /// comes is brought to.
    shown: BTreeMap<(u32, usize), Vec<u8>>,
    /// What a board that has come has not got the commands of, as the game may have sent them
    /// while it came: each state of it, which it gets once when that is said next. A state is
    /// set before the command that set it is done, so what comes after that is of commands that
    /// the board gets itself.
    fresh: Vec<(u32, usize)>,
    /// Why each board is not there, as it was said last: it is said once.
    said: BTreeMap<u32, String>,
    /// Whether the user has the board of this number: nothing is looked for in place of the
    /// others.
    has: Box<dyn Fn(u32) -> bool + Send>,
    /// Where the user has the board of this number, as far as that can be told apart.
    place: Box<dyn Fn(u32) -> String + Send>,
    /// Where each board was looked for.
    at: BTreeMap<u32, String>,
    open: Open,
    /// What the user knows the board by.
    name: Box<dyn Fn(u32) -> String + Send>,
    log: Box<dyn Fn(String) + Send>,
    kind: PhantomData<fn() -> B>,
}

impl<B: Boards> Wires<B> {
    /// Says why board `unit` is not there, unless that was said last.
    fn away(&mut self, unit: u32, why: String, now: Instant) {
        if self.said.get(&unit) != Some(&why) {
            (self.log)(format!("{} {why}", (self.name)(unit)));
            self.said.insert(unit, why);
        }
        self.boards.insert(unit, Found::Away(now + AGAIN));
    }

    /// The emulated board `unit` says what it shows, with state `which` of [`Boards::STATES`].
    /// The game's command has set it on a real board that is there, so nothing is written,
    /// unless the board came while the game was setting it.
    fn shown(&mut self, unit: u32, which: usize, shown: &[u8], now: Instant) {
        self.shown.insert((unit, which), shown.to_vec());
        let Some(at) = self.fresh.iter().position(|fresh| *fresh == (unit, which)) else { return };
        self.fresh.swap_remove(at);
        if let Some(Found::There(line)) = self.boards.get_mut(&unit) {
            if !B::restore(which, shown).iter().all(|wire| line.write(wire)) {
                self.gone(unit, now);
            }
        }
    }

    /// The game has sent `payload` with `opcode` to its board `unit`: a board that is there gets
    /// it as it is, if it is of what the board shows.
    fn command(&mut self, unit: u32, opcode: u8, payload: &[u8], now: Instant) {
        if !B::shows(opcode) {
            return;
        }
        let Some(Found::There(line)) = self.boards.get_mut(&unit) else { return };
        // What the board answers is of no use to anybody: the game has its answer.
        line.read();
        if !line.write(&B::request(opcode, payload)) {
            self.gone(unit, now);
        }
    }

    fn gone(&mut self, unit: u32, now: Instant) {
        (self.log)(format!("{} is gone", (self.name)(unit)));
        self.said.remove(&unit);
        self.fresh.retain(|(of, _)| *of != unit);
        self.boards.insert(unit, Found::Away(now + AGAIN));
    }

    /// The board `unit` says that it is one: it is told how to behave, and brought to what the
    /// emulated one shows.
    fn came(&mut self, unit: u32, mut line: Box<dyn Line>, now: Instant) {
        (self.log)(format!("{} is there", (self.name)(unit)));
        self.said.remove(&unit);
        let states = (0..B::STATES.len()).filter(|which| self.shown.contains_key(&(unit, *which)));
        let shown = states.flat_map(|which| B::restore(which, &self.shown[&(unit, which)]));
        let wires: Vec<Vec<u8>> = B::init().into_iter().chain(shown).collect();
        if wires.iter().all(|wire| line.write(wire)) {
            // Also those that say nothing yet: the game may be about to set them, with commands
            // that came while the board was asked what it is.
            self.fresh.retain(|(of, _)| *of != unit);
            self.fresh.extend((0..B::STATES.len()).map(|which| (unit, which)));
            self.boards.insert(unit, Found::There(line));
        } else {
            self.gone(unit, now);
        }
    }

    /// Looks for the boards that are not there and that have something to show, each when it is
    /// time to, and says how long from `now` until there is something to look at again: `None`
    /// while nothing is looked for.
    ///
    /// Nothing is looked for in place of a board that the game has set nothing on, so no port is
    /// opened while the game talks to the board itself (`<board> = false` in `[devices]`).
    fn look(&mut self, now: Instant) -> Option<Duration> {
        let mut units: Vec<u32> = self.shown.keys().map(|(unit, _)| *unit).collect();
        units.dedup();
        units.retain(|unit| (self.has)(*unit));
        let mut next: Option<Duration> = None;
        for unit in units {
            let found = self.boards.remove(&unit).unwrap_or(Found::Away(now));
            match found {
                Found::Away(when) if now < when => {
                    self.boards.insert(unit, Found::Away(when));
                }
                Found::Away(_) => match self.open(unit) {
                    Ok(mut line) => {
                        // Whatever it said before is not the answer.
                        line.read();
                        match line.write(&B::request(OP_INFO, &[])) {
                            true => {
                                _ = self.boards.insert(unit, Found::Asked(line, now, Vec::new()))
                            }
                            false => self.away(unit, "takes nothing".into(), now),
                        }
                    }
                    Err(why) => self.away(unit, format!("is not there: {why}"), now),
                },
                Found::Asked(mut line, since, mut answer) => {
                    answer.extend(line.read());
                    if answer.windows(B::MODEL.len()).any(|part| part == B::MODEL) {
                        self.came(unit, line, now);
                    } else if now.duration_since(since) < ANSWER {
                        self.boards.insert(unit, Found::Asked(line, since, answer));
                    } else {
                        let why = "does not say that it is such a board: nothing is sent there";
                        self.away(unit, why.into(), now);
                    }
                }
                Found::There(line) => _ = self.boards.insert(unit, Found::There(line)),
            }
            let wait = match self.boards.get(&unit) {
                Some(Found::Away(when)) => Some(when.saturating_duration_since(now)),
                Some(Found::Asked(..)) => Some(ASK),
                _ => None,
            };
            next = match (next, wait) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
        }
        next
    }

    /// Opens the line to board `unit` where the user has it now.
    fn open(&mut self, unit: u32) -> std::result::Result<Box<dyn Line>, String> {
        self.at.insert(unit, (self.place)(unit));
        (self.open)(unit)
    }

    /// Which boards the user has, or where, may be something else now: a board that is not
    /// where it was looked for is closed, and looked for where it is now. The others stay as
    /// they are.
    fn again(&mut self) {
        let moved = |unit: &u32| !(self.has)(*unit) || self.at[unit] != (self.place)(*unit);
        let moved: Vec<u32> = self.at.keys().copied().filter(moved).collect();
        for unit in moved {
            self.boards.remove(&unit);
            self.at.remove(&unit);
            self.said.remove(&unit);
            self.fresh.retain(|(of, _)| *of != unit);
        }
    }
}

/// What the worker is woken with.
enum Wake {
    Command(u32, u8, Vec<u8>),
    /// An emulated board shows something else: its number, which of [`Boards::STATES`], and
    /// what that says.
    Shown(u32, usize, Vec<u8>),
    /// Which boards there are, or where, may be something else now.
    Again,
    Stop,
}

struct RealLed<B>(PhantomData<fn() -> B>);

impl<B: Boards> Plugin for RealLed<B> {
    const NAME: &'static str = B::NAME;
    const CATEGORY: sins_plugin::Category = sins_sega::category::LIGHTS;
    type Config = About<B>;
    type Uses = (Mux<B::Device>, Real, B::Device);

    fn start(ctx: Ctx, _: About<B>, (commands, real, emulated): Self::Uses) -> Result<Self> {
        let _ = real.speaks(&[B::ID])?;
        let (wake, woken) = mpsc::channel();
        // The boards that the user has, by their numbers: nothing is done for the others.
        let there = Arc::new(AtomicU32::new(0));
        let (known, changed) = (there.clone(), wake.clone());
        // Those whose emulated boards this plugin is told of.
        let told: Mutex<BTreeSet<u32>> = Mutex::default();
        let emulated: Interface = *emulated;
        let learn = move || {
            let units = real.attached(B::ID).into_iter().map(|(unit, _)| unit);
            let units: Vec<u32> = units.filter(|unit| *unit < 32).collect();
            // What the emulated board of each shows, from what it shows now on: a state is set
            // before the command that set it is done, so a board that comes is never behind
            // what it gets next.
            let mut told = told.lock().unwrap();
            for &unit in &units {
                if told.contains(&unit) {
                    continue;
                }
                let hears = B::STATES.iter().enumerate().all(|(which, state)| {
                    let shown = changed.clone();
                    let state = emulated.state(&format!("{unit}.{state}"));
                    let heard = state.and_then(|state| {
                        state.subscribe(move |u| {
                            if let Some(data) = u.value {
                                let _ = shown.send(Wake::Shown(unit, which, data.to_vec()));
                            }
                        })
                    });
                    heard.is_ok()
                });
                if hears {
                    told.insert(unit);
                }
            }
            known.store(units.iter().fold(0, |all, unit| all | 1 << unit), Ordering::Release);
            let _ = changed.send(Wake::Again);
        };
        // The states of a board may come after the board is said to be there, as the emulated
        // one makes those of a board that was not declared when the game first talks to it.
        let learn = Arc::new(learn);
        let again = learn.clone();
        real.on_attached(move || learn())?;
        ctx.on_topology(move |_| again())?;
        let (heard, has) = (wake.clone(), there.clone());
        commands.on_done(move |done| {
            if done.unit >= 32 || has.load(Ordering::Acquire) & 1 << done.unit == 0 {
                return;
            }
            if let Some(opcode) = u8::try_from(done.opcode).ok().filter(|&op| B::shows(op)) {
                let _ = heard.send(Wake::Command(done.unit, opcode, done.request.to_vec()));
            }
        })?;
        let board = move |unit: u32| {
            real.attached(B::ID).into_iter().find(|(n, _)| *n == unit).map(|(_, board)| board)
        };
        let name = move |unit: u32| board(unit).map_or(format!("board {unit}"), |board| board.id);
        let place = move |unit: u32| format!("{:?}", board(unit).and_then(|board| board.transport));
        let open = move |unit: u32| match board(unit).and_then(|board| board.transport) {
            Some(Transport::Serial { port, baud_rate }) => Port::open(port, baud_rate)
                .map(|port| Box::new(port) as Box<dyn Line>)
                .map_err(|why| format!("COM{port}: {why}")),
            _ => Err("[real] has no port for it".to_string()),
        };
        ctx.spawn("boards", move |_| {
            let mut real = Wires::<B> {
                boards: BTreeMap::new(),
                shown: BTreeMap::new(),
                fresh: Vec::new(),
                said: BTreeMap::new(),
                has: Box::new(move |unit| {
                    unit < 32 && there.load(Ordering::Acquire) & 1 << unit != 0
                }),
                place: Box::new(place),
                at: BTreeMap::new(),
                open: Box::new(open),
                name: Box::new(name),
                log: Box::new(move |line| ctx.log(line)),
                kind: PhantomData,
            };
            // The boards are looked for by a clock of this plugin, whatever the game does.
            let mut next = None;
            loop {
                let woke = match next {
                    Some(wait) => woken.recv_timeout(wait),
                    None => woken.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
                };
                let now = Instant::now();
                match woke {
                    Ok(Wake::Command(unit, opcode, payload)) => {
                        real.command(unit, opcode, &payload, now)
                    }
                    Ok(Wake::Shown(unit, which, data)) => real.shown(unit, which, &data, now),
                    Ok(Wake::Again) => real.again(),
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Ok(Wake::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
                next = real.look(now);
            }
        })?;
        ctx.on_stop(move || {
            let _ = wake.send(Wake::Stop);
        });
        Ok(Self(PhantomData))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};

    use super::*;

    /// What a board on a line has got, and what it says when asked what it is.
    #[derive(Clone, Default)]
    struct Wire {
        got: Arc<Mutex<Vec<u8>>>,
        says: Vec<u8>,
        /// Asked, and not yet read.
        asked: bool,
        /// Pulled out: it takes nothing more.
        out: Arc<AtomicBool>,
    }

    impl Line for Wire {
        fn write(&mut self, data: &[u8]) -> bool {
            if self.out.load(Ordering::Acquire) {
                return false;
            }
            self.asked |= data == Boards15070::request(OP_INFO, &[])
                || data == Boards15093::request(OP_INFO, &[]);
            self.got.lock().unwrap().extend(data);
            true
        }

        fn read(&mut self) -> Vec<u8> {
            match std::mem::take(&mut self.asked) {
                true => self.says.clone(),
                false => Vec::new(),
            }
        }
    }

    /// A board of model 15070, as it says what it is.
    fn board() -> Wire {
        Wire { says: b"\xE0\x01\x11\x0D\x01\xF0\x0115070-04\xFF\x90".to_vec(), ..Wire::default() }
    }

    type Said = Arc<Mutex<Vec<String>>>;

    /// The boards of a user who has them all, with `wire` on every port, or with no port.
    fn real<B: Boards>(wire: Option<Wire>) -> (Wires<B>, Said) {
        let said: Said = Arc::default();
        let log = said.clone();
        let real = Wires {
            boards: BTreeMap::new(),
            shown: BTreeMap::new(),
            fresh: Vec::new(),
            said: BTreeMap::new(),
            has: Box::new(|_| true),
            place: Box::new(|unit| format!("COM{unit}")),
            at: BTreeMap::new(),
            open: Box::new(move |_| match &wire {
                Some(wire) => Ok(Box::new(wire.clone()) as Box<dyn Line>),
                None => Err("no such port".into()),
            }),
            name: Box::new(|unit| format!("board {unit}")),
            log: Box::new(move |line| log.lock().unwrap().push(line)),
            kind: PhantomData,
        };
        (real, said)
    }

    /// What the emulated board `unit` shows on its 32 lights, all of them `rgb`, and how bright
    /// each is, as its states say it.
    fn shows(real: &mut Wires<Boards15070>, unit: u32, rgb: [u8; 3], now: Instant) {
        let dc = [[0x3F; 3]; 32];
        let gs = [[rgb[0], rgb[1], rgb[2], 0]; 32];
        real.shown(unit, 0, dc.as_flattened(), now);
        real.shown(unit, 2, gs.as_flattened(), now);
    }

    /// What brings a board of model 15070 to that.
    fn brought(rgb: [u8; 3]) -> Vec<u8> {
        let frame = Boards15070::request;
        let dc = (0..32).map(|i| frame(0x3F, &[i, i, 0, 0x3F, 0x3F, 0x3F]));
        let gs = (0..32).map(|i| frame(0x31, &[i, rgb[0], rgb[1], rgb[2]]));
        let all = dc.chain([frame(0x3B, &[])]).chain(gs).chain([frame(0x3C, &[])]);
        all.flatten().collect()
    }

    #[test]
    fn a_board_that_comes_is_brought_to_what_the_emulated_one_shows_and_gets_the_lights_from_then_on(
    ) {
        let wire = board();
        let (mut real, said) = real::<Boards15070>(Some(wire.clone()));
        let now = Instant::now();
        // Nothing is looked for before the game has set anything.
        assert_eq!(real.look(now), None);
        real.command(0, 0x39, &[1, 2, 3], now);
        assert!(wire.got.lock().unwrap().is_empty());
        shows(&mut real, 0, [1, 2, 3], now);
        // Asked what it is, and looked at again soon for what it says.
        assert_eq!(real.look(now), Some(ASK));
        assert_eq!(*wire.got.lock().unwrap(), Boards15070::request(OP_INFO, &[]));
        assert_eq!(real.look(now), None);
        let came = [Boards15070::request(OP_INFO, &[]), brought([1, 2, 3])].concat();
        assert_eq!(*wire.got.lock().unwrap(), came);
        assert_eq!(*said.lock().unwrap(), ["board 0 is there"]);
        // What the game sends then goes there as it is, with its fades.
        real.command(0, 0x33, &[0, 8, 0, 9, 9, 9, 4], now);
        real.command(0, 0x3C, &[], now);
        let lights =
            [Boards15070::request(0x33, &[0, 8, 0, 9, 9, 9, 4]), Boards15070::request(0x3C, &[])];
        assert_eq!(*wire.got.lock().unwrap(), [came, lights.concat()].concat());
    }

    #[test]
    fn only_what_sets_the_lights_goes_to_a_board() {
        let wire = board();
        let (mut real, _) = real::<Boards15070>(Some(wire.clone()));
        let now = Instant::now();
        shows(&mut real, 0, [0; 3], now);
        real.look(now);
        real.look(now);
        let before = wire.got.lock().unwrap().len();
        // Its reset, its memory, how it answers, what it is, its firmware.
        for opcode in [0x10, 0x28, 0x7B, 0x7C, 0x7D, 0x7E, 0xF0, 0xF1, 0xF3, 0xFD, 0xFE] {
            real.command(0, opcode, &[0, 0], now);
        }
        assert_eq!(wire.got.lock().unwrap().len(), before);
        assert!((0x30..=0x3F).all(Boards15070::shows));
        let lights = |opcode| matches!(opcode, 0x3F | 0x80..=0x86);
        assert!((0..=0xFF).all(|opcode| Boards15093::shows(opcode) == lights(opcode)));
    }

    #[test]
    fn what_is_no_board_gets_nothing_more_than_the_question_and_is_asked_again_later() {
        let wire = Wire { says: b"hello".to_vec(), ..Wire::default() };
        let (mut real, said) = real::<Boards15070>(Some(wire.clone()));
        let now = Instant::now();
        shows(&mut real, 1, [1, 2, 3], now);
        assert_eq!(real.look(now), Some(ASK));
        assert_eq!(real.look(now + ANSWER), Some(AGAIN));
        real.command(1, 0x3C, &[], now + ANSWER);
        let asked = Boards15070::request(OP_INFO, &[]);
        assert_eq!(*wire.got.lock().unwrap(), asked);
        // The right board may be put there later: it is said once that this is none.
        assert_eq!(real.look(now + ANSWER + AGAIN), Some(ASK));
        assert_eq!(real.look(now + ANSWER + AGAIN + ANSWER), Some(AGAIN));
        assert_eq!(*wire.got.lock().unwrap(), [asked.clone(), asked].concat());
        assert_eq!(said.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_board_that_is_not_there_is_said_once_and_looked_for_by_the_clock() {
        let (mut real, said) = real::<Boards15070>(None);
        let now = Instant::now();
        shows(&mut real, 0, [1, 2, 3], now);
        assert_eq!(real.look(now), Some(AGAIN));
        assert_eq!(real.look(now + AGAIN / 2), Some(AGAIN / 2));
        assert_eq!(real.look(now + AGAIN), Some(AGAIN));
        assert_eq!(*said.lock().unwrap(), ["board 0 is not there: no such port"]);
        // It comes, and has what the game set while it was away, which it set once.
        let wire = board();
        let there = wire.clone();
        real.open = Box::new(move |_| Ok(Box::new(there.clone()) as Box<dyn Line>));
        shows(&mut real, 0, [4, 5, 6], now + AGAIN);
        real.look(now + AGAIN * 2);
        real.look(now + AGAIN * 2);
        let came = [Boards15070::request(OP_INFO, &[]), brought([4, 5, 6])].concat();
        assert_eq!(*wire.got.lock().unwrap(), came);
    }

    #[test]
    fn a_board_that_is_pulled_out_and_put_back_shows_the_lights_again() {
        let wire = board();
        let (mut real, said) = real::<Boards15070>(Some(wire.clone()));
        let now = Instant::now();
        shows(&mut real, 0, [1, 2, 3], now);
        real.look(now);
        real.look(now);
        wire.out.store(true, Ordering::Release);
        real.command(0, 0x3C, &[], now);
        assert_eq!(real.look(now), Some(AGAIN));
        // The game goes on, which the board does not get.
        shows(&mut real, 0, [7, 8, 9], now);
        wire.out.store(false, Ordering::Release);
        wire.got.lock().unwrap().clear();
        real.look(now + AGAIN);
        real.look(now + AGAIN);
        let came = [Boards15070::request(OP_INFO, &[]), brought([7, 8, 9])].concat();
        assert_eq!(*wire.got.lock().unwrap(), came);
        assert_eq!(
            *said.lock().unwrap(),
            ["board 0 is there", "board 0 is gone", "board 0 is there"]
        );
    }

    #[test]
    fn a_board_that_came_while_the_game_set_its_lights_gets_them_when_they_are_said() {
        let wire = board();
        let (mut real, _) = real::<Boards15070>(Some(wire.clone()));
        let now = Instant::now();
        shows(&mut real, 0, [1, 2, 3], now);
        real.look(now);
        real.look(now);
        let before = wire.got.lock().unwrap().len();
        // Said after the board came: of commands that it was not there for.
        let gs = [[4, 5, 6, 0]; 32];
        real.shown(0, 2, gs.as_flattened(), now);
        let frame = Boards15070::request;
        let again = (0..32).map(|i| frame(0x31, &[i, 4, 5, 6])).chain([frame(0x3C, &[])]);
        assert_eq!(wire.got.lock().unwrap()[before..], again.flatten().collect::<Vec<u8>>());
        // From then on its lights come with the commands of the game alone.
        let after = wire.got.lock().unwrap().len();
        real.shown(0, 2, gs.as_flattened(), now);
        assert_eq!(wire.got.lock().unwrap().len(), after);
    }

    /// The game sets how bright the lights are once, as it starts. A board that came while it
    /// did so has that too, whether the emulated one had said anything of it by then or not.
    #[test]
    fn a_board_that_came_before_the_game_had_said_something_gets_it_when_it_is_said() {
        let wire = board();
        let (mut real, _) = real::<Boards15070>(Some(wire.clone()));
        let now = Instant::now();
        real.shown(0, 1, &[1, 2, 3], now);
        real.look(now);
        // While it is asked what it is, the game sets how bright each light is.
        real.command(0, 0x3F, &[0, 0, 0, 9, 9, 9], now);
        real.look(now);
        let before = wire.got.lock().unwrap().len();
        let dc = [[9u8; 3]; 32];
        real.shown(0, 0, dc.as_flattened(), now);
        let frame = Boards15070::request;
        let set = (0..32).map(|i| frame(0x3F, &[i, i, 0, 9, 9, 9])).chain([frame(0x3B, &[])]);
        assert_eq!(wire.got.lock().unwrap()[before..], set.flatten().collect::<Vec<u8>>());
    }

    /// What `real` says is said again whenever something of it changes, and of each handshake:
    /// a board that is where it was stays as it is.
    #[test]
    fn a_board_stays_as_it_is_while_it_is_where_it_was() {
        let wire = board();
        let (mut real, said) = real::<Boards15070>(Some(wire.clone()));
        let now = Instant::now();
        shows(&mut real, 0, [1, 2, 3], now);
        real.look(now);
        real.look(now);
        let before = wire.got.lock().unwrap().len();
        real.again();
        assert_eq!(real.look(now), None);
        real.command(0, 0x3C, &[], now);
        let lights = Boards15070::request(0x3C, &[]);
        assert_eq!(wire.got.lock().unwrap()[before..], lights);
        // On another port, it is looked for there.
        real.place = Box::new(|unit| format!("COM{}", unit + 10));
        real.again();
        assert_eq!(real.look(now), Some(ASK));
        assert_eq!(*said.lock().unwrap(), ["board 0 is there"]);
    }

    #[test]
    fn nothing_is_looked_for_in_place_of_a_board_that_the_user_has_not() {
        let wire = board();
        let (mut real, said) = real::<Boards15070>(Some(wire.clone()));
        real.has = Box::new(|unit| unit == 1);
        let now = Instant::now();
        shows(&mut real, 0, [1, 2, 3], now);
        assert_eq!(real.look(now), None);
        assert!(wire.got.lock().unwrap().is_empty() && said.lock().unwrap().is_empty());
    }

    #[test]
    fn a_board_of_15093_is_told_to_keep_its_lights_and_to_be_quiet() {
        let wire = Wire { says: b"15093-06".to_vec(), ..Wire::default() };
        let (mut real, _) = real::<Boards15093>(Some(wire.clone()));
        let now = Instant::now();
        real.shown(1, 0, &[10, 20, 30, 40, 50, 60], now);
        real.look(now);
        real.look(now);
        let frame = Boards15093::request;
        let came = [
            frame(OP_INFO, &[]),
            frame(0x11, &[0, 0]),
            frame(0x14, &[1]),
            frame(0x82, &[10, 20, 30, 40, 50, 60]),
        ];
        assert_eq!(*wire.got.lock().unwrap(), came.concat());
        real.command(1, 0x82, &[1, 1, 1], now);
        real.command(1, 0x11, &[5, 0], now);
        real.command(1, 0x10, &[0xD9], now);
        assert_eq!(*wire.got.lock().unwrap(), [came.concat(), frame(0x82, &[1, 1, 1])].concat());
    }
}
