#![cfg_attr(not(test), no_std)]
#![cfg_attr(test, allow(dead_code))]

//! Read-only desktop presentation of the kernel's boot and runtime inventory.
#[path = "lib/buffer.rs"]
#[allow(dead_code)]
mod buffer;
use buffer as storage;
mod clipboard_client;
mod clipboard_wire;
mod desktop;
mod desktop_client;
mod desktop_geometry;
mod ui_dialogs;
use ui_dialogs::dialog_paint;
#[path = "lib/fs.rs"]
#[allow(dead_code)]
mod fs;
#[path = "system_properties/hardware.rs"]
mod hardware;
#[path = "lib/hardware_identity.rs"]
mod hardware_identity;
#[path = "lib/icon48.rs"]
mod icon48;
#[path = "../core/src/jsonc.rs"]
#[allow(dead_code)]
mod jsonc;
#[path = "lib/pci_names.rs"]
mod pci_names;
#[path = "lib/system_report.rs"]
#[allow(dead_code)]
mod system_report;
#[path = "lib/ui_font.rs"]
#[allow(dead_code)]
mod ui_font;
#[path = "lib/usb_inventory.rs"]
mod usb_inventory;

use buffer::Buffer;
use core::fmt::Write;
use desktop::*;
use desktop_client::{Client, Watchdog, WindowEvents};
use dialog_paint::{self as paint, Paint, contains, point, rect};
use gultall_syscall as p;
use gultall_text::Font;
use hardware::{Hardware, Icons};
use system_report::Text;

const ICON: &[u8] = include_bytes!("../config/icons/system-properties.png");
const EXTENT: (usize, usize) = (595, 472);
const TABS: [&str; 4] = ["General", "Computer", "Hardware", "Advanced"];
const UNAVAILABLE: &str = "Unavailable";

#[derive(Default)]
struct Summary {
    release: Option<Text<32>>,
    build: Option<Text<32>>,
    arch: Option<Text<24>>,
    cpu: Option<Text<64>>,
    online: Option<u64>,
    memory: Option<u64>,
    firmware: Option<Text<32>>,
    hardware: hardware_identity::Identity,
}

impl Summary {
    fn read() -> Self {
        let mut summary = Self::default();
        if system_report::read(b"/sys/summary", |key, value| {
            match key {
                b"kernel_release" => summary.release = value.text(),
                b"build_date" => summary.build = value.text(),
                b"architecture" => summary.arch = value.text(),
                b"memory_total_bytes" => summary.memory = value.number(),
                b"firmware_type" => summary.firmware = value.text(),
                _ => {}
            }
            Ok(())
        })
        .is_err()
        {
            summary = Self::default();
        }
        if system_report::read(b"/sys/cpu/summary", |key, value| {
            match key {
                b"cpu_model" => summary.cpu = value.text(),
                b"online_cpus" => summary.online = value.number(),
                _ => {}
            }
            Ok(())
        })
        .is_err()
        {
            summary.cpu = None;
            summary.online = None;
        }
        summary.hardware = hardware_identity::Identity::read();
        summary
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Tab(usize),
    Device(usize),
    Monitor,
    Close,
}

struct Window {
    size: (usize, usize),
    tab: usize,
    pressed: Option<Action>,
    hardware: Hardware,
    dirty: bool,
    closed: bool,
    launch: bool,
}

impl Window {
    fn bounds(&self, action: Action) -> PixelRect {
        let (w, h) = self.size;
        match action {
            Action::Tab(i) => {
                let width = w.saturating_sub(32) / 4;
                rect(16 + i * width, 12, width.saturating_sub(2), 28)
            }
            Action::Device(index) => self.hardware.bounds(index, self.size),
            Action::Monitor => rect(28, 101, w.saturating_sub(56).min(226), 32),
            Action::Close => rect(w.saturating_sub(104), h.saturating_sub(40), 88, 26),
        }
    }

    fn activate(&mut self, action: Action) {
        match action {
            Action::Tab(tab) => {
                self.tab = tab;
                if tab == 2 {
                    self.hardware.refresh_usb(self.size);
                }
            }
            Action::Device(index) => self.hardware.activate(index, self.size),
            Action::Monitor => self.launch = true,
            Action::Close => self.closed = true,
        }
        self.dirty = true;
    }
}

impl WindowEvents for Window {
    fn closed(&self) -> bool {
        self.closed
    }

    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        match op {
            WINDOW_CLOSE => self.closed = true,
            WINDOW_RESET => self.pressed = None,
            WINDOW_CONFIGURE
                if a > 0 && b > 0 && a.checked_mul(b).is_some_and(|n| n <= 4 * 1024 * 1024) =>
            {
                self.size = (a as usize, b as usize);
                self.hardware.reveal(self.size);
                self.pressed = None;
                self.dirty = true;
            }
            WINDOW_KEY
                if self.tab == 2
                    && matches!(b, 1 | 2)
                    && self.hardware.key(a, b == 2, self.size) =>
            {
                self.pressed = None;
                self.dirty = true;
            }
            WINDOW_KEY if b == 1 => match a {
                1 => self.closed = true,
                63 if self.tab == 2 => {
                    self.hardware.refresh_usb(self.size);
                    self.dirty = true;
                }
                15 | 106 => self.activate(Action::Tab((self.tab + 1) % TABS.len())),
                105 => self.activate(Action::Tab((self.tab + TABS.len() - 1) % TABS.len())),
                28 if self.tab == 3 => self.activate(Action::Monitor),
                _ => {}
            },
            WINDOW_WHEEL if self.tab == 2 && b as u32 == u32::from(p::REL_WHEEL) => {
                self.pressed = None;
                self.hardware
                    .scroll(((b >> 32) as i32).saturating_neg(), self.size);
                self.dirty = true;
            }
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) => {
                let target = point(a).and_then(|(x, y)| {
                    (0..TABS.len())
                        .map(Action::Tab)
                        .chain((self.tab == 3).then_some(Action::Monitor))
                        .chain([Action::Close])
                        .find(|&action| contains(self.bounds(action), x, y))
                        .or_else(|| {
                            if self.tab == 2 {
                                self.hardware.hit(x, y, self.size).map(Action::Device)
                            } else {
                                None
                            }
                        })
                });
                if b >> 32 == 1 {
                    self.pressed = target;
                } else if let Some(action) = self.pressed.take()
                    && target == Some(action)
                {
                    self.activate(action);
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn draw(client: &Client<Window>, font: &mut Font, summary: &Summary, icons: &Icons) -> Result<()> {
    let view = client.state.borrow();
    let (w, h) = view.size;
    let frame = Mapping::new(w * h * 4)?;
    // SAFETY: the frame owns aligned storage for all pixels.
    let pixels = unsafe { core::slice::from_raw_parts_mut(frame.ptr.as_ptr().cast(), w * h) };
    pixels.fill(paint::FACE);
    let mut painter = Paint {
        pixels,
        size: view.size,
        font,
    };
    for (i, title) in TABS.into_iter().enumerate() {
        let bounds = view.bounds(Action::Tab(i));
        painter.tab(bounds, title, i == view.tab, false)?;
    }
    let mut row = |i: usize, label, value| {
        let y = 61 + i * 32;
        painter.text(rect(28, y, 142, 26), label, paint::MUTED)?;
        painter.text(rect(176, y, w.saturating_sub(200), 26), value, paint::INK)
    };
    match view.tab {
        0 => {
            let mut uptime = Text::<56>::new();
            let _ = system_report::duration(&mut uptime, p::monotonic_time());
            row(0, "Operating system", "Gultall")?;
            row(
                1,
                "Kernel release",
                summary.release.as_ref().map_or(UNAVAILABLE, Text::as_str),
            )?;
            row(
                2,
                "Build date",
                summary.build.as_ref().map_or(UNAVAILABLE, Text::as_str),
            )?;
            row(
                3,
                "Architecture",
                summary.arch.as_ref().map_or(UNAVAILABLE, Text::as_str),
            )?;
            row(4, "Uptime", uptime.as_str())?;
        }
        1 => {
            let mut online = Text::<24>::new();
            let mut memory = Text::<48>::new();
            if let Some(count) = summary.online {
                let _ = write!(online, "{count}");
            }
            if let Some(total) = summary.memory {
                let _ = system_report::bytes(&mut memory, total);
            }
            let hardware = &summary.hardware;
            row(
                0,
                "Manufacturer",
                hardware
                    .manufacturer
                    .as_ref()
                    .map_or(UNAVAILABLE, Text::as_str),
            )?;
            row(1, "Model", hardware.model().unwrap_or(UNAVAILABLE))?;
            row(
                2,
                "Processor",
                summary.cpu.as_ref().map_or(UNAVAILABLE, Text::as_str),
            )?;
            row(
                3,
                "Online CPUs",
                if summary.online.is_some() {
                    online.as_str()
                } else {
                    UNAVAILABLE
                },
            )?;
            row(
                4,
                "Managed memory",
                if summary.memory.is_some() {
                    memory.as_str()
                } else {
                    UNAVAILABLE
                },
            )?;
            row(
                5,
                "Firmware type",
                summary.firmware.as_ref().map_or(UNAVAILABLE, Text::as_str),
            )?;
            for (index, (label, value)) in [
                ("Firmware vendor", &hardware.firmware_vendor),
                ("Firmware version", &hardware.firmware_version),
                ("Firmware date", &hardware.firmware_date),
            ]
            .into_iter()
            .enumerate()
            {
                row(
                    6 + index,
                    label,
                    value.as_ref().map_or(UNAVAILABLE, Text::as_str),
                )?;
            }
        }
        2 => view.hardware.draw(&mut painter, icons)?,
        _ => {
            painter.text(
                rect(28, 57, w.saturating_sub(56), 32),
                "View live activity and manage processes.",
                paint::MUTED,
            )?;
            let bounds = view.bounds(Action::Monitor);
            painter.action(bounds, "Open Resource Monitor", true, false, true)?;
        }
    }
    let button = view.bounds(Action::Close);
    painter.action(button, "Close", true, false, true)?;
    drop(view);
    client.present(w, h, |i| pixels[i])
}

fn run(startup: &p::Startup) -> Result<()> {
    let directory = application_directory(startup)?;
    let mut environment = p::Environment::new();
    // SAFETY: native entry retains the validated startup environment.
    unsafe { environment.from_startup(startup) }?;
    let mut font = ui_font::open(environment.get(b"HOME")?, 2 * 1024 * 1024, 256 * 1024)?;
    let icons = Icons::load()?;
    let watchdog = Watchdog::start()?;
    let client = Client::connect_fitted(
        directory.0,
        Window {
            size: EXTENT,
            tab: 0,
            pressed: None,
            hardware: Hardware::read(),
            dirty: true,
            closed: false,
            launch: false,
        },
    )?;
    client.open_configured(b"System Properties", ICON, EXTENT)?;
    let summary = Summary::read();
    let mut keepalive = 0;
    let mut second = u64::MAX;
    loop {
        watchdog.check()?;
        let now = p::monotonic_time();
        if now >= keepalive {
            client.keepalive(now)?;
            keepalive = now.saturating_add(IDLE_DEADLINE / 3);
        }
        let (launch, dirty, is_general) = {
            let mut view = client.state.borrow_mut();
            if view.closed {
                return Ok(());
            }
            (
                core::mem::take(&mut view.launch),
                core::mem::take(&mut view.dirty),
                view.tab == 0,
            )
        };
        if launch {
            let name = b"resource-monitor";
            let args = [p::Arg {
                address: name.as_ptr() as u64,
                bytes: name.len() as u64,
            }];
            let grants = [p::Attachment {
                handle: directory.0,
                rights: p::LOOKUP,
            }];
            if spawn_application(b"/bin/resource-monitor", &args, &grants, &environment).is_err() {
                ui_dialogs::error_message(
                    &client,
                    &mut font,
                    "System Properties",
                    "Could not open Resource Monitor.",
                )?;
            }
        }
        if dirty || launch || (is_general && second != now / 1_000_000_000) {
            second = now / 1_000_000_000;
            match draw(&client, &mut font, &summary, &icons) {
                Err(STALE_CONFIGURE) => client.state.borrow_mut().dirty = true,
                result => result?,
            }
        } else if is_general {
            if !client.poll_event()? {
                sleep(50_000_000)?;
            }
        } else {
            client.wait_event()?;
        }
    }
}

#[cfg(not(test))]
entry!(worker_entry, worker);
#[cfg(not(test))]
extern "C" fn worker(startup: u64) -> ! {
    // SAFETY: payload_main retains the validated startup record through join.
    let result = run(unsafe { &*(startup as *const p::Startup) });
    if let Err(error) = result
        && error != -125
    {
        log(b"System Properties: window service failed\n");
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
    panic_log("System Properties", info)
}
