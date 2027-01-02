//! Built-in `patch` plugin: changes to the code of the game that the user turns on, made in
//! memory when the game starts (`Launch::on_program`). The files of the game stay as they are, and
//! sins has no patch of its own: what there is to turn on comes from patch files.
//!
//! A patch file is for one program of the game, in all its builds, and is called after it in
//! lower case: `chusanapp.exe.toml`. It is a list of patches:
//!
//! ```toml
//! [[patch]]
//! id = "two_channels"            # what the setting of the patch is called
//! name = "Two channels"          # what the user sees, or else the id
//! about = "Sound for speakers."
//!
//! [[patch.change]]
//! find    = "83 C4 04 85 C0 75 3F 68"
//! replace = "?? ?? ?? ?? ?? 90 90"
//! ```
//!
//! - `find` is what is there, in hex, with `??` for any byte. It has to be there once, or as often
//!   as `count` says, and all of these are changed.
//! - `replace` is what goes there, byte for byte below `find`: `??` is what stays, and so is all
//!   that it does not get to.
//! - `at` says where `find` is, for what nothing around it tells apart. It is where in the program
//!   as it is loaded, from its start, and not where in its file: copies of a build differ in how
//!   their files are laid out, and not in memory. Only a patch for one build can say so.
//! - `build`, of the patch, is the one that it is for: the `TimeDateStamp` of the program in hex,
//!   such as `6ad0af0b`. That is the same in every copy of a build, however it was unpacked, which
//!   the entry point is not.
//!
//! A patch may have a number for the user to choose, such as the seconds of a timer. `min` and `max`
//! of the patch say from where to where, and `##` in `replace` where it goes: a byte of it each,
//! the lowest first, all of one number next to each other. What `find` has there may be anything.
//!
//! ```toml
//! [[patch]]
//! id = "map_seconds"
//! name = "Time to choose a map"
//! min = 1
//! max = 127
//!
//! [[patch.change]]
//! find    = "6A 0A 6A ?? 8B CF E8"
//! replace = "?? ?? ?? ##"
//! ```
//!
//! Such a patch is made once the number is another than the file of the game has, and all else that
//! it changes is changed then, too.
//!
//! A patch that the game does not run without on a normal PC says `default = true`, or the number that
//! it is to have: it is so unless somebody says otherwise. A sins that does not know this key
//! leaves such a patch out, so the same patch without the key goes after it.
//!
//! A patch is made as a whole or not at all. Patches of one id are one patch, in several ways:
//! the first that fits counts. One with a key that is not known here is left out, and the others
//! count: it may be for a newer sins, and mean something else without that key.
//!
//! The files of one source are in a folder, and there can be many sources. In this order:
//! - `sins\patches`, next to the folder of the plugins, which is for those of the user;
//! - each folder in there, by name, for what one gets from others;
//! - each address of `[patch] url`, in the order they have there, which is that of
//!   github.com/nerimoe/sins-patches unless the user says otherwise. sins asks it for `<url>/<file>`
//!   for each program that it starts, once each time sins runs, and again when the page of the
//!   plugin says so. What comes is kept in `sins\patches\online`, a folder for each address. A
//!   game does not wait for it: it gets the patches that are there when it starts. Only where
//!   there is no patch file at all for a program, as the first time, it waits a few seconds.
//!
//! The programs are those that sins starts itself: with `launch` turned off, there are none to
//! patch, and the DLLs of a game are none.
//!
//! Each patch is a setting of `[patch.set]`, on or off or its number. What the user says there counts,
//! then what a plugin says (state `set`), then the `default` of the patch. Without any of them it
//! is as the file of the game has it: a patch that the file comes with stays, and can be turned
//! off as well. A patch that does not fit is not offered, and the log says why. A program that is
//! packed comes here as what it unpacks to (`crackproof.rs`).
//!
//! - Setting `url`, and `set.<program>_<id>` for each patch.
//! - State `set` (`MergeMode::Keyed`): how plugins need patches to be, one `<program>_<id> = <value>`
//!   per line, as in `[patch.set]`. Of several for one patch, that of the plugin loaded last counts.
//! - State `items`: what the page shows, one patch file per line,
//!   `<program>\t<patch file>\t<state>\t<note>`, the state being `none`, `ready`, `fetching` or
//!   `failed`, and the patch file where it is in the folder, or its address. State `folder`: where
//!   the patch files are.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use sins_plugin::launch::{Launch, Program};
use sins_plugin::settings::{Raw, Setting, Table};
use sins_plugin::sins::Sins;
use sins_plugin::web::{Http, Page, Response, WebUi};
use sins_plugin::{config, text, Ctx, MergeMode, Plugin, Result, State, Update, When};
use winhook::dprintf;

use crate::update::{http_get, Cancel};

/// Next to the folder of the plugins.
const FOLDER: &str = "patches";
/// In it, for what comes from the addresses.
const ONLINE: &str = "online";
/// The patch files that sins itself points to.
const PATCHES: &str = "https://raw.githubusercontent.com/nerimoe/sins-patches/main";
const MAX_FILE_BYTES: usize = 4 * 1024 * 1024;
/// How long a program waits for its first patch files.
const PATIENCE: Duration = Duration::from_secs(5);
/// Of a number in the code of a game.
const MAX_DIGITS: usize = 4;

/// What went as it should, or why it did not.
type Said<T> = std::result::Result<T, String>;

config! {
    #[name(en = "Patches", zh = "补丁", ja = "パッチ")]
    #[doc(
        en = "Changes to the code of the game, made in memory when it starts. The files of the game are not changed. Which patches there are is up to the patch files in the folder sins\\patches.",
        zh = "对游戏代码的修改，在游戏启动时写入内存，不改动游戏文件。有哪些补丁取决于 sins\\patches 文件夹中的补丁文件。",
        ja = "ゲームのコードへの変更。起動時にメモリ上で行い、ゲームのファイルは変更しません。使えるパッチは sins\\patches フォルダーのパッチファイルで決まります。",
    )]
    pub struct Settings {
        #[name(en = "Patch addresses", zh = "补丁地址", ja = "パッチのアドレス")]
        #[doc(
            en = "Addresses of folders of patch files on servers, each an https:// address. Each time sins starts, it gets the patch file of each program of the game from all of them, and the patches that fit are listed below. Where several have the same patch, the first counts, and files in sins\\patches come before all of them. An empty list: only those files are used.",
            zh = "服务器上存放补丁文件的目录地址，可以填写多个，须为 https:// 地址。sins 每次启动时从各地址取得游戏各程序对应的补丁文件，适用的补丁会列在下方。多处有同一个补丁时使用排在前面的，sins\\patches 中的文件优先于所有地址。设为空列表时只使用这些文件。",
            ja = "サーバー上のパッチファイルのフォルダーのアドレス。複数指定でき、いずれも https:// のアドレスに限ります。sins は起動のたびに、ゲームの各プログラムのパッチファイルをすべてのアドレスから取得し、適用できるパッチを以下に並べます。同じパッチが複数ある場合は先のものを使い、sins\\patches にあるファイルはどのアドレスよりも優先されます。空のリストなら、それらのファイルだけを使います。",
        )]
        url: Vec<String> = [PATCHES],
        #[name(en = "Patches", zh = "各补丁的设置", ja = "各パッチの設定")]
        #[doc(
            en = "Each patch of the patch files: on or off, or the number that it is to have. A patch that is not set here is as its plugin or patch file says, or else as the file of the game has it. Takes effect when the game starts again.",
            zh = "补丁文件中的各个补丁：开关，或补丁使用的数值。未在此设置的补丁以插件或补丁文件指定的为准，都没有指定时保持游戏文件中的原状。重新启动游戏后生效。",
            ja = "パッチファイルの各パッチのオン・オフ、またはパッチに使う数値。ここで設定しないパッチは、プラグインやパッチファイルの指定に従い、指定がなければゲームのファイルのままです。ゲームの再起動後に反映されます。",
        )]
        set: Table<Raw>,
    }
}

/// A program of the game as its file has it.
struct Image<'a> {
    timestamp: u32,
    /// Where each part is in memory, how much of it is in the file, and where.
    sections: Vec<(u32, u32, u32)>,
    bytes: &'a [u8],
}

impl<'a> Image<'a> {
    fn of(bytes: &'a [u8]) -> Option<Self> {
        let u16_at = |at: usize| Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
        let u32_at = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
        let pe = u32_at(0x3c)? as usize;
        if bytes.get(..2)? != b"MZ" || bytes.get(pe..pe + 4)? != b"PE\0\0" {
            return None;
        }
        let (count, optional) = (u16_at(pe + 6)? as usize, u16_at(pe + 20)? as usize);
        let timestamp = u32_at(pe + 8)?;
        let first = pe + 24 + optional;
        let section = |n: usize| {
            let at = first + n * 40;
            Some((u32_at(at + 12)?, u32_at(at + 16)?, u32_at(at + 20)?))
        };
        let sections = (0..count).map(section).collect::<Option<Vec<_>>>()?;
        Some(Self { timestamp, sections, bytes })
    }

    /// Where the file has `len` bytes that are at `at` of the program as it is loaded.
    fn place(&self, at: u32, len: usize) -> Option<Range<usize>> {
        let (start, _, raw) = self.sections.iter().find(|(start, size, _)| {
            *start <= at && u64::from(at) + len as u64 <= u64::from(*start) + u64::from(*size)
        })?;
        let from = (*raw + (at - *start)) as usize;
        Some(from..from + len)
    }

    /// What the file has there.
    fn at(&self, at: u32, len: usize) -> Option<&'a [u8]> {
        self.bytes.get(self.place(at, len)?)
    }

    /// Where the file has `pattern`, as places of the program as it is loaded.
    fn find(&self, pattern: &Pattern) -> Vec<u32> {
        // What is known for sure is looked for, and then the rest around it.
        let sure = longest(pattern);
        let bytes: Vec<u8> = pattern[sure.clone()].iter().copied().flatten().collect();
        let finder = memchr::memmem::Finder::new(&bytes);
        let mut found = Vec::new();
        for (start, size, raw) in &self.sections {
            let raw = *raw as usize;
            let end = (raw + *size as usize).min(self.bytes.len());
            let Some(section) = self.bytes.get(raw..end) else { continue };
            let mut from = 0;
            while let Some(at) = finder.find(&section[from..]).map(|at| from + at) {
                from = at + 1;
                let Some(first) = at.checked_sub(sure.start) else { continue };
                let Some(here) = section.get(first..first + pattern.len()) else { continue };
                if is_like(here, pattern) {
                    found.push(*start + first as u32);
                }
            }
        }
        found
    }
}

/// Bytes of which some may be any.
type Pattern = Vec<Option<u8>>;

/// The longest part of `pattern` that is not of any bytes.
fn longest(pattern: &Pattern) -> Range<usize> {
    let (mut best, mut start) = (0..0, 0);
    for end in 0..=pattern.len() {
        if pattern.get(end).copied().flatten().is_none() {
            if end - start > best.len() {
                best = start..end;
            }
            start = end + 1;
        }
    }
    best
}

fn is_like(bytes: &[u8], pattern: &Pattern) -> bool {
    bytes.iter().zip(pattern).all(|(byte, want)| want.is_none_or(|want| want == *byte))
}

/// Hex in which `??` is any byte.
fn pattern(text: &str) -> Option<Pattern> {
    let digits: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if digits.is_empty() || digits.len() % 2 != 0 {
        return None;
    }
    let digit = |c: u8| (c as char).to_digit(16).map(|digit| digit as u8);
    let byte = |pair: &[u8]| match pair {
        b"??" => Some(None),
        pair => Some(Some(digit(pair[0])? << 4 | digit(pair[1])?)),
    };
    digits.chunks(2).map(byte).collect()
}

/// One `[[patch.change]]`.
#[derive(Clone, Debug, PartialEq)]
struct Change {
    /// What is there without the patch and with it, of one length.
    off: Pattern,
    on: Pattern,
    /// Which of the bytes are the number of the patch: without it, `on` says nothing of them.
    number: Range<usize>,
    count: usize,
    at: Option<u32>,
}

/// Where a number goes: its first byte, and how many it has.
type Digits = (u32, usize);

/// Which bytes of `text`, which is in hex, are `##`, and `text` with `??` there.
fn number_in(text: &str) -> Said<(Range<usize>, String)> {
    let digits: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let Some(first) = digits.find('#') else { return Ok((0..0, digits)) };
    let len = digits[first..].bytes().take_while(|c| *c == b'#').count();
    let rest = digits.replacen(&"#".repeat(len), &"?".repeat(len), 1);
    if first % 2 != 0 || len % 2 != 0 || rest.contains('#') {
        return Err("the '##' of a number are whole bytes next to each other".to_string());
    }
    if len / 2 > MAX_DIGITS {
        return Err(format!("a number has at most {MAX_DIGITS} bytes"));
    }
    Ok((first / 2..(first + len) / 2, rest))
}

impl Change {
    fn of(table: &toml::Table, build: Option<u32>) -> Said<Self> {
        known_keys(table, &["find", "replace", "count", "at"])?;
        let text = |key: &str| text_of(table, key)?.ok_or(format!("a change has no '{key}'"));
        let bytes = |key: &str, hex: &str| {
            pattern(hex).ok_or(format!("'{key}' is not in hex: {}", hex.trim()))
        };
        let number = |key: &str| match table.get(key) {
            None => Ok(None),
            Some(value) => value
                .as_integer()
                .and_then(|n| u32::try_from(n).ok())
                .map(Some)
                .ok_or(format!("'{key}' is no such number")),
        };
        let (mut off, (number_at, instead)) =
            (bytes("find", text("find")?)?, number_in(text("replace")?)?);
        let instead = bytes("replace", &instead)?;
        let (at, count) = (number("at")?, number("count")?);
        if instead.len() > off.len() {
            return Err("'replace' is longer than 'find'".to_string());
        }
        off[number_at.clone()].fill(None);
        let mut on = off.clone();
        for (byte, instead) in on.iter_mut().zip(instead) {
            *byte = instead.or(*byte);
        }
        if off == on && number_at.is_empty() {
            return Err("'replace' changes nothing".to_string());
        }
        if at.is_some() && build.is_none() {
            return Err("'at' is only for a patch with a 'build'".to_string());
        }
        if at.is_some() && count.is_some() {
            return Err("'at' is one place, which has no 'count'".to_string());
        }
        if count == Some(0) {
            return Err("'count' is 0".to_string());
        }
        if at.is_none() && (longest(&off).is_empty() || longest(&on).is_empty()) {
            return Err("'find' is any bytes".to_string());
        }
        Ok(Self { off, on, number: number_at, count: count.unwrap_or(1) as usize, at })
    }

    /// Where `image` has this, whether that has the patch or not: only the bytes that the patch
    /// changes, each part of them that is in one piece. And where its number is.
    fn spots(&self, image: &Image) -> Said<(Vec<Spot>, Vec<Digits>)> {
        let (mut spots, mut numbers) = (Vec::new(), Vec::new());
        for first in self.places(image)? {
            if !self.number.is_empty() {
                numbers.push((first + self.number.start as u32, self.number.len()));
            }
            let has = image.at(first, self.off.len()).ok_or(format!("{first:x} is not there"))?;
            let mut last: Option<Spot> = None;
            for (n, ((off, on), has)) in self.off.iter().zip(&self.on).zip(has).enumerate() {
                let (Some(on), true) = (on, off != on) else { continue };
                let at = first + n as u32;
                // What was there before the patch is not known, so there is no turning it off.
                if off.is_none() && on == has {
                    return Err(format!("{at:x} has the patch already"));
                }
                let off = off.unwrap_or(*has);
                match &mut last {
                    Some(last) if last.at + last.on.len() as u32 == at => {
                        last.off.push(off);
                        last.on.push(*on);
                    }
                    _ => spots.extend(last.replace(Spot { at, off: vec![off], on: vec![*on] })),
                }
            }
            spots.extend(last);
        }
        Ok((spots, numbers))
    }

    fn places(&self, image: &Image) -> Said<Vec<u32>> {
        if let Some(at) = self.at {
            let has = image.at(at, self.off.len()).ok_or(format!("{at:x} is not in the file"))?;
            return match is_like(has, &self.off) || is_like(has, &self.on) {
                true => Ok(vec![at]),
                false => Err(format!("{at:x} has {}", hex(has))),
            };
        }
        // Those without the patch are it. What the patch makes of them may be like much else, so
        // that is looked for only if some are missing.
        let mut found = image.find(&self.off);
        if found.len() < self.count {
            found.extend(image.find(&self.on));
            found.sort_unstable();
            found.dedup();
        }
        match found.len() {
            n if n == self.count => Ok(found),
            0 => Err("what it looks for is not there".to_string()),
            n => Err(format!("what it looks for is there {n} times, and not {}", self.count)),
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A key that is not known may change what the others mean.
fn known_keys(table: &toml::Table, known: &[&str]) -> Said<()> {
    match table.keys().find(|key| !known.contains(&key.as_str())) {
        Some(key) => Err(format!("this sins does not know '{key}'")),
        None => Ok(()),
    }
}

fn text_of<'a>(table: &'a toml::Table, key: &str) -> Said<Option<&'a str>> {
    let value = table.get(key);
    value.map(|value| value.as_str().ok_or(format!("'{key}' is no text"))).transpose()
}

/// A `[[patch]]`.
#[derive(Clone, Debug, PartialEq)]
struct Definition {
    id: String,
    /// Empty if the file does not say.
    name: String,
    about: String,
    /// From where to where its number may be, if it has one.
    range: Option<(i64, i64)>,
    /// What it is unless somebody says otherwise, if not what the file of the game has.
    default: Option<Raw>,
    build: Option<u32>,
    changes: Vec<Change>,
}

impl Definition {
    /// `first` is the one before it with the same id, if there is one: another way to do a patch
    /// need not say again what it is.
    fn of(id: &str, table: &toml::Table, first: Option<&Self>) -> Said<Self> {
        known_keys(table, &["id", "name", "about", "min", "max", "default", "build", "change"])?;
        // It is a key of the config.
        let plain = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_';
        if id.is_empty() || !id.bytes().all(plain) {
            return Err("an 'id' is of a to z, 0 to 9 and '_'".to_string());
        }
        let text = |key: &str, first: Option<&String>| {
            let own = text_of(table, key)?.map(str::trim).filter(|text| !text.is_empty());
            Ok::<_, String>(own.or(first.map(|text| &text[..])).unwrap_or_default().to_string())
        };
        let build = text_of(table, "build")?
            .map(|build| u32::from_str_radix(build, 16).map_err(|_| format!("no build: {build}")))
            .transpose()?;
        let changes = table.get("change").and_then(toml::Value::as_array);
        let changes = changes.filter(|changes| !changes.is_empty()).ok_or("it has no change")?;
        let change = |change: &toml::Value| {
            Change::of(change.as_table().ok_or("a change is no table")?, build)
        };
        let changes = changes.iter().map(change).collect::<Said<Vec<_>>>()?;
        let limit = |key: &str| {
            let limit = table.get(key).map(|value| value.as_integer().filter(|n| *n >= 0));
            limit.map(|limit| limit.ok_or(format!("'{key}' is no such number"))).transpose()
        };
        let range = match (limit("min")?, limit("max")?) {
            (Some(min), Some(max)) if min < max => Some((min, max)),
            (None, None) => first.and_then(|first| first.range),
            _ => return Err("a number has a 'min' and a 'max' above it".to_string()),
        };
        let digits = changes.iter().map(|c| c.number.len()).filter(|len| *len > 0).min();
        match (range, digits) {
            (None, Some(_)) => return Err("its number has no 'min' and no 'max'".to_string()),
            (Some(_), None) => return Err("nothing in it is the number, which is ##".to_string()),
            (Some((_, max)), Some(len)) if max >> (8 * len) != 0 => {
                return Err(format!("{max} does not fit into {len} bytes"));
            }
            _ => {}
        }
        let default = match table.get("default") {
            None => first.and_then(|first| first.default.clone()),
            Some(value) => {
                let default = raw(value).ok_or("'default' is no true or false, and no number")?;
                takes(range, &default).map_err(|why| format!("'default': {why}"))?;
                Some(default)
            }
        };
        let name = text("name", first.map(|first| &first.name))?;
        let about = text("about", first.map(|first| &first.about))?;
        Ok(Self { id: id.to_string(), name, about, range, default, build, changes })
    }
}

/// How a patch may be.
fn raw(value: &toml::Value) -> Option<Raw> {
    match value {
        toml::Value::Boolean(on) => Some(Raw::Bool(*on)),
        toml::Value::Integer(n) => Some(Raw::Int(*n)),
        _ => None,
    }
}

/// Whether a patch with a number of `range`, or without one, can be as `to` says, and why if it
/// cannot.
fn takes(range: Option<(i64, i64)>, to: &Raw) -> Said<()> {
    match (to, range) {
        (Raw::Bool(_), None) => Ok(()),
        (_, None) => Err("it is true or false".to_string()),
        (Raw::Int(n), Some((min, max))) if (min..=max).contains(n) => Ok(()),
        (_, Some((min, max))) => Err(format!("it is a number from {min} to {max}")),
    }
}

/// How plugins need patches to be, by their keys, with the name of the plugin. `Err` is what one of
/// them has said that is no such thing.
#[derive(Default)]
struct Needs {
    of: BTreeMap<String, (Raw, String)>,
    said: Vec<String>,
}

impl Needs {
    /// What `plugin` says counts after what was added before.
    fn add(&mut self, plugin: &str, text: &str) {
        for line in text.lines().filter(|line| !line.trim().is_empty()) {
            let table = line.parse::<toml::Table>().ok().filter(|table| table.len() == 1);
            let pair = table.and_then(|table| table.into_iter().next());
            match pair.and_then(|(key, value)| Some((key, raw(&value)?))) {
                Some((key, to)) => _ = self.of.entry(key).or_insert((to, plugin.to_string())),
                None => self.said.push(format!("{plugin} says '{line}', which is no patch")),
            }
        }
    }

    fn now(state: &State) -> Self {
        let mut needs = Self::default();
        state.sources(|source| {
            needs.add(source.plugin_name, &String::from_utf8_lossy(source.data));
        });
        needs
    }
}

/// The patches of a file, and what it has that is not taken, each with why.
fn definitions(text: &str) -> Said<(Vec<Definition>, Vec<String>)> {
    let text = text.trim_start_matches('\u{feff}');
    let file: toml::Table = text.parse().map_err(|e: toml::de::Error| {
        let line = e.span().map(|at| text[..at.start].matches('\n').count() + 1);
        let line = line.map(|line| format!("line {line}: ")).unwrap_or_default();
        format!("{line}{}", e.message().replace('\n', ", "))
    })?;
    let none = Vec::new();
    let list = match file.get("patch") {
        None => &none,
        Some(list) => list.as_array().ok_or("'patch' is no list, which is [[patch]]")?,
    };
    // What a file says of itself is no patch, and changes none.
    let left = known_keys(&file, &["patch"]).err();
    let (mut taken, mut left) = (Vec::<Definition>::new(), Vec::from_iter(left));
    for (n, patch) in list.iter().enumerate() {
        let table = patch.as_table().ok_or("a patch is no table")?;
        let id = table.get("id").and_then(toml::Value::as_str).unwrap_or_default();
        let first = taken.iter().find(|first| first.id == id);
        match Definition::of(id, table, first) {
            Ok(patch) => taken.push(patch),
            Err(why) if id.is_empty() => left.push(format!("patch {}: {why}", n + 1)),
            Err(why) => left.push(format!("'{id}': {why}")),
        }
    }
    Ok((taken, left))
}

/// One place of a patch, in the program that it was looked for in.
#[derive(Clone, Debug, PartialEq)]
struct Spot {
    at: u32,
    off: Vec<u8>,
    on: Vec<u8>,
}

/// Whether the file of the game has a patch. `Err` says where it has only a part of it.
fn on_disk(spots: &[Spot], image: &Image) -> Said<bool> {
    let mut found: Option<bool> = None;
    for Spot { at, off, on } in spots {
        let has = image.at(*at, on.len()).ok_or(format!("{at:x} is not in the file"))?;
        let on = match has {
            has if has == on => true,
            has if has == off => false,
            has => return Err(format!("{at:x} has {}", hex(has))),
        };
        if found.is_some_and(|before| before != on) {
            let on = if on { "on" } else { "off" };
            return Err(format!("{at:x} is {on}, and other places are not"));
        }
        found = Some(on);
    }
    // A patch may be nothing but its number.
    Ok(found.unwrap_or(true))
}

/// The number of a patch in the program, and where it is.
#[derive(Debug)]
struct Number {
    /// As the file of the game has it.
    on_disk: i64,
    range: (i64, i64),
    at: Vec<Digits>,
}

impl Number {
    /// `None` without any. `Err` if it is not the same everywhere.
    fn of(at: Vec<Digits>, range: (i64, i64), image: &Image) -> Said<Self> {
        let mut on_disk = None;
        for (at, len) in &at {
            let mut bytes = [0; 8];
            let has = image.at(*at, *len).ok_or(format!("{at:x} is not in the file"))?;
            bytes[..*len].copy_from_slice(has);
            let here = i64::from_le_bytes(bytes);
            if on_disk.is_some_and(|before| before != here) {
                return Err(format!("its number is {here} at {at:x}, and another elsewhere"));
            }
            on_disk = Some(here);
        }
        Ok(Self { on_disk: on_disk.ok_or("its number is nowhere")?, range, at })
    }
}

/// The name of a program as the keys of the config have it: lower case letters, digits and `_`.
fn slug(name: &str) -> String {
    let stem = Path::new(name).file_stem().unwrap_or_default().to_string_lossy();
    let plain = |c: char| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' };
    stem.chars().map(plain).collect()
}

/// A patch that fits the game, with whether its file has it.
#[derive(Debug)]
struct Offer {
    /// `<program>_<id>`, as `[patch.set]` has it.
    key: String,
    id: String,
    program: String,
    name: String,
    about: String,
    spots: Vec<Spot>,
    on_disk: bool,
    number: Option<Number>,
    default: Option<Raw>,
}

/// Who says how a patch is.
#[derive(Clone, Debug, PartialEq)]
enum Who {
    /// The config.
    User,
    Plugin(String),
    PatchFile,
    /// The file of the game.
    Game,
}

impl Offer {
    /// What it is as the file of the game has it.
    fn usual(&self) -> Raw {
        match &self.number {
            Some(number) => Raw::Int(number.on_disk),
            None => Raw::Bool(self.on_disk),
        }
    }

    /// Whether the patch can be as `to` says, and why if it cannot.
    fn takes(&self, to: &Raw) -> Said<()> {
        takes(self.number.as_ref().map(|number| number.range), to)
    }

    /// How it is unless the user says otherwise, and who says so.
    fn without_user(&self, needs: &Needs) -> (Raw, Who) {
        let need = needs.of.get(&self.key).filter(|(to, _)| self.takes(to).is_ok());
        match (need, &self.default) {
            (Some((to, plugin)), _) => (to.clone(), Who::Plugin(plugin.clone())),
            (None, Some(default)) => (default.clone(), Who::PatchFile),
            (None, None) => (self.usual(), Who::Game),
        }
    }

    /// How it is, and who says so. What the user says counts even if the patch cannot be so: it
    /// is then as the file of the game has it.
    fn how(&self, wanted: &BTreeMap<String, Raw>, needs: &Needs) -> (Raw, Who) {
        match wanted.get(&self.key) {
            Some(to) => (to.clone(), Who::User),
            None => self.without_user(needs),
        }
    }

    /// Has the patch as `to` says in `file`, which is the program as `image` has it but for other
    /// patches, unless it is so already. `Err` says where another patch is in the way.
    fn turn(&self, to: &Raw, image: &Image, file: &mut [u8]) -> Said<()> {
        if *to == self.usual() {
            return Ok(());
        }
        self.takes(to)?;
        let (on, number) = match (to, &self.number) {
            (Raw::Int(n), Some(number)) => (true, Some((n.to_le_bytes(), &number.at))),
            (to, _) => (*to == Raw::Bool(true), None),
        };
        // What there is to write, and where, which is as the file of the game has it until then.
        let mut all: Vec<(u32, Vec<u8>)> = Vec::new();
        if on != self.on_disk {
            let side = |spot: &Spot| if on { spot.on.clone() } else { spot.off.clone() };
            all.extend(self.spots.iter().map(|spot| (spot.at, side(spot))));
        }
        if let Some((bytes, at)) = number {
            all.extend(at.iter().map(|(at, len)| (*at, bytes[..*len].to_vec())));
        }
        for (at, bytes) in &all {
            let now = image.place(*at, bytes.len()).and_then(|place| file.get(place));
            if now.is_none() || now != image.at(*at, bytes.len()) {
                return Err(format!("another patch has changed {at:x}"));
            }
        }
        for (at, bytes) in &all {
            if let Some(place) = image.place(*at, bytes.len()).and_then(|at| file.get_mut(at)) {
                place.copy_from_slice(bytes);
            }
        }
        Ok(())
    }

    /// `file` is the patch file that it comes from.
    fn setting(&self, file: &str, needs: &Needs) -> Setting {
        let name = format!("{}: {}", self.program, self.name);
        let key = format!("set.{}", self.key);
        let (default, who) = self.without_user(needs);
        let mut setting = Setting::new(key, Some(default));
        if let Some(number) = &self.number {
            setting.range = number.range;
        }
        for lang in ["en", "zh", "ja"] {
            let who = match &who {
                Who::Plugin(plugin) => text!(
                    lang,
                    en = "The default is that of the plugin {plugin}, which needs it so.",
                    zh = "默认值由插件 {plugin} 指定，它需要这样设置。",
                    ja = "既定値はプラグイン {plugin} の指定です（動作に必要な設定）。",
                ),
                _ => String::new(),
            };
            let from = text!(lang, en = "From {file}", zh = "来自 {file}", ja = "提供元：{file}",);
            let range = self.number.as_ref().map(|Number { range: (min, max), .. }| {
                text!(
                    lang,
                    en = "From {min} to {max}.",
                    zh = "可填 {min} 至 {max}。",
                    ja = "{min}～{max} で指定します。",
                )
            });
            let about = [&self.about[..], &range.unwrap_or_default(), &who, &from];
            let about: Vec<&str> = about.into_iter().filter(|line| !line.is_empty()).collect();
            let about = about.join("\n");
            setting = setting.text(lang, &name, about.trim_start());
        }
        setting
    }
}

/// What a patch file has for the program called `name`, besides `before`, what the files before
/// it have: the patches that fit, and what to say of the others.
fn offers(
    name: &str,
    image: &Image,
    text: &str,
    before: &[Checked],
) -> Said<(Vec<Offer>, Vec<String>)> {
    let (patches, mut said) = definitions(text)?;
    let mut offers: Vec<Offer> = Vec::new();
    let (mut unfit, mut others) = (Vec::<(String, String)>::new(), BTreeSet::new());
    for Definition { id, name: called, about, range, default, build, changes } in patches {
        if offers.iter().any(|offer| offer.id == id) {
            continue;
        }
        if build.is_some_and(|build| build != image.timestamp) {
            others.insert(id);
            continue;
        }
        let fits = || {
            let (mut spots, mut numbers) = (Vec::new(), Vec::new());
            for change in &changes {
                let (more, at) = change.spots(image)?;
                spots.extend(more);
                numbers.extend(at);
            }
            let number = range.map(|range| Number::of(numbers, range, image)).transpose()?;
            Ok((on_disk(&spots, image)?, spots, number))
        };
        match fits() {
            Ok((on_disk, spots, number)) => offers.push(Offer {
                key: format!("{}_{id}", slug(name)),
                program: name.to_string(),
                name: if called.is_empty() { id.clone() } else { called },
                id,
                about,
                spots,
                on_disk,
                number,
                default,
            }),
            Err(why) => unfit.push((id, why)),
        }
    }
    // One that fits in another way is there.
    unfit.retain(|(id, _)| !offers.iter().any(|offer| offer.id == *id));
    others.retain(|id| !offers.iter().any(|o| o.id == *id) && !unfit.iter().any(|u| u.0 == *id));
    said.extend(unfit.iter().map(|(id, why)| format!("'{id}' is not for this {name}: {why}")));
    if !others.is_empty() {
        let others = others.into_iter().collect::<Vec<_>>().join(", ");
        said.push(format!("not for this build of {name}, {:08x}: {others}", image.timestamp));
    }
    offers.retain(|offer| {
        let first = before.iter().find(|file| file.offers.iter().any(|o| o.id == offer.id));
        said.extend(first.map(|first| format!("'{}' is that of {}", offer.id, first.shown)));
        first.is_none()
    });
    Ok((offers, said))
}

/// Where a patch file may be.
#[derive(Clone, Debug, PartialEq)]
struct Source {
    /// Where it is in the folder, or its address.
    shown: String,
    path: PathBuf,
    /// Where it comes from, if not from the user.
    url: Option<String>,
}

/// The patch files that there may be for the program called `name`, the first of which counts.
fn sources(folder: &Path, urls: &[String], name: &str) -> Vec<Source> {
    let file = format!("{}.toml", name.to_ascii_lowercase());
    let mut all = vec![Source { shown: file.clone(), path: folder.join(&file), url: None }];
    let inside = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let inside = inside.map(|entry| entry.file_name().to_string_lossy().into_owned());
    let mut inside: Vec<String> = inside.filter(|n| !n.eq_ignore_ascii_case(ONLINE)).collect();
    inside.sort_by_key(|name| name.to_lowercase());
    for inside in inside {
        let path = folder.join(&inside).join(&file);
        // That there is none is nothing to say of each of them.
        if path.is_file() {
            all.push(Source { shown: format!("{inside}\\{file}"), path, url: None });
        }
    }
    for base in urls {
        let base = base.trim().trim_end_matches('/');
        let path = folder.join(ONLINE).join(folder_of(base)).join(&file);
        if !base.is_empty() && !all.iter().any(|source| source.path == path) {
            let url = format!("{base}/{file}");
            all.push(Source { shown: url.clone(), path, url: Some(url) });
        }
    }
    all
}

/// What the folder for the files of an address is called.
fn folder_of(base: &str) -> String {
    let base = base.split_once("://").map_or(base, |(_, rest)| rest);
    let plain = |c: char| match c {
        '/' => '+',
        c if c.is_ascii_alphanumeric() || "-._".contains(c) => c,
        _ => '_',
    };
    // Windows has no names that end in a dot, and `..` is another folder.
    base.chars().map(plain).collect::<String>().trim_matches('.').to_string()
}

/// Gets a patch file from `url` and keeps it at `to`, in place of the one that is there. What is
/// no patch file is not kept: a server may answer with a page of its own. One that the server no
/// longer has is gone here, too. Says whether that changed what there is.
fn fetch_file(url: &str, to: &Path, cancel: &Cancel) -> Said<bool> {
    let bytes = match http_get(url, MAX_FILE_BYTES, cancel, None) {
        Err(why) if why == NONE => return Ok(std::fs::remove_file(to).is_ok()),
        got => got?,
    };
    let text = String::from_utf8(bytes).map_err(|e| e.to_string())?;
    definitions(&text)?;
    if std::fs::read(to).is_ok_and(|there| there == text.as_bytes()) {
        return Ok(false);
    }
    let temp = to.with_extension("tmp");
    let write = std::fs::create_dir_all(to.parent().unwrap_or(to))
        .and_then(|()| std::fs::write(&temp, text))
        .and_then(|()| std::fs::rename(&temp, to));
    write.map(|()| true).map_err(|e| e.to_string())
}

/// What `http_get` says of a file that the server does not have.
const NONE: &str = "HTTP status 404";

/// What a patch file has for a program.
#[derive(Debug)]
struct Checked {
    shown: String,
    offers: Vec<Offer>,
    /// What to say of it.
    said: Vec<String>,
    /// `None` without the file, and why it cannot be used if it cannot.
    usable: Option<Said<()>>,
}

/// A program that sins starts, with what its patch files have for it.
struct Known {
    name: String,
    sources: Vec<Source>,
    /// One for each source.
    files: Vec<Checked>,
}

impl Known {
    /// Looks at what the sources have for `program`. `None` if it is no program.
    fn of(program: &Program, folder: &Path, urls: &[String]) -> Option<Self> {
        let image = Image::of(program.file)?;
        let name = program.name().to_string();
        let sources = sources(folder, urls, &name);
        let mut files: Vec<Checked> = Vec::new();
        for Source { shown, path, .. } in &sources {
            let shown = shown.clone();
            let got = match std::fs::read_to_string(path) {
                Ok(text) => offers(&name, &image, &text, &files).map(Some),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e.to_string()),
            };
            files.push(match got {
                Ok(None) => Checked { shown, offers: vec![], said: vec![], usable: None },
                Ok(Some((offers, said))) => Checked { shown, offers, said, usable: Some(Ok(())) },
                Err(why) => {
                    let said = vec![format!("it cannot be used: {why}")];
                    Checked { shown, offers: vec![], said, usable: Some(Err(why)) }
                }
            });
        }
        Some(Self { name, sources, files })
    }

    fn offers(&self) -> impl Iterator<Item = &Offer> {
        self.files.iter().flat_map(|file| &file.offers)
    }

    /// `file`, which this is about, with the patches as they are to be, or `None` if it has them
    /// so.
    fn made(&self, file: &[u8], wanted: &BTreeMap<String, Raw>, needs: &Needs) -> Option<Vec<u8>> {
        let image = Image::of(file)?;
        let mut made = file.to_vec();
        for offer in self.offers() {
            let (to, _) = offer.how(wanted, needs);
            if let Err(why) = offer.turn(&to, &image, &mut made) {
                dprintf!("Patch: {}: '{}' is left as it is: {why}\n", self.name, offer.name);
            }
        }
        (made != file).then_some(made)
    }
}

/// Asks the addresses for patch files, each once. The files come on a thread of its own.
struct Online {
    /// To that thread: the address of a patch file, and where it goes. It ends without this.
    fetch: Mutex<Option<mpsc::Sender<(String, PathBuf)>>>,
    /// The addresses of patch files that were asked since sins runs, and whether they have
    /// answered, or never will.
    asked: Mutex<BTreeMap<String, bool>>,
    answered: Condvar,
    /// The plugin stops, or a program has waited in vain: nobody waits any more.
    given_up: Mutex<bool>,
}

impl Online {
    fn new(fetch: mpsc::Sender<(String, PathBuf)>) -> Self {
        let (asked, answered, given_up) = Default::default();
        Self { fetch: Mutex::new(Some(fetch)), asked, answered, given_up }
    }

    /// Asks those of `sources` that were not asked yet. Says which ones.
    fn ask(&self, sources: &[Source]) -> Vec<String> {
        let mut new = Vec::new();
        let fetch = self.fetch.lock().unwrap();
        let Some(fetch) = fetch.as_ref() else { return new };
        for Source { path, url, .. } in sources {
            let Some(url) = url else { continue };
            let mut asked = self.asked.lock().unwrap();
            if !asked.contains_key(url) && fetch.send((url.clone(), path.clone())).is_ok() {
                asked.insert(url.clone(), false);
                new.push(url.clone());
            }
        }
        new
    }

    /// `url` has answered, or never will.
    fn answered(&self, url: &str) {
        if let Some(answered) = self.asked.lock().unwrap().get_mut(url) {
            *answered = true;
        }
        self.answered.notify_all();
    }

    /// Whether `url` has been asked and has not answered.
    fn is_asked(&self, url: &str) -> bool {
        self.asked.lock().unwrap().get(url) == Some(&false)
    }

    /// Whether a patch file for `known` may still come.
    fn comes(&self, known: &Known) -> bool {
        let asked = self.asked.lock().unwrap();
        let mut urls = known.sources.iter().filter_map(|source| source.url.as_ref());
        urls.any(|url| asked.get(url) != Some(&true))
    }

    /// The plugin stops.
    fn stop(&self) {
        *self.fetch.lock().unwrap() = None;
        // Held, so that nobody begins to wait meanwhile.
        let _asked = self.asked.lock().unwrap();
        *self.given_up.lock().unwrap() = true;
        self.answered.notify_all();
    }

    /// If `sources` have no patch file yet for the program called `name`, and some may come, waits
    /// for these for as long as `patience`.
    fn wait_for_first(&self, name: &str, sources: &[Source], patience: Duration) {
        let urls: Vec<&String> = sources.iter().filter_map(|source| source.url.as_ref()).collect();
        if urls.is_empty() || sources.iter().any(|source| source.path.is_file()) {
            return;
        }
        self.ask(sources);
        let start = Instant::now();
        let mut asked = self.asked.lock().unwrap();
        let waits = |asked: &BTreeMap<String, bool>| {
            urls.iter().any(|url| asked.get(*url) == Some(&false))
                && !*self.given_up.lock().unwrap()
        };
        if !waits(&asked) {
            return;
        }
        dprintf!("Patch: there is no patch file for {name} yet: it waits for the first\n");
        while waits(&asked) {
            let Some(left) = patience.checked_sub(start.elapsed()).filter(|left| !left.is_zero())
            else {
                dprintf!("Patch: {name} starts without: nothing has come\n");
                *self.given_up.lock().unwrap() = true;
                return;
            };
            asked = self.answered.wait_timeout(asked, left).unwrap().0;
        }
    }
}

/// The addresses, and how the user wants the patches.
type Wanted = (Vec<String>, BTreeMap<String, Raw>);

enum Wake {
    /// Something that is said of the patches is another.
    Look,
    /// All patch files are to be looked at again, and the addresses asked again.
    Fetch,
    /// A patch file has come from its address, or has not.
    Fetched(String, Said<bool>),
    Stop,
}

struct Patcher {
    ctx: Ctx,
    lang: String,
    items: State,
    launch: When<Launch>,
    /// The programs as `launch` has shown them last.
    known: Arc<Mutex<Vec<Known>>>,
    wanted: Arc<Mutex<Wanted>>,
    /// What the last fetch said of each address of a patch file.
    fetched: Mutex<BTreeMap<String, (&'static str, String)>>,
    /// What was said of each program, so that it is said once.
    said: Mutex<BTreeMap<String, Vec<String>>>,
    online: Arc<Online>,
    /// What plugins need, see [`Needs`].
    set: State,
}

impl Patcher {
    /// Tells the user and the page of the patches that there are.
    fn look(&self) {
        let (mut settings, mut items) = (Vec::new(), Vec::new());
        let wanted = self.wanted.lock().unwrap().1.clone();
        let needs = Needs::now(&self.set);
        let known = self.known.lock().unwrap();
        self.say("plugins", self.of_needs(&known, &wanted, &needs));
        for Known { name, files, .. } in known.iter() {
            for Checked { shown, offers, said, usable } in files {
                let mut said = said.clone();
                let turned = offers.iter().filter_map(|offer| {
                    let (how, who) = offer.how(&wanted, &needs);
                    if how == offer.usual() || offer.takes(&how).is_err() {
                        return None;
                    }
                    let who = match who {
                        Who::Plugin(plugin) => format!(" (for {plugin})"),
                        Who::PatchFile => " (by default)".to_string(),
                        Who::User | Who::Game => String::new(),
                    };
                    Some(format!("{} {}{who}", offer.name, shown_as(&how)))
                });
                let turned: Vec<String> = turned.collect();
                if !turned.is_empty() {
                    said.push(format!("{name}: {}", turned.join(", ")));
                }
                settings.extend(offers.iter().map(|offer| offer.setting(shown, &needs)));
                let count = offers.len();
                let (state, note) = match usable {
                    Some(Ok(())) => (
                        "ready",
                        text!(
                            &self.lang,
                            en = "{count} patches",
                            zh = "{count} 个补丁",
                            ja = "{count} 個のパッチ",
                        ),
                    ),
                    Some(Err(why)) => ("failed", why.clone()),
                    // No file is nothing to say, unless one was asked for and did not come.
                    None if self.online.is_asked(shown) => ("fetching", String::new()),
                    None => {
                        let fetched = self.fetched.lock().unwrap().get(shown).cloned();
                        fetched.unwrap_or(("none", String::new()))
                    }
                };
                self.say(shown, said);
                items.push(format!("{name}\t{shown}\t{state}\t{note}"));
            }
        }
        drop(known);
        let _ = self.ctx.describe_settings(&settings);
        self.items.set(items.join("\n").as_bytes());
    }

    /// Says `said` about `what`, once.
    fn say(&self, what: &str, said: Vec<String>) {
        let mut told = self.said.lock().unwrap();
        if told.get(what).map_or(&[][..], Vec::as_slice) != said {
            for line in &said {
                dprintf!("Patch: {what}: {line}\n");
            }
            told.insert(what.to_string(), said);
        }
    }

    /// What plugins need and do not get, as far as the programs are known that it is about.
    fn of_needs(
        &self,
        known: &[Known],
        wanted: &BTreeMap<String, Raw>,
        needs: &Needs,
    ) -> Vec<String> {
        let mut said = needs.said.clone();
        for (key, (to, plugin)) in &needs.of {
            let need = format!("{plugin} needs '{key}' {}", shown_as(to));
            match known.iter().flat_map(Known::offers).find(|offer| offer.key == *key) {
                Some(offer) => match (offer.takes(to), wanted.get(key)) {
                    (Err(why), _) => said.push(format!("{need}, but {why}")),
                    (Ok(()), Some(user)) if user != to => {
                        said.push(format!("{need}, but [patch.set] says otherwise"));
                    }
                    _ => {}
                },
                None => {
                    let program = known.iter().find(|known| {
                        let rest = key.strip_prefix(&slug(&known.name));
                        rest.is_some_and(|rest| rest.starts_with('_'))
                    });
                    // Its patch files may be on their way.
                    if let Some(program) = program.filter(|known| !self.online.comes(known)) {
                        said.push(format!(
                            "{need}, but there is no such patch for {}",
                            program.name
                        ));
                    }
                }
            }
        }
        said
    }

    /// Asks the addresses for the patch file of each program that were not asked for it yet.
    fn ask(&self) {
        let sources = |known: &Known| known.sources.clone();
        let sources: Vec<Source> = self.known.lock().unwrap().iter().flat_map(sources).collect();
        if !self.online.ask(&sources).is_empty() {
            self.look();
        }
    }

    /// Takes note of what came of asking `url`.
    fn fetched(&self, url: String, got: Said<bool>) {
        let said = match &got {
            Ok(true) => format!("{url} has something new"),
            Ok(false) => format!("{url} has nothing new"),
            Err(why) => format!("{url} is not fetched: {why}"),
        };
        dprintf!("Patch: {said}\n");
        let new = got == Ok(true);
        let mut fetched = self.fetched.lock().unwrap();
        match got {
            Err(why) => fetched.insert(url, ("failed", why)),
            Ok(_) => fetched.remove(&url),
        };
        drop(fetched);
        // What is new is looked at once the programs are there again.
        if !new || !self.show_again() {
            self.look();
        }
    }

    /// What the files have for the programs is found out when `launch` shows them again.
    fn show_again(&self) -> bool {
        self.launch.get().is_some_and(|launch| launch.look_again().is_ok())
    }
}

/// How a patch is, for the log.
fn shown_as(how: &Raw) -> String {
    match how {
        Raw::Bool(true) => "on".to_string(),
        Raw::Bool(false) => "off".to_string(),
        Raw::Int(n) => n.to_string(),
        other => format!("{other:?}"),
    }
}

pub struct Patch {
    wanted: Arc<Mutex<Wanted>>,
    wake: mpsc::Sender<Wake>,
}

fn wanted(settings: &Settings) -> Wanted {
    (settings.url.clone(), settings.set.0.clone())
}

impl Plugin for Patch {
    const NAME: &'static str = "patch";
    const CATEGORY: sins_plugin::Category = sins_sega::category::GAME;
    const PROVIDES: &'static [&'static str] = &["patch"];
    type Config = Settings;
    type Uses = Sins;

    fn start(ctx: Ctx, settings: Settings, sins: Sins) -> Result<Self> {
        let svc = ctx.provide("patch")?;
        let (wake, woken) = mpsc::channel();
        let wanted = Arc::new(Mutex::new(wanted(&settings)));
        if sins.describing()? {
            return Ok(Self { wanted, wake });
        }
        let plugins = PathBuf::from(sins.plugins()?);
        let folder = plugins.parent().unwrap_or(Path::new("")).join(FOLDER);
        svc.state("folder", MergeMode::Latest)?.set(folder.to_string_lossy().as_bytes());

        // `launch` shows the programs that it is going to start, and gets them with the patches.
        let known: Arc<Mutex<Vec<Known>>> = Arc::default();
        let set = svc.state("set", MergeMode::Keyed)?;
        let needed = wake.clone();
        set.subscribe(move |_| {
            let _ = needed.send(Wake::Look);
        })?;
        let (fetch, jobs) = mpsc::channel::<(String, PathBuf)>();
        let online = Arc::new(Online::new(fetch));
        // Nobody plays: the patches may come later.
        let patience = if sins.setting_up()? { Duration::ZERO } else { PATIENCE };
        let (look, shown, wants, from) =
            (wake.clone(), known.clone(), wanted.clone(), folder.clone());
        let (needs, first) = (set.clone(), online.clone());
        let launch = ctx.when_service("launch", move |_, launch| {
            let (look, shown, wants, from) =
                (look.clone(), shown.clone(), wants.clone(), from.clone());
            let (needs, first) = (needs.clone(), first.clone());
            let launch = Launch(launch);
            launch.on_program(move |program| {
                let (urls, wanted) = wants.lock().unwrap().clone();
                if !patience.is_zero() && Image::of(program.file).is_some() {
                    let sources = sources(&from, &urls, program.name());
                    first.wait_for_first(program.name(), &sources, patience);
                }
                let now = Known::of(program, &from, &urls)?;
                let made = now.made(program.file, &wanted, &Needs::now(&needs));
                let mut known = shown.lock().unwrap();
                match known.iter_mut().find(|before| before.name == now.name) {
                    Some(before) => *before = now,
                    None => known.push(now),
                }
                let _ = look.send(Wake::Look);
                made
            })?;
            Ok(launch)
        })?;
        let patcher = Patcher {
            ctx,
            lang: sins.language().unwrap_or_default(),
            items: svc.state("items", MergeMode::Latest)?,
            launch,
            known,
            wanted: wanted.clone(),
            fetched: Mutex::default(),
            said: Mutex::default(),
            online: online.clone(),
            set,
        };
        // Where there are pages, one of them says which patch files there are, and fetches them.
        let asked = wake.clone();
        ctx.when(move |_, (http, webui): (Http, WebUi)| {
            let asked = asked.clone();
            http.on_request(move |request| {
                let fetch = request.method == "POST" && request.path == "/pages/patch/fetch";
                fetch.then(|| {
                    let _ = asked.send(Wake::Fetch);
                    Response::json("{}")
                })
            })?;
            let page = Page::new("patch")
                .order(850)
                .icon("M20.5 11H19V7a2 2 0 0 0-2-2h-4V3.5a2.5 2.5 0 0 0-5 0V5H4a2 2 0 0 0-2 2v3.8h1.5a2.7 2.7 0 0 1 0 5.4H2V20a2 2 0 0 0 2 2h3.8v-1.5a2.7 2.7 0 0 1 5.4 0V22H17a2 2 0 0 0 2-2v-4h1.5a2.5 2.5 0 0 0 0-5z")
                .text("en", "Patches")
                .text("zh", "补丁")
                .text("ja", "パッチ");
            webui.page(&http, &page, include_str!("patch.html"))
        })?;

        // Files are read on a thread of the plugin, whoever asks, and fetched on another, so
        // that a server that takes long keeps no game waiting.
        let cancel = Arc::new(Cancel::new());
        let (fetching, came, answers) = (cancel.clone(), wake.clone(), online.clone());
        ctx.spawn("patch", move |_| {
            patcher.look();
            patcher.ask();
            loop {
                match woken.recv() {
                    Ok(Wake::Look) => {
                        patcher.look();
                        patcher.ask();
                    }
                    Ok(Wake::Fetch) => {
                        // The addresses are asked when the programs are there again.
                        patcher.online.asked.lock().unwrap().clear();
                        patcher.show_again();
                    }
                    Ok(Wake::Fetched(url, got)) => patcher.fetched(url, got),
                    Ok(Wake::Stop) | Err(_) => return,
                }
            }
        })?;
        // It ends when the thread above does, which has the other end.
        ctx.spawn("patch-fetch", move |_| {
            while let Ok((url, to)) = jobs.recv() {
                let got = fetch_file(&url, &to, &fetching);
                answers.answered(&url);
                let _ = came.send(Wake::Fetched(url, got));
            }
        })?;
        // After the thread, so that this runs before it is waited for: the last one added runs
        // first.
        let told = wake.clone();
        ctx.on_stop(move || {
            cancel.abort();
            online.stop();
            let _ = told.send(Wake::Stop);
        });
        Ok(Self { wanted, wake })
    }

    fn update(&mut self, _: Ctx, settings: Settings) -> Result<Update> {
        let now = wanted(&settings);
        let moved = now.0 != self.wanted.lock().unwrap().0;
        *self.wanted.lock().unwrap() = now;
        let _ = self.wake.send(if moved { Wake::Fetch } else { Wake::Look });
        Ok(Update::Applied)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A program of two parts: 0x1000 in memory is 0x200 in the file, and 0x3000 is 0x400.
    fn program(timestamp: u32) -> Vec<u8> {
        let mut file = vec![0u8; 0x600];
        file[..2].copy_from_slice(b"MZ");
        file[0x3c] = 0x40;
        file[0x40..0x44].copy_from_slice(b"PE\0\0");
        file[0x46] = 2;
        file[0x48..0x4c].copy_from_slice(&timestamp.to_le_bytes());
        file[0x54] = 0xe0;
        for (n, (at, raw)) in [(0x1000u32, 0x200u32), (0x3000, 0x400)].into_iter().enumerate() {
            let section = 0x40 + 24 + 0xe0 + n * 40;
            file[section + 12..section + 16].copy_from_slice(&at.to_le_bytes());
            file[section + 16..section + 20].copy_from_slice(&0x200u32.to_le_bytes());
            file[section + 20..section + 24].copy_from_slice(&raw.to_le_bytes());
        }
        file[0x210..0x212].copy_from_slice(&[0x75, 0x3f]);
        file[0x420] = 0x01;
        file
    }

    #[test]
    fn places_are_where_the_program_is_in_memory() {
        let file = program(0x6ad0af0b);
        let image = Image::of(&file).unwrap();
        assert_eq!(image.timestamp, 0x6ad0af0b);
        assert!(Image::of(b"MZ no program").is_none());
        assert_eq!(image.at(0x1010, 2), Some(&[0x75, 0x3f][..]));
        assert_eq!(image.at(0x3020, 1), Some(&[0x01][..]));
        assert_eq!(image.at(0x210, 2), None);
        assert_eq!(image.at(0x11ff, 2), None);
    }

    const FILE: &str = r#"
        # Whose it is.
        author = "someone"

        [[patch]]
        id = "two_channels"
        name = "Two channels"
        about = "For speakers."
        [[patch.change]]
        find = "75 3F"
        replace = "90 90"

        [[patch]]
        id = "shared_sound"
        name = "Shared sound"
        about = "For other programs."
        build = "00000002"
        change = [{ at = 0x3021, find = "01", replace = "00" }]

        [[patch]]
        id = "shared_sound"
        build = "00000001"
        change = [{ at = 0x3020, find = "00", replace = "01" }]

        [[patch]]
        id = "of_another"
        build = "00000002"
        change = [{ at = 0x3020, find = "01", replace = "00" }]

        [[patch]]
        id = "newer"
        unless = "two_channels"
        change = [{ find = "75 3F", replace = "90 90" }]
    "#;

    #[test]
    fn the_patches_of_a_file_that_fit_the_program_are_offered_as_its_file_has_them() {
        let file = program(1);
        let image = Image::of(&file).unwrap();
        let (offers, said) = super::offers("Game-1.exe", &image, FILE, &[]).unwrap();
        let what = |o: &Offer| (o.key.clone(), o.name.clone(), o.about.clone(), o.on_disk);
        let what: Vec<_> = offers.iter().map(what).collect();
        let is =
            |key: &str, name: &str, about: &str, on| (key.into(), name.into(), about.into(), on);
        // Another way to do a patch is called as the first one says.
        assert_eq!(
            what,
            [
                is("game_1_two_channels", "Two channels", "For speakers.", false),
                is("game_1_shared_sound", "Shared sound", "For other programs.", true),
            ]
        );
        assert_eq!(
            said,
            [
                "this sins does not know 'author'",
                "'newer': this sins does not know 'unless'",
                "not for this build of Game-1.exe, 00000001: of_another",
            ]
        );

        // As the file has it, there is nothing to change; the other way, each place is.
        let turned = |offer: &Offer, on: bool| {
            let mut made = file.clone();
            offer.turn(&Raw::Bool(on), &image, &mut made).map(|()| made)
        };
        assert_eq!(turned(&offers[0], false).as_ref(), Ok(&file));
        let on = turned(&offers[0], true).unwrap();
        assert_eq!(on[0x210..0x212], [0x90, 0x90]);
        assert_eq!(on.iter().zip(&file).filter(|(a, b)| a != b).count(), 2);
        // Nor is a place changed that another patch has changed already.
        let mut made = on;
        let twice = offers[0].turn(&Raw::Bool(true), &image, &mut made);
        assert_eq!(twice, Err("another patch has changed 1010".to_string()));
        // One that the file comes with can be turned off.
        assert_eq!(turned(&offers[1], true).as_ref(), Ok(&file));
        assert_eq!(turned(&offers[1], false).unwrap()[0x420], 0x00);
        assert_eq!(offers[1].setting("a.toml", &Needs::default()).key, "set.game_1_shared_sound");
    }

    #[test]
    fn a_patch_may_have_a_number_that_the_user_chooses() {
        let mut file = program(1);
        // A limit of 7 songs, which something else holds down as well, and two timers of 30.
        file[0x240..0x246].copy_from_slice(&[0xb8, 7, 0, 0, 0, 0xc3]);
        file[0x260..0x263].copy_from_slice(&[0x3b, 0x0f, 0x47]);
        file[0x280..0x283].copy_from_slice(&[0x6a, 30, 0x8b]);
        file[0x290..0x293].copy_from_slice(&[0x6a, 30, 0x8b]);
        let image = Image::of(&file).unwrap();
        let of = |rest: &str| {
            offers("Game.exe", &image, &format!("[[patch]]\nid = 'p'\n{rest}"), &[]).unwrap()
        };
        let songs = "min = 1\nmax = 99\n[[patch.change]]\nfind = 'B8 07 00 00 00 C3'\n\
                     replace = '?? ## ## ## ##'\n\
                     [[patch.change]]\nfind = '3B 0F 47'\nreplace = '?? 90 90'";
        let (songs, said) = of(songs);
        assert!(said.is_empty(), "{said:?}");
        let turned = |offer: &Offer, to: Raw| {
            let mut made = file.clone();
            offer.turn(&to, &image, &mut made).map(|()| made)
        };
        let setting = songs[0].setting("a.toml", &Needs::default());
        assert_eq!((setting.default, setting.range), (Some(Raw::Int(7)), (1, 99)));
        assert_eq!(turned(&songs[0], Raw::Int(7)).as_ref(), Ok(&file));
        let made = turned(&songs[0], Raw::Int(50)).unwrap();
        assert_eq!(made[0x240..0x246], [0xb8, 50, 0, 0, 0, 0xc3]);
        assert_eq!(made[0x260..0x263], [0x3b, 0x90, 0x90]);
        for wrong in [Raw::Int(0), Raw::Int(100), Raw::Bool(true)] {
            let why = "it is a number from 1 to 99".to_string();
            assert_eq!(turned(&songs[0], wrong), Err(why));
        }

        // A file that somebody has changed already has another number, which is one all the same.
        let image = Image::of(&made).unwrap();
        let text = "[[patch]]\nid = 'p'\nmin = 1\nmax = 99\n[[patch.change]]\n\
                    find = 'B8 07 00 00 00 C3'\nreplace = '?? ## ## ## ##'";
        let (again, _) = offers("Game.exe", &image, text, &[]).unwrap();
        assert_eq!(again[0].usual(), Raw::Int(50));

        let timer = "[[patch.change]]\ncount = 2\nfind = '6A 1E 8B'\nreplace = '?? ##'";
        let (timer, said) = of(&format!("min = 1\nmax = 127\n{timer}"));
        assert!(said.is_empty(), "{said:?}");
        let made = turned(&timer[0], Raw::Int(99)).unwrap();
        assert_eq!((made[0x281], made[0x291]), (99, 99));
        assert_eq!(made.iter().zip(&file).filter(|(a, b)| a != b).count(), 2);

        // What goes together, and what does not.
        let change = |replace: &str| {
            format!("[[patch.change]]\nfind = '6A ?? 8B ?? ?? ??'\nreplace = '{replace}'")
        };
        for (patch, is) in [
            (change("?? ##"), "its number has no 'min' and no 'max'"),
            (
                format!("min = 1\nmax = 9\n{}", change("?? 00")),
                "nothing in it is the number, which is ##",
            ),
            (format!("min = 1\n{}", change("?? ##")), "a number has a 'min' and a 'max' above it"),
            (
                format!("min = 9\nmax = 9\n{}", change("?? ##")),
                "a number has a 'min' and a 'max' above it",
            ),
            (format!("min = -1\nmax = 9\n{}", change("?? ##")), "'min' is no such number"),
            (format!("min = 1\nmax = 256\n{}", change("?? ##")), "256 does not fit into 1 bytes"),
            (
                format!("min = 1\nmax = 9\n{}", change("## ?? ##")),
                "the '##' of a number are whole bytes next to each other",
            ),
            (
                format!("min = 1\nmax = 9\n{}", change("?# #?")),
                "the '##' of a number are whole bytes next to each other",
            ),
            (
                format!("min = 1\nmax = 9\n{}", change("## ## ## ## ##")),
                "a number has at most 4 bytes",
            ),
        ] {
            assert_eq!(of(&patch).1, [format!("'p': {is}")], "{patch}");
        }
    }

    #[test]
    fn a_change_finds_its_places_in_any_build() {
        let mut file = program(1);
        // The same bytes twice, a third time with the patch, and some of another kind.
        file[0x240..0x246].copy_from_slice(&[0x85, 0xc0, 0x74, 0x11, 0x22, 0x33]);
        file[0x260..0x266].copy_from_slice(&[0x85, 0xc0, 0x74, 0x44, 0x22, 0x33]);
        file[0x280..0x286].copy_from_slice(&[0x85, 0xc0, 0xeb, 0x55, 0x22, 0x33]);
        file[0x440..0x448].copy_from_slice(&[0xfa, 1, 2, 3, 0xf5, 4, 5, 6]);
        let image = Image::of(&file).unwrap();
        let of = |rest: &str| {
            let text = format!("[[patch]]\nid = 'p'\n{rest}");
            offers("Game.exe", &image, &text, &[]).unwrap()
        };
        let places = |change: &str| {
            let (offers, said) = of(&format!("[[patch.change]]\n{change}"));
            assert_eq!(said, [""; 0]);
            let spots = offers[0].spots.iter();
            let spots = spots.map(|s| (s.at, s.off.clone(), s.on.clone())).collect::<Vec<_>>();
            (offers[0].on_disk, spots)
        };
        let why = |change: &str| {
            let (none, said) = of(&format!("[[patch.change]]\n{change}"));
            assert!(none.is_empty(), "{change}");
            said.concat()
        };

        // Only what changes is a place of the patch.
        assert_eq!(
            places("find = '85 C0 74 11'\nreplace = '85 C0 EB'"),
            (false, vec![(0x1042, vec![0x74], vec![0xeb])])
        );
        // What stays may be anything, and so may what is there before.
        assert_eq!(
            places("find = '?? 01 02 03 ?? 04'\nreplace = '00 ?? ?? ?? 00'"),
            (false, vec![(0x3040, vec![0xfa], vec![0]), (0x3044, vec![0xf5], vec![0])])
        );
        // One that the file has.
        assert_eq!(
            places("find = '85 C0 74 55'\nreplace = '?? ?? EB'"),
            (true, vec![(0x1082, vec![0x74], vec![0xeb])])
        );
        // They are as many as it says, and all of them are changed.
        let like = "find = '85 C0 74 ?? 22 33'\nreplace = '?? ?? EB'";
        let not = "'p' is not for this Game.exe: ";
        assert_eq!(why(like), format!("{not}what it looks for is there 2 times, and not 1"));
        let both = vec![(0x1042, vec![0x74], vec![0xeb]), (0x1062, vec![0x74], vec![0xeb])];
        assert_eq!(places(&format!("{like}\ncount = 2")), (false, both));
        // Some with the patch and some without are neither the one nor the other.
        assert_eq!(
            why(&format!("{like}\ncount = 3")),
            format!("{not}1082 is on, and other places are not")
        );
        // Without a word of what was there before, a patch cannot be turned off.
        assert_eq!(
            why("find = '85 C0 ?? 55'\nreplace = '?? ?? EB'"),
            format!("{not}1082 has the patch already")
        );
        assert_eq!(
            why("find = 'AB CD'\nreplace = '00'"),
            format!("{not}what it looks for is not there")
        );

        // One that says where it is has to be there, and for one build.
        let at = "[[patch.change]]\nat = 0x1060\nfind = '85 C0 74'\nreplace = '?? ?? EB'";
        let (offers, said) = of(&format!("build = '00000001'\n{at}"));
        assert_eq!((offers[0].spots[0].at, said.len()), (0x1062, 0));
        let (_, said) = of(&format!("build = '00000001'\n{}", at.replace("85", "84")));
        assert_eq!(said, [format!("{not}1060 has 85c074")]);
        assert_eq!(of(at).1, ["'p': 'at' is only for a patch with a 'build'"]);

        // What says nothing is told apart from what does not fit.
        for (change, is) in [
            ("find = '85'\nreplace = '85'", "'replace' changes nothing"),
            ("find = '85'\nreplace = '00 00'", "'replace' is longer than 'find'"),
            ("find = '?? ??'\nreplace = '00'", "'find' is any bytes"),
            ("find = '8'\nreplace = '00'", "'find' is not in hex: 8"),
            ("find = '+8'\nreplace = '00'", "'find' is not in hex: +8"),
            ("replace = '00'", "a change has no 'find'"),
            ("find = 1\nreplace = '00'", "'find' is no text"),
            ("find = '85'\nreplace = '00'\ncount = 0", "'count' is 0"),
            ("find = '85'\nreplace = '00'\ncount = -1", "'count' is no such number"),
            ("find = '85'\nreplace = '00'\nusage = 1", "this sins does not know 'usage'"),
        ] {
            assert_eq!(why(change), format!("'p': {is}"));
        }
        assert_eq!(of("").1, ["'p': it has no change"]);
        let bad = "[[patch]]\nname = 'x'\n[[patch]]\nid = 'A b'";
        assert_eq!(
            definitions(bad).unwrap().1,
            [
                "patch 1: an 'id' is of a to z, 0 to 9 and '_'",
                "'A b': an 'id' is of a to z, 0 to 9 and '_'"
            ]
        );
        // What cannot be read at all says where.
        let why = definitions("[[patch]]\nid = 'p'\nname = Two\n").unwrap_err();
        assert!(why.starts_with("line 3: "), "{why}");
        assert!(definitions("<html>").is_err() && definitions("[{}]").is_err());
        assert!(definitions("patch = 1").is_err());
    }

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("sins_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn put(path: PathBuf, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// What `launch` gets for a program, with what the sources have and what the user wants.
    #[test]
    fn a_program_is_made_of_the_patches_of_all_sources_the_first_of_which_counts() {
        let folder = folder("made");
        let file = program(1);
        let shown = Program { path: r"D:\a\Game.exe", file: &file };
        let urls = ["https://a.b/c/", "", "https://a.b/d", "https://a.b/c"].map(String::from);
        let known = || Known::of(&shown, &folder, &urls).unwrap();
        let wanted = |patch: &str| BTreeMap::from([(patch.to_string(), Raw::Bool(true))]);
        let patch = |id: &str, to: &str| {
            format!("[[patch]]\nid = '{id}'\nchange = [{{ find = '75 3F', replace = '{to}' }}]\n")
        };

        // Without a patch file there is nothing, and what is wanted changes nothing.
        let what = |known: &Known| known.files.iter().map(|f| f.shown.clone()).collect::<Vec<_>>();
        let online = ["https://a.b/c/game.exe.toml", "https://a.b/d/game.exe.toml"];
        assert_eq!(what(&known()), ["game.exe.toml", online[0], online[1]]);
        assert!(known().files.iter().all(|file| file.usable.is_none()));
        assert_eq!(known().made(&file, &wanted("game_x"), &Needs::default()), None);

        // That of an address is there with what others have, and the user's comes before all.
        put(folder.join(r"online\a.b+c\game.exe.toml"), &(patch("x", "01") + &patch("y", "02")));
        put(folder.join(r"online\a.b+gone\game.exe.toml"), &patch("z", "03"));
        put(folder.join(r"Someone\game.exe.toml"), &(patch("x", "04") + &patch("w", "05")));
        put(folder.join(r"another\other.exe.toml"), &patch("v", "06"));
        let all = known();
        assert_eq!(what(&all), ["game.exe.toml", r"Someone\game.exe.toml", online[0], online[1]]);
        let keys: Vec<&str> = all.offers().map(|offer| offer.key.as_str()).collect();
        assert_eq!(keys, ["game_x", "game_w", "game_y"]);
        assert_eq!(all.files[2].said, [r"'x' is that of Someone\game.exe.toml"]);
        assert_eq!(all.made(&file, &BTreeMap::new(), &Needs::default()), None);
        assert_eq!(all.made(&file, &wanted("game_x"), &Needs::default()).unwrap()[0x210], 0x04);
        // Two that are in the way of each other: the first is made.
        let two =
            BTreeMap::from(["game_w", "game_y"].map(|key| (key.to_string(), Raw::Bool(true))));
        assert_eq!(all.made(&file, &two, &Needs::default()).unwrap()[0x210], 0x05);
        // One that does not fit leaves it to the next, and one that is no patch file says so.
        put(folder.join(r"Someone\game.exe.toml"), &patch("x", "04").replace("75", "76"));
        put(folder.join("game.exe.toml"), "{}");
        let all = known();
        assert!(matches!(all.files[0].usable, Some(Err(_))));
        assert_eq!(all.made(&file, &wanted("game_x"), &Needs::default()).unwrap()[0x210], 0x01);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn each_address_has_a_folder_that_windows_can_have() {
        assert_eq!(folder_of("https://a.b:80/c/d?e=1"), "a.b_80+c+d_e_1");
        assert_eq!(folder_of("https://.."), "");
        assert_eq!(folder_of("a.b."), "a.b");
    }

    /// Answers `requests` requests for files by their path, with 404 for any other.
    fn serve(files: Vec<(&'static str, &'static str)>, requests: usize) -> String {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut stream in listener.incoming().take(requests).flatten() {
                let mut request = [0u8; 2048];
                let n = stream.read(&mut request).unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..n]).into_owned();
                let path = request.split_whitespace().nth(1).unwrap_or_default();
                let found = files.iter().find(|(name, _)| path == format!("/{name}"));
                let answer = match found {
                    Some((_, body)) => {
                        format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
                    }
                    None => {
                        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            .to_string()
                    }
                };
                let _ = stream.write_all(answer.as_bytes());
            }
        });
        base
    }

    #[test]
    fn what_is_kept_of_an_address_is_what_it_has() {
        let folder = folder("fetched");
        let base = serve(vec![("a.exe.toml", FILE), ("page.exe.toml", "<html>")], 6);
        let cancel = Cancel::new();
        let get = |file: &str| {
            fetch_file(&format!("{base}/{file}"), &folder.join("in").join(file), &cancel)
        };
        let kept = |file: &str| std::fs::read_to_string(folder.join("in").join(file)).ok();

        assert_eq!(get("a.exe.toml"), Ok(true));
        assert_eq!(get("a.exe.toml"), Ok(false));
        assert_eq!(kept("a.exe.toml").as_deref(), Some(FILE));
        std::fs::write(folder.join(r"in\a.exe.toml"), "").unwrap();
        assert_eq!(get("a.exe.toml"), Ok(true));
        assert_eq!(kept("a.exe.toml").as_deref(), Some(FILE));
        // An answer that is no patch file leaves what is there, and one that there is none does
        // not: whoever takes a patch back takes it from all.
        std::fs::write(folder.join(r"in\page.exe.toml"), "# old").unwrap();
        assert!(get("page.exe.toml").is_err());
        assert_eq!(kept("page.exe.toml").as_deref(), Some("# old"));
        std::fs::write(folder.join(r"in\none.exe.toml"), "# old").unwrap();
        assert_eq!(get("none.exe.toml"), Ok(true));
        assert_eq!(get("none.exe.toml"), Ok(false));
        assert_eq!(kept("none.exe.toml"), None);
        // Nor does a server that does not answer.
        assert!(
            fetch_file("http://127.0.0.1:1/a", &folder.join(r"in\a.exe.toml"), &cancel).is_err()
        );
        assert_eq!(kept("a.exe.toml").as_deref(), Some(FILE));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// Who says how a patch is, from the first that counts to the last.
    #[test]
    fn a_patch_is_as_the_user_says_or_a_plugin_or_its_file_or_the_game() {
        let mut file = program(1);
        file[0x240..0x243].copy_from_slice(&[0x6a, 1, 0x8b]);
        let image = Image::of(&file).unwrap();
        let text = "[[patch]]\nid = 'p'\nname = 'P'\ndefault = true\n\
                    change = [{ find = '75 3F', replace = '90 90' }]\n\
                    [[patch]]\nid = 'p'\nchange = [{ find = '75 3F', replace = '90 90' }]\n\
                    [[patch]]\nid = 'q'\nmin = 1\nmax = 9\n\
                    change = [{ find = '6A 01 8B', replace = '?? ##' }]";
        let (offers, said) = super::offers("Game.exe", &image, text, &[]).unwrap();
        assert_eq!(said, [""; 0]);
        let (p, q) = (&offers[0], &offers[1]);
        let needs = |said: &[(&str, &str)]| {
            let mut needs = Needs::default();
            said.iter().for_each(|(plugin, text)| needs.add(plugin, text));
            needs
        };
        let user = |to: Option<Raw>| to.map(|to| (p.key.clone(), to)).into_iter().collect();
        let (on, off) = (Raw::Bool(true), Raw::Bool(false));
        let plugin = |name: &str| Who::Plugin(name.to_string());

        let none = needs(&[]);
        assert_eq!(p.how(&user(None), &none), (on.clone(), Who::PatchFile));
        assert_eq!(q.how(&user(None), &none), (Raw::Int(1), Who::Game));
        // The plugin that comes first has a say, and one that says nothing that fits has none.
        let some = needs(&[("b", "game_p = false\n\ngame_q = 10"), ("a", "game_p = true\nbad")]);
        assert_eq!(some.said, ["a says 'bad', which is no patch"]);
        assert_eq!(p.how(&user(None), &some), (off.clone(), plugin("b")));
        assert_eq!(q.how(&user(None), &some), (Raw::Int(1), Who::Game));
        assert_eq!(p.how(&user(Some(on.clone())), &some), (on.clone(), Who::User));
        // What the user reads is what it is without a word of theirs, and why.
        let setting = p.setting("a.toml", &some);
        assert_eq!(setting.default, Some(off));
        assert!(format!("{setting:?}").contains("默认值由插件 b 指定"));
        assert_eq!(p.setting("a.toml", &none).default, Some(on));

        for (default, is) in [
            ("'x'", "'default' is no true or false, and no number"),
            ("3", "'default': it is true or false"),
        ] {
            let text = text.replacen("true", default, 1);
            assert_eq!(definitions(&text).unwrap().1, [format!("'p': {is}")]);
        }
    }

    #[test]
    fn a_program_without_any_patch_file_waits_for_the_first() {
        let folder = folder("first");
        let (fetch, jobs) = mpsc::channel();
        let online = Arc::new(Online::new(fetch));
        let urls = ["https://a.b".to_string()];
        let sources = |name: &str| super::sources(&folder, &urls, name);
        let long = Duration::from_secs(20);
        let took = |name: &str, patience: Duration| {
            let start = Instant::now();
            online.wait_for_first(name, &sources(name), patience);
            start.elapsed()
        };

        // Until it comes, or is known not to.
        let answers = online.clone();
        let server = std::thread::spawn(move || {
            let (url, to): (String, PathBuf) = jobs.recv().unwrap();
            assert_eq!(url, "https://a.b/a.exe.toml");
            std::thread::sleep(Duration::from_millis(200));
            put(to, "# here");
            answers.answered(&url);
            jobs
        });
        let waited = took("a.exe", long);
        assert!(waited >= Duration::from_millis(200) && waited < long / 2, "{waited:?}");
        let jobs = server.join().unwrap();
        // One that is there is enough, and it is not asked for twice.
        assert!(took("a.exe", long) < long / 2);
        assert!(jobs.try_recv().is_err());
        // In vain, which is enough for all programs.
        assert!(took("b.exe", Duration::from_millis(100)) >= Duration::from_millis(100));
        assert!(took("c.exe", long) < long / 2);
        // The thread that asks ends with the plugin.
        online.stop();
        while jobs.try_recv().is_ok() {}
        assert!(jobs.recv().is_err());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
