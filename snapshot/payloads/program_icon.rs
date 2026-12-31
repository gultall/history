//! Bounded, non-loadable desktop ELF metadata.
use crate::{
    buffer::Buffer,
    desktop::{Handle, Result},
    fs,
};
pub(crate) const MAX_IMAGE: usize = 512 * 1024;

fn read_exact(file: &Handle, mut offset: usize, mut out: &mut [u8]) -> Result<()> {
    while !out.is_empty() {
        let read = fs::read(file, offset, out)?;
        if read == 0 {
            return Err(-5);
        }
        offset = offset.checked_add(read).ok_or(-75)?;
        out = &mut out[read..];
    }
    Ok(())
}

fn le16(bytes: &[u8], at: usize) -> usize {
    usize::from(u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap()))
}
fn le32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}
fn le64(bytes: &[u8], at: usize) -> usize {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap()) as usize
}

fn extent(offset: usize, length: usize, file_size: usize) -> Result<()> {
    if offset
        .checked_add(length)
        .is_some_and(|end| end <= file_size)
    {
        Ok(())
    } else {
        Err(-74)
    }
}

// Read the section table and only the requested metadata. The normal loader
// independently validates and authorizes the executable on activation.
pub(crate) fn read(file: &Handle) -> Result<Buffer<u8>> {
    section(file, b".gultall.icon\0", MAX_IMAGE, usize::MAX)
}

#[allow(dead_code)] // The desktop icon worker only reads artwork.
pub(crate) fn gui(file: &Handle) -> bool {
    section(file, b".gultall.gui\0", 1, 512).is_ok_and(|value| *value == [1])
}

fn section<const N: usize>(
    file: &Handle,
    key: &[u8; N],
    limit: usize,
    max_sections: usize,
) -> Result<Buffer<u8>> {
    // The reads cap their lengths and detect EOF; the native file's METADATA
    // right is independent from access to its bytes.
    let max_offset = isize::MAX as usize;
    let mut header = [0; 64];
    read_exact(file, 0, &mut header)?;
    if !header.starts_with(b"\x7fELF\x02\x01\x01") || le16(&header, 58) != 64 {
        return Err(-74);
    }
    let table = le64(&header, 40);
    let count = le16(&header, 60);
    let names = le16(&header, 62);
    if table == 0 || names == 0 || names >= count {
        return Err(-74);
    }
    // GUI classification runs on activation. Bound synchronous metadata
    // probes even for a deliberately oversized section table.
    if count > max_sections {
        return Err(-27);
    }
    extent(table, count * 64, max_offset)?;
    let mut section = [0; 64];
    read_exact(file, table + names * 64, &mut section)?;
    if le32(&section, 4) != 3 {
        return Err(-74);
    }
    let names_at = le64(&section, 24);
    let names_size = le64(&section, 32);
    extent(names_at, names_size, max_offset)?;
    let mut name = [0; N];
    for index in 1..count {
        read_exact(file, table + index * 64, &mut section)?;
        // SHT_PROGBITS and non-allocated.
        if le32(&section, 4) != 1 || le64(&section, 8) & 2 != 0 {
            continue;
        }
        let at = le32(&section, 0) as usize;
        if extent(at, name.len(), names_size).is_err() {
            continue;
        }
        read_exact(file, names_at + at, &mut name)?;
        if &name != key {
            continue;
        }
        let offset = le64(&section, 24);
        let length = le64(&section, 32);
        if length > limit {
            return Err(-27);
        }
        extent(offset, length, max_offset)?;
        let mut icon = Buffer::new();
        icon.reserve(length)?;
        for _ in 0..length {
            icon.push(0);
        }
        read_exact(file, offset, &mut icon)?;
        return Ok(icon);
    }
    Err(-2)
}
