//! AMD I/O Virtualization Reporting Structure, AMD publication 48882 §5.
//! The parser borrows validated firmware bytes and never programs hardware.
use crate::{Error, PAGE, acpi::checksum};
use core::ops::RangeInclusive;

const TABLE_HEADER: usize = 48;

fn word(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
}

fn dword(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn qword(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnitId {
    pub segment: u16,
    pub requester: u16,
}

#[derive(Clone, Copy, Debug)]
pub struct Unit<'a> {
    block: &'a [u8],
}

impl<'a> Unit<'a> {
    pub fn id(self) -> UnitId {
        UnitId {
            segment: word(self.block, 16),
            requester: word(self.block, 4),
        }
    }

    pub fn variant(self) -> u8 {
        self.block[0]
    }

    pub fn flags(self) -> u8 {
        self.block[1]
    }

    pub fn mmio(self) -> u64 {
        qword(self.block, 8)
    }

    pub fn capability(self) -> u16 {
        word(self.block, 6)
    }

    pub fn feature_registers(self) -> Option<(u64, u64)> {
        (self.variant() != 0x10).then(|| (qword(self.block, 24), qword(self.block, 32)))
    }

    pub fn host_translation_disabled(self) -> bool {
        self.variant() != 0x10 && dword(self.block, 20) & 1 != 0
    }

    pub fn entries(self) -> impl Iterator<Item = Entry<'a>> {
        self.checked_entries()
            .map(|entry| entry.expect("validated IVHD entry"))
    }

    fn checked_entries(self) -> impl Iterator<Item = Result<Entry<'a>, Error>> {
        let header = if self.variant() == 0x10 { 24 } else { 40 };
        let mut remaining = &self.block[header..];
        core::iter::from_fn(move || {
            if remaining.is_empty() {
                return None;
            }
            Some(match read_entry(remaining, self.variant()) {
                Ok((entry, rest)) => {
                    remaining = rest;
                    Ok(entry)
                }
                Err(error) => {
                    remaining = &[];
                    Err(error)
                }
            })
        })
    }

    /// Resolve PCI requester scope. Reject contradictory entries for this requester.
    /// Specific entries refine the all-device default.
    pub fn pci_route(self, requester: u16) -> Result<Option<Route>, Error> {
        let mut default = None;
        let mut selected = None;
        for entry in self.entries() {
            if let Entry::Scope {
                requesters,
                alias,
                settings,
                extended,
            } = entry
            {
                let route = Route {
                    requester: alias.unwrap_or(requester),
                    settings,
                    extended,
                };
                if let Some(range) = requesters {
                    if range.contains(&requester) {
                        merge_route(&mut selected, route)?;
                    }
                } else {
                    merge_route(&mut default, route)?;
                }
            }
        }
        Ok(selected.or(default))
    }
}

fn merge_route(slot: &mut Option<Route>, route: Route) -> Result<(), Error> {
    if slot.is_some_and(|old| old != route) {
        return Err(Error::Invalid);
    }
    *slot = Some(route);
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Route {
    /// Requester ID actually presented to the unit. Aliased peripherals share it.
    pub requester: u16,
    pub settings: u8,
    pub extended: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Entry<'a> {
    Padding,
    Scope {
        requesters: Option<RangeInclusive<u16>>,
        alias: Option<u16>,
        settings: u8,
        extended: u32,
    },
    Special {
        handle: u8,
        requester: u16,
        variety: u8,
        settings: u8,
    },
    Acpi {
        requester: u16,
        hid: &'a [u8; 8],
        cid: &'a [u8; 8],
        uid_format: u8,
        uid: &'a [u8],
        settings: u8,
    },
}

fn read_entry(bytes: &[u8], variant: u8) -> Result<(Entry<'_>, &[u8]), Error> {
    let kind = bytes[0];
    let size = match kind {
        0x00..=0x04 => 4,
        0x40 | 0x42 | 0x43 | 0x46..=0x48 => 8,
        0xf0 if variant == 0x40 => 22 + usize::from(*bytes.get(21).ok_or(Error::Invalid)?),
        _ => return Err(Error::Unsupported),
    };
    let (head, mut rest) = bytes.split_at_checked(size).ok_or(Error::Invalid)?;
    let first = word(head, 1);
    let settings = head[3];
    let entry = match kind {
        0x00 | 0x40 => Entry::Padding,
        0x04 => return Err(Error::Invalid),
        0x48 => Entry::Special {
            handle: head[4],
            requester: word(head, 5),
            variety: head[7],
            settings,
        },
        0xf0 => {
            let uid = &head[22..];
            let uid_format = head[20];
            if !matches!((uid_format, uid.len()), (0, 0) | (1, 1..=8) | (2, 1..)) {
                return Err(Error::Invalid);
            }
            Entry::Acpi {
                requester: first,
                hid: head[4..12].try_into().unwrap(),
                cid: head[12..20].try_into().unwrap(),
                uid_format,
                uid,
                settings,
            }
        }
        _ => {
            let mut last = first;
            if matches!(kind, 0x03 | 0x43 | 0x47) {
                let (end, tail) = rest.split_at_checked(4).ok_or(Error::Invalid)?;
                if end[0] != 0x04 || end[3] != 0 {
                    return Err(Error::Invalid);
                }
                last = word(end, 1);
                if last < first {
                    return Err(Error::Invalid);
                }
                rest = tail;
            }
            Entry::Scope {
                requesters: (kind != 0x01).then_some(first..=last),
                alias: matches!(kind, 0x42 | 0x43).then(|| word(head, 5)),
                settings,
                extended: if matches!(kind, 0x46 | 0x47) {
                    dword(head, 4)
                } else {
                    0
                },
            }
        }
    };
    Ok((entry, rest))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryRule {
    pub unit: UnitId,
    pub requesters: RangeInclusive<u16>,
    pub base: u64,
    pub length: u64,
    /// IVMD flags. The backend must interpret them before granting accessibility.
    pub flags: u8,
}

impl MemoryRule {
    pub fn applies(&self, unit: UnitId, requester: u16, source: u16) -> bool {
        self.unit == unit
            && (self.requesters.contains(&requester) || self.requesters.contains(&source))
    }
}

fn memory_rule(block: &[u8], unit: UnitId) -> Result<MemoryRule, Error> {
    if block.len() != 32 || block[1] & !0x0f != 0 {
        return Err(Error::Invalid);
    }
    let base = qword(block, 16);
    let length = qword(block, 24);
    if length == 0
        || !base.is_multiple_of(PAGE)
        || !length.is_multiple_of(PAGE)
        || base.checked_add(length).is_none()
    {
        return Err(Error::Invalid);
    }
    let first = word(block, 4);
    let requesters = match block[0] {
        0x20 => 0..=u16::MAX,
        0x21 => first..=first,
        0x22 => {
            let last = word(block, 6);
            if last < first {
                return Err(Error::Invalid);
            }
            first..=last
        }
        _ => unreachable!(),
    };
    Ok(MemoryRule {
        unit,
        requesters,
        base,
        length,
        flags: block[1],
    })
}

fn is_unit(block: &[u8]) -> bool {
    matches!(block[0], 0x10 | 0x11 | 0x40)
}

fn blocks(mut bytes: &[u8]) -> impl Iterator<Item = Result<&[u8], Error>> {
    core::iter::from_fn(move || {
        if bytes.is_empty() {
            return None;
        }
        let result = bytes
            .get(..4)
            .map(|header| usize::from(word(header, 2)))
            .filter(|size| *size >= 4)
            .and_then(|size| bytes.split_at_checked(size));
        Some(if let Some((block, rest)) = result {
            bytes = rest;
            Ok(block)
        } else {
            bytes = &[];
            Err(Error::Invalid)
        })
    })
}

pub struct Ivrs<'a> {
    bytes: &'a [u8],
}

impl<'a> Ivrs<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() < TABLE_HEADER
            || &bytes[..4] != b"IVRS"
            || dword(bytes, 4) as usize != bytes.len()
        {
            return Err(Error::Invalid);
        }
        checksum(bytes)?;
        if !matches!(bytes[8], 1 | 2) {
            return Err(Error::Unsupported);
        }

        let mut unit = None;
        let mut offset = TABLE_HEADER;
        for block in blocks(&bytes[TABLE_HEADER..]) {
            let block = block?;
            match block[0] {
                0x10 | 0x11 | 0x40 => {
                    let min = if block[0] == 0x10 { 24 } else { 40 };
                    if block.len() < min {
                        return Err(Error::Invalid);
                    }
                    let candidate = Unit { block };
                    if candidate.mmio() == 0
                        || !candidate.mmio().is_multiple_of(PAGE)
                        || !(0x40..=0xfc).contains(&candidate.capability())
                        || !candidate.capability().is_multiple_of(4)
                    {
                        return Err(Error::Invalid);
                    }
                    for entry in candidate.checked_entries() {
                        entry?;
                    }
                    for prior in blocks(&bytes[TABLE_HEADER..offset])
                        .flatten()
                        .filter(|block| is_unit(block))
                    {
                        let prior = Unit { block: prior };
                        if prior.id() == candidate.id() {
                            if prior.variant() == candidate.variant()
                                || prior.mmio() != candidate.mmio()
                                || prior.capability() != candidate.capability()
                            {
                                return Err(Error::Invalid);
                            }
                        } else if prior.mmio() == candidate.mmio() {
                            return Err(Error::Invalid);
                        }
                    }
                    unit = Some(candidate.id());
                }
                0x20..=0x22 => {
                    memory_rule(block, unit.ok_or(Error::Invalid)?)?;
                }
                _ => return Err(Error::Unsupported),
            }
            offset += block.len();
        }
        if unit.is_none() {
            return Err(Error::Invalid);
        }
        Ok(Self { bytes })
    }

    pub fn info(&self) -> u32 {
        dword(self.bytes, 36)
    }

    fn blocks(&self) -> impl Iterator<Item = &'a [u8]> {
        blocks(&self.bytes[TABLE_HEADER..]).map(|block| block.expect("validated IVRS block"))
    }

    /// The richest supported description wins independently for each unit.
    pub fn units(&self) -> impl Iterator<Item = Unit<'a>> {
        self.blocks()
            .filter(|block| is_unit(block))
            .map(|block| Unit { block })
            .filter(|unit| {
                !self.blocks().filter(|block| is_unit(block)).any(|block| {
                    let other = Unit { block };
                    other.id() == unit.id() && other.variant() > unit.variant()
                })
            })
    }

    pub fn memory_rules(&self) -> impl Iterator<Item = MemoryRule> {
        let mut unit = None;
        self.blocks().filter_map(move |block| {
            if is_unit(block) {
                unit = Some(Unit { block }.id());
                None
            } else {
                Some(
                    memory_rule(block, unit.expect("validated IVMD unit")).expect("validated IVMD"),
                )
            }
        })
    }
    /// Resolve integrated requesters that will receive no RAM mappings.
    /// IOAPIC and HPET names may share a requester. Their system-management
    /// message policy is independent of memory translation.
    pub fn firmware_deny_policy(&self, requesters: [u16; 2]) -> Result<(UnitId, [u8; 2]), Error> {
        let mut units = self.units();
        let unit = units.next().ok_or(Error::Unsupported)?;
        if unit.id().segment != 0 || units.next().is_some() || requesters[0] == requesters[1] {
            return Err(Error::Unsupported);
        }
        let mut management = [0; 2];
        for (requester, policy) in requesters.into_iter().zip(&mut management) {
            let route = unit.pci_route(requester)?.ok_or(Error::Unsupported)?;
            if route.requester != requester
                || route.settings != 0
                || route.extended != 0
                || self
                    .memory_rules()
                    .any(|rule| rule.applies(unit.id(), requester, requester))
            {
                return Err(Error::Unsupported);
            }
            for entry in unit.entries() {
                match entry {
                    Entry::Scope {
                        alias: Some(source),
                        ..
                    } if source == requester => return Err(Error::Unsupported),
                    Entry::Acpi {
                        requester: source, ..
                    } if source == requester => return Err(Error::Unsupported),
                    Entry::Special {
                        requester: source,
                        variety,
                        settings,
                        ..
                    } if source == requester => {
                        let mode = settings >> 4 & 3;
                        if !matches!(variety, 1 | 2)
                            || mode == 3
                            || (*policy != 0 && mode != 0 && mode != *policy)
                        {
                            return Err(Error::Unsupported);
                        }
                        *policy |= mode;
                    }
                    _ => {}
                }
            }
        }
        Ok((unit.id(), management))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &[u8] =
        include_bytes!("../../qualification/evidence/m45e/amd-p16s/firmware/IVRS.dat");

    #[test]
    fn captured_amd_thinkpad() {
        let ivrs = Ivrs::parse(FIXTURE).unwrap();
        let mut units = ivrs.units();
        let unit = units.next().unwrap();
        assert!(units.next().is_none());
        assert_eq!(unit.variant(), 0x40);
        assert_eq!(
            unit.id(),
            UnitId {
                segment: 0,
                requester: 2
            }
        );
        assert_eq!(unit.mmio(), 0xfd20_0000);
        assert_eq!(unit.capability(), 0x40);
        assert_eq!(
            unit.feature_registers(),
            Some((0x2465_77ef_a225_4afa, 0x10))
        );

        for requester in [0xc404, 0xc600, 0xc603, 0xc604] {
            assert_eq!(
                unit.pci_route(requester).unwrap().unwrap().requester,
                requester
            );
        }
        assert_eq!(unit.pci_route(0xff00), Err(Error::Invalid));
        assert_eq!(unit.pci_route(0xffff).unwrap().unwrap().requester, 0xa5);
        assert!(unit.entries().any(|entry| matches!(
            entry,
            Entry::Special {
                requester: 0xa0,
                handle: 0x21,
                variety: 1,
                ..
            }
        )));
        assert_eq!(
            unit.entries()
                .filter(|entry| matches!(entry, Entry::Acpi { .. }))
                .count(),
            6
        );
        assert!(unit.entries().any(|entry| matches!(
            entry,
            Entry::Acpi {
                hid: b"MSFT0201",
                uid: [1, 0],
                uid_format: 1,
                ..
            }
        )));
        let rule = ivrs
            .memory_rules()
            .find(|rule| rule.applies(unit.id(), 0xc100, 0xc100))
            .unwrap();
        assert_eq!(
            (rule.base, rule.length, rule.flags),
            (0x6b1f_4000, 0x28000, 8)
        );
        assert!(!rule.applies(unit.id(), 0xc404, 0xc404));
        assert_eq!(ivrs.memory_rules().count(), 3);
    }

    #[test]
    fn captured_fch_deny_policy_only_preserves_system_management_messages() {
        let ivrs = Ivrs::parse(FIXTURE).unwrap();
        let id = UnitId {
            segment: 0,
            requester: 2,
        };
        assert_eq!(ivrs.firmware_deny_policy([0xa0, 0xa3]), Ok((id, [1, 0])));
        // Reject the AMD ACPI alias source, reserved memory, and duplicate IDs.
        for group in [[0xa0, 0xa5], [0xa0, 0xc100], [0xa0, 0xa0]] {
            assert!(ivrs.firmware_deny_policy(group).is_err());
        }
    }

    #[test]
    fn malformed_firmware_is_rejected() {
        fn repair_checksum(table: &mut [u8]) {
            table[9] = 0;
            table[9] =
                0u8.wrapping_sub(table.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte)));
        }

        for end in 0..FIXTURE.len() {
            assert!(Ivrs::parse(&FIXTURE[..end]).is_err());
        }

        let mut bad = [0; FIXTURE.len()];
        for (offset, replacement) in [
            (0x1f9, &[0xff][..]),    // Variable HID entry extends beyond the block.
            (0x155, &[0, 0][..]),    // Range ends below its starting requester ID.
            (0x155, &[0, 0, 1][..]), // An end-of-range entry carries invalid settings.
        ] {
            bad.copy_from_slice(FIXTURE);
            bad[offset..offset + replacement.len()].copy_from_slice(replacement);
            repair_checksum(&mut bad);
            assert!(
                Ivrs::parse(&bad).is_err(),
                "accepted mutation at {offset:#x}"
            );
        }
    }
}
