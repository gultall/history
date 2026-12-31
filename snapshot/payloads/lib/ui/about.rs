//! Application identity, system release and a short description, with
//! one shared layout for painting the default action and testing its hit.
use super::{INK, chrome, fill, gradient};
use crate::desktop::{PixelRect, Result};
use gultall_text::{Font, Surface};

#[cfg(not(test))]
include!("../../../build/about.rs");
#[cfg(test)]
const SYSTEM: &str = "Gultall";
#[cfg(test)]
const BUILD: &str = "";

#[derive(Clone, Copy)]
pub(crate) struct AboutInfo<'a> {
    pub description: &'a str,
    pub icon: &'a [u8; 32 * 32 * 4],
}

impl AboutInfo<'static> {
    pub(crate) const DEFAULT: Self = Self {
        description: "",
        #[cfg(not(test))]
        icon: include_bytes!("../../../build/about-generic.rgba"),
        #[cfg(test)]
        icon: &[0; 32 * 32 * 4],
    };
}

pub(super) struct Layout {
    panel: PixelRect,
    ok: PixelRect,
}
impl Layout {
    pub(super) fn new(width: usize, height: usize) -> Self {
        let w = width.saturating_sub(16).max(width.min(96)).min(382);
        let h = height.saturating_sub(12).max(height.min(56)).min(186);
        let x = (width - w) / 2;
        let y = (height - h) / 2;
        let bw = w.saturating_sub(16).min(84);
        let bh = h.saturating_sub(10).min(27);
        Self {
            panel: PixelRect {
                x,
                y,
                width: w,
                height: h,
            },
            ok: PixelRect {
                x: x + w.saturating_sub(bw + 12),
                y: y + h.saturating_sub(bh + 10),
                width: bw,
                height: bh,
            },
        }
    }
    pub(super) fn hit(&self, (x, y): (usize, usize)) -> bool {
        let b = self.ok;
        (b.x..b.x + b.width).contains(&x) && (b.y..b.y + b.height).contains(&y)
    }
}

pub(super) fn draw(
    pixels: &mut [u32],
    size: (usize, usize),
    font: &mut Font,
    name: &str,
    info: AboutInfo<'_>,
    pressed: bool,
) -> Result<()> {
    let layout = Layout::new(size.0, size.1);
    let PixelRect {
        x,
        y,
        width: w,
        height: h,
    } = layout.panel;
    if w < 20 || h < 20 {
        return Ok(());
    }
    fill(pixels, size.0, (x + 3, y + 3, w, h), 0x0d1621);
    fill(pixels, size.0, (x, y, w, h), 0x8299b5);
    gradient(
        pixels,
        size.0,
        (x + 1, y + 1, w - 2, h - 2),
        chrome::PANEL,
        false,
    );
    if h >= 72 {
        gradient(
            pixels,
            size.0,
            (x + 2, y + 2, w - 4, 24),
            chrome::ACTIVE,
            false,
        );
        let mut surface = Surface::new(&mut pixels[y * size.0 + x..], w - 3, h, size.0)?;
        let (next, _) = surface.draw_line(font, 14, (10, 18), "About ", INK)?;
        surface.draw_line(font, 14, (10 + next / 64, 18), name, INK)?;
        if h >= 122 {
            let large = w >= 228;
            let side = if large { 32 } else { 0 };
            let left = if large { 62 } else { 10 };
            surface.draw_rgba((16, 39), side, info.icon, 32);
            surface.draw_line(font, 19, (left, 52), name, INK)?;
            surface.draw_line(font, 14, (left, 70), SYSTEM, 0xbad3ef)?;
            if h >= 146 {
                let mut line = |label: &str, base: i64, color| {
                    let mut px = 15;
                    while px > 11 && font.measure(px, label)? / 64 > w as i64 - 32 {
                        px -= 1;
                    }
                    surface.draw_line(font, px, (16, base), label, color)?;
                    Ok::<_, i64>(())
                };
                line(info.description, 94, INK)?;
                if h >= 168 {
                    line(BUILD, 116, 0xb1c3d8)?;
                }
            }
            let divider = (h - 46) as i64;
            surface.fill_rect(12, divider, w as i64 - 24, 1, 0x0e1621);
            surface.fill_rect(12, divider + 1, w as i64 - 24, 1, 0x48617b);
        }
    }
    crate::ui_font::Button {
        primary: true,
        focused: true,
        pressed,
        disabled: false,
    }
    .draw(pixels, size, font, layout.ok, "OK")
}
