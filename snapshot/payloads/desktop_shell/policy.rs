//! Desktop shell policy for Menu, Quick Launch, and application launch.

use super::{
    desktop_geometry::{Point, Rect},
    launcher_catalog::{Catalog, CatalogRef, Descriptor, ICON_SIDE},
    storage::Buffer,
};
use crate::control_panel_entries::{CONTROL_PANEL, ENTRIES};
use crate::desktop::{Result, spawn_application};
use core::sync::atomic::{AtomicBool, Ordering};
use gultall_syscall as p;

pub(super) const TASKBAR: i32 = 44;
pub(super) const MENU_WIDTH: i32 = 108;
const PANEL: i32 = 224;
const CASCADE: i32 = 192;
pub(super) const FIND_LABEL: &[u8] = b"Files or Folders...";
const ROW: i32 = 29;
const QUICK_WIDTH: i32 = ICON_SIDE as i32 + 10;
const TASK_WIDTH: i32 = 148;
const CLOCK_WIDTH: i32 = 110;
const TRAY_WIDTH: i32 = 26;
const BATTERY_WIDTH: i32 = 65;
pub(super) const BATTERY_ICON_SLOT: i32 = 36;

/// The painter and hit testing use the same layout. Buttons divide available
/// width evenly when crowded, in connection-slot order independent of z-order.
#[derive(Clone, Copy)]
pub(super) struct Taskbar {
    top: i32,
    status_start: i32,
    clock: Rect,
    battery: Rect,
    count: usize,
    pub menu_width: i32,
    pub quick_count: usize,
    pub tray_count: usize,
}

#[derive(Clone, Copy)]
pub(super) enum BatteryDisplay {
    Hidden,
    Icon,
    Percentage,
}

impl Taskbar {
    pub fn new(
        width: i32,
        top: i32,
        count: usize,
        pins: usize,
        menu_width: i32,
        tray: usize,
        power: BatteryDisplay,
    ) -> Self {
        let clock_width = if width - menu_width >= CLOCK_WIDTH + 10 {
            CLOCK_WIDTH
        } else {
            0
        };
        let clock_start = width - clock_width;
        let status_width = clock_start - menu_width - 10;
        let battery_width = match (power, status_width) {
            (BatteryDisplay::Percentage, n) if n >= BATTERY_WIDTH => BATTERY_WIDTH,
            (BatteryDisplay::Icon | BatteryDisplay::Percentage, n) if n >= BATTERY_ICON_SLOT => {
                BATTERY_ICON_SLOT
            }
            _ => 0,
        };
        let tray_end = clock_start - battery_width;
        let tray_count =
            tray.min(((tray_end - menu_width - 10).max(0) / (2 * TRAY_WIDTH)) as usize);
        let status_start = tray_end - tray_count as i32 * TRAY_WIDTH;
        let available = if status_start > menu_width {
            (status_start - menu_width) as usize
        } else {
            0
        };
        let visible = available / (2 * QUICK_WIDTH as usize);
        Self {
            top,
            status_start,
            clock: Rect::new(clock_start, top + 6, clock_width, TASKBAR - 12),
            battery: Rect::new(tray_end, top + 5, battery_width, TASKBAR - 10),
            count,
            menu_width,
            quick_count: if pins < visible { pins } else { visible },
            tray_count,
        }
    }

    pub fn clock(self) -> Rect {
        self.clock
    }

    pub(super) fn battery(self) -> Rect {
        self.battery
    }

    pub(super) fn status_divider(self) -> Option<i32> {
        (self.tray_count != 0 || !self.battery.empty()).then_some(self.status_start)
    }

    pub fn tray(self, ordinal: usize) -> Rect {
        Rect::new(
            self.status_start + ordinal as i32 * TRAY_WIDTH,
            self.top + 5,
            TRAY_WIDTH,
            TASKBAR - 10,
        )
    }

    pub fn tray_span(self) -> (i32, i32) {
        (self.status_start, self.battery.x)
    }

    pub fn quick(self, ordinal: usize) -> Rect {
        Rect::new(
            self.menu_width + 5 + ordinal as i32 * QUICK_WIDTH,
            self.top + 5,
            QUICK_WIDTH,
            TASKBAR - 10,
        )
    }

    pub fn task_start(self) -> i32 {
        self.menu_width + self.quick_count as i32 * QUICK_WIDTH + 10
    }

    pub fn task_span(self) -> (i32, i32) {
        if self.count == 0 {
            return (self.status_start, self.status_start);
        }
        let start = self.task_start().min(self.status_start);
        let available = (self.status_start - start) as usize;
        let span = available.min(self.count.saturating_mul(TASK_WIDTH as usize));
        (start, start + span as i32)
    }

    pub fn button(self, ordinal: usize) -> Rect {
        let (start, end) = self.task_span();
        crate::shell_protocol::task_button(start, end, self.top, TASKBAR, self.count, ordinal)
    }
}

const POWER_ITEMS: &[(&[u8], u64)] = &[
    (b"Shutdown", p::POWER_SHUTDOWN),
    (b"Restart", p::POWER_REBOOT),
];
pub(super) const LOG_OUT: u64 = 0;
const SESSION_ITEMS: &[(&[u8], u64)] = &[("Shut Down…".as_bytes(), p::POWER_SHUTDOWN)];
static AUTHENTICATED: AtomicBool = AtomicBool::new(false);

pub(super) fn set_authenticated() {
    AUTHENTICATED.store(true, Ordering::Release);
}

pub(super) fn authenticated() -> bool {
    AUTHENTICATED.load(Ordering::Acquire)
}

pub(super) fn actions() -> &'static [(&'static [u8], u64)] {
    if authenticated() {
        SESSION_ITEMS
    } else {
        POWER_ITEMS
    }
}

pub(super) fn launch(
    directory: u64,
    power: u64,
    app: &Descriptor,
    environment: &p::Environment,
) -> Result<()> {
    let path = app.executable().ok_or(-22)?;
    let arguments = app.argv()?;
    let grants = [
        p::Attachment {
            handle: directory,
            rights: p::LOOKUP,
        },
        p::Attachment {
            handle: power,
            rights: p::SEND,
        },
    ];
    let grant_count = match path {
        b"/bin/terminal" if power != 0 => 2,
        b"/bin/terminal" | b"/bin/editor" if power == 0 => 0,
        _ => 1,
    };
    spawn_application(path, &arguments, &grants[..grant_count], environment)
}

pub(super) fn launch_builtin(
    directory: u64,
    path: &[u8],
    environment: &p::Environment,
) -> Result<()> {
    launch_builtin_args(directory, path, &[], environment)
}

pub(super) fn launch_builtin_args(
    directory: u64,
    path: &[u8],
    extra: &[&[u8]],
    environment: &p::Environment,
) -> Result<()> {
    let name = path.strip_prefix(b"/bin/").ok_or(-22)?;
    let mut arguments = Buffer::new();
    arguments.reserve(1 + extra.len())?;
    for argument in core::iter::once(name).chain(extra.iter().copied()) {
        arguments.push(p::Arg {
            address: argument.as_ptr() as u64,
            bytes: argument.len() as u64,
        });
    }
    let grants = [p::Attachment {
        handle: directory,
        rights: p::LOOKUP,
    }];
    spawn_application(path, &arguments, &grants, environment)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Item {
    Search,
    Programs,
    Find,
    FindFiles,
    Settings,
    ControlPanel,
    Clipboard,
    Action(usize),
    App(usize),
    Pin(usize, bool),
}

pub(super) const SETTINGS_ITEMS: [(Item, &[u8]); 2] = [
    (Item::ControlPanel, b"Control Panel"),
    (Item::Clipboard, b"Clipboard"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Request {
    ControlPanel,
    Appearance,
    Clipboard,
    FindFiles,
    Screenshot,
    DateTime,
    Launch(usize),
    SetPin { index: usize, pinned: bool },
    Action(usize),
}

impl Request {
    fn label(self, catalog: Option<&Catalog>) -> Result<&[u8]> {
        match self {
            Self::ControlPanel => Ok(b"Control Panel"),
            Self::Appearance => Ok(b"Appearance"),
            Self::Clipboard => Ok(b"Clipboard"),
            Self::FindFiles => Ok(FIND_LABEL),
            Self::Screenshot => Ok(crate::screenshot::LABEL),
            Self::DateTime => Ok(b"Date and Time Settings"),
            Self::Launch(index) | Self::SetPin { index, .. } => catalog
                .and_then(|catalog| catalog.apps.get(index))
                .map(|app| app.descriptor.label())
                .ok_or(-2),
            Self::Action(index) => actions().get(index).map(|action| action.0).ok_or(-22),
        }
    }

    pub fn failure(self) -> &'static [u8] {
        match self {
            Self::Launch(_)
            | Self::FindFiles
            | Self::ControlPanel
            | Self::Appearance
            | Self::Clipboard
            | Self::DateTime => b"Launch failed",
            Self::Screenshot => b"Capture failed",
            Self::SetPin { .. } => b"Shortcut failed",
            Self::Action(_) => b"Action failed",
        }
    }
}

pub(super) struct Work {
    pub request: Request,
    catalog: Option<CatalogRef>,
}

impl Work {
    pub fn label(&self) -> &[u8] {
        self.request.label(self.catalog.as_deref()).unwrap()
    }

    pub fn id(&self, index: usize) -> &[u8] {
        &self.catalog.as_ref().unwrap().apps[index].id
    }
}

const NOTICE_DURATION: u64 = 5_000_000_000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Notice {
    label: [u8; 128],
    length: usize,
    pub message: &'static [u8],
    pub error: i64,
    until: u64,
}

impl Notice {
    fn new(label: &[u8], message: &'static [u8], error: i64, now: u64) -> Self {
        let mut text = [0; 128];
        let label = core::str::from_utf8(label).unwrap();
        let length = label.floor_char_boundary(label.len().min(text.len()));
        text[..length].copy_from_slice(&label.as_bytes()[..length]);
        Self {
            label: text,
            length,
            message,
            error,
            until: now.saturating_add(NOTICE_DURATION),
        }
    }

    pub fn label(&self) -> &[u8] {
        &self.label[..self.length]
    }

    pub fn bounds(width: i32, work_height: i32) -> Rect {
        let w = width.min(400);
        let h = work_height.min(40);
        Rect::new(width - w, 0, w, h)
    }
}

pub(super) struct Menu {
    pub open: bool,
    pub programs: bool,
    pub find: bool,
    pub settings: bool,
    pub selected: Option<Item>,
    pub scroll: usize,
    pub field: crate::path_field::Field,
    pub context: Option<crate::textbox_menu::Menu>,
}

impl Menu {
    fn new() -> Self {
        Self {
            open: false,
            programs: false,
            find: false,
            settings: false,
            selected: None,
            scroll: 0,
            field: crate::path_field::Field::empty(),
            context: None,
        }
    }

    pub fn query(&self) -> &[u8] {
        &self.field.bytes
    }

    pub fn apps<'a>(&'a self, catalog: Option<&'a Catalog>) -> impl Iterator<Item = usize> + 'a {
        let query = self.query();
        catalog
            .into_iter()
            .flat_map(|catalog| catalog.apps.iter().enumerate())
            .filter_map(move |(index, app)| {
                if self.programs
                    && app.descriptor.executable().is_some_and(|path| {
                        path == CONTROL_PANEL || ENTRIES.iter().any(|entry| entry.path == path)
                    })
                {
                    return None;
                }
                let label = app.descriptor.label();
                (query.is_empty()
                    || label
                        .windows(query.len())
                        .any(|window| window.eq_ignore_ascii_case(query)))
                .then_some(index)
            })
    }

    fn list_open(&self) -> bool {
        self.programs || !self.query().is_empty()
    }

    pub fn reconcile_selection(&mut self, catalog: &Catalog, layout: &MenuLayout) {
        self.scroll = self
            .scroll
            .min(layout.total.saturating_sub(layout.visible()));
        if let Some(Item::App(index) | Item::Pin(index, _)) = self.selected {
            let position = self.apps(Some(catalog)).position(|app| app == index);
            if let Some(position) = position {
                if matches!(self.selected, Some(Item::Pin(..))) {
                    self.selected = Some(Item::Pin(index, !catalog.pins.contains(&index)));
                }
                self.reveal(position, layout);
            } else {
                self.selection_removed();
            }
        }
    }

    pub fn selection_removed(&mut self) {
        // Require a new choice before Enter can launch a different result.
        self.selected = Some(if self.programs {
            Item::Programs
        } else {
            Item::Search
        });
    }

    fn reveal(&mut self, position: usize, layout: &MenuLayout) {
        let first_visible = (position + 1).saturating_sub(layout.visible().max(1));
        self.scroll = self.scroll.clamp(first_visible, position);
    }

    pub fn layout(&self, width: i32, work_height: i32, catalog: Option<&Catalog>) -> MenuLayout {
        let actions = actions().len() as i32;
        let rows = actions + 4;
        let spacing = (work_height / 32).clamp(0, 8);
        let row = ((work_height - 4 * spacing) / rows).clamp(1, ROW);
        let w = PANEL.min(width);
        let h = (rows * row + 4 * spacing).min(work_height);
        let main = Rect::new(0, work_height - h, w, h);
        let total = if self.list_open() {
            self.apps(catalog).count()
        } else {
            0
        };
        let list_padding = (spacing - 2).max(0);
        let list = (self.settings || self.find || self.list_open()).then(|| {
            // The two edges share a seam. Narrow modes open above instead.
            let seam = main.right() - 2.min(main.w);
            let (x, width, bottom, anchor) = if width - seam >= 140 {
                let anchor_row = if self.find {
                    3
                } else if self.settings {
                    2
                } else {
                    i32::from(self.programs)
                };
                let y = main.y + spacing + anchor_row * row + i32::from(anchor_row > 0) * spacing;
                (seam, CASCADE.min(width - seam), work_height, y)
            } else {
                (main.x, w, main.y, main.y)
            };
            let available = ((bottom - 2 * list_padding) / row).max(1);
            let shown = total
                .max(if self.settings {
                    SETTINGS_ITEMS.len()
                } else {
                    1
                })
                .min(available.min(6) as usize);
            let height = (shown as i32 * row + 2 * list_padding).min(bottom);
            Rect::new(x, anchor.min(bottom - height), width, height)
        });
        MenuLayout {
            main,
            list,
            row,
            spacing,
            list_padding,
            total,
        }
    }
}

/// Geometry shared by paint and input. Scrolling and arrows reach every row.
pub(super) struct MenuLayout {
    pub main: Rect,
    pub list: Option<Rect>,
    row: i32,
    spacing: i32,
    list_padding: i32,
    pub total: usize,
}

impl MenuLayout {
    pub fn search(&self) -> Rect {
        self.main_row(0)
    }
    pub fn programs(&self) -> Rect {
        self.main_row(1)
    }
    pub fn find(&self) -> Rect {
        self.main_row(3)
    }
    pub fn settings(&self) -> Rect {
        self.main_row(2)
    }
    pub fn action(&self, index: usize) -> Rect {
        self.main_row(index + 4)
    }
    fn main_row(&self, index: usize) -> Rect {
        let inset = self.spacing.min(self.main.w / 8);
        let before = self.spacing * (1 + i32::from(index > 0) + i32::from(index >= 4));
        Rect::new(
            self.main.x + inset,
            self.main.y + before + index as i32 * self.row,
            self.main.w - 2 * inset,
            self.row,
        )
    }
    pub fn visible(&self) -> usize {
        self.list.map_or(0, |list| {
            ((list.h - 2 * self.list_padding) / self.row).max(0) as usize
        })
    }
    pub fn app(&self, row: usize) -> Rect {
        let list = self.list.unwrap();
        let inset = self.list_padding.min(list.w / 8);
        let scrollbar = if self.total > self.visible() {
            inset
        } else {
            0
        };
        Rect::new(
            list.x + inset,
            list.y + self.list_padding + row as i32 * self.row,
            list.w - 2 * inset - scrollbar,
            self.row,
        )
    }
    pub fn hit(&self, point: Point, menu: &Menu, catalog: Option<&Catalog>) -> Option<Item> {
        if menu.settings && self.list.is_some_and(|list| list.contains(point)) {
            return SETTINGS_ITEMS
                .iter()
                .enumerate()
                .find_map(|(index, &(item, _))| self.app(index).contains(point).then_some(item));
        }
        if menu.find && self.list.is_some_and(|list| list.contains(point)) {
            return self.app(0).contains(point).then_some(Item::FindFiles);
        }
        if let (Some(list), Some(catalog)) = (self.list, catalog)
            && list.contains(point)
        {
            return menu
                .apps(Some(catalog))
                .skip(menu.scroll)
                .take(self.visible())
                .enumerate()
                .find(|(row, _)| self.app(*row).contains(point))
                .map(|(_, app)| Item::App(app));
        }
        if self.search().contains(point) {
            return Some(Item::Search);
        }
        if self.programs().contains(point) {
            return Some(Item::Programs);
        }
        if self.settings().contains(point) {
            return Some(Item::Settings);
        }
        if self.find().contains(point) {
            return Some(Item::Find);
        }
        (0..actions().len())
            .find(|&index| self.action(index).contains(point))
            .map(Item::Action)
    }
    pub fn contains(&self, point: Point) -> bool {
        self.main.contains(point) || self.list.is_some_and(|list| list.contains(point))
    }
}

#[derive(Clone, Copy)]
pub(super) struct ShellView<'a> {
    pub menu: &'a Menu,
    pub updating: bool,
    pub notice: Option<Notice>,
    pub clock: Option<crate::local_clock::Local>,
    pub clock_options: crate::local_clock::Options,
}

pub(super) struct Shell {
    pub menu: Menu,
    pub loading: bool,
    pub refresh: bool,
    pub shutdown_requested: bool,
    notice: Option<Notice>,
    pub clock: Option<crate::local_clock::Local>,
    pub clock_options: crate::local_clock::Options,
    next_clock_poll: u64,
    clock_zone: gultall_settings::timezone::LiveZone,
    // Two stacks give amortized FIFO admission and removal. Only admission
    // can allocate. Each accepted app request pins what the user activated.
    incoming: Buffer<Work>,
    ready: Buffer<Work>,
}

impl Shell {
    pub fn new() -> Self {
        Self {
            menu: Menu::new(),
            loading: false,
            refresh: false,
            shutdown_requested: false,
            notice: None,
            clock: None,
            clock_options: crate::local_clock::Options::default(),
            next_clock_poll: 0,
            clock_zone: gultall_settings::timezone::LiveZone::default(),
            incoming: Buffer::new(),
            ready: Buffer::new(),
        }
    }

    pub fn view(&self) -> ShellView<'_> {
        ShellView {
            menu: &self.menu,
            updating: self.loading || self.refresh,
            notice: self.notice,
            clock: self.clock,
            clock_options: self.clock_options,
        }
    }

    pub fn poll_clock(&mut self, now: u64) -> bool {
        if now < self.next_clock_poll {
            return false;
        }
        self.next_clock_poll = now.saturating_add(1_000_000_000);
        let local = crate::local_clock::sample_utc()
            .and_then(|utc| self.clock_zone.at(utc))
            .map(crate::local_clock::Local::from_parts);
        let mut previous = core::mem::replace(&mut self.clock, local);
        let mut current = local;
        if !self.clock_options.seconds {
            if let Some(value) = &mut previous {
                value.second = 0;
            }
            if let Some(value) = &mut current {
                value.second = 0;
            }
        }
        previous != current
    }

    pub fn show_error(&mut self, label: &[u8], message: &'static [u8], error: i64, now: u64) {
        self.notice = Some(Notice::new(label, message, error, now));
    }

    pub fn warn_low_battery(&mut self, now: u64) {
        self.notice = Some(Notice::new(
            b"Low battery",
            b"Connect AC or shut down",
            0,
            now,
        ));
    }

    pub fn show_saved(&mut self, path: &[u8], now: u64) {
        self.notice = Some(Notice::new(path, b"Screenshot saved", 0, now));
    }

    pub fn clear_notice(&mut self) {
        self.notice = None;
    }

    pub fn expire_notice(&mut self, now: u64) -> bool {
        if self.notice.is_some_and(|notice| now >= notice.until) {
            self.notice = None;
            return true;
        }
        false
    }

    pub fn take_work(&mut self) -> Option<Work> {
        if self.ready.is_empty() {
            core::mem::swap(&mut self.ready, &mut self.incoming);
            self.ready.reverse();
        }
        self.ready.pop()
    }

    pub fn open(&mut self, open: bool) {
        self.menu = Menu::new();
        self.menu.open = open;
        if open {
            self.refresh = true;
        }
    }

    pub fn open_programs(&mut self) {
        self.menu.find = false;
        self.menu.settings = false;
        if !self.menu.programs {
            self.menu.programs = true;
            self.menu.field.clear();
            self.menu.scroll = 0;
        }
        self.menu.selected = Some(Item::Programs);
    }

    pub fn open_settings(&mut self) {
        self.menu.programs = false;
        self.menu.find = false;
        self.menu.field.clear();
        self.menu.scroll = 0;
        self.menu.settings = true;
        self.menu.selected = Some(Item::Settings);
    }

    pub fn open_find(&mut self) {
        self.menu.settings = false;
        self.menu.programs = false;
        self.menu.field.clear();
        self.menu.scroll = 0;
        self.menu.find = true;
        self.menu.selected = Some(Item::Find);
    }

    pub fn hover(&mut self, point: Point, layout: &MenuLayout, catalog: Option<&Catalog>) {
        let item = layout.hit(point, &self.menu, catalog);
        let find = layout.find();
        if self.menu.find
            && layout.main.contains(point)
            && !(find.y..find.bottom()).contains(&point.y)
            && !layout.list.is_some_and(|list| list.contains(point))
        {
            // Keep the branch open across the horizontal padding between
            // the Find row and its submenu.
            self.menu.find = false;
        }
        match item {
            Some(Item::Programs) => self.open_programs(),
            Some(Item::Find) => self.open_find(),
            Some(Item::Settings) => self.open_settings(),
            item => self.menu.selected = item,
        }
    }

    pub fn request(&mut self, request: Request, catalog: Option<&CatalogRef>) -> bool {
        let request = match request {
            Request::Launch(index)
                if catalog.is_some_and(|catalog| {
                    catalog
                        .apps
                        .get(index)
                        .is_some_and(|app| app.descriptor.is_screenshot())
                }) =>
            {
                Request::Screenshot
            }
            other => other,
        };
        let Ok(label) = request.label(catalog.map(core::ops::Deref::deref)) else {
            return false;
        };
        if self.incoming.len() == self.incoming.capacity()
            && let Err(error) = self
                .incoming
                .reserve(self.incoming.capacity().saturating_mul(2).max(1))
        {
            self.show_error(label, request.failure(), error, p::monotonic_time());
            return false;
        }
        self.incoming.push(Work {
            request,
            catalog: catalog
                .filter(|_| matches!(request, Request::Launch(_) | Request::SetPin { .. }))
                .cloned(),
        });
        true
    }

    // A closing activation tells the caller to publish a focus boundary.
    pub fn activate(&mut self, item: Item, catalog: Option<&CatalogRef>) -> bool {
        let request = match item {
            Item::Programs => {
                self.open_programs();
                return false;
            }
            Item::Find => {
                self.open_find();
                self.menu.selected = Some(Item::FindFiles);
                return false;
            }
            Item::FindFiles => Request::FindFiles,
            Item::Settings => {
                self.open_settings();
                self.menu.selected = Some(Item::ControlPanel);
                return false;
            }
            Item::ControlPanel => Request::ControlPanel,
            Item::Clipboard => Request::Clipboard,
            Item::Search => {
                self.menu.settings = false;
                self.menu.find = false;
                self.menu.programs = false;
                self.menu.selected = Some(Item::Search);
                return false;
            }
            Item::Action(index) => {
                if authenticated() {
                    self.open(false);
                    self.shutdown_requested = true;
                    return true;
                }
                Request::Action(index)
            }
            Item::App(index) => Request::Launch(index),
            Item::Pin(index, pinned) => {
                self.menu.selected = Some(Item::App(index));
                Request::SetPin { index, pinned }
            }
        };
        if self.request(request, catalog) && !matches!(request, Request::SetPin { .. }) {
            self.open(false);
            true
        } else {
            false
        }
    }

    pub fn scroll(&mut self, amount: i32, layout: &MenuLayout) {
        if self.menu.find || self.menu.settings {
            return;
        }
        let maximum = layout.total.saturating_sub(layout.visible());
        self.menu.scroll = self
            .menu
            .scroll
            .saturating_add_signed(amount as isize)
            .min(maximum);
        self.menu.selected = None;
    }

    pub fn key(
        &mut self,
        code: u16,
        modifiers: u64,
        catalog: Option<&CatalogRef>,
        layout: &MenuLayout,
    ) -> bool {
        let shift = modifiers & 1 != 0;
        let ctrl = modifiers & 2 != 0;
        let alt = modifiers & 4 != 0;
        let apps = catalog.map(core::ops::Deref::deref);
        let selection = self.menu.selected;
        match code {
            1 | 105 if self.menu.settings => {
                self.menu.settings = false;
                self.menu.selected = Some(Item::Settings);
            }
            1 | 105 if self.menu.find => {
                self.menu.find = false;
                self.menu.selected = Some(Item::Find);
            }
            1 if self.menu.programs => {
                self.menu.programs = false;
                self.menu.selected = Some(Item::Programs);
            }
            1 => {
                self.open(false);
                return true;
            }
            28 => {
                if let Some(Item::App(index)) = selection
                    && let Some(apps) = apps
                    && ctrl
                {
                    return self.activate(Item::Pin(index, !apps.pins.contains(&index)), catalog);
                }
                let first_match = || {
                    (!self.menu.query().is_empty())
                        .then(|| self.menu.apps(apps).next())
                        .flatten()
                        .map(Item::App)
                };
                if let Some(item) = selection.or_else(first_match) {
                    return self.activate(item, catalog);
                }
            }
            105 if self.menu.programs => {
                self.menu.programs = false;
                self.menu.selected = Some(Item::Programs);
            }
            106 if matches!(selection, Some(Item::Find | Item::Settings)) => {
                return self.activate(selection.unwrap(), catalog);
            }
            106 if selection == Some(Item::Programs) => {
                self.open_programs();
                self.menu.scroll = 0;
                let first = self.menu.apps(apps).next();
                self.menu.selected = first.map(Item::App);
            }
            15 | 103 | 108 => {
                let forward = if code == 15 { !shift } else { code == 108 };
                self.navigate(forward, apps, layout);
            }
            _ if !alt => {
                let revision = self.menu.field.revision;
                let _ = self.menu.field.key_limited(
                    u64::from(code),
                    shift,
                    ctrl,
                    modifiers >> 3,
                    crate::shell_protocol::SEARCH_LIMIT,
                );
                if revision != self.menu.field.revision {
                    self.activate(Item::Search, catalog);
                    self.menu.scroll = 0;
                    self.menu.selected = None;
                }
            }
            _ => {}
        }
        false
    }

    fn navigate(&mut self, forward: bool, catalog: Option<&Catalog>, layout: &MenuLayout) {
        if self.menu.settings {
            let index = self.menu.selected.and_then(|selected| {
                SETTINGS_ITEMS
                    .iter()
                    .position(|&(item, _)| item == selected)
            });
            let count = SETTINGS_ITEMS.len();
            let next = index.map_or(0, |index| {
                (index + if forward { 1 } else { count - 1 }) % count
            });
            self.menu.selected = Some(SETTINGS_ITEMS[next].0);
            return;
        }
        if self.menu.find {
            self.menu.selected = Some(Item::FindFiles);
            return;
        }
        if self.menu.list_open() && layout.total != 0 {
            let pos = match self.menu.selected {
                Some(Item::App(index) | Item::Pin(index, _)) => {
                    self.menu.apps(catalog).position(|app| app == index)
                }
                _ => None,
            };
            let pos = match (pos, forward) {
                (Some(pos), true) => (pos + 1) % layout.total,
                (Some(pos), false) if pos != 0 => pos - 1,
                (_, false) => layout.total - 1,
                _ => 0,
            };
            let selected = self.menu.apps(catalog).nth(pos);
            self.menu.selected = selected.map(Item::App);
            self.menu.reveal(pos, layout);
            return;
        }
        let total = actions().len() + 3;
        let current = match self.menu.selected {
            Some(Item::Programs) => Some(0),
            Some(Item::Settings) => Some(1),
            Some(Item::Find) => Some(2),
            Some(Item::Action(index)) => Some(index + 3),
            _ => None,
        };
        let pos = match (current, forward) {
            (Some(index), true) => (index + 1) % total,
            (Some(index), false) => (index + total - 1) % total,
            (None, true) => 0,
            (None, false) => total - 1,
        };
        self.menu.selected = Some(match pos {
            0 => Item::Programs,
            1 => Item::Settings,
            2 => Item::Find,
            _ => Item::Action(pos - 3),
        });
    }
}
