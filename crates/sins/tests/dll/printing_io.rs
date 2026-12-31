//! An IO DLL of segatools for CHUNITHM that prints, as those for controllers do. The integration
//! tests build it as a 32-bit DLL.
#![allow(clippy::missing_safety_doc)]

use std::ffi::c_char;

extern "C" {
    fn puts(text: *const c_char) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn OutputDebugStringA(text: *const c_char);
    fn OutputDebugStringW(text: *const u16);
}

#[no_mangle]
pub unsafe extern "C" fn chuni_io_get_api_version() -> u16 {
    puts(c"printed by puts".as_ptr());
    OutputDebugStringA(c"printed for debuggers".as_ptr());
    let wide: Vec<u16> = "手台 is not there\n\0".encode_utf16().collect();
    OutputDebugStringW(wide.as_ptr());
    0x0102
}

#[no_mangle]
pub extern "C" fn chuni_io_jvs_init() -> i32 {
    0
}

#[no_mangle]
pub extern "C" fn chuni_io_jvs_poll(_op: *mut u8, _beams: *mut u8) {}
