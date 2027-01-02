# sins

[![CI](https://github.com/nerimoe/sins/actions/workflows/ci.yml/badge.svg)](https://github.com/nerimoe/sins/actions/workflows/ci.yml)

sins is not segatools. It runs arcade games on a normal Windows PC (x64): emulates the cabinet's system and hardware, in pure Rust.

**[sins.neri.moe](https://sins.neri.moe)**: the manual for players and [why sins](https://sins.neri.moe/guide/why) (Chinese). QQ group: [sins交流群](https://qm.qq.com/q/7lg30Bg9Vu) (1137823647).

- **One `sins.exe` for all games.** `sins.toml` says which game it is and what the cabinet has.
- **Everything is a plugin.** Built-in plugins (`sins`, `auto`, `devices`, `launch`, `frame.*`, `mux.*`, `emulate.*`, `game.*`) providing flat runtime services (`devices`, `io4`, `nfc`, `mai2`, ...) and external DLLs run on the same bus with the same ABI (ABI 1). External plugins can feed input, subscribe to events, answer single commands of the game, claim whole devices, replace any layer in between, change the program that is to run, or load a DLL of their own into the game. See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), [docs/plugins.md](docs/plugins.md), and [docs/HISTORY.md](docs/HISTORY.md).
- **All inputs at once.** Keyboard, controllers, card readers and IO DLLs work side by side: sins merges what they say, so a controller does not turn the keyboard off.
- **Steady input under load.** The game reads answers made ahead from shared memory and does not wait for plugins. With every core busy, 99.9 % of inputs from a native plugin reached a simulated game within 1.2 ms (segatools: 6.7 to 61 ms). When idle, the two are alike, and an IO DLL of segatools takes about 0.5 ms longer in sins. [Numbers and conditions](https://sins.neri.moe/guide/why#输入延迟) (Chinese).
- **segatools DLLs**: `aimeio`, `mai2io`, `mu3io` and `chuniio` DLLs work as plugins via the built-in `legacy` loader plugin, x64 and x86 alike: x86 ones, such as most of those for CHUNITHM, run in a 32-bit process of their own that sins starts. A DLL is set up for everything it exports, whatever the game, so the card reader of a `mu3io` DLL works in maimai DX, too.
- **Mods for the game**: a `.dll` or `.asi` only has to be put into `sins\game` to be loaded into the game, such as duolinguo for CHUNITHM. Those that are somewhere else, or for amdaemon, go into `[launch] game_dlls` / `daemon_dlls`, as with `-k` of segatools.
- **BepInEx** in the folder of a game starts with it, without the `winhttp.dll` that it comes with, which gets in the way of amdaemon.
- **Touch of maimai DX is left to mods, on purpose**: use [AquaMai](https://github.com/MuNET-OSS/AquaMai), or its updater [MuMod](https://github.com/MuNET-OSS/AquaMai/tree/HEAD/MuMod). A real touch panel works as it is.
- **Not ported yet**: e-payment (Thinca), EWF, hwreset, `dns.replaceHost` and custom ports, and saving the keychip / LED EEPROM state to disk.

## Use

Run `sins.exe` where the game is. The first time, it writes `sins.toml` with what it finds out about the game, what `segatools.ini` says if there is one, and every setting of sins and its plugins, each with what it means, in English, Chinese or Japanese. A folder set up for segatools is tidied that once: the IO DLLs that `segatools.ini` names go into `sins\plugins`, and what only segatools needed (its start scripts, `inject`, hook DLLs) goes into `segatools_backup`; nothing is deleted. Then the `launch` plugin starts what `[launch]` says. You can also pass a target directly:

```powershell
sins.exe
sins.exe amdaemon.exe -f -c config_common.json config_server.json config_client.json
```

Plugins and the bus run once inside `sins.exe`, shared by all game processes it starts. Put plugins into a `sins\plugins` folder next to `sins.exe`, or where `[sins] plugins` says, also while sins runs. All folders of sins are in `sins`, as `plugins` in the folder of the game itself is that of MelonLoader. See [examples](examples) for some, such as playing with an Xbox controller.

A lightweight hook DLL (`sins_hook.dll`, embedded in `sins.exe` and extracted to `%LOCALAPPDATA%\sins`) runs inside each game process, x64 or x86 alike: `sins.exe` carries one of each and loads the one that fits, so the x64 amdaemon and the x86 game of CHUNITHM run with the same `sins.exe`. It is there to handle Win32 platform hooks and forward raw COM/HID/IOCTL I/O to `sins.exe` over Named Pipe IPC. Protocol codecs and device emulation run inside `sins.exe`.

While sins runs, http://127.0.0.1:48080 shows the cabinet with its lights, who presses what, and all settings. `sins.exe --setup` opens that page without starting the game. Only this PC can reach it unless `[http] allow_remote` says otherwise, and `[http] enable = false` turns it off.

To change what plugins say, such as where a board is, put a `.toml` file into `sins\plugins`; `sins.exe --describe` shows every value and which plugin said it. See `data` in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

sins logs to its console, where the game processes log, too, and to `sins.log` next to `sins.toml`, which starts anew each time; each line there says when and which process. The logs of the last 100 times, up to 1 GB, are in `sins\logs`, named after when they began. `SINS_LOG_STDERR=0` keeps the console quiet, `SINS_LOG_COMMANDS=1` also logs every command the game sends to a device, and `sins.exe -d` adds what the game itself says through `OutputDebugString`.

## Build

```powershell
rustup target add i686-pc-windows-msvc   # for the hook of x86 games
cargo build --release      # target/release/sins.exe
cargo test --workspace
```

```text
crates/
├── sins/          # sins.exe: hosts the bus and plugins, starts the game, injects the hook DLL
├── hook/         # sins_hook.dll: platform hooks and pure raw Win32 I/O proxy
├── winhook/      # Generic Win32 hooking, virtual COM ports, TOML parser
├── platform/     # What the game sees of the PC: its network, clock and name, as plugins say; windows and Direct3D
├── bus/          # Connects devices and plugins across processes (IPC)
├── dllhost/      # Calls C functions of a DLL by name, here or in a 32-bit process for x86 DLLs
├── plugins/      # Plugin loader and built-in plugins (`auto`, `devices`, `frame.*`, `mux.*`, `emulate.*`, `game.*`, `legacy`, ...)
├── sins-plugin/   # Rust SDK for writing plugins (ABI 1)
└── sins-sega/     # Types for the SEGA devices and games, for plugins that use them
examples/              # Example plugins
include/sins_plugin.h   # C/C++ header for writing plugins (ABI 1)
```

## License

sins is under the [GNU Affero General Public License, version 3 only](LICENSE), with the [sins Plugin Exception](LICENSE-EXCEPTION): a plugin that talks to sins through its public plugin interfaces can have any license, closed source included. IO DLLs made for segatools are such plugins, too.

What plugins are built with is under the MIT License: [`crates/sins-plugin`](crates/sins-plugin), [`crates/sins-sega`](crates/sins-sega), [`include`](include) and [`examples`](examples).

[`third_party/senbei`](third_party/senbei) is a part of [Senbei](https://github.com/Momoko-Ayase/Senbei) by Momoko-Ayase and contributors, under AGPL-3.0-only with an [exception of its own](third_party/senbei/LICENSE-EXCEPTION) for plugins of sins.
