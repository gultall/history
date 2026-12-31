//! Fixed-length overwrite editing. History stores displaced runs in one arena.
//! A completed Save changes the comparison baseline without invalidating Undo.
use crate::{Buffer, Result};
use core::ops::Range;

pub(super) struct Document {
    pub bytes: Buffer<u8>,
    pub original: Buffer<u8>,
    pub cursor: usize,
    pub anchor: usize,
    differences: usize,
    edits: Buffer<Range<usize>>,
    removed: Buffer<u8>,
}

impl Document {
    pub fn new(original: Buffer<u8>) -> Result<Self> {
        let mut bytes = Buffer::new();
        bytes.append(&original)?;
        Ok(Self {
            bytes,
            original,
            cursor: 0,
            anchor: 0,
            differences: 0,
            edits: Buffer::new(),
            removed: Buffer::new(),
        })
    }

    pub fn dirty(&self) -> bool {
        self.differences != 0
    }

    pub fn saved(&mut self) {
        self.original.copy_from_slice(&self.bytes);
        self.differences = 0;
    }

    pub fn select(&mut self, at: usize, extend: bool) {
        self.cursor = at.min(self.bytes.len().saturating_sub(1));
        if !extend {
            self.anchor = self.cursor;
        }
    }

    pub fn selection(&self) -> Range<usize> {
        self.anchor.min(self.cursor)..(self.anchor.max(self.cursor) + 1).min(self.bytes.len())
    }

    fn put(&mut self, at: usize, byte: u8) {
        self.differences -= usize::from(self.bytes[at] != self.original[at]);
        self.bytes[at] = byte;
        self.differences += usize::from(byte != self.original[at]);
    }

    pub fn overwrite_at(&mut self, start: usize, data: &[u8]) -> Result<()> {
        if data.is_empty() || data.len() > self.bytes.len().saturating_sub(start) {
            return Err(-22);
        }
        let range = start..start + data.len();
        if &self.bytes[range.clone()] != data {
            self.edits.reserve_additional(1)?;
            self.removed.append(&self.bytes[range.clone()])?;
            self.edits.push(range.clone());
            for (i, &byte) in data.iter().enumerate() {
                self.put(start + i, byte);
            }
        }
        self.select(range.end, false);
        Ok(())
    }

    pub fn undo(&mut self) {
        if let Some(range) = self.edits.pop() {
            self.select(range.start, false);
            for at in range.rev() {
                let byte = self.removed.pop().unwrap();
                self.put(at, byte);
            }
        }
    }

    pub fn find(&mut self, pattern: &[u8]) -> bool {
        if pattern.is_empty() {
            return false;
        }
        let start = self.cursor + 1;
        let mut windows = self.bytes.windows(pattern.len());
        let split = start.min(windows.len());
        let found = windows
            .clone()
            .skip(split)
            .position(|w| w == pattern)
            .map(|i| i + split)
            .or_else(|| windows.by_ref().take(split).position(|w| w == pattern));
        if let Some(at) = found {
            self.select(at, false);
            self.anchor = at + pattern.len() - 1;
            true
        } else {
            false
        }
    }
}

pub(super) fn parse(text: &[u8], ascii: bool) -> Result<Buffer<u8>> {
    let mut data = Buffer::new();
    if ascii {
        if !text.iter().all(|b| matches!(b, 32..=126)) {
            return Err(-22);
        }
        data.append(text)?;
    } else {
        let mut high = None;
        for &b in text {
            if b.is_ascii_whitespace() && high.is_none() {
                continue;
            }
            let n = (b as char).to_digit(16).ok_or(-22)? as u8;
            if let Some(h) = high.take() {
                data.reserve_additional(1)?;
                data.push(h << 4 | n);
            } else {
                high = Some(n)
            }
        }
        if high.is_some() {
            return Err(-22);
        }
    }
    if data.is_empty() {
        return Err(-22);
    }
    Ok(data)
}

pub(super) fn offset(text: &[u8], length: usize) -> Result<usize> {
    let s = core::str::from_utf8(text).map_err(|_| -22)?;
    let at = if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        usize::from_str_radix(hex, 16)
    } else {
        s.parse()
    }
    .map_err(|_| -22)?;
    (at < length).then_some(at).ok_or(-22)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_survives_save_and_tracks_actual_differences() {
        let mut d = Document::new(parse(b"ff 00 80", false).unwrap()).unwrap();
        d.overwrite_at(d.cursor, b"Hi").unwrap();
        assert!(d.dirty());
        d.saved();
        d.undo();
        assert!(d.dirty());
        assert_eq!(&*d.bytes, &[255, 0, 128]);
        d.overwrite_at(d.cursor, b"Hi").unwrap();
        assert!(!d.dirty());
        assert!(d.overwrite_at(d.cursor, b"ab").is_err());
        assert_eq!(&*d.bytes, b"Hi\x80");
        d.undo();
        assert_eq!(&*d.bytes, &[255, 0, 128]);
    }
    #[test]
    fn search_wraps_with_overlapping_matches_and_selects_the_full_run() {
        let mut d = Document::new(parse(b"aaaa", true).unwrap()).unwrap();
        for at in [1, 2, 0] {
            assert!(d.find(b"aa"));
            assert_eq!(d.selection(), at..at + 2);
        }
        assert!(!d.find(b"aaaaa"));
        assert!(!d.find(b""));
        assert_eq!(d.selection(), 0..2);
    }
    #[test]
    fn malformed_queries_and_eof_are_rejected() {
        for bad in ["", "xyz", "a b", "aab", "  "] {
            assert!(parse(bad.as_bytes(), false).is_err());
        }
        assert!(parse(&[0xff], true).is_err());
        assert_eq!(offset(b"0x10", 17), Ok(16));
        assert_eq!(offset(b"10", 17), Ok(10));
        assert!(offset(b"17", 17).is_err());
        assert!(offset(b"0", 0).is_err());
        assert!(offset(b"18446744073709551616", 1).is_err());
    }
}
