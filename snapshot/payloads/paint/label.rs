//! One layout draws the draft and the committed text in document coordinates.
use crate::Result;
use gultall_text::{Font, Surface};

pub(super) const FACES: [(&str, &[u8]); 4] = [
    ("Source Sans 3", b"/usr/fonts/SourceSans3-Regular.ttf"),
    ("DejaVu Sans", b"/usr/fonts/DejaVuSans.ttf"),
    ("DejaVu Serif", b"/usr/fonts/DejaVuSerif.ttf"),
    ("DejaVu Mono", b"/usr/fonts/DejaVuSansMono.ttf"),
];
pub(super) const SIZES: [u32; 9] = [10, 12, 14, 16, 19, 24, 32, 48, 64];

#[derive(Default)]
pub(super) struct Fonts(Option<(usize, Font)>);

impl Fonts {
    pub(super) fn select(&mut self, face: usize) -> Result<&mut Font> {
        if self.0.as_ref().is_none_or(|(loaded, _)| *loaded != face) {
            self.0 = Some((
                face,
                Font::open(FACES[face].1, 2 * 1024 * 1024, 256 * 1024)?,
            ));
        }
        Ok(&mut self.0.as_mut().unwrap().1)
    }
}

pub(super) struct Label<'a> {
    pub(super) text: &'a str,
    pub(super) size: u32,
    pub(super) color: u32,
}

impl Label<'_> {
    /// Emit highlight rectangles `(x, y, width, height)` in surface coordinates
    /// for a byte selection range within `self.text`.
    pub(super) fn draw_selection(
        &self,
        font: &mut Font,
        (x, y): (i64, i64),
        selection: core::ops::Range<usize>,
        mut fill: impl FnMut(i64, i64, i64, i64),
    ) -> Result<()> {
        if selection.is_empty() {
            return Ok(());
        }
        let metrics = font.metrics(self.size)?;
        let pixels = |raw: i32| (i64::from(raw) + 63).div_euclid(64);
        let step = pixels(metrics.height).max(i64::from(self.size) + 1);
        let mut offset = 0;
        for (row, line) in self.text.split('\n').enumerate() {
            let line_end = offset + line.len();
            if selection.start <= line_end && selection.end >= offset {
                let start = selection.start.max(offset) - offset;
                let end = selection.end.min(line_end) - offset;
                let advance = |slice: &str, font: &mut Font| -> Result<i64> {
                    let pen = slice.chars().try_fold(0i64, |pen, ch| {
                        Ok::<_, i64>(pen.saturating_add(i64::from(font.advance(self.size, ch)?)))
                    })?;
                    Ok(pen / 64)
                };
                let left = advance(&line[..start], font)?;
                let mut right = advance(&line[..end], font)?;
                if selection.end > line_end {
                    let extra = (i64::from(font.advance(self.size, ' ')?) / 64).max(6);
                    right = right.saturating_add(extra);
                }
                if right > left {
                    let top = y.saturating_add((row as i64).saturating_mul(step));
                    fill(x.saturating_add(left), top, right - left, step);
                }
            }
            offset = line_end + 1;
        }
        Ok(())
    }

    /// Return a draft caret as (x, top, height), in the surface's coordinates.
    pub(super) fn draw(
        &self,
        surface: &mut Surface<'_>,
        font: &mut Font,
        (x, y): (i64, i64),
        cursor: Option<usize>,
    ) -> Result<Option<(i64, i64, i64)>> {
        let metrics = font.metrics(self.size)?;
        let pixels = |raw: i32| (i64::from(raw) + 63).div_euclid(64);
        let ascent = pixels(metrics.ascender).max(1);
        let step = pixels(metrics.height).max(i64::from(self.size) + 1);
        let mut offset = 0;
        let mut caret = None;
        for (row, line) in self.text.split('\n').enumerate() {
            let top = y.saturating_add((row as i64).saturating_mul(step));
            surface.draw_line(
                font,
                self.size,
                (x, top.saturating_add(ascent)),
                line,
                self.color,
            )?;
            if let Some(at) = cursor.filter(|at| (offset..=offset + line.len()).contains(at)) {
                let pen = line[..at - offset].chars().try_fold(0i64, |pen, ch| {
                    Ok::<_, i64>(pen.saturating_add(i64::from(font.advance(self.size, ch)?)))
                })?;
                caret = Some((x + pen / 64, top, step));
            }
            offset += line.len() + 1;
        }
        Ok(caret)
    }
}
