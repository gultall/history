//! Firmware PCI Express configuration allocations from an ACPI MCFG.
use core::ops::Range;

use crate::Error;

const HEADER_SIZE: usize = 44;
const ENTRY_SIZE: usize = 16;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Allocation {
    pub segment: u16,
    pub first_bus: u8,
    pub last_bus: u8,
    start: u64,
    end: u64,
}

impl Allocation {
    pub fn physical(self) -> Range<u64> {
        self.start..self.end
    }

    pub fn buses(self) -> core::ops::RangeInclusive<u8> {
        self.first_bus..=self.last_bus
    }

    fn parse(entry: &[u8; ENTRY_SIZE]) -> Result<Self, Error> {
        let base = u64::from_le_bytes(entry[..8].try_into().unwrap());
        let first_bus = entry[10];
        let last_bus = entry[11];
        if base == 0
            || !base.is_multiple_of(1 << 20)
            || first_bus > last_bus
            || entry[12..] != [0; 4]
        {
            return Err(Error::Invalid);
        }
        // MCFG encodes the address corresponding to bus zero, even when
        // the allocation only decodes a later range of bus numbers.
        let end = base
            .checked_add((u64::from(last_bus) + 1) << 20)
            .ok_or(Error::Invalid)?;
        Ok(Self {
            segment: u16::from_le_bytes(entry[8..10].try_into().unwrap()),
            first_bus,
            last_bus,
            start: base + (u64::from(first_bus) << 20),
            end,
        })
    }
}

/// Validate the allocation descriptors in an MCFG whose SDT checksum has
/// already been verified by the ACPI table walker.
pub fn allocations(table: &[u8]) -> Result<impl Iterator<Item = Allocation> + '_, Error> {
    let (entries, remainder) = table
        .get(HEADER_SIZE..)
        .ok_or(Error::Invalid)?
        .as_chunks::<ENTRY_SIZE>();
    if &table[..4] != b"MCFG"
        || u32::from_le_bytes(table[4..8].try_into().unwrap()) as usize != table.len()
        || table[36..HEADER_SIZE] != [0; 8]
        || entries.is_empty()
        || !remainder.is_empty()
    {
        return Err(Error::Invalid);
    }

    for (index, entry) in entries.iter().enumerate() {
        let allocation = Allocation::parse(entry)?;
        for previous in &entries[..index] {
            let previous = Allocation::parse(previous)?;
            if super::overlaps(&allocation.physical(), &previous.physical())
                || (allocation.segment == previous.segment
                    && allocation.first_bus <= previous.last_bus
                    && previous.first_bus <= allocation.last_bus)
            {
                return Err(Error::Invalid);
            }
        }
    }
    Ok(entries
        .iter()
        .map(|entry| Allocation::parse(entry).unwrap()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(descriptors: &[(u64, u16, u8, u8)]) -> [u8; HEADER_SIZE + 2 * ENTRY_SIZE] {
        let mut table = [0; HEADER_SIZE + 2 * ENTRY_SIZE];
        let length = table.len() as u32;
        table[..4].copy_from_slice(b"MCFG");
        table[4..8].copy_from_slice(&length.to_le_bytes());
        let (entries, _) = table[HEADER_SIZE..].as_chunks_mut::<ENTRY_SIZE>();
        for (dst, &(base, segment, first, last)) in entries.iter_mut().zip(descriptors) {
            dst[..8].copy_from_slice(&base.to_le_bytes());
            dst[8..10].copy_from_slice(&segment.to_le_bytes());
            dst[10] = first;
            dst[11] = last;
        }
        table
    }

    #[test]
    fn finds_multiple_segments_and_nonzero_start_buses() {
        let table = table(&[(0xe000_0000, 0, 0, 31), (0x1_0000_0000, 1, 64, 255)]);
        let mut ranges = allocations(&table).unwrap();
        assert_eq!(ranges.next().unwrap().physical(), 0xe000_0000..0xe200_0000);
        let second = ranges.next().unwrap();
        assert_eq!(second.segment, 1);
        assert_eq!(second.buses(), 64..=255);
        assert_eq!(second.physical(), 0x1_0400_0000..0x1_1000_0000);
        assert_eq!(ranges.next(), None);
    }

    #[test]
    fn rejects_aliases_bad_ranges_and_truncated_entries() {
        for descriptors in [
            [(0xe000_0000, 0, 0, 64), (0xf000_0000, 0, 64, 65)],
            [(0xe000_0000, 0, 0, 64), (0xe000_0000, 1, 64, 65)],
            [(0xe000_0000, 0, 0, 64), (0xf000_0000, 1, 65, 64)],
            [(0xe000_0000, 0, 0, 64), (0xffff_ffff_fff0_0000, 1, 0, 0)],
        ] {
            assert!(allocations(&table(&descriptors)).is_err());
        }
        let mut table = table(&[(0xe000_0000, 0, 0, 63), (0xe000_0000, 0, 64, 255)]);
        assert_eq!(allocations(&table).unwrap().count(), 2);
        assert!(allocations(&table[..table.len() - 1]).is_err());
        table[40] = 1;
        assert!(allocations(&table).is_err());
    }
}
