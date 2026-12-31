//! Personal clipboard history capacity.
#![no_std]

mod clipboard_client;
mod clipboard_wire;
mod desktop;
mod desktop_client;
#[path = "lib/buffer.rs"]
mod storage;
use storage as buffer;
mod path_field;
mod ui_dialogs;
use ui_dialogs::{dialog_paint, textbox};
#[path = "lib/ui/text_field.rs"]
mod text_field;
#[path = "lib/ui_font.rs"]
#[allow(dead_code)]
mod ui_font;

use clipboard_client::{Action, Job, Response};
use core::fmt::Write;
use desktop::*;
use desktop_client::{Client, Watchdog, WindowEvents};
use gultall_syscall as p;
use gultall_text::{Font, Surface};
use path_field::Field;

const SIZE: (usize, usize) = (376, 120);
const ICON: &[u8] = include_bytes!("../config/icons/appearance.png");
const INK: u32 = 0xeaf0f8;
const FIELD: PixelRect = PixelRect {
    x: 140,
    y: 15,
    width: 118,
    height: 26,
};
const APPLY: PixelRect = PixelRect {
    x: 270,
    y: 15,
    width: 88,
    height: 26,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Field,
    Apply,
}

struct Window {
    size: (usize, usize),
    count: Field,
    textbox: textbox::Input,
    focus: Control,
    pressed: bool,
    locks: u64,
    ready: bool,
    apply: Option<u64>,
    status: &'static str,
    error: Option<&'static str>,
    dirty: bool,
    closed: bool,
}

impl Window {
    fn submit(&mut self) {
        self.apply = core::str::from_utf8(&self.count.bytes)
            .ok()
            .and_then(|text| text.parse::<u64>().ok())
            .filter(|&n| n != 0);
        self.status = if self.apply.is_some() {
            "Saving…"
        } else {
            self.error = Some("Enter a positive entry count.");
            ""
        };
    }

    fn count(&mut self, count: u64) -> Result<()> {
        struct Digits {
            data: [u8; 20],
            len: usize,
        }
        impl Write for Digits {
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
        let mut digits = Digits {
            data: [0; 20],
            len: 0,
        };
        write!(digits, "{count}").map_err(|_| -75)?;
        self.count
            .replace(0..self.count.bytes.len(), &digits.data[..digits.len], 20)?;
        self.count.select_all();
        self.ready = true;
        Ok(())
    }
}

impl WindowEvents for Window {
    fn closed(&self) -> bool {
        self.closed
    }

    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        if op == textbox::COMPLETED
            || textbox::Host::text_event(self, op, a, b, self.ready && self.focus == Control::Field)
        {
            self.dirty = true;
            return Ok(());
        }
        let (shift, ctrl) = self.textbox.shift_ctrl();
        if self.ready
            && self
                .count
                .pointer_event(FIELD, 7, self.focus == Control::Field && shift, (op, a, b))
        {
            self.focus = Control::Field;
            if textbox::Input::context_press(op, b) {
                textbox::Host::open_text_menu(self, a, self.size);
            }
            self.dirty = true;
            return Ok(());
        }
        match op {
            WINDOW_CLOSE => self.closed = true,
            WINDOW_CONFIGURE
                if a > 0 && b > 0 && a.checked_mul(b).is_some_and(|n| n <= 4 * 1024 * 1024) =>
            {
                self.size = (a as usize, b as usize);
                self.pressed = false;
            }
            WINDOW_RESET => {
                self.pressed = false;
                self.locks = b & 3;
            }
            WINDOW_LOCK_STATE => self.locks = a & 3,
            WINDOW_KEY if b == 1 && a == 1 => self.closed = true,
            WINDOW_KEY if b != 0 && self.ready => match a {
                15 if b == 1 => {
                    self.focus = if self.focus == Control::Field {
                        Control::Apply
                    } else {
                        Control::Field
                    }
                }
                28 | 96 if b == 1 => self.submit(),
                57 if b == 1 && self.focus == Control::Apply => self.submit(),
                _ if self.focus == Control::Field
                    && self.count.digits(a, shift, ctrl, self.locks, 20).is_err() =>
                {
                    self.error = Some("Entry count is too long.");
                }
                _ => {}
            },
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) && self.ready => {
                let inside =
                    (270..358).contains(&(a as i32)) && (15..41).contains(&((a >> 32) as i32));
                if b >> 32 == 1 {
                    self.pressed = inside;
                    if inside {
                        self.focus = Control::Apply;
                    }
                } else if core::mem::take(&mut self.pressed) && inside {
                    self.submit();
                }
            }
            _ => return Ok(()),
        }
        self.dirty = true;
        Ok(())
    }
}

impl textbox::Host for Window {
    fn clipboard_input(&mut self) -> &mut textbox::Input {
        &mut self.textbox
    }
    fn text_selection(&self) -> Option<(&[u8], usize)> {
        (self.ready && self.focus == Control::Field)
            .then(|| (&self.count.bytes[self.count.selection()], 20))
    }
    fn text_replace(&mut self, text: &[u8]) -> Result<()> {
        if !text.iter().all(u8::is_ascii_digit) {
            return Err(-22);
        }
        self.count.apply_clipboard(text, 20)
    }
    fn text_select_all(&mut self) {
        self.count.select_all();
    }
    fn text_finished(&mut self, result: Result<()>) {
        if result.is_err() {
            self.error = Some("Clipboard action failed. Enter a positive count.");
        }
        self.dirty = true;
    }
}

fn draw(state: &Window, pixels: &mut [u32], font: &mut Font) -> Result<()> {
    let (w, h) = state.size;
    pixels.fill(0x1e242e);
    text_field::draw(
        &mut dialog_paint::Paint {
            pixels,
            size: state.size,
            font,
        },
        &state.count,
        FIELD,
        state.ready && state.focus == Control::Field,
    )?;
    ui_font::Button {
        primary: true,
        focused: state.focus == Control::Apply,
        disabled: !state.ready,
        ..Default::default()
    }
    .draw(pixels, state.size, font, APPLY, "Apply")?;
    let mut surface = Surface::new(pixels, w, h, w)?;
    surface.draw_line(font, 14, (16, 33), "History entries", INK)?;
    surface.draw_line(font, 14, (16, 72), state.status, INK)?;
    state.textbox.draw(pixels, state.size, font)
}

fn run(startup: &p::Startup) -> Result<()> {
    let session = application_directory(startup)?;
    let watchdog = Watchdog::start()?;
    let client = Client::connect_with_locks(
        session.0,
        Window {
            size: SIZE,
            count: Field::new(b"")?,
            textbox: Default::default(),
            focus: Control::Field,
            pressed: false,
            locks: 0,
            ready: false,
            apply: None,
            status: "Loading…",
            error: None,
            dirty: true,
            closed: false,
        },
    )?;
    // SAFETY: the native entry retains the validated startup record through join.
    let mut font = unsafe { ui_font::from_startup(startup, 2 * 1024 * 1024, 256 * 1024) }?;
    client.open_with_icon(b"Clipboard Preferences", ICON)?;
    let managed = client.updates.as_ref().ok_or(-5)?.0;
    let start = |action| Job::start(managed, client.event_sender(), action);
    let mut job = Some(start(Action::GetCount)?);
    let mut clipboard = None;
    let mut keepalive = 0;
    loop {
        watchdog.check()?;
        let now = p::monotonic_time();
        if now >= keepalive {
            client.keepalive(now)?;
            keepalive = now.saturating_add(IDLE_DEADLINE / 3);
        }
        if job.is_none() {
            textbox::step(&client, &mut clipboard);
        }
        let mut state = client.state.borrow_mut();
        if state.closed {
            break;
        }
        if job.as_ref().is_some_and(Job::ready) {
            let result = job.take().unwrap().finish();
            state.status = match result {
                Ok(Response::Count(n)) => {
                    state.count(n)?;
                    ""
                }
                Ok(Response::Committed) => "Saved.",
                Err(-13) => "Clipboard is unavailable during the trusted handoff.",
                _ => {
                    state.error = Some("Could not load or save the entry count.");
                    ""
                }
            };
            state.dirty = true;
        }
        if job.is_none()
            && clipboard.is_none()
            && let Some(count) = state.apply.take()
        {
            match start(Action::Resize(count)) {
                Ok(pending) => job = Some(pending),
                Err(_) => {
                    state.error = Some("Could not start the settings request.");
                    state.dirty = true;
                }
            }
        }
        if core::mem::take(&mut state.dirty) {
            let (w, h) = state.size;
            let map = Mapping::new(w * h * 4)?;
            // SAFETY: this private aligned mapping covers the validated surface.
            let pixels =
                unsafe { core::slice::from_raw_parts_mut(map.ptr.cast::<u32>().as_ptr(), w * h) };
            draw(&state, pixels, &mut font)?;
            drop(state);
            match client.present(w, h, |i| pixels[i]) {
                Err(-22) if client.state.borrow().size != (w, h) => continue,
                result => result?,
            }
        } else {
            drop(state);
            client.wait_event()?;
            continue;
        }
        let detail = client.state.borrow_mut().error.take();
        if let Some(detail) = detail {
            client.state.borrow_mut().status = "";
            ui_dialogs::error_message(&client, &mut font, "Clipboard Settings", detail)?;
        }
    }
    Ok(())
}
entry!(window_entry, window_main);
extern "C" fn window_main(startup: u64) -> ! {
    // SAFETY: the caller retains the validated startup record until join.
    let result = run(unsafe { &*(startup as *const p::Startup) });
    // SAFETY: the window and its workers have already retired.
    unsafe { p::thread_exit(u64::from(result.is_err())) }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    panic_log("clipboard-preferences", info)
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    if startup.argc != 1 || startup.grant_count > 1 {
        return 2;
    }
    match thread_with_stack(window_entry, startup as *const _ as u64, 128 * 1024) {
        // SAFETY: the completion and startup remain valid throughout join.
        Ok(completion) => unsafe { p::thread_join(completion.0) as i32 },
        Err(_) => 1,
    }
}
