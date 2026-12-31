#![no_std]

//! Local account administration client. Init owns authorization and commits.

#[allow(dead_code)]
mod app_menu;
#[path = "lib/buffer.rs"]
#[allow(dead_code)]
mod buffer;
use buffer as storage;
mod clipboard_client;
mod clipboard_wire;
mod desktop;
mod desktop_client;
#[path = "user_manager/dialogs.rs"]
mod dialogs;
#[allow(dead_code)]
mod path_field;
#[path = "lib/secret.rs"]
mod secret;
#[path = "user_manager/service.rs"]
mod service;
mod ui_dialogs;
use ui_dialogs::dialog_paint;
#[path = "lib/ui/text_field.rs"]
mod text_field;
#[path = "lib/ui_font.rs"]
#[allow(dead_code)]
mod ui_font;
#[path = "lib/user_manager_wire.rs"]
mod wire;

use app_menu::{Item, Menu, MenuBar, Shortcut};
use buffer::Buffer;
use core::fmt::Write;
use desktop::*;
use desktop_client::{Client, UploadError, Watchdog, WindowEvents};
use gultall_syscall as p;
use gultall_text::Font;
use service::{Id, Service, Snapshot, User};
use ui_dialogs::dialog_paint::{BLUE, INK, INSET, MUTED, Paint, contains, point, rect};
use wire::{ADMIN, ENABLED, OWNER};

const TITLE: &[u8] = b"User Manager";
const ICON: &[u8] = include_bytes!("../config/icons/user-manager.png");
const DEFAULT: (usize, usize) = (698, 428);
const ROW: usize = 29;
const BACK: u32 = 0x111d2d;
const STRIP: u32 = 0x223149;

#[derive(Clone, Copy)]
enum Action {
    New,
    Retire,
    Password,
    Properties,
    Tags,
    Refresh,
    ShowRetired,
    Exit,
}

const fn item(label: &'static str, action: Action) -> Item<'static, Action> {
    Item {
        icon: match action {
            Action::Properties => app_menu::MenuIcon::Information,
            _ => app_menu::MenuIcon::Generic,
        },
        label,
        action: Some(action),
        shortcut: None,
    }
}
const MENUS: &[Menu<Action>] = &[
    crate::app_menu::application!(
        "User Manager",
        crate::app_menu::metadata!(
            "Manage local accounts and tags.",
            "../build/about-user-manager.rgba"
        ),
        Action::Exit,
    ),
    Menu {
        about: None,
        label: "File",
        parent: None,
        mnemonic: b'f',
        items: &[Item {
            icon: crate::app_menu::MenuIcon::New,
            label: "New User…",
            action: Some(Action::New),
            shortcut: Some(Shortcut::ctrl(49, false, "Ctrl+N")),
        }],
    },
    Menu {
        about: None,
        label: "User",
        parent: None,
        mnemonic: b'u',
        items: &[
            item("Retire User…", Action::Retire),
            item("Change Password…", Action::Password),
            item("Properties…", Action::Properties),
            item("Edit Tags…", Action::Tags),
        ],
    },
    Menu {
        about: None,
        label: "View",
        parent: None,
        mnemonic: b'v',
        items: &[
            item("Refresh", Action::Refresh),
            item("Toggle Retired Accounts", Action::ShowRetired),
        ],
    },
];
const TOOLBAR: &[(Action, &str)] = &[
    (Action::New, "New User"),
    (Action::Retire, "Retire User"),
    (Action::Password, "Password"),
    (Action::Properties, "Properties"),
];

struct Window {
    size: (usize, usize),
    snapshot: Snapshot,
    account: u32,
    selected: Option<Id>,
    top: usize,
    tag_top: usize,
    retired: bool,
    menu: MenuBar,
    pending: Option<Action>,
    error: Option<i64>,
    closed: bool,
    dirty: bool,
}

impl Window {
    fn new(account: u32) -> Self {
        Self {
            size: DEFAULT,
            snapshot: Snapshot::empty(),
            account,
            selected: None,
            top: 0,
            tag_top: 0,
            retired: false,
            menu: MenuBar::new(),
            pending: None,
            error: None,
            closed: false,
            dirty: true,
        }
    }

    fn selected(&self) -> Option<&User> {
        self.snapshot
            .users
            .iter()
            .find(|user| Some(user.id()) == self.selected)
    }

    fn visible(&self) -> impl Iterator<Item = &User> {
        self.snapshot
            .users
            .iter()
            .filter(|user| self.retired || user.has(ENABLED | ADMIN))
    }

    fn update(&mut self, snapshot: Snapshot) {
        self.snapshot = snapshot;
        self.select(self.selected);
        self.dirty = true;
    }

    fn select(&mut self, id: Option<Id>) {
        self.selected = id
            .filter(|id| self.visible().any(|user| user.id() == *id))
            .or_else(|| {
                self.visible()
                    .find(|user| user.ordinal() == self.account)
                    .map(User::id)
            })
            .or_else(|| self.visible().next().map(User::id));
        self.tag_top = 0;
    }

    fn eligible(&self, action: Action) -> bool {
        let selected = self.selected();
        let mutable = selected.is_some_and(|user| user.has(ENABLED) && !user.has(ADMIN));
        let own = selected.is_some_and(|user| user.ordinal() == self.account && user.has(ENABLED));
        match action {
            Action::New => self.snapshot.manage,
            Action::Retire => {
                self.snapshot.manage
                    && mutable
                    && !own
                    && selected.is_some_and(|user| !user.has(OWNER))
            }
            Action::Password => {
                own || self.snapshot.manage
                    && mutable
                    && selected.is_some_and(|user| !user.has(OWNER))
            }
            Action::Properties => selected.is_some(),
            Action::Tags => self.snapshot.manage && mutable,
            _ => true,
        }
    }

    fn action(&mut self, action: Action) {
        if !self.eligible(action) {
            return;
        }
        match action {
            Action::Exit => self.closed = true,
            Action::ShowRetired => {
                self.retired = !self.retired;
                self.top = 0;
                self.select(self.selected);
            }
            action => self.pending = Some(action),
        }
    }

    fn rows(&self) -> usize {
        self.size.1.saturating_sub(120) / ROW
    }
    fn divider(&self) -> usize {
        (self.size.0 / 3).clamp(130, 250)
    }
    fn tool(&self, index: usize) -> PixelRect {
        let w = (self.size.0.saturating_sub(42) / 4).min(151);
        rect(10 + index * (w + 6), 32, w, 37)
    }
    fn tag_button(&self) -> PixelRect {
        rect(self.size.0.saturating_sub(119), 283, 99, 32)
    }
    fn tag_rows(&self) -> usize {
        self.size.1.saturating_sub(325) / ROW
    }

    fn click(&mut self, x: usize, y: usize) {
        if let Some((_, (action, _))) = TOOLBAR
            .iter()
            .enumerate()
            .find(|(index, _)| contains(self.tool(*index), x, y))
        {
            self.action(*action);
        } else if x < self.divider() && (111..111 + ROW * self.rows()).contains(&y) {
            let id = self.visible().nth(self.top + (y - 111) / ROW).map(User::id);
            if id.is_some() {
                self.select(id);
            }
        } else if contains(self.tag_button(), x, y) {
            self.action(Action::Tags);
        }
    }

    fn navigate(&mut self, delta: isize) {
        let current = self
            .visible()
            .position(|user| Some(user.id()) == self.selected)
            .unwrap_or(0);
        let next = current
            .saturating_add_signed(delta)
            .min(self.visible().count().saturating_sub(1));
        let id = self.visible().nth(next).map(User::id);
        self.select(id);
        self.top = self
            .top
            .min(next)
            .max((next + 1).saturating_sub(self.rows()));
    }

    fn draw(&self, paint: &mut Paint<'_>) -> Result<()> {
        let (w, h) = self.size;
        let left = self.divider();
        let right = left + 16;
        let content = w.saturating_sub(right + 18);
        paint.fill(rect(0, 0, w, h), BACK);
        paint.fill(rect(0, 25, w, 52), STRIP);
        for (index, &(action, label)) in TOOLBAR.iter().enumerate() {
            let r = self.tool(index);
            let enabled = self.eligible(action);
            dialogs::button(paint, r, "", enabled)?;
            dialogs::symbol(paint, r.x + 10, r.y + 6, 24, index);
            paint.text(
                rect(r.x + 42, r.y, r.width.saturating_sub(45), r.height),
                label,
                if enabled { INK } else { MUTED },
            )?;
        }
        paint.panel(
            rect(7, 81, left.saturating_sub(7), h.saturating_sub(113)),
            INSET,
        );
        paint.panel(
            rect(
                left + 6,
                81,
                w.saturating_sub(left + 13),
                h.saturating_sub(113),
            ),
            BACK,
        );
        paint.panel(rect(7, 81, left.saturating_sub(7), 31), STRIP);
        dialogs::symbol(paint, 15, 87, 23, 7);
        paint.chars_at(
            rect(44, 82, left.saturating_sub(46), 28),
            "Local users".chars(),
            INK,
            17,
        )?;
        for (index, user) in self.visible().skip(self.top).take(self.rows()).enumerate() {
            let y = 112 + index * ROW;
            if Some(user.id()) == self.selected {
                paint.panel(rect(11, y, left.saturating_sub(16), ROW - 1), BLUE);
            }
            dialogs::symbol(paint, 18, y + 4, 21, 4);
            paint.path(
                rect(46, y, left.saturating_sub(51), ROW),
                user.name(),
                if user.has(ENABLED) { INK } else { MUTED },
            )?;
        }
        if let Some(user) = self.selected() {
            dialogs::symbol(paint, right + 4, 99, 53, 4);
            paint.chars_at(
                rect(right + 68, 96, content.saturating_sub(68), 31),
                desktop::path_chars(user.name(), true),
                INK,
                23,
            )?;
            paint.text(
                rect(right + 68, 126, content.saturating_sub(68), 22),
                if user.has(ADMIN) {
                    "Built-in administrator"
                } else {
                    "Local user account"
                },
                MUTED,
            )?;
            paint.fill(rect(right, 157, content, 1), 0x8493a9);
            for (index, label) in ["Username", "Status", "Home directory"].iter().enumerate() {
                paint.text(rect(right, 167 + index * 24, 119, 23), label, MUTED)?;
            }
            paint.path(
                rect(right + 125, 167, content.saturating_sub(125), 23),
                user.name(),
                INK,
            )?;
            paint.text(
                rect(right + 125, 191, content.saturating_sub(125), 23),
                user.status(),
                INK,
            )?;
            dialogs::home(
                paint,
                rect(right + 125, 215, content.saturating_sub(125), 23),
                user,
            )?;
            paint.fill(rect(right, 250, content, 1), 0x8493a9);
            paint.chars_at(
                rect(right, 254, content, 24),
                "Assigned tags".chars(),
                INK,
                17,
            )?;
            let tag_width = content.saturating_sub(115);
            let tag_area = rect(right, 283, tag_width, h.saturating_sub(327));
            paint.panel(tag_area, INSET);
            let assigned = self
                .snapshot
                .tags
                .iter()
                .filter(|tag| self.snapshot.assigned(user.id(), tag.id()));
            if assigned.clone().next().is_none() {
                paint.text(
                    rect(right + 9, 286, tag_width.saturating_sub(16), 28),
                    "No tags assigned",
                    MUTED,
                )?;
            }
            for (index, tag) in assigned
                .skip(self.tag_top)
                .take(self.tag_rows())
                .enumerate()
            {
                let yy = 284 + index * ROW;
                dialogs::symbol(paint, right + 10, yy + 5, 17, 5);
                paint.path(
                    rect(right + 37, yy, tag_width.saturating_sub(42), ROW),
                    tag.name(),
                    INK,
                )?;
            }
            dialogs::button(
                paint,
                self.tag_button(),
                "Edit Tags…",
                self.eligible(Action::Tags),
            )?;
        } else {
            paint.text(
                rect(right, 95, content, 32),
                "No local account is available",
                MUTED,
            )?;
        }
        let retired = self
            .snapshot
            .users
            .iter()
            .filter(|user| !user.has(ENABLED | ADMIN))
            .count();
        let mut line = dialogs::Text::<110>::new();
        let _ = write!(
            line,
            "{} local accounts  •  {retired} retired",
            self.snapshot.users.len() - retired
        );
        paint.panel(rect(0, h.saturating_sub(29), w, 29), STRIP);
        paint.text(
            rect(12, h.saturating_sub(28), w.saturating_sub(124), 26),
            line.as_str(),
            INK,
        )?;
        paint.text(
            rect(w.saturating_sub(113), h.saturating_sub(28), 110, 26),
            "Local machine",
            INK,
        )?;
        Ok(())
    }
}

impl WindowEvents for Window {
    fn closed(&self) -> bool {
        self.closed
    }

    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        self.dirty = true;
        match self.menu.event(MENUS, self.size, op, a, b) {
            app_menu::Input::Action(action) => {
                self.action(action);
                return Ok(());
            }
            app_menu::Input::Consumed => return Ok(()),
            app_menu::Input::Pass => {}
        }
        match op {
            WINDOW_CONFIGURE
                if a != 0 && b != 0 && a.checked_mul(b).is_some_and(|n| n <= 4 * 1024 * 1024) =>
            {
                self.size = (a as usize, b as usize);
                self.top = self
                    .top
                    .min(self.visible().count().saturating_sub(self.rows()));
            }
            WINDOW_CLOSE => self.closed = true,
            WINDOW_BUTTON if b == (1 << 32) | u64::from(p::BTN_LEFT) => {
                if let Some((x, y)) = point(a) {
                    self.click(x, y);
                }
            }
            WINDOW_KEY if b == 1 => match a {
                28 => self.action(Action::Properties),
                63 => self.action(Action::Refresh),
                103 => self.navigate(-1),
                108 => self.navigate(1),
                111 => self.action(Action::Retire),
                _ => {}
            },
            WINDOW_WHEEL if b as u32 == u32::from(p::REL_WHEEL) => {
                let delta = -((b >> 32) as i32 as isize);
                if point(a).is_some_and(|(x, _)| x >= self.divider()) {
                    let count = self.selected().map_or(0, |user| {
                        self.snapshot
                            .tags
                            .iter()
                            .filter(|tag| self.snapshot.assigned(user.id(), tag.id()))
                            .count()
                    });
                    self.tag_top = self
                        .tag_top
                        .saturating_add_signed(delta)
                        .min(count.saturating_sub(self.tag_rows()));
                } else {
                    self.top = self
                        .top
                        .saturating_add_signed(delta)
                        .min(self.visible().count().saturating_sub(self.rows()));
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn event_loop(
    client: &Client<Window>,
    watchdog: &Watchdog,
    font: &mut Font,
    service: &Service,
) -> Result<()> {
    let mut pixels = Buffer::new();
    let mut keepalive = ui_dialogs::lease(client);
    let mut menu_sent = false;
    loop {
        watchdog.check()?;
        let mut window = client.state.borrow_mut();
        if window.closed {
            return Ok(());
        }
        if let Some(action) = window.pending.take() {
            drop(window);
            let result = dialogs::show(client, font, service, action);
            // Afterwards read the committed state, even when an earlier operation had partial effects.
            let fresh = service.snapshot(&mut keepalive);
            let mut window = client.state.borrow_mut();
            window.error = result.err().or_else(|| fresh.as_ref().err().copied());
            if let Ok(snapshot) = fresh {
                window.update(snapshot);
            }
            window.dirty = true;
            continue;
        }
        let menu = window.menu.is_open();
        let serial = client.configure_serial();
        let (w, h) = window.size;
        let redraw = core::mem::take(&mut window.dirty);
        if redraw {
            let count = w.checked_mul(h).ok_or(-75)?;
            if pixels.len() != count {
                pixels.clear();
                pixels.reserve(count)?;
                for _ in 0..count {
                    pixels.push(0);
                }
            }
            window.draw(&mut Paint {
                pixels: &mut pixels,
                size: (w, h),
                font,
            })?;
            window.menu.paint(MENUS, &mut pixels, w, h, font)?;
        }
        drop(window);
        keepalive()?;
        if menu_sent != menu {
            client.set_menu_state(menu)?;
            menu_sent = menu;
        }
        if redraw && client.configure_serial() == serial {
            match client.publish_image(w, h, |index| pixels[index]) {
                Ok(()) => {}
                Err(UploadError::Rejected(STALE_CONFIGURE)) => {
                    client.state.borrow_mut().dirty = true
                }
                Err(error) => return Err(error.errno()),
            }
        }
        let error = client.state.borrow_mut().error.take();
        if let Some(error) = error {
            ui_dialogs::error_message(client, font, "User Manager", dialogs::error_text(error))?;
            continue;
        }
        if !client.state.borrow().dirty {
            client.wait_event()?;
        }
    }
}

fn run(startup: &p::Startup) -> Result<()> {
    let directory = application_directory(startup)?;
    let identity = p::LoginDesc {
        size: size_of::<p::LoginDesc>() as u64,
        version: 1,
        operation: p::LOGIN_SELF_ACCOUNT,
        ..p::LoginDesc::default()
    };
    // SAFETY: this operation only reads the resident descriptor.
    let account = status(unsafe { p::login_control(&identity) })? as u32;
    let service = Service::new(directory.0)?;
    let watchdog = Watchdog::start()?;
    let client = Client::connect_fitted(directory.0, Window::new(account))?;
    // SAFETY: the entry retains the startup environment until the worker joins.
    let mut font = unsafe { ui_font::from_startup(startup, 2 * 1024 * 1024, 256 * 1024) }?;
    client.open_configured(TITLE, ICON, DEFAULT)?;
    match service.snapshot(&mut ui_dialogs::lease(&client)) {
        Ok(snapshot) => client.state.borrow_mut().update(snapshot),
        Err(error) => client.state.borrow_mut().error = Some(error),
    }
    match event_loop(&client, &watchdog, &mut font, &service) {
        Err(-125) if client.state.borrow().closed => Ok(()),
        result => result,
    }
}

entry!(user_manager_entry, worker);
extern "C" fn worker(startup: u64) -> ! {
    // SAFETY: the startup descriptor is resident until the worker joins.
    let result = run(unsafe { &*(startup as *const p::Startup) });
    if let Err(error) = result {
        let mut text = dialogs::Text::<80>::new();
        let _ = write!(text, "user-manager: {error}");
        log(text.as_str().as_bytes());
    }
    // SAFETY: the worker has already released all resources owned by run.
    unsafe { p::thread_exit(u64::from(result.is_err())) }
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    if startup.argc != 1 || startup.grant_count > 1 {
        return 2;
    }
    match thread_with_stack(user_manager_entry, startup as *const _ as u64, 128 * 1024) {
        // SAFETY: entry keeps startup live until the worker returns.
        Ok(handle) => unsafe { p::thread_join(handle.0) as i32 },
        Err(_) => 1,
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    panic_log("user-manager", info)
}
