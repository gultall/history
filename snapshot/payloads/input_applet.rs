//! The Keyboard and Mouse applets share draft editing and commit semantics.
//! The test controls use the draft; ordinary desktop input uses saved values.
use crate::desktop::*;
use crate::desktop_client::{Client, Watchdog, WindowEvents};
use crate::dialog_paint::{self as paint, Paint, contains, point, rect};
use crate::{path_field::Field, textbox, ui_font};
use core::fmt::Write;
use gultall_settings::{
    Personal,
    input_preferences::{BOOLEAN, FILE, Inspection, KEYS, MILLIS, Preferences, RANGES},
};
use gultall_syscall as p;
use gultall_text::Font;

const EXTENT: (usize, usize) = (562, 326);
const LABELS: [&str; 8] = [
    "Repeat keys",
    "Initial delay",
    "Repeat interval",
    "Primary button",
    "Pointer speed",
    "Pointer acceleration",
    "Double-click interval",
    "Natural touchpad scrolling",
];
const STEPS: [u64; 8] = [1, 25, 5, 1, 5, 1, 25, 1];

#[derive(Default)]
struct StatusLine {
    data: [u8; 24],
    len: usize,
}

impl StatusLine {
    fn new() -> Self {
        Self::default()
    }
    fn bytes(&self) -> &[u8] {
        &self.data[..self.len]
    }
}

impl Write for StatusLine {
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

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
enum Control {
    Value(usize, bool),
    Inherit(usize),
    Test,
    Ok,
    Cancel,
    Apply,
}

struct Dialog {
    keyboard: bool,
    size: (usize, usize),
    options: Preferences,
    inherited: Preferences,
    overrides: [bool; 8],
    edited: [bool; 8],
    saved_primary_right: bool,
    focus: Control,
    pressed: Option<Control>,
    action: Option<bool>,
    typed: Field,
    clipboard: textbox::Input,
    repeat: Option<(u64, u64)>,
    modifiers: u8,
    locks: u64,
    last_click: Option<u64>,
    double_clicked: bool,
    notice: &'static str,
    error: Option<&'static str>,
    dirty: bool,
    closed: bool,
}

impl Dialog {
    fn rows(&self) -> core::ops::Range<usize> {
        if self.keyboard { 0..3 } else { 3..8 }
    }

    fn sibling_rows(&self) -> core::ops::Range<usize> {
        if self.keyboard { 3..8 } else { 0..3 }
    }

    fn from_state(
        keyboard: bool,
        inherited: Preferences,
        inherited_invalid: [bool; 8],
        loaded: core::result::Result<Inspection, i64>,
    ) -> Self {
        let own = if keyboard { 0..3 } else { 3..8 };
        let sibling = if keyboard { 3..8 } else { 0..3 };
        let (options, overrides, edited, error) = match loaded {
            Ok(state) => {
                let mut options = state.options;
                let mut overrides = state.overrides;
                let mut edited = [false; 8];
                for i in own.clone() {
                    if state.invalid[i] {
                        if inherited_invalid[i] {
                            options.0[i] = Preferences::DEFAULT.0[i];
                            overrides[i] = true;
                        } else {
                            options.0[i] = inherited.0[i];
                            overrides[i] = false;
                        }
                        edited[i] = true;
                    }
                }
                let error = match (state.has_invalid_in(own), state.has_invalid_in(sibling)) {
                    (true, true) if keyboard => Some(
                        "Keyboard and Mouse settings prevent live updates. Apply here to repair Keyboard, then open Mouse Properties to repair Mouse.",
                    ),
                    (true, true) => Some(
                        "Mouse and Keyboard settings prevent live updates. Apply here to repair Mouse, then open Keyboard Properties to repair Keyboard.",
                    ),
                    (true, false) => Some(
                        "Invalid input settings prevent live updates. Apply to repair this applet's settings.",
                    ),
                    (false, true) if keyboard => Some(
                        "Invalid Mouse settings prevent live updates. Open Mouse Properties and choose Apply to repair them.",
                    ),
                    (false, true) => Some(
                        "Invalid Keyboard settings prevent live updates. Open Keyboard Properties and choose Apply to repair them.",
                    ),
                    (false, false) => None,
                };
                (options, overrides, edited, error)
            }
            Err(_) => (
                inherited,
                [false; 8],
                [false; 8],
                Some("Could not read the input preferences."),
            ),
        };
        Self {
            keyboard,
            size: EXTENT,
            options,
            inherited,
            overrides,
            edited,
            saved_primary_right: options.0[3] != 0,
            focus: Control::Value(if keyboard { 0 } else { 3 }, true),
            pressed: None,
            action: None,
            typed: Field::empty(),
            clipboard: textbox::Input::default(),
            repeat: None,
            modifiers: 0,
            locks: 0,
            last_click: None,
            double_clicked: false,
            error,
            notice: "",
            dirty: true,
            closed: false,
        }
    }

    fn row(&self, index: usize) -> usize {
        18 + (index - self.rows().start) * 33
    }

    fn bounds(&self, control: Control) -> PixelRect {
        let (w, _) = self.size;
        match control {
            Control::Value(i, plus) => {
                let (offset, width) = match (BOOLEAN[i], plus) {
                    (true, false) => (266, 80),
                    (true, true) => (178, 78),
                    (false, false) => (246, 24),
                    (false, true) => (124, 24),
                };
                rect(w.saturating_sub(offset), self.row(i), width, 27)
            }
            Control::Inherit(i) => rect(w.saturating_sub(92), self.row(i), 76, 27),
            Control::Test => rect(16, 204, w.saturating_sub(32), 32),
            Control::Ok => paint::settings_buttons(self.size)[0],
            Control::Cancel => paint::settings_buttons(self.size)[1],
            Control::Apply => paint::settings_buttons(self.size)[2],
        }
    }

    fn controls(&self) -> impl Iterator<Item = Control> + Clone + use<> {
        self.rows()
            .flat_map(|i| {
                [
                    Control::Value(i, false),
                    Control::Value(i, true),
                    Control::Inherit(i),
                ]
            })
            .chain([Control::Test, Control::Ok, Control::Cancel, Control::Apply])
    }

    fn focus(&mut self, control: Control) {
        if self.focus != control {
            self.repeat = None;
            self.last_click = None;
        }
        self.focus = control;
        self.dirty = true;
    }

    fn adjust(&mut self, index: usize, plus: bool) {
        let old = self.options.0[index];
        let new = if BOOLEAN[index] {
            u64::from(plus)
        } else if plus {
            (old + STEPS[index]).min(*RANGES[index].end())
        } else {
            old.saturating_sub(STEPS[index]).max(*RANGES[index].start())
        };
        self.options.0[index] = new;
        self.overrides[index] = true;
        self.edited[index] = true;
        self.last_click = None;
        self.double_clicked = false;
    }

    fn activate(&mut self, control: Control) {
        match control {
            Control::Value(i, plus) => self.adjust(i, plus),
            Control::Inherit(i) => {
                self.options.0[i] = self.inherited.0[i];
                self.overrides[i] = false;
                self.edited[i] = true;
                self.last_click = None;
                self.double_clicked = false;
            }
            Control::Test if !self.keyboard => {
                let now = p::monotonic_time();
                self.double_clicked = self
                    .last_click
                    .take()
                    .is_some_and(|last| now.saturating_sub(last) <= self.options.double_click_ns());
                if !self.double_clicked {
                    self.last_click = Some(now);
                }
            }
            Control::Test => {}
            Control::Ok | Control::Apply => self.action = Some(control == Control::Ok),
            Control::Cancel => self.closed = true,
        }
        self.dirty = true;
    }

    fn type_key(&mut self, code: u64) -> bool {
        let shift = self.modifiers & 3 != 0;
        let ctrl = self.modifiers & 12 != 0;
        if self
            .typed
            .key_limited(code, shift, ctrl, self.locks, TEST_LIMIT)
            .is_err()
        {
            self.error = Some("Could not edit the sample.");
            self.dirty = true;
            return false;
        }
        self.dirty = true;
        !ctrl
            && (matches!(code, 14 | 105 | 106 | 111)
                || printable_with_locks(code, shift, self.locks).is_some())
    }

    fn finish_save(&mut self, close: bool, verified: core::result::Result<Inspection, i64>) {
        match verified {
            Ok(state) if !state.has_invalid() => {
                self.options = state.options;
                self.overrides = state.overrides;
                self.saved_primary_right = state.options.0[3] != 0;
                self.closed = close;
                self.notice = "Saved. Changes apply to this desktop session.";
            }
            Ok(state) if state.has_invalid_in(self.sibling_rows()) => {
                self.error = Some(if state.has_invalid_in(self.rows()) {
                    "Preferences saved. Changes are inactive because Keyboard and Mouse settings are invalid. Repair them in both applets."
                } else if self.keyboard {
                    "Keyboard preferences saved. Changes are inactive because Mouse settings are invalid. Open Mouse Properties and choose Apply to repair them."
                } else {
                    "Mouse preferences saved. Changes are inactive because Keyboard settings are invalid. Open Keyboard Properties and choose Apply to repair them."
                });
            }
            Ok(_) => {
                self.error = Some(
                    "Preferences saved. Changes are inactive because input settings are invalid. Check the settings in this applet.",
                );
            }
            Err(_) => {
                self.error = Some(
                    "Preferences saved. Could not read the effective input settings to verify activation.",
                );
            }
        }
        self.dirty = true;
    }

    fn save(&mut self, home: Option<&[u8]>, close: bool) {
        self.notice = "";
        let Some(home) = home else {
            self.error = Some("Could not save. Permission denied.");
            self.dirty = true;
            return;
        };
        if self.edited.contains(&true) {
            let result = gultall_settings::update_overrides(
                FILE,
                Personal { home, keys: &KEYS },
                |_, edit| {
                    for i in self.rows().filter(|&i| self.edited[i]) {
                        let mut number = StatusLine::new();
                        let value = if BOOLEAN[i] {
                            if self.options.0[i] == 0 {
                                b"false".as_slice()
                            } else {
                                b"true".as_slice()
                            }
                        } else {
                            write!(number, "{}", self.options.0[i]).map_err(|_| -75)?;
                            number.bytes()
                        };
                        edit(KEYS[i], self.overrides[i].then_some(value))?;
                    }
                    Ok(())
                },
            );
            if let Err(error) = result {
                self.error = Some(match error {
                    -13 | -1 => "Could not save. Permission denied.",
                    -28 => "Could not save. No space left.",
                    -30 => "Could not save. Read-only filesystem.",
                    _ => "Could not save the input preferences.",
                });
                self.dirty = true;
                return;
            }
            self.edited.fill(false);
        }
        self.finish_save(close, Preferences::inspect(Some(home)));
    }
}

const TEST_LIMIT: usize = 4096;

impl textbox::Host for Dialog {
    fn clipboard_input(&mut self) -> &mut textbox::Input {
        &mut self.clipboard
    }
    fn text_selection(&self) -> Option<(&[u8], usize)> {
        (self.keyboard && self.focus == Control::Test)
            .then(|| (&self.typed.bytes[self.typed.selection()], TEST_LIMIT))
    }
    fn text_replace(&mut self, text: &[u8]) -> Result<()> {
        self.typed.apply_clipboard(text, TEST_LIMIT)
    }
    fn text_select_all(&mut self) {
        self.typed.select_all();
    }
    fn text_finished(&mut self, result: Result<()>) {
        if result.is_err() {
            self.error = Some("Could not complete the clipboard action.");
        }
        self.dirty = true;
    }
}

impl WindowEvents for Dialog {
    fn closed(&self) -> bool {
        self.closed
    }

    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        if self.keyboard {
            if op == textbox::COMPLETED
                || textbox::Host::text_event(self, op, a, b, self.focus == Control::Test)
            {
                self.dirty = true;
                return Ok(());
            }
            let bounds = self.bounds(Control::Test);
            if self
                .typed
                .pointer_event(bounds, 7, self.modifiers & 3 != 0, (op, a, b))
            {
                self.focus(Control::Test);
                self.pressed = None;
                self.repeat = None;
                if textbox::Input::context_press(op, b) {
                    textbox::Host::open_text_menu(self, a, self.size);
                }
                return Ok(());
            }
        }
        match op {
            WINDOW_CONFIGURE
                if a > 0 && b > 0 && a.checked_mul(b).is_some_and(|n| n <= 4 * 1024 * 1024) =>
            {
                self.size = (a as usize, b as usize);
                self.pressed = None;
                self.dirty = true;
            }
            WINDOW_CLOSE => self.closed = true,
            WINDOW_RESET => {
                self.modifiers = 0;
                self.repeat = None;
                self.pressed = None;
                self.last_click = None;
                if a == 1 {
                    self.locks = b & 3;
                }
            }
            WINDOW_LOCK_STATE if b == 0 => self.locks = a & 3,
            WINDOW_KEY if b <= 1 => match (a, b) {
                (42 | 54 | 29 | 97 | 56 | 100, _) => {
                    let bit = 1
                        << match a {
                            42 => 0,
                            54 => 1,
                            29 => 2,
                            97 => 3,
                            56 => 4,
                            _ => 5,
                        };
                    self.modifiers = (self.modifiers & !bit) | if b == 1 { bit } else { 0 };
                    if self.modifiers & !3 != 0 {
                        self.repeat = None;
                    }
                }
                (1, 1) => self.closed = true,
                (15, 1) => {
                    let mut controls = self.controls().cycle();
                    let next = if self.modifiers & 3 == 0 {
                        controls.find(|&control| control == self.focus);
                        controls.next()
                    } else {
                        controls
                            .take(self.controls().count() + 1)
                            .zip(self.controls().cycle().skip(1))
                            .find(|&(_, next)| next == self.focus)
                            .map(|(previous, _)| previous)
                    };
                    if let Some(next) = next {
                        self.focus(next);
                    }
                }
                (28, 1) => self.activate(self.focus),
                (_, 0) if self.repeat.is_some_and(|(key, _)| a == key) => self.repeat = None,
                (_, 1)
                    if self.focus == Control::Test && self.keyboard && self.modifiers & 48 == 0 =>
                {
                    self.repeat = None;
                    if self.type_key(a) && self.options.0[0] != 0 {
                        self.repeat = Some((
                            a,
                            p::monotonic_time().saturating_add(self.options.0[1] * MILLIS),
                        ));
                    }
                }
                (105 | 106, 1) if let Control::Value(i, _) = self.focus => {
                    self.adjust(i, a == 106);
                    self.dirty = true;
                }
                _ => {}
            },
            WINDOW_BUTTON => {
                let button = b as u32;
                let target = point(a).and_then(|(x, y)| {
                    self.controls()
                        .find(|&control| contains(self.bounds(control), x, y))
                });
                let preview = u32::from(p::BTN_LEFT)
                    + u32::from(self.saved_primary_right != (self.options.0[3] != 0));
                if button
                    == if target == Some(Control::Test) && !self.keyboard {
                        preview
                    } else {
                        u32::from(p::BTN_LEFT)
                    }
                {
                    if b >> 32 == 1 {
                        self.pressed = target;
                        if let Some(target) = target {
                            self.focus(target);
                        }
                    } else if let Some(control) = target
                        && self.pressed.take() == Some(control)
                    {
                        self.activate(control);
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn draw(client: &Client<Dialog>, font: &mut Font) -> Result<()> {
    let state = client.state.borrow();
    let (w, h) = state.size;
    let frame = Mapping::new(w * h * 4)?;
    // SAFETY: the frame owns aligned storage for all pixels.
    let pixels = unsafe { core::slice::from_raw_parts_mut(frame.ptr.as_ptr().cast(), w * h) };
    pixels.fill(paint::FACE);
    let mut painter = Paint {
        pixels,
        size: state.size,
        font,
    };
    for i in state.rows() {
        let y = state.row(i);
        painter.text(rect(16, y, 200, 27), LABELS[i], paint::INK)?;
        painter.chars_at(
            rect(222, y, 68, 27),
            if state.overrides[i] {
                "Personal".chars()
            } else {
                "Inherited".chars()
            },
            paint::MUTED,
            13,
        )?;
        if !BOOLEAN[i] {
            let value = state.options.0[i];
            let mut text = StatusLine::new();
            if i == 4 {
                write!(text, "{value}%")
            } else {
                write!(text, "{value} ms")
            }
            .map_err(|_| -75)?;
            painter.path(
                rect(w.saturating_sub(216), y, 62, 27),
                text.bytes(),
                paint::INK,
            )?;
        }
    }
    for control in state.controls() {
        let bounds = state.bounds(control);
        let label = match control {
            Control::Value(3, false) => "Left",
            Control::Value(3, true) => "Right",
            Control::Value(i, false) if BOOLEAN[i] => "Off",
            Control::Value(i, true) if BOOLEAN[i] => "On",
            Control::Value(_, false) => "−",
            Control::Value(_, true) => "+",
            Control::Inherit(_) => "Inherit",
            Control::Test if state.keyboard => {
                crate::text_field::draw(
                    &mut painter,
                    &state.typed,
                    bounds,
                    state.focus == control,
                )?;
                if state.typed.bytes.is_empty() && state.focus != control {
                    painter.text(
                        rect(
                            bounds.x + 7,
                            bounds.y,
                            bounds.width.saturating_sub(14),
                            bounds.height,
                        ),
                        "Type here to test repeat",
                        paint::MUTED,
                    )?;
                }
                continue;
            }
            Control::Test if state.double_clicked => "Double-click recognized",
            Control::Test => "Double-click here to test the selected interval",
            Control::Ok => "OK",
            Control::Cancel => "Cancel",
            Control::Apply => "Apply",
        };
        if control != Control::Test {
            let primary = match control {
                Control::Value(i, on) if BOOLEAN[i] => on == (state.options.0[i] != 0),
                Control::Ok => true,
                _ => false,
            };
            crate::ui_font::Button {
                primary,
                focused: state.focus == control,
                pressed: state.pressed == Some(control),
                disabled: false,
            }
            .draw(painter.pixels, painter.size, painter.font, bounds, label)?;
            continue;
        }
        painter.panel(
            bounds,
            if state.focus == control {
                paint::BLUE
            } else {
                paint::INSET
            },
        );
        let folder = control == Control::Test && !state.keyboard;
        if folder {
            let color = if state.double_clicked {
                0xffd882
            } else {
                0xbc8b43
            };
            painter.fill(rect(bounds.x + 8, bounds.y + 8, 10, 5), color);
            painter.fill(rect(bounds.x + 8, bounds.y + 12, 22, 11), color);
        }
        let padding = if folder { 38 } else { 7 };
        painter.chars_at(
            rect(
                bounds.x + padding,
                bounds.y,
                bounds.width.saturating_sub(padding + 4),
                bounds.height,
            ),
            label.chars(),
            paint::INK,
            13,
        )?;
    }
    painter.chars_at(
        rect(16, 247, w.saturating_sub(32), 21),
        state.notice.chars(),
        paint::MUTED,
        13,
    )?;
    state
        .clipboard
        .draw(painter.pixels, painter.size, painter.font)?;
    drop(state);
    client.present(w, h, |i| pixels[i])
}

pub(super) fn run(startup: &p::Startup, keyboard: bool) -> Result<()> {
    let directory = application_directory(startup)?;
    let mut environment = p::Environment::new();
    // SAFETY: native entry retains the startup record until this worker exits.
    unsafe { environment.from_startup(startup) }?;
    let home = environment.get(b"HOME")?.filter(|home| !home.is_empty());
    let inherited_state = Preferences::inspect(None);
    let (inherited, inherited_invalid) = match inherited_state {
        Ok(state) => (state.options, state.invalid),
        Err(_) => (Preferences::DEFAULT, [false; 8]),
    };
    let loaded = Preferences::inspect(home);
    let mut font = ui_font::open(home, 2 * 1024 * 1024, 256 * 1024)?;
    let watchdog = Watchdog::start()?;
    let client = Client::connect_fitted(
        directory.0,
        Dialog::from_state(keyboard, inherited, inherited_invalid, loaded),
    )?;
    let (title, icon): (&[u8], &[u8]) = if keyboard {
        (
            b"Keyboard Properties",
            include_bytes!("../config/icons/keyboard.png"),
        )
    } else {
        (
            b"Mouse Properties",
            include_bytes!("../config/icons/mouse.png"),
        )
    };
    client.open_configured(title, icon, EXTENT)?;
    // Publish the parent before an initial load failure can open an owned dialog.
    loop {
        match draw(&client, &mut font) {
            Err(STALE_CONFIGURE) => continue,
            result => {
                result?;
                break;
            }
        }
    }
    let mut keepalive = 0;
    let mut clipboard = None;
    loop {
        watchdog.check()?;
        textbox::step(&client, &mut clipboard);
        let now = p::monotonic_time();
        if now >= keepalive {
            client.keepalive(now)?;
            keepalive = now.saturating_add(IDLE_DEADLINE / 3);
        }
        let (dirty, repeating) = {
            let mut state = client.state.borrow_mut();
            if let Some(close) = state.action.take() {
                state.save(home, close);
            }
            if state.closed {
                return Ok(());
            }
            if let Some(detail) = state.error.take() {
                state.repeat = None;
                let title = if state.keyboard {
                    "Keyboard Properties"
                } else {
                    "Mouse Properties"
                };
                drop(state);
                crate::ui_dialogs::error_message(&client, &mut font, title, detail)?;
                continue;
            }
            if let Some((key, deadline)) = state.repeat
                && now >= deadline
            {
                state.type_key(key);
                state.repeat = Some((key, now.saturating_add(state.options.0[2] * MILLIS)));
            }
            (core::mem::take(&mut state.dirty), state.repeat.is_some())
        };
        if dirty {
            match draw(&client, &mut font) {
                Err(STALE_CONFIGURE) => client.state.borrow_mut().dirty = true,
                result => result?,
            }
        }
        if repeating {
            if !client.poll_event()? {
                sleep(5 * MILLIS)?;
            }
        } else if !dirty {
            client.wait_event()?;
        }
    }
}

macro_rules! applet {
    ($keyboard:expr) => {
        #[cfg(not(test))]
        use crate::desktop::*;
        #[cfg(not(test))]
        use gultall_syscall as p;

        #[cfg(not(test))]
        entry!(worker_entry, worker);
        #[cfg(not(test))]
        extern "C" fn worker(startup: u64) -> ! {
            // SAFETY: payload_main retains the validated startup record through join.
            let result = input_applet::run(unsafe { &*(startup as *const p::Startup) }, $keyboard);
            if let Err(error) = result
                && error != -125
            {
                log(b"Input settings: window service failed\n");
            }
            // SAFETY: the worker released its owned resources.
            unsafe { p::thread_exit(u64::from(result.is_err())) }
        }

        #[cfg(not(test))]
        #[unsafe(no_mangle)]
        extern "C" fn payload_main(startup: &p::Startup) -> i32 {
            match thread_with_stack(worker_entry, startup as *const _ as u64, 128 * 1024) {
                // SAFETY: startup and the completion handle remain live through join.
                Ok(thread) => unsafe { p::thread_join(thread.0) as i32 },
                Err(_) => 1,
            }
        }

        #[cfg(not(test))]
        #[panic_handler]
        fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
            panic_log("Input settings", info)
        }
    };
}
pub(crate) use applet;

#[cfg(test)]
mod tests {
    use super::*;

    fn dialog(keyboard: bool) -> Dialog {
        Dialog {
            keyboard,
            size: EXTENT,
            options: Preferences::DEFAULT,
            inherited: Preferences::DEFAULT,
            overrides: [false; 8],
            edited: [false; 8],
            saved_primary_right: false,
            focus: Control::Value(if keyboard { 0 } else { 3 }, true),
            pressed: None,
            action: None,
            typed: Field::empty(),
            clipboard: textbox::Input::default(),
            repeat: None,
            modifiers: 0,
            locks: 0,
            last_click: None,
            double_clicked: false,
            notice: "",
            error: None,
            dirty: false,
            closed: false,
        }
    }

    fn overlaps(a: PixelRect, b: PixelRect) -> bool {
        a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
    }

    #[test]
    fn keyboard_sample_accepts_undo_and_selection() {
        let mut state = dialog(true);
        state.focus(Control::Test);
        state.options.0[0] = 0;
        for key in [30, 48, 29, 44, 30] {
            state.event(WINDOW_KEY, key, 1).unwrap();
        }
        assert_eq!(&*state.typed.bytes, b"a");
        assert_eq!(state.typed.selection(), 0..1);
        assert!(state.repeat.is_none());
    }

    #[test]
    fn all_controls_have_disjoint_bounds_and_exact_hit_targets() {
        for keyboard in [true, false] {
            let dlg = dialog(keyboard);
            let controls: std::vec::Vec<Control> = dlg.controls().collect();
            for (i, &a) in controls.iter().enumerate() {
                let ra = dlg.bounds(a);
                assert!(ra.width > 0 && ra.height > 0);
                assert!(ra.x + ra.width <= EXTENT.0);
                assert!(ra.y + ra.height <= EXTENT.1);
                for &b in &controls[i + 1..] {
                    let rb = dlg.bounds(b);
                    assert!(
                        !overlaps(ra, rb),
                        "overlapping controls in keyboard={keyboard}: {a:?} ({},{},{}x{}) vs {b:?} ({},{},{}x{})",
                        ra.x,
                        ra.y,
                        ra.width,
                        ra.height,
                        rb.x,
                        rb.y,
                        rb.width,
                        rb.height,
                    );
                }
                // Verify every painted corner and left-edge interior pixel hits this control.
                for (x, y) in [
                    (ra.x, ra.y),
                    (ra.x + 4.min(ra.width - 1), ra.y + ra.height / 2),
                    (ra.x + ra.width - 1, ra.y + ra.height - 1),
                ] {
                    let hit = dlg.controls().find(|&c| contains(dlg.bounds(c), x, y));
                    assert_eq!(hit, Some(a));
                }
            }
            // Clicking 4 pixels inside Inherit's visible left edge selects Inherit, not Value(_, true).
            for row in dlg.rows() {
                let inherit = dlg.bounds(Control::Inherit(row));
                let hit = dlg
                    .controls()
                    .find(|&c| contains(dlg.bounds(c), inherit.x + 4, inherit.y + 4));
                assert_eq!(hit, Some(Control::Inherit(row)));
            }
        }
    }

    #[test]
    fn invalid_sibling_setting_prevents_claiming_live_application_in_both_directions() {
        // Keyboard editing while Mouse speed_percent is invalid.
        let mut options = Preferences::DEFAULT;
        options.0[0] = 0;
        let mut overrides = [false; 8];
        overrides[0] = true;
        overrides[4] = true;
        let mut invalid = [false; 8];
        invalid[4] = true;
        let state = Inspection {
            options,
            overrides,
            invalid,
        };
        let mut kb = Dialog::from_state(true, Preferences::DEFAULT, [false; 8], Ok(state));
        assert!(kb.error.take().unwrap().contains("Invalid Mouse settings"));
        assert_eq!(kb.notice, "");
        assert_eq!(kb.options.0[0], 0);
        kb.finish_save(true, Ok(state));
        assert!(!kb.closed);
        let detail = kb.error.take().unwrap();
        assert!(detail.starts_with("Keyboard preferences saved."));
        assert!(detail.contains("Mouse settings are invalid"));
        assert_eq!(kb.options.0[0], 0);
        assert_eq!(kb.notice, "");

        // Mouse opens the same state, stages repair of speed_percent, and succeeds once fixed.
        let mut mouse = Dialog::from_state(false, Preferences::DEFAULT, [false; 8], Ok(state));
        assert!(mouse.error.take().unwrap().contains("Apply to repair"));
        assert_eq!(mouse.notice, "");
        assert!(mouse.edited[4]);
        assert!(!mouse.overrides[4]);
        let clean = Inspection {
            options,
            overrides: [true, false, false, false, false, false, false, false],
            invalid: [false; 8],
        };
        mouse.finish_save(true, Ok(clean));
        assert!(mouse.closed);
        assert_eq!(mouse.error, None);
        assert_eq!(
            mouse.notice,
            "Saved. Changes apply to this desktop session."
        );

        // Reverse direction: Mouse editing while Keyboard repeat_delay_ms is invalid.
        let mut options = Preferences::DEFAULT;
        options.0[7] = 1;
        let mut overrides = [false; 8];
        overrides[1] = true;
        overrides[7] = true;
        let mut invalid = [false; 8];
        invalid[1] = true;
        let state = Inspection {
            options,
            overrides,
            invalid,
        };
        let mut mouse = Dialog::from_state(false, Preferences::DEFAULT, [false; 8], Ok(state));
        assert!(
            mouse
                .error
                .take()
                .unwrap()
                .contains("Invalid Keyboard settings")
        );
        assert_eq!(mouse.notice, "");
        assert_eq!(mouse.options.0[7], 1);
        mouse.finish_save(true, Ok(state));
        assert!(!mouse.closed);
        let detail = mouse.error.take().unwrap();
        assert!(detail.starts_with("Mouse preferences saved."));
        assert!(detail.contains("Keyboard settings are invalid"));
        assert_eq!(mouse.options.0[7], 1);
        assert_eq!(mouse.notice, "");

        // Keyboard opens the same state and stages repair of repeat_delay_ms.
        let mut kb = Dialog::from_state(true, Preferences::DEFAULT, [false; 8], Ok(state));
        assert!(kb.error.take().unwrap().contains("Apply to repair"));
        assert_eq!(kb.notice, "");
        assert!(kb.edited[1]);
        assert!(!kb.overrides[1]);
        let clean = Inspection {
            options,
            overrides: [false, false, false, false, false, false, false, true],
            invalid: [false; 8],
        };
        kb.finish_save(true, Ok(clean));
        assert!(kb.closed);
        assert_eq!(kb.error, None);
        assert_eq!(kb.notice, "Saved. Changes apply to this desktop session.");
    }

    #[test]
    fn invalid_inherited_setting_stages_personal_override_repair() {
        let mut inherited_invalid = [false; 8];
        inherited_invalid[4] = true;
        let state = Inspection {
            options: Preferences::DEFAULT,
            overrides: [false; 8],
            invalid: inherited_invalid,
        };
        let mouse = Dialog::from_state(false, Preferences::DEFAULT, inherited_invalid, Ok(state));
        assert!(mouse.edited[4]);
        assert!(mouse.overrides[4]);
        assert_eq!(mouse.options.0[4], Preferences::DEFAULT.0[4]);
    }
}
