//! Boot ACPI validation, independent of physical mapping and the allocator.
use crate::{Error, PhysAddr};

pub mod events;
pub mod gpio;
pub mod power;
pub mod sleep;

/// Validate complete coverage; entries come from an already validated, sorted,
/// disjoint Limine boot map.
/// Reserved, ACPI reclaimable/NVS and retained loader memory can hold firmware
/// tables. Usable RAM, bad memory, image/module and framebuffer regions cannot.
/// Adjacent retained ranges may jointly cover a table. No ownership is acquired.
pub fn retained_range(
    start: u64,
    len: u64,
    entries: impl IntoIterator<Item = (u64, u64, u64)>,
) -> Result<(), Error> {
    if len == 0 {
        return Err(Error::Invalid);
    }
    let end = start.checked_add(len).ok_or(Error::Invalid)?;
    PhysAddr::new(start)?;
    PhysAddr::new(end - 1)?;
    let mut covered = start;
    for (base, length, kind) in entries {
        let limit = base.checked_add(length).ok_or(Error::Invalid)?;
        if limit <= covered {
            continue;
        }
        if base > covered || !matches!(kind, 1 | 2 | 3 | 5) {
            return Err(Error::Invalid);
        }
        covered = limit.min(end);
        if covered == end {
            return Ok(());
        }
    }
    Err(Error::Invalid)
}

pub fn checksum(bytes: &[u8]) -> Result<(), Error> {
    if bytes.iter().fold(0u8, |a, b| a.wrapping_add(*b)) == 0 {
        Ok(())
    } else {
        Err(Error::Invalid)
    }
}
fn u32at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}

const FACS_ALIGN: u64 = 64;
const FACS_MIN_LENGTH: u64 = 64;
const FACS_GLOBAL_LOCK_OFFSET: u64 = 16;

/// ACPI 6.5 §5.2.10.1: preserve high bits, acquire Owned if available,
/// otherwise set Pending so the other environment will signal its release.
pub fn global_lock_acquire(word: u32) -> (u32, bool) {
    const OWNED: u32 = 2;
    const PENDING: u32 = 1;
    (
        (word & !PENDING) | OWNED | ((word & OWNED) >> 1),
        word & OWNED == 0,
    )
}

/// Clear Owned and Pending, returning whether firmware awaits release.
pub fn global_lock_release(word: u32) -> (u32, bool) {
    (word & !3, word & 1 != 0)
}

/// `AMDI0030` pin-register write-one-to-clear interrupt status (`INTERRUPT_STS`, bit 28).
pub const AMD_GPIO_PENDING: u32 = 1 << 28;
/// `AMDI0030` pin-register write-one-to-clear wake status (`WAKE_STS`, bit 29).
pub const AMD_GPIO_WAKE_PENDING: u32 = 1 << 29;
/// Combined `AMDI0030` pin-register write-one-to-clear acknowledgement mask (`0x3000_0000`).
pub const AMD_GPIO_W1C_STATUS: u32 = AMD_GPIO_PENDING | AMD_GPIO_WAKE_PENDING;

/// Validate an AML write to an `AMDI0030` GPIO controller MMIO window and
/// construct the outgoing 32-bit pin-0 register word with both write-one-to-clear
/// acknowledgement bits (`28` and `29`) cleared to zero.
///
/// Only 32-bit low-8-bit debounce writes on non-owned pin 0 are permitted:
/// all non-W1C upper bits (`8..=27`, `30..=31`) must match `current`, and
/// `desired` must not set any W1C status bit (`28..=29`) that is clear in
/// `current`. Owned input pins, `MASTER` (`0xfc`), non-zero pins, other
/// widths, explicit W1C acknowledgements, and upper control mutations are refused.
pub fn amd_gpio_debounce_write(
    len: u64,
    owned_pin_offset: Option<u64>,
    offset: u64,
    width: u32,
    current: u32,
    desired: u32,
) -> Option<u32> {
    const MASTER: u64 = 0xfc;
    const NON_W1C_UPPER: u32 = !(0xff | AMD_GPIO_W1C_STATUS);
    if width != 32 || len < MASTER + 4 || offset != 0 || owned_pin_offset == Some(0) {
        return None;
    }
    if (desired ^ current) & NON_W1C_UPPER != 0 || (desired & !current) & AMD_GPIO_W1C_STATUS != 0 {
        return None;
    }
    Some((current & NON_W1C_UPPER) | (desired & 0xff))
}

/// Validate whether an AML access to an `AMDI0030` GPIO controller MMIO window
/// is permitted. Only 32-bit reads and low-8-bit debounce writes on non-owned
/// pin 0 are permitted; owned input pins, `MASTER` (`0xfc`), other pins,
/// explicit W1C status acknowledgements, and upper interrupt/direction control
/// mutations are refused.
pub fn amd_gpio_permits_access(
    len: u64,
    owned_pin_offset: Option<u64>,
    offset: u64,
    width: u32,
    current: u32,
    write: Option<u32>,
) -> bool {
    const MASTER: u64 = 0xfc;
    match write {
        Some(desired) => {
            amd_gpio_debounce_write(len, owned_pin_offset, offset, width, current, desired)
                .is_some()
        }
        None => width == 32 && len >= MASTER + 4 && offset == 0 && owned_pin_offset != Some(0),
    }
}

/// Narrowly scoped quirk: ThinkPad P16 Gen 2 (`TP-N3T`) brightness query
/// fallback when `_Q14`/`_Q15` completes without emitting `Notify(0x86/0x87)`.
pub fn tp_n3t_panel_quirk(ecdt: &[u8]) -> bool {
    ecdt.get(10..24) == Some(b"LENOVOTP-N3T  ")
}

/// Narrowly scoped quirk: Intel Maple Ridge Thunderbolt (`8086:1136`) S5
/// mailbox registers (`0x548..0x550`, 32-bit) on a quiescent function.
pub fn maple_ridge_s5_mailbox(
    s5: bool,
    bus_master: bool,
    transactions_pending: bool,
    vendor_device: u32,
    reg: u16,
    width: u32,
) -> bool {
    s5 && !bus_master
        && !transactions_pending
        && vendor_device == 0x1136_8086
        && width == 32
        && (0x548..0x550).contains(&reg)
}

/// Narrowly scoped quirk: VMware 440BX host bridge (`7190:8086`) `CRST` bit
/// (bit 16 of 32-bit register `0x78`) during committed S5.
pub fn vmware_s5_crst_write(
    s5: bool,
    vmware: bool,
    bdf_and_id: (u32, u32),
    reg: u16,
    width: u32,
    previous: u32,
    value: u64,
) -> bool {
    let (bdf, vendor_device) = bdf_and_id;
    s5 && vmware
        && bdf == 0
        && reg == 0x78
        && width == 32
        && vendor_device == 0x7190_8086
        && value == u64::from(previous | (1 << 16))
}

/// Narrowly scoped quirk: VirtualBox `DBG0` diagnostic ports (`0x3000..0x3004`)
/// discarded during committed S5.
pub fn virtualbox_s5_debug_io(s5: bool, virtualbox: bool, port: u16, width: u32) -> bool {
    s5 && virtualbox
        && matches!(width, 8 | 16 | 32)
        && (0x3000..0x3004).contains(&port)
        && u32::from(port) + width / 8 <= 0x3004
}

#[cfg(test)]
mod global_lock_tests {
    use super::{global_lock_acquire, global_lock_release};
    use core::sync::atomic::{AtomicU32, Ordering::SeqCst};

    #[test]
    fn firmware_and_os_handoff_preserves_reserved_bits_and_requests() {
        let reserved = 0xfeed_beec;
        let word = AtomicU32::new(reserved);
        let (owned, acquired) = global_lock_acquire(word.load(SeqCst));
        assert!(acquired);
        word.compare_exchange(reserved, owned, SeqCst, SeqCst)
            .unwrap();
        let (pending, acquired) = global_lock_acquire(word.load(SeqCst));
        assert!(!acquired);
        word.compare_exchange(owned, pending, SeqCst, SeqCst)
            .unwrap();
        let (free, signal) = global_lock_release(word.load(SeqCst));
        assert!(signal);
        assert_eq!(free, reserved);
        word.compare_exchange(pending, free, SeqCst, SeqCst)
            .unwrap();
        assert_eq!(global_lock_acquire(word.load(SeqCst)), (owned, true));
        assert_eq!(global_lock_release(owned), (reserved, false));
    }
}

/// Select the FACS from an already validated FADT. The extended pointer
/// takes precedence when it can be represented as an aligned address.
pub fn facs_address(fadt: &[u8]) -> Result<Option<u64>, Error> {
    let extended = fadt
        .get(132..140)
        .map(|bytes| u64::from_le_bytes(bytes.try_into().unwrap()));
    let legacy = fadt.get(36..40).map(|bytes| u64::from(u32at(bytes, 0)));
    let mut malformed = false;
    for address in [extended, legacy].into_iter().flatten() {
        if address == 0 {
            continue;
        }
        if address.is_multiple_of(FACS_ALIGN) && PhysAddr::new(address).is_ok() {
            return Ok(Some(address));
        }
        malformed = true;
    }
    if malformed {
        Err(Error::Invalid)
    } else {
        Ok(None)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FacsLayout {
    pub length: usize,
    pub global_lock: u64,
}

/// Parse the FACS header without reading the concurrent lock word. The caller
/// must establish writable firmware backing separately. FACS has no checksum.
pub fn facs_layout(address: u64, header: &[u8]) -> Result<FacsLayout, Error> {
    if address == 0 || !address.is_multiple_of(FACS_ALIGN) || !header.starts_with(b"FACS") {
        return Err(Error::Invalid);
    }
    let length = u64::from(u32at(header.get(..8).ok_or(Error::Invalid)?, 4));
    if length < FACS_MIN_LENGTH {
        return Err(Error::Invalid);
    }
    PhysAddr::new(address)?;
    PhysAddr::new(address.checked_add(length - 1).ok_or(Error::Invalid)?)?;
    Ok(FacsLayout {
        length: length as usize,
        global_lock: address + FACS_GLOBAL_LOCK_OFFSET,
    })
}

/// Boot resources for an embedded controller with byte-wide System I/O.
#[derive(Clone, Copy)]
pub struct EmbeddedController<'a> {
    pub command: u16,
    pub data: u16,
    pub gpe: u8,
    pub path: &'a core::ffi::CStr,
}

/// Parse resources from a table whose ACPI header and checksum were validated.
pub fn ecdt_resources(table: &[u8]) -> Option<EmbeddedController<'_>> {
    fn byte_port(gas: &[u8; 12]) -> Option<u16> {
        if gas[..3] != [1, 8, 0] || !matches!(gas[3], 0 | 1) {
            return None;
        }
        let address = u64::from_le_bytes(gas[4..].try_into().ok()?);
        u16::try_from(address).ok().filter(|&port| port != 0)
    }
    let path = core::ffi::CStr::from_bytes_with_nul(table.get(65..)?).ok()?;
    let names = path.to_bytes().strip_prefix(b"\\")?;
    let name_start = |byte: u8| byte == b'_' || byte.is_ascii_uppercase();
    if !names.split(|&byte| byte == b'.').all(|name| {
        name.len() <= 4
            && name.first().is_some_and(|&first| name_start(first))
            && name[1..]
                .iter()
                .all(|&byte| name_start(byte) || byte.is_ascii_digit())
    }) {
        return None;
    }
    let command = byte_port(table.get(36..48)?.try_into().ok()?)?;
    let data = byte_port(table.get(48..60)?.try_into().ok()?)?;
    (command != data).then_some(EmbeddedController {
        command,
        data,
        gpe: table[64],
        path,
    })
}

/// Return the optional ACPI-enable command in the x86 System I/O namespace.
pub fn fadt_enable_command(table: &[u8]) -> Option<(u16, u8)> {
    power::FadtRegisters::parse(table).enable_command()
}

/// Checked MADT records for boot-time processor and local APIC discovery.
#[derive(Debug)]
pub struct Madt<'a> {
    entries: &'a [u8],
    address: PhysAddr,
    has_lapic: bool,
}

impl<'a> Madt<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() < 44 || &bytes[..4] != b"APIC" || u32at(bytes, 4) as usize != bytes.len() {
            return Err(Error::Invalid);
        }
        checksum(bytes)?;
        let mut address_override = None;
        let mut has_lapic = false;
        let mut entries = &bytes[44..];
        while !entries.is_empty() {
            let len = usize::from(*entries.get(1).ok_or(Error::Invalid)?);
            if len < 2 || len > entries.len() {
                return Err(Error::Invalid);
            }
            let (entry, rest) = entries.split_at(len);
            match entry[0] {
                0 if len < 8 => return Err(Error::Invalid),
                0 => has_lapic |= u32at(entry, 4) & 1 != 0 && entry[3] != u8::MAX,
                5 => {
                    if len != 12 || entry[2..4] != [0, 0] || address_override.is_some() {
                        return Err(Error::Invalid);
                    }
                    address_override = Some(u64::from_le_bytes(entry[4..12].try_into().unwrap()));
                }
                9 if len < 16 => return Err(Error::Invalid),
                _ => {}
            }
            entries = rest;
        }
        let address = address_override.unwrap_or_else(|| u64::from(u32at(bytes, 36)));
        if address == 0 || !address.is_multiple_of(crate::PAGE) {
            return Err(Error::Invalid);
        }
        Ok(Self {
            entries: &bytes[44..],
            address: PhysAddr::new(address)?,
            has_lapic,
        })
    }

    pub fn local_apic_address(&self) -> PhysAddr {
        self.address
    }

    fn processors(&self) -> impl Iterator<Item = (u32, bool)> + '_ {
        let mut entries = self.entries;
        core::iter::from_fn(move || {
            while !entries.is_empty() {
                let (entry, rest) = entries.split_at(usize::from(entries[1]));
                entries = rest;
                match entry[0] {
                    0 if entry[3] != u8::MAX && u32at(entry, 4) & 1 != 0 => {
                        return Some((u32::from(entry[3]), false));
                    }
                    9 if u32at(entry, 8) & 1 != 0 => {
                        let id = u32at(entry, 4);
                        // Per ACPI, use the legacy entries for low IDs in a mixed table.
                        if id != u32::MAX && (!self.has_lapic || id >= u32::from(u8::MAX)) {
                            return Some((id, true));
                        }
                    }
                    _ => {}
                }
            }
            None
        })
    }

    pub fn cpu_count(&self) -> usize {
        self.processors().count()
    }

    pub fn needs_x2apic(&self) -> bool {
        self.processors().any(|(_, x2apic)| x2apic)
    }

    /// Fill caller-provided storage with sorted enabled APIC IDs, rejecting duplicates.
    pub fn cpu_ids(&self, ids: &mut [u32]) -> Result<(), Error> {
        if ids.len() != self.cpu_count() {
            return Err(Error::Invalid);
        }
        for (out, (id, _)) in ids.iter_mut().zip(self.processors()) {
            *out = id;
        }
        ids.sort_unstable();
        if ids.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(Error::Invalid);
        }
        Ok(())
    }
}

/// Boot discovery policy for the supported legacy keyboard controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyboardPresence {
    Fadt,
}
pub fn keyboard_presence(fadt: &[u8]) -> Option<KeyboardPresence> {
    if fadt.len() < 111 {
        return None;
    }
    (fadt[109] & 2 != 0).then_some(KeyboardPresence::Fadt)
}

/// ACPI fixed PM timer in system I/O space. Extended GAS takes precedence;
/// unsupported address spaces/access widths never fall back to a stale legacy
/// address. FADT checksum/identity validation belongs to the table reader.
pub fn pm_timer(fadt: &[u8]) -> Result<(u16, u32), Error> {
    power::FadtRegisters::parse(fadt)
        .pm_timer()
        .ok_or(Error::Unsupported)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facs_uses_extended_pointer_and_validates_layout_without_a_checksum() {
        let amd = include_bytes!("../../qualification/evidence/m45e/amd-p16s/firmware/FACP.dat");
        assert_eq!(facs_address(amd), Ok(Some(0x74def000)));
        assert_eq!(facs_address(&amd[..132]), Ok(Some(0x74def000)));
        let mut fadt = *amd;
        fadt[132..140].copy_from_slice(&0x2000u64.to_le_bytes());
        assert_eq!(facs_address(&fadt), Ok(Some(0x2000)));
        fadt[132..140].copy_from_slice(&0x2008u64.to_le_bytes());
        assert_eq!(facs_address(&fadt), Ok(Some(0x74def000)));
        fadt[36..40].fill(0);
        assert_eq!(facs_address(&fadt), Err(Error::Invalid));
        assert_eq!(facs_address(&fadt[..132]), Ok(None));

        let mut header = *b"FACS\x40\0\0\0";
        assert_eq!(
            facs_layout(0x74def000, &header),
            Ok(FacsLayout {
                length: 64,
                global_lock: 0x74def010,
            })
        );
        assert!(facs_layout(0x74def004, &header).is_err());
        assert!(facs_layout(0x74def000, &header[..7]).is_err());
        header[4] = 63;
        assert!(facs_layout(0x74def000, &header).is_err());
        header[4] = 65;
        assert_eq!(
            facs_layout(0x400000000000 - 64, &header),
            Err(Error::Unsupported)
        );
        header[0] = b'B';
        assert!(facs_layout(0x74def000, &header).is_err());
    }

    #[test]
    fn ecdt_accepts_distinct_board_paths_and_rejects_malformed_resources() {
        let intel =
            include_bytes!("../../qualification/evidence/thinkpad-hardware/p16_acpi/ecdt.dat");
        let amd = include_bytes!("../../qualification/evidence/m45e/amd-p16s/firmware/ECDT.dat");
        assert_eq!(
            ecdt_resources(intel).unwrap().path.to_bytes(),
            b"\\_SB.PC00.LPCB.EC"
        );
        let ec = ecdt_resources(amd).unwrap();
        assert_eq!(ec.path.to_bytes(), b"\\_SB.PCI0.LPC0.EC0");
        assert_eq!((ec.command, ec.data, ec.gpe), (0x66, 0x62, 0x14));

        assert!(ecdt_resources(&amd[..amd.len() - 1]).is_none());
        for (offset, value) in [(36, 0), (48, 0), (65, b'_'), (66, b'0'), (67, 0)] {
            let mut malformed = *amd;
            malformed[offset] = value;
            assert!(ecdt_resources(&malformed).is_none());
        }
    }

    #[test]
    fn acpi_enable_uses_the_firmware_declared_io_port() {
        let intel =
            include_bytes!("../../qualification/evidence/thinkpad-hardware/p16_acpi/facp.dat");
        let amd = include_bytes!("../../qualification/evidence/m45e/amd-p16s/firmware/FACP.dat");
        assert_eq!(fadt_enable_command(intel), Some((0xb2, 0xf0)));
        assert_eq!(fadt_enable_command(amd), Some((0xb0, 0xa0)));
        assert_eq!(fadt_enable_command(&amd[..52]), None);
        let mut malformed = *amd;
        malformed[50] = 1;
        assert_eq!(fadt_enable_command(&malformed), None);
        malformed[50] = 0;
        malformed[52] = 0;
        assert_eq!(fadt_enable_command(&malformed), None);
    }

    #[test]
    fn fadt_keyboard_presence_uses_boot_architecture_flag_only() {
        let f = include_bytes!("../tests/fixtures/thinkpad-p16-gen2-fadt.bin");
        assert_eq!(f[109..111], [1, 0]);
        assert_eq!(keyboard_presence(f), None);
        assert_eq!(keyboard_presence(&f[..110]), None);
        let mut ordinary = [0u8; 111];
        ordinary[109] = 2;
        assert_eq!(keyboard_presence(&ordinary), Some(KeyboardPresence::Fadt));
        ordinary[109] = 0;
        assert_eq!(keyboard_presence(&ordinary), None);
    }
    #[test]
    fn pm_timer_resource_validation_and_gas_precedence() {
        let mut f = [0u8; 220];
        assert_eq!(pm_timer(&f[..115]), Err(Error::Unsupported));
        f[91] = 4;
        f[76..80].copy_from_slice(&0x608u32.to_le_bytes());
        assert_eq!(pm_timer(&f), Ok((0x608, 0xffffff)));
        f[113] = 1;
        assert_eq!(pm_timer(&f), Ok((0x608, u32::MAX)));
        f[208] = 1;
        f[209] = 32;
        f[211] = 3;
        f[212..220].copy_from_slice(&0x1234u64.to_le_bytes());
        assert_eq!(pm_timer(&f), Ok((0x1234, u32::MAX)));
        for (at, value) in [(208, 0), (209, 16), (210, 1), (211, 2)] {
            let mut bad = f;
            bad[at] = value;
            assert_eq!(pm_timer(&bad), Err(Error::Unsupported));
        }
        f[212..220].copy_from_slice(&0x10000u64.to_le_bytes());
        assert_eq!(pm_timer(&f), Err(Error::Unsupported));
        f[212..220].fill(0);
        f[76..80].fill(0);
        assert_eq!(pm_timer(&f), Err(Error::Unsupported));
    }
    const MADT: &[u8] = include_bytes!("../tests/fixtures/thinkpad-p16-gen2-madt.bin");
    #[test]
    fn thinkpad_tables_span_acpi_and_generic_reserved_memory() {
        let map = [
            (0x4c62f000, 0xc00000, 3),
            (0x4d22f000, 0xd0000, 2),
            (0x4d2ff000, 0x2a00000, 1),
        ];
        for (address, len) in [
            (0x4d2fe014, 36),
            (0x4d2fc188, 316),
            (0x4f961000, 276),
            (0x4f95f000, 476),
        ] {
            assert_eq!(retained_range(address, len, map), Ok(()));
        }
        // A table can cross adjacent retained descriptors, but not a gap or RAM.
        assert_eq!(retained_range(0x4d2feff0, 32, map), Ok(()));
        let mut broken = map;
        broken[2].0 += 1;
        assert_eq!(retained_range(0x4d2feff0, 32, broken), Err(Error::Invalid));
        for kind in [0, 4, 6, 7, 99] {
            let mut broken = map;
            broken[2].2 = kind;
            assert_eq!(retained_range(0x4f95f000, 476, broken), Err(Error::Invalid));
        }
        assert_eq!(retained_range(0x4d2fe014, 0, map), Err(Error::Invalid));
        assert_eq!(retained_range(u64::MAX, 2, map), Err(Error::Invalid));
        assert_eq!(
            retained_range(0x400000000000, 1, map),
            Err(Error::Unsupported)
        );
    }
    #[test]
    fn actual_thinkpad_madt_inventory_and_corruption_rejection() {
        let topology = Madt::parse(MADT).unwrap();
        let expected = [
            0, 1, 8, 9, 16, 17, 24, 25, 32, 33, 40, 41, 48, 49, 56, 57, 64, 66, 68, 70, 72, 74, 76,
            78, 80, 82, 84, 86,
        ];
        let mut ids = [0; 28];
        assert_eq!(topology.cpu_count(), ids.len());
        assert_eq!(topology.local_apic_address().value(), 0xfee0_0000);
        assert!(!topology.needs_x2apic());
        topology.cpu_ids(&mut ids).unwrap();
        assert_eq!(ids, expected);
        for len in [0, 35, 43, MADT.len() - 1] {
            assert!(Madt::parse(&MADT[..len]).is_err());
        }
        let mut bad = [0u8; 476];
        bad.copy_from_slice(MADT);
        bad[9] ^= 1;
        assert_eq!(Madt::parse(&bad).unwrap_err(), Error::Invalid);
        bad.copy_from_slice(MADT);
        bad[45] = 0;
        fix_checksum(&mut bad);
        assert_eq!(Madt::parse(&bad).unwrap_err(), Error::Invalid);
        bad.copy_from_slice(MADT);
        bad[55] = bad[47];
        fix_checksum(&mut bad);
        assert_eq!(
            Madt::parse(&bad).unwrap().cpu_ids(&mut ids),
            Err(Error::Invalid)
        );
    }

    #[test]
    fn mixed_madt_discovers_extended_ids_and_apic_address_override() {
        let mut bytes = [0; 44 + 12 + 8 + 16 * 4];
        bytes[..44].copy_from_slice(&MADT[..44]);
        let len = bytes.len() as u32;
        bytes[4..8].copy_from_slice(&len.to_le_bytes());
        let address = 0x1_1234_5000_u64;
        bytes[44..48].copy_from_slice(&[5, 12, 0, 0]);
        bytes[48..56].copy_from_slice(&address.to_le_bytes());
        bytes[56..64].copy_from_slice(&[0, 8, 0, 17, 1, 0, 0, 0]);
        for (record, (id, flags)) in bytes[64..].as_chunks_mut::<16>().0.iter_mut().zip([
            (17_u32, 1_u32),
            (0x102, 1),
            (0x102, 2),
            (u32::MAX, 1),
        ]) {
            record[..4].copy_from_slice(&[9, 16, 0, 0]);
            record[4..8].copy_from_slice(&id.to_le_bytes());
            record[8..12].copy_from_slice(&flags.to_le_bytes());
        }
        fix_checksum(&mut bytes);
        let topology = Madt::parse(&bytes).unwrap();
        assert_eq!(topology.local_apic_address().value(), address);
        assert_eq!(topology.cpu_count(), 2);
        assert!(topology.needs_x2apic());
        let mut ids = [0; 2];
        topology.cpu_ids(&mut ids).unwrap();
        assert_eq!(ids, [17, 0x102]);

        bytes[56] = 0xff; // A table containing only x2APIC inventory also accepts low IDs.
        fix_checksum(&mut bytes);
        Madt::parse(&bytes).unwrap().cpu_ids(&mut ids).unwrap();
        assert_eq!(ids, [17, 0x102]);

        bytes[104] = 1; // Enable the duplicate x2APIC ID.
        fix_checksum(&mut bytes);
        assert_eq!(
            Madt::parse(&bytes).unwrap().cpu_ids(&mut [0; 3]),
            Err(Error::Invalid)
        );

        bytes[48] = 1;
        fix_checksum(&mut bytes);
        assert_eq!(Madt::parse(&bytes).unwrap_err(), Error::Invalid);
    }

    #[test]
    fn amd_gpio_policy_shares_pin_ownership_and_limits_writes_to_debounce() {
        let apply_w1c = |hw: u32, outgoing: u32| -> u32 {
            let status = (hw & AMD_GPIO_W1C_STATUS) & !(outgoing & AMD_GPIO_W1C_STATUS);
            (outgoing & !AMD_GPIO_W1C_STATUS) | status
        };
        let base_cfg = 0x0001_0200;
        let pending_states = [
            0,
            AMD_GPIO_PENDING,
            AMD_GPIO_WAKE_PENDING,
            AMD_GPIO_W1C_STATUS,
        ];
        // Without input binding or with input on pin 8 (offset 0x20), pin 0
        // reads and low-8-bit debounce writes (AMD DEBN) are permitted across
        // each pending W1C condition alone and together, and outgoing writes
        // always clear both acknowledgement bits (28 and 29).
        for pending in pending_states {
            let hw = base_cfg | pending;
            for owned in [None, Some(0x20)] {
                assert!(amd_gpio_permits_access(0x400, owned, 0, 32, hw, None));
                for desired in [hw | 0x5f, (hw & !AMD_GPIO_W1C_STATUS) | 0x5f] {
                    let outgoing = amd_gpio_debounce_write(0x400, owned, 0, 32, hw, desired);
                    assert_eq!(outgoing, Some(base_cfg | 0x5f));
                    assert_eq!(outgoing.unwrap() & AMD_GPIO_W1C_STATUS, 0);
                    assert_eq!(apply_w1c(hw, outgoing.unwrap()), hw | 0x5f);
                    assert!(amd_gpio_permits_access(
                        0x400,
                        owned,
                        0,
                        32,
                        hw,
                        Some(desired)
                    ));
                }
                // Explicit W1C acknowledgement attempts (setting a clear status bit) are refused.
                for ack in [AMD_GPIO_PENDING, AMD_GPIO_WAKE_PENDING, AMD_GPIO_W1C_STATUS] {
                    if ack & !hw != 0 {
                        let attempt = (hw | 0x5f) | ack;
                        assert_eq!(
                            amd_gpio_debounce_write(0x400, owned, 0, 32, hw, attempt),
                            None
                        );
                        assert!(!amd_gpio_permits_access(
                            0x400,
                            owned,
                            0,
                            32,
                            hw,
                            Some(attempt)
                        ));
                    }
                }
                // Non-W1C upper-bit mutations are refused.
                for bit in [
                    1u32 << 8,
                    1 << 11,
                    1 << 12,
                    1 << 16,
                    1 << 23,
                    1 << 30,
                    1 << 31,
                ] {
                    let mutated = (hw ^ bit) | 0x5f;
                    assert_eq!(
                        amd_gpio_debounce_write(0x400, owned, 0, 32, hw, mutated),
                        None
                    );
                    assert!(!amd_gpio_permits_access(
                        0x400,
                        owned,
                        0,
                        32,
                        hw,
                        Some(mutated)
                    ));
                }
                // Non-zero pins, MASTER, short windows, and non-32-bit widths are refused.
                assert!(!amd_gpio_permits_access(0x400, owned, 4, 32, hw, None));
                assert_eq!(
                    amd_gpio_debounce_write(0x400, owned, 4, 32, hw, hw | 0x5f),
                    None
                );
                assert!(!amd_gpio_permits_access(0x400, owned, 0x20, 32, hw, None));
                assert!(!amd_gpio_permits_access(
                    0x400,
                    owned,
                    0xfc,
                    32,
                    hw,
                    Some(0)
                ));
                assert!(!amd_gpio_permits_access(0xfc, owned, 0, 32, hw, None));
                assert_eq!(
                    amd_gpio_debounce_write(0xfc, owned, 0, 32, hw, hw | 0x5f),
                    None
                );
                for bad_width in [8, 16, 64] {
                    assert!(!amd_gpio_permits_access(
                        0x400, owned, 0, bad_width, hw, None
                    ));
                    assert_eq!(
                        amd_gpio_debounce_write(0x400, owned, 0, bad_width, hw, hw | 0x5f),
                        None
                    );
                }
            }
            // When the input driver owns pin 0, AML cannot read or write pin 0.
            assert!(!amd_gpio_permits_access(0x400, Some(0), 0, 32, hw, None));
            for desired in [hw | 0x5f, (hw & !AMD_GPIO_W1C_STATUS) | 0x5f] {
                assert_eq!(
                    amd_gpio_debounce_write(0x400, Some(0), 0, 32, hw, desired),
                    None
                );
                assert!(!amd_gpio_permits_access(
                    0x400,
                    Some(0),
                    0,
                    32,
                    hw,
                    Some(desired)
                ));
            }
        }
    }

    #[test]
    fn retained_quirks_apply_only_within_their_declared_scope() {
        let intel =
            include_bytes!("../../qualification/evidence/thinkpad-hardware/p16_acpi/ecdt.dat");
        let amd = include_bytes!("../../qualification/evidence/m45e/amd-p16s/firmware/ECDT.dat");
        assert!(tp_n3t_panel_quirk(intel));
        assert!(!tp_n3t_panel_quirk(amd));
        assert!(!tp_n3t_panel_quirk(&intel[..20]));

        // Maple Ridge Thunderbolt S5 mailbox (8086:1136, 0x548..0x550, 32-bit, S5, quiescent).
        assert!(maple_ridge_s5_mailbox(
            true,
            false,
            false,
            0x1136_8086,
            0x548,
            32
        ));
        assert!(maple_ridge_s5_mailbox(
            true,
            false,
            false,
            0x1136_8086,
            0x54c,
            32
        ));
        assert!(!maple_ridge_s5_mailbox(
            false,
            false,
            false,
            0x1136_8086,
            0x548,
            32
        ));
        assert!(!maple_ridge_s5_mailbox(
            true,
            true,
            false,
            0x1136_8086,
            0x548,
            32
        ));
        assert!(!maple_ridge_s5_mailbox(
            true,
            false,
            true,
            0x1136_8086,
            0x548,
            32
        ));
        assert!(!maple_ridge_s5_mailbox(
            true,
            false,
            false,
            0x1136_8086,
            0x544,
            32
        ));
        assert!(!maple_ridge_s5_mailbox(
            true,
            false,
            false,
            0x1136_8086,
            0x550,
            32
        ));
        assert!(!maple_ridge_s5_mailbox(
            true,
            false,
            false,
            0x1136_8086,
            0x548,
            16
        ));
        assert!(!maple_ridge_s5_mailbox(
            true,
            false,
            false,
            0x29c0_8086,
            0x548,
            32
        ));

        // VMware 440BX S5 CRST bit (7190:8086, 00:00.0, reg 0x78, bit 16 set).
        let prev = 0x00a0_1234;
        assert!(vmware_s5_crst_write(
            true,
            true,
            (0, 0x7190_8086),
            0x78,
            32,
            prev,
            u64::from(prev | (1 << 16))
        ));
        assert!(!vmware_s5_crst_write(
            false,
            true,
            (0, 0x7190_8086),
            0x78,
            32,
            prev,
            u64::from(prev | (1 << 16))
        ));
        assert!(!vmware_s5_crst_write(
            true,
            false,
            (0, 0x7190_8086),
            0x78,
            32,
            prev,
            u64::from(prev | (1 << 16))
        ));
        assert!(!vmware_s5_crst_write(
            true,
            true,
            (1 << 8, 0x7190_8086),
            0x78,
            32,
            prev,
            u64::from(prev | (1 << 16))
        ));
        assert!(!vmware_s5_crst_write(
            true,
            true,
            (0, 0x29c0_8086),
            0x78,
            32,
            prev,
            u64::from(prev | (1 << 16))
        ));
        assert!(!vmware_s5_crst_write(
            true,
            true,
            (0, 0x7190_8086),
            0x74,
            32,
            prev,
            u64::from(prev | (1 << 16))
        ));
        assert!(!vmware_s5_crst_write(
            true,
            true,
            (0, 0x7190_8086),
            0x78,
            16,
            prev,
            u64::from(prev | (1 << 16))
        ));
        assert!(!vmware_s5_crst_write(
            true,
            true,
            (0, 0x7190_8086),
            0x78,
            32,
            prev | (1 << 16),
            u64::from(prev)
        ));
        assert!(!vmware_s5_crst_write(
            true,
            true,
            (0, 0x7190_8086),
            0x78,
            32,
            prev,
            u64::from(prev | (1 << 16) | 1)
        ));

        // VirtualBox DBG0 ports (0x3000..0x3004, S5-only, within bounds).
        assert!(virtualbox_s5_debug_io(true, true, 0x3000, 8));
        assert!(virtualbox_s5_debug_io(true, true, 0x3000, 16));
        assert!(virtualbox_s5_debug_io(true, true, 0x3000, 32));
        assert!(virtualbox_s5_debug_io(true, true, 0x3003, 8));
        assert!(!virtualbox_s5_debug_io(false, true, 0x3000, 8));
        assert!(!virtualbox_s5_debug_io(true, false, 0x3000, 8));
        assert!(!virtualbox_s5_debug_io(true, true, 0x2fff, 8));
        assert!(!virtualbox_s5_debug_io(true, true, 0x3004, 8));
        assert!(!virtualbox_s5_debug_io(true, true, 0x3002, 32));
    }

    fn fix_checksum(bytes: &mut [u8]) {
        bytes[9] = 0;
        bytes[9] = 0u8.wrapping_sub(bytes.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte)));
    }
}
