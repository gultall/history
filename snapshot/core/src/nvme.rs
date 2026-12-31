//! Decode NVMe Identify data used by the block and idle power profiles.
use crate::{Error, block::Geometry};

/// Fixed fields and the first 16 four-byte LBA format entries.
pub const IDENTIFY_PREFIX_BYTES: usize = 128 + 16 * 4;

const POWER_STATES: usize = 32;
const POWER_DESCRIPTOR_OFFSET: usize = 2048;
const POWER_DESCRIPTOR_BYTES: usize = 32;

/// Build a table that moves each higher state directly to the deepest
/// advertised non-operational state within 25 ms round-trip latency,
/// after one second of inactivity. A zero entry disables its transition.
pub fn apst_policy(identify: &[u8; 4096]) -> Option<(u8, [u64; POWER_STATES])> {
    let max_state = usize::from(identify[263]);
    if identify[265] & 1 == 0 || max_state >= POWER_STATES {
        return None;
    }
    let target = (1..=max_state).rev().find(|&state| {
        let offset = POWER_DESCRIPTOR_OFFSET + state * POWER_DESCRIPTOR_BYTES;
        let descriptor = &identify[offset..offset + POWER_DESCRIPTOR_BYTES];
        let entry = u32::from_le_bytes(descriptor[4..8].try_into().unwrap());
        let exit = u32::from_le_bytes(descriptor[8..12].try_into().unwrap());
        descriptor[3] & 2 != 0 && u64::from(entry) + u64::from(exit) <= 25_000
    })?;
    let mut table = [0; POWER_STATES];
    table[..target].fill(((target as u64) << 3) | (1000 << 8));
    Some((target as u8, table))
}

/// The current driver transfers 512-byte logical blocks without metadata or
/// protection information. Reject namespaces outside that transfer profile.
pub fn namespace_geometry(ns: &[u8; IDENTIFY_PREFIX_BYTES]) -> Result<Geometry, Error> {
    let flbas = ns[26];
    let format = flbas & 0x0f;
    let offset = 128 + 4 * usize::from(format);
    let blocks = u64::from_le_bytes(ns[..8].try_into().unwrap());
    // FLBAS bit 4 describes metadata placement. It is inapplicable when
    // the selected format's metadata size is zero.
    if blocks == 0
        || flbas & 0xe0 != 0
        || format > ns[25]
        || ns[29] & 7 != 0
        || ns[offset..offset + 3] != [0, 0, 9]
    {
        return Err(Error::Unsupported);
    }
    Ok(Geometry {
        logical_size: 512,
        blocks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apst_selects_non_operational_state_within_latency_budget() {
        let mut ctrl = [0u8; 4096];
        ctrl[263] = 5;
        ctrl[265] = 1;
        let ps3 = 2048 + 3 * 32;
        let ps4 = ps3 + 32;
        ctrl[ps3 + 3] = 2;
        ctrl[ps3 + 8..ps3 + 12].copy_from_slice(&1_500u32.to_le_bytes());
        ctrl[ps4 + 3] = 2;
        ctrl[ps4 + 4..ps4 + 8].copy_from_slice(&5_000u32.to_le_bytes());
        ctrl[ps4 + 8..ps4 + 12].copy_from_slice(&25_000u32.to_le_bytes());
        let (target, table) = apst_policy(&ctrl).unwrap();
        assert_eq!(target, 3);
        assert_eq!(&table[..3], &[0x3e818; 3]);
        assert_eq!(&table[3..], &[0; 29]);

        ctrl[263] = 32;
        assert!(apst_policy(&ctrl).is_none());
        ctrl[263] = 5;
        ctrl[265] = 0;
        assert!(apst_policy(&ctrl).is_none());
    }

    fn samsung_namespace() -> [u8; IDENTIFY_PREFIX_BYTES] {
        // Relevant Identify Namespace fields from the M29a ThinkPad capture.
        let mut ns = [0; IDENTIFY_PREFIX_BYTES];
        ns[..8].copy_from_slice(&0x1dcf_32b0u64.to_le_bytes());
        ns[25] = 1; // Two advertised formats.
        ns[26] = 0x10;
        ns[130] = 9; // Format 0: 512 bytes, zero metadata.
        ns[134] = 12; // Format 1: 4096 bytes, zero metadata.
        ns
    }

    #[test]
    fn accepts_samsung_metadata_flag_with_zero_metadata() {
        let mut ns = samsung_namespace();
        let expected = Ok(Geometry {
            logical_size: 512,
            blocks: 0x1dcf_32b0,
        });
        assert_eq!(namespace_geometry(&ns), expected);
        ns[26] = 0;
        assert_eq!(namespace_geometry(&ns), expected);
    }

    #[test]
    fn rejects_metadata_protection_and_unsupported_formats() {
        for (offset, value) in [(128, 8), (29, 1), (26, 0x11), (26, 0x20)] {
            let mut ns = samsung_namespace();
            ns[offset] = value;
            assert_eq!(namespace_geometry(&ns), Err(Error::Unsupported));
        }
    }

    #[test]
    fn rejects_an_unadvertised_format_even_if_its_entry_looks_valid() {
        let mut ns = samsung_namespace();
        ns[26] = 0x12;
        ns[138] = 9;
        assert_eq!(namespace_geometry(&ns), Err(Error::Unsupported));
    }
}
