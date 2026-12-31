use super::*;
use gultall_text::{Font, Surface};

const INK: u32 = 0xeaf0f8;
const MUTED: u32 = 0xaab8ca;
const BORDER: u32 = 0x52647b;
const WELL: u32 = 0x141c28;
pub(super) const ROW: usize = 24;

fn rect(x: usize, y: usize, width: usize, height: usize) -> PixelRect {
    PixelRect {
        x,
        y,
        width,
        height,
    }
}

pub(super) fn contains(r: PixelRect, x: usize, y: usize) -> bool {
    x >= r.x && y >= r.y && x - r.x < r.width && y - r.y < r.height
}

pub(super) fn context_rect((w, h): (usize, usize), at: (usize, usize)) -> PixelRect {
    let width = w.min(132);
    let height = h.min(28);
    rect(at.0.min(w - width), at.1.min(h - height), width, height)
}

pub(super) struct Layout {
    pub(super) list: PixelRect,
    pub(super) preview: PixelRect,
}

impl Layout {
    pub(super) fn new((w, h): (usize, usize)) -> Self {
        let left = (w * 2 / 5).min(350);
        let start = left + 19;
        let y = app_menu::BAR_HEIGHT + 29;
        let height = h.saturating_sub(y + 26);
        Self {
            list: rect(9, y, left, height),
            preview: rect(start, y, w.saturating_sub(start + 9), height),
        }
    }

    pub(super) fn rows(&self) -> usize {
        (self.list.height / ROW).max(1)
    }
}

pub(super) fn fit(
    (w, h): (usize, usize),
    (mw, mh): (usize, usize),
    enlarge: bool,
) -> (usize, usize) {
    if mw == 0 || mh == 0 {
        return (0, 0);
    }
    if !enlarge && w <= mw && h <= mh {
        return (w, h);
    }
    if w * mh > mw * h {
        (mw, (h * mw / w).max(1))
    } else {
        ((w * mh / h).max(1), mh)
    }
}

struct Canvas<'a> {
    pixels: &'a mut [u32],
    size: (usize, usize),
    font: &'a mut Font,
}

impl Canvas<'_> {
    fn fill(&mut self, r: PixelRect, color: u32) {
        let (w, h) = self.size;
        if r.x < w {
            for y in r.y..(r.y + r.height).min(h) {
                let start = y * w + r.x;
                self.pixels[start..y * w + (r.x + r.width).min(w)].fill(color);
            }
        }
    }

    fn panel(&mut self, r: PixelRect, color: u32) {
        self.fill(r, BORDER);
        self.fill(
            rect(
                r.x + 1,
                r.y + 1,
                r.width.saturating_sub(2),
                r.height.saturating_sub(2),
            ),
            color,
        );
    }

    fn line(
        &mut self,
        r: PixelRect,
        px: u32,
        value: impl Iterator<Item = char>,
        color: u32,
    ) -> Result<()> {
        let width = r.width.min(self.size.0.saturating_sub(r.x));
        let height = r.height.min(self.size.1.saturating_sub(r.y));
        if width == 0 || height == 0 {
            return Ok(());
        }
        let start = r.y * self.size.0 + r.x;
        let mut surface = Surface::new(&mut self.pixels[start..], width, height, self.size.0)?;
        ui_font::draw_clipped(
            &mut surface,
            self.font,
            px,
            (height as i64 + i64::from(px)) / 2 - 2,
            width,
            value,
            color,
        )?;
        Ok(())
    }

    fn image(&mut self, r: PixelRect, size: (usize, usize), pixels: &[u32]) {
        let (w, h) = fit(
            size,
            (r.width.saturating_sub(12), r.height.saturating_sub(12)),
            true,
        );
        let x = r.x + (r.width - w) / 2;
        let y = r.y + (r.height - h) / 2;
        let stride = self.size.0;
        for dy in 0..h {
            for dx in 0..w {
                let pixel = pixels[dy * size.1 / h * size.0 + dx * size.0 / w];
                let checker = if (dx / 12 + dy / 12) % 2 == 0 {
                    0xc4
                } else {
                    0xa5
                };
                let under = (checker * (255 - (pixel >> 24)) + 127) / 255;
                self.pixels[(y + dy) * stride + x + dx] =
                    (pixel & 0x00ff_ffff) + under * 0x0001_0101;
            }
        }
    }
}

pub(super) fn draw(state: &Window, pixels: &mut [u32], font: &mut Font) -> Result<()> {
    use core::fmt::Write;
    let (w, h) = state.size;
    pixels.fill(0x1e242e);
    let mut canvas = Canvas {
        pixels,
        size: state.size,
        font,
    };
    let layout = Layout::new(state.size);
    for (pane, label) in [(layout.list, "History"), (layout.preview, "Preview")] {
        canvas.line(
            rect(pane.x + 4, app_menu::BAR_HEIGHT + 2, pane.width, 23),
            14,
            label.chars(),
            INK,
        )?;
        canvas.panel(pane, WELL);
    }
    let mut any = false;
    for (line, (row, entry)) in state
        .rows()
        .skip(state.list_top)
        .take(layout.rows())
        .enumerate()
    {
        if layout.list.height < ROW {
            break;
        }
        any = true;
        let y = layout.list.y + line * ROW;
        let selected = state.selection.is_some_and(|s| s.id == row.id);
        if selected {
            canvas.fill(
                rect(
                    layout.list.x + 1,
                    y,
                    layout.list.width.saturating_sub(2),
                    ROW,
                ),
                0x245089,
            );
        }
        if let Some(index) = row.part {
            let mime =
                core::str::from_utf8(&entry.parts[index].mime).unwrap_or("Invalid MIME type");
            canvas.line(
                rect(
                    layout.list.x + 16,
                    y,
                    layout.list.width.saturating_sub(22),
                    ROW,
                ),
                12,
                mime.chars(),
                if selected { INK } else { MUTED },
            )?;
        } else {
            // Every representation is charged against one finite session budget.
            let bytes: usize = entry.parts.iter().map(|p| p.bytes).sum();
            let mut label = view_line::Line::new();
            let _ = write!(label, "Entry {} · {} bytes", row.id, bytes);
            canvas.line(
                rect(
                    layout.list.x + 8,
                    y,
                    layout.list.width.saturating_sub(16),
                    ROW,
                ),
                14,
                label.text().chars(),
                INK,
            )?;
        }
    }
    if !any && state.history.is_some() {
        canvas.line(
            rect(
                layout.list.x + 8,
                layout.list.y + 4,
                layout.list.width.saturating_sub(16),
                layout.list.height.min(26),
            ),
            14,
            "Clipboard is empty.".chars(),
            MUTED,
        )?;
    }

    let pane = layout.preview;
    let line = |index: usize| {
        rect(
            pane.x + 8,
            pane.y + 4 + index * ROW,
            pane.width.saturating_sub(16),
            ROW.min(pane.height.saturating_sub(8 + index * ROW)),
        )
    };
    match &state.preview {
        Some(Preview::Image { size, pixels }) => canvas.image(pane, *size, pixels),
        Some(Preview::Text(bytes)) => {
            let text = core::str::from_utf8(bytes).unwrap_or_default();
            for (i, part) in text
                .split('\n')
                .skip(state.text_top)
                .take(pane.height / ROW)
                .enumerate()
            {
                let chars = part.strip_suffix('\r').unwrap_or(part).chars().map(|ch| {
                    if ch.is_control() {
                        char::REPLACEMENT_CHARACTER
                    } else {
                        ch
                    }
                });
                canvas.line(line(i), 14, chars, INK)?;
            }
        }
        None => {
            let message = if state.preview_failed {
                ""
            } else {
                match state.selection {
                    Some(Selection { format: None, .. }) => "No preview for this format.",
                    Some(_) => "Loading preview…",
                    None => "Select an entry.",
                }
            };
            canvas.line(line(0), 14, message.chars(), MUTED)?;
        }
    }
    canvas.line(
        rect(12, h.saturating_sub(22), w.saturating_sub(24), 22),
        13,
        state.status.chars(),
        MUTED,
    )?;
    if let Some(context) = &state.context {
        let r = context_rect(state.size, context.at);
        canvas.panel(r, if context.pressed { 0x245089 } else { 0x263447 });
        canvas.line(
            rect(r.x + 9, r.y, r.width.saturating_sub(18), r.height),
            14,
            "Delete".chars(),
            INK,
        )?;
    }
    state.menu.paint(MENUS, pixels, w, h, font)
}

mod view_line {
    pub(super) struct Line {
        data: [u8; 64],
        len: usize,
    }

    impl Line {
        pub(super) fn new() -> Self {
            Self {
                data: [0; 64],
                len: 0,
            }
        }
        pub(super) fn text(&self) -> &str {
            core::str::from_utf8(&self.data[..self.len]).unwrap()
        }
    }

    impl core::fmt::Write for Line {
        fn write_str(&mut self, text: &str) -> core::fmt::Result {
            let end = self.len + text.len();
            self.data
                .get_mut(self.len..end)
                .ok_or(core::fmt::Error)?
                .copy_from_slice(text.as_bytes());
            self.len = end;
            Ok(())
        }
    }
}
