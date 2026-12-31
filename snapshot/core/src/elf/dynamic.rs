//! Parse the kernel-visible layout of a native position-independent image.
//! Symbol resolution and relocation belong to userspace rtld.

use super::{Error, PAGE, Segment, USER_END, header, u16, u32, u64};

pub const INTERPRETER: &[u8] = b"/lib/ld.so";
pub const MAX_ALIGNMENT: u64 = 2 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Main,
    Interpreter,
    Library,
}

#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub entry: u64,
    pub phdr: u64,
    pub phnum: u16,
    pub start: u64,
    pub end: u64,
    pub alignment: u64,
    pub stack_size: Option<u64>,
    pub relro: Option<(u64, u64)>,
}

fn put_once<T>(slot: &mut Option<T>, value: T) -> Result<(), Error> {
    if slot.replace(value).is_some() {
        return Err(Error::Malformed);
    }
    Ok(())
}

fn file_end(segment: Segment, len: usize) -> Result<u64, Error> {
    segment
        .offset
        .checked_add(segment.filesz)
        .filter(|&end| end <= len as u64)
        .ok_or(Error::Malformed)
}

fn memory_end(segment: Segment) -> Result<u64, Error> {
    segment
        .address
        .checked_add(segment.memsz)
        .filter(|&end| end <= USER_END)
        .ok_or(Error::Malformed)
}

fn covers_mapping(load: Segment, segment: Segment) -> bool {
    segment.address >= load.address
        && segment.address + segment.memsz <= load.address + load.memsz
        && (segment.filesz == 0
            || (segment.offset >= load.offset
                && segment.offset - load.offset == segment.address - load.address
                && segment.offset + segment.filesz <= load.offset + load.filesz))
}

fn validate_properties<E: From<Error>>(
    read: &mut impl FnMut(usize, &mut [u8]) -> Result<(), E>,
    segment: Segment,
    len: usize,
) -> Result<(), E> {
    let end = file_end(segment, len)? as usize;
    let mut cursor = segment.offset as usize;
    while cursor < end {
        if end - cursor < 16 {
            return Err(Error::Malformed.into());
        }
        let mut note = [0; 16];
        read(cursor, &mut note)?;
        if u32(&note, 0) != 4 || u32(&note, 8) != 5 || &note[12..] != b"GNU\0" {
            return Err(Error::Unsupported.into());
        }
        cursor += note.len();
        let desc_end = cursor
            .checked_add(u32(&note, 4) as usize)
            .filter(|&desc_end| desc_end <= end)
            .ok_or(Error::Malformed)?;
        while cursor < desc_end {
            if desc_end - cursor < 8 {
                return Err(Error::Malformed.into());
            }
            let mut property = [0; 8];
            read(cursor, &mut property)?;
            cursor += property.len();
            let size = u32(&property, 4) as usize;
            let next = cursor
                .checked_add(size.checked_add(7).ok_or(Error::Malformed)? & !7)
                .filter(|&next| next <= desc_end)
                .ok_or(Error::Malformed)?;
            match (u32(&property, 0), size) {
                // Generic stack hint, no-copy declaration, and x86 ISA used.
                (1, 8) | (2, 0) | (0xc001_0002, 4) => {}
                // Feature enforcement and ISA requirements must be understood.
                (kind @ (0xc000_0002 | 0xc000_8002), 4) => {
                    let mut flags = [0; 4];
                    read(cursor, &mut flags)?;
                    let supported = u32::from(kind == 0xc000_8002);
                    if u32::from_le_bytes(flags) & !supported != 0 {
                        return Err(Error::Unsupported.into());
                    }
                }
                _ => return Err(Error::Unsupported.into()),
            }
            cursor = next;
        }
    }
    Ok(())
}

/// Identify a PIE candidate without changing the existing static ELF parser.
pub fn is_dynamic<E: From<Error>>(
    len: usize,
    mut read: impl FnMut(usize, &mut [u8]) -> Result<(), E>,
) -> Result<bool, E> {
    if len < 18 {
        return Ok(false);
    }
    let mut bytes = [0; 18];
    read(0, &mut bytes)?;
    Ok(&bytes[..4] == b"\x7fELF" && u16(&bytes, 16) == 3)
}

/// Validate image headers and hand loads to a fallible sink. The sink must
/// reject page-overlapping loads before an address space is changed.
pub fn scan<E: From<Error>>(
    len: usize,
    mut read: impl FnMut(usize, &mut [u8]) -> Result<(), E>,
    role: Role,
    mut sink: impl FnMut(Segment) -> Result<(), E>,
) -> Result<Layout, E> {
    if len < 64 {
        return Err(Error::Malformed.into());
    }
    let mut file = [0; 64];
    read(0, &mut file)?;
    if &file[..4] != b"\x7fELF" || u16(&file, 52) != 64 || u16(&file, 54) != 56 {
        return Err(Error::Malformed.into());
    }
    if &file[4..7] != b"\x02\x01\x01"
        || !matches!(file[7], 0 | 3)
        || file[8] != 0
        || u16(&file, 16) != 3
        || u16(&file, 18) != 62
        || u32(&file, 20) != 1
        || u32(&file, 48) != 0
        || u16(&file, 56) == u16::MAX
    {
        return Err(Error::Unsupported.into());
    }
    let phnum = u16(&file, 56);
    let phoff = u64(&file, 32);
    let phend = phoff
        .checked_add(u64::from(phnum) * 56)
        .filter(|&end| end <= len as u64)
        .ok_or(Error::Malformed)?;
    let entry = u64(&file, 24);
    let mut interpreter = false;
    let mut executable_entry = false;
    let mut phdr_header = None;
    let mut phdr = None;
    let mut stack_size = None;
    let mut relro = None;
    let mut dynamic = None;
    let mut tls = None;
    let mut start = USER_END;
    let mut end = 0;
    let mut alignment = PAGE;
    for index in 0..u64::from(phnum) {
        let mut bytes = [0; 56];
        read((phoff + index * 56) as usize, &mut bytes)?;
        let (kind, segment, align) = header(&bytes);
        match kind {
            0 | 4 | 0x6474_e550 => {}
            1 => {
                if !matches!(segment.flags, 4..=6) || segment.filesz > segment.memsz {
                    return Err(Error::Malformed.into());
                }
                let file_end = file_end(segment, len)?;
                memory_end(segment)?;
                if align > 1
                    && (!align.is_power_of_two()
                        || segment.address % align != segment.offset % align)
                    || segment.address % PAGE != segment.offset % PAGE
                {
                    return Err(Error::Malformed.into());
                }
                if align > MAX_ALIGNMENT {
                    return Err(Error::Unsupported.into());
                }
                if segment.memsz == 0 {
                    continue;
                }
                if phoff >= segment.offset && phend <= file_end {
                    put_once(&mut phdr, segment.address + phoff - segment.offset)?;
                }
                executable_entry |= segment.flags == 5
                    && segment.address <= entry
                    && entry < segment.address + segment.filesz;
                alignment = alignment.max(align);
                start = start.min(segment.start());
                end = end.max(segment.end());
                sink(segment)?;
            }
            2 => put_once(&mut dynamic, segment)?,
            3 => {
                if role != Role::Main
                    || interpreter
                    || segment.filesz != INTERPRETER.len() as u64 + 1
                {
                    return Err(Error::Unsupported.into());
                }
                file_end(segment, len)?;
                let mut path = [0; INTERPRETER.len() + 1];
                read(segment.offset as usize, &mut path)?;
                if &path[..INTERPRETER.len()] != INTERPRETER || path[INTERPRETER.len()] != 0 {
                    return Err(Error::Unsupported.into());
                }
                interpreter = true;
            }
            6 => put_once(&mut phdr_header, segment)?,
            7 => {
                if align > 1 && !align.is_power_of_two() {
                    return Err(Error::Malformed.into());
                }
                put_once(&mut tls, segment)?;
            }
            0x6474_e551 => {
                if segment.flags & 1 != 0 {
                    return Err(Error::Unsupported.into());
                }
                put_once(&mut stack_size, segment.memsz)?;
            }
            0x6474_e552 => put_once(&mut relro, segment)?,
            0x6474_e553 => validate_properties(&mut read, segment, len)?,
            _ => return Err(Error::Unsupported.into()),
        }
    }
    if interpreter != (role == Role::Main)
        || !(role == Role::Library && entry == 0 || executable_entry)
        || end <= start
    {
        return Err(Error::Malformed.into());
    }
    let phdr = phdr.ok_or(Error::Malformed)?;
    if let Some(declared) = phdr_header
        && (declared.address != phdr
            || declared.offset != phoff
            || declared.filesz != phend - phoff
            || declared.memsz != phend - phoff)
    {
        return Err(Error::Malformed.into());
    }

    let dynamic = dynamic.ok_or(Error::Malformed)?;
    if dynamic.filesz == 0 || !dynamic.filesz.is_multiple_of(16) {
        return Err(Error::Malformed.into());
    }
    for segment in [Some(dynamic), tls, relro].into_iter().flatten() {
        if segment.filesz > segment.memsz {
            return Err(Error::Malformed.into());
        }
        file_end(segment, len)?;
        memory_end(segment)?;
    }

    let mut dynamic_mapped = false;
    // Zero-initialized per-thread bytes do not require a PT_LOAD mapping.
    let mut tls_mapped = tls.is_none_or(|segment| segment.filesz == 0);
    let mut relro_pages = None;
    for index in 0..u64::from(phnum) {
        let mut bytes = [0; 56];
        read((phoff + index * 56) as usize, &mut bytes)?;
        let (kind, load, _) = header(&bytes);
        if kind != 1 || load.memsz == 0 {
            continue;
        }
        dynamic_mapped |= covers_mapping(load, dynamic);
        tls_mapped |= tls.is_some_and(|segment| {
            covers_mapping(
                load,
                Segment {
                    memsz: segment.filesz,
                    ..segment
                },
            )
        });
        if let Some(relro) = relro
            && load.flags == 6
            && covers_mapping(load, relro)
        {
            let relro_end = relro.address + relro.memsz;
            if relro.memsz == 0
                || !(relro.address.is_multiple_of(PAGE) || relro.address == load.address)
                || !(relro_end.is_multiple_of(PAGE) || relro_end == load.address + load.memsz)
            {
                return Err(Error::Malformed.into());
            }
            put_once(&mut relro_pages, (relro.start(), relro.end()))?;
        }
    }
    if !dynamic_mapped || !tls_mapped || (relro.is_some() && relro_pages.is_none()) {
        return Err(Error::Malformed.into());
    }
    Ok(Layout {
        entry,
        phdr,
        phnum,
        start,
        end,
        alignment,
        stack_size,
        relro: relro_pages,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(bytes: &mut [u8], index: usize, value: u64) {
        bytes[index..index + 8].copy_from_slice(&value.to_le_bytes());
    }

    fn program(
        bytes: &mut [u8],
        index: usize,
        kind: u32,
        flags: u32,
        offset: u64,
        address: u64,
        sizes: (u64, u64),
    ) {
        let at = 64 + index * 56;
        bytes[at..at + 4].copy_from_slice(&kind.to_le_bytes());
        bytes[at + 4..at + 8].copy_from_slice(&flags.to_le_bytes());
        put(bytes, at + 8, offset);
        put(bytes, at + 16, address);
        put(bytes, at + 32, sizes.0);
        put(bytes, at + 40, sizes.1);
        put(bytes, at + 48, if kind == 1 { PAGE } else { 1 });
    }

    fn image() -> [u8; 4096] {
        let mut bytes = [0; 4096];
        bytes[..9].copy_from_slice(b"\x7fELF\x02\x01\x01\0\0");
        bytes[16] = 3;
        bytes[18] = 62;
        bytes[20] = 1;
        put(&mut bytes, 32, 64);
        bytes[52] = 64;
        bytes[54] = 56;
        bytes[56] = 5;
        program(&mut bytes, 0, 1, 4, 0, 0, (512, 512));
        program(&mut bytes, 1, 1, 5, 0x220, 0x1220, (32, 64));
        program(&mut bytes, 2, 1, 6, 0x300, 0x2300, (128, 128));
        program(&mut bytes, 3, 2, 6, 0x300, 0x2300, (64, 64));
        program(&mut bytes, 4, 0x6474_e552, 4, 0x300, 0x2300, (128, 128));
        bytes
    }

    fn parse(bytes: &[u8], role: Role) -> Result<Layout, Error> {
        scan(
            bytes.len(),
            |at, out| {
                out.copy_from_slice(&bytes[at..at + out.len()]);
                Ok(())
            },
            role,
            |_| Ok(()),
        )
    }

    #[test]
    fn no_entry_or_phdr_and_unaligned_relro_at_both_segment_edges() {
        let mut bytes = image();
        bytes[7] = 3; // GNU marker emitted by the Rust/LLD PIE toolchain.
        let layout = parse(&bytes, Role::Library).unwrap();
        assert_eq!(layout.entry, 0);
        assert_eq!(layout.phdr, 64);
        assert_eq!(layout.relro, Some((0x2000, 0x3000)));
    }

    #[test]
    fn rejects_relro_sharing_a_page_with_writable_program_bytes() {
        let mut bytes = image();
        program(&mut bytes, 4, 0x6474_e552, 4, 0x300, 0x2300, (64, 64));
        assert!(matches!(
            parse(&bytes, Role::Library),
            Err(Error::Malformed)
        ));
    }

    #[test]
    fn zero_fill_tls_can_be_outside_the_load_segments() {
        let mut bytes = image();
        bytes[56] = 6;
        program(&mut bytes, 5, 7, 4, 0x300, 0x5300, (0, 64));
        assert!(parse(&bytes, Role::Library).is_ok());
        program(&mut bytes, 5, 7, 4, 0x300, 0x5300, (1, 64));
        assert!(matches!(
            parse(&bytes, Role::Library),
            Err(Error::Malformed)
        ));
    }

    #[test]
    fn interpreter_entry_must_point_to_file_backed_executable_bytes() {
        let mut bytes = image();
        put(&mut bytes, 24, 0x1240);
        assert!(matches!(
            parse(&bytes, Role::Interpreter),
            Err(Error::Malformed)
        ));
        put(&mut bytes, 24, 0x123f);
        assert!(parse(&bytes, Role::Interpreter).is_ok());
        put(&mut bytes, 64 + 48, 1 << 30);
        assert!(matches!(
            parse(&bytes, Role::Interpreter),
            Err(Error::Unsupported)
        ));
    }
}
