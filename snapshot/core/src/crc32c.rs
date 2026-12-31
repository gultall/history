//! Incremental Castagnoli CRC with a caller-supplied seed.

// Table n gives the contribution of one byte followed by n zero bytes.
const fn crc_tables() -> [[u32; 256]; 8] {
    let mut tables = [[0; 256]; 8];
    let mut i = 0;
    while i < 256 {
        let mut crc = i as u32;
        let mut n = 0;
        while n < tables.len() {
            let mut bit = 0;
            while bit < 8 {
                crc = (crc >> 1) ^ (0x82f6_3b78 & 0u32.wrapping_sub(crc & 1));
                bit += 1;
            }
            tables[n][i] = crc;
            n += 1;
        }
        i += 1;
    }
    tables
}

static TABLES: [[u32; 256]; 8] = crc_tables();

pub fn crc32c(mut crc: u32, bytes: &[u8]) -> u32 {
    // Slicing by eight breaks the byte-at-a-time dependency chain without
    // requiring SSE4.2. The incoming CRC affects only the first four bytes.
    let (chunks, tail) = bytes.as_chunks::<8>();
    for &[a, b, c, d, e, f, g, h] in chunks {
        let [a, b, c, d] = (crc ^ u32::from_le_bytes([a, b, c, d])).to_le_bytes();
        crc = TABLES[7][a as usize]
            ^ TABLES[6][b as usize]
            ^ TABLES[5][c as usize]
            ^ TABLES[4][d as usize]
            ^ TABLES[3][e as usize]
            ^ TABLES[2][f as usize]
            ^ TABLES[1][g as usize]
            ^ TABLES[0][h as usize];
    }
    tail.iter().fold(crc, |crc, &byte| {
        (crc >> 8) ^ TABLES[0][((crc as u8) ^ byte) as usize]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn castagnoli_check_value() {
        assert_eq!(!crc32c(u32::MAX, b"123456789"), 0xe306_9283);
    }

    #[test]
    fn unaligned_chunks_and_tails_match_incremental_bytes() {
        let data: [u8; 264] = core::array::from_fn(|i| i as u8);
        for offset in 0..8 {
            let bytes = &data[offset..offset + 256];
            let seed = 0x1234_abcd;
            let mut expected = seed;
            for n in 0..=bytes.len() {
                assert_eq!(crc32c(seed, &bytes[..n]), expected);
                if n < bytes.len() {
                    expected = crc32c(expected, &bytes[n..n + 1]);
                }
            }
        }
    }
}
