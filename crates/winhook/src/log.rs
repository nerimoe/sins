//! What sins says, from sins.exe and from the hook in each game process: on the console, which the
//! processes that sins starts share, and in files, `SINS_LOG_FILES`, which sins.exe makes and the
//! others add to. Lines in the files say when and which process. There are two with the same in them:
//! one that is made anew each time, and one that is named after when it was begun, and stays.
//!
//! sins.exe writes on a thread of its own (see [`write_in_background`]): a console that is slow,
//! or a file that is busy, must not hold up devices, as games give up on those that do not answer.
//!
//! - `SINS_LOG_STDERR=0`: not on the console.
//! - `SINS_LOG_COMMANDS=1`: also every command the game sends to a device.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

/// The variable that names the files, for processes that sins starts, with [`BETWEEN`] them.
const FILES_VAR: &str = "SINS_LOG_FILES";
/// No path has it.
const BETWEEN: char = '|';

static LOG_STDERR: AtomicBool = AtomicBool::new(true);
static LOG_COMMANDS: AtomicBool = AtomicBool::new(false);
static FILES: Mutex<Vec<File>> = Mutex::new(Vec::new());
/// Whether the next text starts a line, which then gets a time and the process in the file.
static LINE_START: AtomicBool = AtomicBool::new(true);
/// Where text goes when it is written in the background.
static WRITER: OnceLock<SyncSender<Queued>> = OnceLock::new();
/// Text that did not fit into the queue, as the writer did not keep up.
static DROPPED: AtomicUsize = AtomicUsize::new(0);
/// How much text may wait for the writer.
const QUEUE: usize = 16 * 1024;

enum Queued {
    Text { console: Option<String>, file: String },
    Flush(SyncSender<()>),
}

/// From now on, writes text on a thread of its own, so that whoever logs never waits for the
/// console or the file. What does not fit into the queue is dropped, and said so.
pub fn write_in_background() {
    let (tx, rx) = mpsc::sync_channel::<Queued>(QUEUE);
    if WRITER.set(tx).is_err() {
        return;
    }
    std::thread::spawn(move || {
        for write in rx {
            match write {
                Queued::Text { console, file } => {
                    let dropped = DROPPED.swap(0, Ordering::Relaxed);
                    let note = (dropped > 0).then(|| format!("[log] {dropped} messages dropped\n"));
                    if let Some(note) = &note {
                        put(Some(note), note);
                    }
                    put(console.as_deref(), &file);
                }
                Queued::Flush(done) => _ = done.send(()),
            }
        }
    });
}

/// Waits a moment for what is queued to be written, before the process ends.
pub fn flush() {
    let Some(writer) = WRITER.get() else { return };
    let (tx, rx) = mpsc::sync_channel(1);
    if writer.send(Queued::Flush(tx)).is_ok() {
        let _ = rx.recv_timeout(Duration::from_secs(1));
    }
}

fn put(console: Option<&str>, file: &str) {
    if let Some(text) = console {
        eprint!("{text}");
    }
    for f in FILES.lock().unwrap().iter_mut() {
        // One write, so that lines of processes do not mix.
        let _ = f.write_all(file.as_bytes());
    }
}

fn flag(var: &str) -> Option<bool> {
    std::env::var(var).ok().map(|v| v != "0")
}

/// Reads the variables, and opens the files to add to, if there are any.
pub fn init_logging() {
    if let Some(on) = flag("SINS_LOG_STDERR") {
        LOG_STDERR.store(on, Ordering::Relaxed);
    }
    if let Some(on) = flag("SINS_LOG_COMMANDS") {
        LOG_COMMANDS.store(on, Ordering::Relaxed);
    }
    if let Ok(paths) = std::env::var(FILES_VAR) {
        let open = |path| std::fs::OpenOptions::new().append(true).create(true).open(path).ok();
        *FILES.lock().unwrap() = paths.split(BETWEEN).filter_map(open).collect();
    }
}

/// For sins.exe: makes `path` anew, and a file in the folder `kept`, where those of the last times
/// are, and has the processes it starts add to both. Where one of them cannot be, the other is there
/// alone, and says why.
pub fn start_files(path: &Path, kept: &Path) {
    let made = [(path, File::create(path).map(|_| path.to_path_buf())), (kept, begin(kept))];
    // Whichever folder a process works in.
    let files = made.iter().filter_map(|(_, file)| std::path::absolute(file.as_ref().ok()?).ok());
    let files: Vec<String> = files.map(|file| file.to_string_lossy().into_owned()).collect();
    std::env::set_var(FILES_VAR, files.join(&BETWEEN.to_string()));
    init_logging();
    for (place, file) in &made {
        if let Err(e) = file {
            log_str(&format!("[log] nothing of this is in {}: {e}\n", place.display()));
        }
    }
}

/// How many logs are kept, and how many bytes of them: the oldest go first.
const KEPT: (usize, u64) = (100, 1 << 30);

/// Makes a log in `folder` that is named after now, and room for it.
fn begin(folder: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    let t = local_time();
    let now = format!(
        "{:04}-{:02}-{:02}_{:02}-{:02}-{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    );
    // Several may begin in the same second.
    let mut n = 1;
    loop {
        let more = if n > 1 { format!("_{n}") } else { String::new() };
        let file = folder.join(format!("{now}{more}.log"));
        match File::create_new(&file) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 99 => n += 1,
            made => {
                made?;
                make_room(folder, KEPT);
                return Ok(file);
            }
        }
    }
}

/// Whether `name` is one that [`begin`] gives: whatever else is in the folder is the user's.
fn is_kept(name: &str) -> bool {
    let digits = name.bytes().map(|b| if b.is_ascii_digit() { b'0' } else { b });
    let shape: Vec<u8> = digits.collect();
    let begun = b"0000-00-00_00-00-00";
    shape.strip_prefix(begun).is_some_and(|rest| matches!(rest, b".log" | b"_0.log" | b"_00.log"))
}

/// Removes the oldest logs in `folder` beyond `files` and `bytes`. The newest stays, however large.
fn make_room(folder: &Path, (files, bytes): (usize, u64)) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    let mut logs: Vec<(PathBuf, u64)> = entries
        .flatten()
        .filter(|entry| is_kept(&entry.file_name().to_string_lossy()))
        .map(|entry| (entry.path(), entry.metadata().map_or(0, |m| m.len())))
        .collect();
    logs.sort_by(|a, b| b.0.cmp(&a.0));
    let mut total = 0;
    for (n, (path, size)) in logs.iter().enumerate() {
        total += size;
        if n > 0 && (n >= files || total > bytes) {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Set by sins for a process that is to have a console of its own.
pub const OWN_CONSOLE: &str = "SINS_OWN_CONSOLE";

/// For a process that is to have a console of its own: Windows gives one only to programs of the
/// console, and does not connect the output of others to it, so this does both, before the program
/// sets up its own output. What it and sins write is seen there then.
pub fn use_own_console() {
    use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::Console::{
        AllocConsole, GetConsoleWindow, GetStdHandle, SetStdHandle, STD_ERROR_HANDLE,
        STD_OUTPUT_HANDLE,
    };
    let wanted = std::env::var_os(OWN_CONSOLE).is_some_and(|v| v == "1");
    unsafe {
        if wanted && GetConsoleWindow().is_null() {
            AllocConsole();
        }
        let connected = |which| {
            let handle = GetStdHandle(which);
            !handle.is_null() && handle != INVALID_HANDLE_VALUE
        };
        if GetConsoleWindow().is_null() || connected(STD_ERROR_HANDLE) {
            return;
        }
        let name: Vec<u16> = "CONOUT$".encode_utf16().chain([0]).collect();
        let access = GENERIC_READ | GENERIC_WRITE;
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        let console = CreateFileW(
            name.as_ptr(),
            access,
            share,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        );
        if console == INVALID_HANDLE_VALUE {
            return;
        }
        SetStdHandle(STD_ERROR_HANDLE, console);
        if !connected(STD_OUTPUT_HANDLE) {
            SetStdHandle(STD_OUTPUT_HANDLE, console);
        }
    }
}

pub fn enable_stderr() {
    LOG_STDERR.store(true, Ordering::Relaxed);
}

pub fn disable_stderr() {
    LOG_STDERR.store(false, Ordering::Relaxed);
}

/// Whether to log every command the game sends to a device.
pub fn log_commands() -> bool {
    LOG_COMMANDS.load(Ordering::Relaxed)
}

fn local_time() -> SYSTEMTIME {
    unsafe {
        let mut now = std::mem::zeroed();
        GetLocalTime(&mut now);
        now
    }
}

/// Today, such as `2027-01-02`. Lines say only the time.
pub fn today() -> String {
    let now = local_time();
    format!("{:04}-{:02}-{:02}", now.wYear, now.wMonth, now.wDay)
}

/// `[12:34:56.789 amdaemon] `
fn line_prefix() -> String {
    let now = local_time();
    let exe = std::env::current_exe().ok();
    let name = exe.as_deref().and_then(Path::file_stem).unwrap_or_default().to_string_lossy();
    format!(
        "[{:02}:{:02}:{:02}.{:03} {name}] ",
        now.wHour, now.wMinute, now.wSecond, now.wMilliseconds
    )
}

pub fn log_str(msg: &str) {
    let mut text = String::with_capacity(msg.len() + 32);
    for line in msg.split_inclusive('\n') {
        if LINE_START.load(Ordering::Relaxed) {
            text.push_str(&line_prefix());
        }
        text.push_str(line);
        LINE_START.store(line.ends_with('\n'), Ordering::Relaxed);
    }
    let console = LOG_STDERR.load(Ordering::Relaxed).then(|| msg.to_string());
    match WRITER.get() {
        Some(writer) => match writer.try_send(Queued::Text { console, file: text }) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => _ = DROPPED.fetch_add(1, Ordering::Relaxed),
            Err(TrySendError::Disconnected(_)) => {}
        },
        None => put(console.as_deref(), &text),
    }
}

#[macro_export]
macro_rules! dprintf {
    ($($arg:tt)*) => {{
        let s = format!($($arg)*);
        $crate::log::log_str(&s);
    }};
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sins_log_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn names(folder: &Path) -> Vec<String> {
        let entries = std::fs::read_dir(folder).unwrap().flatten();
        let mut names: Vec<_> =
            entries.map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    #[test]
    fn each_log_has_a_file_of_its_own() {
        let dir = folder("kept");
        let kept = dir.join("sins").join("logs");
        // In the same second, as they most likely are.
        let files: Vec<_> = (0..3).map(|_| begin(&kept).unwrap()).collect();
        let names = names(&kept);
        assert_eq!(names.len(), files.len());
        assert!(names.iter().all(|name| is_kept(name)), "{names:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_oldest_logs_make_room_and_nothing_else_does() {
        let dir = folder("room");
        let logs =
            ["2026-12-30_14-02-00.log", "2026-12-31_09-00-00.log", "2027-01-01_09-00-00.log"];
        let others = ["2026-12-01 mine.log", "notes.txt", "2026-12-30_14-02-00.log.bak"];
        for name in logs.iter().chain(&others) {
            std::fs::write(dir.join(name), [0; 10]).unwrap();
        }
        let left = |files, bytes| {
            make_room(&dir, (files, bytes));
            names(&dir)
                .into_iter()
                .filter(|name| !others.contains(&name.as_str()))
                .collect::<Vec<_>>()
        };
        assert_eq!(left(3, 30), logs);
        assert_eq!(left(2, 30), logs[1..]);
        // The newest is the one that is being written.
        assert_eq!(left(2, 5), logs[2..]);
        assert_eq!(names(&dir).len(), 1 + others.len());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
