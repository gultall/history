//! Filesystem volume label decoding and normalization for ext4, FAT32, and exFAT.

// FAT volumes in Gultall use the same CP437 encoding as the FAT worker.
pub(crate) const CP437: [u16; 128] = [
    0x00c7, 0x00fc, 0x00e9, 0x00e2, 0x00e4, 0x00e0, 0x00e5, 0x00e7, 0x00ea, 0x00eb, 0x00e8, 0x00ef,
    0x00ee, 0x00ec, 0x00c4, 0x00c5, 0x00c9, 0x00e6, 0x00c6, 0x00f4, 0x00f6, 0x00f2, 0x00fb, 0x00f9,
    0x00ff, 0x00d6, 0x00dc, 0x00a2, 0x00a3, 0x00a5, 0x20a7, 0x0192, 0x00e1, 0x00ed, 0x00f3, 0x00fa,
    0x00f1, 0x00d1, 0x00aa, 0x00ba, 0x00bf, 0x2310, 0x00ac, 0x00bd, 0x00bc, 0x00a1, 0x00ab, 0x00bb,
    0x2591, 0x2592, 0x2593, 0x2502, 0x2524, 0x2561, 0x2562, 0x2556, 0x2555, 0x2563, 0x2551, 0x2557,
    0x255d, 0x255c, 0x255b, 0x2510, 0x2514, 0x2534, 0x252c, 0x251c, 0x2500, 0x253c, 0x255e, 0x255f,
    0x255a, 0x2554, 0x2569, 0x2566, 0x2560, 0x2550, 0x256c, 0x2567, 0x2568, 0x2564, 0x2565, 0x2559,
    0x2558, 0x2552, 0x2553, 0x256b, 0x256a, 0x2518, 0x250c, 0x2588, 0x2584, 0x258c, 0x2590, 0x2580,
    0x03b1, 0x00df, 0x0393, 0x03c0, 0x03a3, 0x03c3, 0x00b5, 0x03c4, 0x03a6, 0x0398, 0x03a9, 0x03b4,
    0x221e, 0x03c6, 0x03b5, 0x2229, 0x2261, 0x00b1, 0x2265, 0x2264, 0x2320, 0x2321, 0x00f7, 0x2248,
    0x00b0, 0x2219, 0x00b7, 0x221a, 0x207f, 0x00b2, 0x25a0, 0x00a0,
];

pub(crate) fn decode_fat_byte(byte: u8) -> char {
    if byte < 128 {
        char::from(byte)
    } else {
        char::from_u32(u32::from(CP437[usize::from(byte - 128)])).unwrap()
    }
}

#[derive(Clone, Copy)]
pub(crate) struct VolumeLabel {
    bytes: [u8; 64],
    len: usize,
}

impl VolumeLabel {
    pub(crate) const EMPTY: Self = Self {
        bytes: [0; 64],
        len: 0,
    };

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }

    pub(crate) fn from_utf8_trimmed(raw: &[u8]) -> Self {
        let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
        let Ok(text) = core::str::from_utf8(&raw[..end]) else {
            return Self::EMPTY;
        };
        if text.chars().any(char::is_control) {
            return Self::EMPTY;
        }
        let trimmed = text.trim();
        if trimmed.len() > Self::EMPTY.bytes.len() {
            return Self::EMPTY;
        }
        let mut label = Self::EMPTY;
        label.bytes[..trimmed.len()].copy_from_slice(trimmed.as_bytes());
        label.len = trimmed.len();
        label
    }

    pub(crate) fn from_fat11(raw: &[u8]) -> Self {
        let mut trimmed = raw;
        while trimmed.last() == Some(&b' ') || trimmed.last() == Some(&0) {
            trimmed = &trimmed[..trimmed.len() - 1];
        }
        while trimmed.first() == Some(&b' ') {
            trimmed = &trimmed[1..];
        }
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(b"NO NAME") {
            return Self::EMPTY;
        }
        let mut text = [0; 44];
        let mut len = 0;
        for (index, &byte) in trimmed.iter().enumerate() {
            let byte = if index == 0 && byte == 0x05 {
                0xe5
            } else {
                byte
            };
            if byte < 0x20 || byte == 0x7f {
                return Self::EMPTY;
            }
            let mut utf8 = [0; 4];
            let encoded = decode_fat_byte(byte).encode_utf8(&mut utf8).as_bytes();
            if len + encoded.len() > text.len() {
                return Self::EMPTY;
            }
            text[len..len + encoded.len()].copy_from_slice(encoded);
            len += encoded.len();
        }
        Self::from_utf8_trimmed(&text[..len])
    }

    pub(crate) fn from_utf16le(raw: &[u8], chars: usize) -> Self {
        if chars > raw.len() / 2 {
            return Self::EMPTY;
        }
        let units = (0..chars).map(|i| u16::from_le_bytes([raw[i * 2], raw[i * 2 + 1]]));
        let mut raw_utf8 = [0u8; 64];
        let mut len = 0;
        for decoded in char::decode_utf16(units) {
            let Ok(ch) = decoded else {
                return Self::EMPTY;
            };
            if ch.is_control() {
                return Self::EMPTY;
            }
            let mut buf = [0; 4];
            let encoded = ch.encode_utf8(&mut buf).as_bytes();
            if len + encoded.len() > raw_utf8.len() {
                return Self::EMPTY;
            }
            raw_utf8[len..len + encoded.len()].copy_from_slice(encoded);
            len += encoded.len();
        }
        Self::from_utf8_trimmed(&raw_utf8[..len])
    }
}

#[cfg(test)]
mod tests {
    use super::VolumeLabel;

    fn utf16le(units: &[u16]) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(units.len() * 2);
        for &u in units {
            bytes.extend_from_slice(&u.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn ext4_rejects_control_characters_instead_of_stripping_them() {
        // Raw bytes 42 41 09 43 4b 55 50 ("BA\tCKUP") must normalize to unlabeled.
        assert_eq!(VolumeLabel::from_utf8_trimmed(b"BA\tCKUP\0\0").bytes(), b"");
        assert_eq!(VolumeLabel::from_utf8_trimmed(b"\tBACKUP\0").bytes(), b"");
        assert_eq!(VolumeLabel::from_utf8_trimmed(b"BACKUP\n\0").bytes(), b"");
        assert_eq!(VolumeLabel::from_utf8_trimmed(b"BA\x7fCKUP").bytes(), b"");
        // C1 control U+0085 (NEL)
        assert_eq!(
            VolumeLabel::from_utf8_trimmed("BA\u{0085}CKUP".as_bytes()).bytes(),
            b""
        );
        // Invalid UTF-8
        assert_eq!(VolumeLabel::from_utf8_trimmed(b"BA\xffCKUP").bytes(), b"");
        // Valid trimmed labels remain intact.
        assert_eq!(
            VolumeLabel::from_utf8_trimmed(b"  BACKUP  \0\0").bytes(),
            b"BACKUP"
        );
        assert_eq!(
            VolumeLabel::from_utf8_trimmed(b"My Drive\0ignored").bytes(),
            b"My Drive"
        );
    }

    #[test]
    fn fat11_rejects_control_bytes_and_preserves_valid_cp437() {
        assert_eq!(VolumeLabel::from_fat11(b"BA\tCKUP    ").bytes(), b"");
        assert_eq!(VolumeLabel::from_fat11(b"\tBACKUP    ").bytes(), b"");
        assert_eq!(VolumeLabel::from_fat11(b"BACKUP\x0a    ").bytes(), b"");
        assert_eq!(VolumeLabel::from_fat11(b"BA\x7fCKUP    ").bytes(), b"");
        assert_eq!(VolumeLabel::from_fat11(b"BA\0CKUP    ").bytes(), b"");
        assert_eq!(VolumeLabel::from_fat11(b"NO NAME    ").bytes(), b"");
        assert_eq!(VolumeLabel::from_fat11(b"           ").bytes(), b"");
        assert_eq!(VolumeLabel::from_fat11(b"BACKUP     ").bytes(), b"BACKUP");
        assert_eq!(
            VolumeLabel::from_fat11(b"\x05TEST      ").bytes(),
            "σTEST".as_bytes()
        );
    }

    #[test]
    fn exfat_utf16le_rejects_controls_and_unpaired_surrogates() {
        let tab = utf16le(&[0x0042, 0x0041, 0x0009, 0x0043, 0x004b, 0x0055, 0x0050]);
        assert_eq!(VolumeLabel::from_utf16le(&tab, 7).bytes(), b"");

        let leading_nl = utf16le(&[0x000a, 0x0042, 0x0041]);
        assert_eq!(VolumeLabel::from_utf16le(&leading_nl, 3).bytes(), b"");

        let embedded_nul = utf16le(&[0x0042, 0x0000, 0x0041]);
        assert_eq!(VolumeLabel::from_utf16le(&embedded_nul, 3).bytes(), b"");

        let surrogate = utf16le(&[0x0042, 0xd800, 0x0041]);
        assert_eq!(VolumeLabel::from_utf16le(&surrogate, 3).bytes(), b"");

        let valid = utf16le(&[0x0042, 0x0041, 0x0043, 0x004b, 0x0055, 0x0050, 0x0020]);
        assert_eq!(VolumeLabel::from_utf16le(&valid, 7).bytes(), b"BACKUP");
        assert_eq!(VolumeLabel::from_utf16le(&valid, 8).bytes(), b"");
    }
}
