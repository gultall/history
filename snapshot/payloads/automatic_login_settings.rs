#![no_std]

//! Installed-machine automatic login. The signed-in session's init endpoint
//! owns authorization, target validation and durable publication.
#[path = "lib/buffer.rs"]
mod buffer;
mod desktop;
mod desktop_client;
use buffer as storage;
mod clipboard_client;
mod clipboard_wire;
mod ui_dialogs;
use ui_dialogs::dialog_paint;
#[path = "lib/secret.rs"]
mod secret;
#[path = "user_manager/service.rs"]
#[allow(dead_code)]
mod service;
#[path = "lib/ui_font.rs"]
#[allow(dead_code)]
mod ui_font;
#[path = "lib/user_manager_wire.rs"]
#[allow(dead_code)]
mod wire;

use buffer::Buffer;
use desktop::*;
use desktop_client::{Client, Watchdog, WindowEvents};
use dialog_paint::{Paint, contains, point, rect};
use gultall_syscall as p;
use gultall_text::Font;
use service::{Service, User};
use wire::{ADMIN, ENABLED, HOME, NEEDS_PASSWORD};

const EXTENT: (usize, usize) = (470, 344);
const ICON: &[u8] = include_bytes!("../config/icons/automatic-login.png");

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    List,
    Ok,
    Apply,
    Cancel,
}

const CONTROLS: [Control; 4] = [Control::List, Control::Ok, Control::Cancel, Control::Apply];

#[derive(Clone, Copy)]
enum Target {
    Off,
    Account(User),
    Unavailable(u32),
}

impl Target {
    fn id(self) -> Option<u32> {
        match self {
            Self::Off => None,
            Self::Account(user) => Some(user.ordinal()),
            Self::Unavailable(id) => Some(id),
        }
    }

    fn label(self) -> WindowTitle {
        match self {
            Self::Off => WindowTitle::with_prefix("Off", b""),
            Self::Account(user) => WindowTitle::with_prefix("", user.name()),
            Self::Unavailable(_) => WindowTitle::with_prefix("Unavailable account", b""),
        }
    }
}

struct Window {
    size: (usize, usize),
    targets: Buffer<Target>,
    base: usize,
    selected: usize,
    scroll: usize,
    focus: Control,
    pressed: Option<Control>,
    pending: Option<Control>,
    notice: &'static str,
    available: bool,
    dirty: bool,
    closed: bool,
}

impl Window {
    fn new() -> Self {
        Self {
            size: EXTENT,
            targets: Buffer::new(),
            base: 0,
            selected: 0,
            scroll: 0,
            focus: Control::List,
            pressed: None,
            pending: None,
            notice: "Loading settings…",
            available: false,
            dirty: true,
            closed: false,
        }
    }

    fn bounds(&self, control: Control) -> PixelRect {
        let (w, h) = self.size;
        match control {
            Control::List => rect(
                16,
                72,
                w.saturating_sub(32),
                h.saturating_sub(188) / 23 * 23 + 2,
            ),
            Control::Ok => dialog_paint::settings_buttons(self.size)[0],
            Control::Cancel => dialog_paint::settings_buttons(self.size)[1],
            Control::Apply => dialog_paint::settings_buttons(self.size)[2],
        }
    }

    fn rows(&self) -> usize {
        self.bounds(Control::List).height.saturating_sub(2) / 23
    }

    fn select(&mut self, index: usize) {
        self.selected = index;
        let rows = self.rows().max(1);
        self.scroll = self.scroll.min(index).max((index + 1).saturating_sub(rows));
    }

    fn activate(&mut self, control: Control) {
        match control {
            Control::Cancel => self.closed = true,
            Control::Apply | Control::Ok if self.available => self.pending = Some(control),
            Control::Ok => self.closed = true,
            _ => {}
        }
    }
}

impl WindowEvents for Window {
    fn closed(&self) -> bool {
        self.closed
    }

    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        match op {
            WINDOW_CONFIGURE
                if a != 0 && b != 0 && a.checked_mul(b).is_some_and(|n| n <= 4 * 1024 * 1024) =>
            {
                self.size = (a as usize, b as usize);
                self.pressed = None;
                self.select(self.selected);
            }
            WINDOW_CLOSE => self.closed = true,
            WINDOW_RESET => self.pressed = None,
            WINDOW_WHEEL
                if b as u32 == u32::from(p::REL_WHEEL)
                    && point(a)
                        .is_some_and(|(x, y)| contains(self.bounds(Control::List), x, y)) =>
            {
                let delta = (b >> 32) as i32 as isize;
                let last = self.targets.len().saturating_sub(self.rows().max(1));
                self.scroll = self.scroll.saturating_add_signed(-delta).min(last);
            }
            WINDOW_KEY if b == 1 => match a {
                1 => self.closed = true,
                15 => {
                    let i = CONTROLS
                        .iter()
                        .position(|&item| item == self.focus)
                        .unwrap();
                    self.focus = CONTROLS[(i + 1) % CONTROLS.len()];
                }
                28 => self.activate(if self.focus == Control::List {
                    Control::Ok
                } else {
                    self.focus
                }),
                57 => self.activate(self.focus),
                103 if self.focus == Control::List => self.select(self.selected.saturating_sub(1)),
                108 if self.focus == Control::List && !self.targets.is_empty() => {
                    self.select((self.selected + 1).min(self.targets.len() - 1));
                }
                _ => return Ok(()),
            },
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) => {
                let target = point(a).and_then(|(x, y)| {
                    CONTROLS
                        .into_iter()
                        .find(|&control| contains(self.bounds(control), x, y))
                });
                if b >> 32 == 1 {
                    self.pressed = target;
                    if let Some(control) = target {
                        self.focus = control;
                    }
                } else if let Some(control) = self.pressed.take()
                    && target == Some(control)
                {
                    if control == Control::List {
                        let y = point(a).unwrap().1;
                        let index = self.scroll + y.saturating_sub(self.bounds(control).y + 1) / 23;
                        if index < self.targets.len() {
                            self.select(index);
                        }
                    } else {
                        self.activate(control);
                    }
                }
            }
            _ => return Ok(()),
        }
        self.dirty = true;
        Ok(())
    }
}

fn draw(client: &Client<Window>, font: &mut Font) -> Result<()> {
    let view = client.state.borrow();
    let (w, h) = view.size;
    let frame = Mapping::new(w * h * 4)?;
    // SAFETY: the frame owns w*h aligned pixels.
    let pixels = unsafe { core::slice::from_raw_parts_mut(frame.ptr.as_ptr().cast(), w * h) };
    pixels.fill(dialog_paint::FACE);
    let mut paint = Paint {
        pixels,
        size: view.size,
        font,
    };
    let width = w.saturating_sub(32);
    paint.text(
        rect(16, 12, width, 24),
        "Machine setting",
        dialog_paint::INK,
    )?;
    paint.text(
        rect(16, 42, width, 24),
        "Sign in at startup as",
        dialog_paint::MUTED,
    )?;
    let list = view.bounds(Control::List);
    paint.panel(list, dialog_paint::INSET);
    for (row, &target) in view
        .targets
        .iter()
        .skip(view.scroll)
        .take(view.rows())
        .enumerate()
    {
        let y = list.y + 1 + row * 23;
        if view.scroll + row == view.selected {
            paint.fill(
                rect(list.x + 1, y, list.width.saturating_sub(2), 23),
                dialog_paint::BLUE,
            );
        }
        paint.path(
            rect(list.x + 8, y, list.width.saturating_sub(16), 23),
            target.label().text(),
            dialog_paint::INK,
        )?;
    }
    let y = list.y + list.height;
    if let Some(&current) = view.targets.get(view.base) {
        let label = WindowTitle::with_prefix("Saved selection: ", current.label().text());
        paint.path(rect(16, y, width, 22), label.text(), dialog_paint::MUTED)?;
    }
    paint.text(
        rect(16, y + 24, width, 22),
        "Anyone with physical access can use this account",
        dialog_paint::INK,
    )?;
    paint.text(
        rect(16, y + 44, width, 22),
        "after startup without entering its password.",
        dialog_paint::INK,
    )?;
    paint.text(
        rect(16, y + 67, width, 22),
        view.notice,
        dialog_paint::MUTED,
    )?;
    for (control, label) in [
        (Control::Ok, "OK"),
        (Control::Apply, "Apply"),
        (Control::Cancel, "Cancel"),
    ] {
        paint.action(
            view.bounds(control),
            label,
            control == Control::Ok,
            view.focus == control,
            control != Control::Apply || view.available && view.base != view.selected,
        )?;
    }
    if view.focus == Control::List {
        let focus = view.bounds(view.focus);
        paint.fill(
            rect(
                focus.x + 3,
                focus.y + focus.height.saturating_sub(3),
                focus.width.saturating_sub(6),
                1,
            ),
            0x009bc8ff,
        );
    }
    drop(view);
    client.present(w, h, |i| pixels[i])
}

fn load(
    service: &Service,
    progress: &mut dyn FnMut() -> Result<()>,
) -> Result<(Buffer<Target>, usize)> {
    let snapshot = service.snapshot(progress)?;
    if !snapshot.manage {
        return Err(-13);
    }
    let current = service.automatic_id(progress)?;
    let mut targets = Buffer::new();
    targets.reserve(snapshot.users.len().checked_add(2).ok_or(-75)?)?;
    targets.push(Target::Off);
    for &user in snapshot.users.iter() {
        if user.has(ENABLED) && user.has(HOME) && !user.has(ADMIN) && !user.has(NEEDS_PASSWORD) {
            targets.push(Target::Account(user));
        }
    }
    targets[1..].sort_unstable_by(|a, b| match (a, b) {
        (Target::Account(a), Target::Account(b)) => a.name().cmp(b.name()),
        _ => core::cmp::Ordering::Equal,
    });
    let selected = match targets.iter().position(|target| target.id() == current) {
        Some(index) => index,
        None => {
            targets.push(Target::Unavailable(current.ok_or(-74)?));
            targets.len() - 1
        }
    };
    Ok((targets, selected))
}

fn run(startup: &p::Startup) -> Result<()> {
    let directory = application_directory(startup)?;
    // SAFETY: the validated startup record stays live through the worker join.
    let mut font = unsafe { ui_font::from_startup(startup, 2 * 1024 * 1024, 256 * 1024) }?;
    let watchdog = Watchdog::start()?;
    let client = Client::connect_fitted(directory.0, Window::new())?;
    client.open_configured(b"Automatic Login", ICON, EXTENT)?;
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
    let mut pulse = || {
        watchdog.check()?;
        let now = p::monotonic_time();
        if now >= keepalive {
            client.keepalive(now)?;
            keepalive = now.saturating_add(IDLE_DEADLINE / 3);
        }
        Ok(())
    };
    let service = Service::new(directory.0);
    let loaded = match &service {
        Ok(service) => load(service, &mut pulse),
        Err(error) => Err(*error),
    };
    {
        let mut view = client.state.borrow_mut();
        match loaded {
            Ok((targets, selected)) => {
                view.targets = targets;
                view.base = selected;
                view.select(selected);
                view.available = true;
                view.notice = "Changes take effect at the next restart.";
            }
            Err(-13) => view.notice = "The owner or an authorized administrator can change this.",
            Err(_) => {
                view.notice = "";
                drop(view);
                ui_dialogs::error_message(
                    &client,
                    &mut font,
                    "Automatic Login",
                    "Could not read the installed sign-in settings.",
                )?;
            }
        }
    }
    loop {
        pulse()?;
        let (pending, dirty) = {
            let mut view = client.state.borrow_mut();
            if view.closed {
                return Ok(());
            }
            (
                view.pending.take().and_then(|action| {
                    view.targets
                        .get(view.selected)
                        .copied()
                        .map(|target| (action, target, view.selected, view.base))
                }),
                core::mem::take(&mut view.dirty),
            )
        };
        if let Some((action, target, selected, base)) = pending {
            let result = if selected == base {
                Ok(())
            } else if matches!(target, Target::Unavailable(_)) {
                Err(-2)
            } else {
                service
                    .as_ref()
                    .map_err(|&error| error)?
                    .save_automatic_id(target.id().unwrap_or(0), &mut pulse)
            };
            let mut view = client.state.borrow_mut();
            view.notice = match result {
                Ok(()) => {
                    view.base = selected;
                    view.closed = action == Control::Ok;
                    if selected == base {
                        "Changes take effect at the next restart."
                    } else {
                        "Saved. Changes take effect at the next restart."
                    }
                }
                Err(-13) => "Save denied by the account service.",
                Err(-2) => "Account unavailable. Choose another account or Off.",
                Err(-110) => "Save reply timed out. Reopen to check the setting.",
                Err(_) => "Could not save the automatic login setting.",
            };
            view.dirty = true;
            if result.is_err() {
                let detail = core::mem::take(&mut view.notice);
                drop(view);
                ui_dialogs::error_message(&client, &mut font, "Automatic Login", detail)?;
            }
        } else if dirty {
            match draw(&client, &mut font) {
                Err(STALE_CONFIGURE) => client.state.borrow_mut().dirty = true,
                result => result?,
            }
        } else {
            client.wait_event()?;
        }
    }
}

entry!(worker_entry, worker);
extern "C" fn worker(startup: u64) -> ! {
    // SAFETY: payload_main retains the validated record through the join.
    let result = run(unsafe { &*(startup as *const p::Startup) });
    if let Err(error) = result
        && error != -125
    {
        log(b"Automatic Login: window service failed\n");
    }
    // SAFETY: run released its owned resources.
    unsafe { p::thread_exit(u64::from(result.is_err())) }
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    match thread_with_stack(worker_entry, startup as *const _ as u64, 128 * 1024) {
        // SAFETY: the completion and startup record remain live through join.
        Ok(thread) => unsafe { p::thread_join(thread.0) as i32 },
        Err(_) => 1,
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    panic_log("Automatic Login", info)
}
