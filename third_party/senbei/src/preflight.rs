//! Structural gate for the protected input, not the restored image.

/// Check that the protected file has a complete PE header and section layout
/// before attempting recovery. Deliberately do not interpret section contents:
/// CrackProof can hide or clear CLR metadata, imports, and other directories.
/// Unsectioned payload bytes, overlays, and zero-fill sections are allowed.
pub(crate) fn check(input: &[u8]) -> Result<(), String> {
    if !input.starts_with(b"MZ") {
        return Err("missing 'MZ' DOS signature".to_string());
    }
    let pe_offset = u32::from_le_bytes(
        input
            .get(0x3C..0x40)
            .ok_or("truncated DOS header (no e_lfanew)".to_string())?
            .try_into()
            .unwrap(),
    );
    let pe = input
        .get(pe_offset as usize..)
        .filter(|pe| pe.starts_with(b"PE\0\0"))
        .ok_or(format!(
            "missing 'PE\\0\\0' signature at 0x{offset:X}",
            offset = pe_offset
        ))?;
    let coff = pe.get(4..24).ok_or("truncated COFF header".to_string())?;
    let section_count = u16::from_le_bytes(coff[2..4].try_into().unwrap());
    if !(1..=96).contains(&section_count) {
        return Err(format!(
            "implausible section count {count}",
            count = u32::from(section_count)
        ));
    }
    let optional_size = usize::from(u16::from_le_bytes(coff[16..18].try_into().unwrap()));
    let optional = pe
        .get(24..24 + optional_size)
        .filter(|opt| opt.len() >= 2)
        .ok_or("truncated optional header".to_string())?;
    let directory_offset = match u16::from_le_bytes(optional[..2].try_into().unwrap()) {
        0x10B => 96,
        0x20B => 112,
        magic => return Err(format!("bad optional-header magic 0x{magic:X}")),
    };
    if optional.len() < directory_offset {
        return Err("truncated optional header".to_string());
    }
    let directory_count = u32::from_le_bytes(
        optional[directory_offset - 4..directory_offset]
            .try_into()
            .unwrap(),
    );
    if directory_count as usize > (optional.len() - directory_offset) / 8 {
        return Err("truncated optional header".to_string());
    }
    let headers = crate::pe::parse(input)
        .map_err(|_| "section table extends past end of file".to_string())?;
    if headers.size_of_image == 0 {
        return Err("SizeOfImage is zero".to_string());
    }
    let headers_size = u32::from_le_bytes(optional[60..64].try_into().unwrap());
    // parse() already proved the section table fits inside the file.
    let table_end = headers.sections_offset + usize::from(section_count) * 40;
    if !(table_end..=input.len()).contains(&(headers_size as usize))
        || headers_size > headers.size_of_image
    {
        return Err(format!(
            "invalid SizeOfHeaders 0x{size:X} for the PE header layout",
            size = headers_size
        ));
    }
    let sections = crate::pe::sections(input, headers)
        .map_err(|_| "section table extends past end of file".to_string())?;
    for (index, section) in sections.iter().enumerate() {
        if section.raw_size != 0 {
            let end = section.raw_end();
            if end > input.len() as u64 {
                return Err(format!(
                    "section #{index} raw data [0x{start:X}..0x{end:X}] exceeds file size 0x{file_len:X}",
                    start = section.raw_offset,
                    file_len = input.len()
                ));
            }
            if section.raw_offset < headers_size {
                return Err(format!("section #{index} raw data overlaps the PE headers"));
            }
        }
        let virtual_size = section.virtual_size.max(section.raw_size);
        if virtual_size != 0
            && u64::from(section.virtual_address) + u64::from(virtual_size)
                > u64::from(headers.size_of_image)
        {
            return Err(format!("section #{index} extends beyond SizeOfImage"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put32(input: &mut [u8], offset: usize, word: u32) {
        input[offset..offset + 4].copy_from_slice(&word.to_le_bytes());
    }

    fn managed_pe32() -> Vec<u8> {
        let mut input = vec![0; 0x1400];
        input[..2].copy_from_slice(b"MZ");
        put32(&mut input, 0x3c, 0x80);
        input[0x80..0x84].copy_from_slice(b"PE\0\0");
        input[0x86..0x88].copy_from_slice(&1u16.to_le_bytes());
        input[0x94..0x96].copy_from_slice(&0xe0u16.to_le_bytes());
        input[0x98..0x9a].copy_from_slice(&0x10bu16.to_le_bytes());
        for (off, word) in [
            (0xd0, 0x3000),  // SizeOfImage
            (0xd4, 0x400),   // SizeOfHeaders
            (0xf4, 16),      // NumberOfRvaAndSizes
            (0x168, 0x1000), // CLR directory RVA
            (0x16c, 0x48),   // CLR directory size; its content is zero
            (0x180, 0x400),  // VirtualSize
            (0x184, 0x1000), // VirtualAddress
            (0x188, 0x400),  // SizeOfRawData
            (0x18c, 0x1000), // PointerToRawData, with a gap before it
        ] {
            put32(&mut input, off, word);
        }
        input
    }

    #[test]
    fn accepts_zeroed_clr_directory_content_gaps_overlays_and_zero_fill() {
        let mut input = managed_pe32();
        assert!(check(&input).is_ok());
        input.extend_from_slice(b"overlay");
        input[0x86..0x88].copy_from_slice(&2u16.to_le_bytes());
        put32(&mut input, 0x1a8, 0x1000); // second section: virtual size
        put32(&mut input, 0x1ac, 0x2000); // RVA
        put32(&mut input, 0x1b4, u32::MAX); // ignored with raw size zero
        assert!(check(&input).is_ok());
    }

    #[test]
    fn rejects_impossible_header_and_section_ranges() {
        for (off, word, message) in [
            (0xf4, 17, "truncated optional header"),
            (0xd4, 0x180, "invalid SizeOfHeaders"),
            (0x18c, 0x200, "overlaps the PE headers"),
            (0x18c, u32::MAX, "0x1000003FF"),
            (0x184, 0x3000, "extends beyond SizeOfImage"),
        ] {
            let mut input = managed_pe32();
            put32(&mut input, off, word);
            let error = check(&input).unwrap_err();
            assert!(error.to_string().contains(message), "{error}");
        }
    }
}
