//! Per-user Editor preferences. Publish independently edited keys together.
use super::*;
use dialog_paint::{self as paint, INK, MUTED, Paint, contains, point, rect};
use ui_dialogs::modal::{self, Dialog};

const SIZE: (usize, usize) = (490, 206);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Width,
    InheritWidth,
    Font,
    InheritFont,
    Ok,
    Apply,
    Cancel,
}

const CONTROLS: [Control; 7] = [
    Control::Width,
    Control::InheritWidth,
    Control::Font,
    Control::InheritFont,
    Control::Ok,
    Control::Cancel,
    Control::Apply,
];

impl Control {
    fn bounds(self, (w, h): (usize, usize)) -> PixelRect {
        match self {
            Self::Width => rect(124, 14, 66, 26),
            Self::InheritWidth => rect(w.saturating_sub(142), 14, 126, 26),
            Self::Font => rect(16, 82, w.saturating_sub(164), 26),
            Self::InheritFont => rect(w.saturating_sub(142), 82, 126, 26),
            Self::Ok => paint::settings_buttons((w, h))[0],
            Self::Cancel => paint::settings_buttons((w, h))[1],
            Self::Apply => paint::settings_buttons((w, h))[2],
        }
    }

    fn activate(self) -> paint::Input<Self> {
        match self {
            Self::Width | Self::Font => paint::Input::None,
            Self::Cancel => paint::Input::Cancel,
            _ => paint::Input::Choose(self),
        }
    }
}

struct SettingsDialog {
    field: path_field::Field,
    font: app_font::Draft,
    edited: bool,
    inherited: bool,
    notice: &'static str,
    error: Option<i64>,
    focus: Control,
    pressed: Option<Control>,
    modifiers: u8,
    locks: u64,
}

impl SettingsDialog {
    fn value(&mut self, width: usize) -> Result<()> {
        use core::fmt::Write;
        let mut value = StatusLine::new();
        write!(value, "{width}").map_err(|_| -75)?;
        self.field
            .replace(0..self.field.bytes.len(), value.text().as_bytes(), 2)?;
        self.field.select_all();
        Ok(())
    }

    fn width(&self) -> Result<usize> {
        let width = core::str::from_utf8(&self.field.bytes)
            .map_err(|_| -34)?
            .parse()
            .map_err(|_| -34)?;
        checked_width(width).map_err(|_| -34)
    }

    fn edited(&mut self) {
        self.edited = true;
        self.inherited = false;
        self.error = None;
        self.notice = "";
    }

    fn field(&self) -> Option<(&path_field::Field, usize)> {
        match self.focus {
            Control::Width => Some((&self.field, 2)),
            Control::Font => Some((&self.font.field, app_font::PATH_MAX)),
            _ => None,
        }
    }

    fn key(&mut self, code: u64, value: u64) -> Result<paint::Input<Control>> {
        let modifier = match code {
            42 => 1,
            54 => 2,
            29 => 4,
            97 => 8,
            _ => 0,
        };
        if modifier != 0 {
            if value == 0 {
                self.modifiers &= !modifier;
            } else {
                self.modifiers |= modifier;
            }
        } else if matches!(value, 1 | 2) {
            let shift = self.modifiers & 3 != 0;
            let ctrl = self.modifiers & 12 != 0;
            match code {
                1 if value == 1 => return Ok(paint::Input::Cancel),
                15 if value == 1 => {
                    let count = CONTROLS.len();
                    let index = CONTROLS
                        .iter()
                        .position(|&item| item == self.focus)
                        .unwrap();
                    self.focus = CONTROLS[(index + if shift { count - 1 } else { 1 }) % count];
                }
                28 | 96 if value == 1 => {
                    return Ok(if self.field().is_some() {
                        Control::Ok
                    } else {
                        self.focus
                    }
                    .activate());
                }
                57 if value == 1 && self.field().is_none() => return Ok(self.focus.activate()),
                _ if self.focus == Control::Width => {
                    let revision = self.field.revision;
                    self.field.digits(code, shift, ctrl, self.locks, 2)?;
                    if revision != self.field.revision {
                        self.edited();
                    }
                }
                _ if self.focus == Control::Font => {
                    let revision = self.font.field.revision;
                    self.font.field.key_limited(
                        code,
                        shift,
                        ctrl,
                        self.locks,
                        app_font::PATH_MAX,
                    )?;
                    if revision != self.font.field.revision {
                        self.font.changed();
                        self.error = None;
                        self.notice = "";
                    }
                }
                _ => {}
            }
        }
        Ok(paint::Input::None)
    }
}

impl Dialog for SettingsDialog {
    type Action = Control;

    fn size(&self) -> (usize, usize) {
        SIZE
    }

    fn title(&self) -> &[u8] {
        b"Editor Settings"
    }

    fn draw(&self, paint: &mut Paint<'_>) -> Result<()> {
        let (w, h) = paint.size;
        paint.fill(rect(0, 0, w, h), paint::FACE);
        paint.text(rect(16, 14, 104, 26), "Tab width", INK)?;
        paint.text(rect(200, 14, 140, 26), "columns (1–32)", MUTED)?;
        paint.text(
            rect(16, 43, w.saturating_sub(32), 20),
            if self.inherited {
                "Inherited"
            } else {
                "Personal override"
            },
            MUTED,
        )?;
        paint.text(
            rect(16, 62, w.saturating_sub(32), 20),
            "Default monospace font",
            INK,
        )?;
        for (control, field) in [
            (Control::Width, &self.field),
            (Control::Font, &self.font.field),
        ] {
            let bounds = control.bounds(paint.size);
            text_field::draw(paint, field, bounds, self.focus == control)?;
        }
        paint.text(
            rect(16, 109, w.saturating_sub(32), 21),
            self.font.source(),
            MUTED,
        )?;
        paint.text(rect(16, 139, w.saturating_sub(32), 23), self.notice, MUTED)?;
        for (control, label) in [
            (Control::InheritWidth, "Use inherited"),
            (Control::InheritFont, "Use inherited"),
            (Control::Ok, "OK"),
            (Control::Apply, "Apply"),
            (Control::Cancel, "Cancel"),
        ] {
            paint.action(
                control.bounds(paint.size),
                label,
                control == Control::Ok,
                self.focus == control,
                true,
            )?;
        }
        if matches!(self.focus, Control::Width | Control::Font) {
            let focus = self.focus.bounds(paint.size);
            paint.fill(
                rect(
                    focus.x + 3,
                    focus.y + focus.height - 3,
                    focus.width.saturating_sub(6),
                    1,
                ),
                0x009bc8ff,
            );
        }
        Ok(())
    }

    fn take_error(&mut self) -> Option<(&'static str, &'static str)> {
        self.error.take().map(|error| {
            (
                "Editor Settings",
                match error {
                    -34 => "Enter a width from 1 to 32.",
                    -74 | -22 | -2 => "Check the absolute path to a monospace TrueType font.",
                    _ => "Could not save Editor settings.",
                },
            )
        })
    }

    fn error(&mut self, error: i64) {
        self.error = Some(error);
    }

    fn text_selection(&self) -> Option<(&[u8], usize)> {
        self.field()
            .map(|(field, limit)| (&field.bytes[field.selection()], limit))
    }

    fn text_select_all(&mut self) {
        match self.focus {
            Control::Width => self.field.select_all(),
            Control::Font => self.font.field.select_all(),
            _ => {}
        }
    }

    fn text_focus_at(&mut self, size: (usize, usize), cursor: u64) -> bool {
        let Some((x, y)) = point(cursor) else {
            return false;
        };
        if let Some(control) = [Control::Width, Control::Font]
            .into_iter()
            .find(|control| contains(control.bounds(size), x, y))
        {
            self.focus = control;
            true
        } else {
            false
        }
    }

    fn text_replace(&mut self, text: &[u8]) -> Result<()> {
        match self.focus {
            Control::Width => {
                if !text.iter().all(u8::is_ascii_digit) {
                    return Err(-34);
                }
                self.field.apply_clipboard(text, 2)?;
                self.edited();
            }
            Control::Font => {
                self.font.field.apply_clipboard(text, app_font::PATH_MAX)?;
                self.font.changed();
                self.error = None;
                self.notice = "";
            }
            _ => {}
        }
        Ok(())
    }

    fn input(&mut self, size: (usize, usize), op: u64, a: u64, b: u64) -> paint::Input<Control> {
        for (control, field) in [
            (Control::Width, &mut self.field),
            (Control::Font, &mut self.font.field),
        ] {
            if field.pointer_event(
                control.bounds(size),
                7,
                self.modifiers & 3 != 0 && self.focus == control,
                (op, a, b),
            ) {
                self.focus = control;
                return paint::Input::None;
            }
        }
        match op {
            WINDOW_CONFIGURE => self.pressed = None,
            WINDOW_RESET => {
                self.pressed = None;
                self.modifiers = 0;
                self.locks = b;
            }
            WINDOW_LOCK_STATE => self.locks = a,
            WINDOW_KEY => match self.key(a, b) {
                Ok(action) => return action,
                Err(error) => self.error = Some(error),
            },
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) => {
                let target = point(a).and_then(|(x, y)| {
                    CONTROLS
                        .into_iter()
                        .find(|&control| contains(control.bounds(size), x, y))
                });
                if b >> 32 == 1 {
                    self.pressed = target;
                    if let Some(control) = target {
                        self.focus = control;
                    }
                } else if let Some(control) = self.pressed.take()
                    && target == Some(control)
                {
                    return control.activate();
                }
            }
            _ => {}
        }
        paint::Input::None
    }
}

pub(super) fn run(client: &Client<Editor>, font: &mut Font) -> Result<()> {
    let editor = client.state.borrow();
    let home = editor.home.as_deref();
    let resolved = app_font::settings(SETTINGS_FILE, home, FONT_KEYS)?;
    let mut dialog = SettingsDialog {
        field: path_field::Field::new(b"")?,
        font: app_font::Draft::load(SETTINGS_FILE, home, FONT_KEYS)?,
        edited: false,
        inherited: !resolved
            .as_ref()
            .is_some_and(|settings| settings.is_overridden(TAB_WIDTH_KEY)),
        notice: "Font changes apply when Editor is reopened.",
        error: None,
        focus: Control::Width,
        pressed: None,
        modifiers: 0,
        locks: editor.locks,
    };
    dialog.value(tab_width(resolved.as_ref())?)?;
    drop(editor);
    modal::run_with(client, &mut dialog, font, |draft, action, progress| {
        progress()?;
        match action {
            Control::InheritWidth => {
                draft.value(load_tab_width(None)?)?;
                draft.edited = true;
                draft.inherited = true;
                draft.focus = Control::Width;
            }
            Control::InheritFont => {
                draft.font.restore(
                    SETTINGS_FILE,
                    client.state.borrow().home.as_deref(),
                    FONT_KEYS,
                )?;
                draft.focus = Control::Font;
            }
            Control::Apply | Control::Ok => {
                if draft.edited || draft.font.edited {
                    draft.commit(client)?;
                    draft.notice = "Saved. Reopen Editor to use the selected font.";
                }
                draft.error = None;
                return Ok(action == Control::Ok);
            }
            _ => unreachable!(),
        }
        draft.error = None;
        draft.notice = "";
        Ok(false)
    })
}

impl SettingsDialog {
    fn commit(&mut self, client: &Client<Editor>) -> Result<()> {
        use core::fmt::Write;
        let width = if self.inherited {
            load_tab_width(None)?
        } else {
            self.width()?
        };
        let mut number = StatusLine::new();
        write!(number, "{width}").map_err(|_| -75)?;
        let font = if self.font.edited {
            self.font.value(FONT_SIZE)?
        } else {
            None
        };
        let mut editor = client.state.borrow_mut();
        let home = editor.home.as_deref().ok_or(-13)?;
        gultall_settings::update_overrides(SETTINGS_FILE, preferences(home), |_, edit| {
            if self.edited {
                edit(
                    TAB_WIDTH_KEY,
                    (!self.inherited).then_some(number.text().as_bytes()),
                )?;
            }
            if self.font.edited {
                edit("font", font.as_deref())?;
            }
            Ok(())
        })?;
        if self.edited {
            editor.tab_width = width;
            editor.follow();
            editor.dirty = true;
            editor.error = None;
            editor.message = "Tab width updated";
            self.edited = false;
        }
        self.font.edited = false;
        Ok(())
    }
}
