use crate::desktop::{PixelRect, Result, path_chars};
use gultall_text::{Font, Surface};

pub(crate) const FACE: u32 = 0x202936;
pub(crate) const INSET: u32 = 0x141e2c;
pub(crate) const EDGE: u32 = 0x596980;
pub(crate) const BLUE: u32 = 0x22549b;
pub(crate) const INK: u32 = 0xf2f5f9;
pub(crate) const MUTED: u32 = 0xb1c3d8;
pub(crate) const ERROR: u32 = 0xffaaaa;

pub(crate) const fn rect(x: usize, y: usize, width: usize, height: usize) -> PixelRect {
    PixelRect {
        x,
        y,
        width,
        height,
    }
}

/// Right-aligned property sheet actions in keyboard traversal order.
pub(crate) const fn settings_buttons((width, height): (usize, usize)) -> [PixelRect; 3] {
    let top = height.saturating_sub(40);
    [
        rect(width.saturating_sub(260), top, 76, 26),
        rect(width.saturating_sub(176), top, 76, 26),
        rect(width.saturating_sub(92), top, 76, 26),
    ]
}

pub(crate) fn contains(r: PixelRect, x: usize, y: usize) -> bool {
    x >= r.x && y >= r.y && x - r.x < r.width && y - r.y < r.height
}

pub(crate) fn point(packed: u64) -> Option<(usize, usize)> {
    Some((
        usize::try_from(packed as u32 as i32).ok()?,
        usize::try_from((packed >> 32) as i32).ok()?,
    ))
}

pub(crate) struct Paint<'a> {
    pub pixels: &'a mut [u32],
    pub size: (usize, usize),
    pub font: &'a mut Font,
}

impl Paint<'_> {
    fn clip(&self, r: PixelRect) -> PixelRect {
        rect(
            r.x,
            r.y,
            r.width.min(self.size.0.saturating_sub(r.x)),
            r.height.min(self.size.1.saturating_sub(r.y)),
        )
    }

    pub fn fill(&mut self, r: PixelRect, color: u32) {
        let r = self.clip(r);
        if r.width == 0 {
            return;
        }
        for y in r.y..r.y + r.height {
            let start = y * self.size.0 + r.x;
            self.pixels[start..start + r.width].fill(color);
        }
    }

    pub fn panel(&mut self, r: PixelRect, face: u32) {
        self.fill(r, EDGE);
        self.fill(
            rect(
                r.x + 1,
                r.y + 1,
                r.width.saturating_sub(2),
                r.height.saturating_sub(2),
            ),
            face,
        );
    }

    pub fn text(&mut self, r: PixelRect, text: &str, color: u32) -> Result<()> {
        self.chars(r, text.chars(), color)
    }

    pub fn path(&mut self, r: PixelRect, bytes: &[u8], color: u32) -> Result<()> {
        self.chars(r, path_chars(bytes, true), color)
    }

    pub(crate) fn chars(
        &mut self,
        r: PixelRect,
        chars: impl Iterator<Item = char>,
        color: u32,
    ) -> Result<()> {
        self.chars_at(r, chars, color, 15)
    }

    pub(crate) fn chars_at(
        &mut self,
        r: PixelRect,
        chars: impl Iterator<Item = char>,
        color: u32,
        pixels: usize,
    ) -> Result<()> {
        let r = self.clip(r);
        if r.width < 8 || r.height < 8 {
            return Ok(());
        }
        let stride = self.size.0;
        let mut surface = Surface::new(
            &mut self.pixels[r.y * stride + r.x..],
            r.width,
            r.height,
            stride,
        )?;
        let px = pixels.min(r.height - 2);
        crate::ui_font::draw_clipped(
            &mut surface,
            self.font,
            px as u32,
            (r.height + px) as i64 / 2 - 2,
            r.width,
            chars,
            color,
        )
        .map_err(i64::from)?;
        Ok(())
    }

    #[allow(dead_code)] // File Manager's Properties and prompts use this style.
    pub fn button(&mut self, r: PixelRect, label: &str, enabled: bool) -> Result<()> {
        self.action(r, label, false, false, enabled)
    }

    pub fn tab(&mut self, r: PixelRect, label: &str, selected: bool, focused: bool) -> Result<()> {
        crate::ui_font::tab(
            self.pixels,
            self.size,
            self.font,
            r,
            label,
            selected,
            focused,
        )
    }

    pub fn action(
        &mut self,
        r: PixelRect,
        label: &str,
        primary: bool,
        focused: bool,
        enabled: bool,
    ) -> Result<()> {
        crate::ui_font::Button {
            primary,
            focused,
            disabled: !enabled,
            ..Default::default()
        }
        .draw(self.pixels, self.size, self.font, r, label)
    }
}

pub(crate) enum Input<T> {
    None,
    Cancel,
    Choose(T),
}
