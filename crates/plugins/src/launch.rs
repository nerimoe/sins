//! Built-in `launch` plugin: starts the game, with the hook of sins in it, and ends sins when the game
//! ends. Without it, sins only serves whatever is started some other way.
//!
//! What it starts comes from `sins.exe <command>`, or else from `[launch]`: the game, or without one
//! that of the state `game`, after the daemon, or without one what the hook `daemon` says, such as
//! amdaemon as the plugin `amdaemon` has it. It goes by what it is told alone, and knows no game.
//!
//! Its state `places` says where it looks for programs, a folder per line: that of the game, where
//! the command line of sins or `[launch] game` names it with one, or else the folder of sins, and
//! `bin` and `Package` in it. A program that is named without a folder is started from the first
//! of them that has it. Whoever looks for the game or for what comes with it looks there too.
//! A game that a plugin names and that is in none of them is not started: the daemon runs alone
//! then, and sins ends with it. Notification states of `launch`:
//! - `launch.process.started`: `"<role>\t<process ID>\t<command line>"`
//! - `launch.process.exited`: `"<role>\t<exit code>"`
//!
//! where the role is `daemon`, `game` or `single`. States of `launch`, which plugins set and
//! `launch` reads when it starts the processes:
//! - `game`: the game, with its arguments, for when `[launch]` names none, as the plugin of the
//!   game says it: the name of its exe, which `launch` finds.
//! - `game_devices`: the devices that the game opens itself, one ID per line, for a game that
//!   leaves all else to amdaemon: it gets these of sins and nothing more. Not set: all of sins.
//! - `game_args`: more to start the game with, after what `game` says, for when `[launch]` names
//!   no game.
//! - `game_dlls`, `daemon_dlls`: more DLLs to load into the game or the daemon, one path per line,
//!   as `[launch]` has them too. Only those of the kind of the process are loaded.
//!   One that cannot be loaded is left out, and the log says so.
//!
//! Its hook `daemon` runs when it is about to start the processes: a plugin that knows what to
//! start before the game sets it, as a command line. With `sins.exe --describe` it starts nothing.
//!
//! What runs is what plugins make of the file of a program, by its hook `program`, see
//! [`sins_plugin::launch`]. So is what the game reads of the files that plugins name in the state
//! `files`, one path per line: what has become of one is in a file of its own while sins runs, where
//! the game finds it in place of the one it opens. The hook runs when the program starts, or once `launch` knows what it would
//! start if sins is only being set up (`sins.exe --setup`), and when a plugin asks for it with the
//! event `look`.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    CloseHandle, DuplicateHandle, GetLastError, DBG_CONTINUE, DBG_EXCEPTION_NOT_HANDLED,
    DUPLICATE_SAME_ACCESS, HANDLE, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Diagnostics::Debug::{
    ContinueDebugEvent, DebugActiveProcess, DebugSetProcessKillOnExit, ReadProcessMemory,
    WaitForDebugEvent, DEBUG_EVENT, EXCEPTION_DEBUG_EVENT, EXIT_PROCESS_DEBUG_EVENT,
    OUTPUT_DEBUG_STRING_EVENT,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateProcessW, DeleteProcThreadAttributeList, GetCurrentProcess,
    GetExitCodeProcess, InitializeProcThreadAttributeList, ResetEvent, ResumeThread, SetEvent,
    TerminateProcess, UpdateProcThreadAttribute, WaitForMultipleObjects, WaitForSingleObject,
    CREATE_NEW_CONSOLE, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT,
    INFINITE, PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, STARTUPINFOEXW,
};

use crate::temporary::Folder;
use sins_plugin::game::has_file;
use sins_plugin::launch::Program;
use sins_plugin::sins::Sins;
use sins_plugin::{config, Ctx, Hook, MergeMode, Plugin, Result, State, Update};
use winhook::dprintf;
use winhook::inject::{fill_image, inject_dll, run_to_entry, Arch};
use winhook::log::OWN_CONSOLE;

config! {
    #[name(en = "Start the game", zh = "启动游戏", ja = "ゲームの起動")]
    #[doc(
        en = "Starts the game when sins starts. A program given on the command line takes precedence.
              When turned off, sins starts nothing and the game has to be started manually.",
        zh = "sins 启动时自动启动游戏。命令行中指定了程序时以命令行为准。
              关闭时 sins 不启动任何程序，需手动启动游戏。",
        ja = "sins の起動時にゲームを起動します。コマンドラインでプログラムを指定した場合はそちらが優先されます。
              オフにすると sins は何も起動しません。ゲームは手動で起動します。",
    )]
    pub struct Settings {
        #[name(en = "amdaemon", zh = "amdaemon", ja = "amdaemon")]
        #[doc(
            en = "The program started before the game. Empty: the amdaemon found by [amdaemon], or only the game if it has no amdaemon.",
            zh = "在游戏之前启动的程序。留空则启动 [amdaemon] 找到的 amdaemon；游戏没有 amdaemon 时只启动游戏。",
            ja = "ゲームより先に起動するプログラム。空欄なら [amdaemon] が見つけた amdaemon を起動し、amdaemon のないゲームではゲームのみを起動します。",
        )]
        #[advanced]
        daemon: String = "",
        #[name(en = "Game", zh = "游戏", ja = "ゲーム")]
        #[doc(
            en = "The game executable, optionally with arguments. Empty: the game sins finds in its own folder. With a path, sins looks for the game in that folder instead. sins exits when the game exits.",
            zh = "游戏程序，可带参数。留空则启动 sins 在所在文件夹里找到的游戏；填写路径时，改为在该路径的文件夹里识别游戏。游戏退出时 sins 随之退出。",
            ja = "ゲームの実行ファイル。引数も指定できます。空欄なら sins が自身のフォルダーで見つけたゲームを起動します。パスを指定すると、そのフォルダーでゲームを判別します。ゲームが終了すると sins も終了します。",
        )]
        game: String = "",
        #[name(en = "Wait before the game", zh = "游戏延迟启动", ja = "ゲーム起動までの待ち時間")]
        #[doc(
            en = "Milliseconds to wait after amdaemon is ready.",
            zh = "amdaemon 就绪后再等待的毫秒数。",
            ja = "amdaemon の準備完了後に待機するミリ秒数。",
        )]
        game_delay_ms: u32 = 2000,
        #[name(en = "Window for the game's output", zh = "游戏输出单独开窗口", ja = "ゲームの出力を別ウィンドウに")]
        #[doc(
            en = "Shows the game's output in a separate console window.",
            zh = "在单独的控制台窗口中显示游戏的输出。",
            ja = "ゲームの出力を別のコンソールウィンドウに表示します。",
        )]
        game_new_console: bool = true,
        #[name(en = "Game process without sins", zh = "游戏本体不带 sins", ja = "ゲーム本体に sins を入れない")]
        #[doc(
            en = "Keeps sins out of the process of the game itself; amdaemon is not affected. The devices that the game opens itself are then the real ones, and a game whose process opens every device, such as CHUNITHM, does not run.
                  When turned off, the game decides what its process gets of sins: only its light boards for maimai and ONGEKI, everything for CHUNITHM.",
            zh = "sins 不进入游戏本体的进程，amdaemon 不受影响。此时游戏本体自己打开的设备访问的是真实硬件；所有设备都由游戏本体打开的游戏（例如中二节奏）无法运行。
                  关闭时，游戏本体得到 sins 的哪些部分由游戏决定：舞萌和音击只有灯板，中二节奏是全部。",
            ja = "ゲーム本体のプロセスに sins を入れません。amdaemon には影響しません。このときゲーム本体が自分で開くデバイスは実機になり、すべてのデバイスをゲーム本体が開くゲーム（CHUNITHM など）は動きません。
                  オフのときは、ゲーム本体が sins のどの部分を受け取るかをゲームが決めます。maimai とオンゲキは LED ボードのみ、CHUNITHM はすべてです。",
        )]
        game_without_sins: bool = false,
        #[name(en = "DLLs for the game", zh = "注入游戏的 DLL", ja = "ゲームに読み込む DLL")]
        #[doc(
            en = "Additional DLLs injected into the game, such as mods. Plugins can add more. Only DLLs matching the game's architecture (x64 or x86) are injected.",
            zh = "额外注入游戏程序的 DLL，例如 mod。插件也可以添加。只注入与游戏位数（x64 或 x86）一致的 DLL。",
            ja = "ゲームに追加で読み込む DLL（mod など）。プラグインも追加できます。ゲームと同じアーキテクチャ（x64 または x86）の DLL のみ読み込まれます。",
        )]
        #[advanced]
        game_dlls: Vec<String> = [] as [&str; 0],
        #[name(en = "DLLs for amdaemon", zh = "注入 amdaemon 的 DLL", ja = "amdaemon に読み込む DLL")]
        #[advanced]
        daemon_dlls: Vec<String> = [] as [&str; 0],
    }
}

/// Something to wait for, which whoever knows of it sets: an event of Windows, so that it can be
/// waited for together with a process.
struct Signal(HANDLE);

// A handle of an event may be used from any thread.
unsafe impl Send for Signal {}
unsafe impl Sync for Signal {}

impl Signal {
    /// Not set, and set until it is reset.
    fn new() -> Self {
        Self(unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) })
    }

    fn set(&self) {
        unsafe { SetEvent(self.0) };
    }

    fn reset(&self) {
        unsafe { ResetEvent(self.0) };
    }
}

impl Drop for Signal {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// Waits until one of `handles` is set, or a process among them has ended, for up to `timeout`:
/// which one it is, the first of them if several are. `None` if none is in that time.
fn wait_any(handles: &[HANDLE], timeout: Duration) -> Option<usize> {
    let millis = u32::try_from(timeout.as_millis()).unwrap_or(INFINITE);
    let which =
        unsafe { WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, millis) };
    let index = which.wrapping_sub(WAIT_OBJECT_0) as usize;
    (index < handles.len()).then_some(index)
}

/// The program that a command line starts.
fn program(command: &str) -> &str {
    let command = command.trim_start();
    match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or(rest),
        None => command.split_whitespace().next().unwrap_or(""),
    }
}

/// Whether `program` is named with the folder that it is in.
fn has_folder(program: &str) -> bool {
    Path::new(program).parent().is_some_and(|dir| !dir.as_os_str().is_empty())
}

/// Where programs are looked for, see `places`: the folder of the first of `commands` that names
/// its program with one, or else the folder of sins, and `bin` and `Package` in it.
fn places(commands: &[&str]) -> Vec<PathBuf> {
    let named = commands.iter().map(|command| program(command)).find(|name| !name.is_empty());
    match named.filter(|name| has_folder(name)).and_then(|name| Path::new(name).parent()) {
        Some(dir) => vec![dir.to_path_buf()],
        None => [".", "bin", "Package"].map(PathBuf::from).into(),
    }
}

/// `command` with its program where it is: one that is named without a folder is in the first
/// of `places` that has it, and is started by its path there, as Windows does not always look
/// for a program in the folder that sins runs in. `None` if none of them has it.
fn located(command: &str, places: &[PathBuf]) -> Option<String> {
    let name = program(command);
    if name.is_empty() || has_folder(name) {
        return Some(command.to_string());
    }
    let dir = places.iter().find(|dir| has_file(dir, name))?;
    let command = command.trim_start();
    let rest = match command.strip_prefix('"') {
        Some(quoted) => &quoted[(name.len() + 1).min(quoted.len())..],
        None => &command[name.len()..],
    };
    let path = dir.join(name).to_string_lossy().into_owned();
    Some(match path.contains([' ', '\t']) {
        true => format!("\"{path}\"{rest}"),
        false => format!("{path}{rest}"),
    })
}

/// `PROCESS_CREATION_MITIGATION_POLICY_IMAGE_LOAD_PREFER_SYSTEM32_ALWAYS_ON`.
const PREFER_SYSTEM32: u64 = 1 << 60;

/// The hook with which plugins say what runs.
#[derive(Clone, Copy)]
struct Made(Hook);

impl Made {
    /// What is to run in place of the file of the program that `command` starts, or `None` if
    /// that is it.
    fn of(&self, command: &str) -> Option<Vec<u8>> {
        self.of_file(Path::new(program(command)))
    }

    /// Same, for the file at `path`.
    fn of_file(&self, path: &Path) -> Option<Vec<u8>> {
        if self.0.is_empty() {
            return None;
        }
        let path = std::path::absolute(path).ok()?;
        let file = std::fs::read(&path).ok()?;
        let program = Program { path: &path.to_string_lossy(), file: &file };
        let (outcome, said) = self.0.run(&program.encode());
        Program::decode(&said).filter(|_| outcome.modified).map(|program| program.file.to_vec())
    }
}

/// The files that plugins want to change, each once, as absolute paths.
fn named_files(state: &State) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = Vec::new();
    state.sources(|source| {
        for line in String::from_utf8_lossy(source.data).lines().filter(|l| !l.trim().is_empty()) {
            let path = std::path::absolute(line.trim()).unwrap_or_else(|_| line.trim().into());
            if !files.iter().any(|before| before.as_os_str().eq_ignore_ascii_case(&path)) {
                files.push(path);
            }
        }
    });
    files
}

/// What plugins have made of files of the game, and where it is.
#[derive(Default)]
struct Files {
    /// Kept for as long as a game may read them.
    folder: Option<Folder>,
    /// What tells the hook of them, see `winhook::HOOK_FILES`.
    lines: Vec<String>,
}

impl Files {
    fn of(made: Made, files: &[PathBuf]) -> Self {
        let mut all = Self::default();
        for path in files {
            let Some(file) = made.of_file(path) else { continue };
            if let Err(e) = all.add(path, &file) {
                dprintf!("Launch: the game gets {} as it is: {e}\n", path.display());
            }
        }
        all
    }

    fn add(&mut self, path: &Path, file: &[u8]) -> std::io::Result<()> {
        if self.folder.is_none() {
            self.folder = Some(Folder::new()?);
        }
        let folder = self.folder.as_mut().expect("just made");
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let to = folder.add(&name, file)?;
        self.lines.push(winhook::path::line(&path.to_string_lossy(), &to.to_string_lossy()));
        Ok(())
    }
}

/// What to start.
#[derive(Clone, PartialEq)]
enum Plan {
    Single { command: String, hook: Hooked, role: Role },
    Pair { daemon: String, game: String, game_hook: Hooked, delay: Duration, new_console: bool },
}

/// What of sins a process gets.
#[derive(Clone, PartialEq)]
enum Hooked {
    All,
    /// Only these devices, see `game_devices`. None of them: nothing.
    Devices(Vec<String>),
}

/// What plugins say, see the states of `launch`.
struct Said {
    daemon: String,
    game: String,
    game_args: String,
    game_hook: Hooked,
}

impl Plan {
    /// What it starts, in that order.
    fn commands(&self) -> Vec<String> {
        match self {
            Plan::Single { command, .. } => vec![command.clone()],
            Plan::Pair { daemon, game, .. } => vec![daemon.clone(), game.clone()],
        }
    }

    /// What to start, and the game that a plugin names but that is not in `places`.
    fn new(
        command: String,
        settings: &Settings,
        said: Said,
        places: &[PathBuf],
    ) -> (Option<Self>, Option<String>) {
        if !command.is_empty() {
            return (Some(Plan::Single { command, hook: Hooked::All, role: Role::Game }), None);
        }
        let game_hook = match settings.game_without_sins {
            true => Hooked::Devices(Vec::new()),
            false => said.game_hook,
        };
        // What `[launch]` names is started as it is written, wherever its program may be.
        let written = |command: &str| located(command, places).unwrap_or_else(|| command.into());
        let daemon = match settings.daemon.trim() {
            "" => said.daemon.trim().to_string(),
            daemon => written(daemon),
        };
        let mut missing = None;
        let game = match settings.game.trim() {
            // What plugins add is for the game that was found, and no game by itself.
            "" => match said.game.trim() {
                "" => String::new(),
                named => match located(named, places) {
                    Some(found) => format!("{found} {}", said.game_args.trim()).trim().to_string(),
                    None => {
                        missing = Some(program(named).to_string());
                        String::new()
                    }
                },
            },
            game => written(game),
        };
        let plan = Self::of(daemon, game, game_hook, settings);
        (plan, missing)
    }

    fn of(daemon: String, game: String, game_hook: Hooked, settings: &Settings) -> Option<Self> {
        match (daemon.is_empty(), game.is_empty()) {
            (false, false) => Some(Plan::Pair {
                daemon,
                game,
                game_hook,
                delay: Duration::from_millis(settings.game_delay_ms.into()),
                new_console: settings.game_new_console,
            }),
            (false, true) => {
                Some(Plan::Single { command: daemon, hook: Hooked::All, role: Role::Daemon })
            }
            (true, false) => {
                Some(Plan::Single { command: game, hook: game_hook, role: Role::Game })
            }
            (true, true) => None,
        }
    }
}

pub struct Launch {
    /// Ends every process when the plugin stops, or when sins does in whichever way.
    _job: Option<Job>,
    /// Where it looks for programs, said for as long as the plugin runs.
    _said: State,
}

impl Plugin for Launch {
    const NAME: &'static str = "launch";
    const CATEGORY: sins_plugin::Category = sins_sega::category::GAME;
    const PROVIDES: &'static [&'static str] = &["launch"];
    type Config = Settings;
    type Uses = Sins;

    fn start(ctx: Ctx, settings: Settings, sins: Sins) -> Result<Self> {
        let svc = ctx.provide("launch")?;
        let states = (
            svc.state("launch.process.started", MergeMode::Event)?,
            svc.state("launch.process.exited", MergeMode::Event)?,
        );
        let command = sins.command()?;
        let places = places(&[&command, &settings.game]);
        let lines: Vec<String> = places.iter().map(|dir| dir.to_string_lossy().into()).collect();
        let said_places = svc.state("places", MergeMode::Latest)?;
        said_places.set(lines.join("\n").as_bytes());
        // Not every game has amdaemon, so `launch` does not wait for it.
        let daemon = svc.hook("daemon")?;
        let game = svc.state("game", MergeMode::Highest)?;
        let game_args = svc.state("game_args", MergeMode::Highest)?;
        let game_devices = svc.state("game_devices", MergeMode::Highest)?;
        let made = Made(svc.hook("program")?);
        let look = svc.state("look", MergeMode::Event)?;
        let files = svc.state("files", MergeMode::Highest)?;
        let job = Job::new()?;
        let added = [
            svc.state("daemon_dlls", MergeMode::Highest)?,
            svc.state("game_dlls", MergeMode::Highest)?,
        ];
        let mut processes = Processes {
            job: job.0 as usize,
            hooks: sins.hooks()?,
            dlls: sins.dlls()?,
            roles: [settings.daemon_dlls.clone(), settings.game_dlls.clone()],
            debug: sins.debug()?,
            made,
            files: Files::default(),
        };
        if sins.describing()? {
            return Ok(Self { _job: Some(job), _said: said_places });
        }
        let setting_up = sins.setting_up()?;
        // What the thread below waits for, next to the processes themselves: nothing is asked
        // again and again.
        let (ready, stopping) = (Arc::new(Signal::new()), Arc::new(Signal::new()));
        let told = ready.clone();
        sins.on_hook_ready(move || told.set())?;
        let told = stopping.clone();
        ctx.on_stop(move || told.set());
        // Nothing, until it knows what it starts.
        let known: Arc<Mutex<Option<Vec<String>>>> = Arc::default();
        let (commands, named) = (known.clone(), files.clone());
        look.subscribe(move |_| {
            let Some(commands) = commands.lock().unwrap().clone() else { return };
            for command in &commands {
                made.of(command);
            }
            for file in named_files(&named) {
                made.of_file(&file);
            }
        })?;
        ctx.spawn("processes", move |stop| {
            // The game should find everything in place.
            ctx.wait_for_changes(Duration::from_secs(30));
            if stop.is_set() {
                return;
            }
            // What plugins have added by now.
            for (role, state) in processes.roles.iter_mut().zip(added) {
                state.sources(|s| {
                    role.extend(String::from_utf8_lossy(s.data).lines().map(String::from));
                });
            }
            let said = Said {
                daemon: text(&daemon.run(&[]).1),
                game: game.value(|g| g.map(text).unwrap_or_default()),
                game_args: game_args.value(|g| g.map(text).unwrap_or_default()),
                game_hook: game_devices.value(|ids| match ids {
                    None => Hooked::All,
                    Some(ids) => Hooked::Devices(text(ids).lines().map(String::from).collect()),
                }),
            };
            let (plan, missing) = Plan::new(command, &settings, said, &places);
            let starts = plan.as_ref().map(Plan::commands).unwrap_or_default();
            *known.lock().unwrap() = Some(starts.clone());
            // The game is left alone if the user says so.
            let files = match settings.game_without_sins {
                true => Vec::new(),
                false => named_files(&files),
            };
            if setting_up {
                for command in &starts {
                    made.of(command);
                }
                for file in &files {
                    made.of_file(file);
                }
                return;
            }
            if let Some(game) = &missing {
                dprintf!("Launch: there is no {game} here: the game is not started\n");
            }
            let Some(plan) = plan else {
                if missing.is_none() {
                    dprintf!(
                        "Launch: nothing to start: no plugin of a game names one. 'game' in \
                         [sins.platform] says which plugin of a game to use, and 'game' in \
                         [launch] what to start\n"
                    );
                }
                return;
            };
            processes.files = Files::of(made, &files);
            let code = processes.run(&plan, &stopping, &ready, &states);
            if let Some(code) = code {
                let _ = sins.exit(code);
            }
        })?;
        Ok(Self { _job: Some(job), _said: said_places })
    }

    fn update(&mut self, _: Ctx, _: Settings) -> Result<Update> {
        if self._job.is_some() {
            dprintf!("Launch: new settings apply the next time sins starts\n");
            return Ok(Update::Applied);
        }
        Ok(Update::Restart)
    }
}

/// What a process is to sins.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Role {
    Daemon = 0,
    Game = 1,
}

struct Processes {
    job: usize,
    /// One for each kind of process.
    hooks: Vec<String>,
    /// From the command line, for every process.
    dlls: Vec<String>,
    /// For the processes of each [`Role`].
    roles: [Vec<String>; 2],
    debug: bool,
    made: Made,
    files: Files,
}

/// What is loaded into a process.
#[derive(Default)]
struct Dlls {
    others: Vec<String>,
    /// That of sins.
    hook: Option<String>,
}

impl Processes {
    /// The DLLs for a process of `arch`: those from the command line and those for its role, of
    /// that kind, and the hook of that kind, if it gets one.
    fn dlls(&self, arch: Arch, hook: &Hooked, role: Role) -> std::result::Result<Dlls, String> {
        let mut dlls = Dlls::default();
        if *hook != Hooked::Devices(Vec::new()) || !self.files.lines.is_empty() {
            let found = self.hooks.iter().find(|dll| Arch::of_dll(dll) == Some(arch));
            dlls.hook =
                Some(found.cloned().ok_or_else(|| format!("sins has no hook for {arch} games"))?);
        }
        for dll in self.dlls.iter().chain(&self.roles[role as usize]) {
            match Arch::of_dll(dll) {
                Some(kind) if kind != arch => {
                    dprintf!("Launch: not loading {dll}, which is {kind}, into a {arch} game\n")
                }
                Some(_) => dlls.others.push(dll.clone()),
                // Windows would show the user a message of its own, and wait for an answer.
                None => dprintf!("Launch: going on without {dll}, which is not there or no DLL\n"),
            }
        }
        Ok(dlls)
    }

    fn spawn(&self, command: &str, hook: &Hooked, role: Role, new_console: bool) -> Option<Child> {
        let dlls = |arch| self.dlls(arch, hook, role);
        // The hook learns from its process what it is there for.
        let mut vars: Vec<(String, String)> = Vec::new();
        if new_console {
            vars.push((OWN_CONSOLE.into(), "1".into()));
        }
        if let Hooked::Devices(ids) = hook {
            vars.push((winhook::HOOK_DEVICES.into(), ids.join(",")));
        }
        if !self.files.lines.is_empty() {
            vars.push((winhook::HOOK_FILES.into(), self.files.lines.join("\n")));
        }
        let made = self.made.of(command);
        let job = self.job as HANDLE;
        match Child::spawn(command, made, dlls, job, self.debug, role, new_console, &vars) {
            Ok(child) => Some(child),
            Err(e) => {
                dprintf!("Launch: {e}\n");
                // Shown even without -d: nothing starts, and sins ends.
                if !self.debug {
                    eprintln!("sins: cannot start {command}: {e}");
                }
                None
            }
        }
    }

    /// Runs `plan` until the game ends, and returns its exit code. `None` if the plugin stops first.
    fn run(
        &self,
        plan: &Plan,
        stopping: &Signal,
        ready: &Signal,
        (started, exited): &(State, State),
    ) -> Option<u32> {
        let tell = |state: &State, role: &str, what: &str| {
            if state.has_subscribers() {
                state.set(format!("{role}\t{what}").as_bytes());
            }
        };
        match plan {
            Plan::Single { command, hook, role } => {
                let Some(child) = self.spawn(command, hook, *role, false) else {
                    return Some(1);
                };
                tell(started, "single", &format!("{}\t{command}", child.pid));
                let code = child.wait(stopping)?;
                tell(exited, "single", &code.to_string());
                Some(code)
            }
            Plan::Pair { daemon, game, game_hook, delay, new_console } => {
                ready.reset();
                let Some(mut daemon_process) =
                    self.spawn(daemon, &Hooked::All, Role::Daemon, false)
                else {
                    return Some(1);
                };
                tell(started, "daemon", &format!("{}\t{daemon}", daemon_process.pid));
                // Let the daemon connect and finish starting the hook before the game comes, and
                // then as long as the settings say. Not if it has ended by then.
                let (daemon_ended, stop) = (daemon_process.hproc, stopping.0);
                let mut waited = wait_any(&[stop, daemon_ended, ready.0], Duration::from_secs(10));
                if waited == Some(2) {
                    waited = wait_any(&[stop, daemon_ended], *delay);
                }
                if waited == Some(0) {
                    return None;
                }
                let Some(game_process) = self.spawn(game, game_hook, Role::Game, *new_console)
                else {
                    daemon_process.terminate();
                    return Some(1);
                };
                tell(started, "game", &format!("{}\t{game}", game_process.pid));
                let code = game_process.wait(stopping)?;
                tell(exited, "game", &code.to_string());
                daemon_process.terminate();
                tell(exited, "daemon", "0");
                Some(code)
            }
        }
    }
}

fn text(data: &[u8]) -> String {
    String::from_utf8_lossy(data).into_owned()
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn err<T>(what: String) -> Result<T> {
    Err(std::io::Error::other(what).into())
}

/// Job object that terminates all processes in it once it is closed, also if sins crashes.
struct Job(HANDLE);

// A handle may be used by any thread.
unsafe impl Send for Job {}

impl Job {
    fn new() -> Result<Self> {
        unsafe {
            let handle = CreateJobObjectW(ptr::null(), ptr::null());
            if handle.is_null() {
                return err(format!("CreateJobObjectW failed: {}", GetLastError()));
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if ok == 0 {
                let error = GetLastError();
                CloseHandle(handle);
                return err(format!("SetInformationJobObject failed: {error}"));
            }
            Ok(Self(handle))
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// Prints what the process says through `OutputDebugString`.
unsafe fn run_debug_loop(hproc: HANDLE) {
    DebugSetProcessKillOnExit(0);
    let mut evt: DEBUG_EVENT = std::mem::zeroed();

    loop {
        if WaitForDebugEvent(&mut evt, INFINITE) == 0 {
            break;
        }
        let mut status = DBG_CONTINUE;

        match evt.dwDebugEventCode {
            OUTPUT_DEBUG_STRING_EVENT => {
                let info = evt.u.DebugString;
                let len = info.nDebugStringLength as usize;
                if len > 0 && !info.lpDebugStringData.is_null() {
                    if info.fUnicode != 0 {
                        let mut buf = vec![0u16; len];
                        let mut read = 0usize;
                        if ReadProcessMemory(
                            hproc,
                            info.lpDebugStringData as *const c_void,
                            buf.as_mut_ptr() as *mut c_void,
                            len * 2,
                            &mut read,
                        ) != 0
                        {
                            let n = (read / 2).min(len);
                            let s = String::from_utf16_lossy(&buf[..n]);
                            winhook::log::log_str(s.trim_end_matches('\0'));
                        }
                    } else {
                        let mut buf = vec![0u8; len];
                        let mut read = 0usize;
                        if ReadProcessMemory(
                            hproc,
                            info.lpDebugStringData as *const c_void,
                            buf.as_mut_ptr() as *mut c_void,
                            len,
                            &mut read,
                        ) != 0
                        {
                            let s = String::from_utf8_lossy(&buf[..read]);
                            winhook::log::log_str(s.trim_end_matches('\0'));
                        }
                    }
                }
            }
            EXCEPTION_DEBUG_EVENT => {
                let code = evt.u.Exception.ExceptionRecord.ExceptionCode;
                // Breakpoint / single-step initial loader breakpoint gets handled;
                // forward other exceptions to target's own SEH handlers.
                if code != 0x80000003u32 as i32 && code != 0x4000001fu32 as i32 {
                    status = DBG_EXCEPTION_NOT_HANDLED;
                }
            }
            EXIT_PROCESS_DEBUG_EVENT => {
                ContinueDebugEvent(evt.dwProcessId, evt.dwThreadId, status);
                break;
            }
            _ => {}
        }

        ContinueDebugEvent(evt.dwProcessId, evt.dwThreadId, status);
    }
}

struct Child {
    /// The ID of the process, for whoever wants to find it or its windows.
    pid: u32,
    hproc: HANDLE,
    hthread: HANDLE,
    debug_thread: Option<JoinHandle<()>>,
}

impl Child {
    /// `made` runs in place of the file of the program, if it is there.
    ///
    /// The daemon takes the DLLs that Windows has from Windows. Loaders of mods for the game are
    /// DLLs by the name of one of those in the folder of the game, which is that of the daemon,
    /// too: in there, they have nothing to do, and that of BepInEx 5.4.22 ends it.
    #[allow(clippy::too_many_arguments)]
    fn spawn(
        cmdline: &str,
        made: Option<Vec<u8>>,
        dlls: impl FnOnce(Arch) -> std::result::Result<Dlls, String>,
        job: HANDLE,
        debug_mode: bool,
        role: Role,
        new_console: bool,
        vars: &[(String, String)],
    ) -> std::result::Result<Self, String> {
        let mut cmdline_w = to_wide(cmdline);
        unsafe {
            let mut si: STARTUPINFOEXW = std::mem::zeroed();
            si.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
            let mut size = 0;
            InitializeProcThreadAttributeList(ptr::null_mut(), 1, 0, &mut size);
            let mut attributes = vec![0usize; size.div_ceil(std::mem::size_of::<usize>())];
            si.lpAttributeList = attributes.as_mut_ptr().cast();
            if InitializeProcThreadAttributeList(si.lpAttributeList, 1, 0, &mut size) == 0 {
                return Err(format!("what it starts with cannot be listed: {}", GetLastError()));
            }
            // A Windows that does not know this starts the process all the same.
            let windows_first: u64 = PREFER_SYSTEM32;
            if role == Role::Daemon {
                UpdateProcThreadAttribute(
                    si.lpAttributeList,
                    0,
                    PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY as usize,
                    (&raw const windows_first).cast(),
                    std::mem::size_of_val(&windows_first),
                    ptr::null_mut(),
                    ptr::null(),
                );
            }
            let mut pi: PROCESS_INFORMATION = std::mem::zeroed();

            // Always create suspended so job assignment and DLL injection finish before OEP runs.
            // Windows only gives programs of the console a console of their own, so the hook makes
            // one for others, which most games are.
            let environment = (!vars.is_empty()).then(|| {
                let mut block: Vec<u16> = Vec::new();
                let more = vars.iter().map(|(key, value)| (key.into(), value.into()));
                for (key, value) in std::env::vars_os().chain(more) {
                    let entry = format!("{}={}", key.to_string_lossy(), value.to_string_lossy());
                    block.extend(entry.encode_utf16().chain([0]));
                }
                block.push(0);
                block
            });
            let flags = CREATE_SUSPENDED
                | EXTENDED_STARTUPINFO_PRESENT
                | if new_console { CREATE_NEW_CONSOLE } else { 0 }
                | if environment.is_some() { CREATE_UNICODE_ENVIRONMENT } else { 0 };
            let ok = CreateProcessW(
                ptr::null(),
                cmdline_w.as_mut_ptr(),
                ptr::null(),
                ptr::null(),
                if new_console { 0 } else { 1 },
                flags,
                environment.as_ref().map_or(ptr::null(), |block| block.as_ptr().cast()),
                ptr::null(),
                (&raw const si).cast(),
                &mut pi,
            );
            DeleteProcThreadAttributeList(si.lpAttributeList);
            if ok == 0 {
                return Err(format!("CreateProcessW failed (err={}): {}", GetLastError(), cmdline));
            }

            let cleanup = |err: String| -> std::result::Result<Self, String> {
                TerminateProcess(pi.hProcess, 1);
                CloseHandle(pi.hThread);
                CloseHandle(pi.hProcess);
                Err(err)
            };

            if AssignProcessToJobObject(job, pi.hProcess) == 0 {
                return cleanup(format!("AssignProcessToJobObject failed: {}", GetLastError()));
            }

            // What plugins have made of the program is there from its first instruction.
            if let Some(file) = made {
                if let Err(e) = fill_image(pi.hProcess, pi.hThread, &file) {
                    return cleanup(format!("cannot start {cmdline}: {e}"));
                }
            }

            let arch = Arch::of_process(pi.hProcess);
            let dlls = match dlls(arch) {
                Ok(dlls) => dlls,
                Err(e) => return cleanup(e),
            };
            if arch != Arch::NATIVE && (dlls.hook.is_some() || !dlls.others.is_empty()) {
                if let Err(e) = run_to_entry(pi.hProcess, pi.hThread) {
                    return cleanup(format!("cannot start {cmdline}: {e}"));
                }
            }
            for dll in &dlls.others {
                match inject_dll(pi.hProcess, arch, dll) {
                    Ok(()) => dprintf!("Launch: {dll} is in the {role:?}\n"),
                    Err(e) => dprintf!("Launch: going on without {dll}: {e}\n"),
                }
            }
            // Of those that hook the entry point of the program, the last one comes first there:
            // the others find the functions of Windows as sins has them.
            if let Some(hook) = &dlls.hook {
                if let Err(e) = inject_dll(pi.hProcess, arch, hook) {
                    return cleanup(e);
                }
            }

            let debug_thread = if debug_mode {
                let mut dup: HANDLE = ptr::null_mut();
                let me = GetCurrentProcess();
                if DuplicateHandle(me, pi.hProcess, me, &mut dup, 0, 0, DUPLICATE_SAME_ACCESS) != 0
                {
                    let pid = pi.dwProcessId;
                    let dup_raw = dup as usize;
                    let (ready_tx, ready_rx) = mpsc::channel();
                    let handle = std::thread::spawn(move || {
                        let hproc = dup_raw as HANDLE;
                        let attached = DebugActiveProcess(pid) != 0;
                        let _ = ready_tx.send(());
                        if attached {
                            run_debug_loop(hproc);
                        }
                        CloseHandle(hproc);
                    });
                    let _ = ready_rx.recv();
                    Some(handle)
                } else {
                    None
                }
            } else {
                None
            };

            ResumeThread(pi.hThread);
            Ok(Self { pid: pi.dwProcessId, hproc: pi.hProcess, hthread: pi.hThread, debug_thread })
        }
    }

    /// The exit code, or `None` if the plugin has to stop first.
    fn wait(mut self, stopping: &Signal) -> Option<u32> {
        if wait_any(&[stopping.0, self.hproc], Duration::MAX) != Some(1) {
            return None;
        }
        if let Some(t) = self.debug_thread.take() {
            let _ = t.join();
        }
        let mut exit_code: u32 = 0;
        unsafe { GetExitCodeProcess(self.hproc, &mut exit_code) };
        Some(exit_code)
    }

    fn terminate(&mut self) {
        unsafe {
            TerminateProcess(self.hproc, 0);
            WaitForSingleObject(self.hproc, 5000);
        }
        if let Some(t) = self.debug_thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.hthread);
            CloseHandle(self.hproc);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_looked_for_where_the_game_is_named_or_else_around_sins() {
        let around: Vec<PathBuf> = [".", "bin", "Package"].map(PathBuf::from).into();
        assert_eq!(places(&["", ""]), around);
        assert_eq!(places(&["", "Sinmai.exe -x"]), around);
        assert_eq!(places(&["", r"D:\Games\X\Sinmai.exe -x"]), [PathBuf::from(r"D:\Games\X")]);
        assert_eq!(
            places(&["", r#""D:\My Games\X\Sinmai.exe" -x"#]),
            [PathBuf::from(r"D:\My Games\X")]
        );
        // What sins was started with comes first.
        assert_eq!(places(&[r"E:\a\game.exe", r"D:\b\game.exe"]), [PathBuf::from(r"E:\a")]);
    }

    #[test]
    fn a_program_named_without_a_folder_is_started_from_where_it_is() {
        let root = std::env::temp_dir().join(format!("sins launch {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("Package")).unwrap();
        std::fs::write(root.join("Package").join("Game.exe"), b"").unwrap();
        let places = [root.join("bin"), root.join("Package")];
        let path = root.join("Package").join("game.exe").to_string_lossy().into_owned();
        assert_eq!(located("game.exe -a 1", &places), Some(format!("\"{path}\" -a 1")));
        assert_eq!(located("\"game.exe\" -a 1", &places), Some(format!("\"{path}\" -a 1")));
        assert_eq!(located("other.exe", &places), None);
        // One that says where it is, is taken at its word.
        assert_eq!(located(r"x\other.exe -a", &places), Some(r"x\other.exe -a".to_string()));
        // In the folder of sins, too, it is started by where it is.
        let here = [PathBuf::from("."), PathBuf::from("bin")];
        std::fs::write("sins-launch-test.exe", b"").unwrap();
        let found = located("sins-launch-test.exe -x", &here);
        std::fs::remove_file("sins-launch-test.exe").unwrap();
        assert_eq!(found.as_deref(), Some(r".\sins-launch-test.exe -x"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_game_that_is_not_here_is_not_started_and_the_daemon_runs_alone() {
        let settings = |game: &str| Settings {
            daemon: String::new(),
            game: game.into(),
            game_delay_ms: 0,
            game_new_console: false,
            game_without_sins: false,
            game_dlls: Vec::new(),
            daemon_dlls: Vec::new(),
        };
        let said = |game: &str| Said {
            daemon: "amdaemon.exe -f".into(),
            game: game.into(),
            game_args: "-x".into(),
            game_hook: Hooked::All,
        };
        let nowhere = [PathBuf::from("sins-no-such-folder")];
        let nothing = settings("");
        let (plan, missing) = Plan::new(String::new(), &nothing, said("NoGame.exe"), &nowhere);
        assert_eq!(missing.as_deref(), Some("NoGame.exe"));
        assert_eq!(plan.unwrap().commands(), ["amdaemon.exe -f"]);
        // Without anybody naming a game, that is all there is to start as well.
        let (plan, missing) = Plan::new(String::new(), &nothing, said(""), &nowhere);
        assert_eq!(
            (plan.unwrap().commands(), missing),
            (vec!["amdaemon.exe -f".to_string()], None)
        );
        // What `[launch]` names is started as written.
        let written = settings("NoGame.exe -y");
        let (plan, missing) = Plan::new(String::new(), &written, said("Other.exe"), &nowhere);
        assert_eq!(missing, None);
        assert_eq!(plan.unwrap().commands(), ["amdaemon.exe -f", "NoGame.exe -y"]);
    }
}
