//! The window and its input handler share the dialog geometry.

use crate::{
    Control, SearchStatus, Target, Window, basename,
    desktop::{Mapping, PixelRect, Result, path_chars},
    desktop_client::Client,
    parent,
};
use core::fmt::{self, Write};
use gultall_syscall as p;
use gultall_text::{Font, Surface};

const FACE: u32 = 0x001e242e;
const PAPER: u32 = 0x00121720;
const EDGE: u32 = 0x00515d70;
const HEADER: u32 = 0x002c3544;
const BLUE: u32 = 0x00244e95;
const BRIGHT: u32 = 0x009bc8ff;
const TEXT: u32 = 0x00edf1f5;
const PAD: usize = 10;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Layout {
    pub width: usize,
    pub height: usize,
    line: usize,
    text_size: u32,
}

impl Layout {
    pub fn new(width: usize, height: usize) -> Self {
        let line = (height / 13).clamp(1, 24);
        Self {
            width,
            height,
            line,
            text_size: (line.saturating_sub(4).clamp(7, 14)) as u32,
        }
    }

    fn bottom(self) -> usize {
        self.height.saturating_sub(self.line + PAD)
    }

    fn margin(self) -> usize {
        PAD.min(self.width / 12).min(self.line / 2)
    }

    fn left_label(self) -> usize {
        self.margin() + (self.width / 4).min(112)
    }

    fn header_y(self) -> usize {
        self.margin() + 3 * self.line + 2
    }

    pub fn body(self) -> PixelRect {
        let y = self.header_y() + self.line;
        let row_space = self.bottom().saturating_sub(3 * self.line + 4 + y);
        rect(
            self.margin(),
            y,
            self.width.saturating_sub(self.margin()),
            row_space / self.line * self.line,
        )
    }

    pub fn rows(self) -> usize {
        self.body().height / self.line
    }

    pub(super) fn control(self, id: Control) -> PixelRect {
        let margin = self.margin();
        let right = self.width - margin;
        let label = self.left_label();
        let right_button = (self.width / 4).min(98);
        let input_width = right.saturating_sub(label + right_button + margin);
        let top = margin;
        let lower = top + self.line;
        let button_height = self.line.saturating_sub(2);
        let close = right_button.min(88);
        let open = right_button.min(80);
        let terminal = (self.width / 3).min(175);
        let open_x = right.saturating_sub(close + margin + open);
        let browse = right_button.min(input_width / 3);
        match id {
            Control::Root => rect(
                label,
                top,
                input_width.saturating_sub(browse + margin),
                button_height,
            ),
            Control::Browse => rect(label + input_width - browse, top, browse, button_height),
            Control::Pattern => rect(label, lower, input_width, button_height),
            Control::Find => rect(right - right_button, top, right_button, button_height),
            Control::Stop => rect(right - right_button, lower, right_button, button_height),
            Control::List => self.body(),
            Control::Terminal => rect(
                open_x.saturating_sub(margin + terminal),
                self.bottom(),
                terminal,
                self.line,
            ),
            Control::Open => rect(open_x, self.bottom(), open, self.line),
            Control::Close => rect(right - close, self.bottom(), close, self.line),
        }
    }

    pub fn hit(self, x: i32, y: i32, top: usize, count: usize) -> Option<Target> {
        let list = self.body();
        if list.contains(x, y) && x < self.width.saturating_sub(scrollbar_width()) as i32 {
            let index = top + (y as usize - list.y) / self.line;
            return (index < count).then_some(Target::Row(index));
        }
        Control::ORDER
            .into_iter()
            .filter(|&control| control != Control::List)
            .find(|&control| self.control(control).contains(x, y))
            .map(Target::Control)
    }

    fn columns(self, y: usize) -> [PixelRect; 3] {
        let x = self.margin();
        let available = self.width.saturating_sub(x + scrollbar_width());
        let name = available * 24 / 100;
        let kind = (available / 4).min(115);
        let path = available - name - kind;
        [
            rect(x, y, name, self.line),
            rect(x + name, y, path, self.line),
            rect(x + name + path, y, kind, self.line),
        ]
    }
}

fn scrollbar_width() -> usize {
    crate::scrollbar::WIDTH
}

pub(super) fn rect(x: usize, y: usize, width: usize, height: usize) -> PixelRect {
    PixelRect {
        x,
        y,
        width,
        height,
    }
}

pub(super) trait Contains {
    fn contains(self, x: i32, y: i32) -> bool;
}

impl Contains for PixelRect {
    fn contains(self, x: i32, y: i32) -> bool {
        x >= 0
            && y >= 0
            && (self.x..self.x + self.width).contains(&(x as usize))
            && (self.y..self.y + self.height).contains(&(y as usize))
    }
}

fn inset(r: PixelRect, left: usize, right: usize) -> PixelRect {
    rect(
        r.x + left.min(r.width),
        r.y,
        r.width.saturating_sub(left + right),
        r.height,
    )
}

fn kind_name(kind: u64) -> &'static str {
    match kind {
        p::FS_FILE_KIND => "Regular file",
        p::FS_DIRECTORY_KIND => "Directory",
        p::FS_DEVICE_KIND => "Device",
        p::FS_SYMLINK_KIND => "Symbolic link",
        _ => "Other",
    }
}

pub(super) struct Line {
    bytes: [u8; 128],
    len: usize,
}

impl Line {
    pub fn new() -> Self {
        Self {
            bytes: [0; 128],
            len: 0,
        }
    }

    pub fn text(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap()
    }
}

impl Write for Line {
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

struct Painter<'a> {
    pixels: &'a mut [u32],
    layout: Layout,
    font: &'a mut Font,
}

impl Painter<'_> {
    fn clip(&self, mut r: PixelRect) -> PixelRect {
        r.width = r.width.min(self.layout.width.saturating_sub(r.x));
        r.height = r.height.min(self.layout.height.saturating_sub(r.y));
        r
    }

    fn fill(&mut self, r: PixelRect, color: u32) {
        let r = self.clip(r);
        if r.width == 0 {
            return;
        }
        for y in r.y..r.y + r.height {
            let start = y * self.layout.width + r.x;
            self.pixels[start..start + r.width].fill(color);
        }
    }

    fn box_color(&mut self, r: PixelRect, edge: u32, face: u32) {
        self.fill(r, edge);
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
        let baseline = (r.height + self.layout.text_size as usize) / 2 - 1;
        crate::ui_font::draw_clipped(
            &mut surface,
            self.font,
            self.layout.text_size,
            baseline as i64,
            r.width,
            chars,
            color,
        )
        .map_err(i64::from)
    }

    fn label(&mut self, r: PixelRect, text: &str, color: u32) -> Result<()> {
        self.text(r, text.chars(), color)
    }

    fn field(&mut self, window: &Window, id: Control, title: &str, index: usize) -> Result<()> {
        let r = self.layout.control(id);
        let left = self.layout.margin();
        self.label(
            rect(left, r.y, r.x.saturating_sub(left), r.height),
            title,
            TEXT,
        )?;
        let focused = window.focused && window.focus == id;
        let field = &window.fields[index];
        self.box_color(r, if focused { BRIGHT } else { EDGE }, PAPER);
        let inner = inset(r, 5, 3);
        let (start, caret) = if focused {
            crate::ui_font::path_caret(
                self.font,
                self.layout.text_size,
                &field.bytes[..field.cursor.caret],
                inner.width,
            )?
        } else {
            (0, 0)
        };
        let _ = field.pointer.refresh(
            self.font,
            self.layout.text_size,
            &field.bytes,
            start,
            inner.width,
        );
        if focused {
            let (left, right) = crate::ui_font::path_selection(
                self.font,
                self.layout.text_size,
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
        self.text(inner, path_chars(&field.bytes, false).skip(start), TEXT)?;
        if focused && field.selection().is_empty() && inner.width != 0 {
            self.fill(
                rect(inner.x + caret, r.y + 4, 1, r.height.saturating_sub(8)),
                TEXT,
            );
        }
        Ok(())
    }

    fn button(&mut self, window: &Window, id: Control, label: &str) -> Result<()> {
        let r = self.layout.control(id);
        let enabled = window.enabled(id);
        let focused = enabled && window.focused && window.focus == id;
        let active = window.pressed == Some(Target::Control(id));
        crate::ui_font::Button {
            primary: id == Control::Find,
            focused,
            pressed: active,
            disabled: !enabled,
        }
        .draw(
            self.pixels,
            (self.layout.width, self.layout.height),
            self.font,
            r,
            label,
        )
    }

    fn results(&mut self, window: &Window) -> Result<()> {
        let layout = self.layout;
        let body = layout.body();
        let header_y = layout.header_y();
        for (column, name) in layout
            .columns(header_y)
            .into_iter()
            .zip(["Name", "Path", "Type"])
        {
            self.box_color(column, EDGE, HEADER);
            self.label(inset(column, 5, 3), name, TEXT)?;
        }
        self.fill(body, PAPER);
        for (line, row) in (window.scroll.top..window.results.len())
            .take(layout.rows())
            .enumerate()
        {
            let (path, kind) = window.results.get(row).unwrap();
            let y = body.y + line * layout.line;
            if window.selected == Some(row) {
                self.fill(rect(body.x, y, body.width, layout.line), BLUE);
            }
            let [name, path_column, kind_column] =
                layout.columns(y).map(|column| inset(column, 5, 3));
            self.text(name, path_chars(basename(path), true), TEXT)?;
            self.text(
                path_column,
                path_chars(path, true).skip(window.horizontal),
                TEXT,
            )?;
            self.label(kind_column, kind_name(kind), TEXT)?;
        }
        let stride = layout.width;
        let end = (body.y + body.height).min(layout.height);
        if end > body.y {
            window.scroll.draw(
                &mut self.pixels[body.y * stride..end * stride],
                stride,
                end - body.y,
            );
        }
        Ok(())
    }

    fn details(&mut self, window: &Window) -> Result<()> {
        let layout = self.layout;
        let left = layout.margin();
        let start = layout.bottom().saturating_sub(3 * layout.line + 2);
        let value_x = left + (layout.width / 3).min(160);
        let value = |row| {
            rect(
                value_x,
                start + row * layout.line,
                layout.width - value_x,
                layout.line,
            )
        };
        for (row, label) in ["Selected item:", "Containing folder:", "Kind:"]
            .into_iter()
            .enumerate()
        {
            self.label(
                rect(left, start + row * layout.line, value_x - left, layout.line),
                label,
                TEXT,
            )?;
        }
        if let Some((path, kind)) = window.selected() {
            self.text(
                value(0),
                path_chars(basename(path), true).skip(window.horizontal),
                TEXT,
            )?;
            self.text(
                value(1),
                path_chars(parent(path), true).skip(window.horizontal),
                TEXT,
            )?;
            self.label(value(2), kind_name(kind), TEXT)?;
        }
        Ok(())
    }

    fn draw(&mut self, window: &Window) -> Result<()> {
        let layout = self.layout;
        let left = layout.margin();
        self.pixels.fill(FACE);
        self.field(window, Control::Root, "Start in:", 0)?;
        self.button(window, Control::Browse, "Browse…")?;
        self.field(window, Control::Pattern, "Name pattern:", 1)?;
        self.button(window, Control::Find, "Find")?;
        self.button(window, Control::Stop, "Stop")?;

        let mut status = Line::new();
        let matches = window.results.len();
        let noun = if matches == 1 { "match" } else { "matches" };
        let result = match window.search {
            SearchStatus::Idle => write!(status, "Ready to search"),
            SearchStatus::Running => write!(status, "Searching... {matches} {noun}"),
            SearchStatus::Stopping => write!(status, "Stopping... {matches} {noun}"),
            SearchStatus::Stopped => write!(status, "Search stopped — {matches} {noun}"),
            SearchStatus::Complete if matches == 0 => {
                write!(status, "Search complete — no matches")
            }
            SearchStatus::Complete => write!(status, "Search complete — {matches} {noun}"),
            SearchStatus::Incomplete => write!(status, "Partial results — {matches} {noun}"),
        };
        result.map_err(|_| -75)?;
        let status_y = left + 2 * layout.line;
        self.fill(rect(left, status_y, layout.width - left, 1), EDGE);
        self.label(
            rect(left, status_y + 1, layout.width - left, layout.line),
            status.text(),
            TEXT,
        )?;
        self.results(window)?;
        self.details(window)?;
        self.button(window, Control::Terminal, "Open Terminal Here")?;
        self.button(window, Control::Open, "Open")?;
        self.button(window, Control::Close, "Close")
    }
}

pub(super) struct Frame {
    pub layout: Layout,
    current: Mapping,
    committed: Mapping,
    valid: bool,
    changed: Option<PixelRect>,
}

impl Frame {
    pub fn new(layout: Layout) -> Result<Self> {
        let bytes = layout.width * layout.height * size_of::<u32>();
        Ok(Self {
            layout,
            current: Mapping::new(bytes)?,
            committed: Mapping::new(bytes)?,
            valid: false,
            changed: None,
        })
    }

    pub fn draw(&mut self, window: &Window, font: &mut Font) -> Result<()> {
        let layout = self.layout;
        let height = layout.height;
        let count = layout.width * height;
        let current = pixels(&mut self.current, count);
        Painter {
            pixels: current,
            layout,
            font,
        }
        .draw(window)?;
        let mut overlay = crate::file_ui::Paint {
            pixels: current,
            size: (layout.width, height),
            font,
        };
        if let Some(popup) = &window.popup {
            popup.draw(&mut overlay)?;
        }
        window.textbox.draw(current, (layout.width, height), font)?;
        self.changed = if self.valid {
            differences(
                pixels(&mut self.current, count),
                pixels(&mut self.committed, count),
                layout.width,
            )
        } else {
            Some(rect(0, 0, layout.width, height))
        };
        Ok(())
    }

    pub fn present(&mut self, client: &Client<Window>) -> Result<()> {
        let Some(r) = self.changed else { return Ok(()) };
        let Layout { width, height, .. } = self.layout;
        let pixels = pixels(&mut self.current, width * height);
        if self.valid {
            client.patch(r, |i| {
                pixels[(r.y + i / r.width) * width + r.x + i % r.width]
            })?;
        } else {
            client.present(width, height, |i| pixels[i])?;
            self.valid = true;
        }
        core::mem::swap(&mut self.current, &mut self.committed);
        self.changed = None;
        Ok(())
    }
}

fn pixels(mapping: &mut Mapping, count: usize) -> &mut [u32] {
    // SAFETY: Frame owns a writable mapping aligned and sized for this image.
    unsafe { core::slice::from_raw_parts_mut(mapping.ptr.as_ptr().cast::<u32>(), count) }
}

fn differences(current: &[u32], old: &[u32], width: usize) -> Option<PixelRect> {
    let (mut left, mut top, mut right, mut bottom) = (width, 0, 0, 0);
    for (y, (row, old)) in current
        .chunks_exact(width)
        .zip(old.chunks_exact(width))
        .enumerate()
    {
        if let Some(start) = row.iter().zip(old).position(|(a, b)| a != b) {
            let end = row.iter().zip(old).rposition(|(a, b)| a != b).unwrap() + 1;
            if bottom == 0 {
                top = y;
            }
            left = left.min(start);
            right = right.max(end);
            bottom = y + 1;
        }
    }
    (bottom != 0).then(|| rect(left, top, right - left, bottom - top))
}
