//! Samples of what goes between srs and plugins, and between plugins, as text and as bytes: the
//! files in `samples`, each as one side writes it.
//!
//! A function that changes is another function to plugins built before, and srs sees that
//! ([`crate::interface`]). What is written in a text or in bytes changes without anything seeing
//! it. So each sample is written by one side, in a test that fails when the same would be
//! written otherwise now, and read by the other side, in a test that says what is read from it.
//! Here is the side of a plugin; `plugins::samples` has that of srs.
//!
//! When a test fails because something is written otherwise, `SRS_WRITE=1` in the environment
//! writes the samples anew (first those of srs, `cargo test -p plugins samples`, then these),
//! and what has changed in the files is what a plugin built before, or an srs before, gets
//! wrong. Before srs 1.0 that is all there is to it. After it, a sample stays as it was
//! released, with the test that reads it, and what is written now becomes a sample beside it.
//! A text only gets more, as new keys or as fields at the end of a line, and what is there keeps
//! what it means. So do bytes that say how long they are, or that are read no further than what
//! is known of them, such as a control descriptor. All other bytes stay as they are, such as a
//! card or the record of a command, which end where their last part ends: to say them otherwise
//! is to offer another member, under another name, beside the one that there is.

use std::path::{Path, PathBuf};

fn path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("samples").join(name)
}

/// The sample `name`.
fn read(name: &str) -> String {
    let text = std::fs::read_to_string(path(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
    text.replace("\r\n", "\n")
}

/// The sample `name` is what is written now, `now`: see the [module](self) if it is not.
fn written(name: &str, now: &str) {
    if std::env::var_os("SRS_WRITE").is_some() {
        std::fs::create_dir_all(path("")).unwrap();
        std::fs::write(path(name), now).unwrap();
    }
    assert_eq!(read(name), now, "{name} is written otherwise now");
}

/// Several things in one sample, each after a line `== <name>`.
fn joined(parts: &[(&str, String)]) -> String {
    parts
        .iter()
        .map(|(name, text)| format!("== {name}\n{}\n", text.trim_end_matches('\n')))
        .collect()
}

/// The part `name` of such a sample.
fn part(sample: &str, name: &str) -> String {
    let (_, rest) = sample
        .split_once(&format!("== {name}\n"))
        .unwrap_or_else(|| panic!("the sample has no {name}"));
    rest.split("\n== ").next().unwrap_or_default().trim_end().to_string()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len() / 2).map(|n| u8::from_str_radix(&hex[n * 2..n * 2 + 2], 16).unwrap()).collect()
}

mod tests {
    use super::*;
    use crate::command::CommandRecord;
    use crate::control::Control;
    use crate::device::{
        ChecksumKind, Declared, EscapeMode, FramingMode, MirrorKind, MirrorSpec, Transport,
        WireFraming,
    };
    use crate::graph::{self, MemberKind};
    use crate::manifest::Manifest;
    use crate::settings::{Raw, Setting};
    use crate::srs::{Answer, Patch, RegValue, Tables};
    use crate::{BitMap, MergeMode, RefTransform};

    #[test]
    fn what_a_plugin_says_of_itself_is_written_as_the_sample_has_it() {
        let mut count = Setting::new("count", Some(3u8)).advanced();
        count.range = (1, 8);
        let manifest = Manifest {
            name: "example".into(),
            version: "1.2.0".into(),
            update_url: "https://example.com/update.json".into(),
            min_srs: "1.0.0".into(),
            games: vec!["SDEZ".into(), "SDHD".into()],
            provides: vec!["example".into(), "raw.*".into()],
            uses: vec!["nfc".into(), "mux.nfc".into()],
            resident: true,
            game_files: vec!["exe Sinmai.exe\nargs -a \"b\"\n".into()],
            category: Some((
                30,
                vec![("en".into(), "Lights".into()), ("zh".into(), "灯光".into())],
            )),
            settings: vec![
                Setting::section("").text("en", "Example", "Shows \"how\".\nIn two lines."),
                Setting::new("port", Some("COM5".to_string()))
                    .text("en", "Port", "Where it is.")
                    .text("zh", "端口", "在哪里。"),
                count,
                Setting::new::<String>("token", None).secret().hidden(),
                Setting::new("names", Some(vec!["a, b".to_string(), "]".to_string()])),
                Setting::new("on", Some(true)),
                Setting::section("keyboard").text("en", "Keys", ""),
                Setting::new("keyboard.test", Some("F1".to_string())),
            ],
        };
        written("manifest.toml", &manifest.text());
    }

    fn framing() -> WireFraming {
        WireFraming {
            mode: FramingMode::Delimited,
            sync: 0xe0,
            escape: EscapeMode::Add,
            esc: 0xd0,
            esc_arg: 1,
            include_sync: true,
            len_offset: 3,
            len_bias: 4,
            min_body_len: 5,
            checksum: ChecksumKind::NegSum,
            checksum_start: 1,
        }
    }

    #[test]
    fn what_a_plugin_says_of_devices_is_written_as_the_samples_have_it() {
        let hid = r"\\?\hid#vid_0ca3&pid_0021#1".to_string();
        let devices = [
            ("virtual", Transport::Virtual.spec()),
            ("serial", Transport::Serial { port: 4, baud_rate: 115_200 }.spec()),
            ("hid", Transport::Hid { path: hid, report_len: 64, period_us: 1000 }.spec()),
            ("ioctl", Transport::Ioctl { path: r"\\.\columba".into() }.spec()),
        ];
        written("devices.txt", &joined(&devices));

        let request = MirrorSpec::serial_req(framing(), &[0x30, 0xff], &[0xff, 0x0f])
            .with_exact_len(7)
            .with_patch(1, 2, 3)
            .with_patch(4, 5, 6);
        let mirrors = [
            ("serial_req_reply", request.text()),
            ("hid_read", MirrorSpec::hid_read().text()),
            ("ioctl", MirrorSpec::ioctl(0x22_0004).text()),
            ("serial_stream", MirrorSpec::serial_stream(framing(), 1000).text()),
            ("write_behind", MirrorSpec::write_behind(framing(), &[1], &[]).text()),
        ];
        written("mirrors.txt", &joined(&mirrors));

        let pairs = vec![BitMap { src_bit: 0, dst_bit: 2 }, BitMap { src_bit: 9, dst_bit: 31 }];
        let transforms = [
            RefTransform::Identity,
            RefTransform::BitRemap { src_len: 2, dst_len: 4, pairs },
            RefTransform::IntConvert { offset: -32768, invert: true },
            RefTransform::IntConvert { offset: 5, invert: false },
        ];
        let lines: Vec<String> = transforms.iter().map(RefTransform::text).collect();
        written("transforms.txt", &format!("{}\n", lines.join("\n")));
    }

    /// What plugins say to each other with what the SDK has for it. Each is written as the
    /// sample has it, and read from the sample as what it was.
    #[test]
    fn what_plugins_say_to_each_other_is_as_the_samples_have_it() {
        let control = Control::axis()
            .advanced()
            .group("1P")
            .order(3)
            .text("en", "Lever", "Cabinet lever")
            .text("zh", "摇杆", "")
            .group_text("en", "Player 1");
        let command = CommandRecord {
            opcode: 0x42,
            unit: 1,
            addr: 8,
            status: 0,
            answered: true,
            mirrored: false,
            request: &[1, 2, 3],
            reply: &[0xaa, 0xbb],
        };
        let mut tables = Tables::default();
        tables.push("paths", r"Y:\ C:\game\amfs");
        tables.push("paths", r"E:\ D:\data");
        tables.push("registry", r"HKLM\SOFTWARE\x\name dword 1");
        let patch = Patch {
            module: "chusan App.exe".into(),
            at: 0x1_2345,
            patch: "freeplay".into(),
            bytes: vec![0x90, 0x90],
            before: vec![vec![0x74, 0x05], vec![0xeb, 0x05]],
        };
        let key = r"HKLM\SOFTWARE\some key";
        let lines = [
            Answer::Number(7).line("amdaemon.dll", "getVersion"),
            Answer::Path(r"Y:\".into()).line("amdaemon.dll", "getPath"),
            Answer::Fill("ACA1".into()).line("kernel32.dll", "GetName"),
            RegValue::Dword(1).line(key, "count"),
            RegValue::Text("a text".into()).line(key, "100% name"),
            RegValue::Binary(vec![1, 0xab]).line(key, "bytes"),
            RegValue::Void.line(key, "void"),
            RegValue::Tree.line(key, "*"),
            patch.line(),
        ];
        let led = Declared::new("led_1p", Some(Transport::Serial { port: 21, baud_rate: 115_200 }));
        let declared = [
            Declared::new("nfc", Some(Transport::Serial { port: 4, baud_rate: 38_400 })),
            led.kind("led15070"),
            Declared::new(
                "io4",
                Some(Transport::Hid { path: "x".into(), report_len: 64, period_us: 1000 }),
            ),
            Declared::new("columba", Some(Transport::Ioctl { path: r"\\.\columba".into() })),
            Declared::new("vfd", None),
        ];
        let declared_lines: Vec<String> = declared.iter().map(Declared::line).collect();
        let answer = crate::web::Response::json("{}").status(404);
        let now = joined(&[
            ("control", hex(&control.encode())),
            ("command", hex(&command.to_bytes())),
            ("tables", String::from_utf8(tables.encode()).unwrap()),
            ("srs", lines.join("\n")),
            ("devices", declared_lines.join("\n")),
            ("response", hex(&answer.encode())),
        ]);
        written("payloads.txt", &now);

        let sample = read("payloads.txt");
        assert_eq!(Control::decode(&bytes(&part(&sample, "control"))), Some(control));
        let record = bytes(&part(&sample, "command"));
        assert_eq!(CommandRecord::from_bytes(&record), Some(command));
        assert_eq!(Tables::decode(part(&sample, "tables").as_bytes()), tables);
        let read: Vec<Declared> =
            part(&sample, "devices").lines().filter_map(Declared::parse).collect();
        assert_eq!(read, declared);
    }

    /// A request as `http` hands it to plugins: this one is written by hand, as `http` is what
    /// writes them.
    #[test]
    fn a_request_is_read_as_http_hands_it_on() {
        let request =
            b"POST /api/x?a=1&b=2 HTTP/1.1\r\nHost: localhost\r\nx-srs-peer: local\r\n\r\nbody";
        let read = crate::web::Request::parse(request).unwrap();
        assert_eq!((read.method, read.path, read.query), ("POST", "/api/x", "a=1&b=2"));
        assert_eq!((read.header("HOST"), read.body), (Some("localhost"), &b"body"[..]));
        assert!(read.is_local());
    }

    #[test]
    fn what_srs_says_of_the_bus_is_read_as_the_sample_has_it() {
        let sample = read("graph.txt");
        let services = graph::read_services(&part(&sample, "services"));
        let names: Vec<(&str, &str)> =
            services.iter().map(|s| (s.name.as_str(), s.provider_name.as_str())).collect();
        assert_eq!(names, [("game", "game"), ("raw", "raw")]);
        assert_eq!(services[1].provider_id, 0);

        let members = graph::read_members(&part(&sample, "members"));
        let button = members.iter().find(|m| m.name == "btn\t1").expect("a name with a tab in it");
        assert_eq!((button.service.as_str(), button.kind), ("game", MemberKind::State));
        assert_eq!(button.merge_mode, Some(MergeMode::Or));
        assert_eq!(button.ref_target, Some(("raw".into(), "switch.0.2".into())));
        let pairs = vec![BitMap { src_bit: 0, dst_bit: 2 }];
        let bits = RefTransform::BitRemap { src_len: 1, dst_len: 1, pairs };
        assert_eq!(button.transform, Some(bits));
        assert_eq!(button.control().map(|c| c.group), Some("1P".into()));
        let pin = members.iter().find(|m| m.name == "switch.0.2").unwrap();
        assert_eq!((pin.ref_target.clone(), pin.transform.clone()), (None, None));
        let hook = members.iter().find(|m| m.name == "poll").unwrap();
        assert_eq!(
            (hook.kind, hook.merge_mode, hook.descriptor.len()),
            (MemberKind::Hook, None, 0)
        );
        let one = graph::read_members(&part(&sample, "members raw"));
        assert!(one.len() == 2 && one.iter().all(|m| m.service == "raw"));

        let connections = graph::read_connections(&part(&sample, "connections"));
        let said: Vec<(u32, &str, &str, &str, &str)> = connections
            .iter()
            .map(|c| {
                let (via, member) = (c.via_service.as_str(), c.via_member.as_str());
                (c.plugin_id, c.plugin_name.as_str(), via, member, c.label.as_str())
            })
            .collect();
        assert_eq!(said, [(2, "user", "game", "btn\t1", "Key\\W")]);

        let listeners = graph::read_listeners(&part(&sample, "listeners"));
        let said: Vec<(&str, &str, &str)> = listeners
            .iter()
            .map(|l| (l.plugin_name.as_str(), l.service.as_str(), l.member.as_str()))
            .collect();
        assert_eq!(said, [("user", "raw", "poll"), ("user", "raw", "switch.0.2")]);
    }

    #[test]
    fn what_srs_hands_a_plugin_is_read_as_the_samples_have_it() {
        // The file that a loader is asked about.
        let file = crate::File::parse(&read("loader-file.txt"));
        assert_eq!(file.path(), Path::new(r"C:\game\srs_plugins\old io.dll"));
        assert_eq!(file.exports(), ["aime_io_init", "aime_io_nfc_poll"]);

        // The values of settings.
        let sample = read("setting-values.txt");
        let value = |name: &str| Raw::decode(&bytes(&part(&sample, name)));
        assert_eq!(value("bool"), Some(Raw::Bool(true)));
        assert_eq!(value("int"), Some(Raw::Int(-2)));
        assert_eq!(value("string"), Some(Raw::Str("COM5 端口".into())));
        let list = vec![Raw::Str("a".into()), Raw::Int(7), Raw::List(vec![Raw::Bool(false)])];
        assert_eq!(value("list"), Some(Raw::List(list)));
        assert_eq!(value("empty list"), Some(Raw::List(Vec::new())));

        // What the game side answered from a mirror, after the first byte of the message.
        let event = bytes(read("mirror-event.txt").trim());
        assert_eq!(event[0], crate::abi::DEVICE_MIRROR_EVENT);
        let event = crate::device::mirror_event(&event[1..]).unwrap();
        assert_eq!((event.kind, event.write_behind), (MirrorKind::SerialReqReply, true));
        assert_eq!((event.code, event.slot_name), (0x22_0004, "poll"));
        assert_eq!((event.req, event.reply), (&[1u8, 2, 3][..], &[0xaau8, 0xbb][..]));
    }
}
