#![no_std]

#[cfg(not(m17_test))]
#[path = "surfacedemo/animation.rs"]
mod animation;
#[path = "../desktop.rs"]
mod desktop;
#[path = "../desktop_client.rs"]
mod desktop_client;
#[cfg(m17_test)]
#[path = "../surface_fixture.rs"]
mod fixture;
#[cfg(not(m17_test))]
mod font_demo;
#[cfg(not(m17_test))]
#[path = "../lib/ui_font.rs"]
#[allow(dead_code)] // Each payload uses the relevant shared entry points.
mod ui_font;

use desktop::*;
#[cfg(m17_test)]
use desktop_client::send_until;
use desktop_client::{Client, Watchdog, WindowEvents};
use gultall_syscall as p;

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    panic_log("surfacedemo", info)
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Demo {
    width: usize,
    height: usize,
    pointer: Option<(i32, i32)>,
    #[cfg(not(m17_test))]
    picker: Option<font_demo::Picker>,
    keyboard_mark: bool,
    pointer_mark: bool,
    pressed: bool,
    #[cfg(not(m17_test))]
    frame_due: bool,
    closed: bool,
}

impl Demo {
    const fn new() -> Self {
        Self {
            width: DEMO_WIDTH,
            height: DEMO_HEIGHT,
            pointer: None,
            #[cfg(not(m17_test))]
            picker: None,
            keyboard_mark: false,
            pointer_mark: false,
            pressed: false,
            #[cfg(not(m17_test))]
            frame_due: false,
            closed: false,
        }
    }
    #[cfg(not(m17_test))]
    fn view(mut self, animate: bool) -> Self {
        self.picker = self.picker.map(font_demo::Picker::view);
        self.frame_due = false;
        self.closed = false;
        if !animate {
            self.pointer = None;
            self.pressed = false;
            self.keyboard_mark = false;
            self.pointer_mark = false;
        }
        self
    }
}

impl WindowEvents for Demo {
    fn closed(&self) -> bool {
        self.closed
    }

    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        let point = (a as u32 as i32, (a >> 32) as u32 as i32);
        match op {
            WINDOW_RESET if a <= 1 && b == 0 => {
                self.pointer = None;
                self.pressed = false;
            }
            WINDOW_CONFIGURE
                if a != 0 && b != 0 && a.checked_mul(b).is_some_and(|n| n <= 4 * 1024 * 1024) =>
            {
                self.width = a as usize;
                self.height = b as usize;
            }
            WINDOW_CLOSE if a == 0 && b == 0 => self.closed = true,
            #[cfg(not(m17_test))]
            animation::TICK_EVENT if a == 0 && b == 0 => self.frame_due = true,
            WINDOW_KEY if a < 768 && b <= 2 => {
                if b == 1 {
                    if a == 16 {
                        // evdev Q
                        // Exercise normal process teardown without a protocol shutdown.
                        p::exit_status(0);
                    } else if matches!(a, 2..=13 | 16..=27 | 30..=41 | 43..=53 | 57) {
                        self.keyboard_mark = !self.keyboard_mark;
                    }
                }
            }
            WINDOW_MOTION => self.pointer = Some(point),
            WINDOW_BUTTON if b >> 32 <= 1 => {
                self.pointer = Some(point);
                if b as u32 == u32::from(p::BTN_LEFT) {
                    self.pressed = b >> 32 == 1;
                    if self.pressed {
                        self.pointer_mark = !self.pointer_mark;
                    }
                }
            }
            WINDOW_WHEEL => {
                self.pointer = Some(point);
                self.pointer_mark = !self.pointer_mark;
            }
            _ => return Err(-5),
        }
        #[cfg(not(m17_test))]
        if let Some(picker) = &mut self.picker {
            picker.event(op, a, b, (self.width, self.height));
        }
        Ok(())
    }
}

type Connection = Client<Demo>;

impl Connection {
    fn new(directory: u64) -> Result<Self> {
        Self::connect(directory, Demo::new())
    }

    fn frame(
        &self,
        amber: bool,
        phase: u32,
        #[cfg(not(m17_test))] previous: &mut Option<(Demo, u32)>,
    ) -> Result<()> {
        let demo = *self.state.borrow();
        let (width, height) = if cfg!(m17_test) {
            (128, 96)
        } else {
            (demo.width, demo.height)
        };
        let palette = if amber {
            [0x00edab40u32, 0x00a84b22]
        } else {
            [0x0032b1a5, 0x002872a7]
        };
        let pixel = |pixel: usize| {
            let x = pixel % width;
            let y = pixel / width;
            let marker = demo
                .pointer
                .is_some_and(|(mx, my)| (x as i32).abs_diff(mx) < 4 && (y as i32).abs_diff(my) < 4);
            if !cfg!(m17_test) && y < 10 && x < 26 {
                if demo.keyboard_mark {
                    0x00eef67b
                } else {
                    0x00262d36
                }
            } else if !cfg!(m17_test) && y < 10 && x < 52 {
                if demo.pointer_mark {
                    0x00ed78df
                } else {
                    0x00262d36
                }
            } else if marker {
                if demo.pressed { 0x00ed78df } else { 0x00eff5ff }
            } else if x / width.div_ceil(8) == phase as usize % 8 && y > height / 2 {
                0x00e7eef0
            } else {
                palette[(phase as usize / 2) & 1]
            }
        };
        #[cfg(m17_test)]
        return self.present(width, height, pixel);
        #[cfg(not(m17_test))]
        {
            if let Some((old, old_phase)) = *previous
                && (old.width, old.height) == (width, height)
                && old_phase / 2 % 2 == phase / 2 % 2
            {
                if let Some(rect) = demo_damage(old, old_phase, demo, phase) {
                    match self.patch(rect, |i| {
                        pixel((rect.y + i / rect.width) * width + rect.x + i % rect.width)
                    }) {
                        Err(-22) => self.present(width, height, pixel)?,
                        result => result?,
                    }
                }
            } else {
                self.present(width, height, pixel)?;
            }
            *previous = Some((demo, phase));
            Ok(())
        }
    }

    #[cfg(not(m17_test))]
    fn serve(
        &self,
        title: &[u8],
        icon: &[u8],
        animate: bool,
        mut draw: impl FnMut(u32) -> Result<()>,
    ) -> Result<()> {
        self.open_with_icon(title, icon)?;
        let signal = animate
            .then(|| animation::Signal::new(self.event_sender()))
            .transpose()?;
        let _timer = signal.as_ref().map(animation::Timer::start).transpose()?;
        let mut phase = 0u32;
        let mut presented = None;
        let mut deferred = false;
        let mut next_keepalive = 0;
        loop {
            let now = p::monotonic_time();
            if !animate && now >= next_keepalive {
                self.keepalive(now)?;
                next_keepalive = now.saturating_add(IDLE_DEADLINE / 3);
            }
            let before = *self.state.borrow();
            let view = before.view(animate);
            let changed = presented != Some(view);
            // A simultaneous marker change gets one turn in the current phase.
            // Repeated input cannot keep deferring a due animation.
            let advancing = before.frame_due && presented.is_some() && (!changed || deferred);
            if before.frame_due {
                deferred = !advancing && presented.is_some();
                if !deferred {
                    let mut state = before;
                    state.frame_due = false;
                    *self.state.borrow_mut() = state;
                    signal.as_ref().ok_or(-5)?.acknowledge()?;
                }
            }
            if advancing {
                phase = phase.wrapping_add(1);
            }
            if advancing || changed {
                match draw(phase) {
                    Ok(()) => presented = Some(view),
                    // Keep the existing window and retry on image pressure.
                    Err(-12) => {}
                    // A boot display smaller than the demo's preferred first
                    // image has no CONFIGURE yet. Find an admissible size.
                    Err(-22) if presented.is_none() && (before.width > 1 || before.height > 1) => {
                        let mut state = *self.state.borrow();
                        state.width = state.width.div_ceil(2);
                        state.height = state.height.div_ceil(2);
                        *self.state.borrow_mut() = state;
                    }
                    Err(-22)
                        if (before.width, before.height)
                            != (self.state.borrow().width, self.state.borrow().height) => {}
                    Err(error) => return Err(error),
                }
            }
            let current = *self.state.borrow();
            if current.closed {
                return Ok(());
            }
            // A tick or interaction can arrive while awaiting a reply.
            if !current.frame_due && current.view(animate) == view {
                self.wait_event()?;
            }
            if self.state.borrow().closed {
                return Ok(());
            }
        }
    }
}

#[cfg(not(m17_test))]
fn demo_damage(old: Demo, old_phase: u32, new: Demo, phase: u32) -> Option<PixelRect> {
    let (width, height) = (new.width as i32, new.height as i32);
    let mut damage: Option<PixelRect> = None;
    let mut add = |x: i32, y: i32, w: i32, h: i32| {
        let left = x.clamp(0, width);
        let top = y.clamp(0, height);
        let right = x.saturating_add(w).clamp(0, width);
        let bottom = y.saturating_add(h).clamp(0, height);
        if left < right && top < bottom {
            let rect = PixelRect {
                x: left as usize,
                y: top as usize,
                width: (right - left) as usize,
                height: (bottom - top) as usize,
            };
            damage = Some(damage.map_or(rect, |area| area.union(rect)));
        }
    };
    if old.keyboard_mark != new.keyboard_mark {
        add(0, 0, 26, 10);
    }
    if old.pointer_mark != new.pointer_mark {
        add(26, 0, 26, 10);
    }
    if (old.pointer, old.pressed) != (new.pointer, new.pressed) {
        for (x, y) in [old.pointer, new.pointer].into_iter().flatten() {
            add(x.saturating_sub(3), y.saturating_sub(3), 7, 7);
        }
    }
    if old_phase % 8 != phase % 8 {
        let stripe = new.width.div_ceil(8) as i32;
        for phase in [old_phase, phase] {
            add(
                (phase % 8) as i32 * stripe,
                height / 2 + 1,
                stripe,
                height / 2,
            );
        }
    }
    damage
}

fn run(
    startup: &p::Startup,
    amber: bool,
    #[cfg(m17_test)] profile: &[u8],
    #[cfg(not(m17_test))] mut font: Option<&mut font_demo::FontDemo>,
) -> Result<()> {
    let directory = grant(startup, 0, p::DIRECTORY, p::LOOKUP)?;
    if startup.grant_count != 1 {
        return Err(-13);
    }
    let watchdog = Watchdog::start()?;
    #[cfg(m17_test)]
    if profile == b"patch" {
        let connection = Connection::connect_mode(directory.0, Demo::new(), MANAGED_CONNECTION)?;
        return fixture::patches(&connection);
    }

    #[cfg(m17_test)]
    match profile {
        b"authority" => fixture::authority(),
        b"late" => fixture::set_late(),
        b"budget" => fixture::budget(directory.0)?,
        _ => {}
    }
    #[cfg(m17_test)]
    let mut probe = matches!(profile, b"transaction" | b"budget-anchor");
    #[cfg(m17_test)]
    let mut phase = 0u32;
    #[cfg(not(m17_test))]
    let mut retry_until = p::monotonic_time().saturating_add(START_DEADLINE);
    loop {
        watchdog.check()?;
        #[cfg(m17_test)]
        let old = (profile == b"authority")
            .then(|| lookup(directory.0).ok())
            .flatten();
        match Connection::new(directory.0) {
            Ok(connection) => {
                log(b"surfacedemo: connected\n");
                #[cfg(m17_test)]
                if profile == b"pin" {
                    return fixture::render_pin(connection);
                }
                #[cfg(m17_test)]
                if probe {
                    if profile == b"transaction" {
                        fixture::transactions(&connection)?;
                    } else {
                        fixture::budget_anchor(&connection)?;
                    }
                    phase = 2;
                    probe = false;
                }
                #[cfg(not(m17_test))]
                {
                    let result = if let Some(font) = font.as_deref_mut() {
                        let mut demo = *connection.state.borrow();
                        demo.picker = Some(font.picker());
                        *connection.state.borrow_mut() = demo;
                        connection.serve(
                            b"Font Demo",
                            include_bytes!(
                                "../../qualification/fixtures/desktop/icons/font-demo.png"
                            ),
                            false,
                            |_| {
                                let demo = *connection.state.borrow();
                                font.update(demo.picker.ok_or(-5)?, demo.height)?;
                                connection.present(demo.width, demo.height, |i| {
                                    font.pixel(i % demo.width, i / demo.width)
                                })
                            },
                        )
                    } else {
                        let (title, icon): (&[u8], &[u8]) = if amber {
                            (
                                b"Amber Demo",
                                include_bytes!(
                                    "../../qualification/fixtures/desktop/icons/amber-demo.png"
                                ),
                            )
                        } else {
                            (
                                b"Teal Demo",
                                include_bytes!(
                                    "../../qualification/fixtures/desktop/icons/teal-demo.png"
                                ),
                            )
                        };
                        let mut previous = None;
                        connection.serve(title, icon, true, |phase| {
                            connection.frame(amber, phase, &mut previous)
                        })
                    };
                    if connection.state.borrow().closed {
                        log(b"surfacedemo: window closed\n");
                        return Ok(());
                    }
                    result.err().ok_or(-5)?;
                    retry_until = p::monotonic_time().saturating_add(2 * START_DEADLINE);
                }
                #[cfg(m17_test)]
                while connection.frame(amber, phase).is_ok() {
                    phase = phase.wrapping_add(1);
                    sleep(280_000_000)?;
                }
                log(b"surfacedemo: reconnecting\n");
                #[cfg(m17_test)]
                if let Some(old) = old {
                    fixture::verify_old_endpoint(old);
                }
            }
            Err(-110) => log(b"surfacedemo: reply deadline expired\n"),
            Err(_) => {}
        }
        #[cfg(not(m17_test))]
        if p::monotonic_time() >= retry_until {
            log(b"surfacedemo: no desktop connection\n");
            return Err(-110);
        }
        sleep(150_000_000)?;
    }
}

#[cfg(not(m17_test))]
entry!(font_entry, font_main);
#[cfg(not(m17_test))]
extern "C" fn font_main(startup: u64) -> ! {
    // SAFETY: the original entry thread keeps the startup mapping alive
    // while joining this worker. Both continuations only read it.
    let startup = unsafe { &*(startup as *const p::Startup) };
    let rc = (|| {
        // SAFETY: the native record and environment remain live on this continuation.
        let ui = unsafe { ui_font::from_startup(startup, 2 * 1024 * 1024, 256 * 1024) }?;
        let mut demo = font_demo::FontDemo::new(ui)?;
        run(startup, false, Some(&mut demo))
    })();
    if rc.is_err() {
        log(b"fontdemo: could not load, render or present font\n");
    }
    p::exit_status(u32::from(rc.is_err()))
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    if startup.argc != 2 && !(cfg!(m17_test) && startup.argc == 3) {
        log(b"usage: surfacedemo teal|amber|font\n");
        return 2;
    }
    // SAFETY: entry validates the pointer array and the kernel provides two
    // NUL-terminated arguments. CStr reads only the selected argument.
    let arg = unsafe { core::ffi::CStr::from_ptr(*(startup.argv as *const *const i8).add(1)) };
    let amber = match arg.to_bytes() {
        b"amber" => true,
        b"teal" => false,
        #[cfg(not(m17_test))]
        b"font" => {
            let worker = thread_with_stack(font_entry, startup as *const _ as u64, 128 * 1024);
            if worker.and_then(|handle| join(&handle)).is_err() {
                log(b"fontdemo: could not start text renderer thread\n");
                return 1;
            }
            return 0;
        }
        _ => return 2,
    };
    #[cfg(m17_test)]
    let profile = if startup.argc == 3 {
        // SAFETY: a validated third kernel-provided argument.
        unsafe { core::ffi::CStr::from_ptr(*(startup.argv as *const *const i8).add(2)) }.to_bytes()
    } else {
        b""
    };
    if run(
        startup,
        amber,
        #[cfg(m17_test)]
        profile,
        #[cfg(not(m17_test))]
        None,
    )
    .is_err()
    {
        log(b"surfacedemo: session lookup grant and live watchdog required\n");
        return 1;
    }
    0
}
