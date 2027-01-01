//! What makes a DLL one of .NET, as far as it takes to tell that it came out whole.

use crate::crypto::primitives::{get_u16, get_u32, write_u32};
use crate::pe;

/// `IMAGE_DIRECTORY_ENTRY_COM_DESCRIPTOR`.
const CLR_DIRECTORY: u32 = 14;
/// Of an `IMAGE_COR20_HEADER`.
const HEADER_SIZE: u32 = 72;
const IL_ONLY: u32 = 1;
const NATIVE_ENTRY_POINT: u32 = 0x10;

/// The directory of a PE file with its CLR header: where that is in memory. 0 if it has none.
pub fn clr_rva(file: &[u8]) -> u32 {
    let Ok(headers) = pe::parse(file) else {
        return 0;
    };
    let directories = headers.pe_offset as u32 + 24 + if headers.is_pe32_plus { 112 } else { 96 };
    let at = directories + CLR_DIRECTORY * 8;
    match at as usize + 4 <= file.len() {
        true => get_u32(file, at),
        false => 0,
    }
}

/// Where `size` bytes at `rva` are in `file`.
fn place(file: &[u8], headers: pe::Headers, rva: u32, size: u32) -> Option<u32> {
    let at = pe::rva_to_offset(file, headers, rva).ok()?;
    (at.checked_add(size as usize)? <= file.len()).then_some(at as u32)
}

/// Checks that `file` has what the runtime reads first, its CLR header and the root of its
/// metadata with all streams, and marks it as one that has no native code.
///
/// The packer takes that mark away, as its loader is native code. Without it, what changes
/// assemblies as files, such as the preloader of BepInEx, refuses to write one.
pub fn finish(file: &mut [u8]) -> Result<(), &'static str> {
    let headers = pe::parse(file).map_err(|_| "it is no PE file")?;
    let header =
        place(file, headers, clr_rva(file), HEADER_SIZE).ok_or("its CLR header is not in it")?;
    if get_u32(file, header) != HEADER_SIZE {
        return Err("its CLR header is none");
    }
    let (rva, size) = (get_u32(file, header + 8), get_u32(file, header + 12));
    let root = place(file, headers, rva, size).ok_or("its metadata is not in it")?;
    // Signature, version, something reserved, and the length of a name; then the name.
    if size < 20 || &file[root as usize..root as usize + 4] != b"BSJB" {
        return Err("its metadata is none");
    }
    let end = u64::from(root) + u64::from(size);
    let mut at = u64::from(root) + 16 + u64::from(get_u32(file, root + 12));
    if at + 4 > end {
        return Err("its metadata ends early");
    }
    let streams = get_u16(file, at as u32 + 2);
    at += 4;
    for _ in 0..streams {
        if at + 8 > end {
            return Err("its metadata ends early");
        }
        let (offset, length) = (get_u32(file, at as u32), get_u32(file, at as u32 + 4));
        if u64::from(offset) + u64::from(length) > u64::from(size) {
            return Err("a stream of its metadata is not in it");
        }
        let name = &file[at as usize + 8..end as usize];
        let length = name.iter().take(32).position(|byte| *byte == 0);
        at += 8 + (length.ok_or("a stream of its metadata has no name")? as u64 / 4 + 1) * 4;
    }
    let flags = get_u32(file, header + 16);
    if flags & NATIVE_ENTRY_POINT == 0 {
        write_u32(file, header + 16, flags | IL_ONLY);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dll_of_dotnet_is_whole_or_says_what_is_missing() {
        let windows = std::env::var("SystemRoot").unwrap();
        let path = format!(r"{windows}\Microsoft.NET\Framework64\v4.0.30319\System.Xml.dll");
        let real = std::fs::read(path).unwrap();
        let header = pe::rva_to_offset(&real, pe::parse(&real).unwrap(), clr_rva(&real)).unwrap();
        // As the packer leaves it.
        let mut dll = real.clone();
        dll[header + 16] &= !1;
        assert_ne!(dll, real);
        assert_eq!(finish(&mut dll), Ok(()));
        assert!(dll == real);

        let root = pe::rva_to_offset(
            &real,
            pe::parse(&real).unwrap(),
            get_u32(&real, header as u32 + 8),
        );
        for (at, why) in [
            (0, "it is no PE file"),
            (header, "its CLR header is none"),
            (root.unwrap(), "its metadata is none"),
        ] {
            let mut dll = real.clone();
            dll[at] ^= 1;
            assert_eq!(finish(&mut dll), Err(why));
        }
        // A DLL of native code has none of this.
        let native = std::fs::read(format!(r"{windows}\System32\version.dll")).unwrap();
        assert_eq!(clr_rva(&native), 0);
    }
}
