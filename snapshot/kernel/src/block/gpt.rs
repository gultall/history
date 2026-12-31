//! Boot GPT profile. Only 512-byte logical sectors and the standard 16 KiB
//! entry array are supported.
use super::{Device, Span};
use core::fmt;
use gultall_core::block::BlockError;
use gultall_core::block::Geometry;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) struct Guid([u8; 16]);

impl Guid {
    #[cfg(not(feature = "qualification"))]
    pub(super) const UNKNOWN: Self = Self([0; 16]);

    // This identity lives only under the checked attachment and layout.
    #[cfg(not(feature = "qualification"))]
    pub(super) fn legacy(index: u32, first: u64) -> Self {
        let mut bytes = [0; 16];
        bytes[..8].copy_from_slice(&first.to_le_bytes());
        bytes[8..12].copy_from_slice(&index.to_le_bytes());
        Self(bytes)
    }

    pub(crate) fn bytes(self) -> [u8; 16] {
        self.0
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn random() -> Result<Self, BlockError> {
        let mut bytes = crate::arch::hardware_entropy().map_err(|error| match error {
            crate::arch::EntropyError::Unsupported => BlockError::Unsupported,
            crate::arch::EntropyError::Unavailable => BlockError::Io,
        })?;
        bytes[7] = (bytes[7] & 15) | 0x40;
        bytes[8] = (bytes[8] & 63) | 0x80;
        Ok(Self(bytes))
    }

    pub(crate) fn parse(text: &[u8]) -> Option<Self> {
        if text.len() != 36 {
            return None;
        }
        let mut raw = [0; 16];
        let mut at = 0;
        for byte in &mut raw {
            if matches!(at, 8 | 13 | 18 | 23) {
                if text[at] != b'-' {
                    return None;
                }
                at += 1;
            }
            let hex = |b| char::from(b).to_digit(16).map(|n| n as u8);
            *byte = hex(text[at])? << 4 | hex(text[at + 1])?;
            at += 2;
        }
        raw[..4].reverse();
        raw[4..6].reverse();
        raw[6..8].reverse();
        (raw != [0; 16]).then_some(Self(raw))
    }
}

impl fmt::Display for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c, d, e, g, h, i, j, k, l, m, n, o, p, q] = self.0;
        write!(
            f,
            "{d:02x}{c:02x}{b:02x}{a:02x}-{g:02x}{e:02x}-{i:02x}{h:02x}-{j:02x}{k:02x}-{l:02x}{m:02x}{n:02x}{o:02x}{p:02x}{q:02x}"
        )
    }
}

pub(crate) const LINUX: Guid = Guid([
    0xaf, 0x3d, 0xc6, 0x0f, 0x83, 0x84, 0x72, 0x47, 0x8e, 0x79, 0x3d, 0x69, 0xd8, 0x47, 0x7d, 0xe4,
]);

#[cfg(not(feature = "qualification"))]
pub(crate) const ESP: Guid = Guid([
    0x28, 0x73, 0x2a, 0xc1, 0x1f, 0xf8, 0xd2, 0x11, 0xba, 0x4b, 0x00, 0xa0, 0xc9, 0x3e, 0xc9, 0x3b,
]);

const TABLE_SECTORS: u64 = 32;
pub(crate) const ENTRY_COUNT: usize = 128;
#[cfg(not(feature = "qualification"))]
pub(crate) const ALIGNMENT_BYTES: u64 = 1024 * 1024;
fn crc32(mut crc: u32, bytes: &[u8]) -> u32 {
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    crc
}
fn word(raw: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(raw[at..at + 4].try_into().unwrap())
}
fn long(raw: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(raw[at..at + 8].try_into().unwrap())
}

#[cfg_attr(feature = "qualification", allow(dead_code))]
struct Header {
    disk: Guid,
    first: u64,
    last: u64,
    table_crc: u32,
    backup: u64,
}

fn header(raw: &[u8; 512], geometry: Geometry) -> Option<Header> {
    let size = word(raw, 12) as usize;
    if geometry.logical_size != 512
        || &raw[..8] != b"EFI PART"
        || word(raw, 8) != 0x10000
        || !(92..=512).contains(&size)
        || word(raw, 20) != 0
        || long(raw, 24) != 1
        || long(raw, 72) != 2
        || word(raw, 80) != 128
        || word(raw, 84) != 128
    {
        return None;
    }
    let crc = crc32(crc32(crc32(u32::MAX, &raw[..16]), &[0; 4]), &raw[20..size]);
    let first = long(raw, 40);
    let last = long(raw, 48);
    let backup = long(raw, 32);
    let disk = Guid(raw[56..72].try_into().unwrap());
    if !crc != word(raw, 16)
        || first < 2 + TABLE_SECTORS
        || last < first
        || backup >= geometry.blocks
        || backup.saturating_sub(TABLE_SECTORS) <= last
        || disk.0 == [0; 16]
    {
        return None;
    }
    Some(Header {
        disk,
        first,
        last,
        table_crc: word(raw, 88),
        backup,
    })
}

/// A USB probe uses the checksummed primary header to select the boot disk.
/// Full entry-array validation still happens before mounting any partition.
pub(crate) fn disk_matches(raw: &[u8; 512], geometry: Geometry, disk: Guid) -> bool {
    header(raw, geometry).is_some_and(|gpt| gpt.disk == disk)
}

pub(crate) enum SelectionError {
    Io(BlockError),
    InvalidTable,
    WrongDisk,
    PartitionAbsent,
    Ambiguous,
}

impl fmt::Debug for SelectionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "GPT I/O: {error:?}"),
            Self::InvalidTable => f.write_str("invalid or unsupported GPT"),
            Self::WrongDisk => f.write_str("GPT disk identity mismatch"),
            Self::PartitionAbsent => f.write_str("partition absent"),
            Self::Ambiguous => {
                f.write_str("multiple devices match the GPT disk and partition identities")
            }
        }
    }
}

pub(crate) const TABLE_BYTES: usize = ENTRY_COUNT * 128;
pub(crate) type Table = [crate::heap::Allocation; 4];

pub(crate) fn allocate_table() -> Result<Table, BlockError> {
    let page = || crate::heap::Allocation::new(4096, 1).map_err(|_| BlockError::Exhausted);
    Ok([page()?, page()?, page()?, page()?])
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn empty_bounds(geometry: Geometry) -> Result<(u64, u64), BlockError> {
    let first = 2 + TABLE_SECTORS;
    let last = geometry
        .blocks
        .checked_sub(2 + TABLE_SECTORS)
        .ok_or(BlockError::Unsupported)?;
    if geometry.logical_size != 512 || last < first {
        return Err(BlockError::Unsupported);
    }
    Ok((first, last))
}

pub(crate) struct Map {
    header: Header,
    primary: [u8; 512],
    alternate: [u8; 512],
    table: Table,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) struct Partition {
    pub(crate) index: u32,
    pub(crate) kind: Guid,
    pub(crate) id: Guid,
    pub(crate) first: u64,
    pub(crate) last: u64,
}

impl Map {
    pub(crate) fn id(&self) -> Guid {
        self.header.disk
    }

    pub(crate) fn usable(&self) -> (u64, u64) {
        (self.header.first, self.header.last)
    }

    pub(crate) fn pages(&self) -> impl Iterator<Item = &[u8]> {
        self.table.iter().map(|page| page.as_slice())
    }

    fn valid_partitions(&self) -> bool {
        self.partitions().all(|part| {
            part.first >= self.header.first
                && part.last <= self.header.last
                && part.first <= part.last
                && part.id.0 != [0; 16]
                && !self.partitions().any(|other| {
                    other.index != part.index
                        && (other.id == part.id
                            || (other.first <= part.last && other.last >= part.first))
                })
        })
    }

    /// Validate a complete proposed entry array before retiring the old map.
    /// Entries with a zero PARTUUID request a new identity. The caller supplies
    /// only GPT entries, never header geometry or arbitrary write addresses.
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn edit(
        &mut self,
        mut proposed: Table,
        logical_size: u32,
    ) -> Result<(), BlockError> {
        let alignment = ALIGNMENT_BYTES / u64::from(logical_size);
        for (page, before) in proposed.iter_mut().zip(self.pages()) {
            for (entry, old) in page
                .as_mut_slice()
                .as_chunks_mut::<128>()
                .0
                .iter_mut()
                .zip(before.as_chunks::<128>().0)
            {
                if entry == old {
                    continue;
                }
                if entry[..16] == [0; 16] {
                    if *entry != [0; 128] {
                        return Err(BlockError::InvalidRange);
                    }
                    continue;
                }
                let first = long(entry, 32);
                let same_start = old[..16] != [0; 16] && first == long(old, 32);
                let same_id = entry[16..32] == old[16..32];
                if (!same_start && (!first.is_multiple_of(alignment) || entry[48..56] != [0; 8]))
                    || (same_start
                        && entry[48..56] != old[48..56]
                        && (same_id || entry[48..56] != [0; 8]))
                {
                    return Err(BlockError::InvalidRange);
                }
                if entry[16..32] == [0; 16] {
                    let id = Guid::random()?;
                    if id == self.id() || self.partitions().any(|part| part.id == id) {
                        return Err(BlockError::Io);
                    }
                    entry[16..32].copy_from_slice(&id.0);
                } else {
                    let id = Guid(entry[16..32].try_into().unwrap());
                    if (id == self.id() && !same_id)
                        || (self.partitions().any(|part| part.id == id)
                            && (!same_start || !same_id))
                    {
                        return Err(BlockError::InvalidRange);
                    }
                }
            }
        }
        self.table = proposed;
        if !self.valid_partitions() {
            return Err(BlockError::InvalidRange);
        }
        self.checksum();
        Ok(())
    }

    /// Compare two fully verified maps, including opaque fields of existing
    /// entries and headers that partition enumeration does not expose.
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.primary == other.primary
            && self.alternate == other.alternate
            && self
                .table
                .iter()
                .zip(&other.table)
                .all(|(left, right)| left.as_slice() == right.as_slice())
    }

    /// Prepare an append-only edit off disk. Existing entries, including their
    /// ordinals, GUIDs, types, names and attributes, remain byte-for-byte intact.
    /// Each input is an aligned start LBA followed by a logical block count.
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn append(
        &mut self,
        ranges: &[[u8; 16]],
        logical_size: u32,
    ) -> Result<(), BlockError> {
        let alignment = ALIGNMENT_BYTES / u64::from(logical_size);
        for range in ranges {
            let first = long(range, 0);
            let count = long(range, 8);
            if count == 0 || !first.is_multiple_of(alignment) {
                return Err(BlockError::InvalidRange);
            }
            let last = first.checked_add(count - 1).ok_or(BlockError::Overflow)?;
            if first < self.header.first
                || last > self.header.last
                || self
                    .partitions()
                    .any(|part| part.first <= last && part.last >= first)
            {
                return Err(BlockError::InvalidRange);
            }
            let id = Guid::random()?;
            if id == self.id() || self.partitions().any(|part| part.id == id) {
                return Err(BlockError::Io);
            }
            let entry = self
                .table
                .iter_mut()
                .flat_map(|page| page.as_mut_slice().as_chunks_mut::<128>().0)
                .find(|entry| entry[..16] == [0; 16])
                .ok_or(BlockError::InvalidRange)?;
            entry.fill(0);
            entry[..16].copy_from_slice(&LINUX.0);
            entry[16..32].copy_from_slice(&id.0);
            entry[32..40].copy_from_slice(&first.to_le_bytes());
            entry[40..48].copy_from_slice(&last.to_le_bytes());
        }
        self.checksum();
        Ok(())
    }

    fn checksum(&mut self) {
        self.header.table_crc = !self
            .table
            .iter()
            .fold(u32::MAX, |crc, page| crc32(crc, page.as_slice()));
        for raw in [&mut self.primary, &mut self.alternate] {
            let size = word(raw, 12) as usize;
            raw[16..20].fill(0);
            raw[88..92].copy_from_slice(&self.header.table_crc.to_le_bytes());
            let crc = !crc32(u32::MAX, &raw[..size]);
            raw[16..20].copy_from_slice(&crc.to_le_bytes());
        }
    }

    /// The caller holds the disk gate and has retired its old partition nodes.
    /// Flush the alternate before touching the primary. Failure can leave
    /// differing copies. The caller must verify readback before publishing.
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn write_update(&self, disk: &dyn Device) -> Result<(), BlockError> {
        for (lba, raw) in [(self.header.backup, &self.alternate), (1, &self.primary)] {
            let table = long(raw, 72);
            for (index, page) in self.table.iter().enumerate() {
                disk.write(table + 8 * index as u64, page.as_slice())
                    .map_err(super::WriteError::cause)?;
            }
            disk.write(lba, raw).map_err(super::WriteError::cause)?;
            disk.flush()?;
        }
        Ok(())
    }

    pub(crate) fn partitions(&self) -> impl Iterator<Item = Partition> + Clone {
        self.table
            .iter()
            .flat_map(|page| page.as_slice().as_chunks::<128>().0)
            .enumerate()
            .filter(|(_, entry)| entry[..16] != [0; 16])
            .map(|(index, entry)| Partition {
                index: index as u32 + 1,
                kind: Guid(entry[..16].try_into().unwrap()),
                id: Guid(entry[16..32].try_into().unwrap()),
                first: long(entry, 32),
                last: long(entry, 40),
            })
    }
}

impl Partition {
    pub(crate) fn span(&self, disk: &'static dyn Device) -> Span {
        self.owned_span(super::DeviceRef::Boot(disk))
    }

    pub(super) fn owned_span(&self, disk: super::DeviceRef) -> Span {
        let geometry = Geometry {
            blocks: self.last - self.first + 1,
            ..disk.geometry()
        };
        Span {
            disk,
            first: self.first,
            read_only: false,
            geometry,
        }
    }
}

pub(crate) fn read_map(disk: &dyn Device) -> Result<Map, SelectionError> {
    let geometry = disk.geometry();
    if geometry.logical_size != 512 {
        return Err(SelectionError::InvalidTable);
    }
    let mut raw = [0; 512];
    disk.read(1, &mut raw).map_err(SelectionError::Io)?;
    let header = header(&raw, geometry).ok_or(SelectionError::InvalidTable)?;
    let primary = raw;
    disk.read(0, &mut raw).map_err(SelectionError::Io)?;
    if raw[510..] != [0x55, 0xaa]
        || raw[446] != 0
        || raw[450] != 0xee
        || word(&raw, 454) != 1
        || u64::from(word(&raw, 458)) != header.backup.min(u64::from(u32::MAX))
        || raw[462..510] != [0; 48]
    {
        return Err(SelectionError::InvalidTable);
    }
    let mut table = allocate_table().map_err(SelectionError::Io)?;
    let mut crc = u32::MAX;
    for (index, page) in table.iter_mut().enumerate() {
        let bytes = page.as_mut_slice();
        disk.read(2 + 8 * index as u64, bytes)
            .map_err(SelectionError::Io)?;
        crc = crc32(crc, bytes);
    }
    if !crc != header.table_crc {
        return Err(SelectionError::InvalidTable);
    }
    let map = Map {
        header,
        primary,
        alternate: [0; 512],
        table,
    };
    if !map.valid_partitions() {
        return Err(SelectionError::InvalidTable);
    }
    Ok(map)
}

/// Require the alternate GPT and its entry array to match the primary.
#[cfg(not(feature = "qualification"))]
pub(crate) fn read_verified(disk: &dyn Device) -> Result<Map, SelectionError> {
    let mut map = read_map(disk)?;
    let hdr = &map.header;
    let mut raw = [0; 512];
    disk.read(hdr.backup, &mut raw)
        .map_err(SelectionError::Io)?;
    let size = word(&raw, 12) as usize;
    if &raw[..8] != b"EFI PART"
        || word(&raw, 8) != 0x10000
        || !(92..=512).contains(&size)
        || word(&raw, 20) != 0
        || long(&raw, 24) != hdr.backup
        || long(&raw, 32) != 1
        || long(&raw, 40) != hdr.first
        || long(&raw, 48) != hdr.last
        || raw[56..72] != hdr.disk.0
        || long(&raw, 72) != hdr.backup - TABLE_SECTORS
        || word(&raw, 80) != 128
        || word(&raw, 84) != 128
        || word(&raw, 88) != hdr.table_crc
        || !crc32(crc32(crc32(u32::MAX, &raw[..16]), &[0; 4]), &raw[20..size]) != word(&raw, 16)
    {
        return Err(SelectionError::InvalidTable);
    }
    map.alternate = raw;
    for (index, page) in map.table.iter().enumerate() {
        for (sector, expected) in page.as_slice().as_chunks::<512>().0.iter().enumerate() {
            disk.read(
                hdr.backup - TABLE_SECTORS + 8 * index as u64 + sector as u64,
                &mut raw,
            )
            .map_err(SelectionError::Io)?;
            if &raw != expected {
                return Err(SelectionError::InvalidTable);
            }
        }
    }
    Ok(map)
}

/// Find a unique Linux partition in a checksummed, non-overlapping map.
pub(crate) fn partition(
    disk: &'static dyn Device,
    disk_id: Option<Guid>,
    part_id: Guid,
) -> Result<Span, SelectionError> {
    let map = read_map(disk)?;
    if disk_id.is_some_and(|id| id != map.id()) {
        return Err(SelectionError::WrongDisk);
    }
    let part = map
        .partitions()
        .find(|part| part.id == part_id)
        .ok_or(SelectionError::PartitionAbsent)?;
    if part.kind != LINUX {
        return Err(SelectionError::InvalidTable);
    }
    Ok(part.span(disk))
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn empty_map(geometry: Geometry) -> Result<Map, BlockError> {
    let (first, last) = empty_bounds(geometry)?;
    let backup = geometry.blocks - 1;
    let disk = Guid::random()?;
    let header = |own: u64, other: u64, table: u64| {
        let mut raw = [0u8; 512];
        raw[..8].copy_from_slice(b"EFI PART");
        raw[8..12].copy_from_slice(&0x10000u32.to_le_bytes());
        raw[12..16].copy_from_slice(&92u32.to_le_bytes());
        raw[24..32].copy_from_slice(&own.to_le_bytes());
        raw[32..40].copy_from_slice(&other.to_le_bytes());
        raw[40..48].copy_from_slice(&first.to_le_bytes());
        raw[48..56].copy_from_slice(&last.to_le_bytes());
        raw[56..72].copy_from_slice(&disk.0);
        raw[72..80].copy_from_slice(&table.to_le_bytes());
        raw[80..84].copy_from_slice(&(ENTRY_COUNT as u32).to_le_bytes());
        raw[84..88].copy_from_slice(&128u32.to_le_bytes());
        raw
    };
    Ok(Map {
        header: Header {
            disk,
            first,
            last,
            table_crc: 0,
            backup,
        },
        primary: header(1, backup, 2),
        alternate: header(backup, 1, backup - TABLE_SECTORS),
        table: allocate_table()?,
    })
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn write_mbr(disk: &dyn Device) -> Result<(), BlockError> {
    let backup = disk.geometry().blocks - 1;
    let mut mbr = [0; 512];
    mbr[447..450].copy_from_slice(&[0, 2, 0]);
    mbr[450..454].copy_from_slice(&[0xee, 0xff, 0xff, 0xff]);
    mbr[454..458].copy_from_slice(&1u32.to_le_bytes());
    mbr[458..462].copy_from_slice(&(backup.min(u64::from(u32::MAX)) as u32).to_le_bytes());
    mbr[510..].copy_from_slice(&[0x55, 0xaa]);
    disk.write(0, &mbr).map_err(super::WriteError::cause)?;
    disk.flush()
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn replace(disk: &dyn Device) -> Result<(), BlockError> {
    let geometry = disk.geometry();
    let mut map = empty_map(geometry)?;
    let first = ALIGNMENT_BYTES / u64::from(geometry.logical_size);
    if map.header.last < first {
        return Err(BlockError::Unsupported);
    }
    let mut range = [0; 16];
    range[..8].copy_from_slice(&first.to_le_bytes());
    range[8..].copy_from_slice(&(map.header.last - first + 1).to_le_bytes());
    map.append(&[range], geometry.logical_size)?;
    map.write_update(disk)?;
    write_mbr(disk)
}
