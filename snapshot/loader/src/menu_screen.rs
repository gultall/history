//! Text menu drawn into the firmware's current GOP framebuffer.
use crate::{
    config::Menu,
    current_display,
    efi::{self, Boot, Graphics},
};
use core::fmt::{self, Write};
use gultall_core::{font, framebuffer::Layout};

const BACKGROUND: [u8; 3] = [11, 20, 34];
const HIGHLIGHT: [u8; 3] = [38, 62, 89];
const BORDER: [u8; 3] = [62, 83, 108];
const TEXT: [u8; 3] = [240, 245, 251];
const MUTED: [u8; 3] = [170, 187, 208];
const ACCENT: [u8; 3] = [181, 214, 253];

const ROW: usize = 17;
const OVERHEAD: usize = 70;
const TITLE: &[u8] = b"G U L T A L L";
const HELP: &[u8] = b"\x01 \x02  Select     Enter  Boot";

pub struct Screen {
    layout: Layout,
    address: usize,
    scale: usize,
}

impl Screen {
    pub fn open(firmware: &Boot) -> Option<Self> {
        let pointer = firmware.locate::<Graphics>(efi::GRAPHICS).ok()?;
        // SAFETY: the located GOP interface remains live while the menu runs.
        let display = current_display(unsafe { &*pointer }).ok()?;
        let masks = [display.red, display.green, display.blue]
            .map(|mask| (mask.count_ones() as u8, mask.trailing_zeros() as u8));
        for (mask, (bits, shift)) in [display.red, display.green, display.blue]
            .into_iter()
            .zip(masks)
        {
            if bits == 0 || bits > 8 || mask != ((1u32 << bits) - 1) << shift {
                return None;
            }
        }
        let layout = Layout::new(display.width, display.height, display.stride, 32, masks).ok()?;
        let address = usize::try_from(display.physical).ok()?;
        address.checked_add(layout.byte_len())?;
        if !address.is_multiple_of(4) || !layout.pitch().is_multiple_of(4) {
            return None;
        }
        let scale = (layout.width() / 320)
            .min(layout.height() / 140)
            .clamp(1, 4);
        if layout.width() / scale < 236 || layout.height() / scale < OVERHEAD + ROW {
            return None;
        }
        let screen = Self {
            layout,
            address,
            scale,
        };
        // Clear the entire visible screen, including any pixels outside the
        // integer-scaled layout.
        screen.fill(
            0,
            0,
            layout.width(),
            layout.height(),
            layout.rgb(BACKGROUND),
        );
        Some(screen)
    }

    pub fn draw(&self, menu: &Menu<'_>, selected: usize, status: &[u8]) {
        let width = self.layout.width() / self.scale;
        let height = self.layout.height() / self.scale;
        let rows = menu.entries.len().min((height - OVERHEAD) / ROW);
        let first = selected
            .saturating_sub(rows / 2)
            .min(menu.entries.len() - rows);
        let longest = (0..menu.entries.len())
            .map(|i| menu.label(i).len())
            .max()
            .unwrap_or(0);
        let panel = longest
            .saturating_mul(6)
            .saturating_add(38)
            .clamp(220, width - 16);
        let body = ROW * rows + 2;
        let left = (width - panel) / 2;
        let top = (height - (body + 58)) / 2;
        let edge = top + 25;
        self.center(top, TITLE, ACCENT, 2);
        self.rect(left, edge, panel, 1, BORDER);
        self.rect(left, edge + body - 1, panel, 1, BORDER);
        self.rect(left, edge + 1, 1, body - 2, BORDER);
        self.rect(left + panel - 1, edge + 1, 1, body - 2, BORDER);

        for row in 0..rows {
            let index = first + row;
            let y = edge + 1 + row * ROW;
            let active = index == selected;
            self.rect(
                left + 1,
                y,
                panel - 2,
                ROW,
                if active { HIGHLIGHT } else { BACKGROUND },
            );
            if active {
                self.text(left + 9, y + 5, b"=>", ACCENT, 1);
            }
            let label = menu.label(index);
            let columns = (panel - 38) / 6;
            let (prefix, overflow) = if label.len() > columns {
                (&label[..columns - 3], b"...".as_slice())
            } else {
                (label, b"".as_slice())
            };
            let x = left + 28;
            let color = if active { TEXT } else { MUTED };
            self.text(x, y + 5, prefix, color, 1);
            self.text(x + prefix.len() * 6, y + 5, overflow, color, 1);
        }

        let footer = edge + body;
        self.rect(0, footer + 10, width, 7, BACKGROUND);
        self.center(footer + 10, status, MUTED, 1);
        self.center(footer + 24, HELP, MUTED, 1);
    }

    fn center(&self, y: usize, text: &[u8], color: [u8; 3], size: usize) {
        let width = self.layout.width() / self.scale;
        let columns = width / (6 * size);
        let text = &text[..text.len().min(columns)];
        self.text((width - text.len() * 6 * size) / 2, y, text, color, size);
    }

    fn text(&self, mut x: usize, y: usize, text: &[u8], color: [u8; 3], size: usize) {
        let scale = self.scale;
        let pixel = self.layout.rgb(color);
        for &byte in text {
            let glyph = match byte {
                1 => [4, 14, 21, 4, 4, 4, 0],
                2 => [4, 4, 4, 21, 14, 4, 0],
                _ => font::glyph(byte),
            };
            for (row, bits) in glyph.into_iter().enumerate() {
                for col in 0..5 {
                    if bits & (16 >> col) != 0 {
                        self.fill(
                            (x + col * size) * scale,
                            (y + row * size) * scale,
                            size * scale,
                            size * scale,
                            pixel,
                        );
                    }
                }
            }
            x += 6 * size;
        }
    }

    fn rect(&self, x: usize, y: usize, width: usize, height: usize, color: [u8; 3]) {
        let scale = self.scale;
        self.fill(
            x * scale,
            y * scale,
            width * scale,
            height * scale,
            self.layout.rgb(color),
        );
    }

    fn fill(&self, x: usize, y: usize, width: usize, height: usize, pixel: u32) {
        debug_assert!(x + width <= self.layout.width() && y + height <= self.layout.height());
        for row in y..y + height {
            let start = self.address + row * self.layout.pitch() + x * 4;
            for col in 0..width {
                // SAFETY: the live GOP aperture covers this aligned, bounded pixel.
                unsafe { ((start + col * 4) as *mut u32).write_volatile(pixel) };
            }
        }
    }
}

pub struct StatusLine {
    bytes: [u8; 44],
    len: usize,
}

impl StatusLine {
    fn new() -> Self {
        Self {
            bytes: [0; 44],
            len: 0,
        }
    }

    pub fn countdown(seconds: u64) -> Self {
        let mut line = Self::new();
        let unit = if seconds == 1 { "second" } else { "seconds" };
        write!(&mut line, "Starting in {seconds} {unit}").expect("countdown fits");
        line
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

impl Write for StatusLine {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len + text.len();
        self.bytes
            .get_mut(self.len..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}
