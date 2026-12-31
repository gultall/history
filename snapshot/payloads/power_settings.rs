//! Personal battery, brightness and lid preferences.
#![no_std]

#[path = "lib/buffer.rs"]
#[allow(dead_code)]
mod buffer;
mod desktop;
mod desktop_client;
use buffer as storage;
mod clipboard_client;
mod clipboard_wire;
mod ui_dialogs;
use ui_dialogs::dialog_paint;
#[path = "lib/fs.rs"]
#[allow(dead_code)]
mod fs;
#[path = "lib/panel_status.rs"]
mod panel_status;
#[path = "lib/system_report.rs"]
#[allow(dead_code)]
mod system_report;
#[path = "lib/ui_font.rs"]
#[allow(dead_code)]
mod ui_font;

use desktop::*;
use desktop_client::{Client, Watchdog, WindowEvents};
use dialog_paint::{BLUE, EDGE, FACE, INK, INSET, MUTED, Paint, contains, rect};
use gultall_settings::{jsonc, power_preferences::Preferences};
use gultall_syscall as p;

const SIZE: (usize, usize) = (398, 356);
const ICON: &[u8] = include_bytes!("../config/icons/power.png");
const SLIDER: PixelRect = rect(18, 144, 300, 24);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Percentage,
    Lid,
    Remember,
    Fixed,
    Slider,
    Clock,
    Flurry,
    Less,
    More,
    LockSaver,
}

impl Control {
    const ALL: [Self; 10] = [
        Self::Percentage,
        Self::Lid,
        Self::Remember,
        Self::Fixed,
        Self::Slider,
        Self::Clock,
        Self::Flurry,
        Self::Less,
        Self::More,
        Self::LockSaver,
    ];

    fn bounds(self) -> PixelRect {
        match self {
            Self::Percentage => rect(18, 12, 362, 23),
            Self::Lid => rect(18, 39, 362, 23),
            Self::Remember => rect(18, 96, 198, 27),
            Self::Fixed => rect(225, 96, 155, 27),
            Self::Slider => SLIDER,
            Self::Clock => rect(18, 229, 176, 27),
            Self::Flurry => rect(204, 229, 176, 27),
            Self::Less => rect(250, 266, 54, 26),
            Self::More => rect(325, 266, 54, 26),
            Self::LockSaver => rect(18, 307, 362, 24),
        }
    }
}

struct Dialog {
    options: Preferences,
    level: Option<u64>,
    size: (usize, usize),
    focus: Control,
    pressed: Option<Control>,
    pending: Option<Preferences>,
    preview: Option<u64>,
    commit_slider: bool,
    shift: u8,
    notice: &'static str,
    dirty: bool,
    closed: bool,
}

impl Dialog {
    fn enabled(&self, control: Control) -> bool {
        !matches!(
            control,
            Control::Remember | Control::Fixed | Control::Slider
        ) || self.level.is_some()
    }

    fn preview_at(&mut self, x: i32) {
        let offset = x
            .saturating_sub(SLIDER.x as i32)
            .clamp(0, SLIDER.width as i32 - 1) as u64;
        self.preview = Some(1 + offset * 9_999 / (SLIDER.width as u64 - 1));
    }

    fn save(&mut self, home: &[u8], options: Preferences) {
        if options != self.options {
            match options.save(home, self.options) {
                Ok(()) => {
                    self.options = options;
                    self.notice = "";
                }
                Err(_) => self.notice = "Could not save power preferences.",
            }
            self.dirty = true;
        }
    }

    // A compositor reply wait may dispatch multiple input events. Fold
    // them in arrival order, then persist the combined edit outside dispatch.
    fn activate(&mut self, control: Control) {
        let mut options = self.pending.unwrap_or(self.options);
        match control {
            Control::Percentage => options.show_percentage = !options.show_percentage,
            Control::Lid => options.lock_on_close = !options.lock_on_close,
            Control::Clock => options.saver.flurry = false,
            Control::Flurry => options.saver.flurry = true,
            Control::LockSaver => options.saver.lock = !options.saver.lock,
            Control::More => options.saver.minutes = options.saver.minutes.saturating_add(1),
            Control::Less => options.saver.minutes = options.saver.minutes.saturating_sub(1),
            Control::Remember => options.fixed = None,
            Control::Fixed if options.fixed.is_none() => options.fixed = self.level,
            _ => {}
        }
        self.pending = Some(options);
    }
}

impl WindowEvents for Dialog {
    fn closed(&self) -> bool {
        self.closed
    }

    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        match op {
            WINDOW_CLOSE | WINDOW_KEY if op == WINDOW_CLOSE || (a, b) == (1, 1) => {
                self.closed = true;
            }
            WINDOW_CONFIGURE
                if a > 0 && b > 0 && a.checked_mul(b).is_some_and(|n| n <= 4 * 1024 * 1024) =>
            {
                self.size = (a as usize, b as usize);
                self.dirty = true;
            }
            WINDOW_RESET => {
                self.commit_slider |= self.pressed == Some(Control::Slider);
                self.pressed = None;
                self.shift = 0;
            }
            WINDOW_KEY if matches!(a, 42 | 54) && b <= 1 => {
                let bit = if a == 42 { 1 } else { 2 };
                self.shift = (self.shift & !bit) | (b as u8 * bit);
            }
            WINDOW_KEY if a == 15 && b == 1 => {
                let current = self.focus as usize;
                let step = if self.shift == 0 {
                    1
                } else {
                    Control::ALL.len() - 1
                };
                for n in 1..=Control::ALL.len() {
                    let next = Control::ALL[(current + n * step) % Control::ALL.len()];
                    if self.enabled(next) {
                        self.focus = next;
                        break;
                    }
                }
                self.dirty = true;
            }
            WINDOW_KEY if matches!(a, 28 | 57 | 96) && b == 1 && self.enabled(self.focus) => {
                self.activate(self.focus);
            }
            WINDOW_KEY if matches!(a, 105 | 106) && b != 0 && self.focus == Control::Slider => {
                if let Some(level) = self.level {
                    self.preview = Some(if a == 105 {
                        level.saturating_sub(500).max(1)
                    } else {
                        (level + 500).min(10_000)
                    });
                    self.commit_slider = true;
                }
            }
            WINDOW_MOTION if self.pressed == Some(Control::Slider) => self.preview_at(a as i32),
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) => {
                let target = dialog_paint::point(a).and_then(|(x, y)| {
                    Control::ALL
                        .into_iter()
                        .find(|&control| self.enabled(control) && contains(control.bounds(), x, y))
                });
                if b >> 32 == 1 {
                    self.pressed = target;
                    if let Some(control) = target {
                        self.focus = control;
                        self.dirty = true;
                        if control == Control::Slider {
                            self.preview_at(a as i32);
                        }
                    }
                } else if let Some(pressed) = self.pressed.take() {
                    if pressed == Control::Slider {
                        self.preview_at(a as i32);
                        self.commit_slider = true;
                    } else if Some(pressed) == target {
                        self.activate(pressed);
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn draw(client: &Client<Dialog>, font: &mut gultall_text::Font) -> Result<()> {
    let state = client.state.borrow();
    let (width, height) = state.size;
    let frame = Mapping::new(width * height * 4)?;
    // SAFETY: this mapping is exclusively owned and holds width × height pixels.
    let pixels =
        unsafe { core::slice::from_raw_parts_mut(frame.ptr.as_ptr().cast(), width * height) };
    pixels.fill(FACE);
    let mut paint = Paint {
        pixels,
        size: state.size,
        font,
    };
    let saver = state.options.saver;
    paint.text(rect(18, 200, 350, 25), "Screen saver", INK)?;
    for (control, label, selected) in [
        (Control::Clock, "Moving clock", !saver.flurry),
        (Control::Flurry, "Flurry", saver.flurry),
        (Control::Less, "−", false),
        (Control::More, "+", false),
    ] {
        let r = control.bounds();
        paint.panel(r, if selected { BLUE } else { INSET });
        paint.text(rect(r.x + 14, r.y, r.width - 16, r.height), label, INK)?;
        if state.focus == control {
            paint.fill(rect(r.x + 3, r.y + 3, 3, r.height - 6), INK);
        }
    }
    paint.text(rect(18, 266, 86, 26), "Idle time", INK)?;
    if saver.minutes == 0 {
        paint.text(rect(106, 266, 126, 26), "Off", MUTED)?;
    } else {
        let mut buf = [b'0'; 5];
        let mut n = saver.minutes;
        let mut start = 5;
        while n > 0 {
            start -= 1;
            buf[start] += (n % 10) as u8;
            n /= 10;
        }
        paint.text(
            rect(106, 266, 56, 26),
            core::str::from_utf8(&buf[start..]).unwrap(),
            INK,
        )?;
        paint.text(
            rect(164, 266, 76, 26),
            if saver.minutes == 1 {
                "minute"
            } else {
                "minutes"
            },
            INK,
        )?;
    }
    for (control, title, checked) in [
        (
            Control::LockSaver,
            "Lock when screen saver starts",
            saver.lock,
        ),
        (
            Control::Percentage,
            "Show battery percentage",
            state.options.show_percentage,
        ),
        (
            Control::Lid,
            "Lock on lid close",
            state.options.lock_on_close,
        ),
    ] {
        let bounds = control.bounds();
        paint.panel(
            rect(bounds.x, bounds.y + 3, 17, 17),
            if state.focus == control { BLUE } else { INSET },
        );
        if checked {
            paint.text(rect(bounds.x + 3, bounds.y, 15, bounds.height), "✓", INK)?;
        }
        paint.text(
            rect(bounds.x + 26, bounds.y, bounds.width - 26, bounds.height),
            title,
            INK,
        )?;
    }
    paint.text(rect(18, 69, 362, 25), "Brightness at sign-in", INK)?;
    let has_panel = state.level.is_some();
    for (control, title, selected) in [
        (
            Control::Remember,
            "Remember last level",
            state.options.fixed.is_none(),
        ),
        (
            Control::Fixed,
            "Fixed sign-in level",
            state.options.fixed.is_some(),
        ),
    ] {
        let r = control.bounds();
        paint.action(r, title, selected, state.focus == control, has_panel)?;
    }
    if let Some(level) = state.level {
        let x = SLIDER.x + ((level - 1) * (SLIDER.width as u64 - 9) / 9_999) as usize;
        paint.panel(rect(SLIDER.x, SLIDER.y + 10, SLIDER.width, 6), INSET);
        paint.panel(
            rect(x, SLIDER.y + 4, 9, 18),
            if state.focus == Control::Slider {
                BLUE
            } else {
                EDGE
            },
        );
        percent(&mut paint, rect(328, 144, 50, 24), level)?;
        if let Some(fixed) = state.options.fixed {
            paint.text(rect(18, 174, 165, 20), "Fixed sign-in level", MUTED)?;
            percent(&mut paint, rect(185, 174, 55, 20), fixed)?;
        }
    } else {
        paint.text(
            rect(18, 144, 362, 24),
            "Built-in brightness control unavailable",
            MUTED,
        )?;
    }

    drop(state);
    client.present(width, height, |i| pixels[i])
}

fn percent(paint: &mut Paint<'_>, bounds: PixelRect, level: u64) -> Result<()> {
    let percent = level.div_ceil(100) as u8;
    let digits = [
        b'0' + percent / 100,
        b'0' + percent / 10 % 10,
        b'0' + percent % 10,
        b'%',
    ];
    let start = if percent == 100 {
        0
    } else if percent >= 10 {
        1
    } else {
        2
    };
    paint.text(bounds, core::str::from_utf8(&digits[start..]).unwrap(), INK)
}

fn run(startup: &p::Startup) -> Result<()> {
    let directory = application_directory(startup)?;
    let mut environment = p::Environment::new();
    // SAFETY: native entry retains the startup record until this worker exits.
    unsafe { environment.from_startup(startup) }?;
    let home = environment
        .get(b"HOME")?
        .filter(|home| !home.is_empty())
        .ok_or(-13)?;
    let mut font = ui_font::open(Some(home), 2 * 1024 * 1024, 256 * 1024)?;
    let watchdog = Watchdog::start()?;
    let options = Preferences::load(home);
    let client = Client::connect_fitted(
        directory.0,
        Dialog {
            options: options.unwrap_or_default(),
            level: panel_status::read().ok().flatten().map(|(level, _)| level),
            size: SIZE,
            focus: Control::Percentage,
            pressed: None,
            pending: None,
            preview: None,
            commit_slider: false,
            shift: 0,
            notice: if options.is_err() {
                "Could not load power preferences."
            } else {
                ""
            },
            dirty: true,
            closed: false,
        },
    )?;
    client.open_configured(b"Power", ICON, SIZE)?;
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
    let (mut keepalive, mut sample) = (0, 0);
    loop {
        watchdog.check()?;
        let now = p::monotonic_time();
        if now >= keepalive {
            client.keepalive(now)?;
            keepalive = now.saturating_add(IDLE_DEADLINE / 3);
        }
        let preview = {
            let mut state = client.state.borrow_mut();
            if let Some(options) = state.pending.take() {
                state.save(home, options);
            }
            if state.closed {
                return Ok(());
            }
            if !state.notice.is_empty() {
                let detail = core::mem::take(&mut state.notice);
                state.preview = None;
                state.commit_slider = false;
                drop(state);
                ui_dialogs::error_message(&client, &mut font, "Power", detail)?;
                continue;
            }
            state.preview.take()
        };
        if let Some(level) = preview {
            let update = client.request(PANEL_PREVIEW, level, 0);
            let mut state = client.state.borrow_mut();
            if update.is_ok() {
                state.notice = "";
                state.level = Some(level);
            } else {
                state.notice = "Could not adjust the built-in display.";
            }
            state.dirty = true;
        }
        {
            let mut state = client.state.borrow_mut();
            if let Some(options) = state.pending.take() {
                state.save(home, options);
            }
            if core::mem::take(&mut state.commit_slider)
                && state.notice.is_empty()
                && state.options.fixed.is_some()
            {
                let options = Preferences {
                    fixed: state.level,
                    ..state.options
                };
                state.save(home, options);
            }
            if !state.notice.is_empty() {
                continue;
            }
            if now >= sample && state.pressed != Some(Control::Slider) {
                sample = now.saturating_add(200_000_000);
                if let Ok(status) = panel_status::read() {
                    let level = status.map(|(level, _)| level);
                    state.dirty |= state.level != level;
                    state.level = level;
                }
            }
        }
        if core::mem::take(&mut client.state.borrow_mut().dirty) {
            match draw(&client, &mut font) {
                Err(STALE_CONFIGURE) => client.state.borrow_mut().dirty = true,
                result => result?,
            }
        }
        if !client.poll_event()? {
            sleep(20_000_000)?;
        }
    }
}

entry!(worker_entry, worker);
extern "C" fn worker(startup: u64) -> ! {
    // SAFETY: payload_main retains the startup record through join.
    let result = run(unsafe { &*(startup as *const p::Startup) });
    if result.is_err_and(|error| error != -125) {
        log(b"Power: window service failed\n");
    }
    // SAFETY: the worker has released all owned resources.
    unsafe { p::thread_exit(u64::from(result.is_err())) }
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    match thread_with_stack(worker_entry, startup as *const _ as u64, 128 * 1024) {
        // SAFETY: startup and the completion handle remain live through join.
        Ok(thread) => unsafe { p::thread_join(thread.0) as i32 },
        Err(_) => 1,
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    panic_log("Power", info)
}
