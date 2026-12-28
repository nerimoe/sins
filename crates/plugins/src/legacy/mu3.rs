//! `mu3io` DLLs of O.N.G.E.K.I.: buttons, menu, side and lever.

use dllhost::Arg;
use srs_plugin::{Ctx, Result};
use srs_sega::games::{Cabinet, Lever, Mu3, Mu3Led};

use super::Io;

const OPBTN_TEST: u8 = 0x01;
const OPBTN_SERVICE: u8 = 0x02;
const OPBTN_COIN: u8 = 0x04;
/// As many bytes as the DLL may read of the colors of a board: 61 lights.
const BOARD_BYTES: usize = 61 * 3;

/// The DLL is set up right away, whatever the game: it may need that for the other things it does,
/// such as reading cards. Buttons and the lever go to the game once there is `mu3`.
pub fn attach(io: Io, ctx: Ctx) -> Result<()> {
    io.start("poll", "init")?;
    let has_lever = io.has("get_lever");
    // By the names of the cabinet, whatever board its controls are on.
    let poll = io.clone();
    ctx.when(move |ctx, (cabinet, mu3): (Cabinet, Mu3)| {
        let io = poll.clone();
        let op = [cabinet.test("mu3io")?, cabinet.service("mu3io")?];
        let coin_switch = cabinet.coin("mu3io")?;
        let mut buttons = mu3.buttons("mu3io")?;
        let lever = Lever(mu3.interface.state_as("lever", "mu3io")?);
        let io = io.clone();
        ctx.spawn("poll", move |stop| {
            let mut last = None;
            io.poll_loop(stop, || {
                if io.hr("poll", &mut []).is_none_or(|hr| hr < 0) {
                    return;
                }
                let (mut now_op, mut now_left, mut now_right, mut now_lever) =
                    ([0u8], [0u8], [0u8], [0u8; 2]);
                io.call("get_opbtns", &mut [Arg::Out(&mut now_op)]);
                io.call("get_gamebtns", &mut [Arg::Out(&mut now_left), Arg::Out(&mut now_right)]);
                io.call("get_lever", &mut [Arg::Out(&mut now_lever)]);
                let op_bits = now_op[0] & (OPBTN_TEST | OPBTN_SERVICE);
                let now = (
                    op_bits,
                    now_op[0] & OPBTN_COIN != 0,
                    now_left[0],
                    now_right[0],
                    i16::from_le_bytes(now_lever),
                );
                if last == Some(now) {
                    return;
                }
                let (op_bits, coin, now_left, now_right, now_lever) = now;
                // The coin switch, as long as the DLL holds it: it is a coin when it closes.
                if last.is_none_or(|prev| prev.1 != coin) {
                    coin_switch.set(coin);
                }
                if last.is_none_or(|prev| prev.0 != op_bits) {
                    op[0].set(op_bits & OPBTN_TEST != 0);
                    op[1].set(op_bits & OPBTN_SERVICE != 0);
                }
                if last.is_none_or(|prev| prev.2 != now_left || prev.3 != now_right) {
                    let mask = (now_left as u32 & 0x07)
                        | ((now_right as u32 & 0x07) << 3)
                        | (((now_left as u32 >> 3) & 1) << 6)
                        | (((now_right as u32 >> 3) & 1) << 7)
                        | (((now_left as u32 >> 4) & 1) << 8)
                        | (((now_right as u32 >> 4) & 1) << 9);
                    buttons.set(mask);
                }
                if has_lever && last.is_none_or(|prev| prev.4 != now_lever) {
                    lever.set(now_lever);
                }
                last = Some(now);
            });
        })
    })?;

    // Board 0 to the DLL is the light board of the cabinet, and board 1 the lights of the six
    // buttons, which the cabinet has on its IO board.
    if io.has("led_set_colors") && io.init("led_init").is_ok() {
        let show = |io: &Io, board, colors: &[u8]| {
            let mut colors = colors[..colors.len().min(BOARD_BYTES)].to_vec();
            colors.resize(BOARD_BYTES, 0);
            io.call("led_set_colors", &mut [Arg::Int(board), Arg::In(&colors)]);
        };
        let of_board = io.clone();
        ctx.when(move |_, boards: Mu3Led| {
            let io = of_board.clone();
            boards.on_updated(move |_, leds| show(&io, 0, leds.as_flattened()))?;
            Ok(())
        })?;
        let of_buttons = io.clone();
        ctx.when(move |_, mu3: Mu3| {
            let io = of_buttons.clone();
            mu3.on_button_lights(move |lights| show(&io, 1, lights.as_flattened()))?;
            Ok(())
        })?;
    }

    ctx.log("attached as mu3io");
    Ok(())
}
