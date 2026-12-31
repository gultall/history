use core::str;

pub(crate) struct Entry {
    pub version: (u8, u8, Option<u8>),
    pub address: u64,
    pub size: usize,
    pub count: Option<usize>,
    pub end_required: bool,
}

fn checksum(bytes: &[u8]) -> bool {
    bytes.iter().copied().fold(0u8, u8::wrapping_add) == 0
}

impl Entry {
    pub fn length(prefix: &[u8], wide: bool) -> Option<usize> {
        let (anchor, offset, minimum): (&[u8], _, _) = if wide {
            (b"_SM3_", 6, 24)
        } else {
            (b"_SM_", 5, 31)
        };
        let length = usize::from(*prefix.get(offset)?);
        (prefix.starts_with(anchor) && length >= minimum).then_some(length)
    }

    pub fn parse(bytes: &[u8], wide: bool) -> Option<Self> {
        if Self::length(bytes, wide)? != bytes.len() || !checksum(bytes) {
            return None;
        }
        if wide {
            return (bytes[7] >= 3 && bytes[10] == 1).then(|| Self {
                version: (bytes[7], bytes[8], Some(bytes[9])),
                size: u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize,
                address: u64::from_le_bytes(bytes[16..24].try_into().unwrap()),
                count: None,
                end_required: true,
            });
        }
        if bytes[6] < 2 || &bytes[16..21] != b"_DMI_" || !checksum(&bytes[16..31]) {
            return None;
        }
        Some(Self {
            version: (bytes[6], bytes[7], None),
            size: usize::from(u16::from_le_bytes(bytes[22..24].try_into().unwrap())),
            address: u64::from(u32::from_le_bytes(bytes[24..28].try_into().unwrap())),
            count: Some(usize::from(u16::from_le_bytes(
                bytes[28..30].try_into().unwrap(),
            ))),
            end_required: (bytes[6], bytes[7]) >= (2, 2),
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Text {
    bytes: [u8; 64],
    len: usize,
}

impl Text {
    fn new(raw: &[u8]) -> Option<Self> {
        let text = str::from_utf8(raw).ok()?.trim();
        let mut bytes = [0; 64];
        if text.is_empty() || text.chars().any(char::is_control) {
            return None;
        }
        bytes
            .get_mut(..text.len())?
            .copy_from_slice(text.as_bytes());
        Some(Self {
            bytes,
            len: text.len(),
        })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Identity {
    pub chassis_type: Option<u8>,
    pub manufacturer: Option<Text>,
    pub product_name: Option<Text>,
    pub product_version: Option<Text>,
    pub product_sku: Option<Text>,
    pub firmware_vendor: Option<Text>,
    pub firmware_version: Option<Text>,
    pub firmware_date: Option<Text>,
    pub board_manufacturer: Option<Text>,
    pub board_product: Option<Text>,
    pub populated_slots: usize,
    pub total_slots: usize,
    pub unknown_slots: usize,
}

impl Identity {
    pub(crate) const EMPTY: Self = Self {
        chassis_type: None,
        manufacturer: None,
        product_name: None,
        product_version: None,
        product_sku: None,
        firmware_vendor: None,
        firmware_version: None,
        firmware_date: None,
        board_manufacturer: None,
        board_product: None,
        populated_slots: 0,
        total_slots: 0,
        unknown_slots: 0,
    };

    pub(crate) fn parse(
        mut table: &[u8],
        count: Option<usize>,
        end_required: bool,
    ) -> Option<Self> {
        let mut result = Self::EMPTY;
        let mut seen = [false; 4];
        let mut records = 0;
        while count != Some(records) && !table.is_empty() {
            let kind = table[0];
            let length = usize::from(*table.get(1)?);
            if length < 4 {
                return None;
            }
            let (formatted, tail) = table.split_at_checked(length)?;
            let end = tail.windows(2).position(|pair| pair == [0, 0])?;
            let strings = &tail[..end];
            table = &tail[end + 2..];
            records += 1;
            if kind == 127 {
                return (length == 4
                    && strings.is_empty()
                    && count.is_none_or(|n| n == records && table.is_empty()))
                .then_some(result);
            }
            if kind == 17 {
                result.total_slots += 1;
                match formatted.get(0x0c..0x0e) {
                    Some([0, 0]) => (),
                    Some([0xff, 0xff]) | None => result.unknown_slots += 1,
                    Some(_) => result.populated_slots += 1,
                }
            }
            if kind > 3 || core::mem::replace(&mut seen[usize::from(kind)], true) {
                continue;
            }
            let string = |offset| -> Option<Text> {
                let index = usize::from(*formatted.get(offset)?).checked_sub(1)?;
                Text::new(strings.split(|&byte| byte == 0).nth(index)?)
            };
            match kind {
                0 if length >= 0x12 => {
                    result.firmware_vendor = string(4);
                    result.firmware_version = string(5);
                    result.firmware_date = string(8);
                }
                1 if length >= 8 => {
                    result.manufacturer = string(4);
                    result.product_name = string(5);
                    result.product_version = string(6);
                    result.product_sku = string(25);
                }
                2 if length >= 6 => {
                    result.board_manufacturer = string(4);
                    result.board_product = string(5);
                }
                3 if length >= 9 => {
                    let chassis = formatted[5] & 0x7f;
                    result.chassis_type = (chassis != 0).then_some(chassis);
                }
                _ => {}
            }
        }
        (!end_required && records != 0 && table.is_empty() && count == Some(records))
            .then_some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SYSTEM: &[u8] = b"\x01\x08\x01\0\x01\x02\x03\0Lenovo\0Code\0ThinkPad Test\0\0";
    const END: &[u8] = &[127, 4, 0xff, 0xff, 0, 0];

    #[test]
    fn validates_entry_point_checksums_and_bounds() {
        let mut wide = [0; 24];
        wide[..11].copy_from_slice(b"_SM3_\0\x18\x03\x08\0\x01");
        wide[12..16].copy_from_slice(&4096u32.to_le_bytes());
        wide[16..24].copy_from_slice(&0x123456789u64.to_le_bytes());
        wide[5] = 0u8.wrapping_sub(wide.iter().copied().fold(0, u8::wrapping_add));
        let entry = Entry::parse(&wide, true).unwrap();
        assert!(entry.end_required);
        assert_eq!(entry.version, (3, 8, Some(0)));
        assert_eq!(
            (entry.address, entry.size, entry.count),
            (0x123456789, 4096, None)
        );
        assert!(Entry::parse(&wide[..23], true).is_none());
        wide[16] ^= 1;
        assert!(Entry::parse(&wide, true).is_none());

        let mut legacy = [0; 31];
        legacy[..8].copy_from_slice(b"_SM_\0\x1f\x02\x08");
        legacy[16..21].copy_from_slice(b"_DMI_");
        legacy[22..24].copy_from_slice(&32u16.to_le_bytes());
        legacy[24..28].copy_from_slice(&0x12345u32.to_le_bytes());
        legacy[28] = 3;
        legacy[21] = 0u8.wrapping_sub(legacy[16..].iter().copied().fold(0, u8::wrapping_add));
        legacy[4] = 0u8.wrapping_sub(legacy.iter().copied().fold(0, u8::wrapping_add));
        let entry = Entry::parse(&legacy, false).unwrap();
        assert_eq!(entry.version, (2, 8, None));
        assert_eq!(
            (entry.address, entry.size, entry.count),
            (0x12345, 32, Some(3))
        );
        legacy[21] = legacy[21].wrapping_add(1);
        legacy[4] = legacy[4].wrapping_sub(1);
        assert!(Entry::parse(&legacy, false).is_none());
    }

    #[test]
    fn broken_string_indexes_are_local_to_the_field() {
        let mut bytes = [SYSTEM, END].concat();
        bytes[6] = 4;
        let data = Identity::parse(&bytes, None, true).unwrap();
        assert_eq!(data.manufacturer.unwrap().bytes(), b"Lenovo");
        assert_eq!(data.product_name.unwrap().bytes(), b"Code");
        assert!(data.product_version.is_none());
        assert!(data.product_sku.is_none());
        assert!(data.chassis_type.is_none());
        assert!(data.firmware_date.is_none());
        assert!(data.firmware_vendor.is_none());
        assert!(data.firmware_version.is_none());
    }

    #[test]
    fn undersized_identity_record_is_ignored_without_losing_other_records() {
        let short_firmware = b"\x00\x09\x00\x00\x01\x01\x00\x00\x01Too short\0\0";
        let bytes = [short_firmware.as_slice(), SYSTEM, END].concat();
        let identity = Identity::parse(&bytes, None, true).unwrap();
        assert!(identity.firmware_vendor.is_none());
        assert!(identity.firmware_version.is_none());
        assert!(identity.firmware_date.is_none());
        assert_eq!(identity.manufacturer.unwrap().bytes(), b"Lenovo");
    }

    #[test]
    fn logs_board_identity_and_counts_populated_reported_slots() {
        let board = b"\x02\x06\x02\0\x01\x02Lenovo\0Board\0\0";
        let slot = |size: u16| {
            let mut record = [0; 16];
            record[0] = 17;
            record[1] = 14;
            record[12..14].copy_from_slice(&size.to_le_bytes());
            record
        };
        let bytes = [
            board.as_slice(),
            &slot(0),
            &slot(4096),
            &slot(u16::MAX),
            END,
        ]
        .concat();
        let identity = Identity::parse(&bytes, None, true).unwrap();
        assert_eq!(identity.board_product.unwrap().bytes(), b"Board");
        assert_eq!(
            (
                identity.populated_slots,
                identity.total_slots,
                identity.unknown_slots
            ),
            (1, 3, 1)
        );
    }

    #[test]
    fn malformed_or_unterminated_table_does_not_publish_partial_identity() {
        let mut bytes = [SYSTEM, END].concat();
        for limit in 0..bytes.len() {
            assert!(Identity::parse(&bytes[..limit], None, true).is_none());
        }
        assert!(Identity::parse(&bytes, Some(2), true).is_some());
        assert!(Identity::parse(&bytes, Some(3), true).is_none());
        assert!(Identity::parse(SYSTEM, Some(1), false).is_some());
        bytes[1] = 3;
        assert!(Identity::parse(&bytes, None, true).is_none());
    }
}
