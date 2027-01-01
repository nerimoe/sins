//! Unpacks an EXE, or a DLL of .NET, that is packed with CrackProof: the part of Senbei that sins uses, see README.md.

mod crypto;
mod dll;
mod error;
mod exe;
mod layout;
mod managed;
mod parallel;
mod pe;
mod preflight;

use crypto::primitives;
pub use error::*;

/// Maximum plausible PE `SizeOfImage` we are willing to allocate a zero buffer
/// for. Guards against a corrupt/crafted header requesting a multi-gigabyte
/// (or, as a sign-extended negative `i32`, multi-exabyte) allocation, which
/// would abort the process — an abort that `unpack` below cannot trap.
/// Real protected binaries are far below this.
pub(crate) const MAX_IMAGE_SIZE: u64 = crate::crypto::MAX_IMAGE_SIZE;

/// CrackProof header magic stored in `keys[1]`/`info[1]`.
pub(crate) const MAGIC_KONN: u32 = 0x4E4E4F4B; // b"KONN" little-endian (= 1313754955)

/// True if `magic` is the CrackProof magic this unpacker supports.
pub(crate) fn is_supported_magic(magic: u32) -> bool {
    magic == MAGIC_KONN
}

/// Derive the 8-element CrackProof key table from the header at offset 4096.
/// Returns `None` if the input is too short or doesn't have a valid PE signature.
fn key_table(input: &[u8]) -> Option<[u32; 8]> {
    // Need at least 4128 bytes: the key-table loop below reads dwords up to
    // offset 4124 (bytes 4124..4127). Guarding only `< 4096` would let a
    // 4096..4127-byte PE (e.g. a 4 KiB stub) panic in `get_u32`.
    if input.len() < 4128 {
        return None;
    }
    // Validate the PE signature with checked arithmetic so a crafted offset
    // cannot wrap the bounds check on a narrower target.
    let e_lfanew = primitives::get_u32(input, 0x3C);
    let pe_start = e_lfanew as usize;
    if pe_start.checked_add(4).is_none_or(|end| end > input.len()) {
        return None;
    }
    if &input[pe_start..pe_start + 4] != b"PE\0\0" {
        return None;
    }
    // Derive 8 keys per the CrackProof header-key formula.
    let mut keys = [0u32; 8];
    keys[0] = primitives::get_u32(input, 4096);
    let mut k = keys[0];
    for i in 0u32..7 {
        let cell = primitives::get_u32(input, 4100u32.wrapping_add(i.wrapping_mul(4)));
        keys[(i + 1) as usize] = k ^ cell;
        k = i.wrapping_mul(i) ^ (k.wrapping_add(cell).wrapping_sub(i));
    }
    Some(keys)
}

/// Whether a file is packed with CrackProof, by how it starts: 8 KiB of it are enough.
pub fn is_packed(start: &[u8]) -> bool {
    key_table(start).is_some_and(|keys| is_supported_magic(keys[1]))
}

/// What `input` unpacks to, a whole program or DLL as a file of it would be, or `None` if it is no
/// EXE and no DLL of .NET that is packed with CrackProof.
///
/// A program keeps its table of base relocations and its `DllCharacteristics`, so it can be
/// placed in memory at another address than its preferred base.
///
/// The pipelines chase offsets read out of the decrypted image; on a truncated or garbled file
/// those run out of bounds. Such a panic is an error here. Allocation *failures* abort the process
/// and are not caught; sizes are checked against [`MAX_IMAGE_SIZE`] before allocating.
pub fn unpack(input: &[u8]) -> Option<Result<Vec<u8>, UnpackError>> {
    if !is_packed(input) {
        return None;
    }
    // IMAGE_FILE_HEADER.Characteristics, of which 0x2000 is IMAGE_FILE_DLL.
    let characteristics = primitives::get_u32(input, 0x3C) as usize + 22;
    let is_dll = input.get(characteristics + 1)? & 0x20 != 0;
    if is_dll && managed::clr_rva(input) == 0 {
        return None;
    }
    if let Err(issue) = preflight::check(input) {
        return Some(Err(UnpackError::InvalidProtectedPe { issue }));
    }
    Some(match is_dll {
        true => unpack_dll(input),
        false => caught(|| exe::unpack(input)),
    })
}

/// Newer DLLs are laid out as an EXE is. That the wrong way went through says nothing: what comes
/// out of it is no DLL then.
fn unpack_dll(input: &[u8]) -> Result<Vec<u8>, UnpackError> {
    let whole = |mut dll: Vec<u8>| match managed::finish(&mut dll) {
        Ok(()) => Ok(dll),
        Err(why) => Err(UnpackError::NotManaged(why)),
    };
    caught(|| dll::unpack(input))
        .and_then(whole)
        .or_else(|dll| {
            caught(|| exe::unpack(input))
                .and_then(whole)
                .map_err(|exe| UnpackError::NeitherLayout {
                    dll: Box::new(dll),
                    exe: Box::new(exe),
                })
        })
}

fn caught(
    unpack: impl FnOnce() -> Result<Vec<u8>, UnpackError> + std::panic::UnwindSafe,
) -> Result<Vec<u8>, UnpackError> {
    std::panic::catch_unwind(unpack).unwrap_or_else(|panic| {
        let message = (panic.downcast_ref::<String>().cloned())
            .or_else(|| {
                panic
                    .downcast_ref::<&str>()
                    .map(|message| message.to_string())
            })
            .unwrap_or_default();
        Err(UnpackError::InternalPanic { message })
    })
}
