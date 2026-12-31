//! The owned Settings dialog is serviced alongside the console. Its draft
//! becomes live only after the compositor acknowledges the preference write.
use super::*;
use crate::dialog_paint::{self as paint, Paint};

const EXTENT: (usize, usize) = (488, 218);
const FILE: &[u8] = b"terminal.jsonc";
const CWD: &str = "inherit_directory";
pub(super) const FONT_KEYS: &[&str] = &["font", "bold_font", CWD];
pub(super) fn inherit(home: Option<&[u8]>) -> Result<bool> {
    Ok(match app_font::settings(FILE, home, FONT_KEYS)? {
        Some(settings) => settings.boolean(CWD)?.unwrap_or(true),
        None => true,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Breaks,
    Directory,
    Font,
    Inherit,
    Ok,
    Apply,
    Cancel,
}

struct State {
    size: (usize, usize),
    original: Option<bool>,
    checked: bool,
    directory: bool,
    prior_directory: bool,
    focus: Control,
    pressed: Option<Control>,
    apply: Option<bool>,
    font: Option<app_font::Draft>,
    clipboard: textbox::Input,
    restore_font: bool,
    modifiers: u8,
    locks: u64,
    close_on_save: bool,
    saving: bool,
    closed: bool,
    dirty: bool,
    status: &'static str,
    error: Option<&'static str>,
}

impl State {
    fn rect(&self, control: Control) -> PixelRect {
        let (w, _) = self.size;
        match control {
            Control::Directory => paint::rect(16, 40, w.saturating_sub(32), 24),
            Control::Breaks => paint::rect(16, 14, w.saturating_sub(32), 24),
            Control::Font => paint::rect(16, 93, w.saturating_sub(164), 25),
            Control::Inherit => paint::rect(w.saturating_sub(142), 93, 126, 25),
            Control::Ok => paint::settings_buttons(self.size)[0],
            Control::Cancel => paint::settings_buttons(self.size)[1],
            Control::Apply => paint::settings_buttons(self.size)[2],
        }
    }

    fn activate(&mut self, control: Control) {
        match control {
            Control::Directory => self.directory = !self.directory,
            Control::Breaks if self.original.is_some() => self.checked = !self.checked,
            Control::Ok | Control::Apply => self.apply = Some(control == Control::Ok),
            Control::Inherit => self.restore_font = true,
            Control::Cancel => self.closed = true,
            _ => {}
        }
    }
}

const CONTROLS: [Control; 7] = [
    Control::Breaks,
    Control::Directory,
    Control::Font,
    Control::Inherit,
    Control::Ok,
    Control::Cancel,
    Control::Apply,
];

impl textbox::Host for State {
    fn clipboard_input(&mut self) -> &mut textbox::Input {
        &mut self.clipboard
    }

    fn text_selection(&self) -> Option<(&[u8], usize)> {
        if self.focus != Control::Font || self.saving {
            return None;
        }
        let field = &self.font.as_ref()?.field;
        Some((&field.bytes[field.selection()], app_font::PATH_MAX))
    }

    fn text_replace(&mut self, text: &[u8]) -> Result<()> {
        let font = self.font.as_mut().ok_or(-5)?;
        font.field.apply_clipboard(text, app_font::PATH_MAX)?;
        font.changed();
        Ok(())
    }

    fn text_select_all(&mut self) {
        if let Some(font) = &mut self.font {
            font.field.select_all();
        }
    }

    fn text_finished(&mut self, outcome: Result<()>) {
        if outcome.is_err() {
            self.error = Some("Could not complete the clipboard action.");
        }
        self.dirty = true;
    }
}

impl WindowEvents for State {
    fn closed(&self) -> bool {
        self.closed
    }

    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        let bounds = self.rect(Control::Font);
        let editable = !self.saving && self.font.is_some();
        if op == textbox::COMPLETED
            || textbox::Host::text_event(self, op, a, b, editable && self.focus == Control::Font)
        {
            self.dirty = true;
            return Ok(());
        }
        if editable
            && textbox::Input::context_press(op, b)
            && paint::point(a).is_some_and(|(x, y)| paint::contains(bounds, x, y))
        {
            self.pressed = None;
            self.focus = Control::Font;
            textbox::Host::open_text_menu(self, a, self.size);
            self.dirty = true;
            return Ok(());
        }
        if !self.saving
            && let Some(font) = &mut self.font
            && font
                .field
                .pointer_event(bounds, 7, self.modifiers & 3 != 0, (op, a, b))
        {
            self.focus = Control::Font;
            self.dirty = true;
            return Ok(());
        }
        match op {
            WINDOW_CONFIGURE
                if a > 0 && b > 0 && a.checked_mul(b).is_some_and(|n| n <= 4 * 1024 * 1024) =>
            {
                self.size = (a as usize, b as usize);
                self.pressed = None;
            }
            WINDOW_RESET => {
                self.pressed = None;
                self.modifiers = 0;
                self.locks = b;
            }
            WINDOW_LOCK_STATE => self.locks = a,
            _ if self.saving => return Ok(()),
            WINDOW_CLOSE => self.closed = true,
            WINDOW_KEY if matches!(a, 42 | 54 | 29 | 97) => {
                let bit = match a {
                    42 => 1,
                    54 => 2,
                    29 => 4,
                    _ => 8,
                };
                if b == 0 {
                    self.modifiers &= !bit;
                } else {
                    self.modifiers |= bit;
                }
            }
            WINDOW_KEY if b == 1 || b == 2 && self.focus == Control::Font => match a {
                1 => self.closed = true,
                15 => {
                    let index = CONTROLS
                        .iter()
                        .position(|&item| item == self.focus)
                        .unwrap();
                    let count = CONTROLS.len();
                    let step = if self.modifiers & 3 != 0 {
                        count - 1
                    } else {
                        1
                    };
                    self.focus = CONTROLS[(index + step) % count];
                }
                28 | 96 => self.activate(match self.focus {
                    Control::Breaks | Control::Directory | Control::Font => Control::Ok,
                    item => item,
                }),
                57 if self.focus != Control::Font => self.activate(self.focus),
                _ if self.focus == Control::Font => {
                    if let Some(font) = &mut self.font {
                        let shift = self.modifiers & 3 != 0;
                        let ctrl = self.modifiers & 12 != 0;
                        let revision = font.field.revision;
                        match font
                            .field
                            .key_limited(a, shift, ctrl, self.locks, app_font::PATH_MAX)
                        {
                            Ok(()) if revision != font.field.revision => font.changed(),
                            Ok(()) => {}
                            Err(_) => self.error = Some("Could not edit the font path."),
                        }
                    }
                }
                _ => return Ok(()),
            },
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) => {
                let target = paint::point(a).and_then(|(x, y)| {
                    CONTROLS
                        .into_iter()
                        .find(|&item| paint::contains(self.rect(item), x, y))
                });
                if b >> 32 == 1 {
                    self.pressed = target;
                    if let Some(control) = target {
                        self.focus = control;
                    }
                } else if let Some(control) = self.pressed.take()
                    && target == Some(control)
                {
                    self.activate(control);
                }
            }
            _ => return Ok(()),
        }
        self.dirty = true;
        Ok(())
    }
}

pub(super) struct Dialog {
    client: Client<State>,
    transfer: Option<textbox::Transfer>,
    pending: Option<clipboard_client::Job>,
    keepalive: u64,
    alert: Option<ui_dialogs::modal::Alert>,
}

impl Dialog {
    pub(super) fn open(parent: &Client<Window>, home: Option<&[u8]>) -> Result<Self> {
        let (font, error) = match app_font::Draft::load(FILE, home, FONT_KEYS) {
            Ok(draft) => (Some(draft), None),
            Err(-22 | -74) => (
                None,
                Some("Check the font preferences in terminal.jsonc. Font paths must be absolute."),
            ),
            Err(_) => (
                None,
                Some("Could not read the font preferences in terminal.jsonc."),
            ),
        };
        let directory = inherit(home)?;
        let client = Client::connect_owned(
            parent,
            State {
                size: EXTENT,
                original: None,
                checked: false,
                directory,
                prior_directory: directory,
                focus: Control::Breaks,
                pressed: None,
                apply: None,
                font,
                clipboard: textbox::Input::default(),
                restore_font: false,
                modifiers: 0,
                locks: parent.state.borrow().locks,
                close_on_save: false,
                saving: false,
                closed: false,
                dirty: true,
                status: "Loading settings…",
                error,
            },
            CONNECTION_SERIAL | OWNED_CLOSE_CHROME,
        )?;
        client.open_configured(b"Terminal Settings", &[], EXTENT)?;
        let mut dialog = Self {
            client,
            transfer: None,
            pending: None,
            keepalive: 0,
            alert: None,
        };
        dialog.start(parent, clipboard_client::Action::GetBreaks);
        Ok(dialog)
    }

    fn start(&mut self, parent: &Client<Window>, action: clipboard_client::Action) {
        let result = parent.updates.as_ref().ok_or(-5).and_then(|endpoint| {
            clipboard_client::Job::start(endpoint.0, parent.event_sender(), action)
        });
        match result {
            Ok(job) => self.pending = Some(job),
            Err(_) => {
                let mut state = self.client.state.borrow_mut();
                state.saving = false;
                state.error = Some("Could not start the settings request.");
                state.dirty = true;
            }
        }
    }

    pub(super) fn step(
        &mut self,
        parent: &Client<Window>,
        font: &mut Font,
        now: u64,
        home: Option<&[u8]>,
    ) -> Result<bool> {
        // Thin queues are independent. Bound the dialog work before returning
        // to the console's normal output drain and parent window dispatch.
        for _ in 0..8 {
            if !self.client.poll_event()? {
                break;
            }
        }
        textbox::step(&self.client, &mut self.transfer);
        if now >= self.keepalive {
            self.client.keepalive(now)?;
            self.keepalive = now.saturating_add(IDLE_DEADLINE / 3);
        }
        if let Some(alert) = &mut self.alert {
            if !alert.step(font, now)? {
                self.alert = None;
                self.client.state.borrow_mut().dirty = true;
            }
            return Ok(!self.client.state.borrow().closed);
        }
        let apply = {
            let mut state = self.client.state.borrow_mut();
            if state.closed {
                return Ok(false);
            }
            if self.pending.as_ref().is_some_and(|job| job.ready()) {
                use clipboard_client::Response;
                state.status = match self.pending.take().unwrap().finish() {
                    Ok(Response::Breaks(value)) => {
                        state.original = Some(value);
                        state.checked = value;
                        "Applies to all Terminals in this session."
                    }
                    Ok(Response::Committed) => {
                        state.original = Some(state.checked);
                        state.closed = state.close_on_save;
                        "Saved. Reopen Terminal to use the selected font."
                    }
                    result => {
                        state.error = Some(match result {
                            Err(clipboard_client::UNCERTAIN) => {
                                "Save could have succeeded. Reopen to check."
                            }
                            Err(-95) => "Clipboard settings version is unsupported.",
                            Err(-13) => "Settings unavailable during a trusted handoff.",
                            _ => "Could not load or save the paste preference.",
                        });
                        ""
                    }
                };
                state.saving = false;
                state.dirty = true;
            }
            if core::mem::take(&mut state.restore_font)
                && let Some(font) = &mut state.font
            {
                match font.restore(FILE, home, FONT_KEYS) {
                    Ok(()) => state.focus = Control::Font,
                    Err(_) => state.error = Some("Could not load the inherited font."),
                }
                state.dirty = true;
            }
            if let Some(close) = state.apply.take() {
                let mut failed = false;
                if state.font.as_ref().is_some_and(|font| font.edited) {
                    let saved = home.ok_or(-13i64).and_then(|home| {
                        let font = state.font.as_mut().ok_or(-5)?;
                        let value = font.value(SIZE)?;
                        gultall_settings::save_override(
                            FILE,
                            gultall_settings::Personal {
                                home,
                                keys: FONT_KEYS,
                            },
                            "font",
                            value.as_deref(),
                        )?;
                        font.edited = false;
                        Ok(())
                    });
                    if let Err(error) = saved {
                        state.error = Some(match error {
                            -22 | -74 | -2 => {
                                "Check the absolute path to a monospace TrueType font."
                            }
                            _ => "Could not save the font setting.",
                        });
                        state.dirty = true;
                    } else {
                        state.status = "Font saved. Reopen Terminal to use it.";
                    }
                    failed = saved.is_err();
                    state.dirty = true;
                }
                if !failed && state.directory != state.prior_directory {
                    let saved = home.ok_or(-13).and_then(|home| {
                        gultall_settings::save_override(
                            FILE,
                            gultall_settings::Personal {
                                home,
                                keys: FONT_KEYS,
                            },
                            CWD,
                            Some(if state.directory { b"true" } else { b"false" }),
                        )
                    });
                    if saved.is_err() {
                        failed = true;
                        state.error = Some("Could not save the working directory preference.");
                    } else {
                        state.prior_directory = state.directory;
                        state.status = "New tab preference saved.";
                    }
                    state.dirty = true;
                }
                if failed {
                    None
                } else if state.original.is_some_and(|saved| saved != state.checked) {
                    state.saving = true;
                    state.close_on_save = close;
                    state.status = "Saving paste preference…";
                    Some(state.checked)
                } else {
                    state.closed = close;
                    None
                }
            } else {
                None
            }
        };
        if let Some(checked) = apply {
            self.start(parent, clipboard_client::Action::SetBreaks(checked));
        }
        let mut state = self.client.state.borrow_mut();
        if state.closed {
            return Ok(false);
        }
        if core::mem::take(&mut state.dirty) {
            let size = state.size;
            let count = size.0 * size.1;
            let frame = Mapping::new(count * size_of::<u32>())?;
            // SAFETY: frame owns an aligned, writable allocation for count pixels.
            let pixels =
                unsafe { core::slice::from_raw_parts_mut(frame.ptr.as_ptr().cast::<u32>(), count) };
            pixels.fill(0x001e242e);
            let mut paint = Paint { pixels, size, font };
            let directory = state.rect(Control::Directory);
            crate::checkbox::draw(directory.x, directory.y + 4, state.directory, |r, color| {
                paint.fill(r, color)
            });
            paint.text(
                paint::rect(
                    directory.x + 20,
                    directory.y,
                    directory.width.saturating_sub(20),
                    directory.height,
                ),
                "New tabs inherit the current tab’s working directory",
                paint::INK,
            )?;
            let checkbox = state.rect(Control::Breaks);
            crate::checkbox::draw(checkbox.x, checkbox.y + 4, state.checked, |r, color| {
                paint.fill(r, color);
            });
            let label = paint::rect(
                checkbox.x + 20,
                checkbox.y,
                checkbox.width.saturating_sub(20),
                checkbox.height,
            );
            paint.text(label, "Allow command-like pastes", paint::INK)?;
            paint.text(
                paint::rect(16, 144, size.0.saturating_sub(32), 23),
                state.status,
                paint::MUTED,
            )?;
            let width = size.0.saturating_sub(32);
            paint.text(
                paint::rect(16, 66, width, 24),
                "Default monospace font",
                paint::INK,
            )?;
            if let Some(font) = &state.font {
                let bounds = state.rect(Control::Font);
                text_field::draw(
                    &mut paint,
                    &font.field,
                    bounds,
                    state.focus == Control::Font,
                )?;
                paint.text(paint::rect(16, 119, width, 22), font.source(), paint::MUTED)?;
            }
            for (control, label) in [
                (Control::Inherit, "Use inherited"),
                (Control::Ok, "OK"),
                (Control::Apply, "Apply"),
                (Control::Cancel, "Cancel"),
            ] {
                paint.action(
                    state.rect(control),
                    label,
                    control == Control::Ok,
                    state.focus == control,
                    !state.saving && (control != Control::Inherit || state.font.is_some()),
                )?;
            }
            if matches!(
                state.focus,
                Control::Breaks | Control::Directory | Control::Font
            ) {
                let focus = state.rect(state.focus);
                paint.fill(
                    paint::rect(
                        focus.x + 3,
                        focus.y + focus.height - 3,
                        focus.width.saturating_sub(6),
                        1,
                    ),
                    0x009bc8ff,
                );
            }
            state.clipboard.draw(pixels, size, font)?;
            drop(state);
            match self.client.publish_image(size.0, size.1, |i| pixels[i]) {
                Ok(()) => {
                    let error = self.client.state.borrow_mut().error.take();
                    if let Some(detail) = error {
                        self.alert = Some(ui_dialogs::modal::Alert::open(
                            &self.client,
                            font,
                            "Terminal Settings",
                            detail,
                        )?);
                    }
                }
                // Close may arrive while the parent is repainting after an alert.
                Err(_) if self.client.state.borrow().closed => return Ok(false),
                Err(desktop_client::UploadError::Rejected(STALE_CONFIGURE)) => {
                    self.client.state.borrow_mut().dirty = true;
                }
                Err(error) => return Err(error.errno()),
            }
        }
        Ok(true)
    }
}
