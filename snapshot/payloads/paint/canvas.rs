//! The document owns its pixels independently of the window and transport.
use crate::{Result, image::Image, label::Label};

pub(super) const WHITE: u32 = 0x00ff_ffff;
pub(super) type Point = (i32, i32);

pub(super) struct Canvas {
    width: usize,
    height: usize,
    pixels: Pixels,
    undo: Option<Pixels>,
    stroke: Option<Pixels>,
}

pub(super) struct Pixels(crate::desktop::Mapping, usize);

impl Pixels {
    pub(super) fn new(count: usize) -> Result<Self> {
        Ok(Self(
            crate::desktop::Mapping::new(count.checked_mul(4).ok_or(-12)?)?,
            count,
        ))
    }

    pub(super) fn resident_bytes(&self) -> usize {
        self.0.size
    }

    pub(super) fn words(&self) -> &[u32] {
        // SAFETY: this private mapping contains the indicated initialized words.
        unsafe { core::slice::from_raw_parts(self.0.ptr.cast().as_ptr(), self.1) }
    }

    pub(super) fn words_mut(&mut self) -> &mut [u32] {
        // SAFETY: the unique borrow covers all initialized words in the mapping.
        unsafe { core::slice::from_raw_parts_mut(self.0.ptr.cast().as_ptr(), self.1) }
    }

    fn duplicate(&self) -> Result<Self> {
        let mut copy = Self::new(self.1)?;
        copy.words_mut().copy_from_slice(self.words());
        Ok(copy)
    }
}

impl Canvas {
    pub(super) fn blank(width: usize, height: usize) -> Result<Self> {
        let mut pixels = Pixels::new(width.checked_mul(height).ok_or(-12)?)?;
        pixels.words_mut().fill(WHITE);
        Ok(Self {
            width,
            height,
            pixels,
            undo: None,
            stroke: None,
        })
    }

    pub(super) fn open(path: &[u8]) -> Result<Self> {
        let image = Image::open_png(path)?;
        let (width, height) = image.size();
        let mut canvas = Self::blank(width, height)?;
        for (dst, &src) in canvas.pixels.words_mut().iter_mut().zip(image.pixels()) {
            let white = (255 - (src >> 24)) * 0x010101;
            *dst = (src & WHITE) + white;
        }
        Ok(canvas)
    }

    pub(super) fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    pub(super) fn pixels(&self) -> &[u32] {
        self.pixels.words()
    }

    /// Extend the document and its undo image with white pixels. The caller
    /// finishes the gesture first. Publish the new stride only once both
    /// images have been funded, so a failed resize keeps the old document.
    pub(super) fn grow(&mut self, width: usize, height: usize) -> Result<bool> {
        let width = width.max(self.width);
        let height = height.max(self.height);
        if (width, height) == self.size() {
            return Ok(false);
        }

        debug_assert!(self.stroke.is_none());
        let count = width.checked_mul(height).ok_or(-12)?;
        let expand = |source: &Pixels| -> Result<Pixels> {
            let mut next = Pixels::new(count)?;
            next.words_mut().fill(WHITE);
            for (from, to) in source
                .words()
                .chunks_exact(self.width)
                .zip(next.words_mut().chunks_exact_mut(width))
            {
                to[..self.width].copy_from_slice(from);
            }
            Ok(next)
        };

        let pixels = expand(&self.pixels)?;
        let undo = self.undo.as_ref().map(expand).transpose()?;
        self.pixels = pixels;
        self.undo = undo;
        self.width = width;
        self.height = height;
        Ok(true)
    }

    pub(super) fn begin(&mut self) -> Result<()> {
        self.stroke = Some(self.pixels.duplicate()?);
        Ok(())
    }

    pub(super) fn finish(&mut self, changed: bool) {
        if let Some(before) = self.stroke.take()
            && changed
        {
            self.undo = Some(before);
        }
    }

    pub(super) fn undo(&mut self) -> bool {
        if let Some(before) = self.undo.take() {
            self.pixels = before;
            true
        } else {
            false
        }
    }

    // Recolor on enqueue so each pixel can enter the work list only once.
    // Allocate the entire list and snapshot before modifying the document.
    pub(super) fn flood(&mut self, (x, y): Point, color: u32) -> Result<bool> {
        if x < 0 || y < 0 || x as usize >= self.width || y as usize >= self.height {
            return Ok(false);
        }
        let start = y as usize * self.width + x as usize;
        let original = self.pixels()[start];
        if original == color {
            return Ok(false);
        }
        let count = self.pixels().len();
        if count > u32::MAX as usize {
            return Err(-12);
        }
        let mut queue = Pixels::new(count)?;
        let stack = queue.words_mut();
        self.begin()?;
        let pixels = self.pixels.words_mut();
        let mut n = 1;
        stack[0] = start as u32;
        pixels[start] = color;
        while n != 0 {
            n -= 1;
            let at = stack[n] as usize;
            let mut visit = |i: usize| {
                if pixels[i] == original {
                    pixels[i] = color;
                    stack[n] = i as u32;
                    n += 1;
                }
            };
            if !at.is_multiple_of(self.width) {
                visit(at - 1);
            }
            if !(at + 1).is_multiple_of(self.width) {
                visit(at + 1);
            }
            if at >= self.width {
                visit(at - self.width);
            }
            if at + self.width < count {
                visit(at + self.width);
            }
        }
        self.finish(true);
        Ok(true)
    }

    pub(super) fn plot(&mut self, (x, y): Point, color: u32) -> bool {
        if x < 0 || y < 0 || x as usize >= self.width || y as usize >= self.height {
            return false;
        }
        let pixel = &mut self.pixels.words_mut()[y as usize * self.width + x as usize];
        let changed = *pixel != color;
        *pixel = color;
        changed
    }

    pub(super) fn text(
        &mut self,
        font: &mut gultall_text::Font,
        (x, y): Point,
        label: &Label<'_>,
    ) -> Result<bool> {
        let mut next = self.pixels.duplicate()?;
        let mut surface =
            gultall_text::Surface::new(next.words_mut(), self.width, self.height, self.width)?;
        label.draw(&mut surface, font, (i64::from(x), i64::from(y)), None)?;
        if next.words() == self.pixels.words() {
            return Ok(false);
        }
        self.undo = Some(core::mem::replace(&mut self.pixels, next));
        Ok(true)
    }
}

pub(super) fn line((mut x, mut y): Point, (ex, ey): Point, mut plot: impl FnMut(Point)) {
    let (dx, dy) = ((ex - x).abs(), -(ey - y).abs());
    let (sx, sy) = ((ex - x).signum(), (ey - y).signum());
    let mut error = dx + dy;
    loop {
        plot((x, y));
        if (x, y) == (ex, ey) {
            break;
        }
        let twice = 2 * error;
        if twice >= dy {
            error += dy;
            x += sx;
        }
        if twice <= dx {
            error += dx;
            y += sy;
        }
    }
}

pub(super) fn rectangle((x, y): Point, (ex, ey): Point, mut plot: impl FnMut(Point)) {
    for px in x.min(ex)..=x.max(ex) {
        plot((px, y));
        plot((px, ey));
    }
    for py in y.min(ey)..=y.max(ey) {
        plot((x, py));
        plot((ex, py));
    }
}

pub(super) fn circle((cx, cy): Point, (ex, ey): Point, mut plot: impl FnMut(Point)) {
    let dx = i64::from(ex - cx);
    let dy = i64::from(ey - cy);
    let radius = (dx * dx + dy * dy).isqrt() as i32;
    let (mut x, mut y, mut error) = (radius, 0, 1 - radius);
    while x >= y {
        for (dx, dy) in [(x, y), (y, x)] {
            for (sx, sy) in [(1, 1), (1, -1), (-1, 1), (-1, -1)] {
                plot((cx + dx * sx, cy + dy * sy));
            }
        }
        y += 1;
        if error < 0 {
            error += 2 * y + 1;
        } else {
            x -= 1;
            error += 2 * (y - x) + 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canvas_extent_overflow_is_a_fallible_allocation() {
        assert!(matches!(Canvas::blank(usize::MAX, 2), Err(-12)));
        assert!(matches!(Canvas::blank(usize::MAX, 1), Err(-12)));
    }

    #[test]
    fn unchanged_strokes_preserve_the_prior_undo_and_whole_edits_undo_together() {
        let mut canvas = Canvas::blank(8, 6).unwrap();
        let before = canvas.pixels().to_vec();
        canvas.begin().unwrap();
        line((0, 0), (7, 5), |point| {
            canvas.plot(point, 0);
        });
        canvas.finish(true);
        canvas.begin().unwrap();
        assert!(!canvas.plot((0, 0), 0));
        canvas.finish(false);
        assert!(canvas.undo());
        assert_eq!(canvas.pixels(), before);
        assert!(!canvas.undo());
    }

    #[test]
    fn growth_preserves_pixels_and_undo_across_a_new_stride() {
        let mut canvas = Canvas::blank(4, 3).unwrap();
        canvas.plot((1, 2), 0x12);
        canvas.begin().unwrap();
        assert!(canvas.plot((3, 2), 0x34));
        canvas.finish(true);
        assert!(matches!(canvas.grow(usize::MAX, 5), Err(-12)));
        assert_eq!(canvas.size(), (4, 3));
        assert_eq!(canvas.pixels()[11], 0x34);

        assert_eq!(canvas.grow(7, 5), Ok(true));
        assert_eq!(canvas.grow(2, 2), Ok(false));
        assert_eq!(
            &canvas.pixels()[14..21],
            &[WHITE, 0x12, WHITE, 0x34, WHITE, WHITE, WHITE]
        );
        assert!(canvas.pixels()[21..].iter().all(|&pixel| pixel == WHITE));
        assert!(canvas.undo());
        assert_eq!(canvas.size(), (7, 5));
        assert_eq!(
            &canvas.pixels()[14..21],
            &[WHITE, 0x12, WHITE, WHITE, WHITE, WHITE, WHITE]
        );
    }

    #[test]
    fn rasterizes_inclusive_segments_and_unfilled_shapes() {
        let mut pixels = [[false; 15]; 13];
        let mut plot = |(x, y): Point| pixels[y as usize][x as usize] = true;
        line((1, 1), (3, 2), &mut plot);
        rectangle((3, 10), (1, 7), &mut plot);
        circle((8, 6), (11, 10), &mut plot);
        assert!(pixels[1][1] && pixels[2][3]);
        assert!(pixels[10][1] && pixels[7][3] && !pixels[8][2]);
        assert!(pixels[6][13] && pixels[6][3]);
        assert!(pixels[1][8] && pixels[11][8] && !pixels[6][8]);
    }
}
