//! Samples of what goes between srs and plugins, and between plugins, as text and as bytes: the
//! side of srs. `srs_plugin::samples` says what they are for and how they are kept; the files are
//! with the SDK, in `samples` of `srs-plugin` and of `srs-sega`.

use std::ffi::{c_void, CString};
use std::path::{Path, PathBuf};

use bus::wire;
use bus::{MirrorEvent, MirrorKind, RefTransform, Transport};
use srs_plugin::abi;
use srs_plugin::control::Control;
use srs_plugin::{MergeMode, RefTransform as Said};
use srs_sega::{Card, CardEvent, Exchange};
use winhook::toml::TomlValue;

use crate::host::test::TestBus;
use crate::host::{read_device, read_mirror, read_transform, write_transform};
use crate::loader::Unknown;

fn path(of: &str, name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(of).join("samples").join(name)
}

/// The sample `name` of the crate `of`.
fn read(of: &str, name: &str) -> String {
    let text = std::fs::read_to_string(path(of, name)).unwrap_or_else(|e| panic!("{name}: {e}"));
    text.replace("\r\n", "\n")
}

/// The sample `name` is what is written now, `now`. What srs writes in lines of fields may get
/// more fields at the end of a line, so that much may be more than the sample has.
fn written(of: &str, name: &str, now: &str) {
    if std::env::var_os("SRS_WRITE").is_some() {
        std::fs::create_dir_all(path(of, "")).unwrap();
        std::fs::write(path(of, name), now).unwrap();
    }
    let was = read(of, name);
    let same = |(was, now): (&str, &str)| {
        now.strip_prefix(was).is_some_and(|more| more.is_empty() || more.starts_with('\t'))
    };
    let lines = was.lines().count() == now.lines().count();
    assert!(lines && was.lines().zip(now.lines()).all(same), "{name} is written otherwise now");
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

const SDK: &str = "srs-plugin";

#[test]
fn what_a_plugin_says_of_itself_is_read_as_the_sample_has_it() {
    let read = crate::manifest::read(&read(SDK, "manifest.toml")).unwrap();
    assert_eq!(read.unknown, Vec::<String>::new());
    assert_eq!((read.name.as_str(), read.version.as_str()), ("example", "1.2.0"));
    assert_eq!(read.update_url, "https://example.com/update.json");
    assert_eq!((read.min_srs.as_str(), read.resident), ("1.0.0", true));
    assert_eq!(
        (read.games.join(" "), read.provides.join(" ")),
        ("SDEZ SDHD".into(), "example raw.*".into())
    );
    assert_eq!((read.uses.join(" "), read.category.order), ("nfc mux.nfc".into(), 30));
    assert_eq!(read.game_files, ["exe Sinmai.exe\nargs -a \"b\"\n"]);
    let texts: Vec<(&str, &str)> =
        read.category.texts.iter().map(|(lang, name)| (lang.as_str(), name.as_str())).collect();
    assert_eq!(texts, [("en", "Lights"), ("zh", "灯光")]);

    let text = |value: &str| Some(TomlValue::Str(value.into()));
    let list = TomlValue::Array(vec![TomlValue::Str("a, b".into()), TomlValue::Str("]".into())]);
    let want = [
        ("", crate::config::SECTION, None),
        ("port", abi::VALUE_STR, text("COM5")),
        ("count", abi::VALUE_INT, Some(TomlValue::Int(3))),
        ("token", abi::VALUE_STR, None),
        ("names", abi::VALUE_LIST, Some(list)),
        ("on", abi::VALUE_BOOL, Some(TomlValue::Bool(true))),
        ("keyboard", crate::config::SECTION, None),
        ("keyboard.test", abi::VALUE_STR, text("F1")),
    ];
    let settings = &read.settings;
    assert_eq!(settings.len(), want.len());
    for (setting, (key, kind, default)) in settings.iter().zip(want) {
        assert_eq!((setting.key.as_str(), setting.kind, &setting.default), (key, kind, &default));
    }
    let said = |n: usize| {
        let texts = settings[n].texts.iter();
        texts.map(|t| format!("{}: {} / {}", t.lang, t.name, t.doc)).collect::<Vec<_>>()
    };
    assert_eq!(said(0), ["en: Example / Shows \"how\".\nIn two lines."]);
    assert_eq!(said(1), ["en: Port / Where it is.", "zh: 端口 / 在哪里。"]);
    use srs_plugin::settings::Level;
    let (count, token) = (&settings[2], &settings[3]);
    assert_eq!((count.range, count.level, count.secret), ((1, 8), Level::Advanced, false));
    assert_eq!((token.level, token.secret), (Level::Hidden, true));
    assert_eq!((settings[1].level, settings[1].secret), (Level::Normal, false));
}

#[test]
fn what_a_plugin_says_of_devices_is_read_as_the_samples_have_it() {
    let devices = read(SDK, "devices.txt");
    let device = |name: &str| read_device(&part(&devices, name));
    assert_eq!(device("virtual"), Ok(Transport::Virtual));
    assert_eq!(device("serial"), Ok(Transport::Serial { port: 4, baud_rate: 115_200 }));
    let path = r"\\?\hid#vid_0ca3&pid_0021#1".to_string();
    assert_eq!(device("hid"), Ok(Transport::Hid { path, report_len: 64, period_us: 1000 }));
    assert_eq!(device("ioctl"), Ok(Transport::Ioctl { path: r"\\.\columba".into() }));

    let mirrors = read(SDK, "mirrors.txt");
    let mirror = |name: &str| read_mirror(&part(&mirrors, name)).unwrap();
    let request = mirror("serial_req_reply");
    let framing = request.framing;
    assert_eq!((request.kind, request.code, request.exact_len), (MirrorKind::SerialReqReply, 0, 7));
    assert_eq!((request.key_bytes, request.key_mask), (vec![0x30, 0xff], vec![0xff, 0x0f]));
    let patches: Vec<[u8; 3]> =
        request.patches.iter().map(|p| [p.src_offset, p.dst_offset, p.len]).collect();
    assert_eq!(patches, [[1, 2, 3], [4, 5, 6]]);
    assert_eq!(
        (framing.mode, framing.escape, framing.checksum),
        (bus::FramingMode::Delimited, bus::EscapeMode::Add, bus::ChecksumKind::NegSum)
    );
    assert_eq!(
        (framing.sync, framing.esc, framing.esc_arg, framing.include_sync),
        (0xe0, 0xd0, 1, true)
    );
    let rest = (framing.len_offset, framing.len_bias, framing.min_body_len, framing.checksum_start);
    assert_eq!(rest, (3, 4, 5, 1));
    assert_eq!(mirror("hid_read").kind, MirrorKind::HidRead);
    assert_eq!((mirror("ioctl").kind, mirror("ioctl").code), (MirrorKind::Ioctl, 0x22_0004));
    let stream = mirror("serial_stream");
    assert_eq!(
        (stream.kind, stream.code, stream.framing),
        (MirrorKind::SerialStream, 1000, framing)
    );
    let behind = mirror("write_behind");
    assert_eq!(
        (behind.kind, behind.key_bytes, behind.key_mask),
        (MirrorKind::WriteBehind, vec![1], vec![])
    );

    let transforms = read(SDK, "transforms.txt");
    let read: Vec<RefTransform> = transforms.lines().map(|l| read_transform(l).unwrap()).collect();
    let want = [
        RefTransform::Identity,
        RefTransform::BitRemap { src_len: 2, dst_len: 4, pairs: vec![(0, 2), (9, 31)].into() },
        RefTransform::IntConvert { offset: -32768, invert: true },
        RefTransform::IntConvert { offset: 5, invert: false },
    ];
    assert_eq!(read, want);
    // And srs says them of a reference as the plugin said them.
    let said: Vec<String> = read.iter().map(write_transform).collect();
    assert_eq!(said, transforms.lines().collect::<Vec<_>>());
}

unsafe extern "C" fn to_vec(user_data: *mut c_void, data: *const u8, len: usize) {
    (*user_data.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(data, len));
}

/// What srs says of the bus, as plugins read it: for a bus with all that there is to say.
#[test]
fn what_srs_says_of_the_bus_is_written_as_the_sample_has_it() {
    let t = TestBus::new("", "");
    let (_, raw) = t.plugin_with("raw", &["raw"], &[]);
    let service = raw.provide("raw").unwrap();
    let pin = service.state("switch.0.2", MergeMode::Or).unwrap();
    let pins = Control::button().advanced().group("pins").order(2).text("en", "Pin 0.2", "");
    service.describe("switch.0.2", &pins).unwrap();
    let _poll = service.hook("poll").unwrap();

    let (_, game) = t.plugin_with("game", &["game"], &["raw"]);
    let buttons = game.provide("game").unwrap();
    let pairs = vec![srs_plugin::BitMap { src_bit: 0, dst_bit: 2 }];
    let bits = Said::BitRemap { src_len: 1, dst_len: 1, pairs };
    let button = Control::button().group("1P").text("en", "Button 1", "Main");
    let target = game.service("raw").unwrap();
    buttons.control("btn\t1", target.target("switch.0.2"), bits, button).unwrap();

    let (_, user) = t.plugin_with("user", &[], &["game", "raw"]);
    let key = user.service("game").unwrap().state_as("btn\t1", "Key\\W").unwrap();
    key.set(&[1]);
    let used = user.service("raw").unwrap();
    let _heard = used.state("switch.0.2").unwrap().subscribe(false, |_| {}).unwrap();
    used.hook("poll").unwrap().attach(|_| srs_plugin::Flow::Continue).unwrap();
    drop(pin);

    let said = |what: &str| {
        let (what, mut out) = (CString::new(what).unwrap(), Vec::new());
        let sink = (&raw mut out).cast::<c_void>();
        unsafe { (crate::host::api().graph)(user.as_raw(), what.as_ptr(), to_vec, sink) };
        String::from_utf8(out).unwrap()
    };
    let parts = ["services", "members", "members raw", "connections", "listeners"];
    let now: Vec<(&str, String)> = parts.iter().map(|what| (*what, said(what))).collect();
    written(SDK, "graph.txt", &joined(&now));
}

#[test]
fn what_srs_hands_a_plugin_is_written_as_the_samples_have_it() {
    let exports = vec!["aime_io_init".to_string(), "aime_io_nfc_poll".to_string()];
    let file = Unknown::for_test(r"C:\game\srs_plugins\old io.dll", exports);
    written(SDK, "loader-file.txt", &format!("{}\n", file.asked()));

    let list = vec![
        TomlValue::Str("a".into()),
        TomlValue::Int(7),
        TomlValue::Array(vec![TomlValue::Bool(false)]),
    ];
    let values = [
        ("bool", TomlValue::Bool(true)),
        ("int", TomlValue::Int(-2)),
        ("string", TomlValue::Str("COM5 端口".into())),
        ("list", TomlValue::Array(list)),
        ("empty list", TomlValue::Array(Vec::new())),
    ];
    let values: Vec<(&str, String)> =
        values.iter().map(|(name, value)| (*name, hex(&value.encode()))).collect();
    written(SDK, "setting-values.txt", &joined(&values));

    let event = MirrorEvent {
        slot_idx: 3,
        slot_name: "poll",
        kind: MirrorKind::SerialReqReply,
        code: 0x22_0004,
        write_behind: true,
        req: &[1, 2, 3],
        reply: &[0xaa, 0xbb],
    };
    written(SDK, "mirror-event.txt", &format!("{}\n", hex(&wire::mirror_event(&event))));
}

/// The bus has the numbers of the messages of a device, and of the kinds of mirrors, for itself:
/// they are those that plugins have.
#[test]
fn the_numbers_of_the_bus_are_those_of_plugins() {
    let messages = [
        (wire::OPEN, abi::DEVICE_OPEN),
        (wire::CLOSE, abi::DEVICE_CLOSE),
        (wire::WRITE, abi::DEVICE_WRITE),
        (wire::READ, abi::DEVICE_READ),
        (wire::IOCTL, abi::DEVICE_IOCTL),
        (wire::WRITE_BEHIND, abi::DEVICE_WRITE_BEHIND),
        (wire::MIRROR_EVENT, abi::DEVICE_MIRROR_EVENT),
        (wire::MIRROR_OVERFLOW, abi::DEVICE_MIRROR_OVERFLOW),
    ];
    assert!(messages.iter().all(|(bus, plugins)| bus == plugins));
    let mirrors = [
        (MirrorKind::None, abi::MIRROR_NONE),
        (MirrorKind::HidRead, abi::MIRROR_HID_READ),
        (MirrorKind::Ioctl, abi::MIRROR_IOCTL),
        (MirrorKind::SerialReqReply, abi::MIRROR_SERIAL_REQ_REPLY),
        (MirrorKind::SerialStream, abi::MIRROR_SERIAL_STREAM),
        (MirrorKind::WriteBehind, abi::MIRROR_WRITE_BEHIND),
    ];
    assert!(mirrors.iter().all(|(bus, plugins)| *bus as u32 == *plugins));
    let merges = [
        (bus::MergeMode::Highest, abi::MERGE_HIGHEST),
        (bus::MergeMode::Or, abi::MERGE_OR),
        (bus::MergeMode::Max, abi::MERGE_MAX),
        (bus::MergeMode::Latest, abi::MERGE_LATEST),
        (bus::MergeMode::Keyed, abi::MERGE_KEYED),
    ];
    assert!(merges.iter().all(|(bus, plugins)| *bus as u32 == *plugins));
}

/// What plugins say to each other of the hardware of SEGA, with what `srs-sega` has for it.
#[test]
fn what_plugins_say_of_cards_and_servers_is_as_the_samples_have_it() {
    const SEGA: &str = "srs-sega";
    let mut sector0 = [0u8; 64];
    sector0[..4].copy_from_slice(&[1, 2, 3, 4]);
    sector0[63] = 0xff;
    let mifare = Card::Mifare { uid: [1, 2, 3, 4, 0, 0, 0], uid_len: 4, sector0 };
    let idm = [1, 2, 3, 4, 5, 6, 7, 8];
    let felica = Card::Felica { idm, pmm: Some([9; 8]) };
    let plain = Card::Felica { idm, pmm: None };
    let event = CardEvent { source: 5, rev: 0x1_0000_0002, card: plain };
    let exchange = Exchange {
        at: "127.0.0.1:8080".parse().unwrap(),
        lead: Some("http://example.com/path".into()),
        request: b"GET /sys/servlet/PowerOn HTTP/1.1\r\n\r\n".to_vec(),
        response: b"HTTP/1.1 200 OK\r\n\r\nstat=1".to_vec(),
    };
    let now = joined(&[
        ("mifare", hex(&mifare.to_bytes())),
        ("felica", hex(&felica.to_bytes())),
        ("felica without pmm", hex(&plain.to_bytes())),
        ("card event", hex(&event.to_bytes())),
        ("exchange", hex(&exchange.encode())),
    ]);
    written(SEGA, "payloads.txt", &now);

    let sample = read(SEGA, "payloads.txt");
    let of = |name: &str| bytes(&part(&sample, name));
    assert_eq!(Card::from_bytes(&of("mifare")), Some(mifare));
    assert_eq!(Card::from_bytes(&of("felica")), Some(felica));
    assert_eq!(Card::from_bytes(&of("felica without pmm")), Some(plain));
    assert_eq!(CardEvent::from_bytes(&of("card event")), Some(event));
    assert_eq!(Exchange::decode(&of("exchange")), Some(exchange.clone()));
    assert_eq!(exchange.path(), "/sys/servlet/PowerOn");
}
