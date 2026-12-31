//! Allocation-free early rendering of the supplied Gultall boot artwork.
use crate::framebuffer::{Layout, Surface};

const WIDTH: usize = 1672;
const HEIGHT: usize = 941;
const ART: &[u8; WIDTH * HEIGHT * 3] = include_bytes!(concat!(env!("OUT_DIR"), "/splash.rgb"));
const HINT_LEFT: usize = 1015;
const HINT_TOP: usize = 721;
const HINT_WIDTH: usize = 350;
const HINT_HEIGHT: usize = 52;
const HINT: &[u8; HINT_WIDTH * HINT_HEIGHT * 3] =
    include_bytes!(concat!(env!("OUT_DIR"), "/splash-hint.rgb"));
const SMALL: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/splash-font-24.bin"));
const MEDIUM: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/splash-font-30.bin"));
const LARGE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/splash-font-32.bin"));
const GLYPH_BYTES: usize = 1 + 32 * 40;

pub fn supported(layout: Layout) -> bool {
    layout.width() >= 320 && layout.height() >= 240
}

/// Preserve the aspect ratio of the panel and adapt the landscape margins to
/// cover the screen. All coordinates are sampled from the same reference frame.
#[derive(Clone, Copy)]
pub struct View {
    layout: Layout,
    width: usize,
    height: usize,
}
impl View {
    pub fn new(layout: Layout) -> Self {
        // Layout guarantees width * height fits isize, and splash modes have
        // both dimensions >= 240. Use wide intermediates for aspect arithmetic.
        let (w, h) = (layout.width(), layout.height());
        let width = (w as u128).min(h as u128 * WIDTH as u128 / HEIGHT as u128) as usize;
        let height = (h as u128).min(w as u128 * HEIGHT as u128 / WIDTH as u128) as usize;
        Self {
            layout,
            width,
            height,
        }
    }

    fn sample(position: usize, target: usize, fitted: usize, source: usize, edge: usize) -> usize {
        let margin = target.saturating_sub(fitted) / 2
            + (fitted as u128 * edge as u128 / source as u128) as usize;
        let far = target - margin;
        let (position, length, start, span) = if position < margin {
            (position, margin, 0, edge)
        } else if position < far {
            (position - margin, far - margin, edge, source - 2 * edge)
        } else {
            (position - far, margin, source - edge, edge)
        };
        start + (position as u128 * span as u128 / length as u128) as usize
    }

    fn x(&self, x: usize) -> usize {
        Self::sample(x, self.layout.width(), self.width, WIDTH, 230)
    }

    fn y(&self, y: usize) -> usize {
        Self::sample(y, self.layout.height(), self.height, HEIGHT, 118)
    }

    /// Draw one bounded span. Updates redraw only the hardware and status area.
    pub fn span<S: Surface>(
        &self,
        surface: &mut S,
        y: usize,
        x: usize,
        content: &Content<'_>,
        update: bool,
    ) {
        let sy = self.y(y);
        let (left, right) = if update {
            if !(495..682).contains(&sy) {
                return;
            }
            (303, 1370)
        } else {
            (0, WIDTH)
        };
        let bpp = self.layout.bytes_per_pixel();
        let pitch = self.layout.pitch();
        for col in x..(x + 64).min(self.layout.width()) {
            let sx = self.x(col);
            if (left..right).contains(&sx) {
                surface.pixel(
                    y * pitch + col * bpp,
                    self.layout.rgb(content.color(sx, sy)),
                    bpp,
                );
            }
        }
    }

    /// First physical row sampling at or after the supplied reference row.
    pub fn row_at(&self, source: usize) -> usize {
        let (mut left, mut right) = (0, self.layout.height());
        while left < right {
            let mid = left + (right - left) / 2;
            if self.y(mid) < source {
                left = mid + 1;
            } else {
                right = mid;
            }
        }
        left
    }

    pub fn escape_hint_rows(&self) -> core::ops::Range<usize> {
        self.row_at(HINT_TOP)..self.row_at(HINT_TOP + HINT_HEIGHT)
    }

    /// Draw the keyboard invitation over the initial artwork in bounded spans.
    pub fn escape_hint_span<S: Surface>(&self, surface: &mut S, y: usize, x: usize) {
        let sy = self.y(y);
        if !(HINT_TOP..HINT_TOP + HINT_HEIGHT).contains(&sy) {
            return;
        }
        let bpp = self.layout.bytes_per_pixel();
        let pitch = self.layout.pitch();
        for col in x..(x + 64).min(self.layout.width()) {
            let sx = self.x(col);
            if (HINT_LEFT..HINT_LEFT + HINT_WIDTH).contains(&sx) {
                let i = ((sy - HINT_TOP) * HINT_WIDTH + sx - HINT_LEFT) * 3;
                surface.pixel(
                    y * pitch + col * bpp,
                    self.layout.rgb([HINT[i], HINT[i + 1], HINT[i + 2]]),
                    bpp,
                );
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Label<'a> {
    text: &'a [u8],
    font: &'static [u8],
    width: usize,
    left: usize,
    top: usize,
    visible_width: usize,
}
impl<'a> Label<'a> {
    fn new(text: &'a [u8], font: &'static [u8], x: usize, top: usize, centered: bool) -> Self {
        let width: usize = text
            .iter()
            .map(|&c| usize::from(Self::glyph(font, c)[0]))
            .sum();
        let visible_width = width.min(if centered { 1050 } else { 700 });
        let left = if centered { x - visible_width / 2 } else { x };
        Self {
            text,
            font,
            width,
            left,
            top,
            visible_width,
        }
    }

    fn glyph(font: &'static [u8], c: u8) -> &'static [u8] {
        let c = if (32..127).contains(&c) { c } else { b'?' };
        let offset = usize::from(c - 32) * GLYPH_BYTES;
        &font[offset..offset + GLYPH_BYTES]
    }

    fn alpha(&self, x: usize, y: usize) -> u8 {
        if !(self.top..self.top + 40).contains(&y)
            || !(self.left..self.left + self.visible_width).contains(&x)
        {
            return 0;
        }
        let mut x = (x - self.left) * self.width / self.visible_width;
        let row = (y - self.top) * 32;
        for &c in self.text {
            let glyph = Self::glyph(self.font, c);
            let advance = usize::from(glyph[0]);
            if x < advance {
                return glyph[1 + row + x];
            }
            x -= advance;
        }
        0
    }
}

/// Immutable render inputs owned by the caller, never retaining a user pointer.
pub struct Content<'a> {
    hardware: Label<'a>,
    stage: Label<'a>,
    build: Label<'a>,
    progress: usize,
    failure: bool,
}
impl<'a> Content<'a> {
    pub fn new(hardware: &'a [u8], stage: &'a [u8], build: &'a [u8], percent: u8) -> Self {
        Self {
            hardware: Label::new(hardware, LARGE, 836, 505, true),
            stage: Label::new(stage, MEDIUM, 836, 629, true),
            build: Label::new(build, SMALL, 325, 721, false),
            progress: 910 * usize::from(percent.min(100)) / 100,
            failure: false,
        }
    }

    pub fn failure(hardware: &'a [u8], reason: &'a [u8]) -> Self {
        Self {
            hardware: Label::new(hardware, LARGE, 836, 505, true),
            stage: Label::new(reason, MEDIUM, 836, 563, true),
            build: Label::new(
                b"[R] Recovery shell        [X] Reboot and retry",
                MEDIUM,
                836,
                622,
                true,
            ),
            progress: 0,
            failure: true,
        }
    }

    pub fn panic(message: &'a [u8]) -> Self {
        Self {
            hardware: Label::new(b"Kernel panic", LARGE, 836, 505, true),
            stage: Label::new(message, MEDIUM, 836, 563, true),
            build: Label::new(
                b"Force restart using the power or reset button.",
                MEDIUM,
                836,
                622,
                true,
            ),
            progress: 0,
            failure: true,
        }
    }

    fn color(&self, x: usize, y: usize) -> [u8; 3] {
        if (581..609).contains(&y) && (381..381 + self.progress).contains(&x) {
            return match y {
                581..=583 => [139, 188, 212],
                606..=608 => [32, 73, 103],
                _ => [57, 121, 153],
            };
        }
        let index = (y * WIDTH + x) * 3;
        let rgb = if self.failure && (304..1368).contains(&x) && (553..676).contains(&y) {
            match y {
                553..=557 => [169, 67, 31],
                558..=611 => [255, 239, 210],
                _ => [242, 242, 242],
            }
        } else {
            [ART[index], ART[index + 1], ART[index + 2]]
        };
        let alpha = u16::from(
            self.hardware
                .alpha(x, y)
                .max(self.stage.alpha(x, y))
                .max(self.build.alpha(x, y)),
        );
        rgb.map(|c| ((u16::from(c) * (255 - alpha) + 17 * alpha) / 255) as u8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;

    struct Buffer(std::vec::Vec<u8>);
    impl Surface for Buffer {
        fn get(&mut self, offset: usize) -> u8 {
            self.0[offset]
        }
        fn put(&mut self, offset: usize, byte: u8) {
            self.0[offset] = byte;
        }
    }

    #[test]
    fn splash_covers_modes_preserves_padding_and_updates_status_only() {
        for (bpp, masks) in [
            (16, [(5, 11), (6, 5), (5, 0)]),
            (24, [(8, 0), (8, 8), (8, 16)]),
            (32, [(8, 16), (8, 8), (8, 0)]),
        ] {
            for (w, h) in [(320, 240), (641, 483), (1280, 480), (320, 900)] {
                let layout = Layout::new(w, h, w * (bpp / 8) as u64 + 7, bpp, masks).unwrap();
                let mut buffer = Buffer(std::vec![0xa5; layout.byte_len() + 8]);
                let view = View::new(layout);
                let initial = Content::new(b"Detecting hardware", b"Kernel entry", b"Build M35", 0);
                let later = Content::new(
                    b"4 processors, 1 GiB memory",
                    b"Starting services",
                    b"",
                    100,
                );
                for y in 0..layout.height() {
                    for x in (0..layout.width()).step_by(64) {
                        view.span(&mut buffer, y, x, &initial, false);
                    }
                }
                let old = buffer.0.clone();
                for y in view.row_at(495)..view.row_at(682) {
                    for x in (0..layout.width()).step_by(64) {
                        view.span(&mut buffer, y, x, &later, true);
                    }
                }
                let top = view.row_at(495) * layout.pitch();
                let bottom = view.row_at(682) * layout.pitch();
                assert_eq!(buffer.0[..top], old[..top]);
                assert_eq!(buffer.0[bottom..], old[bottom..]);
                assert_ne!(buffer.0[top..bottom], old[top..bottom]);
                let old = buffer.0.clone();
                let rows = view.escape_hint_rows();
                let top = rows.start * layout.pitch();
                let bottom = rows.end * layout.pitch();
                for y in rows {
                    for x in (0..layout.width()).step_by(64) {
                        view.escape_hint_span(&mut buffer, y, x);
                    }
                }
                assert_eq!(buffer.0[..top], old[..top]);
                assert_eq!(buffer.0[bottom..], old[bottom..]);
                assert_ne!(buffer.0[top..bottom], old[top..bottom]);
                for row in buffer.0[..layout.byte_len()].chunks_exact(layout.pitch()) {
                    assert!(row[..row.len() - 7].iter().any(|&b| b != 0xa5));
                    assert_eq!(&row[row.len() - 7..], &[0xa5; 7]);
                }
                assert_eq!(&buffer.0[layout.byte_len()..], &[0xa5; 8]);
            }
        }
    }
}
