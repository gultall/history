//! Firmware PCI configuration discovery and BAR address arithmetic.
use core::ops::Range;

pub mod mcfg;

pub fn overlaps(a: &Range<u64>, b: &Range<u64>) -> bool {
    a.start < b.end && b.start < a.end
}

/// Find the highest naturally aligned, free BAR base within a host aperture.
/// The callback returns the start of an overlapping reservation, if any.
pub fn highest_fit(
    aperture: Range<u64>,
    size: u64,
    mut conflict: impl FnMut(Range<u64>) -> Option<u64>,
) -> Option<u64> {
    if !size.is_power_of_two() {
        return None;
    }
    let mut end = aperture.end;
    loop {
        let base = end.checked_sub(size)? & !(size - 1);
        if base < aperture.start {
            return None;
        }
        match conflict(base..base + size) {
            None => return Some(base),
            Some(start) if start < end => end = start,
            _ => return None,
        }
    }
}

/// Every legal BAR size divides its nonzero base. This upper bound reserves
/// the largest naturally aligned extent that could belong to a live BAR,
/// without disabling decode or writing a size probe into that BAR.
pub fn assigned_envelope(base: u64) -> Option<Range<u64>> {
    (base != 0).then(|| base..base.saturating_add(1 << base.trailing_zeros()))
}

/// Decode the standard PCI bridge memory aperture. The upper dwords are
/// supplied only for a bridge's 64-bit prefetchable window.
pub fn bridge_window(
    base: u16,
    limit: u16,
    upper_base: u32,
    upper_limit: u32,
) -> Option<Range<u64>> {
    let start = (u64::from(upper_base) << 32) | (u64::from(base & 0xfff0) << 16);
    let last = (u64::from(upper_limit) << 32) | (u64::from(limit & 0xfff0) << 16) | 0xfffff;
    (start <= last).then(|| start..last.saturating_add(1))
}

/// Serial bus / USB / xHCI programming interface.
pub const XHCI_CLASS: u32 = 0x0c_03_30;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_excludes_bridge_and_firmware_at_laptop_addresses() {
        let bridge = bridge_window(1, 0x0ff1, 0x40, 0x40).unwrap();
        assert_eq!(bridge, 0x4000000000..0x4010000000);
        let endpoint = assigned_envelope(0x401ffff000).unwrap();
        assert_eq!(endpoint, 0x401ffff000..0x4020000000);
        let reserved = 0x401fffc000..0x401ffff000;
        let aperture = 0x4000000000..0x4020000000;
        assert_eq!(
            highest_fit(aperture, 0x1000, |candidate| {
                [&bridge, &endpoint, &reserved]
                    .into_iter()
                    .find(|range| overlaps(range, &candidate))
                    .map(|range| range.start)
            }),
            Some(0x401fffb000)
        );
    }

    #[test]
    fn reject_full_or_invalid_window() {
        assert_eq!(highest_fit(0x3000..0x5000, 0x2000, |_| None), None);
        assert_eq!(highest_fit(0x3000..0x5000, 0x1000, |_| Some(0x2000)), None);
        assert_eq!(highest_fit(0..u64::MAX, 3, |_| None), None);
        assert_eq!(bridge_window(0xfff0, 0, 0, 0), None);
    }
}
