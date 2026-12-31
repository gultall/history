//! Discovery for removable media with an MBR or a filesystem at sector zero.
//! Only GPT participates in partition editing and installation.
use super::{fat_signature, gpt};
use crate::{block::Device, heap::Owned};
use gultall_core::block::BlockError;

pub(super) struct Layout {
    entries: Option<Owned<Entry>>,
    pub(super) whole: bool,
}

struct Entry {
    part: gpt::Partition,
    table_sector: u64,
    next: Option<Owned<Self>>,
}

impl Layout {
    pub(super) fn partitions(&self) -> impl Iterator<Item = gpt::Partition> + Clone {
        self.entries().map(|entry| entry.part)
    }

    fn entries(&self) -> impl Iterator<Item = &Entry> + Clone {
        core::iter::successors(self.entries.as_deref(), |entry| entry.next.as_deref())
    }

    fn insert(
        &mut self,
        index: u32,
        kind: gpt::Guid,
        first: u64,
        last: u64,
        table_sector: u64,
    ) -> Result<(), BlockError> {
        if self.entries().any(|entry| {
            let part = entry.part;
            (part.first <= last && first <= part.last)
                || (entry.table_sector != 0 && (first..=last).contains(&entry.table_sector))
                || (table_sector != 0 && (part.first..=part.last).contains(&table_sector))
                || (table_sector != 0 && entry.table_sector == table_sector)
        }) {
            return Err(BlockError::InvalidRange);
        }
        let mut entry = Owned::new(Entry {
            part: gpt::Partition {
                index,
                kind,
                id: gpt::Guid::legacy(index, first),
                first,
                last,
            },
            table_sector,
            next: None,
        })
        .map_err(|_| BlockError::Exhausted)?;
        entry.next = self.entries.take();
        self.entries = Some(entry);
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Record {
    kind: u8,
    start: u64,
    count: u64,
}

impl Record {
    fn read(raw: &[u8]) -> Result<Option<Self>, BlockError> {
        if raw == [0; 16] {
            return Ok(None);
        }
        let record = Self {
            kind: raw[4],
            start: u64::from(u32::from_le_bytes(raw[8..12].try_into().unwrap())),
            count: u64::from(u32::from_le_bytes(raw[12..16].try_into().unwrap())),
        };
        if !matches!(raw[0], 0 | 0x80) || record.kind == 0 || record.start == 0 || record.count == 0
        {
            return Err(BlockError::InvalidRange);
        }
        Ok(Some(record))
    }

    fn extended(self) -> bool {
        matches!(self.kind, 0x05 | 0x0f | 0x85)
    }

    fn range(self, origin: u64, end: u64) -> Result<(u64, u64), BlockError> {
        let first = origin.checked_add(self.start).ok_or(BlockError::Overflow)?;
        let last = first
            .checked_add(self.count - 1)
            .ok_or(BlockError::Overflow)?;
        if last >= end {
            return Err(BlockError::InvalidRange);
        }
        Ok((first, last))
    }

    fn media_kind(self) -> gpt::Guid {
        if self.kind == 0x83 {
            gpt::LINUX
        } else {
            gpt::Guid::UNKNOWN
        }
    }
}

fn records(sector: &[u8]) -> Result<[Option<Record>; 4], BlockError> {
    let mut records = [None; 4];
    for (record, raw) in records.iter_mut().zip(sector[446..510].as_chunks::<16>().0) {
        *record = Record::read(raw)?;
    }
    Ok(records)
}

fn extended(
    disk: &dyn Device,
    first: u64,
    last: u64,
    layout: &mut Layout,
) -> Result<(), BlockError> {
    let mut table = first;
    let mut index = 5u32;
    let mut sector = [0; 512];
    loop {
        disk.read(table, &mut sector)?;
        if sector[510..] != [0x55, 0xaa] {
            return Err(BlockError::InvalidRange);
        }
        let [Some(part), link, None, None] = records(&sector)? else {
            return Err(BlockError::InvalidRange);
        };
        if part.extended() || part.kind == 0xee {
            return Err(BlockError::InvalidRange);
        }
        let (start, stop) = part.range(table, last + 1)?;
        layout.insert(index, part.media_kind(), start, stop, table)?;
        let Some(link) = link.filter(|link| link.extended()) else {
            return if link.is_none() {
                Ok(())
            } else {
                Err(BlockError::InvalidRange)
            };
        };
        (table, _) = link.range(first, last + 1)?;
        if layout.entries().any(|entry| {
            entry.table_sector == table || (entry.part.first..=entry.part.last).contains(&table)
        }) {
            return Err(BlockError::InvalidRange);
        }
        index = index.checked_add(1).ok_or(BlockError::Overflow)?;
    }
}

pub(super) fn discover(disk: &dyn Device) -> Result<Option<Layout>, BlockError> {
    let geometry = disk.geometry();
    if geometry.blocks == 0 || !(512..=4096).contains(&geometry.logical_size) {
        return Ok(None);
    }
    let bytes = geometry.logical_size as usize;
    let mut sector = Owned::<[u8; 4096]>::array_init(|| 0).map_err(|_| BlockError::Exhausted)?;
    disk.read(0, &mut sector[..bytes])?;
    let signed = sector[510..512] == [0x55, 0xaa];
    // A protective or hybrid MBR never grants access to a corrupt GPT.
    if signed
        && sector[446..510]
            .as_chunks::<16>()
            .0
            .iter()
            .any(|row| row[4] == 0xee && row[8..12] == [1, 0, 0, 0] && row[12..16] != [0; 4])
    {
        return Ok(None);
    }
    let mut layout = Layout {
        entries: None,
        whole: false,
    };
    if fat_signature(&sector[..bytes]) {
        layout.whole = true;
        layout.insert(1, gpt::Guid::UNKNOWN, 0, geometry.blocks - 1, 0)?;
        return Ok(Some(layout));
    }
    if signed && bytes == 512 && sector[446..510] != [0; 64] {
        let mut container: Option<(u64, u64)> = None;
        for (index, record) in records(&sector[..512])?.into_iter().enumerate() {
            let Some(record) = record else { continue };
            let (first, last) = record.range(0, geometry.blocks)?;
            if record.extended() {
                if container.replace((first, last)).is_some() {
                    return Err(BlockError::InvalidRange);
                }
            } else {
                layout.insert(index as u32 + 1, record.media_kind(), first, last, 0)?;
            }
        }
        if let Some((first, last)) = container {
            if layout
                .entries()
                .any(|entry| entry.part.first <= last && first <= entry.part.last)
            {
                return Err(BlockError::InvalidRange);
            }
            extended(disk, first, last, &mut layout)?;
        }
        return Ok(Some(layout));
    }
    // ext4 stores its superblock at byte 1024 and magic at offset 56.
    let lba = 1080 / bytes;
    if (lba as u64) < geometry.blocks {
        if lba != 0 {
            disk.read(lba as u64, &mut sector[..bytes])?;
        }
        let at = 1080 % bytes;
        if sector[at..at + 2] == [0x53, 0xef] {
            layout.whole = true;
            layout.insert(1, gpt::LINUX, 0, geometry.blocks - 1, 0)?;
            return Ok(Some(layout));
        }
    }
    Ok(None)
}
