//! What a DLL in a host prints: `printf` and the like, and `OutputDebugString`. Both go to the
//! standard output of the host, which is a pipe to sins.

#[cfg(target_pointer_width = "64")]
pub use reading::{pipe, read, Pipe};

use std::ffi::c_void;
use std::ptr;

use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::Storage::FileSystem::WriteFile;
use windows_sys::Win32::System::Console::{GetStdHandle, STD_OUTPUT_HANDLE};
use windows_sys::Win32::System::Diagnostics::Debug::{
    AddVectoredExceptionHandler, EXCEPTION_POINTERS,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};

/// What `OutputDebugStringA` and `OutputDebugStringW` raise, with the length of the text and where
/// it is. Whoever takes the exception has taken the text.
const PRINTED: i32 = 0x4001_0006;
const PRINTED_WIDE: i32 = 0x4001_000A;
const CONTINUE_EXECUTION: i32 = -1;
const CONTINUE_SEARCH: i32 = 0;

/// Has what is printed with `OutputDebugString` in this process go to its standard output.
pub fn take_debug_strings() {
    unsafe { AddVectoredExceptionHandler(1, Some(debug_string)) };
}

unsafe extern "system" fn debug_string(info: *mut EXCEPTION_POINTERS) -> i32 {
    let record = &*(*info).ExceptionRecord;
    let (len, at) = (record.ExceptionInformation[0], record.ExceptionInformation[1]);
    let mut text = match record.ExceptionCode {
        PRINTED if at != 0 => std::slice::from_raw_parts(at as *const u8, len).to_vec(),
        PRINTED_WIDE if at != 0 => {
            String::from_utf16_lossy(std::slice::from_raw_parts(at as *const u16, len)).into_bytes()
        }
        _ => return CONTINUE_SEARCH,
    };
    // The length counts the zero at the end.
    while text.last() == Some(&0) {
        text.pop();
    }
    if text.last() != Some(&b'\n') {
        text.push(b'\n');
    }
    let mut written = 0;
    let out = GetStdHandle(STD_OUTPUT_HANDLE);
    WriteFile(out, text.as_ptr(), text.len() as u32, &mut written, ptr::null_mut());
    CONTINUE_EXECUTION
}

/// The C runtimes that a DLL may print with, as far as they are DLLs themselves.
const RUNTIMES: [&str; 6] =
    ["msvcrt.dll", "msvcr90.dll", "msvcr100.dll", "msvcr110.dll", "msvcr120.dll", "ucrtbase.dll"];
/// `_IONBF`
const UNBUFFERED: i32 = 4;
/// Of a `FILE` of the runtimes before `ucrtbase`, which have them in one array.
const FILE_SIZE: usize = if cfg!(target_pointer_width = "64") { 48 } else { 32 };

/// Has the C runtimes that are loaded print at once: to a pipe they would keep what there is until
/// it is some thousand bytes.
pub fn print_at_once() {
    type Iob = unsafe extern "C" fn() -> *mut u8;
    type Stream = unsafe extern "C" fn(u32) -> *mut u8;
    type SetVBuf = unsafe extern "C" fn(*mut u8, *mut u8, i32, usize) -> i32;
    let function = |module: HMODULE, name: &std::ffi::CStr| unsafe {
        GetProcAddress(module, name.as_ptr().cast()).map(|f| f as *const c_void)
    };
    for name in RUNTIMES {
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let module = unsafe { GetModuleHandleW(wide.as_ptr()) };
        if module.is_null() {
            continue;
        }
        let Some(set) = function(module, c"setvbuf") else { continue };
        for stream in [1u32, 2] {
            unsafe {
                let file = if let Some(of) = function(module, c"__acrt_iob_func") {
                    std::mem::transmute::<*const c_void, Stream>(of)(stream)
                } else if let Some(all) = function(module, c"__iob_func") {
                    std::mem::transmute::<*const c_void, Iob>(all)()
                        .add(FILE_SIZE * stream as usize)
                } else {
                    continue;
                };
                std::mem::transmute::<*const c_void, SetVBuf>(set)(
                    file,
                    ptr::null_mut(),
                    UNBUFFERED,
                    0,
                );
            }
        }
    }
}

#[cfg(target_pointer_width = "64")]
mod reading {
    use std::io::{BufRead, BufReader};
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::ptr;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{SetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT};
    use windows_sys::Win32::Globalization::{MultiByteToWideChar, CP_ACP};
    use windows_sys::Win32::System::Pipes::CreatePipe;

    use crate::Printed;

    /// How many lines go on within a second. A DLL may print something each time it is asked for
    /// its buttons.
    const LINES: u32 = 50;
    const SECOND: Duration = Duration::from_secs(1);

    pub struct Pipe {
        pub read: OwnedHandle,
        /// For a process to print to.
        pub write: OwnedHandle,
    }

    pub fn pipe() -> std::io::Result<Pipe> {
        let (mut read, mut write): (HANDLE, HANDLE) = (ptr::null_mut(), ptr::null_mut());
        if unsafe { CreatePipe(&mut read, &mut write, ptr::null(), 0) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let pipe = unsafe {
            Pipe {
                read: OwnedHandle::from_raw_handle(read),
                write: OwnedHandle::from_raw_handle(write),
            }
        };
        let write = pipe.write.as_raw_handle();
        match unsafe { SetHandleInformation(write, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } {
            0 => Err(std::io::Error::last_os_error()),
            _ => Ok(pipe),
        }
    }

    /// `line` as text: UTF-8 if it is, or else in the encoding of this PC.
    fn decode(line: &[u8]) -> String {
        if let Ok(text) = std::str::from_utf8(line) {
            return text.to_string();
        }
        let mut wide = vec![0u16; line.len()];
        let len = unsafe {
            let (from, to) = (line.len() as i32, wide.len() as i32);
            MultiByteToWideChar(CP_ACP, 0, line.as_ptr(), from, wide.as_mut_ptr(), to)
        };
        String::from_utf16_lossy(&wide[..len.max(0) as usize])
    }

    /// Hands each line that comes to `printed`, until nobody can print any more.
    pub fn read(from: OwnedHandle, printed: Printed) {
        let mut from = BufReader::new(std::fs::File::from(from));
        let (mut line, mut since, mut lines) = (Vec::new(), Instant::now(), 0u32);
        while from.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            if since.elapsed() >= SECOND {
                if lines > LINES {
                    printed(&format!("({} more lines left out)", lines - LINES));
                }
                (since, lines) = (Instant::now(), 0);
            }
            let text = decode(&line);
            let text = text.trim_end();
            if !text.is_empty() {
                lines += 1;
                if lines <= LINES {
                    printed(text);
                }
            }
            line.clear();
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::io::Write;
        use std::sync::{Arc, Mutex};

        fn printed(text: &[u8]) -> Vec<String> {
            let Pipe { read: from, write } = pipe().unwrap();
            let text = text.to_vec();
            let writer = std::thread::spawn(move || {
                std::fs::File::from(write).write_all(&text).unwrap();
            });
            let lines: Arc<Mutex<Vec<String>>> = Arc::default();
            let kept = lines.clone();
            read(from, Arc::new(move |line| kept.lock().unwrap().push(line.into())));
            writer.join().unwrap();
            let lines = lines.lock().unwrap().clone();
            lines
        }

        #[test]
        fn lines_come_one_by_one_and_not_without_end() {
            assert_eq!(printed("a\r\n\n设备\nlast".as_bytes()), ["a", "设备", "last"]);
            assert!(!printed(b"\xC9\xE8\xB1\xB8\n").is_empty(), "not UTF-8");
            assert_eq!(printed("x\n".repeat(500).as_bytes()).len(), LINES as usize);
        }
    }
}
