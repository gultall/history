//! Draws the same bounded viewport used by pointer hit testing.
use crate::{
    Action, BAR_HEIGHT, Context, Field, Focus, Form, Kind, MENUS, Pane, Target, Window, desktop::*,
    desktop_client::Client,
};
use core::fmt::{self, Write};
use gultall_text::{Font, Surface};

const ROW: usize = 25;
const PAD: usize = 8;
const BODY: usize = BAR_HEIGHT + 36;
const CONTEXT_ROW: usize = 24;
const BORDER: u32 = 0x00556984;
const PANEL: u32 = 0x00242b36;
const PAPER: u32 = 0x00171d27;
const BUTTON: u32 = 0x00404d5e;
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

fn inside(r: PixelRect, (x, y): (i32, i32)) -> bool {
    x >= 0
        && y >= 0
        && (r.x..r.x + r.width).contains(&(x as usize))
        && (r.y..r.y + r.height).contains(&(y as usize))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Layout {
    width: usize,
    height: usize,
}

impl Layout {
    fn bottom(self) -> usize {
        self.height.saturating_sub(ROW)
    }

    fn split(self) -> usize {
        self.width / 3
    }

    fn start(pane: Pane) -> usize {
        BODY + if pane == Pane::Table { ROW } else { 0 }
    }

    pub fn rows(self, pane: Pane) -> usize {
        self.bottom().saturating_sub(Self::start(pane)) / ROW
    }

    pub fn pane_at(self, (x, y): (i32, i32)) -> Option<Pane> {
        if inside(
            rect(0, BODY, self.width, self.bottom().saturating_sub(BODY)),
            (x, y),
        ) {
            Some(if x < self.split() as i32 {
                Pane::Tree
            } else {
                Pane::Table
            })
        } else {
            None
        }
    }

    fn row(self, pane: Pane, row: usize) -> PixelRect {
        let y = Self::start(pane) + row * ROW;
        match pane {
            Pane::Tree => rect(6, y, self.split().saturating_sub(11), ROW),
            Pane::Table => rect(
                self.split() + 1,
                y,
                self.width.saturating_sub(self.split() + 1),
                ROW,
            ),
        }
    }

    fn columns(self) -> [usize; 4] {
        let x = self.split() + 1;
        let width = self.width.saturating_sub(x);
        [x, x + width * 39 / 100, x + width * 62 / 100, self.width]
    }

    fn disclosure(self, row: usize, depth: usize) -> PixelRect {
        let band = self.row(Pane::Tree, row);
        let x = band.x + depth.saturating_mul(14).min(band.width.saturating_sub(55));
        rect(x, band.y, 14, ROW)
    }

    pub fn context_rows(height: usize, count: usize) -> usize {
        count.min((height.saturating_sub(4) / CONTEXT_ROW).max(1))
    }

    fn context_bounds(self, context: &Context) -> PixelRect {
        let height =
            (Self::context_rows(self.height, context.count) * CONTEXT_ROW + 4).min(self.height);
        let width = self.width.min(184);
        rect(
            context.at.0.min(self.width.saturating_sub(width)),
            context.at.1.min(self.height.saturating_sub(height)),
            width,
            height,
        )
    }

    fn context_row(self, context: &Context, row: usize) -> PixelRect {
        let bounds = self.context_bounds(context);
        rect(
            bounds.x + 2,
            bounds.y + 2 + (row - context.top) * CONTEXT_ROW,
            bounds.width.saturating_sub(4),
            CONTEXT_ROW,
        )
    }

    fn dialog(self) -> PixelRect {
        let w = self.width.saturating_sub(12).min(410);
        let h = self.height.saturating_sub(8).min(210);
        rect((self.width - w) / 2, (self.height - h) / 2, w, h)
    }

    pub(super) fn field(self, second: bool) -> PixelRect {
        let r = self.dialog();
        let y = r.y + if second { 129 } else { 54 };
        rect(r.x + 12, y, r.width.saturating_sub(24), 24)
    }

    fn choice(self, index: usize) -> PixelRect {
        let r = self.dialog();
        let columns = 3;
        let width = r.width.saturating_sub(24) / columns;
        rect(
            r.x + 12 + index % columns * width,
            r.y + 97 + (index / columns) * 20,
            width.saturating_sub(3),
            18,
        )
    }

    fn value(self, form: &Form) -> PixelRect {
        let mut field = self.field(true);
        if !form.value.as_ref().unwrap().choose_type {
            field.y -= 26;
        } else {
            field.y += 10;
        }
        field
    }

    fn radio(self, form: &Form, selected: bool) -> PixelRect {
        let field = self.value(form);
        let width = (field.width / 2).min(88);
        rect(
            field.x + usize::from(!selected) * width,
            field.y,
            width,
            field.height,
        )
    }

    fn button(self, index: usize) -> PixelRect {
        let r = self.dialog();
        let width = (r.width.saturating_sub(28) / 3).min(105);
        rect(
            r.x + r.width.saturating_sub((index + 1) * (width + 5) + 7),
            r.y + r.height.saturating_sub(37),
            width,
            25,
        )
    }
}

impl Window {
    pub(super) fn layout(&self) -> Layout {
        Layout {
            width: self.width,
            height: self.height,
        }
    }

    pub(super) fn hit(&self, point: (i32, i32)) -> Option<Target> {
        let layout = self.layout();
        if let Some(context) = &self.context {
            let visible = Layout::context_rows(self.height, context.count);
            return (context.top..context.top + visible)
                .find(|&row| inside(layout.context_row(context, row), point))
                .map(Target::Context);
        }
        if let Some(form) = &self.prompt {
            if inside(layout.button(0), point) {
                return Some(Target::Cancel);
            }
            if layout.dialog().height < 204 {
                return None;
            }
            if inside(layout.button(1), point) {
                return Some(Target::Accept);
            }
            {
                if form.name.is_some() && inside(layout.field(false), point) {
                    return Some(Target::Focus(Focus::Name));
                }
                if let Some(value) = &form.value {
                    if value.choose_type {
                        for (index, kind) in Kind::ALL.into_iter().enumerate() {
                            if inside(layout.choice(index), point) {
                                return Some(Target::Type(kind));
                            }
                        }
                    }
                    match value.kind {
                        Kind::Boolean => {
                            return [true, false]
                                .into_iter()
                                .find(|&button| inside(layout.radio(form, button), point))
                                .map(Target::Boolean);
                        }
                        Kind::String | Kind::Number if inside(layout.value(form), point) => {
                            return Some(Target::Focus(Focus::Value));
                        }
                        _ => {}
                    }
                }
            }
            return None;
        }
        let pane = layout.pane_at(point)?;
        let doc = self.doc.as_ref()?;
        let y = point.1 as usize;
        let row = y.checked_sub(Layout::start(pane))? / ROW;
        match pane {
            Pane::Tree if row < layout.rows(pane) => {
                let (index, depth) = self.tree().nth(self.top + row)?;
                let has_children = doc
                    .children(index)
                    .any(|child| doc.nodes[child].kind.close().is_some());
                Some(
                    if has_children && inside(layout.disclosure(row, depth), point) {
                        Target::Disclosure(index)
                    } else {
                        Target::Tree(index)
                    },
                )
            }
            Pane::Tree => None,
            Pane::Table => Some(
                self.table()
                    .nth(self.table_top + row)
                    .filter(|_| row < layout.rows(pane))
                    .map_or(Target::EmptyTable, Target::Property),
            ),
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

    fn icon(&mut self, x: usize, y: usize, container: bool) {
        let y = y + 8;
        if container {
            let yellow = 0x00f0bf59;
            self.outline(rect(x, y + 2, 12, 8), yellow);
            self.fill(rect(x + 1, y, 5, 2), yellow);
        } else {
            self.outline(rect(x + 1, y, 8, 11), 0x0098b1cc);
            self.fill(rect(x + 3, y + 4, 4, 1), 0x0098b1cc);
            self.fill(rect(x + 3, y + 6, 3, 1), 0x0098b1cc);
        }
    }

    fn disclosure(&mut self, r: PixelRect, expanded: bool) {
        let x = r.x + 3;
        let y = r.y + 10;
        for offset in 0..5 {
            if expanded {
                self.fill(rect(x + offset, y + 2 - offset.abs_diff(2), 1, 1), MUTED);
            } else {
                self.fill(rect(x + 2 - offset.abs_diff(2), y + offset, 1, 1), MUTED);
            }
        }
    }

    fn panes(&mut self, window: &Window) -> Result<()> {
        let layout = self.layout;
        let Some(doc) = &window.doc else {
            return Ok(());
        };
        let mut scratch = Buffer::new();
        let split = layout.split();
        self.fill(
            rect(split, BODY, 1, layout.bottom().saturating_sub(BODY)),
            BORDER,
        );
        self.fill(
            rect(split + 1, BODY, layout.width.saturating_sub(split + 1), ROW),
            0x002b3442,
        );
        let columns = layout.columns();
        for (index, label) in ["Name", "Type", "Value"].into_iter().enumerate() {
            let x = columns[index] + 8;
            self.label(
                rect(
                    x,
                    BODY + 2,
                    columns[index + 1].saturating_sub(x + 5),
                    ROW - 2,
                ),
                label,
                MUTED,
            )?;
        }
        for (row, (index, depth)) in window
            .tree()
            .skip(window.top)
            .take(layout.rows(Pane::Tree))
            .enumerate()
        {
            let r = layout.row(Pane::Tree, row);
            let node = &doc.nodes[index];
            if index == window.container {
                self.fill(r, BLUE);
            }
            let marker = layout.disclosure(row, depth);
            if doc
                .children(index)
                .any(|child| doc.nodes[child].kind.close().is_some())
            {
                self.disclosure(marker, node.expanded);
            }
            let x = marker.x + marker.width;
            self.icon(x, r.y, node.kind.close().is_some());
            let (mut label, name) = (Line::<36>::new(), node.key.clone());
            let text = node_name(doc, index, name, &mut scratch, &mut label);
            self.label(
                rect(x + 16, r.y + 2, split.saturating_sub(x + 21), ROW - 2),
                text,
                INK,
            )?;
        }
        for (row, index) in window
            .table()
            .skip(window.table_top)
            .take(layout.rows(Pane::Table))
            .enumerate()
        {
            let r = layout.row(Pane::Table, row);
            let node = &doc.nodes[index];
            if window.pane == Pane::Table && index == window.selected {
                self.fill(r, BLUE);
            }
            let x = columns[0] + 7;
            self.icon(x, r.y, node.kind.close().is_some());
            let x = x + 16;
            let mut label = Line::<36>::new();
            let name = node_name(doc, index, node.key.clone(), &mut scratch, &mut label);
            self.label(
                rect(x, r.y + 2, columns[1].saturating_sub(x + 5), ROW - 2),
                name,
                INK,
            )?;
            let x = columns[1] + 8;
            self.label(
                rect(x, r.y + 2, columns[2].saturating_sub(x + 5), ROW - 2),
                node.kind.label(),
                MUTED,
            )?;
            let value = match node.kind {
                Kind::Object => "{…}",
                Kind::Array => "[…]",
                Kind::String => display_string(doc, node.value.clone(), &mut scratch),
                _ => doc.text(node.value.clone()),
            };
            let x = columns[2] + 8;
            self.label(
                rect(x, r.y + 2, columns[3].saturating_sub(x + 5), ROW - 2),
                value,
                INK,
            )?;
        }
        Ok(())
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

    fn button(&mut self, r: PixelRect, label: &str, primary: bool) -> Result<()> {
        crate::ui_font::Button {
            primary,
            ..Default::default()
        }
        .draw(
            self.pixels,
            (self.layout.width, self.layout.height),
            self.font,
            r,
            label,
        )
    }

    fn prompt(&mut self, window: &Window, prompt: &Form) -> Result<()> {
        let layout = self.layout;
        let r = layout.dialog();
        self.fill(r, PANEL);
        self.outline(r, BORDER);
        if r.height < 204 {
            self.label(
                rect(r.x + 9, r.y + 6, r.width.saturating_sub(18), 22),
                "Enlarge the window to edit.",
                INK,
            )?;
            return self.button(layout.button(0), "Cancel", false);
        }
        let heading = rect(r.x + 1, r.y + 1, r.width.saturating_sub(2), 26);
        self.fill(heading, 0x00204175);
        let mut title = Line::<48>::new();
        let label = match prompt.edit {
            crate::Edit::Rename(_) => "Rename property",
            crate::Edit::Add(_) => "Add value",
            crate::Edit::Insert(..) => "Insert array item",
            crate::Edit::Value(_) => {
                let kind = window.doc.as_ref().unwrap().nodes[window.selected].kind;
                let _ = write!(title, "Edit {}", kind.title());
                title.text()
            }
        };
        self.label(
            rect(r.x + 11, r.y + 4, r.width.saturating_sub(22), 22),
            label,
            INK,
        )?;
        let line = |y| rect(r.x + 12, r.y + y, r.width.saturating_sub(24), 21);
        let form = prompt;
        if let Some(field) = &form.name {
            self.label(line(33), "Property name", MUTED)?;
            self.field(layout.field(false), field, form.focus == Focus::Name)?;
        } else if let crate::Edit::Value(index) = form.edit {
            let doc = window.doc.as_ref().unwrap();
            let label = if index == 0 {
                "Root value"
            } else if doc.nodes[index].key.is_some() {
                "Property name"
            } else {
                "Array item"
            };
            self.label(line(33), label, MUTED)?;
            let mut scratch = Buffer::new();
            let mut name = Line::<36>::new();
            let node = &doc.nodes[index];
            let name = node_name(doc, index, node.key.clone(), &mut scratch, &mut name);
            self.label(line(55), name, INK)?;
        }
        if let Some(value) = &form.value {
            if value.choose_type {
                self.label(line(77), "Type", MUTED)?;
                for (index, kind) in Kind::ALL.into_iter().enumerate() {
                    self.button(layout.choice(index), kind.title(), kind == value.kind)?;
                }
            } else {
                self.label(line(81), "Value", MUTED)?;
            }
            match value.kind {
                Kind::String | Kind::Number => {
                    self.field(layout.value(form), &value.text, form.focus == Focus::Value)?;
                }
                Kind::Boolean => {
                    for (state, name) in [(true, "True"), (false, "False")] {
                        let radio = layout.radio(form, state);
                        let y = radio.y + 7;
                        let border = if form.focus == Focus::Value {
                            ACCENT
                        } else {
                            MUTED
                        };
                        for offset in 0..9 {
                            let inset = usize::from(offset == 0 || offset == 8) * 2;
                            if inset != 0 {
                                self.fill(
                                    rect(radio.x + 1 + inset, y + offset, 9 - 2 * inset, 1),
                                    border,
                                );
                            } else {
                                let inset = usize::from(offset == 1 || offset == 7);
                                self.fill(rect(radio.x + 1 + inset, y + offset, 1, 1), border);
                                self.fill(rect(radio.x + 9 - inset, y + offset, 1, 1), border);
                            }
                        }
                        if state == value.boolean {
                            self.fill(rect(radio.x + 4, y + 3, 3, 3), INK);
                        }
                        self.label(
                            rect(
                                radio.x + 15,
                                radio.y + 2,
                                radio.width.saturating_sub(17),
                                radio.height,
                            ),
                            name,
                            INK,
                        )?;
                    }
                }
                _ => {}
            }
        }
        self.button(layout.button(0), "Cancel", false)?;
        self.button(layout.button(1), "OK", true)?;
        Ok(())
    }

    fn context(&mut self, context: &Context) -> Result<()> {
        let layout = self.layout;
        let bounds = layout.context_bounds(context);
        self.fill(bounds, PANEL);
        self.outline(bounds, BORDER);
        let visible = Layout::context_rows(layout.height, context.count);
        for row in context.top..context.top + visible {
            let r = layout.context_row(context, row);
            if row == context.selected {
                self.fill(r, BLUE);
            }
            let label = match context.items[row].unwrap() {
                Action::Browse => "Open",
                Action::Toggle => "Expand / Collapse",
                Action::Edit => "Modify…",
                Action::Rename => "Rename…",
                Action::Add => "Add Value…",
                Action::Insert => "Insert Before…",
                Action::MoveUp => "Move Up",
                Action::MoveDown => "Move Down",
                Action::Remove => "Delete…",
                _ => unreachable!(),
            };
            self.label(
                rect(r.x + 8, r.y + 2, r.width.saturating_sub(14), r.height),
                label,
                INK,
            )?;
        }
        Ok(())
    }

    fn draw(&mut self, window: &Window) -> Result<()> {
        let layout = self.layout;
        let width = layout.width;
        self.pixels.fill(PAPER);
        self.fill(rect(0, BAR_HEIGHT, width, BODY - BAR_HEIGHT), PANEL);
        let path = rect(PAD, BAR_HEIGHT + 4, width.saturating_sub(2 * PAD), ROW + 3);
        self.fill(path, PAPER);
        self.outline(path, BUTTON);
        let title = if window.path.is_empty() && window.doc.is_some() {
            &b"Untitled"[..]
        } else {
            &window.path
        };
        self.text(
            rect(path.x + 6, path.y + 4, path.width.saturating_sub(12), ROW),
            (if window.modified { "* " } else { "" })
                .chars()
                .chain(path_chars(title, false)),
            INK,
        )?;
        self.panes(window)?;
        let y = layout.bottom();
        self.fill(rect(0, y, width, ROW), PANEL);
        let mut message = Line::<160>::new();
        let _ = message.write_str(window.status);
        if window.status.is_empty()
            && let Some(doc) = &window.doc
        {
            let (mut scratch, mut name) = (Buffer::new(), Line::<36>::new());
            let node = &doc.nodes[window.container];
            if window.container != 0 {
                let _ = message.write_str(if node.parent == Some(0) {
                    "Root / "
                } else {
                    "Root / … / "
                });
            }
            let text = node_name(
                doc,
                window.container,
                node.key.clone(),
                &mut scratch,
                &mut name,
            );
            let _ = message.write_str(text);
            let mut count = Line::<40>::new();
            let rows = window.table().count();
            let noun = match node.kind {
                Kind::Object => "properties",
                Kind::Array => "items",
                _ => "value",
            };
            let _ = write!(count, "{rows} {noun}");
            let pixels = ((self.font.measure(FONT, count.text())? + 63) / 64) as usize;
            self.label(
                rect(width.saturating_sub(pixels + PAD), y + 2, pixels, ROW - 2),
                count.text(),
                MUTED,
            )?;
        }
        self.label(
            rect(
                PAD,
                y + 2,
                width.saturating_sub(if window.status.is_empty() {
                    102
                } else {
                    2 * PAD
                }),
                ROW - 2,
            ),
            message.text(),
            MUTED,
        )?;
        window
            .menu
            .paint(MENUS, self.pixels, width, layout.height, self.font)?;
        if let Some(prompt) = &window.prompt {
            self.prompt(window, prompt)?;
        }
        if let Some(context) = &window.context {
            self.context(context)?;
        }
        Ok(())
    }
}

fn display_string<'a>(
    doc: &'a crate::Document,
    range: core::ops::Range<usize>,
    scratch: &'a mut Buffer<u8>,
) -> &'a str {
    // Large keys and strings can exhaust scratch space. Keep the document
    // available and show its source spelling if decoding cannot allocate.
    doc.decoded(range.clone(), scratch)
        .unwrap_or_else(|_| doc.text(range))
}

fn node_name<'a>(
    doc: &'a crate::Document,
    index: usize,
    key: Option<core::ops::Range<usize>>,
    scratch: &'a mut Buffer<u8>,
    number: &'a mut Line<36>,
) -> &'a str {
    if let Some(key) = key {
        display_string(doc, key, scratch)
    } else if index == 0 {
        "Root"
    } else {
        let _ = write!(number, "[{}]", doc.nodes[index].ordinal);
        number.text()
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
