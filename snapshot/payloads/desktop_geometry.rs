//! Geometry and bounded window titles shared by desktop processes.
#![allow(dead_code)]

use crate::desktop::{WINDOW_TITLE_MAX, is_title_char};

pub(super) const BORDER: i32 = 5;
pub(super) const TITLE_BAR: i32 = 24;
const TITLE_SLOP: u32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Point {
    pub x: i32,
    pub y: i32,
}

impl Point {
    pub fn near(self, other: Self) -> bool {
        self.x.abs_diff(other.x) <= TITLE_SLOP && self.y.abs_diff(other.y) <= TITLE_SLOP
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(self) -> i32 {
        self.x + self.w
    }

    pub fn bottom(self) -> i32 {
        self.y + self.h
    }

    pub fn intersection(self, other: Self) -> Self {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        Self::new(
            x,
            y,
            (self.right().min(other.right()) - x).max(0),
            (self.bottom().min(other.bottom()) - y).max(0),
        )
    }

    pub fn union(self, other: Self) -> Self {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Self::new(
            x,
            y,
            self.right().max(other.right()) - x,
            self.bottom().max(other.bottom()) - y,
        )
    }

    pub fn empty(self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    pub fn contains(self, p: Point) -> bool {
        (self.x..self.right()).contains(&p.x) && (self.y..self.bottom()).contains(&p.y)
    }

    pub fn content(self) -> Self {
        Self::new(
            self.x + BORDER,
            self.y + BORDER + TITLE_BAR,
            self.w - 2 * BORDER,
            self.h - 2 * BORDER - TITLE_BAR,
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Title {
    bytes: [u8; WINDOW_TITLE_MAX],
    len: u8,
}

impl Title {
    pub fn new(text: &[u8]) -> Option<Self> {
        if text.is_empty()
            || text.len() > WINDOW_TITLE_MAX
            || !core::str::from_utf8(text).ok()?.chars().all(is_title_char)
        {
            return None;
        }
        let mut bytes = [0; WINDOW_TITLE_MAX];
        bytes[..text.len()].copy_from_slice(text);
        Some(Self {
            bytes,
            len: u8::try_from(text.len()).ok()?,
        })
    }

    pub fn text(&self) -> &[u8] {
        &self.bytes[..usize::from(self.len)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::WindowTitle;

    #[test]
    fn title_accepts_printable_utf8_and_rejects_unsafe_inputs() {
        assert_eq!(
            Title::new("ααααα — Editor".as_bytes()).unwrap().text(),
            "ααααα — Editor".as_bytes()
        );
        assert_eq!(
            Title::new("notes-αβγ.txt — Editor".as_bytes())
                .unwrap()
                .text(),
            "notes-αβγ.txt — Editor".as_bytes()
        );
        // Exact 36-byte UTF-8 boundary (18 two-byte Greek scalars).
        let exact = "α".repeat(WINDOW_TITLE_MAX / 2);
        assert_eq!(exact.len(), WINDOW_TITLE_MAX);
        assert_eq!(
            Title::new(exact.as_bytes()).unwrap().text(),
            exact.as_bytes()
        );

        // Over length, empty, invalid UTF-8, controls, line/paragraph sep, bidi controls.
        assert!(Title::new(b"").is_none());
        assert!(Title::new(format!("{exact}a").as_bytes()).is_none());
        assert!(Title::new(b"bad\xffutf8").is_none());
        assert!(Title::new(b"line\nbreak").is_none());
        assert!(Title::new(b"null\0byte").is_none());
        assert!(Title::new(b"del\x7fchar").is_none());
        assert!(Title::new("c1\u{0085}nel".as_bytes()).is_none());
        assert!(Title::new("sep\u{2028}line".as_bytes()).is_none());
        assert!(Title::new("bidi\u{202E}rlo".as_bytes()).is_none());
        assert!(Title::new("iso\u{2066}lri".as_bytes()).is_none());
    }

    #[test]
    fn window_title_builder_preserves_utf8_truncates_and_sanitizes() {
        let untitled = WindowTitle::with_suffix(b"", " — Editor", "Editor");
        assert_eq!(untitled.text(), b"Editor");
        assert!(Title::new(untitled.text()).is_some());

        let greek = WindowTitle::with_suffix("ααααα".as_bytes(), " — Editor", "Editor");
        assert_eq!(greek.text(), "ααααα — Editor".as_bytes());
        assert!(Title::new(greek.text()).is_some());

        let mixed = WindowTitle::with_suffix("doc-Ω1.txt".as_bytes(), " — Editor", "Editor");
        assert_eq!(mixed.text(), "doc-Ω1.txt — Editor".as_bytes());
        assert!(Title::new(mixed.text()).is_some());

        // Long Greek name truncates on a UTF-8 boundary and fits within WINDOW_TITLE_MAX.
        let long_greek = "αβγδεζηθικλμνξοπρστυφχψω";
        let truncated = WindowTitle::with_suffix(long_greek.as_bytes(), " — Editor", "Editor");
        assert!(truncated.text().len() <= WINDOW_TITLE_MAX);
        let text = core::str::from_utf8(truncated.text()).unwrap();
        assert!(text.starts_with("αβγδεζηθικλ"));
        assert!(text.ends_with("... — Editor"));
        assert!(Title::new(truncated.text()).is_some());

        // Invalid UTF-8 bytes, controls, and bidi controls are escaped without losing neighbors.
        let raw = b"a\xff\nb\xe2\x80\xae\xce\xb1";
        let sanitized = WindowTitle::with_suffix(raw, " — Editor", "Editor");
        let text = core::str::from_utf8(sanitized.text()).unwrap();
        assert!(text.starts_with("a\\xFF\\x0Ab"));
        assert!(Title::new(sanitized.text()).is_some());

        // Prefix builder (Properties — <name>) preserves Greek and truncates cleanly.
        let props = WindowTitle::with_prefix("Properties — ", "ααααα".as_bytes());
        assert_eq!(props.text(), "Properties — ααααα".as_bytes());
        assert!(Title::new(props.text()).is_some());

        let long_props = WindowTitle::with_prefix("Properties — ", long_greek.as_bytes());
        assert!(long_props.text().len() <= WINDOW_TITLE_MAX);
        let ptext = core::str::from_utf8(long_props.text()).unwrap();
        assert!(ptext.starts_with("Properties — αβγδεζηθι"));
        assert!(ptext.ends_with("..."));
        assert!(Title::new(long_props.text()).is_some());
    }
}
