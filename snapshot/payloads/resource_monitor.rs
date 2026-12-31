#![no_std]

#[allow(dead_code)] // Unused menu comparison helpers are shared by other clients.
mod app_menu;
#[path = "lib/buffer.rs"]
#[allow(dead_code)]
mod buffer;
use buffer as storage;
#[path = "resource_monitor/battery.rs"]
mod battery;
mod clipboard_client;
mod clipboard_wire;
#[path = "resource_monitor/confirm.rs"]
mod confirm;
mod desktop;
mod desktop_client;
#[path = "lib/fs.rs"]
#[allow(dead_code)]
mod fs;
#[path = "resource_monitor/icons.rs"]
mod icons;
#[path = "lib/image.rs"]
#[allow(dead_code)]
mod image;
#[path = "../core/src/jsonc.rs"]
#[allow(dead_code)]
mod jsonc;
#[path = "resource_monitor/model.rs"]
mod model;
#[path = "resource_monitor/render.rs"]
mod render;
#[path = "lib/system_report.rs"]
mod system_report;
#[path = "lib/ui/tabs.rs"]
#[allow(dead_code)] // Fixed pages do not use the new-tab gesture.
mod tabs;
mod ui_dialogs;
#[path = "lib/ui_font.rs"]
#[allow(dead_code)]
mod ui_font;

use app_menu::{Input, Item, Menu, MenuBar, point};
use buffer::Buffer;
use core::fmt::Write;
use desktop::*;
use desktop_client::{Client, UploadError, Watchdog, WindowEvents};
use gultall_syscall as p;
use gultall_text::Font;
use model::{Model, Owner, REFRESH_NS};
use system_report::Text;

const TITLE: &[u8] = b"Resource Monitor";
const ICON: &[u8] = include_bytes!("../config/icons/resource-monitor.png");
const DEFAULT: (usize, usize) = (632, 368);
const MAX_PIXELS: usize = 4 * 1024 * 1024;
const TABS: [&str; 4] = ["Overview", "Processes", "Disk I/O", "Battery"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Overview,
    Processes,
    Disk,
    Battery,
}
impl Tab {
    const ALL: [Self; 4] = [Self::Overview, Self::Processes, Self::Disk, Self::Battery];
}

#[derive(Clone, Copy)]
enum Action {
    Exit,
    Tab(Tab),
}

const VIEW_ITEMS: &[Item<'static, Action>] = &[
    Item {
        icon: crate::app_menu::MenuIcon::Generic,
        label: "Overview",
        action: Some(Action::Tab(Tab::Overview)),
        shortcut: None,
    },
    Item {
        icon: crate::app_menu::MenuIcon::Generic,
        label: "Processes",
        action: Some(Action::Tab(Tab::Processes)),
        shortcut: None,
    },
    Item {
        icon: crate::app_menu::MenuIcon::Generic,
        label: "Disk I/O",
        action: Some(Action::Tab(Tab::Disk)),
        shortcut: None,
    },
    Item {
        icon: crate::app_menu::MenuIcon::Generic,
        label: "Battery",
        action: Some(Action::Tab(Tab::Battery)),
        shortcut: None,
    },
];

const BASE_MENUS: &[Menu<Action>] = &menus(VIEW_ITEMS.split_at(3).0);
const BATTERY_MENUS: &[Menu<Action>] = &menus(VIEW_ITEMS);

const fn menus(view_items: &'static [Item<'static, Action>]) -> [Menu<Action>; 2] {
    [
        crate::app_menu::application!(
            "Resource Monitor",
            crate::app_menu::metadata!(
                "Monitor system activity and running processes.",
                "../build/about-resource-monitor.rgba"
            ),
            Action::Exit,
        ),
        Menu {
            about: None,
            label: "View",
            parent: None,
            mnemonic: b'v',
            items: view_items,
        },
    ]
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Name,
    Pid,
    User,
    Cpu,
    Memory,
}
const COLUMNS: &[(&str, Sort)] = &[
    ("Name", Sort::Name),
    ("PID", Sort::Pid),
    ("User", Sort::User),
    ("CPU", Sort::Cpu),
    ("Memory", Sort::Memory),
];

struct Window {
    size: (usize, usize),
    tab: Tab,
    model: Model,
    icons: icons::Icons,
    menu: MenuBar,
    order: Buffer<usize>,
    sort: Sort,
    descending: bool,
    order_error: bool,
    all: bool,
    selection: Option<u64>,
    end_request: Option<confirm::Target>,
    top: usize,
    disk: usize,
    disk_top: usize,
    closed: bool,
    dirty: bool,
    notice: Text<80>,
}
impl Window {
    fn menus(&self) -> &'static [Menu<Action>] {
        if self.model.battery.present {
            BATTERY_MENUS
        } else {
            BASE_MENUS
        }
    }

    fn tab_count(&self) -> usize {
        3 + usize::from(self.model.battery.present)
    }

    fn new() -> Self {
        Self {
            size: DEFAULT,
            tab: Tab::Overview,
            model: Model::new(),
            icons: icons::Icons::load(),
            menu: MenuBar::new(),
            order: Buffer::new(),
            sort: Sort::Name,
            descending: false,
            order_error: false,
            all: false,
            selection: None,
            end_request: None,
            top: 0,
            disk: 0,
            disk_top: 0,
            closed: false,
            dirty: true,
            notice: Text::new(),
        }
    }

    fn tab(&mut self, tab: Tab) {
        self.tab = tab;
        self.notice = Text::new();
        self.dirty = true;
    }

    fn reorder(&mut self) {
        self.order.clear();
        self.order_error = self.order.reserve(self.model.processes.len()).is_err();
        if self.order_error {
            return;
        }
        for (i, process) in self.model.processes.iter().enumerate() {
            if self.all || process.owner == Owner::You {
                self.order.push(i);
            }
        }
        let rows = &self.model.processes;
        self.order.sort_unstable_by(|&a, &b| {
            let (a, b) = (&rows[a], &rows[b]);
            let order = match self.sort {
                Sort::Name => a.name.as_str().cmp(b.name.as_str()),
                Sort::Pid => a.pid.cmp(&b.pid),
                Sort::User => a.owner.cmp(&b.owner),
                Sort::Cpu => a.cpu.cmp(&b.cpu),
                Sort::Memory => a.resident.cmp(&b.resident),
            };
            (if self.descending {
                order.reverse()
            } else {
                order
            })
            .then(a.pid.cmp(&b.pid))
        });
        if self.selected().is_none() {
            self.selection = None;
        }
        self.top = self.top.min(
            self.order
                .len()
                .saturating_sub(render::process_rows(self.size.1)),
        );
    }

    fn selected(&self) -> Option<&model::Process> {
        let pid = self.selection?;
        self.order
            .iter()
            .map(|&index| &self.model.processes[index])
            .find(|p| p.pid == pid)
    }

    fn request_end(&mut self) {
        if self.end_request.is_some() {
            return;
        }
        let Some(row) = self.selected().filter(|p| p.end_dialog()) else {
            return;
        };
        self.end_request = Some(confirm::Target {
            pid: row.pid,
            name: row.name,
            context: row.termination_context,
        });
    }

    fn finish_end(&mut self, pid: u64, decision: Result<bool>) -> Option<&'static str> {
        self.notice = Text::new();
        let notice = match decision {
            Ok(false) => "",
            Ok(true) if self.closed => "",
            Ok(true) => match p::process_terminate(pid) {
                0 => "Termination requested",
                -116 => "Process has already exited",
                -13 => return Some("Permission denied."),
                _ => return Some("Termination request failed."),
            },
            Err(_) => return Some("Could not open or complete the confirmation dialog."),
        };
        let _ = self.notice.write_str(notice);
        self.dirty = true;
        None
    }

    fn sample(&mut self, now: u64) {
        let selected = self.model.disks.get(self.disk).map(|disk| disk.name);
        let battery_present = self.model.battery.present;
        self.model.sample(now);
        if battery_present != self.model.battery.present {
            self.menu = MenuBar::new();
            if self.tab == Tab::Battery && !self.model.battery.present {
                self.tab(Tab::Overview);
            }
        }
        let len = self.model.disks.len();
        self.disk = selected
            .and_then(|id| {
                self.model
                    .disks
                    .iter()
                    .position(|disk| disk.name.as_str() == id.as_str())
            })
            .unwrap_or_else(|| self.disk.min(len.saturating_sub(1)));
        let visible = render::disk_rows(self.size.1);
        self.disk_top = if len == 0 {
            0
        } else {
            self.disk_top
                .min(self.disk)
                .max((self.disk + 1).saturating_sub(visible.max(1)))
                .min(len.saturating_sub(visible))
        };
    }

    fn select(&mut self, row: usize) {
        if let Some(&index) = self.order.get(row) {
            let pid = self.model.processes[index].pid;
            if self.selection != Some(pid) {
                self.selection = Some(pid);
                self.notice = Text::new();
            }
        }
    }

    fn scroll(&mut self, delta: isize) {
        match self.tab {
            Tab::Processes => {
                self.top = self.top.saturating_add_signed(delta).min(
                    self.order
                        .len()
                        .saturating_sub(render::process_rows(self.size.1)),
                );
            }
            Tab::Disk => {
                self.disk_top = self.disk_top.saturating_add_signed(delta).min(
                    self.model
                        .disks
                        .len()
                        .saturating_sub(render::disk_rows(self.size.1)),
                );
            }
            Tab::Overview | Tab::Battery => {}
        }
        self.dirty = true;
    }

    fn key(&mut self, code: u64) {
        if code == 15 {
            self.tab(Tab::ALL[(self.tab as usize + 1) % self.tab_count()]);
        } else if self.tab == Tab::Processes {
            match code {
                103 | 108 if !self.order.is_empty() => {
                    let selected = self.selection.and_then(|pid| {
                        self.order
                            .iter()
                            .position(|&index| self.model.processes[index].pid == pid)
                    });
                    let offset = if code == 103 { -1 } else { 1 };
                    let index = selected
                        .map_or(self.top, |i| i.saturating_add_signed(offset))
                        .min(self.order.len() - 1);
                    self.select(index);
                    if index < self.top {
                        self.top = index;
                    }
                    let visible = render::process_rows(self.size.1);
                    if index >= self.top + visible {
                        self.top = (index + 1).saturating_sub(visible);
                    }
                    self.dirty = true;
                }
                104 => self.scroll(-(render::process_rows(self.size.1) as isize)),
                109 => self.scroll(render::process_rows(self.size.1) as isize),
                _ => {}
            }
        } else if self.tab == Tab::Disk && matches!(code, 103 | 108) && !self.model.disks.is_empty()
        {
            self.disk = self
                .disk
                .saturating_add_signed(if code == 103 { -1 } else { 1 })
                .min(self.model.disks.len() - 1);
            self.disk_top = self
                .disk_top
                .min(self.disk)
                .max((self.disk + 1).saturating_sub(render::disk_rows(self.size.1)));
            self.dirty = true;
        }
    }

    fn click(&mut self, x: usize, y: usize) {
        if x >= 12
            && y >= 27
            && let Some(i) = tabs::hit(100 * self.tab_count(), self.tab_count(), x - 12, y - 27)
        {
            self.tab(Tab::ALL[i]);
        } else if self.size.0 >= 405 && self.size.1 >= 300 {
            let (width, height) = self.size;
            if self.tab == Tab::Processes {
                if (render::TABLE..render::TABLE + render::ROW).contains(&y) {
                    if let Some((_, sort)) = render::columns(width)
                        .zip(COLUMNS)
                        .find_map(|((left, right), col)| (left <= x && x < right).then_some(col))
                    {
                        self.descending = if self.sort == *sort {
                            !self.descending
                        } else {
                            matches!(sort, Sort::Cpu | Sort::Memory)
                        };
                        self.sort = *sort;
                        self.reorder();
                    }
                } else if render::end_button(self.size).contains(x, y) {
                    self.request_end();
                } else if (height - 60..height - 30).contains(&y) {
                    if x < 220 {
                        self.all = !self.all;
                        self.reorder();
                    }
                } else if (render::TABLE + render::ROW..height - 88).contains(&y) {
                    let index = (y - render::TABLE - render::ROW) / render::ROW;
                    if x >= width - 25 && self.order.len() > render::process_rows(height) {
                        self.top = index.saturating_mul(
                            self.order
                                .len()
                                .saturating_sub(render::process_rows(height)),
                        ) / render::process_rows(height).max(1);
                    } else if index < render::process_rows(height) {
                        self.select(self.top + index);
                    }
                }
            } else if self.tab == Tab::Disk
                && (12..render::disk_side(width)).contains(&x)
                && (92..height - 32).contains(&y)
            {
                self.disk =
                    (self.disk_top + (y - 92) / 32).min(self.model.disks.len().saturating_sub(1));
            }
        }
        self.dirty = true;
    }
}

impl WindowEvents for Window {
    fn closed(&self) -> bool {
        self.closed
    }
    fn event(&mut self, operation: u64, a: u64, b: u64) -> Result<()> {
        let menus = self.menus();
        match self.menu.event(menus, self.size, operation, a, b) {
            Input::Action(action) => {
                match action {
                    Action::Exit => self.closed = true,
                    Action::Tab(tab) => self.tab(tab),
                }
                self.dirty = true;
                return Ok(());
            }
            Input::Consumed => {
                self.dirty = true;
                return Ok(());
            }
            Input::Pass => {}
        }
        match operation {
            WINDOW_CONFIGURE
                if a != 0 && b != 0 && a.checked_mul(b).is_some_and(|n| n <= MAX_PIXELS as u64) =>
            {
                self.size = (a as usize, b as usize);
                self.scroll(0);
            }
            WINDOW_CLOSE => self.closed = true,
            WINDOW_KEY if a == 111 && b == 1 && self.tab == Tab::Processes => {
                self.request_end();
            }
            WINDOW_KEY if matches!(b, 1 | 2) => self.key(a),
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) && b >> 32 == 1 => {
                if let Some((x, y)) = point(a) {
                    self.click(x, y);
                }
            }
            WINDOW_WHEEL if b as u32 == u32::from(p::REL_WHEEL) => {
                self.scroll(-((b >> 32) as i32 as isize) * 3);
            }
            _ => {}
        }
        Ok(())
    }
}

fn event_loop(client: &Client<Window>, watchdog: &Watchdog, font: &mut Font) -> Result<()> {
    let mut pixels = Buffer::<u32>::new();
    let mut next_sample = 0;
    let mut next_keepalive = 0;
    let mut next_disk_space = 0;
    let mut menu_sent = false;
    let mut reported = [false; 2];
    loop {
        watchdog.check()?;
        let now = p::monotonic_time();
        let mut window = client.state.borrow_mut();
        if window.closed {
            return Ok(());
        }
        if let Some(target) = window.end_request.take() {
            drop(window);
            let decision = confirm::show(client, font, &target);
            let mut window = client.state.borrow_mut();
            window.end_request = None;
            let error = window.finish_end(target.pid, decision);
            drop(window);
            if let Some(detail) = error {
                ui_dialogs::error_message(client, font, "Resource Monitor", detail)?;
            }
            continue;
        }
        if now >= next_sample {
            window.sample(now);
            next_sample = now.saturating_add(REFRESH_NS);
            window.dirty = true;
        }
        if window.tab == Tab::Disk && now >= next_disk_space {
            window.model.sample_volumes();
            next_disk_space = now.saturating_add(5 * REFRESH_NS);
            window.dirty = true;
        }
        if window.model.advance_processes() {
            window.reorder();
            window.dirty = true;
        }
        let menu = window.menu.is_open();
        let render = core::mem::take(&mut window.dirty);
        let (width, height) = window.size;
        let serial = client.configure_serial();
        if render {
            let count = width.checked_mul(height).ok_or(-75)?;
            if count != pixels.len() {
                pixels.clear();
                pixels.reserve(count)?;
                for _ in 0..count {
                    pixels.push(0);
                }
            }
            render::draw(&window, &mut pixels, font)?;
        }
        drop(window);
        if now >= next_keepalive {
            client.keepalive(now)?;
            next_keepalive = now.saturating_add(IDLE_DEADLINE / 3);
        }
        if menu_sent != menu {
            client.set_menu_state(menu)?;
            menu_sent = menu;
        }
        if render {
            // A menu request or the upload itself can deliver a newer configure.
            // Only publish pixels for the configure used to lay out the window.
            if client.configure_serial() != serial {
                continue;
            }
            match client.publish_image(width, height, |index| pixels[index]) {
                Ok(()) => {}
                Err(UploadError::Rejected(STALE_CONFIGURE)) => {
                    if client.configure_serial() == serial {
                        client.wait_event()?;
                    }
                    continue;
                }
                Err(error) => return Err(error.errno()),
            }
        }
        let failure = {
            let state = client.state.borrow();
            let failed = [
                state.model.process_error || state.order_error,
                state.model.disk_error,
            ];
            for i in 0..2 {
                reported[i] &= failed[i];
            }
            match state.tab {
                Tab::Processes if failed[0] && !reported[0] => {
                    reported[0] = true;
                    Some("Could not refresh the process list.")
                }
                Tab::Disk if failed[1] && !reported[1] => {
                    reported[1] = true;
                    Some("Could not refresh the disk reports.")
                }
                _ => None,
            }
        };
        if let Some(detail) = failure {
            ui_dialogs::error_message(client, font, "Resource Monitor", detail)?;
            continue;
        }
        let wait = {
            let window = client.state.borrow();
            !window.dirty && window.end_request.is_none()
        };
        if wait {
            client.wait_event()?;
        }
    }
}

fn run(startup: &p::Startup) -> Result<()> {
    let directory = application_directory(startup)?;
    let watchdog = Watchdog::start()?;
    let client = Client::connect_configured(directory.0, Window::new())?;
    // SAFETY: the entry worker retains the native startup environment.
    let mut font = unsafe { ui_font::from_startup(startup, 2 * 1024 * 1024, 256 * 1024) }?;
    client.open_configured(TITLE, ICON, DEFAULT)?;
    match event_loop(&client, &watchdog, &mut font) {
        Err(-125) if client.state.borrow().closed => Ok(()),
        result => result,
    }
}

entry!(resource_monitor_entry, monitor_worker);
extern "C" fn monitor_worker(startup: u64) -> ! {
    // SAFETY: entry retains the startup descriptor until the worker joins.
    let result = run(unsafe { &*(startup as *const p::Startup) });
    if let Err(error) = result {
        let mut detail = Text::<80>::new();
        let _ = writeln!(detail, "resource-monitor: {error}");
        log(detail.as_str().as_bytes());
    }
    // SAFETY: this worker has dropped the window and all owned application resources.
    unsafe { p::thread_exit(u64::from(result.is_err())) }
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    if startup.argc != 1 || startup.grant_count > 1 {
        return 2;
    }
    match thread_with_stack(
        resource_monitor_entry,
        startup as *const _ as u64,
        128 * 1024,
    ) {
        // SAFETY: wait owns a live join handle while startup is borrowed.
        Ok(handle) => unsafe { p::thread_join(handle.0) as i32 },
        Err(_) => 1,
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    panic_log("resource-monitor", info)
}
