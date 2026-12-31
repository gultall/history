//! Standard push buttons for native clients and the shared dialog provider.
use crate::desktop::{PixelRect, Result};
use gultall_text::{Font, Surface};

#[derive(Default, Clone, Copy)]
pub(crate) struct Button {
    pub primary: bool,
    pub focused: bool,
    pub pressed: bool,
    pub disabled: bool,
}

use super::chrome;

pub(crate) fn tab(
    pixels: &mut [u32],
    (w, h): (usize, usize),
    font: &mut Font,
    r: PixelRect,
    label: &str,
    selected: bool,
    focused: bool,
) -> Result<()> {
    let width = r.width.min(w.saturating_sub(r.x));
    let height = r.height.min(h.saturating_sub(r.y));
    if width < 4 || height < 4 {
        return Ok(());
    }
    let mut surface = Surface::new(&mut pixels[r.y * w + r.x..], width, height, w)?;
    let (top, bottom) = if selected {
        chrome::ACTIVE
    } else {
        chrome::INACTIVE
    };
    gradient(&mut surface, PixelRect { x: 0, y: 0, ..r }, top, bottom);
    if selected {
        surface.fill_rect(0, r.height as i64 - 2, r.width as i64, 2, 0x84c0ff);
    }
    if focused {
        for x in (5..r.width.saturating_sub(4)).step_by(2) {
            surface.fill_rect(x as i64, 3, 1, 1, 0xadcaea);
        }
    }
    let text_width = (font.measure(14, label)?.max(0) as usize).div_ceil(64);
    if text_width + 8 <= r.width {
        surface.draw_line(
            font,
            14,
            (
                ((r.width - text_width) / 2) as i64,
                (r.height / 2 + 5) as i64,
            ),
            label,
            0xedf1f5,
        )?;
    }
    Ok(())
}

fn gradient(surface: &mut Surface<'_>, r: PixelRect, top: u32, bottom: u32) {
    let n = r.height.saturating_sub(1).max(1);
    for i in 0..r.height {
        let channel = |shift| {
            let a = ((top >> shift) & 255u32) as usize;
            let b = ((bottom >> shift) & 255u32) as usize;
            (((a * (n - i) + b * i) / n) as u32) << shift
        };
        let inset = match i.min(r.height - 1 - i) {
            0 => 3,
            1 => 1,
            _ => 0,
        };
        surface.fill_rect(
            (r.x + inset) as i64,
            (r.y + i) as i64,
            r.width.saturating_sub(2 * inset) as i64,
            1,
            channel(0) | channel(8) | channel(16),
        );
    }
}
impl Button {
    pub fn draw(
        self,
        pixels: &mut [u32],
        (w, h): (usize, usize),
        font: &mut Font,
        r: PixelRect,
        label: &str,
    ) -> Result<()> {
        let width = r.width.min(w.saturating_sub(r.x));
        let height = r.height.min(h.saturating_sub(r.y));
        if width < 4 || height < 4 {
            return Ok(());
        }
        let mut surface = Surface::new(&mut pixels[r.y * w + r.x..], width, height, w)?;
        let (rim, mut top, mut bottom) = match (self.disabled, self.primary) {
            (false, true) => chrome::PRIMARY_BUTTON,
            (false, false) => chrome::BUTTON,
            (true, _) => (0x394c61, 0x263445, 0x192635),
        };
        if self.pressed && !self.disabled {
            core::mem::swap(&mut top, &mut bottom);
        }
        gradient(&mut surface, PixelRect { x: 0, y: 0, ..r }, rim, 0x536980);
        gradient(
            &mut surface,
            PixelRect {
                x: 1,
                y: 1,
                width: r.width - 2,
                height: r.height - 2,
            },
            top,
            bottom,
        );
        if self.focused && !self.disabled && r.width > 12 && r.height > 10 {
            for dx in (5..r.width - 4).step_by(2) {
                for dy in [4, r.height - 5] {
                    surface.fill_rect(dx as i64, dy as i64, 1, 1, 0xadcaea);
                }
            }
            for dy in (5..r.height - 4).step_by(2) {
                for dx in [4, r.width - 5] {
                    surface.fill_rect(dx as i64, dy as i64, 1, 1, 0xadcaea);
                }
            }
        }
        if width < 8 || height < 8 {
            return Ok(());
        }
        let mut px = r.height.saturating_sub(6).min(15) as u32;
        let advance = loop {
            let n = (font.measure(px, label)?.max(0) as usize).div_ceil(64);
            if n + 12 <= r.width || px <= 11 {
                break n;
            }
            px -= 1;
        };
        let pad = r.width.saturating_sub(advance) / 2;
        let shift = i64::from(self.pressed && !self.disabled);
        surface.draw_line(
            font,
            px,
            (
                pad as i64 + shift,
                ((r.height + px as usize) / 2) as i64 - 2 + shift,
            ),
            label,
            if self.disabled { 0xb1c3d8 } else { 0xf2f5f9 },
        )?;
        Ok(())
    }
}
