use dllhost::Arg;
use srs_plugin::{Ctx, Result};
use srs_sega::games::{Cabinet, Mai2, Mai2Led};

use super::Io;

const OPBTN_TEST: u8 = 0x01;
const OPBTN_SERVICE: u8 = 0x02;
const OPBTN_COIN: u8 = 0x04;

pub fn attach(io: Io, ctx: Ctx) -> Result<()> {
    io.start("poll", "init")?;
    let poll_io = io.clone();
    // By the names of the cabinet, whatever board its controls are on.
    ctx.when(move |ctx, (cabinet, mai2): (Cabinet, Mai2)| {
        let op = [cabinet.test("mai2io")?, cabinet.service("mai2io")?];
        let coin = cabinet.coin("mai2io")?;
        let mut buttons = mai2.buttons("mai2io")?;
        let io = poll_io.clone();
        ctx.spawn("poll", move |stop| {
            let mut last = None;
            io.poll_loop(stop, || {
                if io.hr("poll", &mut []).is_none_or(|hr| hr < 0) {
                    return;
                }
                let (mut now_op, mut now_p1, mut now_p2) = ([0u8], [0u8; 2], [0u8; 2]);
                io.call("get_opbtns", &mut [Arg::Out(&mut now_op)]);
                io.call("get_gamebtns", &mut [Arg::Out(&mut now_p1), Arg::Out(&mut now_p2)]);
                let (now_op, now_p1, now_p2) =
                    (now_op[0], u16::from_le_bytes(now_p1), u16::from_le_bytes(now_p2));
                // The coin switch is one of them: it is a coin when it closes.
                let op_bits = now_op & (OPBTN_TEST | OPBTN_SERVICE | OPBTN_COIN);
                let now = (op_bits, now_p1, now_p2);
                if last != Some(now) {
                    if last.is_none_or(|(op_was, ..)| op_was != op_bits) {
                        op[0].set(now_op & OPBTN_TEST != 0);
                        op[1].set(now_op & OPBTN_SERVICE != 0);
                        coin.set(now_op & OPBTN_COIN != 0);
                    }
                    if last.is_none_or(|(_, p1, p2)| p1 != now_p1 || p2 != now_p2) {
                        buttons.set((now_p1 as u32 & 0x1FF) | ((now_p2 as u32 & 0x1FF) << 9));
                    }
                    last = Some(now);
                }
            });
        })
    })?;

    // The lights of the cabinet, by its names: those on its light boards, and its lamps.
    let leds = [("fet", "led_set_fet_output"), ("dc", "led_dc_update"), ("gs", "led_gs_update")];
    let leds: Vec<_> = leds.into_iter().filter(|(_, f)| io.has(f)).collect();
    if !leds.is_empty() && io.init("led_init").is_ok() {
        let io = io.clone();
        ctx.when(move |_, boards: Mai2Led| {
            // Each board says what it shows by itself: the DLL takes the number of the board.
            for (board, of) in Mai2Led::BOARDS.into_iter().enumerate() {
                for &(what, function) in &leds {
                    let io = io.clone();
                    let state = boards.interface.state(&format!("led.{of}.{what}"))?;
                    state.subscribe(true, move |u| {
                        if let Some(colors) = u.data {
                            io.call(function, &mut [Arg::Int(board as _), Arg::In(colors)]);
                        }
                    })?;
                }
            }
            Ok(())
        })?;
    }
    if io.has("led_cam_set") {
        let io = io.clone();
        ctx.when(move |_, mai2: Mai2| {
            let io = io.clone();
            mai2.on_cam(move |lit| _ = io.call("led_cam_set", &mut [Arg::Int(lit.into())]))?;
            Ok(())
        })?;
    }
    if io.has("led_billboard_set") {
        let io = io.clone();
        ctx.when(move |_, mai2: Mai2| {
            let io = io.clone();
            mai2.on_billboard(move |lights| {
                for (board, rgb) in (0..).zip(lights) {
                    io.call("led_billboard_set", &mut [Arg::Int(board), Arg::In(rgb)]);
                }
            })?;
            Ok(())
        })?;
    }

    ctx.log("attached as mai2io");
    Ok(())
}
