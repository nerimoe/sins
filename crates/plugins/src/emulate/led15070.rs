use std::collections::BTreeMap;

use sins_plugin::command::{Handlers, Request};
use sins_plugin::{config, Ctx, Export, Flow, MergeMode, Result, State};
use sins_sega as builtin;

use super::{handle_state, Emulator};

const NLEDS: usize = 32;

#[derive(Default)]
struct Board {
    gs: [[u8; 4]; NLEDS],
    gs_fade: [Option<[u8; 4]>; NLEDS],
    dc: [[u8; 3]; NLEDS],
    eeprom: [u8; 8],
    bootloader: bool,
}

/// What a board shows, each as a state of its own: `<board>.fet`, the three outputs for the body;
/// `<board>.dc`, how bright each of its lights is, R, G and B of each; `<board>.gs`, the colors
/// of its lights, R, G, B and the speed at which each fades to them, 0 for at once.
struct Shows {
    fet: State,
    dc: State,
    gs: State,
}

struct Boards {
    /// By unit.
    boards: BTreeMap<u32, Board>,
    /// By unit: those of the boards that the cabinet has from the start, those of any other
    /// from when the game first talks to it.
    shows: BTreeMap<u32, Shows>,
    svc: Export,
    board_number: [u8; 8],
    fw_ver: u8,
    fw_sum: u16,
}

impl Boards {
    fn board(&mut self, cmd: &Request) -> &mut Board {
        self.boards.entry(cmd.unit).or_default()
    }

    /// The states of board `unit`. `None` if they cannot be made.
    fn shows(&mut self, unit: u32) -> Option<&Shows> {
        if !self.shows.contains_key(&unit) {
            let state = |what: &str| self.svc.state(&format!("{unit}.{what}"), MergeMode::Latest);
            let shows =
                Shows { fet: state("fet").ok()?, dc: state("dc").ok()?, gs: state("gs").ok()? };
            self.shows.insert(unit, shows);
        }
        self.shows.get(&unit)
    }
}

/// LEDs addressed by the multi flash/fade commands.
fn led_range(start: u8, count: u8, skip: u8) -> std::ops::Range<usize> {
    let (mut start, mut count, skip) = (start as usize, (count as usize).min(NLEDS), skip as usize);
    if skip <= count {
        start += skip;
        count -= skip;
    }
    start.min(NLEDS)..(start + count).min(NLEDS)
}

fn board_number(text: &str) -> [u8; 8] {
    let mut number = *b"15070-04";
    for (dst, src) in number.iter_mut().zip(text.bytes()) {
        *dst = src;
    }
    number
}

impl Boards {
    fn handle(&mut self, cmd: &mut Request) -> Flow {
        match cmd.opcode {
            0x10 => self.board(cmd).bootloader = false,
            0xFD => self.board(cmd).bootloader = true,
            0x28 | 0x30 | 0x34 | 0x35 | 0x36 | 0x37 | 0x38 | 0x3A | 0x3E | 0x7D | 0x7E | 0xFE => {}
            0x31 => {
                let &[index, r, g, b, ..] = cmd.data else {
                    cmd.set_reply(false);
                    return Flow::Stop;
                };
                let board = self.board(cmd);
                if let Some(led) = board.gs.get_mut(index as usize) {
                    *led = [r, g, b, 0];
                    board.gs_fade[index as usize] = None;
                }
            }
            0x32 => {
                let &[start, count, skip, r, g, b, speed, ..] = cmd.data else {
                    cmd.set_reply(false);
                    return Flow::Stop;
                };
                let board = self.board(cmd);
                for i in led_range(start, count, skip) {
                    board.gs[i] = [r, g, b, speed];
                    board.gs_fade[i] = None;
                }
            }
            0x33 => {
                let &[start, count, skip, r, g, b, speed, ..] = cmd.data else {
                    cmd.set_reply(false);
                    return Flow::Stop;
                };
                for i in led_range(start, count, skip) {
                    self.board(cmd).gs_fade[i] = Some([r, g, b, speed]);
                }
            }
            0x39 => match (cmd.data.get(..3), self.shows(cmd.unit)) {
                (Some(fet), Some(shows)) => _ = shows.fet.set(fet),
                (Some(_), None) => {}
                (None, _) => cmd.set_reply(false),
            },
            0x3B => {
                let dc = self.board(cmd).dc;
                if let Some(shows) = self.shows(cmd.unit) {
                    shows.dc.set(dc.as_flattened());
                }
            }
            0x3C => {
                let state = self.shows(cmd.unit).map(|shows| shows.gs.clone());
                let board = self.board(cmd);
                if board.gs_fade.iter().any(Option::is_some) {
                    // First jump to the colors the fade starts from, then fade.
                    let start = board.gs.map(|[r, g, b, _]| [r, g, b, 0]);
                    if let Some(state) = &state {
                        state.set(start.as_flattened());
                    }
                    for (led, fade) in board.gs.iter_mut().zip(&mut board.gs_fade) {
                        *led = fade.take().unwrap_or(*led);
                    }
                }
                if let Some(state) = &state {
                    state.set(board.gs.as_flattened());
                }
            }
            0x3F => {
                let &[start, end, skip, r, g, b, ..] = cmd.data else {
                    cmd.set_reply(false);
                    return Flow::Stop;
                };
                let (mut start, end) = (start as usize, end as usize);
                if start + skip as usize <= end + 1 {
                    start += skip as usize;
                }
                // At least one LED is always written.
                for led in self.board(cmd).dc.iter_mut().take(end.max(start + 1)).skip(start) {
                    *led = [r, g, b];
                }
            }
            0x7B => {
                let &[address, value, ..] = cmd.data else {
                    cmd.set_reply(false);
                    return Flow::Stop;
                };
                let Some(cell) = self.board(cmd).eeprom.get_mut(address as usize) else {
                    cmd.set_reply(false);
                    return Flow::Stop;
                };
                *cell = value;
                cmd.reply(&[address, value]);
            }
            0x7C => {
                let address = cmd.data.first().map_or(usize::MAX, |a| *a as usize);
                let Some(value) = self.board(cmd).eeprom.get(address).copied() else {
                    cmd.set_reply(false);
                    return Flow::Stop;
                };
                cmd.reply(&[value]);
            }
            0xF0 => {
                cmd.reply(&self.board_number);
                cmd.reply(&[0xFF, self.fw_ver]);
            }
            0xF1 => cmd.reply(&[0; 4]),
            0xF2 => cmd.reply(&self.fw_sum.to_be_bytes()),
            0xF3 => {
                let bootloader = self.board(cmd).bootloader;
                cmd.reply(if bootloader { &[0, 1, 1] } else { &[1, 1, 4] });
            }
            _ => return Flow::Continue,
        }
        cmd.keep();
        Flow::Stop
    }
}

config! {
    #[name(en = "Light boards 15070 (emulated)", zh = "灯光板 15070（模拟）", ja = "ライトボード 15070（エミュレート）")]
    #[doc(
        en = "The light boards of model 15070 that the game talks to, emulated by sins. Used by maimai DX, which has two, one for each player. Light plugins get the light data from them.",
        zh = "游戏所连接的 15070 型号灯光板，由 sins 模拟，舞萌 DX 使用（两块，每位玩家一块），并把灯光数据提供给灯光插件。",
        ja = "ゲームが接続する 15070 型のライトボード。maimai でらっくすが使います（2 枚、プレイヤーごとに 1 枚）。sins がエミュレートし、ライトのデータをライトのプラグインに提供します。",
    )]
    pub struct Settings {
        #[name(en = "Board number", zh = "板号", ja = "ボード番号")]
        #[doc(
            en = "The board number reported to the game. It must match what the game expects.",
            zh = "向游戏报告的板号，须与游戏期望的一致。",
            ja = "ゲームに通知するボード番号。ゲームが期待する値と一致する必要があります。",
        )]
        #[advanced]
        board_number: String = "15070-04",
        #[name(en = "Firmware version", zh = "固件版本", ja = "ファームウェアのバージョン")]
        #[advanced]
        fw_ver: u8 = 0x90,
        #[name(en = "Firmware checksum", zh = "固件校验和", ja = "ファームウェアのチェックサム")]
        #[advanced]
        fw_sum: u16 = 0x0000,
    }
}

pub struct Led15070;

impl Emulator for Led15070 {
    const NAME: &'static str = "led15070";
    const CATEGORY: sins_plugin::Category = sins_sega::category::LIGHTS;
    const PLUGIN: &'static str = "emulate.led15070";
    type Device = builtin::Led15070;
    type Config = Settings;
    // Which boards the cabinet has.
    const ALSO: &'static [&'static str] = &["devices"];

    fn init(ctx: Ctx, commands: Handlers, iface: Export, config: Settings) -> Result<()> {
        let snapshots = commands.snapshot_publisher();
        let mut boards = Boards {
            boards: BTreeMap::new(),
            shows: BTreeMap::new(),
            svc: iface,
            board_number: board_number(&config.board_number),
            fw_ver: config.fw_ver,
            fw_sum: config.fw_sum,
        };
        for unit in super::declared(ctx, Self::NAME)? {
            boards.shows(unit);
        }
        handle_state(commands, boards, Boards::handle)?;
        snapshots.publish();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::frame::led15070::{request, Board};

    use super::*;
    use crate::emulate::test::Rig;

    #[test]
    fn ranges_match_the_board() {
        assert_eq!(led_range(0, 32, 0), 0..32);
        assert_eq!(led_range(4, 4, 0), 4..8);
        assert_eq!(led_range(4, 4, 1), 5..8);
        assert_eq!(led_range(4, 4, 9), 4..8);
        assert!(led_range(0, 0, 0).is_empty());
        assert!(led_range(200, 200, 0).is_empty());
    }

    #[test]
    fn each_board_has_what_it_shows_and_a_fade_starts_from_the_old_color() {
        let rig = Rig::new("led15070", "", |ch| [0, 1].map(|i| Board::new(ch.clone(), i)));
        let log = rig.record("led15070", &["1.fet", "0.gs", "1.gs"]);
        rig.device[1].process(&mut request(0x39, &[10, 20, 30]));
        rig.device[1].process(&mut request(0x31, &[0, 1, 2, 3]));
        rig.device[1].process(&mut request(0x33, &[0, 1, 0, 7, 8, 9, 5]));
        rig.device[0].process(&mut request(0x3C, &[]));
        rig.device[1].process(&mut request(0x3C, &[]));
        let events = rig.recorded(&log);
        assert_eq!(events[0], ("1.fet".to_string(), vec![10, 20, 30]));
        let starts: Vec<_> =
            events[1..].iter().map(|(name, data)| (&name[..], &data[..4])).collect();
        let (off, old, new): (&[u8], &[u8], &[u8]) = (&[0; 4], &[1, 2, 3, 0], &[7, 8, 9, 5]);
        assert_eq!(starts, [("0.gs", off), ("1.gs", old), ("1.gs", new)]);
        // What one board shows stays there while the other shows something else.
        let shows = |name: &str| {
            rig.service("led15070").state(name).unwrap().value(|v| v.map(|v| v[..4].to_vec()))
        };
        assert_eq!((shows("0.gs"), shows("1.gs")), (Some(off.to_vec()), Some(new.to_vec())));
        // A board that the cabinet is not said to have gets its states when the game talks to it.
        assert!(!rig.service("led15070").has("2.fet"));
    }
}
