//! The grid and pointer use identical byte-cell geometry.
use crate::{
    Action, BAR_HEIGHT, Field, MENUS, Window, desktop::*, desktop_client::Client, scrollbar,
};
use core::fmt::{self, Write};
use gultall_text::{Font, Surface};

const ROW: usize = 21;
pub(super) const BODY: usize = BAR_HEIGHT + 52;
const BORDER: u32 = 0x00556984;
const PANEL: u32 = 0x00242b36;
const PAPER: u32 = 0x00171d27;
const BLUE: u32 = 0x0032548a;
const INK: u32 = 0x00edf1f5;
const MUTED: u32 = 0x00b8c4d4;
const ACCENT: u32 = 0x0089c7ff;

const FONT: u32 = 14;

fn rect(x: usize, y: usize, width: usize, height: usize) -> PixelRect {
    PixelRect {
        x,
        y,
        width,
        height,
    }
}
const HEX: usize = 89;
const PAIR: usize = 24;
const CHAR: usize = 11;
#[derive(Clone, Copy)]
pub(super) struct Layout {
    width: usize,
    height: usize,
}
impl Layout {
    pub fn body_height(self) -> usize {
        self.height.saturating_sub(BODY + 25)
    }
    pub fn rows(self) -> usize {
        self.body_height() / ROW
    }
    pub fn cols(self) -> usize {
        let fit = self.width.saturating_sub(HEX + 12 + scrollbar::WIDTH) / (PAIR + CHAR);
        [16, 8, 4, 2, 1]
            .into_iter()
            .find(|&n| n <= fit)
            .unwrap_or(1)
    }
    fn ascii(self) -> usize {
        HEX + self.cols() * PAIR + 10
    }
    pub fn field(self) -> PixelRect {
        rect(116, BAR_HEIGHT + 2, self.width.saturating_sub(126), 24)
    }
    pub fn hit(self, point: u64, top: usize) -> Option<(usize, bool)> {
        let (x, y) = crate::app_menu::point(point)?;
        let row = y.checked_sub(BODY)? / ROW;
        if row >= self.rows() {
            return None;
        }
        let ascii = x >= self.ascii();
        let col = if ascii {
            (x - self.ascii()) / CHAR
        } else {
            x.checked_sub(HEX)? / PAIR
        };
        (col < self.cols()).then_some(((top + row) * self.cols() + col, ascii))
    }
}
impl Window {
    pub(super) fn layout(&self) -> Layout {
        Layout {
            width: self.width,
            height: self.height,
        }
    }
}
pub(super) struct Line<const N: usize> {
    data: [u8; N],
    len: usize,
}

impl<const N: usize> Line<N> {
    pub fn new() -> Self {
        Self {
            data: [0; N],
            len: 0,
        }
    }
    pub fn text(&self) -> &str {
        core::str::from_utf8(&self.data[..self.len]).unwrap()
    }
}

impl<const N: usize> Write for Line<N> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let mut count = text.len().min(N - self.len);
        while !text.is_char_boundary(count) {
            count -= 1;
        }
        self.data[self.len..self.len + count].copy_from_slice(&text.as_bytes()[..count]);
        self.len += count;
        Ok(())
    }
}

struct View<'a> {
    pixels: &'a mut [u32],
    font: &'a mut Font,
    layout: Layout,
}

impl View<'_> {
    fn clip(&self, r: PixelRect) -> PixelRect {
        rect(
            r.x,
            r.y,
            r.width.min(self.layout.width.saturating_sub(r.x)),
            r.height.min(self.layout.height.saturating_sub(r.y)),
        )
    }

    fn fill(&mut self, r: PixelRect, color: u32) {
        let r = self.clip(r);
        for y in r.y..r.y + r.height {
            let offset = y * self.layout.width + r.x.min(self.layout.width);
            self.pixels[offset..offset + r.width].fill(color);
        }
    }

    fn text(&mut self, r: PixelRect, chars: impl Iterator<Item = char>, color: u32) -> Result<()> {
        let r = self.clip(r);
        if r.width == 0 || r.height == 0 {
            return Ok(());
        }
        let stride = self.layout.width;
        let mut surface = Surface::new(
            &mut self.pixels[r.y * stride + r.x..],
            r.width,
            r.height,
            stride,
        )?;
        crate::ui_font::draw_clipped(
            &mut surface,
            self.font,
            FONT,
            16,
            r.width,
            chars.map(|ch| if ch.is_control() { ' ' } else { ch }),
            color,
        )
        .map_err(i64::from)
    }

    fn label(&mut self, r: PixelRect, text: &str, color: u32) -> Result<()> {
        self.text(r, text.chars(), color)
    }

    fn outline(&mut self, r: PixelRect, color: u32) {
        if r.width < 2 || r.height < 2 {
            return;
        }
        self.fill(rect(r.x, r.y, r.width, 1), color);
        self.fill(rect(r.x, r.y + r.height - 1, r.width, 1), color);
        self.fill(rect(r.x, r.y + 1, 1, r.height - 2), color);
        self.fill(rect(r.x + r.width - 1, r.y + 1, 1, r.height - 2), color);
    }

    fn field(&mut self, r: PixelRect, field: &Field, focused: bool) -> Result<()> {
        self.fill(r, PAPER);
        self.outline(r, if focused { ACCENT } else { BORDER });
        let inner = rect(
            r.x + 6,
            r.y + 3,
            r.width.saturating_sub(12),
            r.height.saturating_sub(6),
        );
        let (start, caret) = if focused {
            crate::ui_font::path_caret(
                self.font,
                FONT,
                &field.bytes[..field.cursor.caret],
                inner.width,
            )?
        } else {
            (0, 0)
        };
        let _ = field
            .pointer
            .refresh(self.font, FONT, &field.bytes, start, inner.width);
        if focused {
            let (left, right) = crate::ui_font::path_selection(
                self.font,
                FONT,
                &field.bytes,
                start,
                field.selection(),
                inner.width,
            )?;
            self.fill(
                rect(inner.x + left, inner.y, right - left, inner.height),
                BLUE,
            );
        }
        self.text(inner, path_chars(&field.bytes, false).skip(start), INK)?;
        if focused && field.selection().is_empty() && inner.width != 0 {
            self.fill(rect(inner.x + caret, inner.y + 4, 1, 14), ACCENT);
        }
        Ok(())
    }

    fn draw(&mut self, w: &Window) -> Result<()> {
        let l = self.layout;
        let width = l.width;
        let cols = l.cols();
        let d = &w.doc;
        self.pixels.fill(PANEL);
        if let Some(q) = w.query {
            let label = match q {
                Action::Go => "Offset (0x / dec)",
                Action::Ascii => "Find ASCII",
                _ => "Find hex",
            };
            self.label(rect(8, BAR_HEIGHT + 4, 108, ROW), label, ACCENT)?;
            self.field(l.field(), &w.field, true)?;
        } else if w.path.is_empty() {
            self.label(
                rect(8, BAR_HEIGHT + 4, width, ROW),
                "Open a file with Ctrl+O",
                INK,
            )?;
        } else {
            let prefix = if d.dirty() { "*  " } else { "" };
            self.text(
                rect(8, BAR_HEIGHT + 4, width.saturating_sub(16), ROW),
                prefix.chars().chain(path_chars(&w.path, false)),
                INK,
            )?;
        }
        self.fill(rect(0, BODY - 24, width, 24), 0x001c293b);
        self.label(rect(8, BODY - 22, HEX - 8, ROW), "Offset", MUTED)?;
        for i in 0..cols {
            let mut s = Line::<2>::new();
            let _ = write!(s, "{i:02X}");
            self.label(
                rect(HEX + i * PAIR + 1, BODY - 22, PAIR, ROW),
                s.text(),
                ACCENT,
            )?;
        }
        self.label(rect(l.ascii(), BODY - 22, 70, ROW), "ASCII", ACCENT)?;
        self.fill(rect(0, BODY, width, l.body_height()), PAPER);
        self.fill(rect(l.ascii() - 7, BODY, 1, l.body_height()), BORDER);
        let selected = d.selection();
        for row in 0..l.rows() {
            let start = (row + w.scroll.top) * cols;
            if start >= d.bytes.len() {
                break;
            }
            let y = BODY + row * ROW;
            let mut address = Line::<16>::new();
            let _ = write!(address, "{start:08X}");
            self.label(rect(8, y, HEX - 10, ROW), address.text(), MUTED)?;
            for (i, &byte) in d.bytes[start..].iter().take(cols).enumerate() {
                let index = start + i;
                let cursor = index == d.cursor;
                let x = HEX + i * PAIR;
                let a = l.ascii() + i * CHAR;
                let mut pair = Line::<2>::new();
                if cursor && let Some(h) = w.high {
                    let _ = write!(pair, "{h:X}_");
                } else {
                    let _ = write!(pair, "{byte:02X}");
                }
                let ink = if byte != d.original[index] {
                    0x00ffcb73
                } else {
                    INK
                };
                for (r, ascii) in [
                    (rect(x, y, PAIR - 2, ROW), false),
                    (rect(a, y, CHAR, ROW), true),
                ] {
                    if selected.contains(&index) {
                        self.fill(r, if cursor { BLUE } else { 0x00263d58 });
                    }
                    if cursor && ascii == w.ascii {
                        self.outline(r, ACCENT);
                    }
                }
                self.label(rect(x + 1, y, PAIR - 2, ROW), pair.text(), ink)?;
                let printable = matches!(byte, 32..=126);
                self.text(
                    rect(a + 1, y, CHAR, ROW),
                    core::iter::once(if printable { byte as char } else { '.' }),
                    if printable { ink } else { MUTED },
                )?;
            }
        }
        if l.body_height() > 0 {
            w.scroll.draw_region(
                &mut self.pixels[BODY * width..],
                width,
                width,
                l.body_height(),
            );
        }
        let mut info = Line::<256>::new();
        let mode = if w.ascii { "ASCII" } else { "Hex" };
        if w.query.is_some() {
            let _ = write!(info, "{}    Enter to apply    Esc to cancel", w.status);
        } else if !w.path.is_empty() {
            let _ = write!(
                info,
                "{}{}    0x{:08X}    {} bytes    {}    {}",
                if d.dirty() { "Modified    " } else { "" },
                mode,
                d.cursor,
                d.bytes.len(),
                w.status,
                if w.high.is_some() {
                    "Type second digit"
                } else {
                    "Tab switches panes"
                }
            );
        }
        self.label(
            rect(8, l.height.saturating_sub(23), width, ROW),
            info.text(),
            INK,
        )?;
        w.menu
            .paint(MENUS, self.pixels, width, l.height, self.font)?;
        Ok(())
    }
}
pub(super) struct Frame {
    pixels: Buffer<u32>,
    prior: Buffer<u32>,
    size: (usize, usize),
    committed: bool,
}

fn pixels(count: usize) -> Result<Buffer<u32>> {
    let mut pixels = Buffer::new();
    pixels.reserve(count)?;
    for _ in 0..count {
        pixels.push(0);
    }
    Ok(pixels)
}

use crate::Buffer;

impl Frame {
    pub fn new(width: usize, height: usize) -> Result<Self> {
        let count = width.checked_mul(height).ok_or(-12)?;
        Ok(Self {
            pixels: pixels(count)?,
            prior: pixels(count)?,
            size: (width, height),
            committed: false,
        })
    }

    pub fn size(&self) -> (usize, usize) {
        self.size
    }

    pub fn present(&mut self, client: &Client<Window>, font: &mut Font) -> Result<()> {
        let (width, height) = self.size;
        {
            let state = client.state.borrow();
            View {
                pixels: &mut self.pixels,
                font,
                layout: state.layout(),
            }
            .draw(&state)?;
            state
                .textbox
                .draw(&mut self.pixels, (width, height), font)?;
        }
        if self.committed {
            let mut damage: Option<PixelRect> = None;
            for (y, (before, after)) in self
                .prior
                .chunks_exact(width)
                .zip(self.pixels.chunks_exact(width))
                .enumerate()
            {
                if let Some(first) = before.iter().zip(after).position(|(a, b)| a != b) {
                    let last = before.iter().zip(after).rposition(|(a, b)| a != b).unwrap();
                    let row = rect(first, y, last + 1 - first, 1);
                    damage = Some(damage.map_or(row, |bounds| bounds.union(row)));
                }
            }
            if let Some(r) = damage {
                client.patch(r, |i| {
                    self.pixels[(r.y + i / r.width) * width + r.x + i % r.width]
                })?;
            }
        } else {
            client.present(width, height, |i| self.pixels[i])?;
        }
        core::mem::swap(&mut self.pixels, &mut self.prior);
        self.committed = true;
        Ok(())
    }
}
