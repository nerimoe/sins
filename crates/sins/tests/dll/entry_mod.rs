//! A mod that takes over the entry point of the program when it is loaded, as those with MinHook do.
//! What MinHook does to a thread that is at the entry point by then, which is to have it go on past
//! the hook, is an error here.

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

#[cfg(target_pointer_width = "64")]
const JUMP: usize = 12;
#[cfg(target_pointer_width = "32")]
const JUMP: usize = 6;

static ENTRY: AtomicUsize = AtomicUsize::new(0);
static mut WAS: [u8; JUMP] = [0; JUMP];

#[repr(C)]
struct ThreadEntry {
    size: u32,
    usage: u32,
    thread: u32,
    process: u32,
    rest: [u32; 3],
}

#[repr(C, align(16))]
struct Context([u8; 2048]);

#[cfg(target_pointer_width = "64")]
const CONTEXT: (usize, u32, usize) = (0x30, 0x10_0001, 0xf8);
#[cfg(target_pointer_width = "32")]
const CONTEXT: (usize, u32, usize) = (0, 0x1_0001, 0xb8);

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> *mut u8;
    fn VirtualProtect(at: *mut c_void, size: usize, new: u32, old: *mut u32) -> i32;
    fn GetCurrentProcessId() -> u32;
    fn GetCurrentThreadId() -> u32;
    fn CreateToolhelp32Snapshot(flags: u32, process: u32) -> *mut c_void;
    fn Thread32First(snapshot: *mut c_void, entry: *mut ThreadEntry) -> i32;
    fn Thread32Next(snapshot: *mut c_void, entry: *mut ThreadEntry) -> i32;
    fn OpenThread(access: u32, inherit: i32, thread: u32) -> *mut c_void;
    fn GetThreadContext(thread: *mut c_void, context: *mut Context) -> i32;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

unsafe fn write(at: usize, bytes: &[u8; JUMP]) {
    let mut old = 0;
    VirtualProtect(at as *mut c_void, JUMP, 0x40, &mut old);
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, JUMP);
    VirtualProtect(at as *mut c_void, JUMP, old, &mut old);
}

extern "system" fn instead() -> u32 {
    eprintln!("entry_mod: at the entry point");
    let entry = ENTRY.load(Ordering::SeqCst);
    unsafe {
        write(entry, &*std::ptr::addr_of!(WAS));
        std::mem::transmute::<usize, extern "system" fn() -> u32>(entry)()
    }
}

/// Whether the program is at `at`: its thread is stopped while DLLs are loaded into it.
unsafe fn somebody_at(at: usize) -> bool {
    let (flags_at, flags, ip_at) = CONTEXT;
    let snapshot = CreateToolhelp32Snapshot(4, 0);
    let mut entry: ThreadEntry = std::mem::zeroed();
    entry.size = std::mem::size_of::<ThreadEntry>() as u32;
    let mut found = false;
    let mut more = Thread32First(snapshot, &mut entry);
    while more != 0 {
        if entry.process == GetCurrentProcessId() && entry.thread != GetCurrentThreadId() {
            let thread = OpenThread(0x8, 0, entry.thread);
            let mut context = Context([0; 2048]);
            context.0[flags_at..flags_at + 4].copy_from_slice(&flags.to_le_bytes());
            if GetThreadContext(thread, &mut context) != 0 {
                let size = std::mem::size_of::<usize>();
                let ip = usize::from_le_bytes(context.0[ip_at..ip_at + size].try_into().unwrap());
                found |= ip == at;
            }
            CloseHandle(thread);
        }
        more = Thread32Next(snapshot, &mut entry);
    }
    CloseHandle(snapshot);
    found
}

/// # Safety
/// Windows calls it.
#[no_mangle]
pub unsafe extern "system" fn DllMain(_: *mut c_void, reason: u32, _: *mut c_void) -> i32 {
    if reason == 1 {
        let base = GetModuleHandleW(std::ptr::null());
        let nt = base.add(base.add(0x3c).cast::<u32>().read_unaligned() as usize);
        let entry = base as usize + nt.add(0x28).cast::<u32>().read_unaligned() as usize;
        if somebody_at(entry) {
            eprintln!("entry_mod: a thread is there already");
        }
        ENTRY.store(entry, Ordering::SeqCst);
        std::ptr::copy_nonoverlapping(
            entry as *const u8,
            std::ptr::addr_of_mut!(WAS).cast(),
            JUMP,
        );
        let to = instead as extern "system" fn() -> u32 as usize;
        let mut jump = [0u8; JUMP];
        #[cfg(target_pointer_width = "64")]
        {
            // mov rax, to; jmp rax
            jump[..2].copy_from_slice(&[0x48, 0xB8]);
            jump[2..10].copy_from_slice(&to.to_le_bytes());
            jump[10..].copy_from_slice(&[0xFF, 0xE0]);
        }
        #[cfg(target_pointer_width = "32")]
        {
            // push to; ret
            jump[0] = 0x68;
            jump[1..5].copy_from_slice(&to.to_le_bytes());
            jump[5] = 0xC3;
        }
        write(entry, &jump);
    }
    1
}
