//! File action popup and Open With panel used by File Manager and Find.

#[path = "file_ui/chooser.rs"]
mod chooser;
#[path = "file_ui/popup.rs"]
mod popup;
pub(super) use chooser::OpenWith;
pub(super) use popup::Popup;

pub(super) use crate::desktop::PixelRect;
pub(super) use crate::ui_dialogs::{dialog_paint::*, modal};

const OVERLAY: u32 = 0x182432;
const OUTLINE: u32 = 0x8396ae;
const SELECTED: u32 = 0x174681;

fn inset(r: PixelRect, n: usize) -> PixelRect {
    rect(
        r.x + n,
        r.y + n,
        r.width.saturating_sub(2 * n),
        r.height.saturating_sub(2 * n),
    )
}

pub(super) fn bevel(paint: &mut Paint<'_>, r: PixelRect, rim: u32, face: u32, light: u32) {
    if r.width < 3 || r.height < 3 {
        return;
    }
    paint.fill(rect(r.x + 1, r.y, r.width - 2, r.height), rim);
    paint.fill(rect(r.x, r.y + 1, r.width, r.height - 2), rim);
    let inner = inset(r, 1);
    paint.fill(inner, face);
    paint.fill(rect(inner.x, inner.y, inner.width, 1), light);
}

fn shadow(paint: &mut Paint<'_>, r: PixelRect) {
    paint.fill(rect(r.x + 4, r.y + 4, r.width, r.height), 0x0c131c);
}

pub(super) fn document(paint: &mut Paint<'_>, x: usize, y: usize, scale: usize) {
    let mut draw = |dx, dy, w, h, color| {
        paint.fill(
            rect(x + dx * scale, y + dy * scale, w * scale, h * scale),
            color,
        );
    };
    draw(0, 0, 9, 13, 0x9eaabe);
    draw(1, 1, 7, 11, 0xdce7f3);
    draw(6, 0, 3, 3, 0xbbcce0);
    for dy in [5, 7, 9] {
        draw(2, dy, 5, 1, 0x6f8199);
    }
}

#[allow(dead_code)] // File Manager uses bounded lines for operation details.
pub(super) struct Line {
    bytes: [u8; 160],
    len: usize,
}

#[allow(dead_code)]
impl Line {
    pub fn new() -> Self {
        Self {
            bytes: [0; 160],
            len: 0,
        }
    }
    pub fn text(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap()
    }
}

impl core::fmt::Write for Line {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        let end = self.len + text.len();
        self.bytes
            .get_mut(self.len..end)
            .ok_or(core::fmt::Error)?
            .copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}
