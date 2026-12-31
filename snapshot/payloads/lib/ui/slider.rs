//! Horizontal track, including endpoints when the thumb reaches either edge.
use crate::{app_menu, desktop::PixelRect};

pub fn value(r: PixelRect, x: i32, max: u32) -> u32 {
    let span = r.width.saturating_sub(6).max(1);
    let at = (x.max(0) as usize).saturating_sub(r.x + 3).min(span);
    ((at * max as usize + span / 2) / span) as u32
}
pub fn draw(pixels: &mut [u32], width: usize, r: PixelRect, value: u32, max: u32, track: u32) {
    if r.width < 6 || r.height < 4 || max == 0 {
        return;
    }
    let x = r.x + ((r.width - 6) * value.min(max) as usize + max as usize / 2) / max as usize;
    app_menu::fill(
        pixels,
        width,
        (r.x, r.y + r.height / 2 - 1, r.width, 3),
        track,
    );
    app_menu::fill(pixels, width, (x, r.y, 6, r.height), 0x8aa6c8);
    app_menu::fill(pixels, width, (x + 1, r.y + 1, 4, r.height - 2), 0xe4edf6);
}
