# Writing sins Plugins (ABI 1)

Plugins are 64-bit DLLs, also for x86 games, as they run in `sins.exe` and not in the game. They are placed in `sins\plugins` next to `sins.exe` (or where `[sins] plugins` or `SINS_PLUGINS` say) that export `sins_plugin_register`, `sins_plugin_interface` and `sins_plugin_functions`.
They run inside `sins.exe` (separate from the game process), communicate with emulated devices and other plugins over the `bus`, and can be written in Rust (`sins-plugin` crate) or C/C++ (`include/sins_plugin.h`).

A plugin DLL says in its file what it is and which functions of sins it uses, in data that it exports as `sins_plugin_interface` and `sins_plugin_functions`; the SDK and the C header export both for you. The functions are the entries of `Api`. A plugin lists each one by its name and by a number that says what the function is, made of how `abi.rs` declares it and of the types that it takes and gives. sins reads the list from the file before it loads the DLL, looks each function up by its name, and loads the DLL only if it has them all as the plugin takes them: one that it does not load is named in the log with the function that it misses, and sins runs without it. When the plugin registers, sins gives it a table of the functions in the order of its list, as the first argument of `sins_plugin_register`, and that is what the plugin calls. The second is a handle to register with, as every other function takes one: nothing but the two goes between sins and a plugin that is not one of the listed functions. So sins may get functions, and have them in any order, and plugins built before go on working; when a function goes or changes, plugins built with it are left out until they are built with the new SDK. Nothing is kept anywhere: the numbers are part of `sins.exe`, of each DLL, and of the C header, where a test of sins keeps them at what `abi.rs` says. What sins hands out, such as a context, a service, a state or a hook, is a handle that only sins knows the inside of. sins knows the plugin DLLs that are made for it as it is, and nothing else: a file that it makes no plugin of is offered to the loaders (`Ctx::add_loader`), which are plugins, such as `legacy` for the IO DLLs of segatools. A loader can do for a DLL what this paragraph says, with a table that it makes of its own functions (`sins_plugin::interface::table`), which is how plugins made for a sins before this one are to run later.

What goes between sins and a plugin as functions and structs is kept to services, states, hooks and what starts and stops a plugin. Whatever describes something is text, where a thing more to say is a key or a word more, and not a change of the interface: what a plugin is (its [manifest](#the-manifest)), what its settings are, how the game reaches a device and what sins answers for it, how a reference turns values, and who has to do with whom on the bus. sins leaves out what it does not know of such a text and says so; `ABI_VERSION` changes, and with it every number above, when something comes to mean another thing while it looks the same. Tests of sins keep what nothing else sees: the numbers of the interface, such as `MERGE_*` and `DEVICE_*`, are what they were, and of every such text, and of what the SDK has for plugins to say to each other, there is a sample in `crates/sins-plugin/samples` and `crates/sins-sega/samples` that one side writes and the other reads. `functions.txt` there has every function that plugins have been built with, by its name and number, and a test of sins fails for one that sins has no longer: a function does not go or change unseen. The header has the same arguments and results for each function as `abi.rs`, which a test compares too. A text only gets more, as new keys or as fields at the end of a line, and what is there keeps what it means. The same goes for a payload that says how long it is or that is read no further than what is known of it, such as a control descriptor. Every other payload stays as it is, such as a card or the record of a command: to say it otherwise is to offer another member under another name, beside the one that there is.

A function is part of the interface if services are made with it (services, states, references, hooks, devices, and `graph` with `on_topology`, which show the bus), or if it is about the plugin that calls it (its log, its name, stopping, `when`, its settings, its loaders). Whatever a plugin could offer with these is a member of a service and not a function. So what sins itself knows and does besides is in its service [`sins`](#built-in-services), and what it comes to know and do later goes there too. A plugin that finds a member missing gets an error and goes on as it sees fit, so it runs with a sins that is older than it; with a function missing it would not be loaded.

For the current runtime architecture, see [`docs/ARCHITECTURE.md`](./ARCHITECTURE.md). For design history, see [`docs/HISTORY.md`](./HISTORY.md).

Your plugin can have any license, closed source included. The crates `sins-plugin` and `sins-sega`, the C header and the examples are under the MIT License, and the [exception](../LICENSE-EXCEPTION) to the license of sins, AGPL-3.0-only, is for all that goes through its public plugin interfaces: the API and ABI of the SDK, the HTTP and WebSocket interface, and the functions that sins calls in the IO DLLs of segatools (`aimeio`, `mai2io`, `mu3io`, `chuniio`).

## Core Concepts

Governing rule: **the core never runs one plugin's code on another plugin's thread, except `Hook`, whose purpose is an explicit synchronous chain.**

The bus exposes **two primitives** — **State** and **Hook** (`Event` was unified into `State`) — organized across services via **Members**, **Refs**, **Connections**, and core-merged **Values**, plus read-only **Graph** enumeration and topology notifications:

| Concept | Semantics |
|---|---|
| **Member (`State`, `Hook`)** | What a service provides, optionally carrying opaque descriptor bytes (`sins_plugin::control::Control`, encoded as `SINS\x01`, with localized `group_texts`, describes `ControlKind`, `Level`, `group`, `order`, and i18n `Text`). A control is what plugins set for the game to read (`Button`, `Pressure`, `Axis`, `Analog`); what the game sets for plugins to read is described the same way, with a kind of its own (`Lamp`, a byte that is 1 while it is on, and `Colors`, R, G and B of each light), and `ControlKind::is_output` tells the two apart. A control may say which key of the keyboard it has unless the user says another (`Control::key`, `"F9"`, `"Mouse"` for an axis, or `""` for none): the user is then told of it in `[keyboard]`. It need not be anything that the cabinet has: a control of a plugin's own, such as one that turns something of it on, is pressed in the same ways. |
| **Full ID** | What configuration, pages, `[sins] ignore` and `sins.exe --describe` name a member by: `<name>.<member>`, where `<name>` is the name of its service up to a `/` in it (`sins_plugin::graph::id_of`). What follows the `/` only tells services apart that have their members under one name, each of them there on its own: the controls of a cabinet are in one service for each part of it, `mai2/io` for those on its IO board or `chuni/slider`, and are `mai2.p1_button1` and `chuni.slider.1.up` whichever board that is. A plugin waits for the service (`when`) and names it as it is, `ctx.service("mai2/io")`. Among the services that share a name, a name is one member: a second one of it is not added, and the log says so. |
| **Ref & `RefTransform`** | A `State` whose backing storage and subscribers belong to another service's `State`, with a declarative core-executed transform (`RefTransform::Identity`, `BitRemap`, or `IntConvert` — no plugin callbacks). Encodes on `set`, decodes on `value`/`sources`/`subscribe`, and preserves caller identity, priority, and connection label. |
| **Connection & Handles** | `Interface::state(name)` returns the plugin's shared unlabelled handle (connected lazily on first `set`, never closed by drop); `Interface::state_as(name, label)` opens a separate labelled connection `(plugin, via service.member, label)`, visible immediately and closed when all clones drop. |
| **Sources, Merge Modes & `Value`** | Each connected source stores `(plugin_id, plugin_name, label, data, rev, changed_rev)`. The provider selects a fixed `MergeMode` when creating the state (`Highest` [default], `Or`, `Max`, `Latest`, `Keyed`), and the core recomputes `value` synchronously on `set`/`release`/close so reads allocate nothing. |
| **Values and events (`MergeMode::Event`)** | A state is a value or an event, and whoever provides it says which when creating it. A value is what something is now: it stays until it is set again, anybody reads it at any time, and whoever subscribes hears it first. An event (`MergeMode::Event`) is something that has happened: each `set` is told to those subscribed then and nothing is kept of it, so it has no `value` and no `sources`, the same bytes twice are two events, and whoever subscribes later hears nothing of what was. Whoever reads decides nothing: `subscribe` is the same call for both. |
| **State Updates (`subscribe`)** | `subscribe(callback) -> Subscription` delivers `StateUpdate { plugin_id, plugin_name, conn, label, data, value, changed }` (`conn` identifies the connection as in `sources()` and `Graph::connections()`, also when one plugin holds several with the same label) asynchronously onto the subscriber's own bounded queue (`data: None` means released). It delivers what there is first, one update per source that has set something with the merged `value` as it is then, and then every `set` and release; of an event there is nothing, so those are delivered that happen from then on. Whoever wants what a state is reads `value` of an update, which is the same whichever source set last; `data` is what that one source said. Dropping `Subscription` does nothing (it lives until the plugin stops); `Subscription::cancel()` ends it early, waits for any in-flight callback on another thread, and frees the callback safely. Every `set` is delivered even if `changed` is `false`; zero subscribers = zero notification work (`has_subscribers()` is lock-free). An update set by a thread on the game's path (one sins runs raised: the multiplexer's worker, a thread that sets inputs answers are made from, or a delivery of such an update) is delivered at that raised priority, so a game's output reaches the plugin that shows it without waiting behind the game's busy threads; your thread is back at normal priority for everything else. `Subscription::feeds(&target)` declares that the callback may set `target`, see *Forwards and pending answers*. |
| **Forwards (`forward_to`)** | `state.forward_to(&target, payload) -> Forward`: every change of `state` (a `set`, or a source going away) writes `payload` to `target` (a handle of the same plugin) synchronously and by sins itself — what subscribing and setting `target` in the callback would do, without a thread in between. For signals such as "rebuild your answers". Lives until the plugin stops or `Forward::cancel()`. |
| **`Hook`** | A single ordered synchronous interceptor chain (`Export::hook` / `exclusive_hook` owns run/detach via `Hook`; consumers attach/inspect via `HookRef`). |

A panic in a callback of a Rust plugin is logged once and then treated as `Flow::Continue` (an error for raw devices); a panic in `start` means the plugin is not used. This needs unwinding, so don't build plugins with `panic = "abort"`.

Prefer the asynchronous high-level services in `sins-sega` (`sins_sega::devices` and `sins_sega::games`): writing a `State` (e.g. `nfc.set_card`, `io4.switch`, `mai2.p1_button`) and subscribing to `State`s (e.g. `nfc.on_led_changed`, `io4.on_button_changed`) run asynchronously on your plugin's own thread, so slow hardware or network calls in one plugin can never stall the game or other plugins.

## Writing a Plugin in Rust

```rust
use std::time::Duration;

use sins_sega::{Card, Nfc};
use sins_plugin::{config, export, Ctx, Plugin, Result};

config! {
    #[name(en = "My plugin", zh = "我的插件")]
    struct Settings {
        #[name(en = "Port", zh = "端口")]
        #[doc(en = "Where the reader is connected.", zh = "读卡器连接的端口。")]
        port: String = "COM5",
    }
}

struct MyPlugin;
export!(MyPlugin);

impl Plugin for MyPlugin {
    const NAME: &'static str = "my_plugin";
    type Config = Settings;
    type Uses = Nfc;

    fn start(ctx: Ctx, config: Settings, nfc: Nfc) -> Result<Self> {
        // State updates run asynchronously on a thread of this plugin's own.
        nfc.on_led_changed(move |r, g, b| ctx.log(format!("light: {r},{g},{b}")))?;

        // States can be updated from your own polling thread without stalling anyone else.
        ctx.spawn("reader", move |stop| {
            ctx.log(format!("waiting for cards on {}", config.port));
            while stop.sleep(Duration::from_millis(50)) {
                nfc.set_card(Some(Card::aime([0; 10])));
            }
        })?;
        Ok(Self)
    }
}
```

- **`Config`**: the settings, see below. `()` for none.
- **`Uses`**: the services it needs, as a type or a tuple of up to four: `Nfc`, `(Mai2, Io4)`. `()` for none. `sins-sega` has types for the SEGA device and game ones (`sins_plugin::sins::Sins` / `sins_plugin::device::Devices` for core ones); `sins_plugin::service!` makes one for any other.
- **`PROVIDES`**: the services it offers, opened with `ctx.provide("name")` in `start`. Only their provider can add states, references, and hooks to them. A name that ends in `.*` or `/*` stands for any service of that beginning, for a plugin that learns which ones it has while it runs: it opens each with its whole name, and takes it back with `Export::withdraw`. The two differ in what the members are called (see "Full ID" above): with `raw.*`, `devices` of `raw.nfc` is `raw.nfc.devices`, so each service has names of its own; with `mai2/*`, `p1_button1` of `mai2/io` is `mai2.p1_button1`, so all of them share the names of `mai2`.
- **`MIN_SINS`**, **`VERSION`**: where it runs. A plugin that is only for some games uses the services of those games, see [Games](#games).
- **`RESIDENT`**: for plugins that cannot start over, e.g. because of global state. They run until sins ends, and cannot use services except in `ctx.when`.
- **`ctx`** is how a plugin does everything else: `log`, `provide`, `when`, `spawn`, `on_stop`. It stands for what is running right now, and what you register through it, or through services you got from it, goes away with that.
- The value returned by `start` is dropped once the plugin has stopped, so put whatever needs cleanup into it.

More examples are in [examples](../examples).

### The manifest

A plugin registers with what it says of itself, as TOML, and with the function that starts it. `Plugin` and `config!` write it for you, and so does a `Registrar`, which loaders use (`Ctx::add_loader`); a plugin in C writes it out (see [C / C++ Plugins](#c--c-plugins)):

```toml
name = "example"           # these three only for a plugin that is not a DLL of its own,
version = "1.2.0"          # which says them in what it exports
update_url = "https://example.com/example.json"
min_sins = "0.6.5"
provides = ["example"]
uses = ["nfc"]
resident = true

[category]
order = 300
en = "Lights"

[about]                    # the section of the plugin itself: its name and what it does
en = ["Example", "What it does."]

[about.port]               # a setting, by its key in the section
type = "string"            # bool, int, string, list, any; section for the text of a section.
default = "COM5"           # Not needed with a default, which says it
min = 0                    # for numbers
max = 10
level = "advanced"         # or hidden
secret = true
en = ["Port", "Where the reader is connected."]
zh = ["端口", "读卡器连接的端口。"]
```

Settings are in the config in the order of their tables. A plugin DLL says its name, its version and where its updates are in what it exports as `sins_plugin_interface` (`export!` does, from `Plugin::NAME` and the others; in C, `SINS_PLUGIN_NAME` and the others), which sins reads without running anything of it; if its manifest says them too, they have to be the same. sins says in the log which keys of a manifest it does not know, and leaves them out: a plugin that needs sins to know one says from which version on, in `min_sins`.

## Settings

`config!` describes the settings along with their defaults. sins checks what the user has written against it, reports mistakes such as misspelled keys, and whenever it starts writes `sins.toml` in the order of the declarations, with what each setting is called and what it does, and the defaults of what the user has not set as comments, `# key = value`. Values that are set stay, even when they are the defaults; those that are not follow the defaults as they change.

A plugin that only knows some of its settings while it runs, such as `keyboard` with a key for each control that is there, describes those with `Ctx::describe_settings` (`sins_describe_settings`): they are written to `sins.toml` like the others, take the place of those it has described this way before, and are forgotten when it stops. What is checked and what the plugin gets as its settings stay as registered, so such a plugin registers `*` (or `urls.*` for the keys of `[<name>.urls]`) and fills in those defaults itself. sins then takes every key that is set there as one that the plugin uses, so the plugin sees to what they are itself: with `Ctx::unused_settings` (`sins_unused_settings`) it says which of them are nothing to it, and what becomes of each. Those that it wants kept aside are turned off in the file (`#~`, at its end), where they stay until the plugin describes a setting of that name, as `devices` does with a name that is not that of a device until someone declares that device. Those that it wants dropped are removed from the file: what can never be a setting of it, such as a key of a table under `[devices]`. What is turned off in the section of such a plugin does not come back by `*`, only by its name.

```rust
config! {
    #[name(en = "Card scanner", zh = "扫卡器", ja = "カードスキャナー")]
    #[doc(en = "Scans cards sent over the network.", zh = "扫描从网络发来的卡。", ja = "...")]
    struct Settings {
        #[name(en = "Port", zh = "端口", ja = "ポート")]
        #[doc(en = "Where it listens.", zh = "监听的端口。", ja = "...")]
        port: u16 = 8765,
        names: Vec<String> = ["a", "b"],
        // Without a default, to tell whether it is set
        token: Option<String>,
        #[secret] // A token or a password: the web pages do not show it
        key: Option<String>,
        #[advanced] // Comes with a warning not to change it without knowing why
        timeout_ms: u32 = 500,
        #[hidden] // Not added to sins.toml
        debug: bool = false,
        keyboard: Section<Keyboard>, // [my_plugin.keyboard], which says what it is in its own config!
    }
}
```

`name` and `doc` take any number of languages, each written the same way; sins writes the config in the language of `[sins] language`, or of Windows, falling back to English. Write for players: what they have, what they want, and what they get to see when they change it, rather than how the plugin works. `///` comments are only for those who read the code.

What a plugin says to users at run time, in the log or elsewhere, is written the same way with `text!`, which picks the text of the language of sins (`Sins::language`), else the English one, else the first:

```rust
let lang = sins.language().unwrap_or_default();
ctx.log(text!(&lang, en = "{name} is ready", zh = "{name} 已就绪", ja = "{name} の準備ができました"));
```

Each text is a format string. Lines for those who look for a fault, such as which plugin is connected to what, stay in English, so that they are found when searched for.

When the user changes a setting while the plugin runs, it starts again. Implement `update` to apply settings on the fly instead:

```rust
fn update(&mut self, _: Ctx, config: Settings) -> Result<Update> {
    if config.port != self.port {
        return Ok(Update::Restart);
    }
    self.brightness.store(config.brightness);
    Ok(Update::Applied)
}
```

Types of your own can be settings, too, if they implement `settings::Value`. Implement `settings::Config` by hand if there are too many settings for a struct, as [xbox-controller](../examples/xbox-controller/src/lib.rs) does.

### For users

| In `[<name>]` | |
|---|---|
| `enable = false` | Turns a plugin off, or all of a group such as `[emulate]` |
| `use = "<plugin>"` | Another instance of a plugin, under a name of your choice and with settings of its own |

```toml
[network_card]
listen = "127.0.0.1:8765"

[for_friends]
use = "network_card"
listen = "0.0.0.0:8766"
```

If a plugin provides a service with its own name, that of another instance has the name of the instance. Of other services there is still only one, so the second instance stands by.

## Services that Come and Go

A plugin runs while everything in its `Uses` is there. If one of these services goes away or gets another provider, the plugin is stopped and starts again once it can.

For services you can do without, use `ctx.when` in `start`. What you register in there is undone when the service goes away, and the closure runs again when it is back; the rest of your plugin does not notice. That holds for what it says of the plugin's settings too (`on_update`, `describe_settings`, `unused_settings`): each part of a plugin has its own, and they count together while it is there.

```rust
ctx.when(|_, nfc: Nfc| nfc.on_led_changed(show))?;                 // one service
ctx.when(|ctx, (mai2, io4): (Mai2, Io4)| watch(ctx, mai2, io4))?; // all of them
ctx.when_service("my.service", |ctx, svc| { /* ... */ Ok(()) })?;  // without a type
```

What the closure returns is kept for as long as the services are there, so the rest of the plugin can use it, too:

```rust
let nfc = ctx.when(|_, nfc: Nfc| Ok(nfc))?;
ctx.spawn("scan", move |stop| {
    // ...
    if let Some(nfc) = nfc.get() {
        nfc.set_card(Some(card));
    }
})?;
```

Use the `ctx` and the services the closure gets, not those from outside, or what you register stays and piles up. In C this is `sins_when`.

Of several plugins that provide the same service, the one with the highest precedence runs, and the others stand by in case it stops or fails.

## Changing Settings while the Game Runs

sins follows `sins.toml`. Plugins get their new settings, `enable` starts and stops them, and `use` adds and removes instances. Keep in mind:

- `[sins.*]`, the settings of sins itself, apply to game processes that start afterwards. Resident plugins that cannot apply new settings need a restart of sins.
- The game only gets to know its devices when it starts. New or changed ones in `[devices]` need a restart of the game; the log says so.
- The game does not notice when plugins that answer commands come and go, see [Advanced: Synchronous Command & Raw Device Layers](#advanced-synchronous-command--raw-device-layers).

A file that is put into `sins\plugins` while sins runs is taken like one that was there when it started: a plugin DLL in it starts, and loaders are asked about anything else, such as an IO DLL of segatools. A file that plugins have been made of can also be replaced while sins runs, e.g. a plugin DLL by building it straight into `sins\plugins`, whether sins or a loader has made them: it is looked at anew, and the plugins from it stop and start again from what is made of it now, with as many instances. A file that nothing was made of is looked at again when it changes, too. sins loads copies of plugin DLLs, so the files are not in use. The old copy stays loaded, as threads of it may still run: start yours with `ctx.spawn`, see [Stopping](#stopping), and close what you have opened, such as devices, so that the new one can open it again. Resident plugins need a restart of sins for it. As the DLL runs from a copy, find your files by the folder of the game, not by the path of the DLL. A DLL that `update` has replaced is the exception: it starts with sins, see [Updates](#updates).

## Updates

A plugin that is a DLL of its own can say where its new versions are, and sins keeps it up to date the way it does `sins.exe`:

```rust
impl Plugin for MyPlugin {
    const NAME: &'static str = "example";
    const UPDATE_URL: &'static str = "https://github.com/me/example/releases/latest/download/example.json";
    // ...
}
```

In C, define `SINS_PLUGIN_UPDATE_URL` before including the header; with `export_fn!`, it is the third argument of `CInterface::of`.

A few seconds after sins starts, the built-in `update` plugin checks `sins.exe` and every such plugin, one after the other, all the same way:

1. It downloads the manifest, the same JSON as sins's own `update.json`:

   ```json
   {
     "version": "1.2.5",
     "url": "example.dll",
     "sha256": "<64 hex digits of the SHA-256 of the DLL>",
     "target": "x86_64-pc-windows-msvc",
     "commit": "<optional git commit>",
     "min_sins": "1.3.0",
     "builds": [
       { "version": "1.2.4", "url": "example-1.2.4.dll", "sha256": "<...>" }
     ]
   }
   ```

   `min_sins` is the first version of sins that runs this build, as the plugin says it itself (`Plugin::MIN_SINS`): `sins.exe --check-plugin example.dll` prints it with the name and the version, as JSON, for whoever writes the manifest. A sins before that does not download the build. `builds` are more builds to choose from, each with the same keys: of all that the manifest offers, sins takes the latest that it runs. So someone who keeps a sins as it is (`skip = ["sins"]`) still gets what there is for it, when the plugin goes on to need a later sins. Both may be left out, and a sins that does not know them takes the manifest for the one build that it is itself.

   `url` is absolute or relative to the manifest. Every address is `https://`: the manifest's, the DLL's, and `mirror` in front of them. The SHA-256 comes the same way as the DLL it vouches for, so over plain HTTP anyone on the way could hand over a DLL of theirs, with its hash; a redirect from HTTPS to HTTP is refused, too. `target` may be left out; for a plugin it may name any `x86_64-pc-windows-*`, as it is the machine that counts, while `sins.exe` takes only `x86_64-pc-windows-msvc`.
2. It compares `version` with the version the plugin registers with (`Plugin::VERSION`, by default that of the crate; `SINS_PLUGIN_VERSION`), both `major.minor.patch` with an optional `v` in front. A higher one is an update; for a plugin that this sins does not load, a lower one is too, as it is one that it does load. A pre-release of the same version (`1.2.5-dev.abc1234`) is one too, unless the DLL already is that file, by its SHA-256; that is how rolling pre-releases work.
3. It downloads the DLL and checks its SHA-256, that it is an x64 DLL that exports `sins_plugin_register` and uses only functions that this sins has, and that it is that plugin: a separate `sins.exe --check-plugin <dll>` process loads it and lets it register, without starting it, and the name has to be the same and the version that of the manifest. No code of the download runs in the sins that runs the game. Keep `DllMain` and `sins_plugin_register` free of side effects.
4. It puts the new DLL in place of the one in the plugins folder. The download waits in the folder `.sins-update` inside the plugins folder until then; sins takes plugins only from files directly in the plugins folder, so a download left there by a sins that ended half-way is never taken for one. The plugin goes on running from its copy of the old one; the new one starts when sins starts again. `sins.exe` is replaced the same way, from `sins.exe.tmp` next to it.

Only a plugin whose file says what it is can be updated: sins takes the plugin's name, its version and its update URL from what the DLL says of itself in what it exports (`sins_plugin_interface`), which it reads without running anything of the file, and it knows nothing more about it. What a loader says of these for a file that does not is not an address that updates come from.

A plugin DLL that sins does not load is updated the same way, whether it uses functions that this sins does not have, needs a later sins than this one (`min_sins`), or does not register: its name, version and update URL are in what it says of itself in its file (`sins_plugin_interface`), which sins reads without running anything of it. So when functions of sins go or change, a plugin that has a version for the new ones comes back by itself, at the start after sins has got it. Until there is a version for this sins, the log says `Update: example 1.2.5 is not for this version of sins, and no version of it that is for it is there yet`, and the page of `update` shows it as not used. A DLL made before plugins said this (before sins 0.4.2) has to be replaced by hand.

For users, in `[update]`: `enable = false` turns all of it off; `skip = ["example"]` leaves plugins as they are, by name, and `"sins"` stands for `sins.exe`; `mirror = "https://ghproxy.net/"` is put in front of every address that is downloaded from (manifests and files); `url` is the manifest of `sins.exe` only, and `[update.urls]` names the manifest of a plugin in place of what the plugin says, `example = "https://.../beta/sins-update.json"`, such as for its beta versions; sins lists every plugin that says where its updates are there, under its name and with that address, so the user sees which key to change (for the development builds of sins itself, `url = "https://github.com/nerimoe/sins/releases/download/pre-release/update.json"`). The log says `Update: example 1.2.5 is ready and will apply on the next launch`, or `Update: example: <why not>`.

Another plugin that provides `update` replaces all of this. It learns of the plugins from `sins_plugin::sins::Sins::updatable` (the state `sins.plugins.updatable` of `sins`: one plugin per line, name, version, update URL and DLL, separated by tabs, and then `unused` for one that sins does not load). Only what the plugin `sins` itself set there counts, as the DLLs named are the files that get replaced, and any plugin can set a state.

## Games

sins knows no game by itself: no plugin runs or not by which game is there, and nothing in the core asks. The plugins of all games run, and each takes no part until the game is its own, which each tells by itself. The plugin of a game is a plugin like any other, and one in the plugins folder is all that a new game takes. It does two things: it has a service named after the game open while the game is its own, and does everything else while that service is there:

```rust
use sins_plugin::game::{Game, Place};

const GAME: Game = Game {
    // The IDs that the game may have. The first one is what it is taken to be if nothing tells.
    ids: &["SDXX", "SDXY"],
    exe: "mine.exe",
    args: "-screen-fullscreen 0",
    platform: "ACA1",
    id: &[Place::Literal { file: "mine_Data/Managed/Assembly-CSharp.dll" }],
    version: &[Place::Xml {
        file: "mine_Data/StreamingAssets/A000/DataConfig.xml",
        keys: &["version/major", "version/minor", "version/release"],
    }],
};

service! {
    struct Launch("launch");
    /// There while the game is this one.
    struct Mine("mine");
}

impl Launch {
    /// Where it looks for programs.
    fn places(&self) -> Result<Vec<PathBuf>> {
        let places = self.state("places")?;
        Ok(places.value(|text| {
            let text = String::from_utf8_lossy(text.unwrap_or_default());
            text.lines().map(PathBuf::from).collect()
        }))
    }
}

impl Plugin for MyGame {
    const NAME: &'static str = "game.mine";
    // The service of the game itself, those of its controls, and `cabinet/io`, for what every
    // cabinet has: Test, Service and coins.
    const PROVIDES: &'static [&'static str] = &["mine", "mine/*", "cabinet/*"];
    type Config = ();
    type Uses = ();

    fn start(ctx: Ctx, (): (), (): ()) -> Result<Self> {
        // Has the service of the game open while the game is this one.
        ctx.when(|ctx, (sins, launch): (Sins, Launch)| {
            let here = GAME.find(&launch.places()?).is_some();
            let open = Mutex::new(None);
            // Told what is written now, and again when the user writes something else.
            sins.state("platform.game")?.subscribe(move |written| {
                let ours = match String::from_utf8_lossy(written.value.unwrap_or_default()).trim() {
                    "" => here,
                    family => family == "mine",
                };
                let mut open = open.lock().unwrap();
                match (ours, open.take()) {
                    (true, None) => *open = ctx.provide("mine").ok(),
                    (false, Some(service)) => _ = service.withdraw(),
                    (_, as_it_is) => *open = as_it_is,
                }
            })?;
            Ok(())
        })?;
        // Tells which game it is, and how it is started.
        ctx.when(|_, (_, sins, launch): (Mine, Sins, Launch)| {
            let places = launch.places()?;
            let seen = GAME.look(GAME.find(&places).as_deref(), &places);
            sins.state("proposed.game")?.set(b"mine");
            sins.state("proposed.game_id")?.set(seen.id.as_bytes());
            sins.state("proposed.platform_id")?.set(seen.platform.as_bytes());
            if let Some(version) = seen.version {
                sins.state("game_version")?.set(version.to_string().as_bytes());
            }
            launch.state("game")?.set(GAME.command().as_bytes());
            Ok(())
        })?;
        ctx.when(|ctx, (_, io4): (Mine, Io4)| {
            // `mine/io` and `cabinet/io`, with the controls, and so on.
            Ok(())
        })?;
        Ok(Self)
    }
}
```

What is registered in a `when` on the service of the game is undone when that service goes, so nothing of the plugin is left once the game is another one. `sins_plugin::game` only reads files: a plugin that knows its game by something else than an exe does without it. A plugin that is to run without `launch` too, for a game that `[sins.platform] game` names, does not ask for both services at once, as the built-in ones do (`crates/plugins/src/recognize.rs`).

Its settings are those of any plugin: registered, they are in the config of every game. The built-in ones have theirs there only while the game is their own: they are registered as `#[hidden]`, so that sins knows and checks them whichever game is there, and described with `Ctx::describe_settings`, not hidden, in a `when` on the service of the game.

The service has no members: that it is there says which game this is, to every plugin. What a plugin of a game offers besides is in services of its own beside it, each there while what it needs is. The built-in ones have the controls of their cabinet in one service for each part of it: those on its IO board (`mai2/io`, `mu3/io`, `chuni/io`), which is an IO4 in these games and need not be in another, and those on its slider (`chuni/slider`). Each is there while the plugin has the device for it, which is while that device is emulated. The controls are known under the name of the cabinet (`mai2.p1_button1`, `chuni.slider.1.up`, see "Full ID" above): what a control is to the player has nothing to do with the board that it is wired to. Both CHUNITHMs have one cabinet, so `game.chuni` and `game.chusan` both have its controls in `chuni/io`, whichever of them takes part, and what is for either game is written once; only what is of CHUNITHM NEW alone is named after `chusan`. Any plugin may declare a service that another one declares too, as these do with `chuni/*`: what the name stands for is said where its type is (`sins_sega::games::Chuni`), and only one has it open at a time. Whether the game is its own, plugins of games tell in one way, so that only one of them takes part:

- `[sins.platform] game` names a family (`platform.game` of `sins`): the plugin of that family takes part and the others do not, whatever is in the folder. Nobody looks at files.
- It names none: the plugin whose exe is where `launch` looks for programs takes part (`places` of `launch`: the folder of the game where `[launch] game` names it with one, or else the folder of sins, and `bin` and `Package` in it). Other files are named from where the exe is.

A plugin that takes part tells `sins` its family, the ID and the version of the game and the kind of cabinet (`proposed.game`, `proposed.game_id`, `proposed.platform_id` and `game_version`), and `launch` the name of its exe with its arguments (`game`). The ID is what the files of the game say (`id`), or else what the ICF in its `amfs` says, or else the first of `ids`, which is a guess, and the log says so. What `[sins.platform]` says of `game_id` and `platform_id` counts before what a plugin proposes: which plugin of a game is used and which ID the game has are two things, and a plugin does not refuse an ID that it does not know. So a game with a new ID that an existing plugin fits needs `game_id` written, and nothing else.

Nothing of this is written to the config: which game is there is told anew each time sins starts, and the same config goes with another game.

| To have | Write |
|---|---|
| The game in the folder of sins | Nothing |
| Another ID than the plugin finds | `[sins.platform] game_id` |
| A plugin of a game without its game there, such as with only amdaemon in the folder | `[sins.platform] game` and `game_id` |
| The game somewhere else | `[launch] game`, with its path |
| amdaemon somewhere else | `[amdaemon] path` |

A plugin that is not that of a game and is only for some games uses the services of those games, and runs while one is there: the service of the game itself (`uses("chusan")`) where it has to do with the game, that of its controls (`Uses = Mai2`, which is `mai2/io`) where it presses them, and `cabinet/io` (`sins_sega::games::Cabinet`) for what every cabinet has, the switches of the operator and the coins, which is the same in every game, with a `ctx.when` for each of several, as [xbox-controller](../examples/xbox-controller/src/lib.rs) does. One that drives a device and not a game, such as a slider that is plugged in, sets the device itself (`slider`, `io4`), which is the same in every game that has it. Anyone who only wants to know which game it is reads `game`, `game_id`, `platform_id` and `game_version` of `sins`, which are what counts.

The kinds of `Place`: `Conf`, a `.conf` or `.ini` file, with keys such as `project.gameid` for `gameid` in `[project]`; `Xml`, with elements such as `version/major`; `Literal`, for IDs only, the one of `ids` that is a string in .NET code. The first place that says something counts. A version is three numbers, from one key or from three.

In C it is the same, with `provides = ['mine', 'mine/*', 'cabinet/*']`, `sins_open_service`, `sins_close_service` and `sins_when`. The header has nothing that reads the files of a game.

## Stopping

Plugins can be stopped at any time, and `start` may run again afterwards.

- `Interface::state(name)` is the plugin's own handle on a state: the same handle however often it is asked for, connected lazily on the first `set()` (reading `value()` / `sources()` or calling `subscribe()` never creates a connection) and kept until `release()` or the plugin stops; dropping it changes nothing. `Interface::state_as(name, label)` opens a separate connection of its own, visible immediately with its label (a key, a pad button); dropping all clones closes it and withdraws its source. `release()` withdraws a connection's source while keeping the handle open so you can `set()` again later.
- Whatever you register through a `Ctx` or `when` scope (hooks, subscriptions, connections, claims, services) is automatically torn down when the plugin or scope stops. Dropping a `Subscription` returned by `State::subscribe` changes nothing; call `sub.cancel()` if you need to end it early (safe even from inside the callback itself).
- Start threads with `ctx.spawn("name", |stop| ...)` instead of `std::thread::spawn`. Use `stop.sleep(...)` to pause; it returns false once the thread has to return. Don't block without a timeout: make sockets non-blocking, and use `recv_timeout` for channels.
- Hardware that is missing or unplugged is no reason to fail. Keep running, look for it on a thread, and take back what it has set, e.g. the card. Claim a device only once you can answer for it, and `release` it when you cannot any more. `start` returns an error only for what the user has to change, such as a missing setting. See [serial-bridge](../examples/serial-bridge/src/lib.rs).
- A service may also be opened while the plugin runs, in a callback (`ctx.provide("name")` for one that `PROVIDES` names). What a plugin does in one call is one step to the others: the service is there for them when the callback that opened it returns, so open it and add its states, references and hooks in the same call, and nobody who uses it starts with half of it. Done on a thread of your own, there is no such call, and it is there at once. A service that is taken back (`Export::withdraw`) is gone for whoever used it, also if the same call opens it again: that is another service, and they stop and start for it.
- `ctx.on_stop(|| ...)` is for everything else, such as turning off lights. It runs once nothing calls into the plugin any more; the last one added runs first. Services you use still work then, as plugins stop before those they depend on.
- A callback or thread that has not returned after 5 seconds is reported and given up on.
- Handles that are used too late do nothing, or return an error.

In C, use `sins_on_stop` to end threads (they can ask `sins_is_stopping`) and to free what your callbacks use.

## Advanced: Synchronous Command & Raw Device Layers

Only use `sins_plugin::command` (`Mux`, `Frame`, `Request`) or `sins_plugin::device` (`Devices`, `Device`, `RawDevice`) when your plugin needs to answer protocol transactions in real time (e.g., forwarding MIFARE auth or FeliCa commands to real reader hardware) or claim raw OS transports. If you only want to observe commands passively, subscribe to `mux.on_done` (an asynchronous `State`) instead.

All of these are plugins on an equal footing that only know each other's services, and any of them can be replaced:

```text
raw.nfc ──── frame.nfc ──── mux.nfc ─┬─ emulate.nfc ──── nfc ──── other plugins
 bytes        commands                └─ yours, if it answers commands
```

Names say what you get. A service without a prefix, such as `nfc`, `io4` or `led15093`, is the device as plugins use it: depend on that one to read cards, press buttons or get the lights. A service with a prefix is one layer of the way there, for those who take part in that layer: `raw.` is the place where the game reaches the device, `frame.` its protocol, `mux.` who answers. Names of plugins say how they do their work instead: `emulate.nfc` is the plugin that provides `nfc` by emulating a reader, and another plugin may provide `nfc` in another way.

`raw.<kind>` is provided by `devices`, and only while the cabinet has a device of that kind that sins handles: a game without a slider has no `raw.slider`, and when the user turns the card reader off in `[devices]`, to have the game talk to a real one, `raw.nfc` goes. Everything above then does not run, down to the plugins that use `nfc`, and the log says which service each of them waits for. Turning `mux.nfc` or `emulate.nfc` off is something else: the game still talks to sins then, and gets no answer unless another plugin gives it.

| What you want | Use | What it means |
|---|---|---|
| Put a card on the reader, press a button, subscribe to state updates | `sins_sega::{Nfc, Io4, ...}` | Asynchronous; works along with everybody else |
| Answer some of the commands, or change a reply | `command::Mux<Nfc>` | Synchronous; side by side with the built-in emulation, which gets what you don't want |
| Answer all commands alone | `command::Frame<Nfc>`, `claim` | Synchronous; `mux.nfc` and all that depends on it stop until you do |
| Speak to the game in bytes | `device::Devices`, `claim` | `frame.nfc` and all that depends on it stop |

If you also provide the service of what you replace, e.g. `mux.nfc` with `serve_mux` or `frame.nfc` with `Dispatcher` (see `sins_plugin::command`), the plugins that need it go on with yours.

**Answering commands.** `mux.on_command` handlers are asked one after the other on the multiplexer's worker thread, external plugins first:

- `Flow::Stop`: that is the answer, even if you have not written anything.
- `Flow::Continue` after `cmd.reply`, `cmd.answer` and the like: that is the answer unless somebody behind you has another one. For what others should know about, too.
- `Flow::Continue` otherwise: not yours.

Each command has its `opcode` as the protocol says, the `unit` for devices of more than one board, such as the LED boards of `led15093`, and the `addr` of the board on the line, also as the protocol says: the LED board of the card reader is at `Nfc::LED_BOARD` (0x08), so its 0x81 is not the reader's. Most devices have one board, at 0.

If commands belong together, call `cmd.hold()` with the first one. From then on you are asked before everybody else, until `cmd.release()`, or until somebody else does the same; for that board only, so holding the card reader does not hold its LED board. Unanswered commands are errors for the game, so never answer what you did not do.

**Synchronous handlers share one worker thread per device, and games give up after 2 seconds without an answer**, often for good:
- Keep `on_command` and `on_reply` fast (do slow I/O in background threads spawned with `ctx.spawn` and answer from memory). Any handler taking 50 ms or more is logged by plugin name.
- Commands wait while plugins start and stop. If a handler stalls past 1.5 seconds, the game gets the last answer marked with `cmd.keep()` (mark idle replies like "no card", never card-dependent answers), and the multiplexer detaches and quarantines the hung plugin (`Failed` once it returns, or `Stuck` if it never does) while spawning a fresh worker thread so other plugins keep running. The hung plugin is the one that keeps the thread: a handler that runs another hook in turn, as `emulate.io4` runs `io4::frame`, is not the one to go when a handler of that hook does not return.
- Do not sleep or wait in a handler for something that has not happened yet, such as a card arriving: that blocks everybody else. With `fast_read` of `mux.nfc`, the mux polls the chain every 10 ms for up to a second so any plugin's card is picked up immediately.

`mux.on_reply` changes replies once they are complete (also synchronously), and `mux.on_done` delivers `CommandRecord`s asynchronously after each command finishes, in the order in which the game did things with the device.

## C / C++ Plugins

Define `SINS_PLUGIN_NAME` and `SINS_PLUGIN_VERSION` (and `SINS_PLUGIN_UPDATE_URL`, if the plugin has one), include `include/sins_plugin.h`, and export `sins_plugin_register`, which registers the plugin with its [manifest](#the-manifest) and its `init`:

```c
#define SINS_PLUGIN_NAME "example"
#define SINS_PLUGIN_VERSION "1.0.0"
#include "sins_plugin.h"

static const char manifest[] =
    "uses = ['nfc']\n"
    "[about.port]\n"
    "default = 5\n"
    "en = ['Port', 'The COM port of the reader.']\n";

SINS_EXPORT HRESULT sins_plugin_register(const sins_api *api, sins_registrar *reg)
{
    return sins_register(api, reg, manifest, init, NULL);
}
```

Text in single quotes is as it is, so there is nothing to escape in C. The header puts the name and the version into what the DLL says of itself, in the file that defines them.

- `sins_state_*` subscriptions are asynchronous (callbacks run on your plugin's own thread, so slow work is safe); `sins_on_command` and `sins_on_reply` are synchronous on the mux worker thread and are disabled if they stall past 1.5 seconds.

- Registration: `sins_register`, with the manifest. Its `[category]` is what the plugin is for, in a word by language: lists of plugins show those of a category together (in Rust `Plugin::CATEGORY`, with those for SEGA's cabinets in `sins_sega::category`: `INPUT`, `CARDS`, `LIGHTS`, `NETWORK`, `CABINET`, `GAME`, `SINS`; sins knows the meaning of none)
- Services: `sins_open_service(ctx, "name")`, `sins_resolve_service(ctx, "name")`. A service is there while it is open, so one may be opened later than in `init`. One that is in `provides` with a name ending in `.*` or `/*` (`provides = ['raw.*']`, `provides = ['mine', 'mine/*', 'cabinet/*']`) stands for any service of that beginning, to open as the plugin learns that it has it, and `sins_close_service` takes it back. Members of `mine/io` are known as `mine.<member>`, without what follows the `/`
- Settings: described in the manifest, in `[about.<key>]`, and those that the plugin only knows of while it runs with `sins_describe_settings`, which takes such tables; read with `sins_setting_bool`, `sins_setting_int`, `sins_setting_string`; `sins_on_update`. Texts other than ASCII need `cl /utf-8`.
- Primitives & Connections: `sins_add_state` (with `SINS_MERGE_{HIGHEST,OR,MAX,LATEST,KEYED}`), `sins_get_state`, `sins_open_state`, `sins_state_set`, `sins_state_release`, `sins_state_close`, `sins_state_value`, `sins_state_sources`, `sins_state_subscribe` (takes an optional `sins_drop_fn` destructor called once when the subscription ends and returns `sins_subscription *`), `sins_state_unsubscribe`, `sins_subscription_feeds`, `sins_state_forward` / `sins_state_unforward` (`sins_forward *`), `sins_state_has_subscribers`, `sins_add_ref` (with its transform as a line, such as `bits 1 4 0:10`), `sins_set_descriptor`, `sins_add_hook` / `sins_add_exclusive_hook` (`sins_hook *`), `sins_hook_ref_of` / `sins_get_hook` (`sins_hook_ref *`), `sins_hook_attach` / `sins_hook_attach_early` / `sins_hook_is_empty` / `sins_hook_count`, `sins_hook_run` / `sins_hook_run_from` / `sins_hook_detach_stuck`, `sins_has_member`
- Topology & Graph: `sins_graph` writes the services, the members, the connections or the listeners, as lines of fields that tabs separate; `sins_on_topology` (a callback whenever any of these has changed; nothing waits for a change)
- Services that come and go: `sins_when`
- Cleanup: `sins_on_stop`, `sins_is_stopping`
- Commands: `sins_on_command`, `sins_on_reply`, `sins_claim_commands`, `sins_reply`, `sins_answer`, `sins_set_status`, `sins_hold`, `sins_release`, `sins_keep`, `sins_require_per_read`, `sins_command_is_prebuild`
- Raw devices & mirrors: a device is a hook of its service `raw.<kind>` that only one plugin can have, and sins runs it with each message of the game (`SINS_DEVICE_*`, see `sins_add_device`). `sins_device`, `sins_claim_device` (turns the messages into the calls of a `sins_raw_device`), `sins_release_device`, `sins_device_mirror` (what sins answers by itself, as TOML: kind, key, patches and framing; up to 16 keyed slots per device); `sins_add_device` (how the game reaches it, as TOML) is for whoever says what the cabinet has, which is the built-in `devices`

## Built-in Services

All state- and notification-bearing members are `State`s (with an explicit `MergeMode`); custom extension chains are `Hook`s. Of the states in the last column, those that are events (`MergeMode::Event`) are named in the table of payloads below; the others are values, which hold what the device shows or has been told until that changes.

| Service | Key States & Hooks | Notification States |
|---|---|---|
| `io4` | `State`: `switch.<group>.<bit>`, `coin` (the coin switch), `active_low`, `adc.0..7`, `spinner.0..3`, `unique`, `refresh`; `Hook`: `frame` | `coin.add`, `io4.button.changed`, `io4.coin.inserted`, `io4.gpio.changed`, `io4.pwm.changed`, `io4.unique.changed` |
| `nfc` | `State`: `card`, `scan` (`Control::button` Normal), `model` (the reader of the cabinet, `1` to `3`, said by the plugin of the game); `Hook`: `emulate` | `nfc.polling.changed`, `nfc.card.detected`, `nfc.card.read`, `nfc.card.removed`, `nfc.led.changed`, `nfc.led.thinca`, `nfc.mode.normal` |
| `led15070` | `State`: what each board shows, each a state of its own, the boards counted from 0 in the order in which the cabinet has them: `<board>.fet`, `<board>.dc`, `<board>.gs`. They are there from the start for the boards that the cabinet is declared to have, and hold what the board shows until it shows something else, so whoever comes later reads it | |
| `led15093` | `State`: `board` (what the board says it is, said by the plugin of the game: `<board>\t<chip>\t<chip in boot mode>\t<firmware version>\t<firmware checksum>`); `<board>.lights`, what each board shows, a state of its own for each as `led15070` has them | |
| `slider` | `State`: `touch`, `cell.1..32` (`Control::pressure` Advanced), the cells as the board reports them *(the slider board that CHUNITHM has; how the cells lie in a cabinet is said by the plugin of its game, see `chuni/slider`)* | `slider.lights` |
| `vfd` | — | `vfd.state.changed`, `vfd.text.written`, `vfd.image.drawn` |
| `nusec` | — | `nusec.play_count.added` |
| `hwmon` | `State`: `cpu_temp` | — |
| `sins` | `State`: `config`, `plugins`, `version`, `commit`, `command`, `hooks`, `dlls`, `debug`, `language`, `game`, `game_id`, `platform_id` (what the cabinet is of: the family of the game, its ID and the kind of cabinet, each what `[sins.platform]` says or else what the plugin of a game proposes, see [Games](#games)), `platform.game`, `platform.game_id`, `platform.platform_id` (what `[sins.platform]` itself says, empty where it says nothing), `proposed.game`, `proposed.game_id`, `proposed.platform_id` (set by the plugin of a game while the game is its own), `game_version` (such as `2.55.00`, which the plugin of the game reads from its files; not set if nobody knows it); `registry` (`MergeMode::Keyed`), values that the game finds in the registry of Windows in place of what is really there (`Sins::set_registry`), which it reads from when it starts; `paths` (`MergeMode::Keyed`), where the game finds files and folders instead of where it looks (`Sins::set_paths`), which it goes by from when it starts; `names` (`MergeMode::Keyed`), where the names that the game looks up lead instead (`Sins::set_names`), and `network` (`MergeMode::Keyed`), the network that the game believes the PC to be in (`Sins::set_network`), both of which it learns when it starts; `addresses` (`MergeMode::Keyed`), where connections of the game to an address go instead (`Sins::set_addresses`), `certificates` (`MergeMode::Keyed`), root certificates that the game trusts besides those that Windows does (`Sins::set_certificates`), `pc` (`MergeMode::Keyed`), what else the PC is like to the game, and what the game may do to it (`Sins::set_pc`), and `functions` (`MergeMode::Keyed`), what functions of DLLs answer the game (`Sins::set_functions`), likewise; `ignored` (`MergeMode::Latest`), the sources that states do not hear, one `<state> <plugin> [<label>]` per line: what that plugin sets on that state (under that label only, if there is one) counts as little as if it had not set it, for the merged value, for subscribers and for `sources()`. The lines of all plugins count together, and at once; `[sins] ignore` has those of the player. A reference stands for the state it leads to, and `sins.exe --describe` marks such sources as `(ignored)`; `setup`, `1` if sins was started to set it up and not to play (`sins.exe --setup`), so that no game is to start; `dipsw.1`..`dipsw.8`, the DIP switches of the cabinet (`[1]` on, `[0]` off), which plugins that know the cabinet set and the plugin `system` gives to the game when it starts; `Hook`: `handshake`, run when a game connects, before it learns its devices and settings; `tables`, run when it then learns `registry`, `paths`, `names`, `addresses`, `certificates`, `network`, `pc` and `functions`, as all plugins together have them, to change what others say (lines of `<table> <line>`, `Sins::on_tables`). Use `sins_plugin::Sins` (`dipsw(n)`, `on_handshake`, `on_tables`, `updatable`) | `exit`, `sins.hook.ready`, `sins.settings.declared`, `sins.plugins.updatable` (the plugins that say where their updates are, see [Updates](#updates)) |
| `auto` | `Hook`: `import`, run once, when it makes a `sins.toml` where there is none, for plugins that know what the user has set before, see **Hooks** *(replaceable via `provide("auto")`)* | — |
| `migrate.segatools` | *(uses `auto` and `launch`. Adds what is set in `segatools.ini` to a new `sins.toml`, and tidies the folder. A plugin that knows another tool attaches to `import` as well)* | — |
| `update` | — *(replaceable via `provide("update")`; checks `[update] url` and the plugins that say where their updates are in the background, and replaces `sins.exe` and their DLLs for the next launch, see [Updates](#updates))* | — |
| `patch` | `State`: `set` (`MergeMode::Keyed`), how plugins need patches to be, one `<program>_<id> = <value>` per line, as in `[patch.set]` (`sins_plugin::patch::Patch::set`): it counts after what the user says there, and before the `default` of a patch; `items`, the programs of the game with their patch files, one per line, `<program>\t<patch file>\t<state>\t<note>`, the patch file being where it is in the folder, or its address (`none`, `ready`, `fetching`, `failed`); `folder`, where the patch files are. *(The patches that the user turns on in `[patch.set]`, of the files `<file name of the program>.toml`, in lower case, one for all builds of a program. They are in `sins\patches` next to the folder of the plugins, in the folders in there, and at each address of `[patch] url`; in this order, the first that has a patch of an id that fits counts. How a file is written is at the top of `crates/plugins/src/patch.rs`. A patch is as the user sets it, or else a plugin, or else its `default`; without any of them it is as the file of the game has it, and one that does not fit is not offered. Each address is asked for `<url>/<file>` for each program once each time sins runs, and again when the page says so; what comes is kept in `sins\patches\online`, and no game waits for it. It changes the programs in the hook `program` of `launch`, so the DLLs of a game are none that it can change)* | — |
| `bepinex` | *(uses `sins` and `launch`. Has BepInEx, if it is in the folder of the game, start in the game with a DLL of sins, and moves the `winhttp.dll` that BepInEx comes with out of the way, into the folder `BepInEx`)* | — |
| `crackproof` | *(uses `launch`. Attached early to its hook `program`, puts what a program that comes packed with CrackProof unpacks to in its place, with the unpacker of Senbei (`third_party/senbei`), so that none of the loader of the packer runs. A plugin that knows another packer does the same)* | — |
| `http` | *(`[http] enable = false` turns it off, `listen = "127.0.0.1:48080"`, `allow_remote = false`, `names = []`)* `State`: `listen`; `Hook`: `request` (receives HTTP/1.1 request bytes, return `Flow::Stop` with full HTTP response bytes for what `http` does not answer itself). Read-only REST (`/api/graph`, `/api/states`) + single RFC 6455 WebSocket (`/api/ws`) with client-driven ref-counted subscriptions and socket-scoped control inputs. No CORS: browsers may only call or upgrade it from its own pages (`Origin` / `Sec-Fetch-Site` checked), and the `Host` must name this PC: `localhost`, an address (a loopback one unless `allow_remote`) or one of `names`, so that a page of another site cannot reach it by pointing a name of its own at this PC (DNS rebinding), with `allow_remote` neither | — |
| `relay` | *(off by default; `[relay] enable = true`, `Uses = Sins`)* Passes what the game sends to its servers through sins, and logs every connection and every HTTP request. It says nothing in `names`, but changes what comes of it (`Sins::on_tables`), so that it counts whichever plugin leads a name where. For each name that leads to a server, it listens at an address of this PC (127.83.82.x, at the ports of `[relay] ports`; names that lead to one server as they are first seen share an address, as amdaemon needs it) and passes on what arrives to the server that the name leads to at that time; names lead to 192.0.2.x, which `addresses` leads to where it listens, since amdaemon does not take an address of this PC for a server. HTTP requests get the name of the server as `Host`, and one connection each. `State`: `paths` (`MergeMode::Keyed`), the paths of questions over HTTP that plugins want to see, one per line; `Hook`: `exchange`, such a question and its answer before the game gets it, which handlers may change. It also has an address of the relay that a handler can give to the game in place of one more server. Use `sins_sega::Relay::on_exchange`; the bytes are described at `sins_sega::relay::Exchange`. The built-in plugin `allnet` puts the server of the game itself there, which the startup server names. So a name may lead to another server while the game runs, such as with another `default` in `[dns]`: what arrives from then on goes there, and the relay asks the new server again what led to one more server, for the one that goes with it. Change servers between two plays only; what the game got from the old server as it started stays until it starts again | — |
| `webui` | `State`: `pages` (`MergeMode::Keyed`), the pages of plugins, and `panels` (`MergeMode::Keyed`), the cabinets of games as they are drawn, each one `<id> <JSON>` per line, see [Pages](#pages). Serves the page around them at `/`, and `/ui/sins.css` and `/ui/sins.js` for them; with `sins.exe --setup` it opens the browser | — |
| `raw.<kind>` | Provided by `devices` for each kind of device of which the cabinet has one that sins handles, such as `raw.nfc`, and only while that is so. `State`: `devices`, those devices, one per line as in `declare` of `devices`, each with its number among those of its kind. Whoever speaks with devices of that kind in bytes uses it. |
| `devices` | `State`: `declare` (`MergeMode::Keyed`), which devices the cabinet has and how the game reaches them, one per line (`device::Devices::declare`); of several plugins, the one loaded last counts for a key. io4, nfc, vfd, nusec and hwmon are declared by `devices` itself. The game learns them when it starts. Settings: `<id> = false` in `[devices]` only, for a real device; what else is set there goes once a game starts, as plugins may declare devices until then: a name that is not that of a device is turned off in the file until someone declares that device, and what is no name, such as a key of a table, is removed (`Ctx::unused_settings`). A device that nobody has declared is no device: a plugin that wants one of its own, such as a COM port that the game opens, declares it, and takes it by its name with `device::Devices::when_device` | — |
| `raw.<kind>` | *(provided by `devices`, while the cabinet has a device of that kind that sins handles)* `Hook`: one for each device, under its name and for one plugin alone (`nfc` of `raw.nfc`, `led_1p` and `led_2p` of `raw.led15070`): whoever attaches has the device, and sins runs the hook with each message of the game (`device::Device::of`, `claim`). `State`: `devices` (`MergeMode::Latest`), those devices, one per line as in `declare` | — |
| `mai2` / `mu3` / `chusan` / `chuni` | *(provided by `game.*` plugins)* Nothing: it is there while the game is that one and its plugin takes part, see [Games](#games) | |
| `cabinet/io` | *(provided by the `game.*` plugin that takes part, while `io4` is there; declarative `Control` refs onto `io4`, known as `cabinet.<member>`)* What every cabinet has, by one name in all of them. `State`: `test`, `service`, `coin` (ref onto `io4.coin`), plus the undescribed ref `coin.add` for who counts coins itself, and `coin.block` (`Lamp`): 1 while the cabinet holds the coins back. The game holds an output of the board on while it takes coins, which opens their way, and lets go of it while it takes none, so this is 1 while that output is off. Which output that is, the files of the game for amdaemon say (`coin_block`, in O.N.G.E.K.I. the second of `switch_20_23`) | `coin` |
| `mai2/io` / `mu3/io` / `chuni/io` | *(provided by `game.*` plugins while `io4` is there, `chuni/io` by that of either CHUNITHM; declarative `Control` refs onto `io4`, known as `mai2.<member>` and so on)* `State`: player buttons, `mu3` `lever` (`IntConvert` `Axis`). Which switch of the board each is, the plugin of the game does not know: it knows what the game calls it (`button_01`, `photo_sensor_1`), how it reads while pressed and what it is to a player, and has the place from what the files of the game for amdaemon say, `settings` of `amdaemon`. These services are there once that is, are made again when it says another way, and have no member for what it does not say, which the log tells. The first CHUNITHM has no amdaemon, so its plugin says the places itself. The files of O.N.G.E.K.I. name every switch by where it is (`switch_player_0_05`) and its outputs several at once (`switch_00_15`), and say nothing more: which of them is which button or light is in a table of the game itself, which its plugin has a copy of, by those names. `mu3/io` has the lights of its six buttons, which the plugin of the game tells from the outputs that the game sets: `led.buttons`, R, G and B of each, the three left ones first, 255 or 0. `mai2/io` has the lamps that the cabinet has on that board as well, which the plugin of the game tells from the outputs that the game sets and that its files name: `led.reader.1p`, `led.reader.2p`, `led.camera.ring` and `led.camera.rec` (`Lamp`: the code reader of each player, the ring of the camera and its recording lamp; `sins_sega::games::Mai2::on_cam` gives them as bits), and `led.billboard` (`Colors`: the light above 1P, then that above 2P) | |
| `chuni/slider` | *(provided by `game.chusan` while `slider` is there; declarative `Control` refs onto `slider`, known as `chuni.<member>`)* `State`: `slider.<n>.up`/`.down` (the upper and the lower cell of column 1 to 16 of the slider), plus the undescribed refs `slider.touch` (all cells at once) and `slider.lights` (what the game shows on it), so that who has a slider for the cabinet needs this service and no other (`sins_sega::games::ChuniSlider`) | |
| `chusan/led` | *(provided by `game.chusan` while `led15093` is there; refs onto it, known as `chusan.led.left` and so on)* `State`: `led.left` and `led.right`, what the game shows on each of its two boards, the left half of the billboard with the left air tower and the right one: R, G and B of each of its lights (`sins_sega::games::ChusanLed`). Of CHUNITHM NEW alone, so it has the name of that game and not of the cabinet | |
| `mu3/led` | *(provided by `game.mu3` while `led15093` is there; a ref onto it)* `State`: `led.lights`, what the game shows on its light board: R, G and B of each of its lights (`sins_sega::games::Mu3Led`) | |
| `mai2/led` | *(provided by `game.mai2` while `led15070` is there; refs onto it)* `State`: of the board of each player, `1p` and `2p`: `led.<player>.gs`, what the game shows on the lights of the buttons and of the body, R, G, B and the speed of fading of each of its 32 lights; `led.<player>.fet` and `led.<player>.dc`, as the boards say them (`sins_sega::games::Mai2Led`) | |
| `launch` | `State`: `places`, where it looks for programs, a folder per line: that of the game where the command line of sins or `[launch] game` names it with one, or else the folder of sins, and `bin` and `Package` in it. A program named without a folder is started from the first of them that has it, and whoever looks for the game or for what comes with it looks there. `game`, the game with its arguments when `[launch]` names none, as the plugin of the game says it; one that is in none of `places` is not started, and then what the hook `daemon` gives runs alone and sins ends with it; `game_devices`, the IDs of the devices that the game opens itself, one per line, for a game that leaves all else to amdaemon: its process gets these of sins and nothing more (no table of plugins, nothing of the platform), and none at all if the list is empty; not set, the game gets all of sins, as amdaemon does; `game_args`, more to start the game with, after what `game` says; `Hook`: `daemon`, run before the processes start, for a plugin that sets what to start first; `program`, with which plugins say what runs in place of the file of a program, see **Hooks** and "The programs of a game" below. `State`: `files`, other files that the game reads and that plugins want to change by the same hook, one path per line. `State` (event): `look`, which has it run again. `State`: `game_dlls`, `daemon_dlls`, more DLLs to load into the game or amdaemon, one path per line, merged with those of `[launch]`; only those of the kind of the process are loaded, and one that cannot be is left out. The user puts DLLs for the game into the folder `game` next to that of the plugins (`game_folder`) *(settings in `[launch]`; disable it to start the game some other way. What plugins make of a program is put into the new process before that runs, moved to where the process has the program, and nothing is written to disk)* | `launch.process.started`, `launch.process.exited` |
| `amdaemon` | Setting `path`, where amdaemon is; without it, it is in the first of `places` of `launch` that has it, which is where the game is, or else in the folder of sins. `State`: `files`, the JSON files of the game for it, one per line, in the order that the game has them read in (set by the plugin of the game; they are next to amdaemon); `change` (`MergeMode::Keyed`), changes to what they say, one per line, `key = <JSON>`, the plugin loaded last counting for a key; `settings`, what amdaemon is started with on the cabinet as it is now, as JSON, for whoever goes by what the files say, such as the plugin of a game for where its buttons are on the IO board (`input` and `output` in it). It follows the files named, the changes, the DIP switches and the region, and is not there without amdaemon, nor before anybody has said which files it reads. sins makes one file of the files that are for this cabinet and of the changes, tables key by key, each later one over the earlier ones, a list as a whole, and starts amdaemon with that file alone. A file is for the cabinet by its `condition`: `dipsw` by the DIP switches, `region` (`JPN`, `EXP`, `CHN`) by the state `region` of `keychip`. One with anything else in it, which sins cannot tell, is not used, and the log says so. A file that is not in `files`, such as a `config_hook.json`, is not read: what it would say goes into `change`. amdaemon reads several files nearly so, and differs in what no file of a known game does. Of a section that a file turns off (`enable: false`) it takes nothing else from that file, so a later file that only turns it on leaves it without what it needs, with which amdaemon does not start; to sins the rest of that file counts. A section in which a file does not say `enable` is on to it, also after a file that has turned it off; to sins it stays as it was. And the lists of `input`, `output`, `jvs` and `credit.coin_selector_AS6DB` it puts together in ways of their own. What no file has of a section, the plugin that turns it on has to say. Setting: `delivery`, `server` or `client`, which is DIP switch 1. It gives `launch` the command line and `devices` the card reader | — |
| `mux.<device>` | `Hook`: `command`, `reply`; `State`: `snapshot` (`MergeMode::Latest`), `mirror.per_read` (`MergeMode::Keyed`), `refresh` (`MergeMode::Event`). Use `command::Mux` or `sins_on_command` | `commands`, `commands.dropped` |
| *(commands)* | Some commands are asked by the frame parser, not by the game: `io4` `0x100` for each report (`Io4::POLL`), `slider` `0x01` for each report while the scan runs (`Slider::REPORT`) | — |
| `frame.<device>` | `Hook`: `commands`, for one plugin alone; `State`: `snapshot` (`MergeMode::Latest`; `[1]` while the game side may use answers made ahead, `[0]` while it may not, which the mux says before it hands back an answer that is not to be used again), `snapshot.refresh` (`MergeMode::Latest`; set to have the answers made again, which says nothing about whether they may be used), `answer.<name>` (the answers that the frame parser has made ahead, which the game side uses by itself while it can; they are its own: the game asks sins whenever it cannot use them, and gets what the hooks of the mux make then, so another plugin that wants another answer takes part there and does not set these). Use `command::Frame` or `sins_claim_commands` | — |

## Pages

The built-in `webui` shows pages in a browser, each in a tab, and any plugin can have one. The dashboard (`page.dashboard`), the plugins with their settings (`page.settings`) and "About" (`page.about`) are plugins that do so like any other, and `update` has its own page for what it updates: turn one off with `enable = false` in its section, or put your own next to them.

A page is an HTML document of its own that the plugin serves, so it may be made with anything. `webui` shows it in a frame, and it goes when its tab is left: whatever it had pressed is let go of then.

```rust
use sins_plugin::web::{Http, Page, Place, WebUi};

type Uses = (Http, WebUi);

fn start(_: Ctx, _: Settings, (http, webui): (Http, WebUi)) -> Result<Self> {
    let page = Page::new("lamps").text("en", "Lamps").text("zh", "灯光").order(200);
    // Keep what it returns: the page goes with it.
    Ok(Self { _page: webui.page(&http, &page, include_str!("lamps.html"))? })
}
```

- `.place(Place::Settings)` makes it the settings of the plugin instead of a tab: the page of settings shows it in place of the form that sins makes, below the switch that turns the plugin on and off, and as high as what it shows. Such a page saves what is set in it itself, with `POST /api/settings`. While the plugin does not run its page is not there, so the form is. `keyboard` has such a page: a key is picked for a control by pressing it, on the drawing of the cabinet or in the list below it.
- `.icon("M3 13h8V3H3v10z...")` is the picture next to its name on the side: the `d` of one SVG path in a box of 24 by 24, as the Material icons are. Without the SDK it is `"icon"` in the JSON. A page without one gets a picture that all such pages share.
- `http.on_request(|request| ...)` answers anything else, also below `/api/`, such as what the page asks for. `request.is_local()` says whether it comes from this PC. What `http` answers itself (`/api/graph`, `/api/states`, `/api/ws`) does not get there.
- Without the SDK: attach to the hook `request` of `http`, and set the state `pages` of `webui` to `<id> <JSON>` on one line: `lamps {"path":"/pages/lamps/","order":200,"place":"tab","texts":{"en":"Lamps"}}`.

`/ui/sins.css` has the looks of the other pages, light and dark. A page has a `<main>` with what it shows in boxes of the class `panel`; its name is above it already, so it needs no heading of its own. `button.primary`, `button.plain`, `.badge` (with `ok`, `warn` or `bad`), `.muted` and `.mono` are there, and a checkbox is a switch. `/ui/sins.js` has what most pages need; it only uses the API below:

```html
<link rel="stylesheet" href="/ui/sins.css">
<script type="module">
import { bus, onLang, say, words } from "/ui/sins.js";
bus.watch("slider.slider.lights", ({ value, sources }) => { /* now, and whenever it changes */ });
bus.press("chuni.ir1", 1);
bus.release("chuni.ir1");
</script>
```

**Drawings.** No page knows a cabinet: the plugin of a game says what it looks like, in the state `panels` of the service `webui`, as `<id> <JSON>` on one line. Set it in `ctx.when_service("webui", ...)`. The dashboard and the keys of `keyboard` show it.

| Key | Meaning |
|---|---|
| `texts` | What the game is called, by language |
| `size` | `[width, height]` of the drawing, in units of its own |
| `shapes` | Its parts, those behind first |
| `also` | The names that controls are known under which are listed with this cabinet though it does not draw them, such as `cabinet` for what every cabinet has |

Each shape is a `rect` (`[x, y, width, height]`, with `round` corners), a `circle` (`[x, y, radius]`) or a `path` (as in SVG), and may have:

| Key | Meaning |
|---|---|
| `control` | The control that it presses, such as `chuni.slider.1.up`. An axis moves along the width of a `rect` |
| `shows` | What else presses it: `[{ "id": "slider.touch", "at": 30 }]`, `at` being the byte of a state that has several inputs |
| `light` | Its color: `{ "state": "chusan.led.left", "at": 0, "order": "rgb" }`, the bytes from `at` on in the order of `order` |
| `label`, `middle` | A short text, and where, if not in the middle |

Other buttons of the game are listed below the drawing by themselves.

## HTTP & WebSocket API (`http`)

The built-in `http` plugin exposes a read-only local JSON REST API and an RFC 6455 WebSocket channel on top of `Ctx::graph()` and `State`:

| Endpoint | Response / Behavior |
|---|---|
| `GET /api/graph` | `{ seq, services, members, connections, listeners }`. `listeners` are the plugins that hear a member, each `{ plugin_id, plugin_name, service, member }`: the subscribers of a state, or the handlers of a hook. `seq` is the sequence number that `on_topology` last gave, 0 before the first change. Each member includes its full `id`, `ref_target` (`{ service, member, id }`), `transform`, and decoded `control` (`kind`, `level`, `group`, `group_texts`, `order`, `texts`). Each connection includes `id`, `plugin_id`, `plugin_name`, `via` (the full ID of the member that it sets), `via_service`, `via_member`, `label`, allowing clients to resolve every connection that reaches a control or root member through any `ref_target` chain. |
| `GET /api/states` (`?service=...`) | `{ states: [...] }` with each `State` member's merged `value` (`{ hex, bytes, text?, control_value? }` or `null`) and active `sources` (`plugin_id`, `plugin_name`, `conn`, `label`, `rev`, `changed_rev`, `data`). |
| `GET /api/states/<id>` | Single `State` object with `value` and `sources`, by its full ID, such as `/api/states/cabinet.coin` |
| `GET /api/ws` | RFC 6455 WebSocket upgrade — the sole live event stream and control input channel. Subscriptions are driven on demand by connected clients and reference-counted per member (`0` clients = `0` bus subscriptions). |

**Security & Lifecycle:** Browser cross-origin access is disabled (no CORS headers). Both REST requests and WebSocket handshakes must pass `Origin`, `Sec-Fetch-Site` (`same-origin` or `none`), and `Host` (`localhost`, an address, which must be a loopback one unless `[http] allow_remote = true`, or one of `[http] names`, such as `cabinet.lan`); non-browser clients without `Origin` are accepted. Connections are served on threads of their own; once `http` stops, none calls into it any more (it waits for the calls under way, and shuts the sockets down). A WebSocket frame that stalls half-way for a ping interval closes the socket (1002): what was read of it is gone, so the next bytes could not be told from a frame of their own. Every control input opened by a WebSocket is released immediately when the socket closes (close frame, TCP reset, read error, or ping timeout). Other plugins can answer everything else by attaching to `http.hook("request")`, see [Pages](#pages); `http` adds a header `x-sins-peer`, `local` or `remote`, whatever the client has sent.

**Settings (`/api/settings`, from `page.settings`):** only for the PC that sins runs on, also with `allow_remote` (`403` for others): whoever can change the settings can have sins start any program.

- `GET`: `{ config, plugins: [{ name, file, version, external, state, why, enabled, settings: [{ key, kind, default, value, is_set, min, max, level, secret, custom, texts }] }] }`. `state` is `running`, `standby` (it runs, and has none of the services open that it has declared by name, so it takes no part now, such as the plugin of a game that is not here), `waiting`, `failed`, `stuck`, `displaced` or `off`. A `key` that ends with `*` stands for any that the user names. Of a `secret` setting only `is_set` is told.
- `POST {"set": {"dns.default": "my.server", "http.listen": null}}` writes these to `sins.toml`, `null` for the default; all of them, or none if one is wrong: `{"ok": true}` or `{"error": "...", "key": "dns.default"}`. Comments and everything else in the file stay. sins then takes them as if the user had edited the file.

**WebSocket Messages (Client → Server JSON text frames):**

- Subscribe (`ids` and/or `prefixes`; high-rate internal logs such as `mux.*.commands` are skipped by `prefixes` and only subscribed when explicitly named in `ids`; the current `value` + `sources` of the members that this message names are delivered as `state` messages before anything that changes later, also of those subscribed to before, and an event has none; the `result` says that the request was taken, and may come before them. A client that does not read for so long that more than 1024 messages wait for it is disconnected in place of missing some: it connects again and is told what there is then):
  ```json
  {"op":"subscribe","ids":["chuni.ir1"],"prefixes":["mai2."],"req":1}
  ```
- Unsubscribe:
  ```json
  {"op":"unsubscribe","ids":["chuni.ir1"],"prefixes":["mai2."],"req":2}
  ```
- Set a described `Control` (`Button`, `Pressure`, `Axis`, `Analog`; non-control states and hooks return an `error`; accepts `value`, `pressed`, or `hex`; `label` defaults to the socket's `"ws:<n>"`):
  ```json
  {"op":"set","id":"chuni.ir1","value":1,"label":"my-pad","req":7}
  {"op":"set","id":"example.trigger","label":"my-pad","req":8}
  ```
- Release a held control connection:
  ```json
  {"op":"release","id":"chuni.ir1","label":"my-pad","req":9}
  ```

**WebSocket Messages (Server → Client JSON text frames):**

- Greeting on connect:
  ```json
  {"type":"hello","label":"ws:1","seq":14}
  ```
- State update, of what there is when subscribing or of what is set later:
  ```json
  {"type":"state","id":"chuni.ir1","service":"chuni/io","member":"ir1","source":{"plugin_id":4,"plugin_name":"http","label":"my-pad"},"data":{"hex":"01","bytes":[1],"control_value":1},"value":{"hex":"01","bytes":[1],"control_value":1},"changed":true}
  ```
- Topology change notification (clients re-fetch `GET /api/graph` when needed):
  ```json
  {"type":"topology","seq":15}
  ```
- Command acknowledgement (`rev` included for `set`, `released` included for `release`) and errors (`req` included when present):
  ```json
  {"type":"result","req":7,"ok":true,"rev":1}
  {"type":"error","req":7,"error":"member 'io4.secret' is not a described control"}
  ```

## Payloads

Everything is little endian and without padding unless noted. The `sins-sega` crate has types for most of these.

**Card** (`State("card")` and `Hook("emulate")` of `nfc`):

| Kind | Bytes |
|---|---|
| MIFARE | `0x10`, UID length `u8` (0 to 7, 0 for the default UID), UID, sector 0 (64 bytes, blocks 0 to 3). An Aime access code is 10 BCD bytes at offset 38 of sector 0. |
| FeliCa | `0x20`, IDm (8 bytes), optionally PMm (8 bytes) |

**States**

| Name | Payload |
|---|---|
| `io4` `switch.<group>.<bit>`, `test`, `service`, `cabinet/io` `test`, `service`, and all buttons of `mai2/io` / `mu3/io` / `chuni/io` | `u8`: 1 = pressed |
| `slider` `cell.<n>` | `u8`: how hard cell `n` (1 to 32, as the board reports them) is pressed |
| `chuni/slider` `slider.<n>.up`/`.down` | `u8`: how hard the upper or the lower cell of column `n` (1 to 16, from the left as the player sees it) is pressed. A column has no state of its own: who presses a whole column sets both |
| `io4` `active_low` | `[u16; 2]`: one bit per switch of each group, that of the plugin loaded last |
| `io4` `adc.<n>`, `spinner.<n>` | `u16` |
| `io4` `unique` | Up to 29 raw bytes of the report |
| `mu3/io` `lever` | `i16`: left to right |
| `slider` `touch`, `chuni/slider` `slider.touch` | `[u8; 32]`: how hard each cell is pressed, 0 for not at all (keys press with 128). In the order of the board, which in the cabinet of CHUNITHM is 16 columns of 2 cells from the right, the upper cell first. What all plugins set is merged, the highest value counts |
| `sins` `registry` | Text, one value per line: `<root>\<key>\<name> <kind> <data>`. The root is `HKLM` or `HKCU`; in the path, `%20` is a space and `%25` a `%`. Kinds: `dword <number>`, `sz <text up to the end of the line>`, `binary <hex>`, `void` (a text that is listed but cannot be read). A key that has any such value is all made up: what no plugin says of it is not there. `<root>\<key>\* tree` is no value: the key and all below it are the game's own, which can make any key there and set any value, and reads back what it has set until it ends (`RegValue::Tree`), for keys that a program makes for itself and that Windows would only let an administrator make; `amdaemon` has one for the payment service. A key that the game is refused is in the log (`Registry: the game cannot make ...`). Of several plugins, the one loaded last counts for a value. The built-in plugins `keychip` and `system_info` write theirs here |
| `sins` `paths` | Text, one per line: `<from> <to>`. Every path that starts with `from` is at `to` instead, whatever the case and the kind of slash, as long as `from` ends where a part of the path does (or is a drive, such as `E:`). In `from`, `%20` is a space and `%25` a `%`; `to` is the rest of the line, an absolute path, with a `\` at its end if it is a folder. Of several that fit, the longest `from` counts. Of several plugins, the one loaded last counts for a `from`. The built-in plugin `vfs` writes the drives of a cabinet here |
| `sins` `names` | Text, one per line: `<name> <where>`, a host name or an address. The name alone does not exist for the game; `*` in place of where is what Windows says. A name that starts with `*` is every name that ends with the rest; the name itself counts before an ending, and a longer ending before a shorter one. A name that no line is about is left to Windows. Of several plugins, the one loaded last counts for a name. The game learns them when it starts. The built-in plugin `dns` writes SEGA's names from `[dns]` |
| `sins` `addresses` | Text, one per line: `<from> <to>`, two IPv4 addresses. A connection of the game to `from` goes to `to` instead, at the same port, and the game still believes to be connected to `from`. Of several plugins, the one loaded last counts for a `from`. The game learns them when it starts. |
| `sins` `certificates` | Text, one per line: a root certificate (DER) in base64, as between the first and the last line of a PEM file, without line breaks. The game trusts servers that it vouches for, as it does those that Windows trusts: what it says of a name or a date still counts. It is for what goes by Windows, such as WinHTTP, and what reads the roots of Windows (`CertOpenSystemStore`), such as the OpenSSL in amdaemon; not for a program that has its own list. Only the processes of the game that have all of sins trust it, and Windows is left as it is. Those of all plugins count. The game learns them when it starts. |
| `sins` `network` | Text, one per line: `local`, `router` and `subnet` with an address each, `mac` with `01:02:03:04:05:06`, and, if what the game sends to everyone is to go elsewhere, `broadcast` with an address (`sins_plugin::sins::Network`). The game learns it once, as it starts; without any, it sees the network of the PC. The built-in plugin `netenv` writes it from `[netenv]` |
| `sins` `pc` | Text, one per line, each as it is on this PC if no line says otherwise: `name <name of the computer>`; `timezone <minutes east of UTC>`; `day <start> <length>`, so that each day, from that minute on in UTC, seems to have only that many of its 1440 minutes; `set_clock no`, so that the game cannot set the clock, and `restart no`, so that it cannot restart Windows, though it believes so; `hidden <text>...`, so that drives whose device has one of these in its name are not there (`sins_plugin::sins::Pc`). Of several plugins, the one loaded last counts for each. The game learns them when it starts. The built-in plugins `pcbid`, `clock`, `dvd` and `windows` write theirs here |
| `sins` `display` | Text, one per line: `windowed yes` or `no`, `framed yes` or `no` (a window with a title bar and a border), `monitor <number>` (0 for the primary one), `dpi_aware yes` or `no`, `size <width> <height>` (`sins_plugin::sins::Display`, `Sins::set_display`, `Sins::display`). How games are to show. No game is told this as it is: the plugin of each game reads it and has its game show so in the way that game takes, such as arguments to start it with (`game_args` of `launch`) for a game made with Unity, or `d3d9` below. Without any line, a game shows as it does by itself. Of several plugins, the one loaded last counts for each. The built-in plugin `display` writes it from `[display]` |
| `sins` `d3d9` | Text, one per line, as `display` without `size`: what the hook in the game does to the windows of a game with Direct3D 9 (`Sins::set_d3d9_window`). The plugin of such a game writes it from `display`. Without any line, the windows are left alone. The game learns it as it starts |
| `sins` `watched` | Text, one per line: an absolute path as it is on this PC, with `%20` for a space and `%25` for a `%`. Whenever a process of the game writes to that file, or to one in that folder, plugins hear of it (`sins.file.written`, `Sins::set_watched`, `Sins::on_file_written`). What all plugins say counts together. The game learns them as it starts |
| `sins` `functions` | Text, one per line: `<DLL>!<function> <kind> <value>`, what the function answers a game that asks for it with `GetProcAddress`; with `@<ordinal>` after its name, it is found by that as well. It is called as a function of C. Kinds: `number <n>`; `path <path>`, where the game finds that path (`paths`), as a wide string: the function stays as it is if the path leads nowhere else, and none at all is an empty string; `fill <text>`, which is 0, with the text where the second argument points if the third says that there is room. A DLL whose name starts with `$` need not be there: the game can load it, and it has these functions alone (all such DLLs share them). 32 functions at most. Of several plugins, the one loaded last counts for a function. The game learns them when it starts. The built-in plugins `amvideo` and `vfs` write theirs here |
| `hwmon` `cpu_temp` | `u32`, as the driver would return it |

**Hooks**

| Name | In | Out |
|---|---|---|
| `io4` `frame` | The 64-byte IN report (`Io4Frame`) | The same, changed |
| `raw.<kind>` `<device>` | A message of the game to the device: a byte that says what it is (`DEVICE_OPEN`, `DEVICE_WRITE`, `DEVICE_READ`, …), then what goes with it, see `sins_add_device` | The answer for the game: an `HRESULT`, then the bytes of a read or an IOCTL |
| `auto` `import` | Text as in `sins.toml`, with what plugins before have added | The same, with more of it: a line `<section>.<key> = <value>` for each setting, and lines that start with `#` for what the user reads at the top of the file |
| `launch` `program` | A program of the game: the absolute path of its file, a line feed, and the whole file (`sins_plugin::launch::Program`) | The same, with the file that runs in its place |

**The programs of a game.** What runs is what plugins make of the file of a program, and the file stays as it is. `launch` runs the hook `program` right before the program starts, and each plugin gets the program as the one before has left it. A plugin that says what the file really is, such as one that unpacks it, uses `on_program_early`: it then comes before all that use `on_program`, also before those of others, which get the unpacked program. With `sins.exe --setup` the hook runs once `launch` knows what it would start, so that a plugin can say what it has for the program, such as settings. What comes back must be a whole EXE file that needs no more room in memory than the program had.

Other files that the game reads go the same way once a plugin has named them with `launch.set_files(&[path])` (state `files`), such as the DLLs in `*_Data\Managed` of a game made with Unity. What has become of one is in a temporary file while sins runs, and every program that `launch` starts finds that when it opens the one that was named, or has Windows load it with `LoadLibrary`, loaders of mods in it included, under the path that it has always had. Only the DLLs that a program cannot start without stay as they are: Windows loads them before sins is there. Handlers get programs and files alike, so look at the name or at what is in it.

What has to run in the game itself goes into a DLL of the kind of the game, x86 or x64, which `launch` loads before the game runs. A plugin has it in itself, and puts it into a file with `extract`, or names one that is there:

```rust
use sins_plugin::launch::{extract, Launch};

launch.set_game_dlls(&[extract("example", include_bytes!("game.dll"))?])?;
```

The built-in plugins `crackproof` and `patch` use nothing but `on_program` and the like:

```rust
ctx.when(|_, launch: Launch| {
    launch.on_program(|program| {
        if !program.name().eq_ignore_ascii_case("chusanApp.exe") {
            return None; // Leaves it as it is.
        }
        let mut file = program.file.to_vec();
        file[0xe9bec3] = 0;
        Some(file)
    })
})?;
```

Defining a hook (`Export::hook` / `Export::exclusive_hook`, or `sins_add_hook`) returns an owning `Hook` / `sins_hook *` that runs the chain and derefs (or converts via `sins_hook_ref_of`) to `HookRef` / `sins_hook_ref *`. Consumers only get `HookRef` / `sins_hook_ref *` (attach and inspect only), so handlers can trust what they are given, such as the address of a command.

**Mirrored answers, full-mux prebuild, and per-read opt-out (`mux.<dev>.mirror.per_read`, `refresh`, `Request::is_prebuild`).** The hook answers hot read queries (`io4` HID polls, `hwmon` CPU temp IOCTL, `nfc` idle `card_detect` with SG sequence patching, `slider` scan-mode streaming) and fire-and-forget writes (`nfc` LEDs, `slider` `set_led`, `led15070`, `led15093`) directly from keyed SeqLock shared-memory mirror slots backed by ordinary `State`s (`frame.<dev>::answer.<name>`), logging mirrored reads asynchronously back to `mux.<dev>.commands` (`CommandRecord.mirrored = true`, `[mirror]`) and `SINS_LOG_COMMANDS` via a lock-free SHM event ring (overflows recorded in `mux.<dev>.commands.dropped`). A write that the hook has answered ahead is run through the `mux` afterwards, in the order in which the game wrote. It is a command as any other, only that the game does not wait for it (`is_prebuild()` is `false`, `CommandRecord.mirrored` is `false`): whoever follows `on_done` has what the command has set before its record, and none is lost when the ring overflows. `mux.<dev>.commands` says all that the game did with the device in the order of it: a read that the game answered by itself comes before whatever the game asked sins for after it. Such a read is told to the plugin whose answer the game read, whoever has the device by then, and nobody is told of a read whose answer is gone by the time sins hears of it. Looking at an answer without the game reading it, as the hook does after a HID write, records nothing. An answer made ahead that no handler makes is not waited for while plugins start or stop: there is none then, and the answers are made again once the handlers have changed. Answers are built ahead of time through the complete `mux` pipeline (`on_command`, holders, `on_reply`, `emulate`, and `io4.frame`) whenever inputs, `command`/`reply` hook revisions, holders, or `mux.<dev>.refresh` change. Consequently, attaching additional `command`/`reply`/`frame` handlers, `hold()`, `commands` subscribers, or `SINS_LOG_COMMANDS=1` no longer disables the fast path. Handlers that consume external events when live must stay read-only when `cmd.is_prebuild()` returns `true` (`nfc::card_detect` only prebuilds the idle no-card answer), and any handler that genuinely requires every game read to bypass the mirror must opt out explicitly via `Handlers::require_per_read(ctx, reason)` — which disables mirroring for that device only and publishes `<plugin> <reason>` on `mux.<dev>.mirror.per_read`. Devices skipped structurally: `nusec` (stateful billing NVRAM/log with >256 B transfers), `vfd` (unframed variable-length text stream + large bitmaps), and `net` (unbounded hostname DNS keys). For time-varying effects such as autofire, prefer setting `io4` or game `State`s from your plugin's own timer thread (`ctx.spawn` + `stop.every(...)`) rather than hooking `frame` + polling `refresh`.

**Forwards and pending answers.** Which states an answer is made from is declared, never guessed: a handler says `Handlers::refresh_on(&state)` for a state its answers read (sins forwards every change of it to `mux.<dev>.refresh`, which the mux forwards to the frame parser while mirroring is on), `Handlers::refresh_after(&subscription)` for a subscription whose callback works something out and then calls `refresh()` (such as counting coins), and the frame parser's `Dispatcher::on_snapshot(answers, f)` feeds the answer states it rebuilds. When a state changes, sins follows these forwards and feeding subscriptions and marks every mirrored answer they lead to as *pending*, before `set` returns; the mark lasts until each feeding callback has run with that change (or its delivery is dropped). A game read that hits a pending answer waits for the new one, at most `MIRROR_PENDING_WAIT` (100 µs), and then takes whatever is there — so a read never gets the answer from before a change that is already on its way, and a stopped or hung sins costs a read at most that long. With nothing pending, a read costs about 1 µs and allocates nothing.

**Legacy IO DLL polling rate (`[legacy].poll_rate_hz`).** Because segatools IO DLLs (`mai2io`, `mu3io`, `chuniio`) expose only poll functions, `legacy` polls them at `[legacy].poll_rate_hz` (default `1000` Hz = 1 ms, range `60..=4000`, live-updatable): higher rates reduce sampling latency at the expense of extra CPU and `dllhost` IPC traffic, while lower rates save CPU while adding up to one interval of delay. Built-in `keyboard` uses an event-driven `WH_KEYBOARD_LL` / `WH_MOUSE_LL` message loop with zero idle CPU and falls back to 1 ms polling if hook installation fails, UIPI blocks a higher-integrity foreground window, or periodic `GetAsyncKeyState` cross-checking detects missed events.

**Values that devices tell, and events** *(subscribe with `State::subscribe`)*

| Name | Kind | Payload |
|---|---|---|
| `nfc.polling.changed` | value | `u8`: 1 = started |
| `nfc.card.detected`, `nfc.card.read` | event | Source plugin ID `u32`, revision `u64`, card |
| `nfc.card.removed`, `nfc.mode.normal` | event | None |
| `nfc.led.changed` | value | R, G, B |
| `nfc.led.thinca` | value | Request data of command `0x82` |
| `io4` `coin`, `<game>` `coin` | value | The coin switch of chute 0, a button (`MergeMode::Or`): one byte, nonzero while it is closed. A coin is counted when it closes, and once however many sources hold it closed: a key that the keyboard and an IO DLL both read is one coin for each press |
| `io4` `coin.add` | event | Coins that have been counted already, such as those of a real board: chute `u8` (0 or 1) and count `u16` (`Io4::insert_coin`) |
| `io4.button.changed` | value | `[u16; 2]`: bits as the game sees them, so active-low ones are inverted |
| `io4.coin.inserted` | event | chute `u8`, added `u16`, total `u16` |
| `io4.gpio.changed`, `io4.pwm.changed`, `io4.unique.changed` | value | Report data after the opcode, up to 62 bytes |
| `led15070` `<board>.fet` | value | 3 values |
| `led15070` `<board>.dc` | value | R, G, B for each of 32 LEDs |
| `led15070` `<board>.gs` | value | R, G, B, fade speed (0 = at once) for each of 32 LEDs |
| `led15093` `<board>.lights` | value | R, G, B for each LED the game has sent, up to 66 |
| `slider.lights` | value | B, R, G for each LED of the slider from the right, as the game sends them (96 bytes, of which 31 LEDs are used) |
| `vfd.state.changed` | value | 24-byte state, see `VfdState` in [devices.rs](../crates/sins-sega/src/devices.rs) |
| `vfd.text.written` | event | The same state, then the text in the encoding the state names |
| `vfd.image.drawn` | event | x `u16`, first line `u8`, width `u16`, last line `u8`, pixels. **Big endian** |
| `nusec.play_count.added` | event | added `u32`, total `u32` |
| `sins` `exit` | event | Exit code `u32` |
| `sins.hook.ready` | event | Nothing |
| `sins.file.written` | event | The path of a file of `watched` that a process of the game has written to, as the game opened it once `paths` has been applied. Writes that follow each other closely may come as one |
| `sins.settings.declared` | value | A list of `[key, [default], comment]` for settings, `[key, [], comment]` for those without a default, and `[table, comment]` for sections, with comments in the language of the config |
| `sins.settings.unused` | value | The keys of the config that nothing uses, one per line: no plugin that sins has, running or not, has said anything about them. Set before `sins.settings.declared`. `auto` turns them off in `sins.toml` (`#~ key = value` at the end), and brings them back once something uses them |
| `sins.settings.dropped` | value | The keys of the config that are to be removed from it, one per line: the plugin whose section they are in says that they can be nothing to it (`Ctx::unused_settings`). Set before `sins.settings.declared`. `auto` removes them from the file |
| `launch.process.started` / `launch.process.exited` | event | `daemon`, `game` or `single`, a tab, then the ID of the process, a tab and its command line / the exit code in decimal |
| `commands` of `mux.<device>` | event | Opcode, unit, address, status (`u32` each), flags `u8` (bit 0 = `answered`, bit 1 = `mirrored`), request length `u16`, request, reply. See `command::CommandRecord` |

**Values of settings**, as `sins.settings.declared` has them in its lists: `0x01` + `u8` for booleans, `0x02` + `i64` for numbers, `0x03` + UTF-8 for texts, and `0x04` + (`u32` length, value) per item for lists.
