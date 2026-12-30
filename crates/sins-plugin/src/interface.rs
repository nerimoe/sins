//! What a plugin DLL says of itself in its file, where sins reads it before any of its code runs:
//! what it is, and which functions of sins it uses.
//!
//! The functions that sins has for plugins are the entries of [`Api`](crate::abi::Api). A plugin
//! has them in a table, in whatever order it was built with, and lists them in what its DLL
//! exports as `sins_plugin_functions`: for each one its name and a number, made of what `abi.rs`
//! says the function is, with every function type that it takes or gives. sins looks each one up
//! by name, loads the DLL only if all are there and are what the plugin takes them for, and
//! gives it a table of them in the order of the list as it registers
//! ([`RegisterFn`](crate::abi::RegisterFn)). So neither side needs the other to have
//! its functions in some order, and a function or a type more is nothing to a plugin that does
//! not use it. A function that is gone, or that is another now, is named in the log.
//!
//! The numbers of this SDK are in [`functions`](crate::functions), which a test keeps at what
//! `abi.rs` says, with those of the C header. Comments, attributes and line breaks do not count.
//! [`ABI_VERSION`](crate::abi::ABI_VERSION) is part of every number: it only changes when
//! something means another thing while it looks the same.

use std::collections::BTreeSet;

use crate::functions::FUNCTIONS;

/// The name under which a plugin DLL exports its [`CInterface`].
pub const EXPORT: &str = "sins_plugin_interface";

/// The name under which it exports the functions that it uses: [`CFunction`]s, as many as its
/// [`CInterface`] says.
pub const FUNCTIONS_EXPORT: &str = "sins_plugin_functions";

/// What a [`CInterface`] starts with.
pub const MAGIC: [u8; 8] = *b"sinsplug";

/// What a plugin DLL says of itself to whoever reads the file. Text ends with a zero byte, and
/// what does not fit is cut off.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CInterface {
    /// [`MAGIC`]
    pub magic: [u8; 8],
    pub struct_size: u32,
    /// How many functions it lists.
    pub functions: u32,
    /// Nothing. Plugins for sins 0.4.2 to 0.5.0, which listed no functions, said here which
    /// interface they were made for.
    pub unused: [u32; 8],
    /// The name of the plugin, for what sins says about the file.
    pub name: [u8; 64],
    pub version: [u8; 32],
    /// Where new versions of the DLL are, as `Plugin::UPDATE_URL`.
    pub update_url: [u8; 256],
}

/// A function of sins that a plugin uses, as it lists it.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CFunction {
    pub name: [u8; 40],
    /// What the plugin takes the function to be, see [`functions_of`].
    pub signature: u64,
}

const fn text<const N: usize>(from: &str) -> [u8; N] {
    let (from, mut to, mut at) = (from.as_bytes(), [0; N], 0);
    while at < from.len() && at + 1 < N {
        to[at] = from[at];
        at += 1;
    }
    to
}

fn words(bytes: &[u8]) -> &str {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    std::str::from_utf8(&bytes[..end]).unwrap_or_default()
}

/// The functions of this SDK, as a plugin built with it lists them: in the order of its table.
pub const LIST: [CFunction; FUNCTIONS.len()] = {
    let mut list = [CFunction { name: [0; 40], signature: 0 }; FUNCTIONS.len()];
    let mut at = 0;
    while at < FUNCTIONS.len() {
        list[at] = CFunction { name: text(FUNCTIONS[at].0), signature: FUNCTIONS[at].1 };
        at += 1;
    }
    list
};

impl CInterface {
    /// That of a plugin built with this SDK.
    pub const fn of(name: &str, version: &str, update_url: &str) -> Self {
        Self {
            magic: MAGIC,
            struct_size: size_of::<Self>() as u32,
            functions: FUNCTIONS.len() as u32,
            unused: [0; 8],
            name: text(name),
            version: text(version),
            update_url: text(update_url),
        }
    }

    /// The first of the two that says anything, for a plugin that may leave its version to its
    /// crate.
    pub const fn either<'a>(first: &'a str, second: &'a str) -> &'a str {
        if first.is_empty() {
            second
        } else {
            first
        }
    }

    /// What is at `bytes`, where a DLL has what it exports as [`EXPORT`]. A later SDK may say
    /// more: what this one does not know is left out, and what an earlier one did not say is
    /// empty.
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let size = u32::from_le_bytes(bytes.get(8..12)?.try_into().ok()?) as usize;
        if bytes.get(..8)? != MAGIC.as_slice() || size < 48 || bytes.len() < size {
            return None;
        }
        let mut read = Self::of("", "", "");
        read.functions = 0;
        let len = size.min(size_of::<Self>());
        // Plain numbers and bytes, whatever they are.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), (&raw mut read).cast::<u8>(), len) };
        Some(read)
    }

    /// The functions that the DLL lists, from `bytes`, where it has what it exports as
    /// [`FUNCTIONS_EXPORT`]: each with its name and what the plugin takes it to be.
    pub fn read_functions(&self, bytes: &[u8]) -> Option<Vec<(String, u64)>> {
        let record = size_of::<CFunction>();
        let all = bytes.get(..(self.functions as usize).checked_mul(record)?)?;
        let one = |at: &[u8]| {
            let signature = u64::from_le_bytes(at[40..48].try_into().ok()?);
            Some((words(&at[..40]).to_string(), signature))
        };
        all.chunks_exact(record).map(one).collect()
    }

    pub fn name(&self) -> &str {
        words(&self.name)
    }

    pub fn version(&self) -> &str {
        words(&self.version)
    }

    pub fn update_url(&self) -> &str {
        words(&self.update_url)
    }
}

/// The table for a plugin that lists the functions `list` ([`CInterface::read_functions`]), in
/// the order of that list, made of the functions that this plugin has itself: for a loader of
/// plugin DLLs of sins, which calls what such a DLL exports to register with it
/// ([`RegisterFn`](crate::abi::RegisterFn)). `Err` says which function is missing, for the user.
/// The table has to stay where it is for as long as sins runs.
pub fn table(list: &[(String, u64)]) -> Result<Vec<usize>, String> {
    // Its own table is in the order of its own list, and has nothing but functions.
    let own = (crate::api() as *const crate::abi::Api).cast::<usize>();
    let function = |(name, signature): &(String, u64)| {
        let at = FUNCTIONS.iter().position(|(known, is)| known == name && is == signature);
        at.map(|n| unsafe { own.add(n).read() }).ok_or_else(|| {
            match FUNCTIONS.iter().any(|(known, _)| known == name) {
                true => format!(
                    "it uses the function '{name}' of sins as it is in another version of sins \
                     than this one: update it, and sins"
                ),
                false => format!(
                    "it uses the function '{name}' of sins, which this sins does not have: \
                     update it, and sins"
                ),
            }
        })
    };
    list.iter().map(function).collect()
}

fn mix(mut number: u64, text: &str) -> u64 {
    // FNV-1a, with an end to each text so that two texts are not one longer text.
    for byte in text.bytes().chain([0xff]) {
        number = (number ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    number
}

/// The declarations in `source`, each as one text without what does not count.
pub(crate) fn items(source: &str) -> Vec<String> {
    let code = source.split("#[cfg(test)]").next().unwrap_or_default();
    let lines = code.lines().map(|line| line.split("//").next().unwrap_or_default().trim());
    let words = lines.filter(|line| !line.starts_with("#[")).flat_map(str::split_whitespace);
    let glue = |c: char| c.is_alphanumeric() || c == '_' || c == '"';
    let mut text = String::new();
    for word in words {
        if text.ends_with(glue) && word.starts_with(glue) {
            text.push(' ');
        }
        text.push_str(word);
    }
    let text = text.replace(",)", ")").replace(",}", "}");
    let (mut items, mut item, mut depth) = (Vec::new(), String::new(), 0);
    for c in text.chars() {
        item.push(c);
        match c {
            '{' | '(' | '[' => depth += 1,
            '}' | ')' | ']' => depth -= 1,
            _ => {}
        }
        if depth == 0 && (c == ';' || c == '}') {
            let item = std::mem::take(&mut item);
            items.push(item.strip_prefix("pub ").unwrap_or(&item).to_string());
        }
    }
    items
}

/// The name of the struct that `item` declares, and its fields.
pub(crate) fn fields(item: &str) -> Option<(&str, Vec<&str>)> {
    let (name, body) = item.strip_prefix("struct ")?.strip_suffix('}')?.split_once('{')?;
    let (mut fields, mut depth, mut start) = (Vec::new(), 0, 0);
    for (at, c) in body.char_indices() {
        match c {
            '(' | '[' | '<' => depth += 1,
            ')' | ']' => depth -= 1,
            '>' if !body[..at].ends_with('-') => depth -= 1,
            ',' if depth == 0 => {
                fields.push(&body[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    fields.push(&body[start..]);
    let fields = fields.into_iter().filter(|field| !field.is_empty());
    Some((name, fields.map(|field| field.strip_prefix("pub ").unwrap_or(field)).collect()))
}

/// The name that `item` declares, if it is a struct or a type.
fn declared(item: &str) -> Option<&str> {
    let rest = item.strip_prefix("struct ").or_else(|| item.strip_prefix("type "))?;
    rest.split(['{', '=']).next()
}

/// The table of functions that sins has for plugins.
const TABLE: &str = "Api";

/// The functions that `source`, the text of an `abi.rs`, declares as entries of `Api`, in their
/// order: each with its name and what it is, as a number. The number is made of the entry as it
/// is written and of every struct and function type that it names, and that those name: a
/// plugin that takes a function for the same number takes the same arguments to mean the same
/// bytes.
pub fn functions_of(source: &str) -> Vec<(String, u64)> {
    let items = items(source);
    let version = items.iter().find_map(|item| {
        item.strip_prefix("const ABI_VERSION:u32=")?.strip_suffix(';')?.parse::<u32>().ok()
    });
    let start = mix(0xcbf2_9ce4_8422_2325, &version.unwrap_or_default().to_string());
    let named = |name: &str| {
        items.iter().find(|item| name != TABLE && declared(item) == Some(name)).map(String::as_str)
    };
    let names = |text: &str| -> Vec<String> {
        let word = |c: char| !(c.is_alphanumeric() || c == '_');
        text.split(word).filter(|word| !word.is_empty()).map(String::from).collect()
    };
    let entries = items.iter().filter_map(|item| fields(item)).find(|(name, _)| *name == TABLE);
    let entries = entries.map(|(_, entries)| entries).unwrap_or_default();
    let function = |entry: &&str| entry.contains("fn(");
    let signature = |entry: &str| {
        // What it names, and what those name, each once and in the order of their names.
        let (mut uses, mut todo) = (BTreeSet::new(), names(entry));
        while let Some(name) = todo.pop() {
            if let Some(item) = named(&name).filter(|item| uses.insert(*item)) {
                todo.extend(names(item));
            }
        }
        uses.into_iter().fold(mix(start, entry), mix)
    };
    let one = |entry: &str| {
        let name = entry.split(':').next().unwrap_or_default().to_string();
        (name, signature(entry))
    };
    entries.into_iter().filter(function).map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `functions.rs` is to be.
    fn generated(all: &[(String, u64)]) -> String {
        let mut text = String::from(
            "//! The functions of sins that a plugin built with this SDK uses, in the order of its\n\
             //! table, each with what it is as a number: see [`crate::interface`]. Made from\n\
             //! `abi.rs` by the test `interface::tests::the_list_is_what_abi_rs_says`, which says\n\
             //! how.\n\n",
        );
        text.push_str(&format!("pub const FUNCTIONS: [(&str, u64); {}] = [\n", all.len()));
        for (name, signature) in all {
            text.push_str(&format!("    (\"{name}\", {signature:#018x}),\n"));
        }
        text.push_str("];\n");
        text
    }

    /// The same for the C header, between its two marks.
    fn header_list(all: &[(String, u64)]) -> String {
        let mut text = String::from("#define SINS_FUNCTIONS(X) \\\n");
        for (name, signature) in all {
            text.push_str(&format!("    X({name}, {signature:#018x}ULL) \\\n"));
        }
        text.push('\n');
        text
    }

    const BEGIN: &str = "/* <functions> */\n";
    const END: &str = "/* </functions> */";

    /// If this fails, `abi.rs` has changed. Run it again with `SINS_WRITE=1` in the environment to
    /// write the list and the C header anew, and see what has changed: a function that has
    /// another number is another function to plugins built before, which are not loaded until
    /// they are built again.
    #[test]
    fn the_list_is_what_abi_rs_says() {
        let source = include_str!("abi.rs").replace("\r\n", "\n");
        let all = functions_of(&source);
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let (list, header) =
            (dir.join("src/functions.rs"), dir.join("../../include/sins_plugin.h"));
        let read = |path: &std::path::Path| std::fs::read_to_string(path).unwrap();
        let in_header = |text: &str| {
            let (before, rest) = text.split_once(BEGIN).expect("the header has the mark");
            let (_, after) = rest.split_once(END).expect("the header has the end mark");
            format!("{before}{BEGIN}{}{END}{after}", header_list(&all))
        };
        if std::env::var_os("SINS_WRITE").is_some() {
            let crlf = |was: &str, now: String| match was.contains("\r\n") {
                true => now.replace('\n', "\r\n"),
                false => now,
            };
            std::fs::write(&list, crlf(&read(&list), generated(&all))).unwrap();
            let was = read(&header);
            std::fs::write(&header, crlf(&was, in_header(&was.replace("\r\n", "\n")))).unwrap();
        }
        let said: Vec<(String, u64)> =
            FUNCTIONS.iter().map(|(name, signature)| (name.to_string(), *signature)).collect();
        assert_eq!(said, all, "functions.rs is not what abi.rs says: run with SINS_WRITE=1");
        let header = read(&header).replace("\r\n", "\n");
        assert_eq!(in_header(&header), header, "sins_plugin.h is not what abi.rs says");
    }

    /// The number of a function is made of what `abi.rs` declares. So what a function names is
    /// declared there, or is of the language: a struct of another file would not count.
    #[test]
    fn what_the_functions_name_is_declared_in_abi_rs() {
        let source = include_str!("abi.rs").replace("\r\n", "\n");
        let code = source.split("#[cfg(test)]").next().unwrap();
        let from_elsewhere = |line: &&str| {
            let code = line.split("//").next().unwrap_or_default();
            code.trim_start().starts_with("use ") || code.contains("crate::")
        };
        let found: Vec<&str> = code.lines().filter(from_elsewhere).collect();
        assert_eq!(found, ["use std::ffi::{c_char, c_void};"]);
    }

    /// What `samples/functions.txt` starts with.
    const BUILT_WITH: &str = "\
# The functions of sins that plugins have been built with, each with what it was as a number.
# A plugin lists those of its day in its DLL, and is loaded if sins has them all.
#
# A function that is new, or that is another now, gets a line here, which the test
# `interface::tests::the_list_is_among_what_plugins_were_built_with` adds with SINS_WRITE=1.
# No line goes by itself: a test of sins (`plugins::functions`) fails for one that sins has no
# longer. So a function that plugins were built with stays, or its line is taken out of this
# file by hand, which says that sins loads the plugins built with it no longer: they are left
# out from then on, or a loader that knows the function as it was runs them.
";

    /// Every function of this SDK is in the list of those that plugins were built with, which
    /// sins keeps having: see [`BUILT_WITH`].
    #[test]
    fn the_list_is_among_what_plugins_were_built_with() {
        let all = functions_of(&include_str!("abi.rs").replace("\r\n", "\n"));
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/functions.txt");
        let was = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
        let line = |(name, signature): &(String, u64)| format!("{name} {signature:#018x}");
        let has = |function: &&(String, u64)| !was.lines().any(|known| known == line(function));
        let new: Vec<String> = all.iter().filter(has).map(line).collect();
        if std::env::var_os("SINS_WRITE").is_some() && !new.is_empty() {
            let mut now = if was.is_empty() { BUILT_WITH.to_string() } else { was };
            now.extend(new.iter().map(|line| format!("{line}\n")));
            std::fs::write(&path, now).unwrap();
            return;
        }
        assert!(new.is_empty(), "not in samples/functions.txt, run with SINS_WRITE=1: {new:?}");
        assert!(was.starts_with(BUILT_WITH));
    }

    /// Every entry of the table is a function, and each is another.
    #[test]
    fn the_table_is_read_whole() {
        let source = include_str!("abi.rs").replace("\r\n", "\n");
        let from = source.split_once("pub struct Api {\n").unwrap().1;
        let body = from.split_once("\n}\n").unwrap().0;
        let entries = body.lines().filter(|line| line.starts_with("    pub ")).count();
        let all = functions_of(&source);
        assert_eq!(all.len(), entries);
        assert_eq!(size_of::<crate::abi::Api>(), all.len() * size_of::<usize>());
        let mut names: Vec<&String> = all.iter().map(|(name, _)| name).collect();
        let mut numbers: Vec<u64> = all.iter().map(|(_, signature)| *signature).collect();
        names.sort();
        names.dedup();
        numbers.sort_unstable();
        numbers.dedup();
        assert_eq!((names.len(), numbers.len()), (all.len(), all.len()));
        assert!(all.iter().all(|(name, _)| name.len() < 40), "a name is too long to list");
    }

    const BEFORE: &str = "pub const ABI_VERSION: u32 = 1;
        /// What it is for.
        pub type Fn = unsafe extern \"C\" fn(
            data: *mut c_void,
            thing: *const CThing,
        ) -> HResult;
        #[repr(C)]
        pub struct CThing { pub size: u32, pub name: Str }
        pub struct COther { pub size: u32 }
        pub type Str = *const c_char;
        #[repr(C)]
        pub struct Api {
            pub struct_size: u32,
            /// Says something.
            pub log: unsafe extern \"C\" fn(handle: H, message: Str),
            pub ask: unsafe extern \"C\" fn(handle: H, cb: Option<Fn>) -> HResult,
            pub other: unsafe extern \"C\" fn(handle: H, other: *const COther),
        }
        #[cfg(test)]
        mod tests { pub struct Other { pub a: u32 } }";

    /// Which functions of `after` are not what they are in `BEFORE`, or are not there.
    fn changed(after: &str) -> Vec<String> {
        let (before, after) = (functions_of(BEFORE), functions_of(after));
        let same = |one: &&(String, u64)| !after.contains(one);
        before.iter().filter(same).map(|(name, _)| name.clone()).collect()
    }

    #[test]
    fn a_function_is_another_only_when_something_of_it_changes() {
        let names: Vec<String> = functions_of(BEFORE).into_iter().map(|(name, _)| name).collect();
        assert_eq!(names, ["log", "ask", "other"]);
        let none: [&str; 0] = [];

        // Comments, attributes and how the lines are broken say nothing.
        let same = BEFORE.replace("/// Says something.", "/// Logs.\n#[allow(unused)]");
        let same = same.replace("handle: H, message: Str", "\n handle: H,\n message: Str,\n");
        assert_eq!(changed(&same), none);

        // Where a function is, and what else there is: a function more, at the end or before
        // the others, one less, two the other way round, a struct or a type that none names.
        let log = "pub log: unsafe extern \"C\" fn(handle: H, message: Str),";
        let more = BEFORE.replace(log, &format!("pub new: Fn,\n{log}\npub last: Fn,"));
        let moved = BEFORE.replace(log, "").replace("pub other:", &format!("{log}\npub other:"));
        let alone =
            BEFORE.replace("pub struct COther", "pub struct CNew { a: u8 }\npub struct COther");
        for after in [&more, &moved, &alone] {
            assert_eq!(changed(after), none, "{after}");
        }
        assert_eq!(changed(&BEFORE.replace(log, "")), ["log"]);

        // What a function is: its name, what it takes and gives.
        assert_eq!(changed(&BEFORE.replace("pub log:", "pub say:")), ["log"]);
        assert_eq!(changed(&BEFORE.replace("message: Str", "message: *const u8")), ["log"]);
        assert_eq!(
            changed(&BEFORE.replace("-> HResult,\n            pub other", ",\npub other")),
            ["ask"]
        );

        // And what it names, however far: a struct that a function type of it takes.
        let thing = BEFORE.replace("pub name: Str }", "pub name: Str, pub more: u32 }");
        assert_eq!(changed(&thing), ["ask"]);
        let function = BEFORE.replace("data: *mut c_void,", "data: *mut c_void, more: u32,");
        assert_eq!(changed(&function), ["ask"]);
        assert_eq!(
            changed(
                &BEFORE.replace(
                    "pub size: u32 }\n        pub type",
                    "pub size: u64 }\n        pub type"
                )
            ),
            ["other"]
        );
        // `Str` is named by two of them, also through `CThing`.
        assert_eq!(changed(&BEFORE.replace("*const c_char", "*const u8")), ["log", "ask"]);

        // Everything, when what is there comes to mean another thing.
        let version = BEFORE.replace("ABI_VERSION: u32 = 1", "ABI_VERSION: u32 = 2");
        assert_eq!(changed(&version), names);
    }

    /// What sins reads from the file of a DLL is where it is for every sins and every plugin: this
    /// is what all else starts from, and it stays. What a later one says more comes after it.
    #[test]
    fn what_a_dll_says_of_itself_is_where_it_always_was() {
        use std::mem::offset_of;
        assert_eq!((EXPORT, FUNCTIONS_EXPORT), ("sins_plugin_interface", "sins_plugin_functions"));
        assert_eq!(&MAGIC, b"sinsplug");
        let letters = MAGIC.map(|letter| format!("'{}'", letter as char)).join(", ");
        assert!(include_str!("../../../include/sins_plugin.h").contains(&letters));
        let said = [
            offset_of!(CInterface, magic),
            offset_of!(CInterface, struct_size),
            offset_of!(CInterface, functions),
            offset_of!(CInterface, name),
            offset_of!(CInterface, version),
            offset_of!(CInterface, update_url),
            size_of::<CInterface>(),
        ];
        assert_eq!(said, [0, 8, 12, 48, 112, 144, 400]);
        // And what it exports to register takes the table and a handle, and nothing else.
        type Register =
            unsafe extern "C" fn(*const crate::abi::Api, *mut crate::abi::Handle) -> i32;
        let _same: fn(Register) -> crate::abi::RegisterFn = |register| register;
        let listed = [offset_of!(CFunction, name), offset_of!(CFunction, signature)];
        assert_eq!((listed, size_of::<CFunction>()), ([0, 40], 48));

        // And what a function is as a number is made the same way.
        let source = "pub const ABI_VERSION: u32 = 1;
            pub type Str = *const c_char;
            pub struct Handle { _opaque: [u8; 0] }
            type H = *mut Handle;
            pub struct Api {
                /// Said of it.
                pub log: unsafe extern \"C\" fn(handle: H, message: Str),
                pub plugin_id: unsafe extern \"C\" fn(ctx: H) -> u32,
            }";
        let numbers: Vec<(String, u64)> = functions_of(source);
        let want = [("log", 0xddba_bd53_eebe_d10a_u64), ("plugin_id", 0x9e48_4d59_76d6_d0f0)];
        let want: Vec<(String, u64)> = want.iter().map(|(n, s)| (n.to_string(), *s)).collect();
        assert_eq!(numbers, want, "{numbers:#x?}");
    }

    #[test]
    fn a_dll_says_what_it_is_and_what_it_uses_in_what_it_exports() {
        let said = CInterface::of("hinata", "1.2.8", "https://example.com/update.json");
        let bytes: [u8; size_of::<CInterface>()] = unsafe { std::mem::transmute(said) };
        let read = CInterface::read(&bytes).unwrap();
        assert_eq!((read.name(), read.version()), ("hinata", "1.2.8"));
        assert_eq!(read.update_url(), "https://example.com/update.json");
        assert_eq!(read.functions as usize, FUNCTIONS.len());
        assert_eq!(CInterface::of(&"n".repeat(99), "", "").name().len(), 63);
        // An earlier SDK that said less, and what is no such thing.
        let mut short = bytes[..48].to_vec();
        short[8..12].copy_from_slice(&48u32.to_le_bytes());
        let read = CInterface::read(&short).unwrap();
        assert_eq!((read.functions as usize, read.name()), (FUNCTIONS.len(), ""));
        assert!(CInterface::read(&bytes[..40]).is_none() && CInterface::read(&[0; 400]).is_none());

        // The list, as it is in the file.
        let list: [u8; size_of::<[CFunction; FUNCTIONS.len()]>()] =
            unsafe { std::mem::transmute(LIST) };
        let all = said.read_functions(&list).unwrap();
        let want: Vec<(String, u64)> = FUNCTIONS.iter().map(|(n, s)| (n.to_string(), *s)).collect();
        assert_eq!(all, want);
        assert!(said.read_functions(&list[..list.len() - 1]).is_none());
    }
}
