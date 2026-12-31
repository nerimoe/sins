//! The C interface between sins and plugins. Keep in sync with `include/sins_plugin.h`.
//!
//! The entries of [`Api`] are the functions that sins has for plugins. A plugin lists those that it
//! uses in what its DLL exports, each by its name and by what this file says it is, and sins sees
//! before it loads the DLL that it has them all: see [`crate::interface`]. It gives the plugin a
//! table of them in the order of that list, when the plugin registers ([`RegisterFn`]). So
//! where an entry is in [`Api`] says nothing, and a plugin built before goes on working whatever
//! is added. When a function that it uses goes or changes, or a function type that such a
//! function names, it is not loaded until it is built again. Comments do not count.
//! [`ABI_VERSION`] only changes when something means another thing while it looks the same.
//! What a DLL exports to register stays as it is, [`RegisterFn`]: it is what everything else
//! starts from, and all that it takes is the table and a handle for the functions in it.
//!
//! So there is little in here: services, states and hooks, and what starts and stops a plugin,
//! all of it functions that take what sins handed out before, numbers, bytes and text. Whatever
//! describes something goes as text, where a thing more to say is a word more: what a plugin is
//! ([`crate::manifest`]), what its settings are, how the game reaches a device and what sins
//! answers for it, how a reference turns values, and who has to do with whom on the bus. What
//! plugins say to each other through services is theirs, and is not in here.
//!
//! A function is in here if services are made with it, or if it is about the plugin that calls
//! it, which sins knows by the handle. What a plugin could offer with these is a member of a
//! service and not a function: so is all that sins itself knows and does besides, in its service
//! `sins`, and what it comes to know and do later goes there too. A plugin that finds a member
//! missing gets an error and goes on as it sees fit, so it runs with a sins that is older than
//! it; with a function missing it would not be loaded.

use std::ffi::{c_char, c_void};

pub type HResult = i32;

pub const ABI_VERSION: u32 = 1;

pub const S_OK: HResult = 0;
pub const S_FALSE: HResult = 1;
pub const E_FAIL: HResult = 0x8000_4005_u32 as i32;

/// Hook handler return codes (`Flow::Continue` / `Flow::Stop`).
pub const HOOK_CONTINUE: i32 = 0;
pub const HOOK_STOP: i32 = 1;

/// Bitflags returned by `hook_run`.
pub const HOOK_OUT_STOPPED: i32 = 1;
pub const HOOK_OUT_MODIFIED: i32 = 2;

/// No plugin has this ID.
pub const NOBODY: u32 = u32::MAX;

/// State merge modes passed to `add_state`, and what `graph` says of a state.
pub const MERGE_HIGHEST: u32 = 0;
pub const MERGE_OR: u32 = 1;
pub const MERGE_MAX: u32 = 2;
pub const MERGE_LATEST: u32 = 3;
pub const MERGE_KEYED: u32 = 4;
/// An event: nothing is kept of what is set.
pub const MERGE_EVENT: u32 = 5;

/// Which kind of mirror answered, in a `DEVICE_MIRROR_EVENT`.
pub const MIRROR_NONE: u32 = 0;
pub const MIRROR_HID_READ: u32 = 1;
pub const MIRROR_IOCTL: u32 = 2;
pub const MIRROR_SERIAL_REQ_REPLY: u32 = 3;
pub const MIRROR_SERIAL_STREAM: u32 = 4;
pub const MIRROR_WRITE_BEHIND: u32 = 5;

/// What the hook of a device is run with, see `Api::add_device`: the first byte of the message.
pub const DEVICE_OPEN: u8 = 11;
pub const DEVICE_CLOSE: u8 = 12;
pub const DEVICE_WRITE: u8 = 13;
pub const DEVICE_READ: u8 = 14;
pub const DEVICE_IOCTL: u8 = 15;
pub const DEVICE_WRITE_BEHIND: u8 = 16;
pub const DEVICE_MIRROR_EVENT: u8 = 17;
pub const DEVICE_MIRROR_OVERFLOW: u8 = 18;

/// First byte of a setting's value, and what kind of setting it is. Followed by 1 byte (0 or 1), 8
/// bytes LE, UTF-8, and for lists by each item as `u32` LE length and value.
pub const VALUE_BOOL: u8 = 1;
pub const VALUE_INT: u8 = 2;
pub const VALUE_STR: u8 = 3;
pub const VALUE_LIST: u8 = 4;
/// Only for describing settings: any of these.
pub const VALUE_ANY: u8 = 0;

/// What sins hands out stands for something of the plugin that got it: its context, a service, a
/// state, a hook, a subscription. Only sins knows what is behind it. Handles stay valid for the
/// life of the process and may be used from any thread, with the functions of the plugin that
/// they were handed to.
#[repr(C)]
pub struct Handle {
    _opaque: [u8; 0],
}

pub type Str = *const c_char;

/// Caller-owned sink callback for returning arbitrary-length byte buffers across DLL boundaries
/// without sharing allocators or truncating at a fixed stack size.
pub type WriteBytesFn = unsafe extern "C" fn(user_data: *mut c_void, data: *const u8, len: usize);

/// Receives the current merged state value (`data == null` if absent; non-null with `len == 0` for empty).
pub type ValueFn = unsafe extern "C" fn(user_data: *mut c_void, data: *const u8, len: usize);

#[allow(clippy::too_many_arguments)]
pub type SourceFn = unsafe extern "C" fn(
    user_data: *mut c_void,
    plugin_id: u32,
    plugin_name: Str,
    conn: u64,
    label: Str,
    rev: u64,
    changed_rev: u64,
    data: *const u8,
    len: usize,
);

#[allow(clippy::too_many_arguments)]
pub type StateUpdateFn = unsafe extern "C" fn(
    user_data: *mut c_void,
    source_id: u32,
    source_name: Str,
    conn: u64,
    label: Str,
    data: *const u8,
    data_len: usize,
    value: *const u8,
    value_len: usize,
    changed: i32,
);

/// Cleans up. Returns a failure if parts of the plugin are still running.
pub type StopFn = unsafe extern "C" fn(user_data: *mut c_void) -> HResult;

/// The settings have changed. `S_OK` if the plugin has applied them, `S_FALSE` to start it again.
pub type UpdateFn = unsafe extern "C" fn(user_data: *mut c_void) -> HResult;

/// The topology has changed, see `Api::on_topology`.
pub type TopologyFn = unsafe extern "C" fn(user_data: *mut c_void, seq: u64);

/// Optional destructor called once when a subscription ends (`state_unsubscribe` or plugin stop).
pub type DropFn = unsafe extern "C" fn(user_data: *mut c_void);

/// Hook handler callback. Returns `HOOK_CONTINUE` or `HOOK_STOP`.
/// To replace the flowing payload, call `write_out(write_ctx, ptr, len)` before returning.
pub type HookFn = unsafe extern "C" fn(
    user_data: *mut c_void,
    input: *const u8,
    input_len: usize,
    write_out: WriteBytesFn,
    write_data: *mut c_void,
) -> i32;

type H = *mut Handle;

#[repr(C)]
pub struct Api {
    /// Takes any handle the plugin got, and logs under the plugin's name.
    pub log: unsafe extern "C" fn(handle: H, message: Str),
    pub plugin_name: unsafe extern "C" fn(ctx: H) -> Str,
    pub plugin_id: unsafe extern "C" fn(ctx: H) -> u32,

    /// Opens a service that the manifest has in `provides`. One that was declared with a
    /// name that ends in `.*` or `/*`, such as `raw.*` or `mai2/*`, stands for any service of that
    /// beginning: the plugin opens those that it has while it runs, at any time, and others count
    /// them as provided from then on.
    pub open_service: unsafe extern "C" fn(ctx: H, name: Str) -> H,
    /// Takes back a service that was opened under a name declared with `.*` or `/*`, while the
    /// plugin goes on. Whoever uses it stops, as when the plugin that provides a service stops.
    pub close_service: unsafe extern "C" fn(export: H) -> HResult,
    /// Resolves a service that the manifest has in `uses`, or that was given to `when`.
    pub resolve_service: unsafe extern "C" fn(ctx: H, name: Str) -> H,
    /// Whether a service has a state or hook of that name.
    pub has_member: unsafe extern "C" fn(interface: H, name: Str) -> i32,

    pub add_state: unsafe extern "C" fn(export: H, name: Str, merge_mode: u32) -> H,
    pub open_state: unsafe extern "C" fn(interface: H, name: Str, label: Str) -> H,
    pub state_close: unsafe extern "C" fn(state: H),
    pub state_set: unsafe extern "C" fn(state: H, data: *const u8, len: usize) -> u64,
    pub state_release: unsafe extern "C" fn(state: H),
    pub state_value:
        unsafe extern "C" fn(state: H, cb: Option<ValueFn>, user_data: *mut c_void) -> i32,
    pub state_sources: unsafe extern "C" fn(state: H, cb: Option<SourceFn>, user_data: *mut c_void),
    pub state_subscribe: unsafe extern "C" fn(
        state: H,
        cb: Option<StateUpdateFn>,
        user_data: *mut c_void,
        drop_user_data: Option<DropFn>,
    ) -> H,
    pub state_has_subscribers: unsafe extern "C" fn(state: H) -> i32,
    pub state_unsubscribe: unsafe extern "C" fn(sub: H),
    /// Declares that the callback of `sub` may set `target` (one of the plugin's own state
    /// handles): answers mirrored from `target` count as pending until the callback has run.
    pub subscription_feeds: unsafe extern "C" fn(sub: H, target: H) -> HResult,
    /// Every change of `state` writes `payload` to `target` (one of the plugin's own state
    /// handles), synchronously and by the core. Returns the forward, NULL on failure.
    pub state_forward:
        unsafe extern "C" fn(state: H, target: H, payload: *const u8, len: usize) -> H,
    pub state_unforward: unsafe extern "C" fn(forward: H),

    /// Makes `name` a state of the service whose storage and subscribers are those of
    /// `target_member` of `target_service`. `transform` says how sins turns its values into those
    /// of the target, and back, in a line: nothing or `identity` for as they are;
    /// `bits <src_len> <dst_len> <src>:<dst> ...` to move single bits between masks of so many
    /// bytes; `int <offset>`, with `invert` after it, for a signed 16-bit number turned into an
    /// unsigned one.
    pub add_ref: unsafe extern "C" fn(
        export: H,
        name: Str,
        target_service: H,
        target_member: Str,
        transform: Str,
    ) -> HResult,
    /// Says what a state, a reference or a hook of the service is, for whoever looks at the bus
    /// (`graph`): bytes that mean something to those who know them, and nothing to sins.
    pub set_descriptor: unsafe extern "C" fn(
        export: H,
        name: Str,
        descriptor: *const u8,
        descriptor_len: usize,
    ) -> HResult,

    /// Makes `name` a hook of the service. An `exclusive` one belongs to its first handler alone,
    /// which is the only one that is ever called.
    pub add_hook: unsafe extern "C" fn(export: H, name: Str, exclusive: i32) -> H,
    pub get_hook: unsafe extern "C" fn(interface: H, name: Str) -> H,
    pub hook_attach:
        unsafe extern "C" fn(hook: H, cb: Option<HookFn>, user_data: *mut c_void) -> HResult,
    /// Same, for a handler that comes before all that are not early, whichever plugins they are
    /// of.
    pub hook_attach_early:
        unsafe extern "C" fn(hook: H, cb: Option<HookFn>, user_data: *mut c_void) -> HResult,
    /// Returns the number of handlers currently attached to `hook`.
    pub hook_count: unsafe extern "C" fn(hook: H) -> usize,
    /// Monotonic revision bumped whenever handlers attach or detach on `hook`.
    pub hook_rev: unsafe extern "C" fn(hook: H) -> u64,
    /// `first` is the ID of the plugin whose handlers come before all others, or `NOBODY`.
    pub hook_run: unsafe extern "C" fn(
        hook: H,
        first: u32,
        input: *const u8,
        input_len: usize,
        out_provider: *mut u32,
        write_out: WriteBytesFn,
        write_data: *mut c_void,
    ) -> i32,
    /// If a handler on `hook` has been running for at least `min_age_ms`, detaches and quarantines
    /// its plugin and returns its ID (`NOBODY` if none).
    pub hook_detach_stuck: unsafe extern "C" fn(hook: H, min_age_ms: u32) -> u32,

    /// Takes the handlers of the plugin off `hook` again, while the plugin goes on.
    pub hook_detach: unsafe extern "C" fn(hook: H),

    /// Makes `id` a device of the service: a hook of that name that only one plugin can have,
    /// and through which the game reaches whoever has it. `spec` says how the game reaches it, as
    /// TOML: `kind = "virtual"`; `kind = "serial"` with `port` and `baud`; `kind = "hid"` with
    /// `path`, `report_len` and `period_us`; `kind = "ioctl"` with `path`. Again for a device that
    /// the service has already, it changes how the game reaches it.
    ///
    /// sins runs the hook with each message of the game, and gives the game what the handler
    /// writes back. The first byte of a message says what it is:
    ///
    /// | message | answer |
    /// |---|---|
    /// | `DEVICE_OPEN` | `HRESULT` (4 bytes LE) |
    /// | `DEVICE_CLOSE` | one byte, 0 |
    /// | `DEVICE_WRITE`, `DEVICE_WRITE_BEHIND`, then the bytes | `HRESULT` |
    /// | `DEVICE_READ`, then how many bytes at most (`u32` LE) | `HRESULT`, then the bytes. Must not block: none if there are none yet |
    /// | `DEVICE_IOCTL`, then code and room for the answer (`u32` LE each), then the input | `HRESULT`, then the output; `S_FALSE` for the usual handling |
    /// | `DEVICE_MIRROR_EVENT`, then the kind of the mirror, whether it was a write behind and the slot (a byte each), the code (`u32` LE), the name of the mirror after its length (a byte), the request and its answer, each after its length (`u16` LE) | none |
    /// | `DEVICE_MIRROR_OVERFLOW`, then how many more events were dropped and how many in all (`u64` LE each) | none |
    ///
    /// The game waits for all but the last two, which tell afterwards what the game side
    /// answered from a mirror by itself, on the thread of the plugin. A handler that writes
    /// nothing back has nothing to say: the game gets `S_OK` and no bytes, and the usual
    /// handling for an IOCTL.
    pub add_device: unsafe extern "C" fn(export: H, id: Str, spec: Str) -> H,
    /// Mirrors (`state != null`) or clears (`state == null`) a response state on the device that
    /// `hook` is the hook of: the game side answers requests that match `spec` from it by itself,
    /// while the plugin is the one that has the device. `spec` is TOML:
    ///
    /// ```toml
    /// kind = "serial_req_reply"   # hid_read, ioctl, serial_req_reply, serial_stream, write_behind
    /// code = 0                    # of an IOCTL
    /// exact_len = 0               # how long a request is, 0 for any
    /// key = [0x30]                # what a request starts with after its frame
    /// mask = [0xff]               # which bits of `key` count, all without it
    /// patches = [1, 2, 1]         # bytes copied from the request into the answer: from, to, how many
    ///
    /// [framing]                   # how requests and answers are wrapped, raw without it
    /// mode = "delimited"
    /// sync = 0xe0
    /// escape = "add"              # none, add, sub, xor
    /// esc = 0xd0
    /// esc_arg = 1
    /// include_sync = true
    /// len_offset = 0
    /// len_bias = 0
    /// min_body_len = 0
    /// checksum = "sum"            # none, sum, neg_sum, xor
    /// checksum_start = 0
    /// ```
    pub hook_mirror: unsafe extern "C" fn(hook: H, name: Str, spec: Str, state: H) -> HResult,

    /// Registers a plugin with `reg`, which a [`RegisterFn`] or a [`LoaderFn`] is called with:
    /// `manifest` says what it is, as TOML ([`crate::manifest`]), and `init` runs once all the
    /// services that it uses are there. A DLL of its own registers one, and says its name, its
    /// version and where its updates are in what it exports ([`crate::interface`]), not in the
    /// manifest.
    pub add_plugin: unsafe extern "C" fn(
        reg: H,
        manifest: Str,
        init: Option<InitFn>,
        init_data: *mut c_void,
    ) -> HResult,
    /// Has `cb` asked about every file of the plugins folder that sins makes no plugin of itself,
    /// and again when a file changes: it makes plugins of the files that it knows, with what it
    /// is called with (`add_plugin`). They run while the plugin that has added the loader does.
    pub add_loader:
        unsafe extern "C" fn(ctx: H, cb: Option<LoaderFn>, user_data: *mut c_void) -> HResult,
    /// Takes any handle. Runs `cb` when the plugin stops, once nothing calls into it any more. The
    /// last one added runs first.
    pub on_stop:
        unsafe extern "C" fn(handle: H, cb: Option<StopFn>, user_data: *mut c_void) -> HResult,
    /// Takes any handle. Nonzero once the plugin has to stop.
    pub is_stopping: unsafe extern "C" fn(handle: H) -> i32,
    /// Runs `init` whenever all `services` are there. It gets a ctx of its own, and what it
    /// registers through that is undone when one of the services goes away.
    pub when: unsafe extern "C" fn(
        ctx: H,
        services: *const Str,
        count: usize,
        init: Option<InitFn>,
        user_data: *mut c_void,
    ) -> HResult,

    /// Calls `write_out` with the value of a setting of this plugin, or else its default. Returns 0
    /// if there is neither.
    pub get_setting: unsafe extern "C" fn(
        ctx: H,
        key: Str,
        write_out: WriteBytesFn,
        write_data: *mut c_void,
    ) -> i32,
    /// Calls `write_out` with all that are set, one per line.
    pub setting_keys:
        unsafe extern "C" fn(ctx: H, write_out: WriteBytesFn, write_data: *mut c_void),
    /// Calls `cb` when the plugin's settings have changed.
    pub on_update:
        unsafe extern "C" fn(ctx: H, cb: Option<UpdateFn>, user_data: *mut c_void) -> HResult,
    /// If plugins are starting or stopping, waits until that is done and returns 1.
    pub wait_for_changes: unsafe extern "C" fn(ctx: H, timeout_ms: u32) -> i32,

    /// Writes who has to do with whom on the bus, as lines of fields that tabs separate. `what`
    /// says which lines:
    ///
    /// | `what` | a line |
    /// |---|---|
    /// | `services` | name, ID of the provider, its name |
    /// | `members`, or `members <service>` for those of one | service, name, `state` or `hook`, merge mode of a state (`MERGE_*`), then for a reference the service and the member that it is of and its transform as `add_ref` takes it, then the descriptor in hex |
    /// | `connections` | ID, ID of the plugin, its name, the service and the member through which it is connected, its label |
    /// | `listeners` | ID of the plugin, its name, service, member: the subscribers of states and the handlers of hooks |
    ///
    /// In a field `\\`, `\t` and `\n` stand for a backslash, a tab and a line break. Later
    /// versions may add fields at the end of a line.
    pub graph:
        unsafe extern "C" fn(ctx: H, what: Str, write_out: WriteBytesFn, write_data: *mut c_void),
    /// Calls `cb` whenever what `graph` gives has changed, with a sequence number that grows.
    /// Several changes at once may be told as one. Nothing has to wait for a change.
    pub on_topology:
        unsafe extern "C" fn(ctx: H, cb: Option<TopologyFn>, user_data: *mut c_void) -> HResult,

    /// Describes settings that the plugin only knows of while it runs, such as one for each thing
    /// that it finds. Users read of them in the config as of those of the manifest, with their
    /// defaults. They take the place of those that the plugin has described this way before, and
    /// are forgotten when it stops. `about` has them as the manifest has settings, in tables
    /// `[about.<key>]`. What is checked and what `get_setting` gives stay as the manifest says, so
    /// `*` goes with them, and the plugin fills in their defaults itself.
    pub describe_settings: unsafe extern "C" fn(ctx: H, about: Str) -> HResult,

    /// Says which settings of the plugin's section, of those that are set, are nothing to it: a
    /// plugin with `*` sees to what its keys are itself. Those of `aside` are turned off in the
    /// config, where they stay until the plugin describes them by name (`describe_settings`), and
    /// those of `dropped` are removed from it. They take the place of those that the plugin has
    /// said this of before, and are forgotten when it stops.
    pub unused_settings: unsafe extern "C" fn(
        ctx: H,
        aside: *const Str,
        aside_count: usize,
        dropped: *const Str,
        dropped_count: usize,
    ) -> HResult,
}

/// Runs once all declared dependencies are ready. May run again after the plugin was stopped.
pub type InitFn = unsafe extern "C" fn(user_data: *mut c_void, ctx: H) -> HResult;

/// What a plugin DLL exports as `sins_plugin_register`. `api` is the table of the functions that
/// the DLL lists (`sins_plugin_functions`), in the order of that list, and stays where it is for
/// as long as sins runs. `reg` is for [`Api::add_plugin`], while this runs.
pub type RegisterFn = unsafe extern "C" fn(api: *const Api, reg: H) -> HResult;

/// `S_OK` if it registered a plugin with `reg` ([`Api::add_plugin`]), `S_FALSE` if it does not
/// know this kind of file.
/// `file` is a file in the plugins folder, as lines: its path, absolute and in UTF-8, and then
/// what it exports, if it is a DLL.
pub type LoaderFn = unsafe extern "C" fn(user_data: *mut c_void, file: Str, reg: H) -> HResult;

#[cfg(test)]
mod tests {
    /// Names of the fields of a struct, in order.
    pub(crate) fn fields(source: &str, start: &str, name: fn(&str) -> Option<&str>) -> Vec<String> {
        let (_, body) = source.split_once(start).unwrap_or_else(|| panic!("no {start}"));
        let body = body.split_once("\n}").unwrap().0;
        body.lines().filter_map(|line| name(line.trim())).map(String::from).collect()
    }

    pub(crate) fn rust_name(line: &str) -> Option<&str> {
        Some(line.strip_prefix("pub ")?.split_once(':')?.0)
    }

    pub(crate) fn c_name(line: &str) -> Option<&str> {
        if let Some((_, rest)) = line.split_once("(*") {
            return Some(rest.split_once(')')?.0);
        }
        let declaration = line.split_once(';')?.0;
        if declaration.contains(['(', ')']) {
            return None; // Last line of a longer function pointer
        }
        declaration.rsplit([' ', '*']).next()
    }

    #[test]
    fn the_c_header_matches() {
        let rust = &include_str!("abi.rs").replace("\r\n", "\n");
        let header = &include_str!("../../../include/sins_plugin.h").replace("\r\n", "\n");
        assert!(header.contains(&format!("#define SINS_ABI_VERSION {}\n", super::ABI_VERSION)));
        let names = fields(rust, "pub struct Api {", rust_name);
        assert!(names.len() > 1);
        assert_eq!(names, fields(header, "\nstruct sins_api {", c_name));
    }

    /// What a function takes and gives, as the kinds of its arguments and of what it returns: a
    /// pointer, or a number of some size.
    type Shape = (Vec<String>, String);

    /// The shapes of the function types of this file and of the entries of [`super::Api`], by the
    /// names that the header has for them.
    fn rust_shapes(source: &str) -> Vec<(String, Shape)> {
        use crate::interface::{fields, items};
        let items = items(source);
        let alias = |name: &str| {
            let start = format!("type {name}=");
            items.iter().find_map(|item| item.strip_prefix(start.as_str())?.strip_suffix(';'))
        };
        fn kind<'a>(of: &str, alias: &dyn Fn(&str) -> Option<&'a str>) -> String {
            let inner = of.strip_prefix("Option<").and_then(|of| of.strip_suffix('>'));
            match (inner, alias(of)) {
                (Some(inner), _) => kind(inner, alias),
                _ if of.starts_with('*') || of.contains("fn(") => "pointer".into(),
                (_, Some(is)) => kind(is, alias),
                _ if ["u8", "u32", "u64", "i32", "usize"].contains(&of) => of.into(),
                _ => panic!("what is {of} to C?"),
            }
        }
        let shape = |function: &str| -> Shape {
            let (_, rest) = function.split_once("fn(").unwrap();
            let (taken, given) = rest.rsplit_once(')').unwrap();
            let one = |argument: &str| kind(argument.split_once(':').unwrap().1, &alias);
            let taken = taken.split(',').filter(|argument| !argument.is_empty()).map(one);
            let given = given.strip_prefix("->").map(|given| kind(given, &alias));
            (taken.collect(), given.unwrap_or_default())
        };
        let snake = |name: &str| {
            let mut out = String::from("sins");
            for c in name.chars() {
                if c.is_uppercase() {
                    out.push('_');
                }
                out.extend(c.to_lowercase());
            }
            out
        };
        let types = items.iter().filter_map(|item| {
            let (name, is) = item.strip_prefix("type ")?.strip_suffix(';')?.split_once('=')?;
            is.contains("fn(").then(|| (snake(name), shape(is)))
        });
        let table = items.iter().filter_map(|item| fields(item)).find(|(name, _)| *name == "Api");
        let entries = table.unwrap().1.into_iter().map(|entry| {
            let (name, is) = entry.split_once(':').unwrap();
            (format!("sins_api.{name}"), shape(is))
        });
        types.chain(entries).collect()
    }

    /// The same of the header: its `typedef`s of functions, and the entries of `sins_api`.
    fn c_shapes(header: &str) -> Vec<(String, Shape)> {
        let mut code = String::new();
        for (n, part) in header.split("/*").enumerate() {
            code.push_str(if n == 0 { part } else { part.split_once("*/").unwrap().1 });
        }
        let kind = |of: &str| -> String {
            let of = of.trim();
            let words: Vec<&str> = of.split_whitespace().collect();
            let named = match words.as_slice() {
                [kind] | [kind, _] => *kind,
                _ => "",
            };
            match named {
                _ if of.contains('*') || named.ends_with("_fn") => "pointer",
                "uint8_t" => "u8",
                "uint32_t" => "u32",
                "uint64_t" => "u64",
                "int32_t" | "HRESULT" => "i32",
                "size_t" => "usize",
                "void" => "",
                _ => panic!("what is {of} to Rust?"),
            }
            .into()
        };
        let function = |said: &str| -> Option<(String, Shape)> {
            let (given, rest) = said.split_once("(*")?;
            let (name, taken) = rest.split_once(")(")?;
            let taken = taken.trim_end().strip_suffix(')')?;
            let taken = taken.split(',').map(&kind).filter(|kind| !kind.is_empty());
            Some((name.to_string(), (taken.collect(), kind(given))))
        };
        let (_, table) = code.split_once("\nstruct sins_api {").unwrap();
        let table = table.split_once("\n};").unwrap().0;
        let entries = table.split(';').filter_map(function);
        let entries = entries.map(|(name, shape)| (format!("sins_api.{name}"), shape));
        let types = code.split(';').filter_map(|said| {
            // What is before it may be a line for the preprocessor, which ends without a `;`.
            let said = said.rsplit_once("\ntypedef ")?.1;
            let said = Some(said).filter(|said| !said.contains('{'))?;
            function(said).filter(|(name, _)| name.ends_with("_fn"))
        });
        types.chain(entries).collect()
    }

    /// A C plugin calls the functions as the header declares them, and lists them with the
    /// numbers that are made of this file: so each takes and gives the same in both, and the
    /// functions that a plugin gives sins to call as well.
    #[test]
    fn the_c_header_takes_and_gives_the_same() {
        let rust = rust_shapes(&include_str!("abi.rs").replace("\r\n", "\n"));
        let header =
            c_shapes(&include_str!("../../../include/sins_plugin.h").replace("\r\n", "\n"));
        assert!(rust.len() > 50, "{}", rust.len());
        for (name, shape) in &rust {
            let said = header.iter().find(|(c_name, _)| c_name == name);
            assert_eq!(said.map(|(_, shape)| shape), Some(shape), "{name} of the header");
        }
    }

    /// The numbers of this file, as plugins built before have them in their code. A function
    /// that changes is another function to them, which sins sees; a number that changes means
    /// another thing to them, and nothing sees it. So these stay as they are, and what comes is
    /// added here, and to the header.
    #[test]
    fn the_numbers_are_what_plugins_built_before_take_them_for() {
        use super::*;
        let known: &[(&str, i64, i64)] = &[
            ("ABI_VERSION", ABI_VERSION as i64, 1),
            ("S_OK", S_OK as i64, 0),
            ("S_FALSE", S_FALSE as i64, 1),
            ("E_FAIL", E_FAIL as u32 as i64, 0x8000_4005),
            ("HOOK_CONTINUE", HOOK_CONTINUE as i64, 0),
            ("HOOK_STOP", HOOK_STOP as i64, 1),
            ("HOOK_OUT_STOPPED", HOOK_OUT_STOPPED as i64, 1),
            ("HOOK_OUT_MODIFIED", HOOK_OUT_MODIFIED as i64, 2),
            ("NOBODY", NOBODY as i64, 0xFFFF_FFFF),
            ("MERGE_HIGHEST", MERGE_HIGHEST as i64, 0),
            ("MERGE_OR", MERGE_OR as i64, 1),
            ("MERGE_MAX", MERGE_MAX as i64, 2),
            ("MERGE_LATEST", MERGE_LATEST as i64, 3),
            ("MERGE_KEYED", MERGE_KEYED as i64, 4),
            ("MERGE_EVENT", MERGE_EVENT as i64, 5),
            ("MIRROR_NONE", MIRROR_NONE as i64, 0),
            ("MIRROR_HID_READ", MIRROR_HID_READ as i64, 1),
            ("MIRROR_IOCTL", MIRROR_IOCTL as i64, 2),
            ("MIRROR_SERIAL_REQ_REPLY", MIRROR_SERIAL_REQ_REPLY as i64, 3),
            ("MIRROR_SERIAL_STREAM", MIRROR_SERIAL_STREAM as i64, 4),
            ("MIRROR_WRITE_BEHIND", MIRROR_WRITE_BEHIND as i64, 5),
            ("DEVICE_OPEN", DEVICE_OPEN as i64, 11),
            ("DEVICE_CLOSE", DEVICE_CLOSE as i64, 12),
            ("DEVICE_WRITE", DEVICE_WRITE as i64, 13),
            ("DEVICE_READ", DEVICE_READ as i64, 14),
            ("DEVICE_IOCTL", DEVICE_IOCTL as i64, 15),
            ("DEVICE_WRITE_BEHIND", DEVICE_WRITE_BEHIND as i64, 16),
            ("DEVICE_MIRROR_EVENT", DEVICE_MIRROR_EVENT as i64, 17),
            ("DEVICE_MIRROR_OVERFLOW", DEVICE_MIRROR_OVERFLOW as i64, 18),
            ("VALUE_BOOL", VALUE_BOOL as i64, 1),
            ("VALUE_INT", VALUE_INT as i64, 2),
            ("VALUE_STR", VALUE_STR as i64, 3),
            ("VALUE_LIST", VALUE_LIST as i64, 4),
            ("VALUE_ANY", VALUE_ANY as i64, 0),
        ];
        for (name, is, was) in known {
            assert_eq!(is, was, "{name} is another number than it was");
        }
        // All of them are here, in their order.
        let rust = include_str!("abi.rs").replace("\r\n", "\n");
        let code = rust.split_once("#[cfg(test)]").unwrap().0;
        let declared = code.lines().filter_map(|line| line.strip_prefix("pub const "));
        let declared: Vec<&str> =
            declared.filter_map(|rest| Some(rest.split_once(':')?.0)).collect();
        let names: Vec<&str> = known.iter().map(|(name, ..)| *name).collect();
        assert_eq!(declared, names);

        // And the header has them as the same numbers, but for those that Windows has.
        let header = include_str!("../../../include/sins_plugin.h").replace("\r\n", "\n");
        let number = |text: &str| match text.trim_end_matches('u') {
            "UINT32_MAX" => Some(i64::from(u32::MAX)),
            hex if hex.starts_with("0x") => i64::from_str_radix(&hex[2..], 16).ok(),
            decimal => decimal.parse().ok(),
        };
        let defined = |name: &str| {
            let start = format!("#define SINS_{name} ");
            let line = header.lines().find_map(|line| line.strip_prefix(start.as_str()))?;
            number(line.split_whitespace().next()?)
        };
        for (name, _, was) in known.iter().filter(|(name, ..)| !name.starts_with(['S', 'E'])) {
            assert_eq!(defined(name), Some(*was), "SINS_{name} of the header");
        }
    }

    /// If this fails, the layout has changed: update the numbers. Which plugins built before
    /// still fit is for `crate::interface` to say.
    #[test]
    fn the_layout_is_as_known() {
        use std::mem::size_of;
        let pointer = size_of::<usize>();
        assert_eq!((super::ABI_VERSION, size_of::<super::Api>()), (1, 46 * pointer));
    }
}
