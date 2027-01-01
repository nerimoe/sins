//! What a DLL of native code needs, as far as it takes to tell that it came out whole. These are
//! the findings that Senbei has as fatal (`senbei-engine/src/windows/integrity/mod.rs`).

use crate::crypto::primitives::get_u32;
use crate::pe::{self, Headers, Section};

const EXECUTABLE: u32 = 0x2000_0000;

/// Where `size` bytes at `rva` are in `file`.
pub fn place(file: &[u8], headers: Headers, rva: u32, size: u32) -> Option<u32> {
    let at = pe::rva_to_offset(file, headers, rva).ok()?;
    (at.checked_add(size as usize)? <= file.len()).then_some(at as u32)
}

fn is_code(sections: &[Section], rva: i64) -> bool {
    sections.iter().any(|section| {
        let start = i64::from(section.virtual_address);
        let size = i64::from(section.virtual_size.max(section.raw_size));
        (start..start + size).contains(&rva) && section.characteristics & EXECUTABLE != 0
    })
}

/// Where the start of a DLL by the compiler of Microsoft goes: one that sets up its cookie, and
/// then its own. `None` if it does not look like that.
fn branches(start: &[u8], rva: u32) -> Option<[i64; 2]> {
    let usual = start[..3] == [0x48, 0x83, 0xEC]
        && start[4] == 0xE8
        && start[9..12] == [0x48, 0x83, 0xC4]
        && start[12] == start[3]
        && start[13] == 0xE9;
    let to = |at: u32| i64::from(rva + at + 4) + i64::from(get_u32(start, at) as i32);
    usual.then(|| [to(5), to(14)])
}

/// Checks that `file` starts in code, and that the DLLs which it names are there to be read.
pub fn check(file: &[u8]) -> Result<(), &'static str> {
    let headers = pe::parse(file).map_err(|_| "it is no PE file")?;
    let sections = pe::sections(file, headers).map_err(|_| "it has no sections")?;
    if sections
        .iter()
        .any(|s| s.raw_size != 0 && s.raw_end() > file.len() as u64)
    {
        return Err("a section is not in it");
    }
    // A DLL need not have any.
    let entry = headers.entry_rva;
    if entry != 0 {
        let at = place(file, headers, entry, 18).ok_or("its start is not in it")? as usize;
        if !is_code(&sections, entry.into()) {
            return Err("its start is no code");
        }
        let to = branches(&file[at..at + 18], entry).unwrap_or([entry.into(); 2]);
        if !to.iter().all(|rva| is_code(&sections, *rva)) {
            return Err("its start leads out of it");
        }
    }
    let directories = headers.pe_offset as u32 + 24 + if headers.is_pe32_plus { 112 } else { 96 };
    let imports = get_u32(file, directories + 8);
    if imports == 0 {
        return Ok(());
    }
    for n in 0.. {
        let import =
            place(file, headers, imports + n * 20, 20).ok_or("its imports are not in it")?;
        let name = get_u32(file, import + 12);
        if name == 0 {
            break;
        }
        place(file, headers, name, 1).ok_or("the name of an import is not in it")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dll_is_whole_or_says_what_is_missing() {
        let windows = std::env::var("SystemRoot").unwrap();
        let real = std::fs::read(format!(r"{windows}\System32\version.dll")).unwrap();
        assert_eq!(check(&real), Ok(()));
        let headers = pe::parse(&real).unwrap();
        let optional = headers.pe_offset + 24;
        let end = headers.size_of_image;
        for (at, value, why) in [
            (0, 0, "it is no PE file"),
            (optional + 16, end, "its start is not in it"),
            (optional + 16, 0x10, "its start is no code"),
            (optional + 112 + 8, end, "its imports are not in it"),
        ] {
            let mut dll = real.clone();
            dll[at..at + 4].copy_from_slice(&u32::to_le_bytes(value));
            assert_eq!(check(&dll), Err(why));
        }
        assert_eq!(
            check(&real[..real.len() / 2]),
            Err("a section is not in it")
        );
    }

    #[test]
    fn the_usual_start_of_a_dll_says_where_it_goes() {
        let mut start = [
            0x48, 0x83, 0xEC, 0x28, 0xE8, 1, 0, 0, 0, 0x48, 0x83, 0xC4, 0x28, 0xE9,
        ]
        .to_vec();
        start.extend((-0x20i32).to_le_bytes());
        assert_eq!(branches(&start, 0x1000), Some([0x100a, 0xff2]));
        start[0] = 0;
        assert_eq!(branches(&start, 0x1000), None);
    }
}
