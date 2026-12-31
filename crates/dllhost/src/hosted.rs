//! A DLL in a process of its own, see [`crate::host`].

use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
    WAIT_OBJECT_0,
};
use windows_sys::Win32::Storage::FileSystem::{CreateFileW, OPEN_EXISTING};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::Pipes::{SetNamedPipeHandleState, PIPE_READMODE_MESSAGE};
use windows_sys::Win32::System::Threading::{
    CreateProcessW, DeleteProcThreadAttributeList, GetCurrentThread, GetThreadPriority,
    InitializeProcThreadAttributeList, ResumeThread, TerminateProcess, UpdateProcThreadAttribute,
    WaitForSingleObject, CREATE_NO_WINDOW, CREATE_SUSPENDED, EXTENDED_STARTUPINFO_PRESENT,
    PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, STARTF_USESTDHANDLES, STARTUPINFOEXW,
    THREAD_PRIORITY_HIGHEST,
};

use crate::{output, pipe, wire, Arg, Dll, Handler, Printed};

/// Whether the calling thread runs raised, which the host then does for the call, see
/// [`wire::Call::raised`].
fn runs_raised() -> bool {
    /// What `GetThreadPriority` returns on failure.
    const ERROR_RETURN: i32 = i32::MAX;
    let priority = unsafe { GetThreadPriority(GetCurrentThread()) };
    priority != ERROR_RETURN && priority >= THREAD_PRIORITY_HIGHEST
}

/// How long the host may take to load the DLL.
const START_TIMEOUT: Duration = Duration::from_secs(15);

pub struct Hosted {
    /// One call at a time.
    calls: Mutex<usize>,
    exports: Vec<String>,
    handler: Arc<Mutex<Option<Handler>>>,
}

fn last_error(what: &str) -> String {
    format!(
        "{what} failed: {}",
        std::io::Error::from_raw_os_error(unsafe { GetLastError() } as i32)
    )
}

/// The host and everything it does end with sins, however sins ends.
fn job() -> Result<HANDLE, String> {
    unsafe {
        let job = CreateJobObjectW(ptr::null(), ptr::null());
        if job.is_null() {
            return Err(last_error("CreateJobObjectW"));
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = std::mem::size_of_val(&info) as u32;
        let info = (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast();
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, info, size);
        Ok(job)
    }
}

/// Starts the host, which is suspended until it belongs to `job`, and prints to `out`.
fn spawn(
    base: &str,
    path: &Path,
    hook: &Path,
    job: HANDLE,
    out: &OwnedHandle,
) -> Result<HANDLE, String> {
    let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let rundll32 = format!(r"{system}\SysWOW64\rundll32.exe");
    let command = format!(r#""{rundll32}" "{}",DllHost {base} {}"#, hook.display(), path.display());
    let mut command: Vec<u16> = std::ffi::OsStr::new(&command).encode_wide().chain([0]).collect();
    unsafe {
        // It inherits what it prints to, and no other handle that somebody in sins may have open.
        let handles = [out.as_raw_handle()];
        let mut size = 0;
        InitializeProcThreadAttributeList(ptr::null_mut(), 1, 0, &mut size);
        let mut attributes = vec![0usize; size.div_ceil(size_of::<usize>())];
        let attributes = attributes.as_mut_ptr().cast();
        let listed = InitializeProcThreadAttributeList(attributes, 1, 0, &mut size) != 0
            && UpdateProcThreadAttribute(
                attributes,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                handles.as_ptr().cast(),
                size_of_val(&handles),
                ptr::null_mut(),
                ptr::null(),
            ) != 0;
        if !listed {
            return Err(last_error("listing what the host inherits"));
        }
        let mut si: STARTUPINFOEXW = std::mem::zeroed();
        si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        si.StartupInfo.hStdOutput = handles[0];
        si.StartupInfo.hStdError = handles[0];
        si.lpAttributeList = attributes;
        let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
        let flags = CREATE_NO_WINDOW | CREATE_SUSPENDED | EXTENDED_STARTUPINFO_PRESENT;
        let ok = CreateProcessW(
            ptr::null(),
            command.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            1,
            flags,
            ptr::null(),
            ptr::null(),
            (&raw const si).cast(),
            &mut pi,
        );
        DeleteProcThreadAttributeList(attributes);
        if ok == 0 {
            return Err(last_error("starting rundll32"));
        }
        AssignProcessToJobObject(job, pi.hProcess);
        ResumeThread(pi.hThread);
        CloseHandle(pi.hThread);
        Ok(pi.hProcess)
    }
}

/// Connects to a pipe of the host, once it is there.
fn connect(base: &str, which: &str, access: u32, process: HANDLE) -> Result<HANDLE, String> {
    let name = pipe::name(base, which);
    let deadline = Instant::now() + START_TIMEOUT;
    loop {
        let pipe = unsafe {
            CreateFileW(name.as_ptr(), access, 0, ptr::null(), OPEN_EXISTING, 0, ptr::null_mut())
        };
        if pipe != INVALID_HANDLE_VALUE {
            let mode = PIPE_READMODE_MESSAGE;
            unsafe { SetNamedPipeHandleState(pipe, &mode, ptr::null(), ptr::null()) };
            return Ok(pipe);
        }
        if unsafe { WaitForSingleObject(process, 0) } == WAIT_OBJECT_0 {
            return Err("the host has ended".into());
        }
        if Instant::now() > deadline {
            return Err("the host did not answer".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

impl Hosted {
    /// `hook` is the hook of sins of the kind of the DLL, `printed` gets what the DLL prints.
    pub fn start(
        path: &Path,
        exports: Vec<String>,
        hook: &Path,
        printed: Printed,
    ) -> Result<Self, String> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let base =
            format!("sins-dllhost-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        // Kept open for as long as sins runs.
        let job = job()?;
        let output::Pipe { read, write } = output::pipe().map_err(|e| e.to_string())?;
        let process = spawn(&base, path, hook, job, &write)?;
        // Only the host has it from here on: the reading ends with it.
        drop(write);
        // From the start: what a DLL prints as it is loaded may say why it is not.
        std::thread::Builder::new()
            .name("dllhost output".into())
            .spawn(move || output::read(read, printed))
            .map_err(|e| e.to_string())?;
        let calls = connect(&base, "calls", GENERIC_READ | GENERIC_WRITE, process)?;
        // The host says that it has loaded the DLL, which runs what the DLL does when it is
        // loaded: one that does not come back from that is ended, which ends the read.
        let loaded = (Mutex::new(false), Condvar::new());
        let (host, ended) = (process as usize, AtomicBool::new(false));
        let hello = std::thread::scope(|scope| {
            scope.spawn(|| {
                let (is, told) = &loaded;
                let waiting = is.lock().unwrap();
                let (is, _) = told.wait_timeout_while(waiting, START_TIMEOUT, |is| !*is).unwrap();
                if !*is {
                    ended.store(true, Ordering::Release);
                    unsafe { TerminateProcess(host as HANDLE, 1) };
                }
            });
            let hello = pipe::read(calls);
            *loaded.0.lock().unwrap() = true;
            loaded.1.notify_all();
            hello
        });
        match hello.as_deref() {
            Some([1]) => {}
            Some([0, why @ ..]) => return Err(String::from_utf8_lossy(why).into_owned()),
            _ if ended.load(Ordering::Acquire) => {
                return Err("the DLL did not load in time".into());
            }
            _ => return Err("the host has ended".into()),
        }
        let events = connect(&base, "events", GENERIC_READ, process)? as usize;
        unsafe { CloseHandle(process) };

        let handler: Arc<Mutex<Option<Handler>>> = Arc::default();
        let deliver = handler.clone();
        std::thread::Builder::new()
            .name("dllhost events".into())
            .spawn(move || {
                while let Some(data) = pipe::read(events as HANDLE) {
                    let handler = deliver.lock().unwrap().clone();
                    if let Some(handler) = handler {
                        handler(&data);
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self { calls: Mutex::new(calls as usize), exports, handler })
    }
}

impl Dll for Hosted {
    fn has(&self, name: &str) -> bool {
        self.exports.iter().any(|export| export == name)
    }

    fn call(&self, name: &str, args: &mut [Arg<'_>]) -> Option<u32> {
        if !self.has(name) {
            return None;
        }
        let calls = self.calls.lock().unwrap();
        if !pipe::write(*calls as HANDLE, &wire::call(runs_raised(), name, args)) {
            return None;
        }
        wire::read_answer(&pipe::read(*calls as HANDLE)?, args)
    }

    fn on_callback(&self, handler: Handler) {
        *self.handler.lock().unwrap() = Some(handler);
    }
}
