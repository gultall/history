//! Register updates issued by firmware preparing for soft-off. Callers enforce
//! S5 ownership, validate the resource and perform only the authorized access.

/// Native fixed-hardware S5 entry only, after the event worker and AML
/// have retired. A masked button can latch again without raising an SCI.
/// Retire that event and stale WAK_STS without replaying other W1C flags.
pub fn s5_status_ack(status: u16) -> u16 {
    const WAKE: u16 = 1 << 15;
    status & (WAKE | super::events::POWER_BUTTON)
}

/// Match the AMD FCH sleep fields in the PM/ACPI MMIO page. The interpreter
/// supplies Preserve writes. All other bits must match the current byte.
pub fn amd_fch_field(offset: u64, current: impl FnOnce() -> u8, requested: u8) -> bool {
    let (mask, target) = match offset {
        0x288 => (0x02, 0x02), // CLPS
        0x2b0 => (0x0c, 0x04), // SLPS
        0x3bb => (0x40, 0x40), // PWDE
        _ => return false,
    };
    requested == (current() & !mask) | target
}

/// Mediate the high PM1a status byte. Firmware may explicitly acknowledge
/// PCIe wake, or store zero to that field using ByteAcc Preserve. The latter
/// can echo unrelated W1C flags. Never acknowledge those on AML's behalf.
pub fn pm1_status_write(current: u8, requested: u8) -> Option<u8> {
    const PEWS: u8 = 1 << 6;
    if requested == PEWS {
        Some(PEWS)
    } else if requested & PEWS == 0 && requested & !current == 0 {
        Some(0)
    } else {
        None
    }
}

/// Authorize a PMCSR access on a quiescent PCI function. Native word writes
/// can change the power state or acknowledge PME. Split AnyAcc writes are
/// restricted to preserving D0 with the PME status acknowledgement masked.
pub fn pmcsr_write(current: u16, offset: u16, width: u32, requested: u64) -> bool {
    match (offset, width) {
        (0, 16) => (requested ^ u64::from(current)) & !0x8003 == 0,
        (0..=1, 8) if current & 3 == 0 => {
            requested == u64::from(((current & 0x7fff) >> (offset * 8)) & 0xff)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_s5_only_retires_pending_wake_and_button() {
        for status in 0..=u16::MAX {
            assert_eq!(s5_status_ack(status), status & 0x8100);
        }
    }

    #[test]
    fn fch_preserve_only_changes_the_selected_field() {
        for current in 0..=u8::MAX {
            for (offset, expected) in [
                (0x288, current | 2),
                (0x2b0, (current & 0xf3) | 4),
                (0x3bb, current | 64),
            ] {
                assert!(amd_fch_field(offset, || current, expected));
                for bit in 0..8 {
                    assert!(!amd_fch_field(offset, || current, expected ^ (1 << bit)));
                }
                assert!(!amd_fch_field(
                    offset + 1,
                    || panic!("unrelated register read"),
                    expected
                ));
            }
        }
    }

    #[test]
    fn pews_zero_does_not_acknowledge_other_events() {
        for current in 0..=u8::MAX {
            assert_eq!(pm1_status_write(current, current & !0x40), Some(0));
            assert_eq!(pm1_status_write(current, 0x40), Some(0x40));
            assert_eq!(pm1_status_write(current, 0xc0), None);
        }
        assert_eq!(pm1_status_write(0x40, 0x80), None);
    }

    #[test]
    fn pmcsr_split_update_preserves_power_and_pme_status() {
        for current in [0, 0x8000, 0x0108, 0x81fc] {
            let target = current & 0x7ffc;
            assert!(pmcsr_write(current, 0, 16, u64::from(target)));
            for (offset, byte) in target.to_le_bytes().into_iter().enumerate() {
                assert!(pmcsr_write(current, offset as u16, 8, u64::from(byte)));
                for bit in 0..8 {
                    assert!(!pmcsr_write(
                        current,
                        offset as u16,
                        8,
                        u64::from(byte) ^ (1 << bit)
                    ));
                }
            }
        }
        assert!(!pmcsr_write(3, 0, 8, 0));
        assert!(!pmcsr_write(0, 0, 8, 0x100));
        assert!(!pmcsr_write(0, 2, 8, 0));
        assert!(!pmcsr_write(0, 0, 32, 0));
        assert!(!pmcsr_write(0, 0, 16, 4));
        assert!(pmcsr_write(0, 0, 16, 0x8003));
    }
}
