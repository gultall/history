//! ACPI DMA Remapping Reporting (DMAR), independent of register mapping.
use crate::{Error, PAGE};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unit {
    pub segment: u16,
    pub include_all: bool,
    pub base: u64,
    pub register_bytes: u64,
}

pub struct Dmar<'a> {
    pub host_width: u16,
    pub flags: u8,
    records: &'a [u8],
}

fn word(bytes: &[u8]) -> u16 {
    u16::from_le_bytes([bytes[0], bytes[1]])
}

fn record(bytes: &[u8]) -> Result<(&[u8], &[u8]), Error> {
    let header = bytes.first_chunk::<4>().ok_or(Error::Invalid)?;
    let length = usize::from(word(&header[2..]));
    bytes
        .split_at_checked(length)
        .filter(|_| length >= header.len())
        .ok_or(Error::Invalid)
}

fn unit(bytes: &[u8]) -> Result<Unit, Error> {
    let header = bytes.first_chunk::<16>().ok_or(Error::Invalid)?;
    let base = u64::from_le_bytes(header[8..].try_into().unwrap());
    let register_bytes = PAGE << (header[5] & 0xf);
    if base == 0 || !base.is_multiple_of(register_bytes) {
        return Err(Error::Invalid);
    }
    let mut scopes = &bytes[16..];
    while !scopes.is_empty() {
        let header = scopes.first_chunk::<6>().ok_or(Error::Invalid)?;
        let length = usize::from(header[1]);
        if length < 8 || !length.is_multiple_of(2) {
            return Err(Error::Invalid);
        }
        scopes = scopes.get(length..).ok_or(Error::Invalid)?;
    }
    Ok(Unit {
        segment: word(&header[6..]),
        include_all: header[4] & 1 != 0,
        base,
        register_bytes,
    })
}

fn scopes_requester(
    mut scopes: &[u8],
    requester: u16,
    bridge: &mut impl FnMut(u16) -> Option<(u8, u8)>,
) -> Result<bool, Error> {
    let mut covered = false;
    while !scopes.is_empty() {
        let header = scopes.first_chunk::<6>().ok_or(Error::Invalid)?;
        let (scope, rest) = scopes
            .split_at_checked(usize::from(header[1]))
            .filter(|(scope, _)| scope.len() >= 8 && scope.len().is_multiple_of(2))
            .ok_or(Error::Invalid)?;
        scopes = rest;
        if !matches!(scope[0], 1 | 2) {
            continue;
        }
        let mut bus = scope[5];
        let mut path = scope[6..].as_chunks::<2>().0.iter().peekable();
        while let Some(&[device, function]) = path.next() {
            if device >= 32 || function >= 8 {
                return Err(Error::Invalid);
            }
            let id = (u16::from(bus) << 8) | (u16::from(device) << 3) | u16::from(function);
            if path.peek().is_none() && scope[0] == 1 {
                covered |= id == requester;
            } else {
                let Some((secondary, subordinate)) = bridge(id) else {
                    break;
                };
                if secondary <= bus || subordinate < secondary {
                    return Err(Error::Invalid);
                }
                if path.peek().is_none() {
                    covered |= (secondary..=subordinate).contains(&((requester >> 8) as u8));
                }
                bus = secondary;
            }
        }
    }
    Ok(covered)
}

impl<'a> Dmar<'a> {
    /// Validate the complete table and every record boundary before exposing
    /// any register address. Unknown records retain their type for policy checks.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        let header = bytes.first_chunk::<48>().ok_or(Error::Invalid)?;
        if &header[..4] != b"DMAR"
            || u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize != bytes.len()
        {
            return Err(Error::Invalid);
        }
        crate::acpi::checksum(bytes)?;
        let table = Self {
            host_width: u16::from(header[36]) + 1,
            flags: header[37],
            records: &bytes[48..],
        };
        let mut remaining = table.records;
        while !remaining.is_empty() {
            let (entry, rest) = record(remaining)?;
            if word(entry) == 0 {
                unit(entry)?;
            }
            remaining = rest;
        }
        Ok(table)
    }

    fn records(&self) -> impl Iterator<Item = &'a [u8]> {
        let mut remaining = self.records;
        core::iter::from_fn(move || {
            if remaining.is_empty() {
                return None;
            }
            let (entry, rest) = record(remaining).expect("validated DMAR record");
            remaining = rest;
            Some(entry)
        })
    }

    pub fn units(&self) -> impl Iterator<Item = Unit> {
        self.records()
            .filter(|entry| word(entry) == 0)
            .map(|entry| unit(entry).expect("validated DRHD"))
    }

    /// Select a unit by endpoint or subordinate hierarchy, with the
    /// segment's include-all unit as fallback. The topology callback resolves
    /// the secondary and subordinate buses of an enumerated PCI bridge.
    pub fn unit_for(
        &self,
        segment: u16,
        requester: u16,
        mut bridge: impl FnMut(u16) -> Option<(u8, u8)>,
    ) -> Result<Unit, Error> {
        let mut explicit = None;
        let mut fallback = None;
        for entry in self.records() {
            match word(entry) {
                0 => {
                    let unit = unit(entry)?;
                    if unit.segment != segment {
                        continue;
                    }
                    if unit.include_all && fallback.replace(unit).is_some() {
                        return Err(Error::Invalid);
                    }
                    if scopes_requester(&entry[16..], requester, &mut bridge)?
                        && explicit.replace(unit).is_some()
                    {
                        return Err(Error::Invalid);
                    }
                }
                // Reserved regions need a separate, firmware-owned identity
                // mapping policy. Refuse affected requesters until it exists.
                1 => {
                    let header = entry.first_chunk::<24>().ok_or(Error::Invalid)?;
                    if word(&header[6..]) == segment
                        && scopes_requester(&entry[24..], requester, &mut bridge)?
                    {
                        return Err(Error::Unsupported);
                    }
                }
                _ => {}
            }
        }
        explicit.or(fallback).ok_or(Error::Unsupported)
    }
}

/// VT-d FSTS bits indicating unit-wide fault-log loss or invalidation failure
/// (PFO, AFO, IQE, ICE, ITE), excluding per-record PPF (bit 1).
pub const FAULT_STATUS_UNIT_FAILURE: u32 = 1 | (1 << 2) | (1 << 4) | (1 << 5) | (1 << 6);

/// Decode the fault-recording register offset and entry count from VT-d CAP.
pub fn fault_records(capability: u64) -> (u64, u64) {
    let first = ((capability >> 24) & 0x3ff) * 16;
    let count = ((capability >> 40) & 0xff) + 1;
    (first, count)
}

/// Extract the 16-bit source requester ID from the upper qword of a VT-d
/// fault recording register when its valid (F) bit is set.
pub fn fault_source(upper: u64) -> Option<u16> {
    (upper & (1 << 63) != 0).then_some(upper as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(records: &[u8]) -> ([u8; 128], usize) {
        let mut table = [0u8; 128];
        let length = 48 + records.len();
        table[..4].copy_from_slice(b"DMAR");
        table[4..8].copy_from_slice(&(length as u32).to_le_bytes());
        table[36] = 38;
        table[37] = 5;
        table[48..length].copy_from_slice(records);
        table[9] = 0u8.wrapping_sub(table.iter().fold(0u8, |a, b| a.wrapping_add(*b)));
        (table, length)
    }

    const UNIT: [u8; 24] = [
        0, 0, 24, 0, 1, 0, 0, 0, 0, 0x10, 0xd9, 0xfe, 0, 0, 0, 0, 3, 8, 0, 0, 2, 0, 30, 7,
    ];

    #[test]
    fn select_segment_zero_catch_all() {
        let (bytes, length) = table(&UNIT);
        let dmar = Dmar::parse(&bytes[..length]).unwrap();
        assert_eq!(dmar.host_width, 39);
        assert_eq!(dmar.flags, 5);
        assert_eq!(
            dmar.unit_for(0, 0xa0, |_| None),
            Ok(Unit {
                segment: 0,
                include_all: true,
                base: 0xfed91000,
                register_bytes: PAGE
            })
        );
    }

    #[test]
    fn reject_bad_record_addresses_and_scopes() {
        for (index, bad) in [(2, 0), (2, 25), (8, 1), (17, 0), (17, 9)] {
            let mut record = UNIT;
            record[index] = bad;
            let (bytes, length) = table(&record);
            assert!(Dmar::parse(&bytes[..length]).is_err());
        }
        let (mut bytes, length) = table(&UNIT);
        bytes[10] ^= 1;
        assert!(Dmar::parse(&bytes[..length]).is_err());
    }

    #[test]
    fn require_exact_direct_scope_without_catch_all() {
        let mut scoped = UNIT;
        scoped[4] = 0;
        scoped[16] = 1;
        scoped[21] = 2;
        scoped[22] = 3;
        scoped[23] = 1;
        let (bytes, length) = table(&scoped);
        let dmar = Dmar::parse(&bytes[..length]).unwrap();
        assert!(dmar.unit_for(0, 0x219, |_| None).is_ok());
        assert_eq!(dmar.unit_for(0, 0x218, |_| None), Err(Error::Unsupported));
    }

    #[test]
    fn explicit_hierarchy_wins_and_fallback_covers_other_buses() {
        let mut records = [0; 48];
        records[..24].copy_from_slice(&UNIT);
        records[24..].copy_from_slice(&UNIT);
        records[28] = 0;
        records[33] = 0x20;
        records[40] = 2;
        records[46] = 2;
        records[47] = 0;
        let (bytes, length) = table(&records);
        let dmar = Dmar::parse(&bytes[..length]).unwrap();
        let bridge = |rid| (rid == 0x10).then_some((3, 5));
        assert_eq!(dmar.unit_for(0, 0x400, bridge).unwrap().base, 0xfed92000);
        assert_eq!(dmar.unit_for(0, 0x600, bridge).unwrap().base, 0xfed91000);
        records[28] = 1;
        let (bytes, length) = table(&records);
        assert_eq!(
            Dmar::parse(&bytes[..length])
                .unwrap()
                .unit_for(0, 0x400, bridge),
            Err(Error::Invalid)
        );
    }

    #[test]
    fn reject_reserved_region_only_for_affected_requester() {
        let mut records = [0; 56];
        records[..24].copy_from_slice(&UNIT);
        records[24..28].copy_from_slice(&[1, 0, 32, 0]);
        records[48..].copy_from_slice(&[1, 8, 0, 0, 0, 6, 0, 0]);
        let (bytes, length) = table(&records);
        let dmar = Dmar::parse(&bytes[..length]).unwrap();
        assert_eq!(dmar.unit_for(0, 0x600, |_| None), Err(Error::Unsupported));
        assert!(dmar.unit_for(0, 0x700, |_| None).is_ok());
    }

    #[test]
    fn decode_fault_recording_geometry_and_source() {
        let cap = (0x40u64 << 24) | (7u64 << 40);
        assert_eq!(fault_records(cap), (0x400, 8));
        let qemu_cap = 0x22u64 << 24;
        assert_eq!(fault_records(qemu_cap), (0x220, 1));
        assert_eq!(fault_source((1u64 << 63) | 0x00a0), Some(0x00a0));
        assert_eq!(fault_source(0x00a0), None);
        assert_ne!(FAULT_STATUS_UNIT_FAILURE & 1, 0);
        assert_eq!(FAULT_STATUS_UNIT_FAILURE & 2, 0);
    }
}
