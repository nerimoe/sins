//! The touch slider that CHUNITHM has (board 15330): its touch cells and its lights, as the
//! board has them. How the cells lie in a cabinet is for the plugin of its game to say.

use sins_plugin::command::Handlers;
use sins_plugin::control::Control;
use sins_plugin::{config, Ctx, Export, Flow, MergeMode, Result};
use sins_sega::{self as builtin, SLIDER_CELLS};

use super::Emulator;

/// What the slider says about itself, as segatools has it.
const BOARD_INFO: &[u8; 16] = b"15330   \xA006712\xFF\x90";

pub struct Slider;

config! {
    #[name(en = "Slider (emulated)", zh = "滑条（模拟）", ja = "スライダー（エミュレート）")]
    #[doc(
        en = "The touch slider of CHUNITHM that the game talks to, emulated by sins. Inputs from the keyboard and other plugins reach the game through it.",
        zh = "游戏所连接的中二节奏触摸滑条，由 sins 模拟。键盘等插件的输入经由它送给游戏。",
        ja = "ゲームが接続する CHUNITHM のタッチスライダー。sins がエミュレートします。キーボードなどのプラグインの入力は、これを経由してゲームに届きます。",
    )]
    pub struct Settings {}
}

impl Emulator for Slider {
    const NAME: &'static str = "slider";
    const CATEGORY: sins_plugin::Category = sins_sega::category::INPUT;
    const PLUGIN: &'static str = "emulate.slider";
    type Device = builtin::Slider;
    type Config = Settings;

    fn init(_ctx: Ctx, commands: Handlers, svc: Export, _: Settings) -> Result<()> {
        let touch = svc.state("touch", MergeMode::Max)?;
        // Each cell by itself, counted as the board reports them.
        let mut each = Vec::with_capacity(SLIDER_CELLS);
        for n in 1..=SLIDER_CELLS {
            let name = format!("cell.{n}");
            let state = svc.state(&name, MergeMode::Max)?;
            svc.describe(
                &name,
                &Control::pressure()
                    .advanced()
                    .group("slider")
                    .group_texts(&[("en", "Slider"), ("zh", "滑条"), ("ja", "スライダー")])
                    .order(n as u16)
                    .text("en", &format!("Slider cell {n}"), "")
                    .text("zh", &format!("滑条第 {n} 格"), "")
                    .text("ja", &format!("スライダー セル {n}"), ""),
            )?;
            commands.refresh_on(&state)?;
            each.push(state);
        }
        let lights = svc.state("slider.lights", MergeMode::Latest)?;
        commands.refresh_on(&touch)?;
        let snapshots = commands.snapshot_publisher();
        commands.on_command(move |cmd| {
            match cmd.opcode {
                builtin::Slider::REPORT => {
                    let mut cells = [0u8; SLIDER_CELLS];
                    touch.value(|data| {
                        if let Some(data) = data {
                            for (cell, &pressure) in cells.iter_mut().zip(data) {
                                *cell = pressure;
                            }
                        }
                    });
                    // With what sets a cell by itself, the harder one counts.
                    for (cell, state) in cells.iter_mut().zip(&each) {
                        let alone =
                            state.value(|data| data.and_then(|d| d.first().copied()).unwrap_or(0));
                        *cell = (*cell).max(alone);
                    }
                    cmd.reply(&cells);
                }
                // Brightness, then the colors.
                0x02 => {
                    if let Some(colors) = cmd.data.get(1..) {
                        lights.set(colors);
                    }
                }
                0x03 | 0x04 | 0x09 | 0x0A | 0x10 => {}
                0xF0 => {
                    let mut info = [0u8; 32];
                    info[..BOARD_INFO.len()].copy_from_slice(BOARD_INFO);
                    cmd.reply(&info);
                }
                _ => return Flow::Continue,
            }
            cmd.keep();
            Flow::Stop
        })?;
        snapshots.publish();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::host::test::TestDevices as _;
    use sins_sega::Slider as Touch;

    use super::*;
    use crate::emulate::test::Rig;
    use crate::frame::slider::{frames, request, Slider as Frame};

    #[test]
    fn reports_the_hardest_touch_of_all_plugins() {
        let rig = Rig::new("slider", "", Frame::new);
        let touch = rig.service_as::<Touch>().touch().unwrap();
        let mut cells = [0u8; SLIDER_CELLS];
        cells[0] = 40;
        touch.set(&cells);
        let (_, other) = rig.plugin_using("other", &["slider"]);
        let other = other.service_as::<Touch>().unwrap().touch().unwrap();
        cells[0] = 10;
        cells[31] = 128;
        other.set(&cells);

        let info = rig.device.process(&request(0xF0, &[]));
        assert_eq!(frames(&info)[0].1[..16], *BOARD_INFO);
        rig.device.process(&request(0x03, &[]));
        let mut out = [0u8; 256];
        let n = sins_plugin::device::RawDevice::on_read(&rig.device, &mut out).unwrap();
        let report = &frames(&out[..n])[0];
        assert_eq!(report.0 as u32, builtin::Slider::REPORT);
        assert_eq!((report.1[0], report.1[1], report.1[31]), (40, 0, 128));
    }

    #[test]
    fn a_cell_is_pressed_alone_and_the_harder_touch_counts() {
        let rig = Rig::new("slider", "", Frame::new);
        let slider = rig.service_as::<Touch>();
        let _first = slider.cell(1).unwrap();
        _first.set(&[100]);
        let _last = slider.cell(32).unwrap();
        _last.set(&[50]);
        let all = slider.touch().unwrap();
        let mut touch = [0u8; SLIDER_CELLS];
        touch[28..30].fill(70);
        all.set(&touch);
        let _harder = slider.cell(29).unwrap();
        _harder.set(&[90]);
        rig.device.process(&request(0x03, &[]));
        let mut out = [0u8; 256];
        let n = sins_plugin::device::RawDevice::on_read(&rig.device, &mut out).unwrap();
        let cells = &frames(&out[..n])[0].1;
        // Cell `n` is byte `n - 1` of what the board reports.
        assert_eq!((cells[0], cells[31]), (100, 50));
        assert_eq!(cells[1..28], [0; 27]);
        // With what sets all cells at once, the harder one counts.
        assert_eq!(cells[28..30], [90, 70]);
    }

    #[test]
    fn lights_reach_plugins() {
        let rig = Rig::new("slider", "", Frame::new);
        let log = rig.record("slider", &["slider.lights"]);
        let mut payload = vec![0x28];
        payload.extend((0..96).map(|i| i as u8));
        assert!(rig.device.process(&request(0x02, &payload)).is_empty());
        assert_eq!(rig.recorded(&log)[0].1, payload[1..]);
    }

    #[test]
    fn slider_scan_mirror_tracks_scan_start_stop_and_touches() {
        use std::sync::{Arc, Mutex};
        use std::time::{Duration, Instant};

        use bus::{MirrorKind, MirrorSink, ShmMirrorSpec, MAX_MIRROR_SLOTS};
        use sins_plugin::command::{serve_mux, Commands, Dispatcher, Mux};

        type Slots = [Option<(u8, Vec<u8>)>; MAX_MIRROR_SLOTS];
        #[derive(Default)]
        struct Sink(Mutex<Slots>);
        impl MirrorSink for Sink {
            fn set_active(&self, _active: bool) {}
            fn set_slot(&self, slot: usize, spec: Option<&ShmMirrorSpec>, data: Option<&[u8]>) {
                self.0.lock().unwrap()[slot] = spec.zip(data).map(|(s, d)| (s.kind, d.to_vec()));
            }
        }

        let t = crate::host::test::TestBus::new("");
        let (_fp, frame_ctx) = t.plugin_with("frame.slider", &["frame.slider"], &[]);
        let dev = frame_ctx
            .register_transport(
                "slider",
                &sins_plugin::device::Transport::Serial { port: 1, baud_rate: 115200 },
            )
            .unwrap();
        let sink = Arc::new(Sink::default());
        t.bus
            .find_device("slider")
            .unwrap()
            .attach_mirror_sink(Arc::downgrade(&sink) as std::sync::Weak<dyn MirrorSink>);
        let disp = Dispatcher::provide(frame_ctx, "frame.slider", &[]).unwrap();
        let raw = crate::frame::slider::Slider::attach(disp, dev).unwrap();
        dev.claim(raw).unwrap();

        let (_mp, mux_ctx) = t.plugin_with("mux.slider", &["mux.slider"], &["frame.slider"]);
        serve_mux(
            mux_ctx,
            "mux.slider",
            Commands::new(mux_ctx.service("frame.slider").unwrap()).unwrap(),
        )
        .unwrap();
        let (_ep, emu_ctx) = t.plugin_with("emulate.slider", &["slider"], &["mux.slider"]);
        let cmds = emu_ctx.service_as::<Mux<builtin::Slider>>().unwrap();
        Slider::init(emu_ctx, (*cmds).clone(), emu_ctx.provide("slider").unwrap(), Settings {})
            .unwrap();

        let (_, test_ctx) = t.plugin_with("tester", &[], &["slider"]);
        let touch = test_ctx.service_as::<Touch>().unwrap().touch().unwrap();
        let raw_dev = t.bus.find_device("slider").unwrap().raw().unwrap();

        let wait_stream = |pred: &dyn Fn(Option<&[u8]>) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                let found = sink.0.lock().unwrap().iter().find_map(|s| {
                    s.as_ref()
                        .filter(|(k, _)| *k == MirrorKind::SerialStream as u8)
                        .map(|(_, d)| d.clone())
                });
                if pred(found.as_deref()) {
                    return found;
                }
                assert!(Instant::now() < deadline, "timed out waiting for slider stream slot");
                std::thread::sleep(Duration::from_millis(2));
            }
        };

        // Initially not scanning -> SerialStream slot is empty; WriteBehind slot is active.
        wait_stream(&|s| s.is_none());
        assert_eq!(raw_dev.on_open(), 0);
        assert_eq!(raw_dev.on_write(&request(0x03, &[])), 0); // scan_start
        let body = wait_stream(&|s| s.is_some()).unwrap();
        assert_eq!(&body[..4], &[0xFF, 0x01, 32, 0]);

        let mut cells = [0u8; SLIDER_CELLS];
        cells[0] = 99;
        touch.set(&cells);
        wait_stream(&|s| s.is_some_and(|b| b.get(3) == Some(&99)));

        // Write-behind 0x02 updates slider.lights via `on_write_behind`.
        let mut led_payload = vec![0x28];
        led_payload.extend([7u8; 96]);
        let lights_state = test_ctx.service("slider").unwrap().state("slider.lights").unwrap();
        assert_eq!(raw_dev.on_write_behind(&request(0x02, &led_payload)), 0);
        let deadline = Instant::now() + Duration::from_millis(500);
        while !lights_state.value(|v| v.is_some_and(|b| b == vec![7u8; 96])) {
            assert!(Instant::now() < deadline, "write-behind did not update slider.lights");
            std::thread::sleep(Duration::from_millis(2));
        }

        // scan_stop clears SerialStream slot.
        assert_eq!(raw_dev.on_write(&request(0x04, &[])), 0);
        wait_stream(&|s| s.is_none());
    }
}
