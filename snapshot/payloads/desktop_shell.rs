#![cfg_attr(not(test), no_std)]
#![cfg_attr(test, allow(dead_code))]

#[path = "desktop_shell/access_dialog.rs"]
mod access_dialog;
#[path = "desktop_shell/appearance.rs"]
mod appearance;
#[path = "appearance/settings.rs"]
mod appearance_settings;
#[path = "desktop_shell/clock_flyout.rs"]
mod clock_flyout;
#[path = "lib/control_panel_entries.rs"]
#[allow(dead_code)]
mod control_panel_entries;
mod desktop;
mod desktop_geometry;
mod desktop_icon;
mod desktop_items;
#[path = "desktop_shell/policy.rs"]
mod desktop_shell;
#[path = "lib/fs.rs"]
mod fs;
#[path = "desktop_shell/icons.rs"]
mod icons;
#[path = "desktop_shell/catalog.rs"]
mod launcher_catalog;
mod launcher_descriptor;
#[path = "lib/local_clock.rs"]
mod local_clock;
#[allow(dead_code)]
mod path_field;
mod program_icon;
#[path = "desktop_shell/search.rs"]
mod search;
#[path = "desktop_shell/shutdown.rs"]
mod shutdown;
mod textbox_menu;
#[path = "lib/ui_font.rs"]
#[allow(dead_code)] // Each payload uses the relevant shared entry points.
mod ui_font;
use fs as native_fs;
#[path = "lib/image.rs"]
#[allow(dead_code)] // The shell uses the static first-frame path.
mod image;
use image::Image;
#[path = "compositor/paint.rs"]
mod paint;
#[path = "lib/png_encode.rs"]
mod png_encode;
#[path = "desktop_shell/run_as.rs"]
mod run_as;
#[path = "desktop_shell/screenshot.rs"]
mod screenshot;
mod shell_protocol;
#[path = "desktop_shell/work.rs"]
mod shell_work;
#[path = "lib/buffer.rs"]
mod storage;
#[path = "lib/system_report.rs"]
#[allow(dead_code)] // The shell only reads the power report.
mod system_report;
#[path = "desktop_shell/tray_menu.rs"]
mod tray_menu;
mod tray_wire;
#[path = "desktop_shell/window_menu.rs"]
mod window_menu;

use access_dialog::Dialog;
use desktop::*;
use desktop_geometry::{Point, Rect, Title};
use desktop_shell::{BatteryDisplay, Item, LOG_OUT, MENU_WIDTH, Request, Shell, TASKBAR, Taskbar};
use gultall_settings::jsonc;
use gultall_syscall as p;
use launcher_catalog::{Catalog, CatalogRef, Descriptor};
use shell_protocol as wire;
use storage as buffer;
use storage::Buffer;

const BTN_RIGHT: u16 = p::BTN_LEFT + 1;
const BTN_MIDDLE: u16 = p::BTN_LEFT + 2;

#[cfg(not(test))]
#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    panic_log("desktop-shell", info)
}

fn decimal(mut value: u64, digits: &mut [u8; 20]) -> &[u8] {
    let mut first = digits.len();
    loop {
        first -= 1;
        digits[first] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            return &digits[first..];
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
struct PowerStatus {
    charge: Option<u8>,
    ac: Option<bool>,
    critical: bool,
}

impl PowerStatus {
    fn read() -> Option<Self> {
        use system_report::Value;
        let mut power = Self::default();
        system_report::read(b"/sys/power", |key, value| {
            match (key, value) {
                (b"charge_percent", Value::Number(charge @ 0..=100)) => {
                    power.charge = Some(charge as u8);
                }
                (b"ac_connected", Value::Boolean(connected)) => power.ac = Some(connected),
                (b"battery_critical", Value::Boolean(critical)) => power.critical = critical,
                _ => {}
            }
            Ok(())
        })
        .ok()?;
        Some(power)
    }

    fn low(self) -> bool {
        self.ac != Some(true)
            && (self.critical || self.ac == Some(false) && self.charge.is_some_and(|n| n <= 10))
    }

    fn available(self) -> bool {
        self.charge.is_some() || self.ac.is_some() || self.critical
    }
}

struct SessionWire {
    commands: Handle,
    response: Handle,
}

impl SessionWire {
    fn send(&self, op: u64, a: u64, b: u64) -> Result<()> {
        wire::send_header(self.commands.0, op, a, b)
    }

    fn receive(&self, buffer: &mut [u8]) -> Result<usize> {
        receive(self.response.0, buffer, false).map(|(n, _)| n)
    }

    fn ack(&self, op: u64) -> Result<()> {
        let mut reply = [0; HEADER];
        let n = self.receive(&mut reply)?;
        match decode(&reply[..n]) {
            Some((wire::REPLY, received, code)) if received == op && n == HEADER => {
                status(code as i64).map(drop)
            }
            _ => Err(-74),
        }
    }

    fn request(&self, op: u64, a: u64, b: u64) -> Result<()> {
        self.send(op, a, b)?;
        self.ack(op)
    }

    fn menu_action(&self, op: u64, id: u64, revision: u64, action: u64, epoch: u64) -> Result<()> {
        let mut message = [0; HEADER + 16];
        message[..HEADER].copy_from_slice(&header(op, id, action));
        message[HEADER..HEADER + 8].copy_from_slice(&epoch.to_le_bytes());
        message[HEADER + 8..].copy_from_slice(&revision.to_le_bytes());
        send(self.commands.0, &message, None)?;
        self.ack(op)
    }

    fn capture(&self, ui: &Ui, packet: &mut [u8]) -> Result<screenshot::Snapshot> {
        let count = (ui.width as usize)
            .checked_mul(ui.height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            .filter(|&bytes| bytes != 0 && bytes <= wire::FRAME_BUDGET)
            .ok_or(-22)?;
        let image = Mapping::new(count)?;
        self.send(wire::CAPTURE, ui.epoch, 0)?;
        let n = self.receive(packet)?;
        match decode(&packet[..n]) {
            Some((wire::CAPTURE, width, height))
                if n == HEADER && (width, height) == (ui.width as u64, ui.height as u64) => {}
            Some((wire::REPLY, wire::CAPTURE, code)) if n == HEADER && (code as i64) < 0 => {
                return Err(code as i64);
            }
            _ => return Err(-74),
        }
        // SAFETY: sole receiver owns the private mapping for exactly this range.
        let pixels = unsafe { core::slice::from_raw_parts_mut(image.ptr.as_ptr(), count) };
        let mut offset = 0;
        while offset < count {
            let n = self.receive(packet)?;
            match decode(&packet[..n]) {
                Some((wire::CAPTURE_DATA, at, 0))
                    if at == offset as u64 && n > HEADER && n - HEADER <= count - offset =>
                {
                    let end = offset + n - HEADER;
                    pixels[offset..end].copy_from_slice(&packet[HEADER..n]);
                    offset = end;
                }
                Some((wire::REPLY, wire::CAPTURE, code)) if n == HEADER && (code as i64) < 0 => {
                    return Err(code as i64);
                }
                _ => return Err(-74),
            }
        }
        Ok(screenshot::Snapshot {
            image,
            width: ui.width as u32,
            height: ui.height as u32,
        })
    }

    fn window_action(&self, id: u64, action: u64, epoch: u64) -> Result<()> {
        let mut message = [0; HEADER + 8];
        message[..HEADER].copy_from_slice(&header(wire::WINDOW_ACTION, id, action));
        message[HEADER..].copy_from_slice(&epoch.to_le_bytes());
        wire::send_before(
            self.commands.0,
            &message,
            None,
            p::monotonic_time().saturating_add(REPLY_DEADLINE),
        )?;
        self.ack(wire::WINDOW_ACTION)
    }

    fn wallpaper(&self, ui: &Ui, pixels: &[u32], packet: &mut [u8]) -> Result<()> {
        if ui.appearance.wallpaper.is_none()
            && !ui.desktop.has_visible(&ui.appearance.options.desktop_icons)
        {
            return self.request(wire::WALLPAPER, 0, ui.epoch);
        }
        self.request(wire::WALLPAPER, wire::pair(ui.width, ui.height), ui.epoch)?;
        let limit = (packet.len() - HEADER) / 4;
        let deadline = p::monotonic_time().saturating_add(REPLY_DEADLINE);
        for (index, chunk) in pixels.chunks(limit).enumerate() {
            packet[..HEADER].copy_from_slice(&header(
                wire::WALLPAPER_DATA,
                (index * limit * 4) as u64,
                0,
            ));
            for (dst, &pixel) in packet[HEADER..]
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(chunk)
            {
                dst.copy_from_slice(&pixel.to_le_bytes());
            }
            wire::send_before(
                self.commands.0,
                &packet[..HEADER + chunk.len() * 4],
                None,
                deadline,
            )?;
        }
        self.request(wire::WALLPAPER_END, 0, 0)
    }

    fn frame(&self, ui: &Ui, pixels: &[u32], packet: &mut [u8]) -> Result<()> {
        packet[..HEADER].copy_from_slice(&header(
            wire::FRAME,
            wire::pair(ui.width, ui.height),
            wire::pair(ui.menu_width(), ui.reserve()),
        ));
        packet[HEADER..HEADER + 8].copy_from_slice(&ui.epoch.to_le_bytes());
        let bar = ui.taskbar();
        let (mut left, right) = bar.tray_span();
        // Reserve the right-click keyboard grab across tasks and tray.
        if !ui.tasks.is_empty() {
            left = left.min(bar.task_start());
        }
        packet[HEADER + 8..HEADER + 16].copy_from_slice(&wire::pair(left, right).to_le_bytes());
        let (start, end) = bar.task_span();
        packet[HEADER + 16..HEADER + 24].copy_from_slice(&wire::pair(start, end).to_le_bytes());
        packet[HEADER + 24..HEADER + 32].copy_from_slice(&ui.revision.to_le_bytes());
        let send = |bytes: &[u8]| {
            wire::send_before(
                self.commands.0,
                bytes,
                None,
                p::monotonic_time().saturating_add(REPLY_DEADLINE),
            )
        };
        send(&packet[..HEADER + 32])?;
        self.ack(wire::FRAME)?;
        packet[..HEADER].copy_from_slice(&header(wire::PIXELS, 0, 0));
        let mut used = HEADER;
        let mut at = 0;
        while at < pixels.len() {
            let pixel = pixels[at];
            let len = pixels[at..]
                .iter()
                .take_while(|&&other| other == pixel)
                .count();
            packet[used..used + 4].copy_from_slice(&(len as u32).to_le_bytes());
            packet[used + 4..used + 8].copy_from_slice(&pixel.to_le_bytes());
            used += 8;
            at += len;
            if used + 8 > packet.len() || at == pixels.len() {
                send(&packet[..used])?;
                used = HEADER;
            }
        }
        let mode = if ui.dialog.is_some() {
            wire::MODAL
        } else if ui.volume_error.is_some()
            || ui.shell.menu.open
            || ui.desktop.has_context()
            || ui.shutdown.is_some()
            || ui.run_as.is_some()
            || ui.tray_menu.is_some()
            || ui.window_menu.is_some()
            || ui.clock_flyout.is_some()
        {
            wire::MENU
        } else {
            wire::NORMAL
        };
        self.request(
            wire::COMMIT_FRAME,
            mode,
            u64::from(ui.appearance.options.color()),
        )
    }
}

#[derive(PartialEq, Eq)]
struct Task<'a> {
    pub index: usize,
    pub title: &'a Title,
    pub bounds: Rect,
    pub minimized: bool,
    pub icon: Option<&'a [u32]>,
}
struct TopLevel {
    task_actions: task_actions::Registration,
    id: u64,
    title: Title,
    state: u64,
    icon: Option<[u32; wire::ICON_PIXELS]>,
}

fn snapshot(
    session: &SessionWire,
    tasks: &mut Buffer<TopLevel>,
    tray: &mut Buffer<tray_wire::Registration>,
    packet: &mut [u8],
) -> Result<u64> {
    tasks.clear();
    tray.clear();
    session.send(wire::SNAPSHOT, 0, 0)?;
    loop {
        let n = session.receive(packet)?;
        let (op, a, b) = decode(&packet[..n]).ok_or(-74)?;
        match op {
            wire::END if n == HEADER && b == 0 => return Ok(a),
            wire::REPLY if n == HEADER && a == wire::SNAPSHOT => return Err(b as i64),
            wire::TASK_ACTIONS if a != 0 && b != 0 => {
                let task = tasks
                    .last_mut()
                    .filter(|t| t.id == a && t.task_actions.revision == 0)
                    .ok_or(-74)?;
                task.task_actions = task_actions::Registration {
                    revision: b,
                    actions: task_actions::Actions::decode(&packet[HEADER..n]).map_err(|_| -74)?,
                };
            }
            wire::TRAY_ICON if a != 0 && b != 0 => {
                let icon = tray_wire::Icon::decode(&packet[HEADER..n]).map_err(|_| -74)?;
                tray.reserve_additional(1)?;
                tray.push(tray_wire::Registration {
                    id: a,
                    revision: b,
                    icon,
                });
            }
            wire::WINDOW if n > HEADER + 8 && a != 0 && b < 8 => {
                let len = wire::word(&packet[HEADER..]);
                if len > WINDOW_TITLE_MAX as u64 {
                    return Err(-74);
                }
                let end = HEADER + 8 + len as usize;
                let title = Title::new(
                    packet
                        .get(HEADER + 8..end)
                        .filter(|_| end <= n)
                        .ok_or(-74)?,
                )
                .ok_or(-74)?;
                let icon = match n - end {
                    0 => None,
                    len if len == wire::ICON_PIXELS * 4 => {
                        let mut icon = [0; wire::ICON_PIXELS];
                        for (dst, src) in icon.iter_mut().zip(packet[end..n].as_chunks::<4>().0) {
                            *dst = u32::from_le_bytes(*src);
                        }
                        Some(icon)
                    }
                    _ => return Err(-74),
                };
                tasks.reserve_additional(1)?;
                tasks.push(TopLevel {
                    task_actions: task_actions::Registration::default(),
                    id: a,
                    title,
                    state: b,
                    icon,
                });
            }
            _ => return Err(-74),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Menu,
    Item(Item),
    Quick(usize),
    Task(u64, u64),
    Tray(u64, u64),
    Clock,
}

struct Ui {
    width: i32,
    height: i32,
    epoch: u64,
    revision: u64,
    tasks: Buffer<TopLevel>,
    shell: Shell,
    catalog: Option<CatalogRef>,
    dialog: Option<Dialog>,
    shutdown: Option<shutdown::Dialog>,
    run_as: Option<run_as::Selection>,
    run_as_queue: Option<run_as::Selection>,
    run_as_starting: bool,
    run_as_pending: Option<run_as::Pending>,
    buttons: u8,
    grab: Option<(Target, u16)>,
    dirty: bool,
    capture_pending: bool,
    appearance: appearance::Appearance,
    next_appearance_poll: u64,
    double_click_ns: u64,
    wallpaper_dirty: bool,
    desktop: icons::Desktop,
    volume_error: Option<(Buffer<u8>, &'static [u8])>,
    tray: Buffer<tray_wire::Registration>,
    tray_offset: usize,
    tray_menu: Option<tray_menu::Menu>,
    window_menu: Option<window_menu::Menu>,
    tray_activation: Option<(u64, u64)>,
    clock_flyout: Option<clock_flyout::Flyout>,
    power: PowerStatus,
    show_battery_percentage: bool,
    battery_artwork: Option<Image>,
    next_power_poll: u64,
    power_files: gultall_settings::FileChanges<1>,
}

impl Ui {
    fn new() -> Self {
        Self {
            width: 0,
            height: 0,
            epoch: 0,
            revision: 0,
            tasks: Buffer::new(),
            shell: Shell::new(),
            catalog: None,
            dialog: None,
            shutdown: None,
            run_as: None,
            run_as_queue: None,
            run_as_starting: false,
            run_as_pending: None,
            buttons: 0,
            grab: None,
            dirty: true,
            capture_pending: false,
            appearance: appearance::Appearance::default(),
            next_appearance_poll: 0,
            double_click_ns: DEFAULT_DOUBLE_CLICK_NS,
            wallpaper_dirty: true,
            desktop: icons::Desktop::new(),
            volume_error: None,
            tray: Buffer::new(),
            tray_offset: 0,
            tray_menu: None,
            window_menu: None,
            tray_activation: None,
            clock_flyout: None,
            power: PowerStatus::default(),
            show_battery_percentage: true,
            battery_artwork: None,
            next_power_poll: 0,
            power_files: gultall_settings::FileChanges::new(),
        }
    }

    fn reserve(&self) -> i32 {
        TASKBAR.min(self.height - 1).max(0)
    }

    fn top(&self) -> i32 {
        self.height - self.reserve()
    }

    fn menu_width(&self) -> i32 {
        let label_width = self.appearance.options.label().len() as i32 * 8 + 52;
        MENU_WIDTH
            .max(label_width.min(self.width / 3))
            .min(self.width)
    }

    fn taskbar(&self) -> Taskbar {
        Taskbar::new(
            self.width,
            self.top(),
            self.tasks.len(),
            self.catalog
                .as_ref()
                .map_or(0, |catalog| catalog.pins.len()),
            self.menu_width(),
            self.tray.len(),
            if !self.power.available() {
                BatteryDisplay::Hidden
            } else if self.show_battery_percentage {
                BatteryDisplay::Percentage
            } else {
                BatteryDisplay::Icon
            },
        )
    }

    fn tray_offset(&self, bar: Taskbar) -> usize {
        self.tray_offset
            .min(self.tray.len().saturating_sub(bar.tray_count))
    }

    fn target(&self, point: Point) -> Option<Target> {
        if point.y >= self.top() && point.x < self.menu_width() {
            return Some(Target::Menu);
        }
        if self.shell.menu.open {
            return self
                .shell
                .menu
                .layout(self.width, self.top(), self.catalog.as_deref())
                .hit(point, &self.shell.menu, self.catalog.as_deref())
                .map(Target::Item);
        }
        if point.y < self.top() {
            return None;
        }
        let taskbar = self.taskbar();
        if taskbar.clock().contains(point) {
            return Some(Target::Clock);
        }
        let offset = self.tray_offset(taskbar);
        if let Some(i) = (0..taskbar.tray_count).find(|&i| taskbar.tray(i).contains(point)) {
            let entry = &self.tray[offset + i];
            return Some(Target::Tray(entry.id, entry.revision));
        }
        if let Some(ordinal) = (0..taskbar.quick_count).find(|&i| taskbar.quick(i).contains(point))
        {
            return Some(Target::Quick(self.catalog.as_ref()?.pins[ordinal]));
        }
        self.tasks
            .iter()
            .enumerate()
            .find(|(i, _)| taskbar.button(*i).contains(point))
            .map(|(_, task)| Target::Task(task.id, task.state))
    }

    fn reset(&mut self) {
        self.shell.open(false);
        self.dialog = None;
        self.shutdown = None;
        self.volume_error = None;
        self.run_as = None;
        self.run_as_queue = None;
        self.buttons = 0;
        self.grab = None;
        self.desktop.reset();
        self.tray_menu = None;
        self.window_menu = None;
        self.tray_activation = None;
        self.clock_flyout = None;
    }

    fn cancel_buttons(&mut self, dropped: u8) {
        self.shell.menu.context = None;
        self.shell.menu.field.pointer.cancel();
        self.buttons &= !dropped;
        if self
            .grab
            .is_some_and(|(_, code)| dropped & (1 << (code - p::BTN_LEFT)) != 0)
        {
            self.grab = None;
        }
        self.desktop.cancel_buttons(dropped);
        if dropped & 1 != 0 {
            if let Some(dialog) = self.shutdown.as_mut() {
                dialog.pressed = None;
            }
            if let Some(dialog) = self.dialog.as_mut() {
                dialog.cancel_pointer();
            }
            if let Some(selection) = self.run_as.as_mut() {
                selection.cancel_pointer();
            }
            if let Some(flyout) = self.clock_flyout.as_mut() {
                flyout.cancel_pointer();
            }
            if let Some(menu) = self.window_menu.as_mut() {
                menu.cancel_pointer();
            }
            if let Some(menu) = self.tray_menu.as_mut() {
                menu.cancel_pointer();
            }
        }
    }

    fn publish_catalog(&mut self, catalog: CatalogRef) {
        self.desktop.close_program_context();
        let remap = |index: usize| {
            let app = self.catalog.as_ref()?.apps.get(index)?;
            catalog.apps.iter().position(|new| *new.id == *app.id)
        };
        let remap_item = |item| match item {
            Item::App(index) => remap(index).map(Item::App),
            Item::Pin(index, pinned) => remap(index).map(|index| Item::Pin(index, pinned)),
            item => Some(item),
        };
        self.grab = self.grab.and_then(|(target, button)| {
            let target = match target {
                Target::Quick(index) => Target::Quick(remap(index)?),
                Target::Item(item) => Target::Item(remap_item(item)?),
                target => target,
            };
            Some((target, button))
        });
        let top = self.top();
        let menu = &mut self.shell.menu;
        if let Some(item) = menu.selected {
            menu.selected = remap_item(item);
            if menu.selected.is_none() {
                menu.selection_removed();
            }
        }
        let layout = menu.layout(self.width, top, Some(&catalog));
        menu.reconcile_selection(&catalog, &layout);
        self.catalog = Some(catalog);
        self.wallpaper_dirty = true;
    }

    fn collect_work(&mut self) {
        let Some(done) = shell_work::collect() else {
            return;
        };
        use shell_work::Completed;
        if matches!(done, Completed::Appearance(None, None, None)) {
            return;
        }
        self.shell.loading = false;
        self.dirty |= !matches!(done, Completed::Appearance(..));
        match done {
            Completed::RunAs(result) => {
                self.run_as_starting = false;
                match result {
                    Ok(pending) => self.run_as_pending = Some(pending),
                    Err(error) => self.run_as_failure(error),
                }
            }
            Completed::Refresh(Ok(catalog)) | Completed::Request(_, Ok(Some(catalog))) => {
                self.publish_catalog(catalog);
            }
            Completed::Request(_, Ok(None)) => {}
            Completed::Appearance(appearance, icons, clock) => {
                if let Some(clock) = clock {
                    self.dirty |= self.shell.clock_options != clock;
                    self.shell.clock_options = clock;
                }
                let mut settle = false;
                if let Some(appearance) = appearance {
                    if let Some((label, error)) = appearance.warning {
                        self.shell
                            .show_error(label, b"Using fallback", error, p::monotonic_time());
                    }
                    self.appearance = appearance;
                    self.wallpaper_dirty = true;
                    self.dirty = true;
                    settle = true;
                }
                if let Some(icons) = icons {
                    let changed = self.desktop.replace(icons);
                    self.wallpaper_dirty |= changed;
                    self.dirty |= changed;
                    settle |= changed;
                }
                if settle {
                    self.settle_desktop();
                }
            }
            Completed::Desktop(result) => match result {
                Ok(Some(icons)) => {
                    let changed = self.desktop.replace(icons);
                    self.wallpaper_dirty |= changed;
                    if changed {
                        self.settle_desktop();
                    }
                }
                Ok(None) => {}
                Err(error) => self.shell.show_error(
                    b"Desktop",
                    b"Operation failed",
                    error,
                    p::monotonic_time(),
                ),
            },
            Completed::Volume(job, Err(error)) => {
                self.desktop.reset();
                let message = job.error_message(error);
                self.volume_error = Some((job.label, message));
            }
            Completed::Volume(_, Ok(())) => self.next_appearance_poll = 0,
            Completed::Screenshot(Ok(name)) => {
                self.shell.show_saved(name.shown(), p::monotonic_time());
            }
            Completed::Screenshot(Err(error)) => {
                log_error(screenshot::LABEL, error);
                self.shell.show_error(
                    screenshot::LABEL,
                    b"Save failed",
                    error,
                    p::monotonic_time(),
                );
            }
            Completed::Refresh(Err(error)) => {
                log_error(b"launcher refresh failed", error);
                if self.shell.view().notice.is_none() {
                    self.shell.show_error(
                        b"Programs",
                        b"Refresh failed",
                        error,
                        p::monotonic_time(),
                    );
                }
            }
            Completed::Request(work, Err(error)) => {
                log_error(work.label(), error);
                self.shell.show_error(
                    work.label(),
                    work.request.failure(),
                    error,
                    p::monotonic_time(),
                );
                self.shell.refresh |= matches!(work.request, Request::Launch(_));
            }
        }
    }

    fn dispatch_work(&mut self, session: &SessionWire) -> Result<()> {
        if !shell_work::idle() || self.capture_pending {
            return Ok(());
        }
        if let Some(selection) = self.run_as_queue.take() {
            self.run_as_starting = true;
            shell_work::submit(shell_work::Job::RunAs(selection))?;
        } else if let Some(work) = self.desktop.take_work() {
            shell_work::submit(shell_work::Job::Desktop(work))?;
        } else if let Some(work) = self.shell.take_work() {
            if work.request == Request::Screenshot {
                self.capture_pending = true;
                self.close_capture_overlays();
            } else if let Request::Action(index) = work.request {
                if let Err(error) = session.request(
                    wire::SESSION_ACTION,
                    desktop_shell::actions()[index].1,
                    self.epoch,
                ) {
                    self.shell.show_error(
                        work.label(),
                        work.request.failure(),
                        error,
                        p::monotonic_time(),
                    );
                    self.dirty = true;
                }
            } else {
                if matches!(work.request, Request::Launch(_)) {
                    desktop::profile("menu-dispatch", desktop::profile_time());
                }
                shell_work::submit(shell_work::Job::Request(work))?;
            }
        } else if core::mem::take(&mut self.shell.refresh) {
            self.shell.loading = true;
            shell_work::submit(shell_work::Job::Refresh)?;
        } else {
            let now = p::monotonic_time();
            if now >= self.next_appearance_poll {
                self.next_appearance_poll = now.saturating_add(400_000_000);
                shell_work::submit(shell_work::Job::PollAppearance)?;
            }
        }
        Ok(())
    }

    fn choose_run_as(&mut self, index: usize) {
        self.shell.open(false);
        if self.run_as_starting || self.run_as_pending.is_some() || self.run_as_queue.is_some() {
            self.run_as_failure(-16);
        } else if self.can_run_as(index)
            && let Some(catalog) = &self.catalog
        {
            self.run_as = Some(run_as::Selection::new(catalog.clone(), index));
        }
    }

    fn run_as_failure(&mut self, error: i64) {
        let action = match error {
            -16 => b"Request pending".as_slice(),
            -125 => b"Request canceled",
            -116 => b"Selection is stale",
            -61 | -117 => b"Launch status unavailable",
            _ => b"Launch failed",
        };
        self.shell
            .show_error(run_as::LABEL, action, error, p::monotonic_time());
        self.dirty = true;
    }

    fn close_capture_overlays(&mut self) {
        self.shell.open(false);
        self.desktop.close_context();
        self.tray_menu = None;
        self.window_menu = None;
        self.clock_flyout = None;
        self.shell.clear_notice();
        self.dirty = true;
    }

    fn move_pointer(&mut self, point: Point) {
        if self.desktop.has_context() {
            return;
        }
        if self.shell.menu.open {
            let layout = self
                .shell
                .menu
                .layout(self.width, self.top(), self.catalog.as_deref());
            self.shell.hover(point, &layout, self.catalog.as_deref());
            self.dirty = true;
        }
    }

    fn button(&mut self, point: Point, code: u16, down: bool) -> Option<(u64, u64)> {
        let target = self.target(point);
        let left = code == p::BTN_LEFT;
        let bit = 1 << (code - p::BTN_LEFT);
        if down {
            let first = self.buttons == 0;
            self.buttons |= bit;
            if !first {
                return None;
            }
            let routable = match target {
                Some(Target::Item(Item::App(_))) => left || code == BTN_RIGHT,
                Some(Target::Menu | Target::Item(_)) => left,
                Some(Target::Quick(_)) => matches!(code, p::BTN_LEFT | BTN_RIGHT | BTN_MIDDLE),
                Some(Target::Task(..)) => matches!(code, p::BTN_LEFT | BTN_MIDDLE | BTN_RIGHT),
                Some(Target::Tray(..)) => left || code == BTN_RIGHT,
                Some(Target::Clock) => left,
                None => false,
            };
            if routable {
                self.grab = target.map(|target| (target, code));
            } else if self.shell.menu.open
                && !self
                    .shell
                    .menu
                    .layout(self.width, self.top(), self.catalog.as_deref())
                    .contains(point)
            {
                self.shell.open(false);
            }
            return None;
        }
        self.buttons &= !bit;
        let (pressed, button) = self.grab?;
        if button != code {
            return None;
        }
        self.grab = None;
        match (pressed, target) {
            (Target::Menu, Some(Target::Menu)) => self.shell.open(!self.shell.menu.open),
            (Target::Item(item), Some(Target::Item(released))) if released == item => {
                if code == BTN_RIGHT
                    && let Item::App(index) = item
                {
                    self.desktop
                        .program_context(point, index, self.can_run_as(index));
                } else {
                    self.shell.activate(item, self.catalog.as_ref());
                }
            }
            (Target::Quick(index), Some(Target::Quick(released))) if index == released => {
                let request = if left {
                    Request::Launch(index)
                } else {
                    Request::SetPin {
                        index,
                        pinned: false,
                    }
                };
                self.shell.request(request, self.catalog.as_ref());
            }
            (Target::Task(id, _), Some(Target::Task(released, state))) if id == released => {
                if code == BTN_RIGHT {
                    if self.buttons != 0 {
                        return None;
                    }
                    self.window_menu = self
                        .tasks
                        .iter()
                        .find(|task| task.id == id)
                        .map(|task| window_menu::Menu::new(task, point.x));
                    return None;
                }
                let action = if !left {
                    wire::CLOSE
                } else if state & 1 != 0 {
                    wire::RESTORE
                } else if state & 2 != 0 {
                    wire::MINIMIZE
                } else {
                    wire::ACTIVATE
                };
                return Some((id, action));
            }
            (Target::Tray(id, revision), Some(Target::Tray(released, current)))
                if (id, revision) == (released, current) =>
            {
                if left {
                    self.tray_activation = Some((id, revision));
                } else if let Some(entry) = self.tray.iter().find(|entry| entry.id == id)
                    && entry.icon.items().len() != 0
                {
                    self.tray_menu = Some(tray_menu::Menu::new(entry, point.x));
                }
            }
            (Target::Clock, Some(Target::Clock)) => {
                self.clock_flyout = Some(clock_flyout::Flyout::new(self.shell.clock));
            }
            _ => {}
        }
        None
    }

    fn tray_menu_input(
        &mut self,
        mut menu: tray_menu::Menu,
        op: u64,
        a: u64,
        b: u64,
        session: &SessionWire,
    ) -> Result<()> {
        let Some(entry) = self
            .tray
            .iter()
            .find(|entry| entry.id == menu.id && entry.revision == menu.revision)
        else {
            self.tray_menu = None;
            self.dirty = true;
            return Ok(());
        };
        let point = wire::point(a);
        let panel = menu.panel(self.width, self.top(), entry.icon.items().len());
        let mut dismiss = false;
        let action = match op {
            wire::MOTION => {
                menu.motion(entry, self.width, self.top(), point);
                None
            }
            wire::BUTTON if !panel.contains(point) && b >> 32 & 1 != 0 => {
                dismiss = true;
                None
            }
            wire::BUTTON if b as u16 == p::BTN_LEFT => {
                menu.button(entry, self.width, self.top(), point, b >> 32 & 1 != 0)
            }
            wire::KEY if a == 1 => {
                dismiss = true;
                None
            }
            wire::KEY => menu.key(entry, a as u16),
            _ => None,
        };
        if let Some(action) = action {
            self.invoke_client(session, wire::TRAY_ACTION, menu.id, menu.revision, action)?;
            dismiss = true;
        }
        self.tray_menu = (!dismiss).then_some(menu);
        self.dirty = true;
        Ok(())
    }

    fn invoke_window(&self, session: &SessionWire, id: u64, action: u64) -> Result<()> {
        match session.window_action(id, action, self.epoch) {
            Ok(()) | Err(-2 | -11 | -13) => Ok(()),
            Err(error) => Err(error),
        }
    }

    fn invoke_client(
        &mut self,
        session: &SessionWire,
        op: u64,
        id: u64,
        revision: u64,
        action: u64,
    ) -> Result<()> {
        match session.menu_action(op, id, revision, action, self.epoch) {
            Ok(()) | Err(-2 | -11 | -13) => Ok(()),
            Err(-16) => {
                let source = if op == wire::TRAY_ACTION {
                    b"Tray".as_slice()
                } else {
                    b"Taskbar"
                };
                self.shell
                    .show_error(source, b"Application busy", -16, p::monotonic_time());
                self.dirty = true;
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    fn input(
        &mut self,
        op: u64,
        a: u64,
        b: u64,
        session: &SessionWire,
        chrome: &mut paint::ChromeFont,
    ) -> Result<bool> {
        let top = self.top();
        if op == wire::RESTART {
            return Ok(false);
        }
        if op == wire::RESET {
            self.reset();
            self.dirty = true;
        } else if op == wire::BUTTON_CANCEL {
            self.cancel_buttons(a as u8);
            self.dirty = true;
        } else if op == wire::SECURITY {
            self.reset();
            self.dialog = Some(Dialog::new());
            self.dirty = true;
        } else if let Some(dialog) = self.dialog.as_mut() {
            let choice = match op {
                wire::BUTTON if b as u16 == p::BTN_LEFT => dialog.activate_pointer(
                    &access_dialog::Layout::new(self.width, self.height),
                    wire::point(a),
                    b >> 32 & 1 != 0,
                ),
                wire::KEY => dialog.key(a as u16, b & 1 != 0),
                _ => return Ok(true),
            };
            self.dirty = true;
            if let Some(choice) = choice {
                let action = match choice {
                    0 => wire::LOCK,
                    access_dialog::CANCEL => wire::CANCEL,
                    1 => LOG_OUT,
                    2 => p::POWER_SHUTDOWN,
                    _ => p::POWER_REBOOT,
                };
                let result = session.request(wire::SESSION_ACTION, action, self.epoch);
                if let Err(error) = result {
                    self.shell.show_error(
                        access_dialog::LABELS[choice],
                        b"Action failed",
                        error,
                        p::monotonic_time(),
                    );
                }
                self.dialog = None;
            }
        } else if let Some(dialog) = self.shutdown.as_mut() {
            self.dirty = true;
            if let Some(choice) = dialog.input(shutdown::Layout::new(self.width, top), op, a, b) {
                self.shutdown = None;
                if let Some(&(label, action)) = shutdown::OPTIONS.get(choice)
                    && let Err(error) = session.request(wire::SESSION_ACTION, action, self.epoch)
                {
                    self.shell
                        .show_error(label, b"Action failed", error, p::monotonic_time());
                }
            }
        } else if self.volume_error.is_some() {
            let panel = self.volume_error_panel();
            let button = Rect::new(panel.x, panel.y + 54, panel.w, 28);
            if op == wire::KEY && matches!(a, 1 | 28)
                || op == wire::BUTTON
                    && b as u16 == p::BTN_LEFT
                    && b >> 32 & 1 == 0
                    && button.contains(wire::point(a))
            {
                self.volume_error = None;
                self.dirty = true;
            }
        } else if let Some(selection) = self.run_as.as_mut() {
            let layout = run_as::Layout::new(self.width, top);
            match selection.input(layout, op, a, b) {
                Some(run_as::Action::Submit) => self.run_as_queue = self.run_as.take(),
                Some(run_as::Action::Cancel) => self.run_as = None,
                None => {}
            }
            self.dirty |= matches!(op, wire::KEY | wire::BUTTON | wire::TOGGLE_MENU);
        } else if let Some(mut flyout) = self.clock_flyout {
            use clock_flyout::Action;
            let action = match op {
                wire::KEY => flyout.key(a, b & 1 != 0),
                wire::BUTTON if b as u16 == p::BTN_LEFT => {
                    let panel = clock_flyout::Flyout::layout(self.width, self.top());
                    flyout.button(panel, wire::point(a), b >> 32 & 1 != 0)
                }
                wire::TOGGLE_MENU => {
                    self.shell.open(true);
                    Some(Action::Close)
                }
                _ => None,
            };
            if action == Some(Action::Settings) {
                self.shell.request(Request::DateTime, None);
            }
            self.clock_flyout = action.is_none().then_some(flyout);
            self.dirty = true;
        } else if let Some(mut menu) = self.window_menu {
            use window_menu::Choice;
            let choice = match self.tasks.iter().find(|task| menu.matches(task)) {
                Some(task) => menu.input(task, self.width, top, op, a, b),
                None => Some(Choice::Dismiss),
            };
            self.window_menu = choice.is_none().then_some(menu);
            self.dirty = true;
            match choice {
                Some(Choice::Application(action)) => self.invoke_client(
                    session,
                    wire::INVOKE_TASK_ACTION,
                    menu.id,
                    menu.revision,
                    action,
                )?,
                Some(Choice::Window(action)) => self.invoke_window(session, menu.id, action)?,
                Some(Choice::Dismiss) if op == wire::TOGGLE_MENU => self.shell.open(true),
                _ => {}
            }
        } else if let Some(menu) = self.tray_menu {
            self.tray_menu_input(menu, op, a, b, session)?;
        } else if self.shell.menu.open && self.search_input(op, a, b, session) {
            self.dirty = true;
        } else {
            match op {
                wire::PRINT_SCREEN if a == 0 && b == 0 => {
                    self.dirty |= !self.shell.request(Request::Screenshot, None);
                }
                wire::TOGGLE_MENU => {
                    self.grab = None;
                    self.desktop.close_context();
                    self.shell.open(!self.shell.menu.open);
                    self.dirty = true;
                }
                wire::MOTION => self.move_pointer(wire::point(a)),
                wire::BUTTON => {
                    let interval = (b >> 34) * 1_000_000;
                    if interval != 0 && interval != self.double_click_ns {
                        self.desktop.clear_click();
                        self.double_click_ns = interval;
                    }
                    let point = wire::point(a);
                    let down = b >> 32 & 1 != 0;
                    if self.desktop_button(point, b as u16, down, b >> 33 & 1 != 0, chrome) {
                        self.dirty = true;
                        return Ok(true);
                    }
                    // Outside press may already have dismissed a popup. Commit
                    // a normal frame after its release to relinquish capture.
                    self.dirty |= (!down && self.buttons == 0)
                        || self.shell.menu.open
                        || self.grab.is_some_and(|(target, _)| {
                            matches!(target, Target::Menu | Target::Tray(..) | Target::Clock)
                        })
                        || self.target(wire::point(a)) == Some(Target::Menu);
                    if let Some((id, action)) = self.button(point, b as u16, down) {
                        self.invoke_window(session, id, action)?;
                    }
                    if let Some((id, revision)) = self.tray_activation.take() {
                        self.invoke_client(session, wire::TRAY_ACTION, id, revision, 0)?;
                    }
                    self.dirty |= b as u16 == BTN_RIGHT
                        || self.tray_menu.is_some()
                        || self.clock_flyout.is_some()
                        || matches!(self.target(point), Some(Target::Tray(..) | Target::Clock));
                }
                wire::KEY if self.desktop.has_context() && a == 1 => {
                    self.desktop.close_context();
                    self.dirty = true;
                }
                wire::WHEEL if self.shell.menu.open => {
                    let layout =
                        self.shell
                            .menu
                            .layout(self.width, self.top(), self.catalog.as_deref());
                    if layout
                        .list
                        .is_some_and(|list| list.contains(wire::point(a)))
                    {
                        self.shell.scroll((b as i32).saturating_neg(), &layout);
                        self.dirty = true;
                    }
                }
                wire::WHEEL if matches!(self.target(wire::point(a)), Some(Target::Tray(..))) => {
                    let taskbar = self.taskbar();
                    self.tray_offset = self
                        .tray_offset(taskbar)
                        .saturating_add_signed((b as i32).saturating_neg() as isize)
                        .min(self.tray.len().saturating_sub(taskbar.tray_count));
                    self.dirty = true;
                }
                wire::KEY if self.shell.menu.open => {
                    let layout =
                        self.shell
                            .menu
                            .layout(self.width, self.top(), self.catalog.as_deref());
                    self.shell.key(a as u16, b, self.catalog.as_ref(), &layout);
                    self.dirty = true;
                }
                _ => {}
            }
        }
        Ok(true)
    }

    fn volume_error_panel(&self) -> Rect {
        let width = self.width.min(400);
        Rect::new(
            (self.width - width) / 2,
            (self.top() - 82).max(0) / 2,
            width,
            82,
        )
    }

    fn render(&self, pixels: &mut [u32], chrome: &mut paint::ChromeFont, account: Option<&Title>) {
        let screen = Rect::new(0, 0, self.width, self.height);
        let mut canvas = paint::Canvas::new(
            pixels,
            self.width as usize,
            self.height as usize,
            self.top(),
            wire::TRANSPARENT,
            chrome,
            screen,
        );
        if let Some(dialog) = self.dialog {
            canvas.access_dialog(dialog, account);
            return;
        }
        if let Some((label, message)) = &self.volume_error {
            use desktop::menu_icon::MenuIcon::{Generic, Information};
            canvas.desktop_popup(
                self.volume_error_panel(),
                &[(label, Information), (message, Generic), (b"OK", Generic)],
                Some(2),
            );
            return;
        }
        let bar = self.taskbar();
        let tasks = self.tasks.iter().enumerate().map(|(index, task)| Task {
            index,
            title: &task.title,
            bounds: bar.button(index),
            minimized: task.state & 1 != 0,
            icon: task.icon.as_ref().map(|icon| &icon[..]),
        });
        let active = self.tasks.iter().position(|task| task.state & 2 != 0);
        canvas.shell(
            self.shell.view(),
            bar,
            self.catalog.as_deref(),
            tasks,
            active,
            &self.appearance,
        );
        for (index, entry) in self
            .tray
            .iter()
            .skip(self.tray_offset(bar))
            .take(bar.tray_count)
            .enumerate()
        {
            canvas.tray_icon(bar.tray(index), &entry.icon);
        }
        canvas.battery_status(bar.battery(), self.power, self.battery_artwork.as_ref());
        if let Some(menu) = self.window_menu
            && let Some(task) = self.tasks.iter().find(|task| menu.matches(task))
        {
            menu.paint(task, self.width, self.top(), &mut canvas);
        }
        if let Some(menu) = self.tray_menu
            && let Some(entry) = self
                .tray
                .iter()
                .find(|entry| entry.id == menu.id && entry.revision == menu.revision)
        {
            canvas.tray_menu(menu, &entry.icon);
        }
        if let Some(flyout) = self.clock_flyout {
            canvas.clock_flyout(flyout, self.shell.clock, self.shell.clock_options);
        }
        self.desktop
            .paint_context(&mut canvas, self.width, self.top());
        if let Some(context) = &self.shell.menu.context {
            canvas.search_context(context);
        }
        if let Some(dialog) = self.shutdown {
            canvas.shutdown(shutdown::Layout::new(self.width, self.top()), dialog);
        }
        if let Some(selection) = &self.run_as {
            canvas.run_as(run_as::Layout::new(self.width, self.top()), selection);
        }
    }
}

fn log_error(label: &[u8], error: i64) {
    let mut digits = [0; 20];
    let value = decimal(error.unsigned_abs(), &mut digits);
    log(b"desktop-shell: ");
    log(label);
    log(b" errno=-");
    log(value);
    log(b"\n");
}

#[cfg(not(test))]
fn run(startup: &p::Startup) -> Result<()> {
    if !matches!(startup.grant_count, 3 | 4) {
        return Err(-13);
    }
    let session = SessionWire {
        commands: grant(startup, 0, p::ENDPOINT, p::SEND)?,
        response: grant(startup, 1, p::ENDPOINT, p::RECEIVE)?,
    };
    let directory = grant(startup, 2, p::DIRECTORY, p::LOOKUP)?;
    let power = if startup.grant_count == 4 {
        Some(grant(startup, 3, p::ENDPOINT, p::SEND)?)
    } else {
        desktop_shell::set_authenticated();
        None
    };
    let mut environment = p::Environment::new();
    // SAFETY: native entry passes the resident immutable startup arrays.
    unsafe {
        environment.from_startup(startup)?;
    }
    let (_wake, _worker) = shell_work::start(
        startup,
        directory.0,
        power.as_ref().map_or(0, |power| power.0),
    )?;
    let account = environment.get(b"USER")?.and_then(Title::new);
    let home = environment.get(b"HOME")?;
    let mut chrome = ui_font::open(home, paint::FONT_WORK, paint::FONT_CACHE)
        .and_then(paint::ChromeFont::from_font)
        .unwrap_or_else(|_| paint::ChromeFont::bitmap());
    let mut ui = Ui::new();
    ui.desktop.load_artwork();
    let battery_atlas = include_bytes!("../config/icons/tray/battery.png");
    let (width, height) = paint::BATTERY_ATLAS_SIZE;
    ui.battery_artwork = Image::first_frame_bounded(battery_atlas, height as u32)
        .ok()
        .filter(|image| image.size() == (width, height));
    let mut pixels = None::<Mapping>;
    let mut packet = [0; wire::PACKET_BYTES];
    ui.shell.refresh = true;
    shell_work::submit(shell_work::Job::PollAppearance)?;
    log(b"desktop-shell: started\n");
    loop {
        session.send(wire::POLL, 0, 0)?;
        let n = session.receive(&mut packet)?;
        let Some((wire::POLL, dimensions, revision)) = decode(&packet[..n]) else {
            return Err(-74);
        };
        if n < wire::POLL_HEADER {
            return Err(-74);
        }
        ui.epoch = wire::word(&packet[HEADER..]);
        if wire::word(&packet[HEADER + 8..]) != 0 {
            // Init owns the real lock screen. Retain the UI while the
            // compositor waits for its display and seat to return.
            sleep(50_000_000)?;
            continue;
        }
        let size = wire::point(dimensions);
        if size.x <= 0 || size.y <= 0 {
            return Err(-74);
        }
        if (ui.width, ui.height) != (size.x, size.y) {
            ui.width = size.x;
            ui.height = size.y;
            ui.wallpaper_dirty = true;
            pixels = Some(Mapping::new(size.x as usize * size.y as usize * 4)?);
            ui.dirty = true;
        }
        let click = wire::word(&packet[HEADER + 16..]);
        let (events, remainder) = packet[wire::POLL_HEADER..n].as_chunks::<HEADER>();
        if !remainder.is_empty() {
            return Err(-74);
        }
        for event in events {
            let (op, a, b) = decode(event).ok_or(-74)?;
            if !ui.input(op, a, b, &session, &mut chrome)? {
                return Ok(());
            }
            if core::mem::take(&mut ui.shell.shutdown_requested) {
                ui.shutdown = Some(shutdown::Dialog::default());
                ui.dirty = true;
            }
        }
        if click != 0 {
            session.request(wire::INPUT_DONE, click, 0)?;
        }
        if revision != ui.revision {
            ui.revision = snapshot(&session, &mut ui.tasks, &mut ui.tray, &mut packet)?;
            ui.tray_offset = ui.tray_offset(ui.taskbar());
            if ui
                .window_menu
                .is_some_and(|menu| !ui.tasks.iter().any(|task| menu.matches(task)))
            {
                ui.window_menu = None;
            }
            if ui.tray_menu.is_some_and(|menu| {
                !ui.tray
                    .iter()
                    .any(|entry| entry.id == menu.id && entry.revision == menu.revision)
            }) {
                ui.tray_menu = None;
            }
            ui.dirty = true;
        }
        ui.collect_work();
        if let Some(result) = ui.run_as_pending.as_ref().and_then(run_as::Pending::poll) {
            ui.run_as_pending = None;
            if let Err(error) = result {
                ui.run_as_failure(error);
            }
        }
        let now = p::monotonic_time();
        ui.dirty |= ui.shell.poll_clock(now);
        if now >= ui.next_power_poll {
            ui.next_power_poll = now.saturating_add(1_000_000_000);
            let current = PowerStatus::read().unwrap_or_default();
            if current != ui.power {
                if current.low() && !ui.power.low() {
                    ui.shell.warn_low_battery(now);
                }
                ui.power = current;
                ui.dirty = true;
            }
            if let Some(home) = home
                && let Ok(Some(options)) = gultall_settings::power_preferences::Preferences::refresh(
                    home,
                    &mut ui.power_files,
                )
                && options.show_percentage != ui.show_battery_percentage
            {
                ui.show_battery_percentage = options.show_percentage;
                ui.dirty = true;
            }
        }
        ui.dirty |= ui.shell.expire_notice(now);
        if ui.capture_pending {
            ui.close_capture_overlays();
        }
        if ui.dirty {
            let pixels = pixels.as_mut().ok_or(-74)?;
            // SAFETY: the shell owns this resident mapping for the current
            // viewport and does not borrow it across replacement.
            let pixels = unsafe {
                core::slice::from_raw_parts_mut(
                    pixels.ptr.as_ptr().cast(),
                    ui.width as usize * ui.height as usize,
                )
            };
            if ui.wallpaper_dirty {
                ui.appearance
                    .paint_wallpaper(pixels, ui.width as usize, ui.height as usize);
                {
                    let mut canvas = paint::Canvas::over_existing(
                        pixels,
                        ui.width as usize,
                        ui.height as usize,
                        ui.top(),
                        &mut chrome,
                    );
                    ui.desktop.paint(
                        &mut canvas,
                        ui.width,
                        ui.top(),
                        &ui.appearance.options.desktop_icons,
                        ui.catalog.as_ref(),
                    );
                }
                match session.wallpaper(&ui, pixels, &mut packet) {
                    Ok(()) => ui.wallpaper_dirty = false,
                    Err(-11) => continue,
                    Err(error @ (-12 | -22)) => {
                        match session.request(wire::WALLPAPER, 0, ui.epoch) {
                            Ok(()) => {}
                            Err(-11) => continue,
                            Err(error) => return Err(error),
                        }
                        ui.wallpaper_dirty = false;
                        ui.shell.show_error(
                            b"Wallpaper",
                            b"Display failed",
                            error,
                            p::monotonic_time(),
                        );
                    }
                    Err(error) => return Err(error),
                }
            }
            ui.render(pixels, &mut chrome, account.as_ref());
            match session.frame(&ui, pixels, &mut packet) {
                Ok(()) => ui.dirty = false,
                Err(-11) => continue,
                Err(error) => return Err(error),
            }
        }
        if core::mem::take(&mut ui.capture_pending) {
            match session.capture(&ui, &mut packet) {
                Ok(snapshot) => shell_work::submit(shell_work::Job::Screenshot(snapshot))?,
                Err(-74) => return Err(-74),
                Err(error) => {
                    log_error(screenshot::LABEL, error);
                    ui.shell.show_error(
                        screenshot::LABEL,
                        b"Capture failed",
                        error,
                        p::monotonic_time(),
                    );
                    ui.dirty = true;
                }
            }
        }
        ui.dispatch_work(&session)?;
        sleep(wire::INTERVAL)?;
    }
}

#[cfg(not(test))]
entry!(service_entry, service);
#[cfg(not(test))]
extern "C" fn service(startup: u64) -> ! {
    // SAFETY: native entry keeps the validated startup record resident.
    let startup = unsafe { &*(startup as *const p::Startup) };
    match run(startup) {
        Ok(()) => p::exit_status(0),
        Err(error) => {
            log_error(b"service retired", error);
            p::exit_status(1)
        }
    }
}

#[cfg(not(test))]
#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    match thread_with_stack(service_entry, startup as *const _ as u64, 128 * 1024) {
        Ok(worker) => i32::from(join(&worker).is_err()),
        Err(_) => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_labels_put_date_first_and_keep_weekday_optional() {
        use local_clock::{Local, Options};

        let local = Some(Local {
            year: 2028,
            month: 2,
            day: 29,
            weekday: 2,
            hour: 12,
            minute: 34,
            ..Local::default()
        });
        let mut options = Options::default();
        let mut labels = options.labels(local);
        assert_eq!(labels.next().unwrap().as_str(), "Tue, Feb 29");
        assert_eq!(labels.next().unwrap().as_str(), "12:34 PM");
        assert!(labels.next().is_none());
        options.weekday = false;
        assert_eq!(options.labels(local).next().unwrap().as_str(), "Feb 29");
        options.date = false;
        let mut labels = options.labels(local);
        assert_eq!(labels.next().unwrap().as_str(), "12:34 PM");
        assert!(labels.next().is_none());
    }

    #[test]
    fn task_buttons_stop_before_the_clock_when_crowded() {
        let bar = Taskbar::new(320, 100, 5, 10, MENU_WIDTH, 0, BatteryDisplay::Hidden);
        assert!(bar.button(4).right() <= bar.clock().x);
        assert!(bar.quick(bar.quick_count - 1).right() <= bar.button(0).x);
        assert!(
            Taskbar::new(130, 100, 1, 0, MENU_WIDTH, 0, BatteryDisplay::Hidden)
                .clock()
                .empty()
        );
    }

    #[test]
    fn battery_percentage_preference_preserves_the_icon_slot() {
        let mut ui = ui();
        ui.power = PowerStatus {
            charge: Some(72),
            ac: Some(true),
            critical: false,
        };
        let wide = ui.taskbar().battery();
        ui.show_battery_percentage = false;
        let icon = ui.taskbar().battery();
        assert!(wide.w > icon.w && icon.w > 0);
        assert_eq!(wide.right(), icon.right());
        assert_eq!(ui.power.charge, Some(72));
        assert_eq!(ui.power.ac, Some(true));
    }

    fn ui() -> Ui {
        Ui {
            width: 800,
            height: 600,
            catalog: Some(launcher_catalog::test_catalog(3, &[0, 1, 2])),
            ..Ui::new()
        }
    }

    fn center(rect: Rect) -> Point {
        Point {
            x: rect.x + rect.w / 2,
            y: rect.y + rect.h / 2,
        }
    }

    #[test]
    fn search_replaces_unicode_selection_and_resets_undo_on_dismissal() {
        let mut ui = ui();
        ui.shell.open(true);
        let layout = ui.shell.menu.layout(ui.width, ui.top(), None);
        let field = &mut ui.shell.menu.field;
        field
            .paste_limited("café".as_bytes(), wire::SEARCH_LIMIT)
            .unwrap();
        field.select_all();
        assert!(
            field
                .paste_limited(&[b'x'; wire::SEARCH_LIMIT + 1], wire::SEARCH_LIMIT)
                .is_err()
        );
        assert_eq!(field.selection(), 0..5);
        ui.shell.key(30, 0, None, &layout);
        assert_eq!(ui.shell.menu.query(), b"a");
        ui.shell.key(44, 2, None, &layout);
        assert_eq!(ui.shell.menu.query(), "café".as_bytes());
        ui.shell.open(false);
        ui.shell.open(true);
        ui.shell.key(44, 2, None, &layout);
        assert!(ui.shell.menu.query().is_empty());
    }

    #[test]
    fn inset_launcher_rows_and_cascades_share_the_pointer_layout() {
        let mut ui = ui();
        ui.shell.open(true);
        for width in [800, 320] {
            ui.width = width;
            ui.shell.open_settings();
            let layout = ui.shell.menu.layout(width, ui.top(), ui.catalog.as_deref());
            assert_eq!(layout.main.x, 0);
            assert_eq!(layout.main.bottom(), ui.top());
            let settings = layout.settings();
            let control_panel = layout.app(0);
            let blank = layout.app(2);
            let list = layout.list.unwrap();
            assert!(list.contains(center(control_panel)));
            assert!(layout.main.contains(center(settings)));
            assert!(ui.target(center(settings)) == Some(Target::Item(Item::Settings)));
            assert!(ui.target(center(control_panel)) == Some(Target::Item(Item::ControlPanel)));
            assert_eq!(desktop_shell::SETTINGS_ITEMS.len(), 2);
            assert!(!list.contains(center(blank)));
            let divider = Point {
                x: settings.x,
                y: layout.find().bottom() + 1,
            };
            assert!(ui.target(divider).is_none());
        }
    }

    #[test]
    fn middle_click_unpins_only_on_release_over_the_same_registration() {
        let mut ui = ui();
        let first = center(ui.taskbar().quick(0));
        let second = center(ui.taskbar().quick(1));
        assert_eq!(ui.button(first, BTN_MIDDLE, true), None);
        assert_eq!(ui.button(second, BTN_MIDDLE, false), None);
        assert!(ui.shell.take_work().is_none());
        assert_eq!(ui.button(second, BTN_MIDDLE, true), None);
        assert_eq!(ui.button(second, BTN_MIDDLE, false), None);
        let work = ui.shell.take_work().unwrap();
        assert_eq!(
            work.request,
            Request::SetPin {
                index: 1,
                pinned: false
            }
        );
        assert_eq!(work.label(), b"Demo 01");
        assert!(ui.shell.take_work().is_none());
        assert_eq!(&*ui.catalog.as_ref().unwrap().pins, &[0, 1, 2]);
    }

    #[test]
    fn quick_launch_press_is_remapped_by_descriptor_after_refresh() {
        let mut ui = ui();
        let second = center(ui.taskbar().quick(1));
        ui.button(second, BTN_MIDDLE, true);
        ui.publish_catalog(launcher_catalog::test_catalog_range(1..4, &[1, 0]));
        ui.button(second, BTN_MIDDLE, false);
        let work = ui.shell.take_work().unwrap();
        assert_eq!(
            work.request,
            Request::SetPin {
                index: 0,
                pinned: false
            }
        );
        assert_eq!(work.label(), b"Demo 01");
    }

    #[test]
    fn task_release_uses_stable_identity_and_current_state() {
        let mut ui = ui();
        let top = |id, state| TopLevel {
            task_actions: task_actions::Registration::default(),
            id,
            title: Title::new(b"Editor").unwrap(),
            state,
            icon: None,
        };
        ui.tasks.reserve(2).unwrap();
        ui.tasks.push(top(31, 0));
        ui.tasks.push(top(32, 1));
        let second = center(ui.taskbar().button(1));
        assert_eq!(ui.button(second, p::BTN_LEFT, true), None);
        assert_eq!(
            ui.button(second, p::BTN_LEFT, false),
            Some((32, wire::RESTORE))
        );
        ui.button(second, BTN_RIGHT, true);
        ui.tasks[1] = top(34, 2);
        ui.button(second, BTN_RIGHT, false);
        assert!(ui.window_menu.is_none());
        ui.button(second, BTN_RIGHT, true);
        ui.button(second, BTN_RIGHT, false);
        assert_eq!(ui.window_menu.take().unwrap().id, 34);
        assert_eq!(ui.button(second, BTN_MIDDLE, true), None);
        ui.tasks[1] = top(33, 2);
        assert_eq!(ui.button(second, BTN_MIDDLE, false), None);
        assert_eq!(ui.button(second, p::BTN_LEFT, true), None);
        assert_eq!(
            ui.button(second, p::BTN_LEFT, false),
            Some((33, wire::MINIMIZE))
        );
    }

    #[test]
    fn scaled_window_icon_is_painted_without_a_shortcut() {
        let mut ui = ui();
        ui.tasks.reserve(1).unwrap();
        ui.tasks.push(TopLevel {
            task_actions: task_actions::Registration::default(),
            id: 1,
            title: Title::new(b"Editor").unwrap(),
            state: 2,
            icon: Some([0xffff_0000; wire::ICON_PIXELS]),
        });
        let button = ui.taskbar().button(0);
        let mut pixels = vec![0; (ui.width * ui.height) as usize];
        ui.render(&mut pixels, &mut paint::ChromeFont::bitmap(), None);
        let pixel = |x, y| pixels[(y * ui.width + x) as usize];
        assert_eq!(pixel(button.x, button.y), pixel(button.x - 1, button.y));
        assert_eq!(pixel(button.x + button.w / 2, button.y), 0x004675c1);
        assert_eq!(
            pixels[((button.y + button.h / 2) * ui.width + button.x + 4) as usize],
            0x00ff_0000
        );
    }

    #[test]
    fn button_cancel_clears_only_lost_shell_buttons_and_preserves_surviving_gestures() {
        let mut ui = ui();
        ui.tasks.reserve(1).unwrap();
        ui.tasks.push(TopLevel {
            task_actions: task_actions::Registration::default(),
            id: 41,
            title: Title::new(b"Editor").unwrap(),
            state: 0,
            icon: None,
        });
        let task = center(ui.taskbar().button(0));

        // Hold middle on a task button, then left on a second mouse; dropping left
        // keeps the middle-button grab so releasing middle still closes the task.
        assert_eq!(ui.button(task, BTN_MIDDLE, true), None);
        assert_eq!(ui.button(task, p::BTN_LEFT, true), None);
        ui.cancel_buttons(1);
        assert_eq!(ui.buttons, 4);
        assert_eq!(ui.button(task, BTN_MIDDLE, false), Some((41, wire::CLOSE)));
        assert_eq!(ui.buttons, 0);

        // Hold middle on a task button, then left; dropping middle cancels the grab
        // without closing the task, and releasing left leaves button state clean.
        assert_eq!(ui.button(task, BTN_MIDDLE, true), None);
        assert_eq!(ui.button(task, p::BTN_LEFT, true), None);
        ui.cancel_buttons(4);
        assert_eq!(ui.buttons, 1);
        assert!(ui.grab.is_none());
        assert_eq!(ui.button(task, p::BTN_LEFT, false), None);
        assert_eq!(ui.buttons, 0);

        // Clock flyout: dropping right preserves a held left press on Settings;
        // dropping left clears the press without activating Settings.
        let mut flyout = clock_flyout::Flyout::new(ui.shell.clock);
        let panel = clock_flyout::Flyout::layout(ui.width, ui.top());
        let settings = center(clock_flyout::Flyout::control(
            panel,
            clock_flyout::Action::Settings,
        ));
        assert!(flyout.button(panel, settings, true).is_none());
        ui.clock_flyout = Some(flyout);
        ui.cancel_buttons(2);
        assert!(matches!(
            ui.clock_flyout
                .as_mut()
                .unwrap()
                .button(panel, settings, false),
            Some(clock_flyout::Action::Settings)
        ));
        assert!(
            ui.clock_flyout
                .as_mut()
                .unwrap()
                .button(panel, settings, true)
                .is_none()
        );
        ui.cancel_buttons(1);
        assert!(
            ui.clock_flyout
                .as_mut()
                .unwrap()
                .button(panel, settings, false)
                .is_none()
        );
    }
}
