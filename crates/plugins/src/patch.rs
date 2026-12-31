//! Built-in `patch` plugin: changes to the code of the game that the user turns on, made in
//! memory when the game starts (`Launch::on_program`). The files of the game stay as they are, and
//! sins has no patch of its own: what there is to turn on comes from patch files.
//!
//! A patch file is for one program of the game, and is called after it, all in lower case:
//! - `<file name of the program>-<time of its build>.json` for one build of it, the time being
//!   the `TimeDateStamp` of the program in hex, such as `chusanapp.exe-6ad0af0b.json`. That time
//!   is the same in every copy of a build, however it was unpacked, which the entry point is not.
//! - `<file name of the program>.json` for every build, such as `chusanapp.exe.json`, which is
//!   for patches that find their places themselves.
//!
//! Patches of one name are one patch, for builds that differ: the first that fits counts, and
//! those of the file for the build come first.
//!
//! The files are in the folder `sins\patches` next to that of the plugins. One puts them there by
//! hand, or names an address in `[patch] url`: sins then asks it for `<url>/<file>` for each
//! program that it starts, once each time sins runs, and again when the page of the plugin says so.
//! What comes takes the place of the file that was there; where nothing comes, that file stays. A
//! game does not wait for it: it gets the patches of the files that are there when it starts. The
//! programs are those that sins starts itself: with `launch` turned off, there are none to patch,
//! and the DLLs of a game are none.
//!
//! In a file is a list of patches as spice2x has them (its `patches.json`), of which those of
//! two types are taken. Each has a name, a description, and places, with the name of the module
//! (`dllName`):
//! - `memory` says where each place is: where in the module (`offset`), and the bytes without
//!   and with the patch (`dataDisabled`, `dataEnabled`) in hex. Unlike there, `offset` is where
//!   in the module as it is loaded, from its start, and not where in its file: copies of a build
//!   differ in how their files are laid out, and not in memory.
//! - `signature` says what is there: the bytes in hex, with `??` for any (`signature`), and
//!   those that go in their place (`replacement`), from `offset` in them on, `??` being what
//!   stays. Unlike there, bytes that are found more than once are no place, unless `usage` says
//!   which of them, from 0; and one with several places has them in a list `patches`, as
//!   `memory` does.
//!
//! Each patch is a setting of `[patch.set]`, on or off, and without the user saying anything it
//! is as the file of the game has it: a patch that the file comes with stays, and can be turned
//! off as well. A patch whose places have neither the one nor the other in the file is of another
//! build: it is not offered, and the log says where it does not fit. A program that is packed
//! comes here as what it unpacks to (`crackproof.rs`): its patch file is the same, since the time of
//! its build is.
//!
//! - Setting `url`, and `set.<program>_<patch>` for each patch.
//! - State `items`: what the page shows, one program per line,
//!   `<program>\t<patch file>\t<state>\t<note>`, the state being `none`, `ready`, `fetching` or
//!   `failed`. State `folder`: where the patch files are.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};

use serde_json::Value as Json;
use sins_plugin::launch::{Launch, Program};
use sins_plugin::settings::{Setting, Table};
use sins_plugin::sins::Sins;
use sins_plugin::web::{Http, Page, Response, WebUi};
use sins_plugin::{config, text, Ctx, MergeMode, Plugin, Result, State, Update, When};
use winhook::dprintf;

use crate::update::{http_get, Cancel};

/// Next to the folder of the plugins.
const FOLDER: &str = "patches";
const MAX_FILE_BYTES: usize = 4 * 1024 * 1024;

config! {
    #[name(en = "Patches", zh = "补丁", ja = "パッチ")]
    #[doc(
        en = "Changes to the code of the game, made in memory when it starts. The files of the game are not changed. Which patches there are is up to the patch files in the folder sins\\patches.",
        zh = "对游戏代码的修改，在游戏启动时写入内存，不改动游戏文件。有哪些补丁取决于 sins\\patches 文件夹中的补丁文件。",
        ja = "ゲームのコードへの変更。起動時にメモリ上で行い、ゲームのファイルは変更しません。使えるパッチは sins\\patches フォルダーのパッチファイルで決まります。",
    )]
    pub struct Settings {
        #[name(en = "Patch address", zh = "补丁地址", ja = "パッチのアドレス")]
        #[doc(
            en = "The address of a folder of patch files on a server. Must be an https:// address. Each time sins starts, it gets the patch file of each program of the game from it, and the patches that fit are listed below. Empty: only the files that are in sins\\patches are used.",
            zh = "服务器上存放补丁文件的目录地址，须为 https:// 地址。sins 每次启动时从该地址取得游戏各程序对应的补丁文件，适用的补丁会列在下方。留空则只使用 sins\\patches 中已有的文件。",
            ja = "サーバー上のパッチファイルのフォルダーのアドレス。https:// のアドレスに限ります。sins は起動のたびに、ゲームの各プログラムのパッチファイルをここから取得し、適用できるパッチを以下に並べます。空欄なら sins\\patches にあるファイルだけを使います。",
        )]
        url: String = "",
        #[name(en = "Patches", zh = "各补丁的开关", ja = "各パッチの設定")]
        #[doc(
            en = "Each patch of the patch files, on or off. A patch that is not set here stays as the file of the game has it. Takes effect when the game starts again.",
            zh = "补丁文件中各补丁的开关。未在此设置的补丁保持游戏文件中的原状。重新启动游戏后生效。",
            ja = "パッチファイルの各パッチのオン・オフ。ここで設定しないパッチは、ゲームのファイルのままです。ゲームの再起動後に反映されます。",
        )]
        set: Table<bool>,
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
    fn place(&self, at: u32, len: usize) -> Option<std::ops::Range<usize>> {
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
                if here.iter().zip(pattern).all(|(byte, want)| want.is_none_or(|w| w == *byte)) {
                    found.push(*start + first as u32);
                }
            }
        }
        found
    }
}

impl Signature {
    /// The place of `image` that is like this, whether that has the patch or not: only the bytes
    /// that the patch changes, each part of them that is in one piece.
    fn spots(&self, image: &Image) -> std::result::Result<Vec<Spot>, String> {
        // The one without the patch is it. What the patch makes of it may be like much else, so
        // that is looked for only if there is none, or to count all of them.
        let mut found = image.find(&self.off);
        if found.is_empty() || self.usage.is_some() {
            found.extend(image.find(&self.on));
            found.sort_unstable();
            found.dedup();
        }
        let what = "what it looks for is";
        let first = match (self.usage, &found[..]) {
            (Some(n), found) => *found.get(n).ok_or(format!(
                "{what} there {} times, and not {}",
                found.len(),
                n + 1
            ))?,
            (None, [one]) => *one,
            (None, []) => return Err(format!("{what} not there")),
            (None, _) => return Err(format!("{what} there {} times", found.len())),
        };
        let has = image.at(first, self.off.len()).ok_or(format!("{what} not in one part"))?;
        let mut spots: Vec<Spot> = Vec::new();
        for (n, ((off, on), has)) in self.off.iter().zip(&self.on).zip(has).enumerate() {
            let (Some(on), true) = (on, off != on) else { continue };
            let at = first + n as u32;
            // What was there before the patch is not known, so there is no turning it off.
            if off.is_none() && *on == *has {
                return Err(format!("{}+{at:x} has the patch already", self.module));
            }
            let off = off.unwrap_or(*has);
            match spots.last_mut() {
                Some(last) if last.at + last.on.len() as u32 == at => {
                    last.off.push(off);
                    last.on.push(*on);
                }
                _ => spots.push(Spot {
                    module: self.module.clone(),
                    at,
                    off: vec![off],
                    on: vec![*on],
                }),
            }
        }
        Ok(spots)
    }
}

/// One place of a patch, in the program that it was looked for in.
#[derive(Clone, Debug, PartialEq)]
struct Spot {
    module: String,
    at: u32,
    off: Vec<u8>,
    on: Vec<u8>,
}

/// Bytes of which some may be any.
type Pattern = Vec<Option<u8>>;

/// What is at one place of a patch, wherever that is.
#[derive(Clone, Debug, PartialEq)]
struct Signature {
    module: String,
    /// Without the patch and with it, of one length.
    off: Pattern,
    on: Pattern,
    /// Which of those that are found, if there may be more than one.
    usage: Option<usize>,
}

/// One place of a patch as a file has it.
#[derive(Clone, Debug, PartialEq)]
enum Sought {
    At(Spot),
    Like(Signature),
}

/// A patch as a file has it.
#[derive(Clone, Debug, PartialEq)]
struct Definition {
    name: String,
    about: String,
    places: Vec<Sought>,
}

fn hex(text: &str) -> Option<Vec<u8>> {
    let digits: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if digits.is_empty() || digits.len() % 2 != 0 {
        return None;
    }
    let pairs = digits.chunks(2).map(|pair| std::str::from_utf8(pair).ok());
    pairs.map(|pair| u8::from_str_radix(pair?, 16).ok()).collect()
}

/// Hex in which `??`, or `XX`, is any byte.
fn pattern(text: &str) -> Option<Pattern> {
    let digits: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if digits.is_empty() || digits.len() % 2 != 0 {
        return None;
    }
    let byte = |pair: &[u8]| match pair {
        b"??" | b"XX" => Some(None),
        pair => Some(Some(hex(std::str::from_utf8(pair).ok()?)?[0])),
    };
    digits.chunks(2).map(byte).collect()
}

fn signature(place: &Json) -> std::result::Result<Signature, String> {
    let text = |key: &str| place.get(key).and_then(Json::as_str).ok_or(format!("no {key}"));
    let number = |key: &str| match place.get(key) {
        None => Ok(None),
        Some(n) => n.as_u64().map(|n| Some(n as usize)).ok_or(format!("{key} is no number")),
    };
    let off = pattern(text("signature")?).ok_or("signature is not in hex")?;
    let instead = pattern(text("replacement")?).ok_or("replacement is not in hex")?;
    let from = number("offset")?.unwrap_or(0);
    let mut on = off.clone();
    let part = from.checked_add(instead.len()).and_then(|end| on.get_mut(from..end));
    for (byte, instead) in part.ok_or("replacement goes beyond signature")?.iter_mut().zip(instead)
    {
        *byte = instead.or(*byte);
    }
    if off == on {
        return Err("replacement changes nothing".to_string());
    }
    if longest(&off).is_empty() || longest(&on).is_empty() {
        return Err("signature is of any bytes".to_string());
    }
    Ok(Signature { module: text("dllName")?.to_string(), off, on, usage: number("usage")? })
}

/// The longest part of `pattern` that is not of any bytes.
fn longest(pattern: &Pattern) -> std::ops::Range<usize> {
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

fn spot(place: &Json) -> std::result::Result<Spot, String> {
    let text = |key: &str| place.get(key).and_then(Json::as_str).ok_or(format!("no {key}"));
    let at = place.get("offset").and_then(Json::as_u64).ok_or("no offset")?;
    let at = u32::try_from(at).map_err(|_| "an offset that is in no module")?;
    let off = hex(text("dataDisabled")?).ok_or("dataDisabled is not in hex")?;
    let on = hex(text("dataEnabled")?).ok_or("dataEnabled is not in hex")?;
    if off.len() != on.len() {
        return Err("dataDisabled and dataEnabled are not of one length".to_string());
    }
    Ok(Spot { module: text("dllName")?.to_string(), at, off, on })
}

/// The patches of a file, and what it has that is not taken, each with why.
fn definitions(json: &str) -> std::result::Result<(Vec<Definition>, Vec<String>), String> {
    let json: Json =
        serde_json::from_str(json.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
    let list = json.as_array().ok_or("it is not a list of patches")?;
    let (mut taken, mut left) = (Vec::new(), Vec::new());
    for patch in list {
        let text = |key: &str| patch.get(key).and_then(Json::as_str).unwrap_or_default().trim();
        // One without a name says something of the file, and a group is none.
        let (name, kind) = (text("name"), text("type"));
        if name.is_empty() || kind == "group" {
            continue;
        }
        let places = patch.get("patches").and_then(Json::as_array).map(Vec::as_slice);
        let places: std::result::Result<Vec<Sought>, String> = match kind {
            "memory" => {
                places.unwrap_or_default().iter().map(|p| spot(p).map(Sought::At)).collect()
            }
            // spice2x has the one place in the patch itself.
            "signature" => places
                .unwrap_or(std::slice::from_ref(patch))
                .iter()
                .map(|p| signature(p).map(Sought::Like))
                .collect(),
            _ => {
                left.push(format!("'{name}': patches of the type '{kind}' are not taken yet"));
                continue;
            }
        };
        match places {
            Ok(places) if !places.is_empty() => {
                let about = [text("description"), text("caution")];
                let about: Vec<&str> = about.into_iter().filter(|part| !part.is_empty()).collect();
                taken.push(Definition { name: name.to_string(), about: about.join(" "), places });
            }
            Ok(_) => left.push(format!("'{name}': it has no places")),
            Err(why) => left.push(format!("'{name}': {why}")),
        }
    }
    Ok((taken, left))
}

/// Whether the file of the game has a patch, by what `read` finds at each of its places. `Err`
/// says where it has neither, or both: the patch is of another build then.
fn on_disk(
    spots: &[Spot],
    read: impl Fn(&Spot) -> Option<Vec<u8>>,
) -> std::result::Result<bool, String> {
    let mut found: Option<bool> = None;
    for spot in spots {
        let at = format!("{}+{:x}", spot.module, spot.at);
        let bytes = read(spot).ok_or(format!("{at} is not in the file"))?;
        let on = match bytes {
            bytes if bytes == spot.on => true,
            bytes if bytes == spot.off => false,
            bytes => {
                let has: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
                return Err(format!("{at} has {has}"));
            }
        };
        if found.is_some_and(|before| before != on) {
            return Err(format!(
                "{at} is {}, and other places are not",
                if on { "on" } else { "off" }
            ));
        }
        found = Some(on);
    }
    found.ok_or_else(|| "it has no places".to_string())
}

/// A name as a key of the config has it: lower case letters, digits and `_`.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        match c.is_ascii_alphanumeric() {
            true => out.push(c.to_ascii_lowercase()),
            false if !out.ends_with('_') && !out.is_empty() => out.push('_'),
            false => {}
        }
    }
    let out = out.trim_end_matches('_');
    if out.is_empty() {
        "patch".to_string()
    } else {
        out.to_string()
    }
}

/// The patch files of a program, that of its build first: its file name in lower case, with the
/// time of its build and without.
fn files_of(name: &str, timestamp: u32) -> [String; 2] {
    let name = name.to_ascii_lowercase();
    [format!("{name}-{timestamp:08x}.json"), format!("{name}.json")]
}

/// A patch that fits the game, with whether its file has it.
struct Offer {
    /// `<program>_<patch>`, as `[patch.set]` and the hook have it.
    key: String,
    program: String,
    name: String,
    about: String,
    spots: Vec<Spot>,
    on_disk: bool,
}

impl Offer {
    /// Has the patch on or off in `file`, which is the program as `image` has it but for other
    /// patches, unless it is so already. `Err` says where another patch is in the way.
    fn turn(&self, on: bool, image: &Image, file: &mut [u8]) -> std::result::Result<(), String> {
        if on == self.on_disk {
            return Ok(());
        }
        let place = |spot: &Spot| image.place(spot.at, spot.on.len());
        let sides = |spot: &Spot| match on {
            true => (spot.off.clone(), spot.on.clone()),
            false => (spot.on.clone(), spot.off.clone()),
        };
        for spot in &self.spots {
            if place(spot).and_then(|place| file.get(place)) != Some(&sides(spot).0[..]) {
                let (module, at) = (&spot.module, spot.at);
                return Err(format!("another patch has changed {module}+{at:x}"));
            }
        }
        for spot in &self.spots {
            if let Some(place) = place(spot).and_then(|place| file.get_mut(place)) {
                place.copy_from_slice(&sides(spot).1);
            }
        }
        Ok(())
    }

    fn setting(&self) -> Setting {
        let name = format!("{}: {}", self.program, self.name);
        let mut setting = Setting::new(format!("set.{}", self.key), Some(self.on_disk));
        for lang in ["en", "zh", "ja"] {
            setting = setting.text(lang, &name, &self.about);
        }
        setting
    }
}

/// Adds what a patch file gives for the program called `name` to `all`, what other files gave for
/// it: the patches that fit. Returns what to say of the others.
fn offers(
    name: &str,
    image: &Image,
    json: &str,
    all: &mut Vec<Offer>,
) -> std::result::Result<Vec<String>, String> {
    let stem = Path::new(name).file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let (patches, mut said) = definitions(json)?;
    let read = |spot: &Spot| image.at(spot.at, spot.off.len()).map(<[u8]>::to_vec);
    let find = |place: Sought| {
        let module = match &place {
            Sought::At(spot) => &spot.module,
            Sought::Like(like) => &like.module,
        };
        if !module.eq_ignore_ascii_case(name) {
            return Err(format!("it changes {module}"));
        }
        match place {
            Sought::At(spot) => Ok(vec![spot]),
            Sought::Like(like) => like.spots(image),
        }
    };
    let mut unfit = Vec::new();
    for Definition { name: patch, about, places } in patches {
        if all.iter().any(|offer| offer.name == patch) {
            continue;
        }
        let spots: std::result::Result<Vec<_>, String> = places.into_iter().map(find).collect();
        let spots = spots.map(|spots| spots.concat());
        match spots.and_then(|spots| Ok((on_disk(&spots, read)?, spots))) {
            Ok((on_disk, spots)) => {
                let base = format!("{}_{}", slug(&stem), slug(&patch));
                let taken = |key: &str| all.iter().any(|offer| offer.key == key);
                let key = match taken(&base) {
                    false => base,
                    true => (2..).map(|n| format!("{base}_{n}")).find(|key| !taken(key)).unwrap(),
                };
                all.push(Offer {
                    key,
                    program: name.to_string(),
                    name: patch,
                    about,
                    spots,
                    on_disk,
                });
            }
            Err(why) => unfit.push((patch, why)),
        }
    }
    unfit.retain(|(patch, _)| !all.iter().any(|offer| offer.name == *patch));
    unfit.dedup();
    said.extend(
        unfit.iter().map(|(patch, why)| format!("'{patch}' is not for this {name}: {why}")),
    );
    Ok(said)
}

/// Gets the patch file `file` from the address `base` and keeps it in `folder`, in place of the
/// one that is there. What is no list of patches is not kept: a server may answer with a page of
/// its own.
fn fetch_file(
    base: &str,
    file: &str,
    folder: &Path,
    cancel: &Cancel,
) -> std::result::Result<(), String> {
    let base = base.trim().trim_end_matches('/');
    let bytes = http_get(&format!("{base}/{file}"), MAX_FILE_BYTES, cancel, None)?;
    let json = String::from_utf8(bytes).map_err(|e| e.to_string())?;
    definitions(&json)?;
    let temp = folder.join(format!("{file}.tmp"));
    let write = std::fs::create_dir_all(folder)
        .and_then(|()| std::fs::write(&temp, json))
        .and_then(|()| std::fs::rename(&temp, folder.join(file)));
    write.map_err(|e| e.to_string())
}

/// What a patch file has for a program.
struct Checked {
    file: String,
    offers: Vec<Offer>,
    /// What to say of it.
    said: Vec<String>,
    /// `None` without the file, and why it cannot be used if it cannot.
    usable: Option<std::result::Result<(), String>>,
}

/// A program that sins starts, with what its patch files have for it.
struct Known {
    name: String,
    files: Vec<Checked>,
}

impl Known {
    /// Looks at what the files in `folder` have for `program`. `None` if it is no program.
    fn of(program: &Program, folder: &Path) -> Option<Self> {
        let image = Image::of(program.file)?;
        let name = program.name().to_string();
        let mut all = Vec::new();
        let check = |file: String| {
            let before = all.len();
            let (said, usable) = match std::fs::read_to_string(folder.join(&file)) {
                Ok(json) => match offers(&name, &image, &json, &mut all) {
                    Ok(said) => (said, Some(Ok(()))),
                    Err(why) => (vec![format!("{file} cannot be used: {why}")], Some(Err(why))),
                },
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Vec::new(), None),
                Err(e) => (vec![format!("{file} cannot be read: {e}")], Some(Err(e.to_string()))),
            };
            (file, all.len() - before, said, usable)
        };
        let files = files_of(&name, image.timestamp).map(check);
        let mut all = all.into_iter();
        let files = files.into_iter().map(|(file, count, said, usable)| Checked {
            offers: all.by_ref().take(count).collect(),
            file,
            said,
            usable,
        });
        let files = files.collect();
        Some(Self { name, files })
    }

    fn offers(&self) -> impl Iterator<Item = &Offer> {
        self.files.iter().flat_map(|file| &file.offers)
    }

    /// `file`, which this is about, with the patches on and off that are `wanted` so, or `None`
    /// if it has them so.
    fn made(&self, file: &[u8], wanted: &BTreeMap<String, bool>) -> Option<Vec<u8>> {
        let image = Image::of(file)?;
        let mut made = file.to_vec();
        for offer in self.offers() {
            let on = wanted.get(&offer.key).copied().unwrap_or(offer.on_disk);
            if let Err(why) = offer.turn(on, &image, &mut made) {
                dprintf!("Patch: {}: '{}' is left as it is: {why}\n", self.name, offer.name);
            }
        }
        (made != file).then_some(made)
    }
}

enum Wake {
    /// Something that is said of the patches is another.
    Look,
    /// The patch files are to be asked for again.
    Fetch,
    /// A patch file has come, or has not.
    Fetched(String, std::result::Result<(), String>),
    Stop,
}

struct Patcher {
    ctx: Ctx,
    lang: String,
    folder: PathBuf,
    items: State,
    launch: When<Launch>,
    /// The programs as `launch` has shown them last.
    known: Arc<Mutex<Vec<Known>>>,
    wanted: Arc<Mutex<(String, BTreeMap<String, bool>)>>,
    /// What the last fetch said of each patch file.
    fetched: Mutex<BTreeMap<String, (&'static str, String)>>,
    /// What was said of each program, so that it is said once.
    said: Mutex<BTreeMap<String, Vec<String>>>,
    /// The patch files that were asked for since sins runs.
    asked: Mutex<std::collections::BTreeSet<String>>,
    /// To the thread that fetches: an address and a patch file.
    fetch: mpsc::Sender<(String, String)>,
}

impl Patcher {
    /// Tells the user and the page of the patches that there are.
    fn look(&self) {
        let (mut settings, mut items) = (Vec::new(), Vec::new());
        let wanted = self.wanted.lock().unwrap().1.clone();
        for Known { name, files } in self.known.lock().unwrap().iter() {
            for Checked { file, offers, said, usable } in files {
                let mut said = said.clone();
                let turned = offers.iter().filter_map(|offer| {
                    let on = *wanted.get(&offer.key)?;
                    let how = if on { "on" } else { "off" };
                    (on != offer.on_disk).then(|| format!("{} {how}", offer.name))
                });
                let turned: Vec<String> = turned.collect();
                if !turned.is_empty() {
                    said.push(format!("{name}: {}", turned.join(", ")));
                }
                settings.extend(offers.iter().map(Offer::setting));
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
                    None => {
                        let fetched = self.fetched.lock().unwrap().get(file).cloned();
                        fetched.unwrap_or(("none", String::new()))
                    }
                };
                let mut told = self.said.lock().unwrap();
                if told.get(file) != Some(&said) {
                    for line in &said {
                        dprintf!("Patch: {line}\n");
                    }
                    told.insert(file.clone(), said);
                }
                items.push(format!("{name}\t{file}\t{state}\t{note}"));
            }
        }
        let _ = self.ctx.describe_settings(&settings);
        self.items.set(items.join("\n").as_bytes());
    }

    /// Asks the address of the settings for the patch file of each program that was not asked
    /// for yet. The files come on another thread: no game waits for a server.
    fn ask(&self) {
        let base = self.wanted.lock().unwrap().0.trim().to_string();
        if base.is_empty() {
            return;
        }
        let mut new = false;
        let files = |known: &Known| known.files.iter().map(|c| c.file.clone()).collect::<Vec<_>>();
        let files: Vec<String> = self.known.lock().unwrap().iter().flat_map(files).collect();
        for file in files {
            if self.asked.lock().unwrap().insert(file.clone()) {
                self.fetched.lock().unwrap().insert(file.clone(), ("fetching", String::new()));
                new |= self.fetch.send((base.clone(), file)).is_ok();
            }
        }
        if new {
            self.look();
        }
    }

    /// Takes note of what came of asking for `file`.
    fn fetched(&self, file: String, got: std::result::Result<(), String>) {
        let mut fetched = self.fetched.lock().unwrap();
        match got {
            Ok(()) => {
                dprintf!("Patch: {file} is fetched\n");
                fetched.remove(&file);
                // What it has for the program is found out when `launch` shows it again.
                let _ = self.launch.get().map(|launch| launch.look_again());
            }
            // The server has none by this name, which is nothing gone wrong.
            Err(why) if why == "HTTP status 404" => {
                dprintf!("Patch: the server has no {file}\n");
                fetched.remove(&file);
            }
            Err(why) => {
                dprintf!("Patch: {file} is not fetched: {why}\n");
                fetched.insert(file, ("failed", why));
            }
        }
        drop(fetched);
        self.look();
    }
}

pub struct Patch {
    wanted: Arc<Mutex<(String, BTreeMap<String, bool>)>>,
    wake: mpsc::Sender<Wake>,
}

fn wanted(settings: &Settings) -> (String, BTreeMap<String, bool>) {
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
        let (look, shown, wants, from) =
            (wake.clone(), known.clone(), wanted.clone(), folder.clone());
        let launch = ctx.when_service("launch", move |_, launch| {
            let (look, shown, wants, from) =
                (look.clone(), shown.clone(), wants.clone(), from.clone());
            let launch = Launch(launch);
            launch.on_program(move |program| {
                let now = Known::of(program, &from)?;
                let wanted = wants.lock().unwrap().1.clone();
                let made = now.made(program.file, &wanted);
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
        let (fetch, jobs) = mpsc::channel::<(String, String)>();
        let patcher = Patcher {
            ctx,
            lang: sins.language().unwrap_or_default(),
            folder,
            items: svc.state("items", MergeMode::Latest)?,
            launch,
            known,
            wanted: wanted.clone(),
            fetched: Mutex::default(),
            said: Mutex::default(),
            asked: Mutex::default(),
            fetch,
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
        let (fetching, came, to) = (cancel.clone(), wake.clone(), patcher.folder.clone());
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
                        patcher.asked.lock().unwrap().clear();
                        patcher.ask();
                    }
                    Ok(Wake::Fetched(file, got)) => patcher.fetched(file, got),
                    Ok(Wake::Stop) | Err(_) => return,
                }
            }
        })?;
        // It ends when the thread above does, which has the other end.
        ctx.spawn("patch-fetch", move |_| {
            while let Ok((base, file)) = jobs.recv() {
                let got = fetch_file(&base, &file, &to, &fetching);
                let _ = came.send(Wake::Fetched(file, got));
            }
        })?;
        // After the thread, so that this runs before it is waited for: the last one added runs
        // first.
        let told = wake.clone();
        ctx.on_stop(move || {
            cancel.abort();
            let _ = told.send(Wake::Stop);
        });
        Ok(Self { wanted, wake })
    }

    fn update(&mut self, _: Ctx, settings: Settings) -> Result<Update> {
        let now = wanted(&settings);
        // Another address is asked at once.
        let another = now.0.trim() != self.wanted.lock().unwrap().0.trim();
        *self.wanted.lock().unwrap() = now;
        let _ = self.wake.send(if another { Wake::Fetch } else { Wake::Look });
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
    fn a_patch_file_is_called_after_the_program_and_the_time_of_its_build() {
        let file = program(0x6ad0af0b);
        let image = Image::of(&file).unwrap();
        assert_eq!(
            files_of("chusanApp.exe", image.timestamp),
            ["chusanapp.exe-6ad0af0b.json", "chusanapp.exe.json"]
        );
        assert!(Image::of(b"MZ no program").is_none());
        // Places are where the program is in memory, wherever that is in the file.
        assert_eq!(image.at(0x1010, 2), Some(&[0x75, 0x3f][..]));
        assert_eq!(image.at(0x3020, 1), Some(&[0x01][..]));
        assert_eq!(image.at(0x210, 2), None);
        assert_eq!(image.at(0x11ff, 2), None);
    }

    const FILE: &str = r#"[
        {"version": "of a server"},
        {"type": "group", "id": "g", "name": "Sound", "description": ""},
        {"name": "Two channels", "description": "For speakers.", "caution": "May be silent.",
         "type": "memory", "group": "g",
         "patches": [{"dllName": "game.exe", "offset": 4112, "dataDisabled": "753F", "dataEnabled": "90 90"}]},
        {"name": "Shared sound", "description": "", "type": "memory",
         "patches": [{"dllName": "game.exe", "offset": 12320, "dataDisabled": "01", "dataEnabled": "00"},
                     {"dllName": "game.exe", "offset": 4112, "dataDisabled": "eb3f", "dataEnabled": "753f"}]},
        {"name": "Of another build", "description": "", "type": "memory",
         "patches": [{"dllName": "game.exe", "offset": 4113, "dataDisabled": "aa", "dataEnabled": "bb"}]},
        {"name": "Shared sound", "description": "again", "type": "memory",
         "patches": [{"dllName": "game.exe", "offset": 12320, "dataDisabled": "00", "dataEnabled": "01"}]},
        {"name": "A number", "description": "", "type": "number",
         "patch": {"dllName": "game.exe", "offset": 1, "size": 4, "min": 0, "max": 9}}
    ]"#;

    #[test]
    fn the_patches_of_a_file_that_fit_the_program_are_offered_as_its_file_has_them() {
        let (patches, left) = definitions(FILE).unwrap();
        assert_eq!(patches.len(), 4);
        assert_eq!(patches[0].about, "For speakers. May be silent.");
        assert!(matches!(&patches[0].places[..], [Sought::At(spot)] if spot.on == [0x90, 0x90]));
        assert_eq!(left, ["'A number': patches of the type 'number' are not taken yet"]);
        assert!(definitions("<html>").is_err() && definitions("{}").is_err());

        let file = program(1);
        let image = Image::of(&file).unwrap();
        let mut offers = Vec::new();
        let said = super::offers("Game.exe", &image, FILE, &mut offers).unwrap();
        let keys: Vec<(&str, bool)> = offers.iter().map(|o| (o.key.as_str(), o.on_disk)).collect();
        // The first shared sound has one place off and one on; the other is on in the file, and
        // is the one that counts.
        assert_eq!(keys, [("game_two_channels", false), ("game_shared_sound", true)]);
        assert_eq!(
            said,
            [
                "'A number': patches of the type 'number' are not taken yet",
                "'Of another build' is not for this Game.exe: game.exe+1011 has 3f",
            ]
        );

        // As the file has it, there is nothing to change; the other way, each place is.
        let turned = |offer: &Offer, on: bool| {
            let mut made = file.clone();
            offer.turn(on, &image, &mut made).map(|()| made)
        };
        assert_eq!(turned(&offers[0], false).as_ref(), Ok(&file));
        let on = turned(&offers[0], true).unwrap();
        assert_eq!(on[0x210..0x212], [0x90, 0x90]);
        assert_eq!(on.iter().zip(&file).filter(|(a, b)| a != b).count(), 2);
        // Nor is a place changed that another patch has changed already.
        let mut made = on;
        let twice = offers[0].turn(true, &image, &mut made);
        assert_eq!(twice, Err("another patch has changed game.exe+1010".to_string()));
        // What another file has by a name that is there already does not count.
        let said = super::offers("Game.exe", &image, FILE, &mut offers).unwrap();
        assert_eq!((offers.len(), said.len()), (2, 2));
        // One that the file comes with can be turned off.
        assert_eq!(turned(&offers[1], true).as_ref(), Ok(&file));
        assert_eq!(turned(&offers[1], false).unwrap()[0x420], 0x00);
        let setting = offers[1].setting();
        assert_eq!(setting.key, "set.game_shared_sound");
    }

    /// What `launch` gets for a program, with the files in the folder and what the user wants.
    #[test]
    fn a_program_is_made_with_the_patches_that_are_wanted() {
        let folder = std::env::temp_dir().join(format!("sins_made_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = program(1);
        let shown = Program { path: r"D:\a\Game.exe", file: &file };
        let known = || Known::of(&shown, &folder).unwrap();
        let wanted = |patch: &str| BTreeMap::from([(patch.to_string(), true)]);

        // Without a patch file there is nothing, and what is wanted changes nothing.
        assert!(known().files.iter().all(|file| file.usable.is_none()));
        assert_eq!(known().made(&file, &wanted("game_two_channels")), None);
        // The file for every build has what that for this build does not have.
        std::fs::write(folder.join("game.exe.json"), FILE).unwrap();
        std::fs::write(folder.join("game.exe-00000001.json"), "[]").unwrap();
        let count = |known: Known| known.files.iter().map(|f| f.offers.len()).collect::<Vec<_>>();
        assert_eq!(count(known()), [0, 2]);
        assert_eq!(known().made(&file, &BTreeMap::new()), None);
        assert_eq!(known().made(&file, &wanted("game_shared_sound")), None);
        let made = known().made(&file, &wanted("game_two_channels")).unwrap();
        assert_eq!(made[0x210..0x212], [0x90, 0x90]);
        // One that is no list says so, and the other counts still.
        std::fs::write(folder.join("game.exe-00000001.json"), "{}").unwrap();
        assert!(matches!(known().files[0].usable, Some(Err(_))));
        assert_eq!(count(known()), [0, 2]);
        // What a patch file says of another module is not for programs.
        let other = FILE.replace("game.exe", "other.dll");
        std::fs::write(folder.join("game.exe.json"), other).unwrap();
        let why = &known().files[1].said[1];
        assert_eq!(why, "'Two channels' is not for this Game.exe: it changes other.dll");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_patch_that_says_what_is_at_its_places_finds_them_in_any_build() {
        let mut file = program(1);
        // The same bytes twice, a third time with the patch, and some of another kind.
        file[0x240..0x246].copy_from_slice(&[0x85, 0xc0, 0x74, 0x11, 0x22, 0x33]);
        file[0x260..0x266].copy_from_slice(&[0x85, 0xc0, 0x74, 0x44, 0x22, 0x33]);
        file[0x280..0x286].copy_from_slice(&[0x85, 0xc0, 0xeb, 0x55, 0x22, 0x33]);
        file[0x440..0x448].copy_from_slice(&[0xfa, 1, 2, 3, 0xf5, 4, 5, 6]);
        let image = Image::of(&file).unwrap();
        let of = |rest: &str| {
            let json =
                format!(r#"[{{"name": "P", "type": "signature", "dllName": "game.exe", {rest}}}]"#);
            let mut all = Vec::new();
            let said = offers("Game.exe", &image, &json, &mut all).unwrap();
            (all, said)
        };
        let places = |rest: &str| {
            let (offers, said) = of(rest);
            assert_eq!(said, [""; 0]);
            let on = offers[0].on_disk;
            let spots = offers[0].spots.iter();
            (on, spots.map(|s| (s.at, s.off.clone(), s.on.clone())).collect::<Vec<_>>())
        };
        let like = r#""signature": "85 C0 74 ?? 22 33", "replacement": "EB", "offset": 2"#;

        // Only what changes is a place of the patch.
        assert_eq!(
            places(r#""signature": "85 C0 74 11", "replacement": "85 C0 EB 11""#),
            (false, vec![(0x1042, vec![0x74], vec![0xeb])])
        );
        // What stays may be anything, and so may what is there before.
        assert_eq!(
            places(r#""signature": "?? 01 02 03 ?? 04", "replacement": "00 ?? XX ?? 00""#),
            (false, vec![(0x3040, vec![0xfa], vec![0]), (0x3044, vec![0xf5], vec![0])])
        );
        // More than one is none, unless it says which, and then one with the patch counts too.
        let (none, said) = of(like);
        assert!(none.is_empty());
        assert_eq!(said, ["'P' is not for this Game.exe: what it looks for is there 2 times"]);
        assert_eq!(
            places(&format!(r#"{like}, "usage": 1"#)),
            (false, vec![(0x1062, vec![0x74], vec![0xeb])])
        );
        assert_eq!(
            places(&format!(r#"{like}, "usage": 2"#)),
            (true, vec![(0x1082, vec![0x74], vec![0xeb])])
        );
        let (_, said) = of(&format!(r#"{like}, "usage": 3"#));
        assert_eq!(
            said,
            ["'P' is not for this Game.exe: what it looks for is there 3 times, and not 4"]
        );
        // One that the file has, without a word of what was there before, cannot be turned off.
        let (none, said) = of(r#""signature": "85 C0 ?? 55", "replacement": "EB", "offset": 2"#);
        assert!(none.is_empty());
        assert_eq!(said, ["'P' is not for this Game.exe: game.exe+1082 has the patch already"]);
        let (_, said) = of(r#""signature": "AB CD", "replacement": "00""#);
        assert_eq!(said, ["'P' is not for this Game.exe: what it looks for is not there"]);

        // Several places, which are changed together.
        let both = format!(
            r#""patches": [{{"dllName": "game.exe", {like}, "usage": 0}},
                          {{"dllName": "game.exe", {like}, "usage": 1}}]"#
        );
        assert_eq!(places(&both).1.len(), 2);

        // What says nothing is told apart from what does not fit.
        for (rest, why) in [
            (r#""signature": "85", "replacement": "85""#, "replacement changes nothing"),
            (r#""signature": "85", "replacement": "00 00""#, "replacement goes beyond signature"),
            (r#""signature": "?? ??", "replacement": "00""#, "signature is of any bytes"),
            (r#""signature": "8", "replacement": "00""#, "signature is not in hex"),
        ] {
            assert_eq!(of(rest).1, [format!("'P': {why}")]);
        }
    }

    /// Answers `requests` requests for files by their path, with 404 for any other.
    fn serve(files: Vec<(&'static str, &'static str)>, requests: usize) -> String {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/patches/", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut stream in listener.incoming().take(requests).flatten() {
                let mut request = [0u8; 2048];
                let n = stream.read(&mut request).unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..n]).into_owned();
                let path = request.split_whitespace().nth(1).unwrap_or_default();
                let found = files.iter().find(|(name, _)| path == format!("/patches/{name}"));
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
    fn a_patch_file_of_the_address_takes_the_place_of_the_one_that_is_there() {
        let folder = std::env::temp_dir().join(format!("sins_patch_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let base =
            serve(vec![("a.exe-00000001.json", FILE), ("page.exe-00000001.json", "<html>")], 4);
        let cancel = Cancel::new();
        let kept = |file: &str| std::fs::read_to_string(folder.join(file)).ok();

        assert_eq!(fetch_file(&base, "a.exe-00000001.json", &folder, &cancel), Ok(()));
        assert_eq!(kept("a.exe-00000001.json").as_deref(), Some(FILE));
        // Without the `/` at its end, the address is the same.
        std::fs::write(folder.join("a.exe-00000001.json"), "[]").unwrap();
        let bare = base.trim_end_matches('/');
        assert_eq!(fetch_file(bare, "a.exe-00000001.json", &folder, &cancel), Ok(()));
        assert_eq!(kept("a.exe-00000001.json").as_deref(), Some(FILE));

        // A build that the server has nothing for, and an answer that is no list of patches:
        // what is there stays.
        std::fs::write(folder.join("none.exe-00000002.json"), "[]").unwrap();
        let none = fetch_file(&base, "none.exe-00000002.json", &folder, &cancel);
        assert_eq!(none, Err("HTTP status 404".to_string()));
        assert_eq!(kept("none.exe-00000002.json").as_deref(), Some("[]"));
        assert!(fetch_file(&base, "page.exe-00000001.json", &folder, &cancel).is_err());
        assert_eq!(kept("page.exe-00000001.json"), None);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn names_are_keys_of_the_config() {
        assert_eq!(slug("Force 2 channel audio output"), "force_2_channel_audio_output");
        assert_eq!(slug("  Bypass 1080P Check!! "), "bypass_1080p_check");
        assert_eq!(slug("补丁"), "patch");
    }
}
