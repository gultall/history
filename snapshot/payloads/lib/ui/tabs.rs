//! Equal-width tab strip. Share the edge calculation between layout and input.
use crate::{app_menu, desktop::Result};
use gultall_text::Font;
pub const HEIGHT: usize = 24;
pub(super) fn edge(width: usize, count: usize, i: usize) -> usize {
    width.min(count * 136) * i / count
}
pub fn hit(width: usize, count: usize, x: usize, y: usize) -> Option<usize> {
    (y < HEIGHT)
        .then(|| (0..count).find(|i| x < edge(width, count, i + 1)))
        .flatten()
}
/// Opt in only for strips where the application can create another tab.
#[derive(Clone, Copy, Default)]
pub struct NewTabGesture(Option<(usize, usize, u64)>);

impl NewTabGesture {
    pub fn cancel(&mut self) {
        self.0 = None;
    }

    /// Call for each primary press in strip-relative coordinates.
    pub fn press(
        &mut self,
        width: usize,
        count: usize,
        (x, y): (usize, usize),
        now: u64,
        interval: u64,
    ) -> bool {
        let previous = self.0.take();
        if x >= width || y >= HEIGHT || hit(width, count, x, y).is_some() {
            return false;
        }
        if previous.is_some_and(|(px, py, time)| {
            px.abs_diff(x) <= 5 && py.abs_diff(y) <= 5 && now.saturating_sub(time) <= interval
        }) {
            return true;
        }
        self.0 = Some((x, y, now));
        false
    }
}

pub fn draw<'a>(
    pixels: &mut [u32],
    (width, height): (usize, usize),
    (left, top, extent): (usize, usize, usize),
    font: &mut Font,
    count: usize,
    selected: usize,
    label: impl Fn(usize) -> &'a str,
) -> Result<()> {
    app_menu::fill(pixels, width, (left, top, extent, HEIGHT), 0x172333);
    for i in 0..count {
        let x = left + edge(extent, count, i);
        let w = left + edge(extent, count, i + 1) - x;
        if w < 4 {
            continue;
        }
        crate::ui_font::tab(
            pixels,
            (width, height),
            font,
            crate::desktop::PixelRect {
                x: x + 1,
                y: top + 1,
                width: w - 2,
                height: HEIGHT - 1,
            },
            label(i),
            i == selected,
            false,
        )?;
    }
    Ok(())
}
