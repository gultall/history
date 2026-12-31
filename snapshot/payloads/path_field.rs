//! Counted path editor shared by graphical filesystem clients.
#[path = "text_edit.rs"]
mod text_edit;

use crate::{buffer::Buffer, desktop::Result};
use core::ops::Range;
pub(super) use text_edit::Pointer;
#[allow(unused_imports)]
pub(super) use text_edit::validate_paste as valid_paste;

// One inverse edit per non-secret field. Capture only displaced bytes.
// Programmatic resets must discard history with clear().
struct Undo {
    inserted: Range<usize>,
    removed: Buffer<u8>,
    cursor: text_edit::Cursor,
}

pub(super) struct Field {
    undo: Option<Undo>,
    pub revision: u64,
    pub bytes: Buffer<u8>,
    pub cursor: text_edit::Cursor,
    pub pointer: Pointer,
}

impl Field {
    pub fn empty() -> Self {
        Self {
            undo: None,
            revision: 0,
            bytes: Buffer::new(),
            cursor: Default::default(),
            pointer: Default::default(),
        }
    }

    pub fn new(bytes: &[u8]) -> Result<Self> {
        let mut field = Self::empty();
        field.bytes.append(bytes)?;
        field.cursor.place(bytes.len(), false);
        Ok(field)
    }

    #[allow(dead_code)]
    pub fn clear(&mut self) {
        self.undo = None;
        self.bytes.clear();
        self.pointer.clear();
        self.cursor.place(0, false);
    }

    fn undo(&mut self) -> Result<()> {
        if let Some(edit) = &self.undo {
            self.bytes
                .replace_bytes(edit.inserted.clone(), &edit.removed)?;
            self.revision = self.revision.wrapping_add(1);
            self.cursor = edit.cursor;
            self.pointer.clear();
            self.undo = None;
        }
        Ok(())
    }

    #[allow(dead_code)]
    pub fn select_all(&mut self) {
        self.cursor.select_all(self.bytes.len());
    }

    pub fn selection(&self) -> Range<usize> {
        self.cursor.selection()
    }

    #[allow(dead_code)]
    pub fn pointer_event(
        &mut self,
        area: crate::desktop::PixelRect,
        padding: usize,
        shift: bool,
        event: (u64, u64, u64),
    ) -> bool {
        self.pointer
            .event(&mut self.cursor, area, padding, shift, event)
    }

    pub fn replace(&mut self, range: Range<usize>, text: &[u8], limit: usize) -> Result<()> {
        let old_len = self.bytes.len();
        let retained = old_len - range.len();
        if text.len() > limit.saturating_sub(retained) {
            return Err(-36);
        }
        if range.is_empty() && text.is_empty() {
            return Ok(());
        }
        let mut removed = Buffer::new();
        removed.append(&self.bytes[range.clone()])?;
        self.bytes.replace_bytes(range.clone(), text)?;
        self.revision = self.revision.wrapping_add(1);
        self.undo = Some(Undo {
            inserted: range.start..range.start + text.len(),
            removed,
            cursor: self.cursor,
        });
        self.pointer.clear();
        self.cursor.place(range.start + text.len(), false);
        Ok(())
    }

    #[allow(dead_code)]
    pub fn paste(&mut self, text: &[u8]) -> Result<()> {
        self.paste_limited(text, usize::MAX)
    }

    pub fn paste_limited(&mut self, text: &[u8], limit: usize) -> Result<()> {
        text_edit::validate_paste(text)?;
        if !text.is_empty() {
            self.replace(self.selection(), text, limit)?;
        }
        Ok(())
    }

    #[allow(dead_code)]
    pub fn apply_clipboard(&mut self, text: &[u8], limit: usize) -> Result<()> {
        if text.is_empty() {
            self.replace(self.selection(), text, limit)
        } else {
            self.paste_limited(text, limit)
        }
    }

    #[allow(dead_code)] // The shared picker applies a pathname limit.
    pub fn key(&mut self, code: u64, shift: bool, ctrl: bool, locks: u64) -> Result<()> {
        self.key_limited(code, shift, ctrl, locks, usize::MAX)
    }

    pub fn key_limited(
        &mut self,
        code: u64,
        shift: bool,
        ctrl: bool,
        locks: u64,
        limit: usize,
    ) -> Result<()> {
        if ctrl && !shift && code == 44 {
            return self.undo();
        }
        if let Some((range, byte)) = self.cursor.key(&self.bytes, code, shift, ctrl, locks) {
            self.replace(range, byte.as_slice(), limit)?;
        }
        Ok(())
    }

    #[allow(dead_code)]
    pub fn digits(
        &mut self,
        code: u64,
        shift: bool,
        ctrl: bool,
        locks: u64,
        limit: usize,
    ) -> Result<()> {
        if ctrl && !shift && code == 44 {
            return self.undo();
        }
        if let Some((range, byte)) = self.cursor.key(&self.bytes, code, shift, ctrl, locks)
            && byte.is_none_or(|byte| byte.is_ascii_digit())
        {
            self.replace(range, byte.as_slice(), limit)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_restores_utf8_selection_after_paste_or_cut_and_forgets_resets() {
        let mut field = Field::new("éλ".as_bytes()).unwrap();
        field.select_all();
        field.paste(b"abc").unwrap();
        assert!(field.paste_limited(b"too long", 3).is_err());
        field.key(44, false, true, 0).unwrap();
        assert_eq!(&field.bytes[field.selection()], "éλ".as_bytes());
        field.apply_clipboard(b"", 10).unwrap();
        field.key(44, false, true, 0).unwrap();
        assert_eq!(&field.bytes[field.selection()], "éλ".as_bytes());
        field.paste(b"abc").unwrap();
        field.clear();
        field.key(44, false, true, 0).unwrap();
        assert!(field.bytes.is_empty());
    }

    #[test]
    fn shift_selection_replaces_whole_unicode_scalars_in_both_directions() {
        let mut field = Field::new("AΩB".as_bytes()).unwrap();
        field.key(105, false, false, 0).unwrap(); // Left, before B
        field.key(105, true, false, 0).unwrap(); // Shift+Left, across Ω
        assert_eq!(&field.bytes[field.selection()], "Ω".as_bytes());
        field.key(106, true, false, 0).unwrap();
        assert!(field.selection().is_empty());
        field.key(105, false, false, 0).unwrap();
        field.key(106, true, false, 0).unwrap();
        field.paste_limited("é".as_bytes(), 8).unwrap();
        assert_eq!(&*field.bytes, "AéB".as_bytes());
    }

    #[test]
    fn failed_paste_keeps_the_selection_and_native_bytes() {
        let mut field = Field::new(b"a\xff").unwrap();
        field.select_all();
        assert_eq!(field.paste_limited(b"too long", 2), Err(-36));
        assert_eq!(field.paste_limited(b"a\nb", 8), Err(-22));
        assert_eq!(&field.bytes[field.selection()], b"a\xff");
        field.apply_clipboard(b"", 2).unwrap();
        assert!(field.bytes.is_empty() && field.selection().is_empty());
    }
}
