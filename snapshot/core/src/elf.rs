//! Sequential static ELF64 header validation. The immutable reader owns its bytes;
//! validation finishes before any address-space mutation. No segment-count cap.
use crate::{PAGE, USER_END};
pub mod dynamic;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Malformed,
    Unsupported,
    NoMemory,
}
pub trait Reader {
    fn len(&self) -> usize;
    fn read(&self, at: usize, dst: &mut [u8]);
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
impl Reader for [u8] {
    fn len(&self) -> usize {
        self.len()
    }
    fn read(&self, at: usize, dst: &mut [u8]) {
        dst.copy_from_slice(&self[at..at + dst.len()]);
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Segment {
    pub offset: u64,
    pub address: u64,
    pub filesz: u64,
    pub memsz: u64,
    pub flags: u32,
}
impl Segment {
    pub fn start(self) -> u64 {
        self.address & !(PAGE - 1)
    }
    pub fn end(self) -> u64 {
        (self.address + self.memsz + PAGE - 1) & !(PAGE - 1)
    }
}
fn u16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(b[at..at + 2].try_into().unwrap())
}
fn u32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn u64(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}
/// Validate each header once, in file order. The sink owns fallible metadata;
/// it must reject overlapping page extents before using the returned entry or
/// mutating an address space. Reservations are half-open unavailable ranges.
/// Sink failure stops validation; no address-space mutation occurs here.
pub fn scan<R: Reader + ?Sized>(
    bytes: &R,
    reserved: &[(u64, u64)],
    sink: impl FnMut(Segment) -> Result<(), Error>,
) -> Result<u64, Error> {
    scan_with(
        bytes.len(),
        |at, dst| {
            bytes.read(at, dst);
            Ok(())
        },
        reserved,
        sink,
    )
}

/// The same parser for a source whose exact reads can fail independently
/// of ELF format validation.
pub fn scan_with<E: From<Error>>(
    len: usize,
    read: impl FnMut(usize, &mut [u8]) -> Result<(), E>,
    reserved: &[(u64, u64)],
    sink: impl FnMut(Segment) -> Result<(), E>,
) -> Result<u64, E> {
    scan_bounded(len, read, PAGE..USER_END, reserved, sink)
}

/// Validate a linked kernel within its high-half ELF placement window.
pub fn scan_kernel(
    bytes: &[u8],
    bounds: core::ops::Range<u64>,
    sink: impl FnMut(Segment) -> Result<(), Error>,
) -> Result<u64, Error> {
    scan_bounded(
        bytes.len(),
        |at, dst| {
            bytes.read(at, dst);
            Ok(())
        },
        bounds,
        &[],
        sink,
    )
}

fn scan_bounded<E: From<Error>>(
    len: usize,
    mut read: impl FnMut(usize, &mut [u8]) -> Result<(), E>,
    bounds: core::ops::Range<u64>,
    reserved: &[(u64, u64)],
    mut sink: impl FnMut(Segment) -> Result<(), E>,
) -> Result<u64, E> {
    use Error::*;
    if len < 64 {
        return Err(Malformed.into());
    }
    let mut h = [0; 64];
    read(0, &mut h)?;
    if &h[..4] != b"\x7fELF" {
        return Err(Malformed.into());
    }
    if h[4] != 2
        || h[5] != 1
        || h[6] != 1
        || h[7] != 0
        || h[8] != 0
        || u16(&h, 16) != 2
        || u16(&h, 18) != 62
        || u32(&h, 20) != 1
        || u32(&h, 48) != 0
    {
        return Err(Unsupported.into());
    }
    if u16(&h, 52) != 64 || u16(&h, 54) != 56 {
        return Err(Malformed.into());
    }
    let count = u16(&h, 56) as usize;
    if count == 0xffff {
        return Err(Unsupported.into());
    }
    let phoff = usize::try_from(u64(&h, 32)).map_err(|_| Malformed)?;
    if phoff
        .checked_add(count * 56)
        .filter(|&end| end <= len)
        .is_none()
    {
        return Err(Malformed.into());
    }
    let image_entry = u64(&h, 24);
    let mut entry = false;
    let mut loads = 0;
    for i in 0..count {
        let mut h = [0; 56];
        read(phoff + i * 56, &mut h)?;
        let (kind, s, align) = header(&h);
        match kind {
            0 | 4 | 6 | 0x6474e550 | 0x6474e552 => continue,
            0x6474e551 if s.flags & 1 == 0 => continue,
            // PT_TLS describes an initialization template inside PT_LOAD.
            // The hosted runtime consumes it; it creates no kernel mapping.
            7 => continue,
            1 => {}
            _ => return Err(Unsupported.into()),
        }
        if s.flags & !7 != 0 || s.flags & 4 == 0 || s.flags & 3 == 3 {
            return Err(Unsupported.into());
        }
        if s.filesz > s.memsz
            || s.offset
                .checked_add(s.filesz)
                .filter(|&end| end <= len as u64)
                .is_none()
        {
            return Err(Malformed.into());
        }
        if align > 1 && (!align.is_power_of_two() || s.address % align != s.offset % align) {
            return Err(Malformed.into());
        }
        if s.address % PAGE != s.offset % PAGE {
            return Err(Malformed.into());
        }
        if s.memsz == 0 {
            continue;
        }
        if s.address < bounds.start
            || s.address
                .checked_add(s.memsz)
                .filter(|&end| end <= bounds.end)
                .is_none()
        {
            return Err(Malformed.into());
        }
        let start = s.start();
        let end = s.end();
        if reserved.iter().any(|&(a, b)| start < b && a < end) {
            return Err(Malformed.into());
        }
        sink(s)?;
        loads += 1;
        entry |= s.flags & 1 != 0 && image_entry >= s.address && image_entry < s.address + s.memsz;
    }
    if loads == 0 || !entry {
        return Err(Malformed.into());
    }
    Ok(image_entry)
}
fn header(h: &[u8; 56]) -> (u32, Segment, u64) {
    (
        u32(h, 0),
        Segment {
            flags: u32(h, 4),
            offset: u64(h, 8),
            address: u64(h, 16),
            filesz: u64(h, 32),
            memsz: u64(h, 40),
        },
        u64(h, 48),
    )
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    struct Image {
        entry: u64,
        segments: std::vec::Vec<Segment>,
    }
    impl Image {
        fn parse<R: Reader + ?Sized>(bytes: &R, reserved: &[(u64, u64)]) -> Result<Self, Error> {
            let mut segments = std::vec::Vec::new();
            let entry = scan(bytes, reserved, |s| {
                segments.push(s);
                Ok(())
            })?;
            segments.sort_unstable_by_key(|s| s.start());
            if segments.windows(2).any(|w| w[0].end() > w[1].start()) {
                return Err(Error::Malformed);
            }
            Ok(Self { entry, segments })
        }
        fn segments(&self) -> impl Iterator<Item = Segment> + '_ {
            self.segments.iter().copied()
        }
    }
    fn fixture() -> [u8; 512] {
        let mut b = [0; 512];
        b[..9].copy_from_slice(b"\x7fELF\x02\x01\x01\x00\x00");
        b[16..18].copy_from_slice(&2u16.to_le_bytes());
        b[18..20].copy_from_slice(&62u16.to_le_bytes());
        b[20..24].copy_from_slice(&1u32.to_le_bytes());
        set(&mut b, 24, 0x400100);
        set(&mut b, 32, 64);
        b[52..54].copy_from_slice(&64u16.to_le_bytes());
        b[54..56].copy_from_slice(&56u16.to_le_bytes());
        b[56..58].copy_from_slice(&1u16.to_le_bytes());
        b[64..68].copy_from_slice(&1u32.to_le_bytes());
        b[68..72].copy_from_slice(&5u32.to_le_bytes());
        set(&mut b, 72, 0);
        set(&mut b, 80, 0x400000);
        set(&mut b, 96, 512);
        set(&mut b, 104, 8192);
        set(&mut b, 112, 4096);
        b
    }
    fn set(b: &mut [u8], at: usize, v: u64) {
        b[at..at + 8].copy_from_slice(&v.to_le_bytes());
    }
    fn rejects(b: &[u8]) {
        assert!(Image::parse(b, &[]).is_err());
    }
    #[test]
    fn valid_entry_bss_and_reservations() {
        let b = fixture();
        let i = Image::parse(b.as_slice(), &[]).unwrap();
        assert_eq!(i.entry, 0x400100);
        assert_eq!(i.segments().next().unwrap().end(), 0x402000);
        assert!(Image::parse(b.as_slice(), &[(0x401000, 0x402000)]).is_err());
        assert!(Image::parse(b.as_slice(), &[(0x402000, 0x403000)]).is_ok());
    }
    #[test]
    fn malformed_extents_addresses_and_alignment() {
        for (at, v) in [
            (32, u64::MAX),
            (72, u64::MAX),
            (96, 513),
            (104, 1),
            (80, u64::MAX),
            (80, 0),
            (80, USER_END - 4096),
            (112, 3),
            (72, 1),
            (24, 0x402000),
            (24, 0),
        ] {
            let mut b = fixture();
            set(&mut b, at, v);
            rejects(&b);
        }
        for n in [0, 1, 63, 64, 119, 511] {
            rejects(&fixture()[..n]);
        }
        let mut b = fixture();
        b[0] = 0;
        rejects(&b);
        b = fixture();
        b[52] = 0;
        rejects(&b);
        b = fixture();
        b[54] = 0;
        rejects(&b);
    }
    #[test]
    fn unsupported_runtime_features_and_permissions() {
        for kind in [2u32, 3, 0x6474e553] {
            let mut b = fixture();
            b[64..68].copy_from_slice(&kind.to_le_bytes());
            rejects(&b);
        }
        for flags in [0u32, 1, 2, 3, 7, 13] {
            let mut b = fixture();
            b[68..72].copy_from_slice(&flags.to_le_bytes());
            rejects(&b);
        }
        for (at, val) in [(4, 1), (5, 2), (6, 0), (7, 3), (16, 3), (18, 3), (48, 1)] {
            let mut b = fixture();
            b[at] = val;
            rejects(&b);
        }
        let mut b = fixture();
        b[56..58].copy_from_slice(&0xffffu16.to_le_bytes());
        rejects(&b);
    }
    #[test]
    fn tls_template_creates_no_mapping_and_cannot_supply_entry() {
        let mut b = fixture();
        b[56] = 2;
        b[120..124].copy_from_slice(&7u32.to_le_bytes());
        b[124..128].copy_from_slice(&4u32.to_le_bytes());
        set(&mut b, 128, 0x100);
        set(&mut b, 136, 0x400100);
        set(&mut b, 152, 16);
        set(&mut b, 160, 32);
        set(&mut b, 168, 16);
        let layout = Image::parse(&b[..], &[]).unwrap();
        assert_eq!(layout.segments().count(), 1);
        b[64..68].copy_from_slice(&7u32.to_le_bytes());
        rejects(&b);
    }
    #[test]
    fn page_overlap_and_executable_entry() {
        let mut b = fixture();
        b[56] = 2;
        let h: [u8; 56] = b[64..120].try_into().unwrap();
        b[120..176].copy_from_slice(&h);
        rejects(&b);
        set(&mut b, 136, 0x401000);
        rejects(&b);
        set(&mut b, 136, 0x402000);
        assert!(Image::parse(b.as_slice(), &[]).is_ok());
        b[68] = 4;
        set(&mut b, 24, 0x400100);
        rejects(&b);
        set(&mut b, 24, 0x402100);
        assert!(Image::parse(b.as_slice(), &[]).is_ok());
    }

    #[test]
    fn sequential_headers_scale_with_count_and_offset() {
        use core::cell::Cell;
        struct Counted {
            bytes: std::vec::Vec<u8>,
            reads: Cell<usize>,
            previous: Cell<usize>,
        }
        impl Reader for Counted {
            fn len(&self) -> usize {
                self.bytes.len()
            }
            fn read(&self, at: usize, dst: &mut [u8]) {
                assert!(at >= self.previous.get());
                self.previous.set(at);
                self.reads.set(self.reads.get() + 1);
                dst.copy_from_slice(&self.bytes[at..at + dst.len()]);
            }
        }
        for offset in [64usize, 4096, 1024 * 1024] {
            for count in [64usize, 128, 256, 512, 1024] {
                let mut bytes = std::vec![0;offset+count*56];
                bytes[..64].copy_from_slice(&fixture()[..64]);
                set(&mut bytes, 32, offset as u64);
                bytes[56..58].copy_from_slice(&(count as u16).to_le_bytes());
                for i in 0..count {
                    let at = offset + i * 56;
                    bytes[at..at + 56].copy_from_slice(&fixture()[64..120]);
                    set(&mut bytes, at + 16, 0x400000 + (i as u64) * 8192);
                    set(&mut bytes, at + 32, 0);
                }
                let reader = Counted {
                    bytes,
                    reads: Cell::new(0),
                    previous: Cell::new(0),
                };
                assert!(Image::parse(&reader, &[]).is_ok());
                assert_eq!(reader.reads.get(), count + 1);
            }
        }
    }
}
