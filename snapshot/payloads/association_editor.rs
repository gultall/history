//! Type and extension editor inside the File Associations window.
use super::Control;
use crate::{
    associations::{self, Baseline, FileType, Registry},
    buffer::Buffer,
    desktop::*,
    launcher_descriptor::{append, bytes},
    path_field::Field,
    ui_dialogs::dialog_paint::{
        BLUE, FACE, INK, INSET, Input, MUTED, Paint, contains, point, rect,
    },
    ui_font,
};

use gultall_syscall as p;

const LABELS: [&str; 3] = ["MIME type", "Display name", "Extensions"];
const BUTTONS: [&str; 3] = ["Save", "Remove Type", "Cancel"];

pub(super) struct Editor {
    fields: [Field; 3],
    baseline: Baseline,
    adding: bool,
    conflict_remove: bool,
    focus: usize,
    pressed: Option<usize>,
    modifiers: u8,
    locks: u64,
    pub error: Option<i64>,
}

impl Editor {
    pub fn new(kind: Option<&FileType>, registry: &Registry) -> Result<Self> {
        let baseline = Baseline::from_registry(kind, registry)?;
        let mut aliases = Buffer::new();
        if let Some(kind) = kind {
            for ext in registry.aliases(&kind.mime) {
                if !aliases.is_empty() {
                    aliases.append(b", ")?;
                }
                aliases.append(ext)?;
            }
        }
        let (mime, name) = kind.map_or((&b""[..], &b""[..]), |kind| (&*kind.mime, &*kind.name));
        let mut fields = [Field::new(mime)?, Field::new(name)?, Field::new(&aliases)?];
        let focus = usize::from(kind.is_some());
        fields[focus].select_all();
        Ok(Self {
            fields,
            baseline,
            adding: kind.is_none(),
            conflict_remove: false,
            focus,
            pressed: None,
            modifiers: 0,
            locks: 0,
            error: None,
        })
    }

    pub fn publish(&mut self, home: &[u8], remove: bool) -> Result<Buffer<u8>> {
        let mut mime = bytes(&[self.fields[0].bytes.trim_ascii()])?;
        mime.make_ascii_lowercase();
        let result = if remove {
            associations::edit_type(home, &mime, None, &[], false, &self.baseline)
        } else {
            let mut aliases = Buffer::new();
            let extensions = self.fields[2]
                .bytes
                .split(|byte| byte.is_ascii_whitespace() || *byte == b',');
            for ext in extensions.filter(|ext| !ext.is_empty()) {
                let ext = ext.strip_prefix(b".").unwrap_or(ext);
                append(&mut aliases, ext)?;
            }
            associations::edit_type(
                home,
                &mime,
                Some(self.fields[1].bytes.trim_ascii()),
                &aliases,
                self.adding,
                &self.baseline,
            )
        };
        if result == Err(-116) {
            self.conflict_remove = remove;
            let registry = Registry::load(Some(home))?;
            if !registry.invalid_profile {
                self.baseline.acknowledge(&mime, &registry)?;
            }
        }
        result?;
        Ok(mime)
    }

    fn bounds(size: (usize, usize), index: usize) -> PixelRect {
        let (w, h) = size;
        if index < 3 {
            rect(16, 58 + 60 * index, w.saturating_sub(32), 27)
        } else {
            let width = (w.saturating_sub(44) / 3).min(124);
            let x = w.saturating_sub(16 + (6 - index) * width + (5 - index) * 6);
            rect(x, h.saturating_sub(38), width, 27)
        }
    }

    fn enabled(&self, index: usize) -> bool {
        (index != 0 || self.adding) && (index != 4 || !self.adding)
    }

    fn active_field(&self) -> Option<&Field> {
        self.fields
            .get(self.focus)
            .filter(|_| self.enabled(self.focus))
    }

    fn active_field_mut(&mut self) -> Option<&mut Field> {
        if self.enabled(self.focus) {
            self.fields.get_mut(self.focus)
        } else {
            None
        }
    }

    pub fn text_selection(&self) -> Option<(&[u8], usize)> {
        let field = self.active_field()?;
        Some((&field.bytes[field.selection()], usize::MAX))
    }

    pub fn text_replace(&mut self, text: &[u8]) -> Result<()> {
        self.active_field_mut()
            .ok_or(-22)?
            .apply_clipboard(text, usize::MAX)
    }

    pub fn select_all(&mut self) {
        if let Some(field) = self.active_field_mut() {
            field.select_all();
        }
    }

    pub fn focus_at(&mut self, size: (usize, usize), packed: u64) -> bool {
        if let Some((x, y)) = point(packed)
            && let Some(index) = (0..3)
                .find(|&index| self.enabled(index) && contains(Self::bounds(size, index), x, y))
        {
            self.focus = index;
            return true;
        }
        false
    }

    pub fn take_error(&mut self) -> Option<&'static str> {
        let code = self.error.take()?;
        let message = match code {
            -17 if self.adding => "This MIME type already exists.",
            -116 if self.conflict_remove => {
                "Another window saved your profile. Choose Remove Type again to confirm."
            }
            -116 => "Another window saved your profile. Choose Save again to apply your change.",
            -2 => "This MIME type was removed in another window.",
            -22 => "Enter a MIME type, a display name, and valid extensions.",
            -13 | -30 => "The file associations profile is not writable.",
            _ => "Could not update file associations.",
        };
        Some(message)
    }

    pub fn draw(&self, paint: &mut Paint<'_>) -> Result<()> {
        let w = paint.size.0;
        paint.pixels.fill(FACE);
        paint.text(
            rect(16, 8, w.saturating_sub(32), 26),
            if self.adding {
                "Add File Type"
            } else {
                "Edit File Type"
            },
            INK,
        )?;
        for (index, label) in LABELS.iter().enumerate() {
            let area = Self::bounds(paint.size, index);
            paint.text(rect(area.x, area.y - 24, area.width, 24), label, MUTED)?;
            self.draw_field(paint, area, index)?;
        }
        paint.text(
            rect(16, 207, w.saturating_sub(32), 22),
            "Enter extensions separated by commas. Adding an existing extension reassigns it.",
            MUTED,
        )?;
        for (index, label) in BUTTONS.iter().enumerate() {
            let index = index + 3;
            let area = Self::bounds(paint.size, index);
            let enabled = self.enabled(index);
            paint.action(area, label, index == 3, index == self.focus, enabled)?;
        }
        Ok(())
    }

    fn draw_field(&self, paint: &mut Paint<'_>, area: PixelRect, index: usize) -> Result<()> {
        paint.panel(area, INSET);
        let field = &self.fields[index];
        let editing = index == self.focus && self.enabled(index);
        let width = area.width.saturating_sub(8);
        let (skip, caret) = if editing {
            ui_font::path_caret(paint.font, 15, &field.bytes[..field.cursor.caret], width)
                .map_err(i64::from)?
        } else {
            (0, 0)
        };
        let _ = field
            .pointer
            .refresh(paint.font, 15, &field.bytes, skip, width);
        if editing {
            let (first, last) = ui_font::path_selection(
                paint.font,
                15,
                &field.bytes,
                skip,
                field.selection(),
                width,
            )?;
            paint.fill(
                rect(
                    area.x + 4 + first,
                    area.y + 2,
                    last - first,
                    area.height - 4,
                ),
                BLUE,
            );
        }
        paint.chars(
            rect(area.x + 4, area.y, width, area.height),
            path_chars(&field.bytes, false).skip(skip),
            if self.enabled(index) { INK } else { MUTED },
        )?;
        if editing && field.selection().is_empty() {
            paint.fill(
                rect(area.x + 4 + caret, area.y + 5, 1, area.height - 10),
                INK,
            );
        }
        Ok(())
    }

    fn action(index: usize) -> Input<Control> {
        match index {
            4 => Input::Choose(Control::RemoveType),
            5 => Input::Cancel,
            _ => Input::Choose(Control::SaveType),
        }
    }

    pub fn input(&mut self, size: (usize, usize), op: u64, a: u64, b: u64) -> Input<Control> {
        if matches!(op, WINDOW_RESET | WINDOW_LOCK_STATE | WINDOW_CONFIGURE) {
            self.pressed = None;
            if op == WINDOW_RESET {
                self.modifiers = 0;
                if a == 1 {
                    self.locks = b;
                }
            }
            if op == WINDOW_LOCK_STATE {
                self.locks = a;
            }
            for field in &mut self.fields {
                field.pointer.clear();
            }
            return Input::None;
        }
        if op == WINDOW_KEY {
            if let Some(bit) = [42, 54, 29, 97].iter().position(|&code| code == a) {
                if b == 0 {
                    self.modifiers &= !(1 << bit);
                } else {
                    self.modifiers |= 1 << bit;
                }
                return Input::None;
            }
            if b == 0 {
                return Input::None;
            }
            match a {
                1 => return Input::Cancel,
                15 if b == 1 => {
                    let step = if self.modifiers & 3 != 0 { 5 } else { 1 };
                    loop {
                        self.focus = (self.focus + step) % 6;
                        if self.enabled(self.focus) {
                            break;
                        }
                    }
                    self.select_all();
                }
                28 | 96 if b == 1 => return Self::action(self.focus),
                57 if self.focus >= 3 && b == 1 => return Self::action(self.focus),
                code => {
                    let (shift, ctrl, locks) = (
                        self.modifiers & 3 != 0,
                        self.modifiers & 12 != 0,
                        self.locks,
                    );
                    if let Some(field) = self.active_field_mut() {
                        self.error = field.key(code, shift, ctrl, locks).err();
                    }
                }
            }
            return Input::None;
        }
        let hit = point(a).and_then(|(x, y)| {
            (0..6).find(|&index| self.enabled(index) && contains(Self::bounds(size, index), x, y))
        });
        if op == WINDOW_BUTTON && b == 1u64 << 32 | u64::from(p::BTN_LEFT) {
            self.pressed = hit.filter(|&index| index >= 3);
            if let Some(index) = hit {
                self.focus = index;
            }
        }
        let area = Self::bounds(size, self.focus);
        let shift = self.modifiers & 3 != 0;
        if let Some(field) = self.active_field_mut()
            && field.pointer_event(area, 4, shift, (op, a, b))
        {
            return Input::None;
        }
        if op == WINDOW_BUTTON
            && b == u64::from(p::BTN_LEFT)
            && let Some(button) = self.pressed.take()
            && hit == Some(button)
        {
            return Self::action(button);
        }
        Input::None
    }
}
