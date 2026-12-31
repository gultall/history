#![cfg_attr(not(test), no_std)]
#![cfg_attr(test, allow(dead_code))]
//! Native Date and Time Settings window. Personal settings and authenticated
//! machine clock requests have separate Apply paths.
mod clipboard_client;
mod clipboard_wire;
#[path = "lib/clock_wire.rs"]
mod clock_wire;
mod date_time_zone;
mod desktop;
mod desktop_client;
#[path = "lib/local_clock.rs"]
mod local_clock;
#[allow(dead_code)]
mod path_field;
#[path = "lib/buffer.rs"]
#[allow(dead_code)]
mod storage;
#[path = "lib/ui/text_field.rs"]
mod text_field;
mod ui_dialogs;
use gultall_settings::timezone::ID_BYTES;
use storage as buffer;
use ui_dialogs::textbox;
#[path = "lib/ui_font.rs"]
#[allow(dead_code)]
mod ui_font;

use core::fmt::Write;
use desktop::*;
use desktop_client::{Client, Watchdog, WindowEvents};
use gultall_settings::timezone::{Id, Zone};
use gultall_syscall as p;
use local_clock::{Local, Options, Text};
use ui_dialogs::{
    Buttons, Choice, Icon, Message,
    dialog_paint::{self, BLUE, EDGE, FACE, INK, INSET, MUTED, Paint, contains, point, rect},
};

const SIZE: (usize, usize) = (528, 366);
const ICON: &[u8] = include_bytes!("../config/icons/date-time-settings.png");
const LIMITS: [(u32, u32); 6] = [(2007, 2099), (1, 12), (1, 31), (0, 23), (0, 59), (0, 59)];
const TABS: [Control; 3] = [Control::DateTab, Control::ClockTab, Control::ZoneTab];
const FOOTER: [Control; 3] = [Control::Ok, Control::Cancel, Control::Apply];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    DateTab,
    ClockTab,
    ZoneTab,
    ZoneSearch,
    ZoneRow(usize),
    Field(usize),
    Previous,
    Next,
    Day(u32),
    Date,
    Weekday,
    Time,
    Seconds,
    Hour12,
    Hour24,
    Inherit,
    Standard,
    Daylight,
    Password,
    Ok,
    Apply,
    Cancel,
}

impl Control {
    fn bounds(self) -> PixelRect {
        match self {
            Self::DateTab => rect(12, 9, 96, 27),
            Self::ZoneTab => rect(228, 9, 96, 27),
            Self::ZoneSearch => rect(66, 56, 432, 25),
            Self::ZoneRow(row) => rect(24, 86 + row * 20, 474, 20),
            Self::ClockTab => rect(110, 9, 116, 27),
            Self::Field(i) => rect(23 + i % 3 * 76 + i / 3 * 248, 252, 61, 26),
            Self::Previous => rect(22, 62, 28, 23),
            Self::Next => rect(211, 62, 28, 23),
            Self::Day(_) => rect(0, 0, 0, 0),
            Self::Date => rect(25, 52, 222, 26),
            Self::Weekday => rect(25, 78, 222, 26),
            Self::Time => rect(25, 104, 222, 26),
            Self::Seconds => rect(25, 130, 222, 26),
            Self::Hour12 => rect(25, 167, 222, 26),
            Self::Hour24 => rect(25, 196, 222, 26),
            Self::Inherit => rect(350, 185, 148, 27),
            Self::Standard => rect(38, 135, 200, 30),
            Self::Daylight => rect(258, 135, 200, 30),
            Self::Password => rect(71, 153, 386, 30),
            Self::Ok => dialog_paint::settings_buttons(SIZE)[0],
            Self::Cancel => dialog_paint::settings_buttons(SIZE)[1],
            Self::Apply => dialog_paint::settings_buttons(SIZE)[2],
        }
    }
}

fn erase(bytes: &mut [u8]) {
    for byte in bytes {
        // SAFETY: each byte belongs to this live private credential buffer.
        unsafe { core::ptr::write_volatile(byte, 0) };
    }
    core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
}

struct Secret {
    bytes: [u8; clock_wire::PASSWORD_BYTES],
    len: usize,
}

impl Secret {
    fn clear(&mut self) {
        erase(&mut self.bytes);
        self.len = 0;
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.clear();
    }
}

#[derive(Clone, Copy)]
enum Change {
    Clock(i64, Local),
    Zone(Id),
}

enum Prompt {
    None,
    Fold([(i64, Local); 2]),
    Authorize(Change),
    Waiting(Handle, u64, Change),
}

struct Window {
    size: (usize, usize),
    tab: Control,
    timezone: Option<Zone>,
    picker: date_time_zone::Picker,
    clipboard: textbox::Input,
    utc: Option<i64>,
    focus: Control,
    press: Option<Control>,
    clock: Option<Local>,
    fields: [u32; 6],
    field_digits: usize,
    manual: bool,
    options: Options,
    clock_personal: bool,
    clock_inherit: bool,
    clock_changed: bool,
    prompt: Prompt,
    trusted_prompt: bool,
    password: Secret,
    shift: u8,
    locks: u64,
    note: &'static str,
    error: Option<ErrorDialog>,
    pending: Option<Control>,
    close_on_save: bool,
    closed: bool,
    dirty: bool,
}

impl Window {
    fn new(clock: Option<Local>, options: Options) -> Self {
        Self {
            size: SIZE,
            tab: Control::DateTab,
            timezone: None,
            picker: date_time_zone::Picker::new(),
            clipboard: textbox::Input::default(),
            utc: None,
            focus: Control::DateTab,
            press: None,
            clock,
            fields: clock.map_or([2007, 1, 1, 0, 0, 0], Local::fields),
            field_digits: 0,
            manual: false,
            options,
            clock_personal: false,
            clock_inherit: false,
            clock_changed: false,
            prompt: Prompt::None,
            trusted_prompt: false,
            password: Secret {
                bytes: [0; clock_wire::PASSWORD_BYTES],
                len: 0,
            },
            shift: 0,
            locks: 0,
            note: "",
            error: None,
            pending: None,
            close_on_save: false,
            closed: false,
            dirty: true,
        }
    }

    fn refresh_clock(&mut self) {
        self.utc = local_clock::sample_utc();
        self.timezone = Zone::load().ok();
        let sampled = self
            .timezone
            .as_ref()
            .and_then(|zone| zone.at(self.utc?))
            .map(Local::from_parts);
        if sampled != self.clock || self.tab == Control::ZoneTab {
            self.clock = sampled;
            if !self.manual
                && let Some(clock) = sampled
            {
                self.fields = clock.fields();
            }
            self.dirty = true;
        }
    }

    fn controls(&self) -> impl Iterator<Item = Control> {
        let controls: &[Control] = match self.prompt {
            Prompt::None if self.tab == Control::ClockTab => &[
                Control::Date,
                Control::Weekday,
                Control::Time,
                Control::Seconds,
                Control::Hour12,
                Control::Hour24,
                Control::Inherit,
            ],
            Prompt::None if self.tab == Control::ZoneTab => &[
                Control::ZoneSearch,
                Control::ZoneRow(0),
                Control::ZoneRow(1),
                Control::ZoneRow(2),
                Control::ZoneRow(3),
                Control::ZoneRow(4),
            ],
            Prompt::None => &[
                Control::Previous,
                Control::Next,
                Control::Field(0),
                Control::Field(1),
                Control::Field(2),
                Control::Field(3),
                Control::Field(4),
                Control::Field(5),
            ],
            Prompt::Fold(_) => &[Control::Standard, Control::Daylight, Control::Cancel],
            Prompt::Authorize(Change::Clock(..)) if self.trusted_prompt => {
                &[Control::Apply, Control::Cancel]
            }
            Prompt::Authorize(_) => &[Control::Password, Control::Apply, Control::Cancel],
            Prompt::Waiting(..) => &[],
        };
        TABS.into_iter()
            .filter(|_| matches!(self.prompt, Prompt::None))
            .chain(controls.iter().copied())
            .chain(
                FOOTER
                    .into_iter()
                    .filter(|_| matches!(self.prompt, Prompt::None)),
            )
            .filter(|control| match control {
                Control::ZoneRow(row) => *row < self.picker.rows().count(),
                Control::Weekday => self.options.date,
                Control::Seconds => self.options.time,
                _ => true,
            })
    }

    fn undersize(&self) -> bool {
        self.size.0 < SIZE.0 || self.size.1 < SIZE.1
    }

    fn hit(&self, x: usize, y: usize) -> Option<Control> {
        if self.undersize() {
            return None;
        }
        if let Some(control) = self
            .controls()
            .find(|control| contains(control.bounds(), x, y))
        {
            return Some(control);
        }
        if self.tab == Control::DateTab
            && matches!(self.prompt, Prompt::None)
            && (20..244).contains(&x)
            && (108..228).contains(&y)
            && (1..=12).contains(&self.fields[1])
            && self.fields[0] >= 2007
        {
            let first = local_clock::first_weekday(self.fields[0], self.fields[1]);
            let index = ((y - 108) / 20 * 7 + (x - 20) / 32) as u32;
            return index
                .checked_sub(first)
                .map(|day| day + 1)
                .filter(|&day| day <= local_clock::days(self.fields[0], self.fields[1]))
                .map(Control::Day);
        }
        None
    }

    fn focus(&mut self, choice: Control) {
        self.field_digits = 0;
        self.focus = choice;
    }

    fn activate(&mut self, which: Control) {
        let old_options = self.options;
        match which {
            Control::Inherit => self.pending = Some(which),
            Control::DateTab | Control::ClockTab | Control::ZoneTab => {
                if self.tab != which && which == Control::ZoneTab {
                    self.pending = Some(Control::ZoneTab);
                    self.focus(Control::ZoneSearch);
                } else {
                    self.focus(which);
                }
                self.tab = which;
                self.note = "";
            }
            Control::ZoneRow(row) => {
                self.note = "";
                if self.picker.select(row).is_err() {
                    self.error = Some(ErrorDialog {
                        title: "Time Zone Unavailable",
                        lines: &["Could not read that time zone."],
                    });
                }
            }
            Control::Previous | Control::Next => {
                let month = self.fields[1].clamp(1, 12);
                let year = self.fields[0].clamp(2007, 2099);
                let n = year * 12 + month - 1;
                let n = if which == Control::Next { n + 1 } else { n - 1 };
                let n = n.clamp(2007 * 12, 2099 * 12 + 11);
                self.fields[0] = n / 12;
                self.fields[1] = n % 12 + 1;
                self.fields[2] =
                    self.fields[2].clamp(1, local_clock::days(self.fields[0], self.fields[1]));
                self.manual = true;
            }
            Control::Day(day) => {
                self.fields[2] = day;
                self.manual = true;
            }
            Control::Date if self.options.time => self.options.date = !self.options.date,
            Control::Weekday if self.options.date => self.options.weekday = !self.options.weekday,
            Control::Time if self.options.date => self.options.time = !self.options.time,
            Control::Seconds if self.options.time => self.options.seconds = !self.options.seconds,
            Control::Hour12 | Control::Hour24 => self.options.hour24 = which == Control::Hour24,
            Control::Standard | Control::Daylight => {
                if let Prompt::Fold(choices) = self.prompt {
                    let (utc, local) = choices[usize::from(which == Control::Daylight)];
                    self.authorize(Change::Clock(utc, local));
                }
            }
            Control::Ok | Control::Apply => self.pending = Some(which),
            Control::Cancel => self.cancel(),
            Control::Field(_)
            | Control::ZoneSearch
            | Control::Password
            | Control::Date
            | Control::Weekday
            | Control::Time
            | Control::Seconds => {}
        }
        if self.options != old_options {
            self.clock_changed = true;
            self.clock_inherit = false;
            self.note = "";
        }
        self.dirty = true;
    }

    fn authorize(&mut self, change: Change) {
        self.password.clear();
        self.prompt = Prompt::Authorize(change);
        self.focus(
            if self.trusted_prompt && matches!(change, Change::Clock(..)) {
                Control::Apply
            } else {
                Control::Password
            },
        );
        self.note = "";
    }

    fn cancel(&mut self) {
        match self.prompt {
            Prompt::Waiting(..) => {}
            Prompt::None => self.closed = true,
            _ => {
                self.prompt = Prompt::None;
                self.password.clear();
                self.close_on_save = false;
                self.focus(Control::Apply);
                self.note = "";
            }
        }
        self.dirty = true;
    }

    fn key(&mut self, code: u64, state: u64) {
        if matches!(code, 42 | 54) {
            let bit = if code == 42 { 1 } else { 2 };
            if state == 0 {
                self.shift &= !bit;
            } else {
                self.shift |= bit;
            }
        }
        if state == 0 || matches!(self.prompt, Prompt::Waiting(..)) {
            return;
        }
        if self.undersize() && code != 1 {
            return;
        }
        match code {
            1 => self.cancel(),
            15 if state == 1 => {
                let mut controls = [Control::Cancel; 16];
                let mut count = 0;
                for control in self.controls() {
                    controls[count] = control;
                    count += 1;
                }
                if count == 0 {
                    return;
                }
                let selected = controls[..count]
                    .iter()
                    .position(|&choice| choice == self.focus);
                let offset = if self.shift == 0 { 1 } else { count - 1 };
                self.focus(controls[selected.map_or(0, |i| (i + offset) % count)]);
            }
            28 | 96 if state == 1 => {
                if matches!(self.focus, Control::Password | Control::Field(_)) {
                    self.pending = Some(Control::Apply);
                } else {
                    self.activate(self.focus);
                }
            }
            103 | 108 if self.tab == Control::ZoneTab && matches!(self.prompt, Prompt::None) => {
                let count = self.picker.rows().count();
                if count != 0 {
                    let row = match self.focus {
                        Control::ZoneRow(row) => row,
                        _ => {
                            self.focus(Control::ZoneRow(0));
                            self.dirty = true;
                            return;
                        }
                    };
                    match (code, row) {
                        (103, 0) => self.picker.scroll(-1),
                        (103, _) => self.focus(Control::ZoneRow(row - 1)),
                        (108, row) if row + 1 < count => self.focus(Control::ZoneRow(row + 1)),
                        (108, _) => self.picker.scroll(1),
                        _ => {}
                    }
                }
            }
            _ if self.search_visible() && self.focus == Control::ZoneSearch => {
                let (shift, ctrl) = self.clipboard.shift_ctrl();
                let field = &mut self.picker.query;
                let revision = field.revision;
                if field
                    .key_limited(code, shift, ctrl, self.locks, ID_BYTES)
                    .is_err()
                {
                    self.error = Some(ErrorDialog {
                        title: "Time Zone Search Failed",
                        lines: &["Could not edit the time zone search."],
                    });
                } else if field.revision != revision {
                    self.picker.query_changed();
                }
            }
            57 if state == 1 && self.focus != Control::Password => self.activate(self.focus),
            _ if self.focus == Control::Password => {
                if code == 14 && self.password.len != 0 {
                    self.password.len -= 1;
                    erase(&mut self.password.bytes[self.password.len..self.password.len + 1]);
                } else if let Some(byte) = printable_with_locks(code, self.shift != 0, self.locks)
                    && self.password.len < self.password.bytes.len()
                {
                    self.password.bytes[self.password.len] = byte;
                    self.password.len += 1;
                }
                self.dirty = true;
            }
            _ if let Control::Field(i) = self.focus => {
                let (lo, hi) = LIMITS[i];
                if matches!(code, 103 | 108) {
                    self.fields[i] = if code == 103 {
                        self.fields[i].saturating_add(1)
                    } else {
                        self.fields[i].saturating_sub(1)
                    }
                    .clamp(lo, hi);
                    self.field_digits = 0;
                    self.manual = true;
                } else if let Some(digit) =
                    printable_with_locks(code, false, self.locks).filter(u8::is_ascii_digit)
                {
                    let limit = if i == 0 { 4 } else { 2 };
                    if self.field_digits == 0 || self.field_digits == limit {
                        self.fields[i] = 0;
                        self.field_digits = 0;
                    }
                    self.fields[i] = self.fields[i] * 10 + u32::from(digit - b'0');
                    self.field_digits += 1;
                    self.manual = true;
                }
                self.dirty = true;
            }
            _ => {}
        }
        self.dirty = true;
    }
}

impl Window {
    fn search_visible(&self) -> bool {
        self.tab == Control::ZoneTab && matches!(self.prompt, Prompt::None) && !self.undersize()
    }
}

impl textbox::Host for Window {
    fn clipboard_input(&mut self) -> &mut textbox::Input {
        &mut self.clipboard
    }

    fn text_selection(&self) -> Option<(&[u8], usize)> {
        if !self.search_visible() || self.focus != Control::ZoneSearch {
            return None;
        }
        let field = &self.picker.query;
        Some((&field.bytes[field.selection()], ID_BYTES))
    }

    fn text_replace(&mut self, text: &[u8]) -> Result<()> {
        if self.search_visible() && self.focus == Control::ZoneSearch {
            self.picker.query.apply_clipboard(text, ID_BYTES)?;
            self.picker.query_changed();
        }
        Ok(())
    }

    fn text_select_all(&mut self) {
        self.picker.query.select_all();
    }

    fn text_finished(&mut self, outcome: Result<()>) {
        if outcome.is_err() {
            self.error = Some(ErrorDialog {
                title: "Clipboard Action Failed",
                lines: &["Could not complete the clipboard action."],
            });
        }
        self.dirty = true;
    }
}

impl WindowEvents for Window {
    fn closed(&self) -> bool {
        self.closed
    }

    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        let visible = self.search_visible();
        let active = visible && self.focus == Control::ZoneSearch;
        if op == textbox::COMPLETED || textbox::Host::text_event(self, op, a, b, active) {
            self.dirty = true;
            return Ok(());
        }
        if visible {
            let bounds = Control::ZoneSearch.bounds();
            if textbox::Input::context_press(op, b)
                && point(a).is_some_and(|(x, y)| contains(bounds, x, y))
            {
                self.press = None;
                self.focus(Control::ZoneSearch);
                textbox::Host::open_text_menu(self, a, self.size);
                self.dirty = true;
                return Ok(());
            }
            if self
                .picker
                .query
                .pointer_event(bounds, 7, active && self.shift != 0, (op, a, b))
            {
                self.focus(Control::ZoneSearch);
                self.dirty = true;
                return Ok(());
            }
        }
        match op {
            WINDOW_CLOSE => self.cancel(),
            WINDOW_CONFIGURE
                if a != 0 && b != 0 && a.checked_mul(b).is_some_and(|n| n <= 4 * 1024 * 1024) =>
            {
                self.size = (a as usize, b as usize);
                self.press = None;
            }
            WINDOW_RESET => {
                self.press = None;
                self.shift = 0;
                self.locks = b & 3;
                if a == 0 && matches!(self.prompt, Prompt::Authorize(_)) {
                    self.password.clear();
                }
            }
            WINDOW_LOCK_STATE => self.locks = a & 3,
            WINDOW_KEY => self.key(a, b),
            WINDOW_WHEEL
                if self.tab == Control::ZoneTab
                    && matches!(self.prompt, Prompt::None)
                    && b as u32 == u32::from(p::REL_WHEEL) =>
            {
                let delta = ((b >> 32) as i32).signum();
                self.picker.scroll(-3 * delta as isize);
                if matches!(self.focus, Control::ZoneRow(_)) {
                    self.focus(Control::ZoneRow(0));
                }
            }

            WINDOW_BUTTON
                if b as u32 == p::BTN_LEFT as u32
                    && !matches!(self.prompt, Prompt::Waiting(..)) =>
            {
                if self.undersize() {
                    self.press = None;
                    return Ok(());
                }
                let hit = point(a).and_then(|(x, y)| self.hit(x, y));
                if b >> 32 != 0 {
                    self.press = hit;
                    if let Some(hit) = hit {
                        self.focus(hit);
                    }
                } else if let Some(hit) = hit
                    && self.press.take() == Some(hit)
                {
                    self.activate(hit);
                } else {
                    self.press = None;
                }
            }
            _ => return Ok(()),
        }
        self.dirty = true;
        Ok(())
    }
}

fn send_change(directory: u64, change: Change, secret: &mut Secret) -> Result<Handle> {
    let service = open_name(directory, 0, p::SEND, b"account-management")?;
    let reply = endpoint(1, 8, 0)?;
    let attachment = p::Attachment {
        handle: reply.0,
        rights: p::SEND | p::SHUTDOWN,
    };
    let mut packet = [0; clock_wire::PACKET_BYTES];
    match change {
        Change::Clock(utc, _) => {
            packet[0] = clock_wire::SET_CLOCK;
            packet[1] = 8;
            packet[2..10].copy_from_slice(&utc.to_le_bytes());
        }
        Change::Zone(id) => {
            packet[0] = clock_wire::SET_ZONE;
            let bytes = id.as_str().as_bytes();
            packet[35] = bytes.len() as u8;
            let start = clock_wire::PASSWORD_OFFSET + clock_wire::PASSWORD_BYTES;
            packet[start..start + bytes.len()].copy_from_slice(bytes);
        }
    }
    packet[34] = secret.len as u8;
    packet[clock_wire::PASSWORD_OFFSET..clock_wire::PASSWORD_OFFSET + secret.len]
        .copy_from_slice(&secret.bytes[..secret.len]);
    secret.clear();
    let result = send(service.0, &packet, Some(&attachment));
    erase(&mut packet);
    result?;
    Ok(reply)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ErrorDialog {
    title: &'static str,
    lines: &'static [&'static str],
}

fn change_error(result: i64, zone_change: bool) -> ErrorDialog {
    let title = if zone_change {
        "Time Zone Change Failed"
    } else {
        "Clock Change Failed"
    };
    let lines: &'static [&'static str] = match result {
        -13 if zone_change => &[
            "Administrative authorization failed.",
            "Check the machine owner's password,",
            "or sign in directly as the owner.",
        ],
        -13 => &[
            "Administrative authorization failed.",
            "Sign in directly as the installed machine",
            "owner and check the password to try again.",
        ],
        -11 => &[
            "Machine settings changed.",
            "Apply again to save your selection.",
        ],
        -32 if zone_change => &[
            "The service reply was lost.",
            "Check the current time zone before retrying.",
        ],
        -32 => &[
            "The service reply was lost.",
            "Check the current time before retrying.",
        ],
        -95 if !zone_change => &[
            "This machine has no supported writable RTC.",
            "The system clock could not be updated.",
        ],
        -117 if !zone_change => &["RTC readback failed.", "Time after reboot is uncertain."],
        _ if zone_change => &[
            "Could not save the system time zone.",
            "Check the system time zone configuration.",
        ],
        _ => &[
            "Could not update the system clock.",
            "Check the entered date and time and try again.",
        ],
    };
    ErrorDialog { title, lines }
}

fn apply(
    window: &mut Window,
    action: Control,
    home: Option<&[u8]>,
    directory: u64,
) -> Option<ErrorDialog> {
    if matches!(window.prompt, Prompt::None) {
        window.close_on_save = action == Control::Ok;
        window.note = "";
    }
    match window.prompt {
        Prompt::Authorize(change) => {
            let trusted = window.trusted_prompt && matches!(change, Change::Clock(..));
            if window.password.len == 0 && !trusted {
                window.note = "Enter the machine owner's password.";
                return None;
            }
            match send_change(directory, change, &mut window.password) {
                Ok(reply) => {
                    let wait = if trusted {
                        65_000_000_000
                    } else {
                        10_000_000_000
                    };
                    window.prompt =
                        Prompt::Waiting(reply, p::monotonic_time().saturating_add(wait), change);
                    window.note = "Applying…";
                }
                Err(_) => {
                    window.password.clear();
                    window.prompt = Prompt::None;
                    window.close_on_save = false;
                    window.focus(Control::Apply);
                    window.note = "";
                    return Some(ErrorDialog {
                        title: if matches!(change, Change::Zone(_)) {
                            "Time Zone Change Failed"
                        } else {
                            "Clock Change Failed"
                        },
                        lines: &[
                            "Could not reach the account service.",
                            "Try applying the change again.",
                        ],
                    });
                }
            }
        }
        Prompt::None if window.tab == Control::ZoneTab => {
            if action == Control::ZoneTab {
                if window.picker.open().is_err() {
                    return Some(ErrorDialog {
                        title: "Time Zone Database Unavailable",
                        lines: &["Could not open the system time zone database."],
                    });
                }
            } else if let Some(selection) = &window.picker.selected {
                if window
                    .timezone
                    .as_ref()
                    .is_some_and(|zone| zone.id == selection.id && !zone.fallback)
                {
                    window.closed = action == Control::Ok;
                } else {
                    window.authorize(Change::Zone(selection.id));
                }
            } else {
                window.closed = action == Control::Ok;
            }
        }
        Prompt::None if window.tab == Control::ClockTab => {
            if action == Control::Inherit {
                match Options::resolve(None) {
                    Ok((options, _)) => {
                        window.options = options;
                        window.clock_inherit = true;
                        window.clock_changed = true;
                        window.note = "Apply to restore inherited preferences.";
                    }
                    Err(_) => {
                        return Some(ErrorDialog {
                            title: "Clock Preferences Unavailable",
                            lines: &["Could not load inherited preferences."],
                        });
                    }
                }
            } else if !window.clock_changed {
                window.closed = action == Control::Ok;
            } else {
                let result = home.ok_or(-13).and_then(|home| {
                    if window.clock_inherit {
                        let (options, _) = Options::resolve(None)?;
                        Options::clear(home)?;
                        window.options = options;
                        Ok(())
                    } else {
                        window.options.save(home)
                    }
                });
                match result {
                    Ok(()) => {
                        window.clock_personal = !window.clock_inherit;
                        window.clock_inherit = false;
                        window.clock_changed = false;
                        window.note = "Clock display preferences saved.";
                        window.closed = action == Control::Ok;
                    }
                    Err(_) => {
                        window.close_on_save = false;
                        return Some(ErrorDialog {
                            title: "Clock Preferences Save Failed",
                            lines: &["Could not save the display preferences."],
                        });
                    }
                }
            }
            window.close_on_save = false;
        }
        Prompt::None if window.manual => {
            let fields = window.fields;
            if fields
                .into_iter()
                .zip(LIMITS)
                .any(|(value, (lo, hi))| !(lo..=hi).contains(&value))
                || fields[2] > local_clock::days(fields[0], fields[1])
            {
                window.close_on_save = false;
                return Some(ErrorDialog {
                    title: "Invalid Date or Time",
                    lines: &["Enter a valid date and time."],
                });
            } else {
                let candidates = window.timezone.as_ref().and_then(|zone| {
                    let choices = zone.choices(fields).ok()?;
                    Some(choices.map(|choice| {
                        let utc = choice?;
                        Some((utc, Local::from_parts(zone.at(utc)?)))
                    }))
                });
                match candidates {
                    Some([None, None]) => {
                        window.close_on_save = false;
                        return Some(ErrorDialog {
                            title: "Local Time Unavailable",
                            lines: &[
                                "This local time is skipped or outside",
                                "the supported range. Choose another time.",
                            ],
                        });
                    }
                    Some([Some((utc, local)), None]) => window.authorize(Change::Clock(utc, local)),
                    Some([Some(a), Some(b)]) => {
                        let ordered = if a.1.rules.daylight && !b.1.rules.daylight {
                            [b, a]
                        } else {
                            [a, b]
                        };
                        window.prompt = Prompt::Fold(ordered);
                        window.focus(Control::Standard);
                    }
                    _ => {
                        window.close_on_save = false;
                        return Some(ErrorDialog {
                            title: "Local Time Unavailable",
                            lines: &["Could not resolve that local date and time."],
                        });
                    }
                }
            }
        }
        Prompt::None if action == Control::Ok => window.closed = true,
        _ => {}
    }
    None
}

fn finish_reply(window: &mut Window, result: i64, zone_change: bool) -> Option<ErrorDialog> {
    window.prompt = Prompt::None;
    window.focus(Control::Apply);
    window.dirty = true;
    if result == 0 {
        window.manual = false;
        window.refresh_clock();
        if zone_change {
            window.picker.selected = None;
        }
        window.closed = window.close_on_save;
        window.close_on_save = false;
        window.note = if zone_change {
            "System time zone updated."
        } else {
            "System clock updated."
        };
        None
    } else {
        window.close_on_save = false;
        window.note = "";
        Some(change_error(result, zone_change))
    }
}

fn check_reply(window: &mut Window) -> Option<ErrorDialog> {
    let Prompt::Waiting(reply, deadline, change) = &window.prompt else {
        return None;
    };
    let mut bytes = [0; 8];
    let result = match try_receive(reply.0, &mut bytes, false) {
        Err(-11) if p::monotonic_time() < *deadline => return None,
        Ok((8, _)) => i64::from_le_bytes(bytes),
        _ => -32,
    };
    let zone_change = matches!(change, Change::Zone(_));
    finish_reply(window, result, zone_change)
}

fn button(paint: &mut Paint<'_>, window: &Window, control: Control, label: &str) -> Result<()> {
    let area = control.bounds();
    if matches!(
        control,
        Control::Field(_) | Control::Password | Control::ZoneRow(_)
    ) {
        paint.panel(area, if window.focus == control { BLUE } else { INSET });
        return paint.text(
            rect(
                area.x + 7,
                area.y,
                area.width.saturating_sub(12),
                area.height,
            ),
            label,
            INK,
        );
    }
    paint.action(
        area,
        label,
        control == Control::Ok,
        window.focus == control,
        true,
    )
}

fn text(paint: &mut Paint<'_>, x: usize, y: usize, width: usize, value: &str) -> Result<()> {
    paint.text(rect(x, y, width, 23), value, INK)
}

fn paint_calendar(paint: &mut Paint<'_>, w: &Window) -> Result<()> {
    paint.panel(rect(13, 46, 240, 186), INSET);
    paint.panel(rect(264, 46, 250, 186), INSET);
    button(paint, w, Control::Previous, "<")?;
    button(paint, w, Control::Next, ">")?;
    let [year, month, date, ..] = w.fields;
    if year >= 2007 && (1..=12).contains(&month) {
        let mut month_label = Text::<24>::new();
        write!(
            month_label,
            "{} {year}",
            local_clock::MONTHS[month as usize - 1]
        )
        .unwrap();
        text(paint, 74, 61, 124, month_label.as_str())?;
        for (i, name) in ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"]
            .into_iter()
            .enumerate()
        {
            text(paint, 27 + i * 32, 84, 28, name)?;
        }
        let first = local_clock::first_weekday(year, month);
        for day in 1..=local_clock::days(year, month) {
            let index = (first + day - 1) as usize;
            let row = 108 + index / 7 * 20;
            let col = 20 + index % 7 * 32;
            if day == date {
                paint.panel(rect(col, row, 30, 19), BLUE);
            }
            let mut label = Text::<2>::new();
            write!(label, "{day}").unwrap();
            text(paint, col + 7, row.saturating_sub(2), 25, label.as_str())?;
        }
    }
    let side = local_clock::FACE_SIDE;
    let stride = paint.size.0;
    let start = (119 - side / 2) * stride + 389 - side / 2;
    for (row, rgba) in local_clock::FACE.chunks_exact(side * 4).enumerate() {
        let offset = start + row * stride;
        for (dst, src) in paint.pixels[offset..offset + side]
            .iter_mut()
            .zip(rgba.as_chunks::<4>().0)
        {
            let alpha = u32::from(src[3]);
            let blend = |channel: usize, shift: u32| {
                let background = (*dst >> shift) & 255;
                (u32::from(src[channel]) * alpha + background * (255 - alpha) + 127) / 255
            };
            *dst = blend(0, 16) << 16 | blend(1, 8) << 8 | blend(2, 0);
        }
    }
    local_clock::hands(w.clock, |x, y, color| {
        paint.fill(rect((389 + x) as usize, (119 + y) as usize, 1, 1), color);
    });
    if let Some(local) = w.clock {
        text(paint, 336, 178, 150, local.time(w.options).as_str())?;
        text(paint, 321, 201, 179, local.zone().as_str())?;
    }
    for (index, title) in ["Year", "Month", "Day", "Hour", "Minute", "Second"]
        .into_iter()
        .enumerate()
    {
        let control = Control::Field(index);
        let area = control.bounds();
        text(paint, area.x + 2, area.y - 23, 70, title)?;
        let mut value = Text::<4>::new();
        write!(value, "{}", w.fields[index]).unwrap();
        button(paint, w, control, value.as_str())?;
    }
    Ok(())
}

fn paint_preferences(paint: &mut Paint<'_>, w: &Window) -> Result<()> {
    paint.panel(rect(13, 44, 501, 181), FACE);
    button(paint, w, Control::Inherit, "Use inherited")?;
    paint.text(rect(300, 54, 197, 24), "Personal display preferences", INK)?;
    let source = if w.clock_inherit || !w.clock_personal && !w.clock_changed {
        "Inherited"
    } else {
        "Personal override"
    };
    paint.text(rect(300, 79, 197, 24), source, MUTED)?;

    for (control, label, checked, enabled) in [
        (
            Control::Date,
            "Show date",
            w.options.date,
            w.options.time || !w.options.date,
        ),
        (
            Control::Weekday,
            "Show day of the week",
            w.options.weekday && w.options.date,
            w.options.date,
        ),
        (
            Control::Time,
            "Show time",
            w.options.time,
            w.options.date || !w.options.time,
        ),
        (
            Control::Seconds,
            "Show seconds",
            w.options.seconds && w.options.time,
            w.options.time,
        ),
        (
            Control::Hour12,
            "12-hour (10:24 AM)",
            !w.options.hour24,
            true,
        ),
        (Control::Hour24, "24-hour (22:24)", w.options.hour24, true),
    ] {
        let r = control.bounds();
        if w.focus == control {
            paint.panel(r, INSET);
        }
        let control_x = r.x + 6;
        let control_y = r.y + 6;
        paint.panel(
            rect(control_x, control_y, 14, 14),
            if enabled { INSET } else { FACE },
        );
        if checked {
            if matches!(control, Control::Hour12 | Control::Hour24) {
                paint.fill(rect(control_x + 4, control_y + 4, 6, 6), INK);
            } else {
                for index in 0..4 {
                    paint.fill(
                        rect(control_x + 3 + index, control_y + 7 + index, 2, 2),
                        INK,
                    );
                }
                for index in 0..5 {
                    paint.fill(
                        rect(control_x + 6 + index, control_y + 10 - index, 2, 2),
                        INK,
                    );
                }
            }
        }
        paint.text(
            rect(r.x + 28, r.y, r.width - 30, r.height),
            label,
            if enabled { INK } else { MUTED },
        )?;
    }
    paint.fill(rect(25, 159, 477, 1), EDGE);
    text(paint, 14, 227, 120, "Preview")?;
    paint.panel(rect(13, 252, 501, 52), INSET);
    paint.panel(rect(393, 255, 116, 46), FACE);
    let start = if w.clock.is_some() && w.options.date && w.options.time {
        258
    } else {
        268
    };
    for (index, label) in w.options.labels(w.clock).enumerate() {
        paint.chars_at(
            rect(403, start + index * 19, 106, 19),
            label.as_str().chars(),
            INK,
            w.options.label_pixels(w.clock, index) as usize,
        )?;
    }
    Ok(())
}

fn paint_timezone(paint: &mut Paint<'_>, w: &Window) -> Result<()> {
    paint.panel(rect(13, 45, 502, 158), INSET);
    text(paint, 26, 57, 38, "Find")?;
    text_field::draw(
        paint,
        &w.picker.query,
        Control::ZoneSearch.bounds(),
        w.focus == Control::ZoneSearch,
    )?;
    let selected = w.picker.selected.as_ref().map(|zone| zone.id);
    for (row, id) in w.picker.rows().enumerate() {
        let control = Control::ZoneRow(row);
        if Some(id) == selected && w.focus != control {
            paint.panel(control.bounds(), BLUE);
            text(paint, 31, 86 + row * 20, 462, id.as_str())?;
        } else {
            button(paint, w, control, id.as_str())?;
        }
    }
    paint.panel(rect(13, 210, 502, 65), INSET);
    for (row, (label, zone)) in [
        ("Current", w.timezone.as_ref()),
        ("Selected", w.picker.selected.as_ref()),
    ]
    .into_iter()
    .enumerate()
    {
        let y = 216 + row * 24;
        text(paint, 24, y, 64, label)?;
        if let Some(zone) = zone {
            text(paint, 91, y, 162, zone.id.as_str())?;
            if let Some(local) = zone.at(w.utc.unwrap_or(-1)).map(Local::from_parts) {
                let mut instant = Text::<24>::new();
                let [year, m, d, h, min, s] = local.fields();
                write!(instant, "{year:04}-{m:02}-{d:02} {h:02}:{min:02}:{s:02}").unwrap();
                let mut offset = Text::<16>::new();
                write!(offset, "{}", local.rules.offset_label()).unwrap();
                text(paint, 254, y, 158, instant.as_str())?;
                text(paint, 417, y, 89, offset.as_str())?;
            }
        } else {
            text(paint, 91, y, 410, "—")?;
        }
    }
    let note = if w.timezone.as_ref().is_some_and(|zone| zone.fallback) {
        "Invalid system time zone settings. Using America/Denver."
    } else {
        "Changes local time for everyone. The UTC clock stays the same."
    };
    text(paint, 15, 279, 498, note)
}

fn draw(w: &Window, paint: &mut Paint<'_>) -> Result<()> {
    paint.pixels.fill(0x1b2431);
    if w.undersize() {
        return text(
            paint,
            11,
            17,
            w.size.0.saturating_sub(18),
            "Enlarge the window to edit clock settings.",
        );
    }
    if matches!(w.prompt, Prompt::None) {
        for (control, title) in TABS
            .into_iter()
            .zip(["Date & Time", "Taskbar Clock", "Time Zone"])
        {
            paint.tab(
                control.bounds(),
                title,
                control == w.tab,
                control == w.focus,
            )?;
        }
        match w.tab {
            Control::ClockTab => paint_preferences(paint, w)?,
            Control::ZoneTab => paint_timezone(paint, w)?,
            _ => paint_calendar(paint, w)?,
        }
        button(paint, w, Control::Ok, "OK")?;
        button(paint, w, Control::Apply, "Apply")?;
        button(paint, w, Control::Cancel, "Cancel")?;
        paint.text(rect(15, 301, 480, 19), w.note, MUTED)?;
    } else {
        paint.panel(rect(23, 67, 482, 220), INSET);
        match w.prompt {
            Prompt::Fold(choices) => {
                text(
                    paint,
                    39,
                    83,
                    430,
                    "This local time occurs twice. Choose an offset.",
                )?;
                button(paint, w, Control::Standard, choices[0].1.zone().as_str())?;
                button(paint, w, Control::Daylight, choices[1].1.zone().as_str())?;
            }
            Prompt::Authorize(change) => {
                let (title, zone) = match change {
                    Change::Clock(..) => ("Authorize the persistent system time change", None),
                    Change::Zone(id) => ("Authorize the system time zone change", Some(id)),
                };
                text(paint, 39, 86, 430, title)?;
                if let Some(id) = zone {
                    text(paint, 71, 109, 400, id.as_str())?;
                }
                if let Change::Clock(_, local) = change {
                    let mut detail = Text::<80>::new();
                    write!(
                        detail,
                        "{:04}-{:02}-{:02} {:02}:{:02}:{:02} {}",
                        local.year,
                        local.month,
                        local.day,
                        local.hour,
                        local.minute,
                        local.second,
                        local.zone().as_str()
                    )
                    .unwrap();
                    text(paint, 71, 109, 400, detail.as_str())?;
                }
                if w.trusted_prompt && matches!(change, Change::Clock(..)) {
                    text(
                        paint,
                        71,
                        131,
                        400,
                        "Apply to open the trusted password prompt.",
                    )?;
                } else {
                    text(paint, 71, 131, 400, "Machine owner password")?;
                    let mut masked = Text::<128>::new();
                    for _ in 0..w.password.len {
                        masked.write_char('*').unwrap();
                    }
                    button(paint, w, Control::Password, masked.as_str())?;
                }
                button(paint, w, Control::Apply, "Apply")?;
            }
            Prompt::Waiting(..) | Prompt::None => {}
        }
        if !matches!(w.prompt, Prompt::Waiting(..)) {
            button(paint, w, Control::Cancel, "Cancel")?;
        }
        paint.text(rect(39, 200, 450, 24), w.note, MUTED)?;
    }
    Ok(())
}

fn run(startup: &p::Startup) -> Result<()> {
    let directory = application_directory(startup)?;
    let mut environment = p::Environment::new();
    // SAFETY: native entry retains the validated startup environment while we run.
    unsafe { environment.from_startup(startup) }?;
    let home = environment.get(b"HOME")?;
    let preferences = Options::resolve(home);
    let (options, personal) = preferences.unwrap_or_default();
    let watchdog = Watchdog::start()?;
    let mut window = Window::new(None, options);
    window.refresh_clock();
    window.clock_personal = personal;
    if preferences.is_err() {
        window.error = Some(ErrorDialog {
            title: "Clock Preferences Unavailable",
            lines: &["Could not load the display preferences."],
        });
    }
    let identity = p::LoginDesc {
        size: size_of::<p::LoginDesc>() as u64,
        version: 1,
        operation: p::LOGIN_SELF_ACCOUNT,
        ..p::LoginDesc::default()
    };
    // SAFETY: the resident descriptor has no counted inputs or outputs.
    window.trusted_prompt =
        unsafe { p::login_control(&identity) } == p::LOGIN_ADMINISTRATOR_ACCOUNT;
    let client = Client::connect_fitted(directory.0, window)?;
    let mut font = ui_font::open(home, 2 * 1024 * 1024, 256 * 1024)?;
    client.open_configured(b"Date and Time Settings", ICON, SIZE)?;
    let mut frame: Option<((usize, usize), Mapping)> = None;
    let mut transfer = None;
    let mut next = 0;
    loop {
        watchdog.check()?;
        textbox::step(&client, &mut transfer);
        let now = p::monotonic_time();
        if now >= next {
            next = now.saturating_add(1_000_000_000);
            client.keepalive(now)?;
            let mut window = client.state.borrow_mut();
            window.refresh_clock();
        }
        let error = {
            let mut window = client.state.borrow_mut();
            let mut error = check_reply(&mut window).or_else(|| window.error.take());
            if error.is_none()
                && let Some(action) = window.pending.take()
            {
                error = apply(&mut window, action, home, directory.0);
                window.dirty = true;
            }
            if window.closed {
                return Ok(());
            }
            error
        };
        let publish = {
            let mut window = client.state.borrow_mut();
            if core::mem::take(&mut window.dirty) {
                let size = window.size;
                if frame.as_ref().is_none_or(|(old, _)| *old != size) {
                    frame = Some((size, Mapping::new(size.0 * size.1 * 4)?));
                }
                let pixels = &mut frame.as_mut().unwrap().1;
                // SAFETY: this loop exclusively owns the funded pixel range.
                let pixels = unsafe {
                    core::slice::from_raw_parts_mut(pixels.ptr.as_ptr().cast(), size.0 * size.1)
                };
                draw(
                    &window,
                    &mut Paint {
                        pixels,
                        size,
                        font: &mut font,
                    },
                )?;
                if window.search_visible() {
                    window.clipboard.draw(pixels, size, &mut font)?;
                }
                Some((size, pixels))
            } else {
                None
            }
        };
        if let Some((size, pixels)) = publish {
            match client.present(size.0, size.1, |index| pixels[index]) {
                Err(STALE_CONFIGURE) => client.state.borrow_mut().dirty = true,
                result => result?,
            }
        }
        if let Some(error) = error {
            ui_dialogs::message(
                &client,
                &mut font,
                Message::new(
                    error.title,
                    error.lines,
                    Icon::Error,
                    Buttons::Ok,
                    Choice::Ok,
                )?,
            )?;
            let mut window = client.state.borrow_mut();
            if window.closed {
                return Ok(());
            }
            window.dirty = true;
        }
        while client.poll_event()? {}
        sleep(20_000_000)?;
    }
}

#[cfg(not(test))]
#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    panic_log("date-time-settings", info)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack_point(x: usize, y: usize) -> u64 {
        (x as u32 as u64) | ((y as u32 as u64) << 32)
    }

    fn press_left(window: &mut Window, x: usize, y: usize) {
        let down = (p::BTN_LEFT as u32 as u64) | (1u64 << 32);
        window.event(WINDOW_BUTTON, pack_point(x, y), down).unwrap();
    }

    fn release_left(window: &mut Window, x: usize, y: usize) {
        let up = p::BTN_LEFT as u32 as u64;
        window.event(WINDOW_BUTTON, pack_point(x, y), up).unwrap();
    }

    fn click_left(window: &mut Window, x: usize, y: usize) {
        press_left(window, x, y);
        release_left(window, x, y);
    }

    #[test]
    fn search_clipboard_and_undo_are_scoped_to_the_visible_query() {
        use textbox::Host;
        let mut window = Window::new(None, Options::default());
        window.tab = Control::ZoneTab;
        window.focus(Control::ZoneSearch);
        window.text_replace(b"Denver").unwrap();
        window.text_select_all();
        assert_eq!(window.text_selection().unwrap().0, b"Denver");
        window.text_replace(b"Paris").unwrap();
        window.event(WINDOW_KEY, 29, 1).unwrap();
        window.event(WINDOW_KEY, 44, 1).unwrap();
        window.event(WINDOW_KEY, 29, 0).unwrap();
        assert_eq!(&window.picker.query.bytes[..], b"Denver");
        window.authorize(Change::Zone(Id::parse(b"America/Denver").unwrap()));
        assert!(window.text_selection().is_none());
        let right = u64::from(p::BTN_LEFT + 1) | (1 << 32);
        window
            .event(WINDOW_BUTTON, pack_point(112, 61), right)
            .unwrap();
        assert!(window.clipboard.request.is_none());
        window.text_replace(b"Paris").unwrap();
        assert_eq!(&window.picker.query.bytes[..], b"Denver");
        assert_eq!(window.password.len, 0);
    }

    #[test]
    fn undersize_window_ignores_hidden_control_clicks_and_resumes_when_enlarged() {
        let mut window = Window::new(None, Options::default());
        window.activate(Control::ClockTab);
        assert!(window.tab == Control::ClockTab);
        assert!(window.options.date && window.options.time);

        // Narrow below SIZE.0 so the resize message replaces the form while
        // Show date (x=94, y=65) and Apply (x=382, y=337) remain inside the frame.
        window
            .event(WINDOW_CONFIGURE, (SIZE.0 - 60) as u64, SIZE.1 as u64)
            .unwrap();
        assert!(window.undersize());
        assert!(window.hit(94, 65).is_none());
        assert!(window.hit(474, 337).is_none());

        let focus_before = window.focus;
        click_left(&mut window, 94, 65);
        click_left(&mut window, 474, 337);
        assert!(window.options.date);
        assert!(window.pending.is_none());
        assert!(window.focus == focus_before);

        // Also check undersize height.
        window
            .event(WINDOW_CONFIGURE, SIZE.0 as u64, (SIZE.1 - 1) as u64)
            .unwrap();
        assert!(window.undersize());
        click_left(&mut window, 94, 65);
        click_left(&mut window, 474, 337);
        assert!(window.options.date);
        assert!(window.pending.is_none());

        // Restore full size: editing and Apply work again.
        window
            .event(WINDOW_CONFIGURE, SIZE.0 as u64, SIZE.1 as u64)
            .unwrap();
        assert!(!window.undersize());
        click_left(&mut window, 94, 65);
        assert!(!window.options.date);
        click_left(&mut window, 474, 337);
        assert!(window.pending == Some(Control::Apply));
    }

    #[test]
    fn resize_during_pointer_gesture_cancels_activation() {
        let mut window = Window::new(None, Options::default());
        window.activate(Control::ClockTab);
        assert!(window.options.date);

        // Press at full size, shrink to undersize, then release.
        press_left(&mut window, 94, 65);
        assert!(window.press == Some(Control::Date));
        window
            .event(WINDOW_CONFIGURE, (SIZE.0 - 40) as u64, SIZE.1 as u64)
            .unwrap();
        assert!(window.press.is_none());
        release_left(&mut window, 94, 65);
        assert!(window.options.date);

        // Press while undersized, enlarge to full size, then release.
        press_left(&mut window, 94, 65);
        assert!(window.press.is_none());
        window
            .event(WINDOW_CONFIGURE, SIZE.0 as u64, SIZE.1 as u64)
            .unwrap();
        release_left(&mut window, 94, 65);
        assert!(window.options.date);
    }

    #[test]
    fn input_and_preference_failures_clear_status_and_preserve_edits() {
        let mut window = Window::new(None, Options::default());
        window.manual = true;
        window.fields = [2027, 2, 29, 12, 34, 0];
        window.note = "System clock updated.";
        let error = apply(&mut window, Control::Ok, None, 0).unwrap();
        assert_eq!(error.title, "Invalid Date or Time");
        assert!(window.note.is_empty());
        assert!(!window.close_on_save && !window.closed);
        assert!(window.manual);
        assert_eq!(window.fields[2], 29);

        window.activate(Control::ClockTab);
        window.activate(Control::Weekday);
        let error = apply(&mut window, Control::Ok, None, 0).unwrap();
        assert_eq!(error.title, "Clock Preferences Save Failed");
        assert!(window.clock_changed);
        assert!(window.note.is_empty());
        assert!(!window.close_on_save && !window.closed);
    }

    #[test]
    fn authorization_failure_returns_error_dialog_and_preserves_retry_state() {
        let mut window = Window::new(None, Options::default());
        window.activate(Control::ZoneTab);
        window.close_on_save = true;
        let error = finish_reply(&mut window, -13, true).expect("zone auth failure dialog");
        assert_eq!(error.title, "Time Zone Change Failed");
        assert!(window.note.is_empty());
        assert!(matches!(window.prompt, Prompt::None));
        assert!(window.focus == Control::Apply);
        assert!(!window.closed);
        assert!(!window.close_on_save);
        assert!(window.dirty);

        let mut dialog = Message::new(
            error.title,
            error.lines,
            Icon::Error,
            Buttons::Ok,
            Choice::Ok,
        )
        .expect("valid zone error message");
        assert_eq!(dialog.size(), (448, 90 + error.lines.len() * 22));
        // Keyboard dismissal via Escape and Enter, and pointer dismissal on OK.
        assert!(matches!(
            dialog.event(dialog.size(), WINDOW_KEY, 1, 1),
            gultall_ui::Input::Dismiss
        ));
        assert!(matches!(
            dialog.event(dialog.size(), WINDOW_KEY, 28, 1),
            gultall_ui::Input::Select(Choice::Ok)
        ));
        let (w, h) = dialog.size();
        let ok = pack_point(w / 2, h - 24);
        let down = (p::BTN_LEFT as u32 as u64) | (1u64 << 32);
        let up = p::BTN_LEFT as u32 as u64;
        assert!(matches!(
            dialog.event((w, h), WINDOW_BUTTON, ok, down),
            gultall_ui::Input::Stay
        ));
        assert!(matches!(
            dialog.event((w, h), WINDOW_BUTTON, ok, up),
            gultall_ui::Input::Select(Choice::Ok)
        ));

        // Clock authorization failure keeps manual fields intact for retry.
        window.activate(Control::DateTab);
        window.fields = [2028, 2, 29, 12, 34, 0];
        window.manual = true;
        window.close_on_save = true;
        let clock_err = finish_reply(&mut window, -13, false).expect("clock auth failure dialog");
        assert_eq!(clock_err.title, "Clock Change Failed");
        assert!(window.manual);
        assert_eq!(window.fields, [2028, 2, 29, 12, 34, 0]);
        assert!(window.focus == Control::Apply);
        assert!(window.note.is_empty());
        assert!(!window.closed);
        assert!(
            Message::new(
                clock_err.title,
                clock_err.lines,
                Icon::Error,
                Buttons::Ok,
                Choice::Ok
            )
            .is_ok()
        );
    }

    #[test]
    fn all_change_error_dialogs_build_valid_messages() {
        for zone in [true, false] {
            for code in [-13, -11, -32, -95, -117, -5] {
                let error = change_error(code, zone);
                assert!(
                    Message::new(
                        error.title,
                        error.lines,
                        Icon::Error,
                        Buttons::Ok,
                        Choice::Ok
                    )
                    .is_ok()
                );
            }
        }
    }
}

entry!(settings_entry, settings_main);
extern "C" fn settings_main(startup: u64) -> ! {
    // SAFETY: payload_main retains its native startup record through join.
    let result = run(unsafe { &*(startup as *const p::Startup) });
    if result.is_err() {
        log(b"date-time-settings: window service failed\n");
    }
    p::exit_status(u32::from(result.is_err()));
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    if startup.argc != 1 || startup.grant_count > 1 {
        return 2;
    }
    match thread_with_stack(settings_entry, startup as *const _ as u64, 128 * 1024) {
        Ok(worker) => i32::from(join(&worker).is_err()),
        Err(_) => 1,
    }
}
