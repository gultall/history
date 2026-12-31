#![no_std]

#[path = "lib/buffer.rs"]
mod buffer;
use buffer as storage;
mod checkbox;
mod clipboard_client;
mod clipboard_wire;
mod desktop;
mod desktop_client;
#[path = "lib/fs.rs"]
#[allow(dead_code)] // Welcome only reads the packaged tip file.
mod fs;
mod ui_dialogs;
#[path = "lib/ui_font.rs"]
#[allow(dead_code)] // Each payload uses the relevant shared entry points.
mod ui_font;

use desktop::*;
use desktop_client::{Client, Watchdog, WindowEvents};
use gultall_settings::{Personal, Settings, save_override, update_overrides};
use gultall_syscall as p;
use gultall_text::{Font, Surface};

const TIPS: &[u8] = b"/usr/share/welcome/tips.txt";
const PREFERENCES: &[u8] = b"welcome.jsonc";
const LEGACY_POSITION: &[u8] = b"welcome-position.jsonc";
const SUPPRESS: &str = "suppress";
const NEXT: &str = "next_tip";
const PAPER: u32 = 0x00fffce2;
const FACE: u32 = 0x001e242e;
const FOCUS: u32 = 0x009bc8ff;
const TEXT: u32 = 0x00edf1f5;

const PAPER_INK: u32 = 0x00181818;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Suppress,
    Close,
}

#[derive(Clone, Copy)]
struct View {
    width: usize,
    height: usize,
    checked: bool,
    focus: Control,
    pressed: Option<Control>,
    notice: Option<&'static str>,
}

impl View {
    fn control(self, control: Control) -> PixelRect {
        let width = self.width.min(76);
        let y = self.height.saturating_sub(34);
        match control {
            Control::Close => PixelRect {
                x: self.width.saturating_sub(width + 10),
                y,
                width,
                height: 24,
            },
            Control::Suppress if self.width >= 290 => PixelRect {
                x: 10,
                y,
                width: 194,
                height: 24,
            },
            Control::Suppress => PixelRect {
                x: 10,
                y: y.saturating_sub(24),
                width: self.width.saturating_sub(20),
                height: 24,
            },
        }
    }

    fn hit(self, position: u64) -> Option<Control> {
        let x = position as u32 as usize;
        let y = (position >> 32) as usize;
        [Control::Suppress, Control::Close].into_iter().find(|&id| {
            let r = self.control(id);
            x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height
        })
    }
}

struct Window {
    view: View,
    saved: bool,
    closed: bool,
    dirty: bool,
}

impl Window {
    fn activate(&mut self, control: Control) {
        match control {
            Control::Suppress => {
                self.view.checked = !self.view.checked;
                self.dirty = true;
            }
            Control::Close => self.closed = true,
        }
    }
}

impl WindowEvents for Window {
    fn closed(&self) -> bool {
        self.closed
    }

    fn event(&mut self, operation: u64, a: u64, b: u64) -> Result<()> {
        match operation {
            WINDOW_CONFIGURE
                if a > 0 && b > 0 && a.checked_mul(b).is_some_and(|n| n <= 4 * 1024 * 1024) =>
            {
                self.view.width = a as usize;
                self.view.height = b as usize;
                self.dirty = true;
            }
            WINDOW_CLOSE => self.closed = true,
            WINDOW_RESET => {
                self.view.pressed = None;
                self.dirty = true;
            }
            WINDOW_KEY if b == 1 => match a {
                1 => self.closed = true,
                15 => {
                    self.view.focus = match self.view.focus {
                        Control::Suppress => Control::Close,
                        Control::Close => Control::Suppress,
                    };
                    self.dirty = true;
                }
                28 => self.activate(Control::Close),
                57 => self.activate(self.view.focus),
                _ => {}
            },
            WINDOW_BUTTON if b as u32 == 272 => {
                let target = self.view.hit(a);
                if b >> 32 == 1 {
                    self.view.pressed = target;
                    if let Some(control) = target {
                        self.view.focus = control;
                    }
                } else if let Some(control) = self.view.pressed.take()
                    && target == Some(control)
                {
                    self.activate(control);
                }
                self.dirty = true;
            }
            _ => {}
        }
        Ok(())
    }
}

fn fill(pixels: &mut [u32], view: View, rect: PixelRect, color: u32) {
    let right = (rect.x + rect.width).min(view.width);
    if rect.x < right {
        for y in rect.y..(rect.y + rect.height).min(view.height) {
            pixels[y * view.width + rect.x..y * view.width + right].fill(color);
        }
    }
}

fn tip_text(surface: &mut Surface<'_>, font: &mut Font, view: View, tip: &str) -> Result<()> {
    let mut x = 22;
    let mut y = 80;
    let right = view.width as i64 - 22;
    let bottom = view.control(Control::Suppress).y as i64 - 22;
    for word in tip.split_whitespace() {
        let advance = font.measure(16, word)?.div_euclid(64);
        if x != 22 && x + advance > right {
            x = 22;
            y += 20;
        }
        if y >= bottom {
            break;
        }
        surface.draw_line(font, 16, (x, y), word, PAPER_INK)?;
        x += advance + 5;
    }
    Ok(())
}

fn paint(client: &Client<Window>, font: &mut Font, view: View, tip: &str) -> Result<()> {
    let size = view.width * view.height;
    let frame = Mapping::new(size * size_of::<u32>())?;
    // SAFETY: the exclusive local mapping is aligned and contains size u32s.
    let pixels = unsafe { core::slice::from_raw_parts_mut(frame.ptr.as_ptr().cast::<u32>(), size) };
    pixels.fill(FACE);
    let checkbox = view.control(Control::Suppress);
    let close = view.control(Control::Close);
    let height = checkbox.y.saturating_sub(66);
    fill(
        pixels,
        view,
        PixelRect {
            x: 10,
            y: 45,
            width: view.width.saturating_sub(20),
            height,
        },
        PAPER,
    );
    checkbox::draw(checkbox.x, checkbox.y + 4, view.checked, |rect, color| {
        fill(pixels, view, rect, color);
    });
    ui_font::Button {
        primary: true,
        focused: view.focus == Control::Close,
        pressed: view.pressed == Some(Control::Close),
        disabled: false,
    }
    .draw(pixels, (view.width, view.height), font, close, "Close")?;
    if view.focus == Control::Suppress {
        fill(
            pixels,
            view,
            PixelRect {
                x: checkbox.x + 3,
                y: checkbox.y + 21,
                width: checkbox.width.saturating_sub(6),
                height: 1,
            },
            FOCUS,
        );
    }
    let mut surface = Surface::new(pixels, view.width, view.height, view.width)?;
    surface.draw_line(font, 24, (12, 32), "Welcome to Gultall", TEXT)?;
    tip_text(&mut surface, font, view, tip)?;
    surface.draw_line(
        font,
        14,
        ((checkbox.x + 20) as i64, (checkbox.y + 16) as i64),
        "Don’t show Welcome again",
        TEXT,
    )?;
    client.present(view.width, view.height, |i| pixels[i])
}

fn nonempty_tips(text: &str) -> impl Iterator<Item = &str> {
    text.lines().map(str::trim).filter(|line| !line.is_empty())
}

fn tip_position(home: &[u8], count: usize, shown: Option<usize>) -> Result<Option<usize>> {
    use core::fmt::Write;
    let personal = Personal {
        home,
        keys: &[SUPPRESS, NEXT],
    };
    let mut selected = None;
    update_overrides(PREFERENCES, personal, |current, edit| {
        let inherited = match Settings::load(PREFERENCES, None) {
            Ok(file) => file.boolean(SUPPRESS)?,
            Err(-2) => None,
            Err(error) => return Err(error),
        };
        let suppressed = current.boolean(SUPPRESS)?.or(inherited).unwrap_or(false);
        let unified = current.unsigned(NEXT)?;
        let position = match unified {
            Some(position) => Some(position),
            None => load(
                LEGACY_POSITION,
                Personal {
                    home,
                    keys: &[NEXT],
                },
            )?
            .map(|file| file.unsigned(NEXT))
            .transpose()?
            .flatten(),
        };
        selected = (!suppressed).then(|| (position.unwrap_or(0) % count.max(1) as u64) as usize);
        let next = match (shown, selected, unified) {
            (Some(shown), Some(index), _) if count > 0 && shown == index => {
                Some(((index + 1) % count) as u64)
            }
            (_, _, None) => position,
            _ => None,
        };
        if let Some(next) = next {
            let mut bytes = Number {
                bytes: [0; 20],
                len: 0,
            };
            write!(bytes, "{next}").map_err(|_| -75)?;
            edit(NEXT, Some(&bytes.bytes[..bytes.len]))?;
        }
        Ok(())
    })?;
    Ok(selected)
}

struct Number {
    bytes: [u8; 20],
    len: usize,
}

impl core::fmt::Write for Number {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        let end = self.len + text.len();
        self.bytes
            .get_mut(self.len..end)
            .ok_or(core::fmt::Error)?
            .copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

fn load(name: &[u8], personal: Personal<'_>) -> Result<Option<Settings>> {
    match Settings::load(name, Some(personal)) {
        Ok(settings) => Ok(Some(settings)),
        Err(-2) => Ok(None),
        Err(error) => Err(error),
    }
}

fn run(startup: &p::Startup) -> Result<()> {
    let mut env = p::Environment::new();
    // SAFETY: entry validated this live kernel record, which the parent
    // keeps resident until this worker exits.
    unsafe { env.from_startup(startup) }?;
    let home = env.get(b"HOME")?.ok_or(-2)?;
    let preferences = Personal {
        home,
        keys: &[SUPPRESS],
    };
    let tips = fs::read_file(TIPS);
    let text = tips
        .as_ref()
        .ok()
        .and_then(|bytes| core::str::from_utf8(bytes).ok())
        .unwrap_or("");
    let count = nonempty_tips(text).count();
    let (selected, notice) = match tip_position(home, count, None) {
        Ok(Some(selected)) => (selected, None),
        Ok(None) => return Ok(()),
        Err(_) => {
            if load(PREFERENCES, preferences)
                .and_then(|file| file.map_or(Ok(None), |settings| settings.boolean(SUPPRESS)))
                == Ok(Some(true))
            {
                return Ok(());
            }
            (0, Some("Could not load or save Welcome preferences."))
        }
    };
    let tip = nonempty_tips(text)
        .nth(selected)
        .unwrap_or("No tips are available.");
    let directory = application_directory(startup)?;
    let watchdog = Watchdog::start()?;
    // SAFETY: native entry retains the validated startup environment.
    let mut font = unsafe { ui_font::from_startup(startup, 2 * 1024 * 1024, 256 * 1024) }?;
    let client = Client::connect(
        directory.0,
        Window {
            view: View {
                width: 426,
                height: 202,
                checked: false,
                focus: Control::Close,
                pressed: None,
                notice,
            },
            saved: false,
            closed: false,
            dirty: true,
        },
    )?;
    client.open_with_icon(b"Welcome", include_bytes!("../config/icons/welcome.png"))?;

    let mut advance = count > 0 && notice.is_none();
    let mut next_keepalive = 0;
    loop {
        watchdog.check()?;
        let now = p::monotonic_time();
        if now >= next_keepalive {
            client.keepalive(now)?;
            next_keepalive = now.saturating_add(IDLE_DEADLINE / 3);
        }
        let (view, dirty) = {
            let mut state = client.state.borrow_mut();
            if state.saved != state.view.checked {
                let value = if state.view.checked {
                    b"true" as &[u8]
                } else {
                    b"false"
                };
                if save_override(PREFERENCES, preferences, SUPPRESS, Some(value)).is_ok() {
                    state.saved = state.view.checked;
                    state.view.notice = None;
                } else {
                    state.view.checked = state.saved;
                    state.view.notice = Some("Could not save Welcome preference.");
                }
            }
            if state.closed {
                return Ok(());
            }
            (state.view, core::mem::take(&mut state.dirty))
        };
        if dirty {
            paint(&client, &mut font, view, tip)?;
            let notice = client.state.borrow_mut().view.notice.take();
            if let Some(detail) = notice {
                ui_dialogs::error_message(&client, &mut font, "Welcome", detail)?;
            }
            if core::mem::take(&mut advance) && tip_position(home, count, Some(selected)).is_err() {
                let mut state = client.state.borrow_mut();
                state.view.notice = Some("Could not save the tip position.");
                state.dirty = true;
            }
        } else {
            client.wait_event()?;
        }
    }
}

entry!(welcome_entry, worker);
extern "C" fn worker(startup: u64) -> ! {
    // SAFETY: entry owns the validated startup record until the worker exits.
    let result = run(unsafe { &*(startup as *const p::Startup) });
    let failed = !matches!(result, Ok(()) | Err(-125));
    if failed {
        let message = b"Welcome: could not open or render the session window\n";
        // SAFETY: this immutable literal is resident through the write.
        unsafe { p::standard_io(2, message.as_ptr() as u64, message.len() as u64) };
    }
    // SAFETY: run returned and its local resources have been released.
    unsafe { p::thread_exit(u64::from(failed)) }
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    match thread_with_stack(welcome_entry, startup as *const _ as u64, 128 * 1024) {
        // SAFETY: this owns a thread completion until the synchronous join.
        Ok(thread) => unsafe { p::thread_join(thread.0) as i32 },
        Err(_) => 1,
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    panic_log("Welcome", info)
}
