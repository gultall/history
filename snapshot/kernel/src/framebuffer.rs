//! Boot-only adoption of a reserved firmware framebuffer; no firmware calls.
use crate::{arch, boot, sync::Lock};
use core::fmt::{self, Write};
use gultall_core::{
    Error, PAGE,
    framebuffer::{Buffered, Layout, Surface, Text},
};

use crate::graphics::Mode;

pub struct Descriptor {
    physical: u64,
    address: usize,
    layout: Layout,
}
impl Descriptor {
    fn adopt(fb: &gultall_core::boot::Display) -> Result<Self, Error> {
        fn color(mask: u32) -> Result<(u8, u8), Error> {
            let shift = mask.trailing_zeros();
            if shift == 32 {
                return Err(Error::Invalid);
            }
            let width = (mask >> shift).trailing_ones();
            if width != mask.count_ones() {
                return Err(Error::Invalid);
            }
            Ok((width as u8, shift as u8))
        }
        let layout = Layout::new(
            fb.width,
            fb.height,
            fb.stride,
            32,
            [color(fb.red)?, color(fb.green)?, color(fb.blue)?],
        )?;
        if layout.byte_len() as u64 > fb.bytes {
            return Err(Error::Invalid);
        }
        gultall_core::framebuffer::reserved_pages(
            fb.physical,
            layout.byte_len() as u64,
            boot::inventory()
                .iter()
                .map(|e| (e.base, e.len, e.kind == 7)),
        )?;
        Ok(Self {
            physical: fb.physical,
            layout,
            address: (gultall_core::boot::FRAMEBUFFER + (fb.physical & (PAGE - 1))) as usize,
        })
    }
}

/// Select the first supported, fully validated display. Malformed/absent output
/// leaves serial diagnostics operational and is reported as an M1 failure.
pub fn discover() -> Option<Descriptor> {
    let display = &boot::handoff().display;
    if display.bytes == 0 {
        return None;
    }
    match Descriptor::adopt(display) {
        Ok(descriptor) => Some(descriptor),
        Err(error) => {
            crate::serial::print(format_args!("FRAMEBUFFER rejected={error:?}\n"));
            None
        }
    }
}
struct Device {
    address: usize,
    visible: bool,
}
impl Surface for Device {
    fn get(&mut self, offset: usize) -> u8 {
        if !self.visible {
            return 0;
        }
        // SAFETY: the renderer bounds offsets to the reserved mapping, and the
        // framebuffer lock serializes reads with rendering writes.
        unsafe { ((self.address + offset) as *const u8).read_volatile() }
    }
    fn put(&mut self, offset: usize, byte: u8) {
        if !self.visible {
            return;
        }
        // SAFETY: text/splash renderers bound offsets to the reserved mapping.
        // Only the framebuffer lock or exclusive boot initializer accesses it.
        unsafe {
            ((self.address + offset) as *mut u8).write_volatile(byte);
        }
    }
    fn copy_span(&mut self, destination: usize, source: usize, bytes: usize) {
        if !self.visible {
            return;
        }
        let mut dst = self.address + destination;
        let mut src = self.address + source;
        let mut remaining = bytes;
        // SAFETY: Text supplies two in-mapping spans, with destination below
        // source. Naturally aligned qwords and the byte tail stay within those
        // spans. Forward copying preserves overlapping data; the framebuffer
        // lock excludes other access. REP performs every device read/write and
        // has a compiler memory clobber. No stack, allocator or scheduler use.
        unsafe {
            if (dst | src).is_multiple_of(8) {
                let words = remaining / 8;
                core::arch::asm!(
                    "cld",
                    "rep movsq",
                    inout("rdi") dst,
                    inout("rsi") src,
                    inout("rcx") words => _,
                    options(nostack)
                );
                remaining %= 8;
            }
            while remaining != 0 {
                (dst as *mut u8).write_volatile((src as *const u8).read_volatile());
                dst += 1;
                src += 1;
                remaining -= 1;
            }
        }
    }
    fn pixel(&mut self, offset: usize, color: u32, bytes: usize) {
        if !self.visible {
            return;
        }
        let address = self.address + offset;
        // SAFETY: the validated framebuffer layout bounds the entire packed pixel.
        // Widen only naturally aligned stores; arbitrary pitch/24-bit layouts
        // retain byte stores, avoiding unaligned volatile accesses or overrun.
        unsafe {
            if bytes == 4 && address.is_multiple_of(4) {
                (address as *mut u32).write_volatile(color);
            } else if bytes == 2 && address.is_multiple_of(2) {
                (address as *mut u16).write_volatile(color as u16);
            } else {
                for i in 0..bytes {
                    (address as *mut u8)
                        .add(i)
                        .write_volatile((color >> (i * 8)) as u8);
                }
            }
        }
    }
}
type ConsoleText = Text<Buffered<Device, crate::heap::IndexedBuffer>>;
struct Output {
    text: ConsoleText,
    splash: Option<gultall_core::splash::View>,
    splash_until: u64,
    desktop: bool,
    separate_scanout: bool,
    capturing: bool,
    replaying: bool,
    layout: Layout,
}
static OUTPUT: Lock<Option<Output>> = Lock::new(None);
// Bytes sent to the framebuffer while artwork owns scanout. The early boot
// transcript has its own budget because the timestamped log begins later and
// excludes private and userspace console diagnostics. Both use bounded storage.
const LOG_CAPACITY: usize = 128 * 1024;
const LOG_TRUNCATED: &[u8] = b"[Earlier boot messages omitted; see serial output]\n";
struct BootLog {
    entries: [u16; LOG_CAPACITY],
    start: usize,
    len: usize,
    omitted: bool,
    marker: usize,
}
static BOOT_LOG: Lock<BootLog> = Lock::new(BootLog {
    entries: [0; LOG_CAPACITY],
    start: 0,
    len: 0,
    omitted: false,
    marker: 0,
});

impl BootLog {
    /// Access only while holding OUTPUT, then BOOT_LOG. No locks nest in the
    /// opposite direction. Encoded bytes preserve the two console input paths.
    fn push(&mut self, index: u16) {
        if self.len == LOG_CAPACITY {
            self.start = (self.start + 1) % LOG_CAPACITY;
            self.len -= 1;
            self.omitted = true;
        }
        self.entries[(self.start + self.len) % LOG_CAPACITY] = index;
        self.len += 1;
    }

    fn step(&mut self, o: &mut Output) -> bool {
        if !o.replaying {
            return false;
        }
        if self.omitted && self.marker < LOG_TRUNCATED.len() {
            if o.text.byte(LOG_TRUNCATED[self.marker]) {
                self.marker += 1;
            }
        } else if self.len != 0 {
            let [byte, terminal] = self.entries[self.start].to_le_bytes();
            let consumed = if terminal != 0 {
                o.text.terminal_byte(byte)
            } else {
                o.text.byte(byte)
            };
            if consumed {
                self.start = (self.start + 1) % LOG_CAPACITY;
                self.len -= 1;
            }
        } else if !o.text.clear_line_step() {
            o.text.surface.force_write = false;
            o.replaying = false;
            o.capturing = false;
            return false;
        }
        true
    }
}

// WC stores must reach the device before another CPU can acquire the pixel/shadow
// lock. Fencing only at the end of a whole write allows an older CPU's buffered
// pixels to overwrite a newer writer after unlock, diverging from RAM shadow.
struct OutputGuard(crate::sync::Guard<'static, Option<Output>>);
impl core::ops::Deref for OutputGuard {
    type Target = Option<Output>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl core::ops::DerefMut for OutputGuard {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
impl Drop for OutputGuard {
    fn drop(&mut self) {
        arch::display_fence();
    } // before the inner guard unlocks
}
fn lock_output() -> OutputGuard {
    OutputGuard(OUTPUT.lock())
}
fn try_output() -> Option<OutputGuard> {
    OUTPUT.try_lock().map(OutputGuard)
}

/// Initialize the BSP console in the explicit WC aperture mapped by the loader.
pub fn init(descriptor: Option<&Descriptor>) {
    let Some(d) = descriptor else {
        crate::klog::public!(
            "FRAMEBUFFER unavailable: M1/M2 display criteria unverified; serial fallback"
        );
        return;
    };
    let splash = gultall_core::splash::supported(d.layout)
        .then(|| gultall_core::splash::View::new(d.layout));
    let text = Text::new(
        Buffered {
            device: Device {
                address: d.address,
                visible: splash.is_none(),
            },
            shadow: None,
            force_write: false,
        },
        d.layout,
    );
    *lock_output() = Some(Output {
        text,
        splash,
        splash_until: 0,
        desktop: false,
        separate_scanout: false,
        capturing: splash.is_some(),
        replaying: false,
        layout: d.layout,
    });
    if let Some(view) = splash {
        let build = crate::startup::build_label();
        let content = gultall_core::splash::Content::new(
            b"Detecting system hardware...",
            b"Starting kernel...",
            build.as_ref(),
            4,
        );
        // BSP-only scanout before AP release. Publish the text sink first so
        // panic can change display ownership between bounded spans.
        for y in 0..d.layout.height() {
            for x in (0..d.layout.width()).step_by(64) {
                let mut guard = lock_output();
                let o = guard.as_mut().unwrap();
                if o.splash.is_none() {
                    return;
                }
                let mut scanout = Device {
                    address: d.address,
                    visible: true,
                };
                view.span(&mut scanout, y, x, &content, false);
            }
        }
    } else {
        crate::serial::print(format_args!(
            "SPLASH unavailable: mode too small; text fallback\n"
        ));
    }
    if splash.is_some() {
        crate::serial::print(format_args!(
            "SPLASH ready: {}\n",
            core::str::from_utf8(crate::startup::version()).unwrap()
        ));
    }
    crate::klog::public!("BOOT 1: kernel entry; loader framebuffer active");
    #[cfg(any(feature = "qualification", feature = "boot-panic-test"))]
    if splash.is_some() && !arch::boot_splash_pause() {
        crate::serial::print(format_args!(
            "SPLASH display pause timed out; continuing boot\n"
        ));
    }
    crate::log!(
        "FRAMEBUFFER physical={:#x} width={} height={} stride={} bytes_per_pixel={} masks={:?}\n",
        d.physical,
        d.layout.width(),
        d.layout.height(),
        d.layout.pitch(),
        d.layout.bytes_per_pixel(),
        d.layout.masks()
    );
    crate::klog::event(format_args!(
        "FRAMEBUFFER width={} height={} stride={} bytes_per_pixel={}",
        d.layout.width(),
        d.layout.height(),
        d.layout.pitch(),
        d.layout.bytes_per_pixel()
    ));
    crate::klog::public!("Gultall framebuffer console");
}

/// Called by bootstrap after a keyboard can deliver Escape. Use the same
/// bounded framebuffer lock intervals as the stage painter. Any Escape or
/// graphics takeover during painting stops further artwork writes.
pub fn show_escape_hint() {
    let Some((view, width, address)) = lock_output()
        .as_ref()
        .and_then(|o| Some((o.splash?, o.layout.width(), o.text.surface.device.address)))
    else {
        return;
    };
    let mut scanout = Device {
        address,
        visible: true,
    };
    for y in view.escape_hint_rows() {
        for x in (0..width).step_by(64) {
            let guard = lock_output();
            if guard.as_ref().is_none_or(|o| o.splash.is_none()) {
                return;
            }
            view.escape_hint_span(&mut scanout, y, x);
        }
    }
}

/// Record the deadline after the hint is visible and a keyboard is active.
#[cfg(not(feature = "qualification"))]
pub fn start_boot_input_window() {
    let mut output = lock_output();
    let Some(o) = output.as_mut().filter(|o| o.splash.is_some()) else {
        return;
    };
    o.splash_until = crate::process::now().saturating_add(1_000_000_000);
    drop(output);
    crate::klog::public!("SPLASH input window open");
}

/// Wait before graphics changes either scanout, with no display lock held.
/// If details already own the display or funding fails, proceed immediately.
pub fn wait_for_boot_input() {
    let deadline = |output: &Option<Output>| {
        output
            .as_ref()
            .filter(|o| o.splash.is_some())
            .map_or(0, |o| o.splash_until)
    };
    let until = deadline(&lock_output());
    if crate::process::now() >= until {
        return;
    }
    let Ok(timer) = crate::process::TaskDeadline::new() else {
        return;
    };
    #[cfg(feature = "m42b-profile")]
    crate::performance::checkpoint("graphics-splash-wait-enter");
    while crate::process::now() < until && deadline(&lock_output()) != 0 {
        timer.park_until(until);
    }
    #[cfg(feature = "m42b-profile")]
    crate::performance::checkpoint("graphics-splash-wait-exit");
}

/// Select the regular text-console glyphs for the diagnostic boot profile.
pub fn diagnostic_terminal_font() {
    if let Some(output) = lock_output().as_mut() {
        output.text.set_diagnostic_terminal_font(true);
    }
}

/// During background replay, writers keep appending to the boot log until
/// the worker drains it. Explicit text recovery can take over the same cursor.
fn begin_details(o: &mut Output, background: bool) -> bool {
    if o.desktop || !o.capturing {
        return false;
    }
    o.capturing = background;
    if o.replaying {
        return false;
    }
    o.splash = None;
    o.text.request_clear();
    o.text.surface.device.visible = true;
    o.text.surface.force_write = true;
    o.replaying = true;
    true
}

fn drain_replay() {
    loop {
        let mut guard = lock_output();
        let Some(o) = guard.as_mut() else { return };
        if !o.replaying || !BOOT_LOG.lock().step(o) {
            return;
        }
    }
}

/// Escape only targets visible artwork. After graphics takes over, its own
/// input policy controls Escape. Fallback can still recover captured records.
pub fn escape() -> bool {
    let changed = lock_output()
        .as_mut()
        .is_some_and(|o| o.splash.is_some() && begin_details(o, false));
    if changed {
        drain_replay();
    }
    changed
}

fn show_details() -> bool {
    let changed = lock_output()
        .as_mut()
        .is_some_and(|o| begin_details(o, false));
    drain_replay();
    changed
}

/// Text profile or startup fallback. Never takes scanout away from graphics.
pub fn finish_splash() {
    if show_details() {
        crate::klog::public!("SPLASH complete: textual console active");
    } else {
        crate::klog::public!("SPLASH complete: textual console active (fallback)");
    }
}

/// Called after completing the first successful present on a separate scanout.
/// Replaying the firmware console must never delay graphics or log writers.
pub fn separate_graphics_presented() {
    let needed = lock_output()
        .as_mut()
        .is_some_and(|o| !core::mem::replace(&mut o.separate_scanout, true) && o.splash.is_some());
    if needed && let Ok(worker) = crate::task::construct_worker(replay_console as *const () as u64)
    {
        // SAFETY: transfers exclusive ownership of the new worker to the scheduler.
        unsafe { crate::task::publish_worker(worker) };
    }
    // If the worker cannot be funded, Escape and text recovery still own
    // the captured transcript. Serial and klog continue to receive records.
}

extern "C" fn replay_console() -> ! {
    if lock_output()
        .as_mut()
        .is_some_and(|o| begin_details(o, true))
    {
        #[cfg(feature = "m42b-profile")]
        crate::performance::checkpoint("graphics-console-replay-enter");
        drain_replay();
        #[cfg(feature = "m42b-profile")]
        crate::performance::checkpoint("graphics-console-replay-exit");
    }
    crate::task::finish_worker()
}

pub fn complete_startup() {
    {
        let mut guard = lock_output();
        if let Some(o) = guard.as_mut() {
            if o.desktop {
                if core::mem::take(&mut o.capturing) {
                    BOOT_LOG.lock().len = 0;
                }
                return;
            }
            if o.separate_scanout {
                return;
            }
        }
    }
    finish_splash();
}

/// Paint actual startup events without touching the text shadow. Startup reports
/// serialize with each other; Escape and display acquisition may stop the paint
/// at any span boundary.
pub fn stage(hardware: &[u8], stage: &[u8], progress: u8) {
    paint_status(gultall_core::splash::Content::new(
        hardware, stage, b"", progress,
    ));
}

pub fn startup_failure(hardware: &[u8], reason: &[u8]) {
    paint_status(gultall_core::splash::Content::failure(hardware, reason));
}

fn paint_status(content: gultall_core::splash::Content<'_>) {
    let Some((view, width, address)) = lock_output()
        .as_ref()
        .and_then(|o| Some((o.splash?, o.layout.width(), o.text.surface.device.address)))
    else {
        return;
    };
    let mut scanout = Device {
        address,
        visible: true,
    };
    for y in view.row_at(495)..view.row_at(682) {
        for x in (0..width).step_by(64) {
            let guard = lock_output();
            if guard.as_ref().is_none_or(|o| o.splash.is_none()) {
                return;
            }
            view.span(&mut scanout, y, x, &content, true);
        }
    }
}

/// BSP-only, after kernel root activation and before AP/clock publication. Fund
/// a complete RAM shadow first; partial allocation rolls back through Segmented.
/// Snapshot existing diagnostics once, in page-sized lock intervals. All later
/// ordinary and emergency text writes use the same buffered surface. No runtime
/// allocation, MMIO reads during scrolling, or changed framebuffer cache type.
pub fn buffer_console() {
    assert!(
        arch::CPUS
            .load(core::sync::atomic::Ordering::Acquire)
            .is_null(),
        "console buffering after CPU publication"
    );
    #[cfg(feature = "qualification")]
    crate::heap::qualify_cursor_buffer();
    let (address, len, splash) = {
        let output = lock_output();
        let Some(o) = output.as_ref() else {
            return;
        };
        (
            o.text.surface.device.address,
            o.layout.byte_len(),
            o.splash.is_some(),
        )
    };
    #[cfg(feature = "qualification")]
    for va in [address as u64, (address + len - 1) as u64] {
        let leaf = crate::memory::Space::lookup_root(
            crate::memory::ROOT.load(core::sync::atomic::Ordering::Acquire),
            va,
        )
        .unwrap()
        .unwrap();
        assert_eq!(leaf & 0x98, 0x88, "framebuffer must retain WC cache type");
    }
    let Ok(mut bytes) = crate::heap::Segmented::new(len).and_then(crate::heap::IndexedBuffer::new)
    else {
        crate::klog::public!("FRAMEBUFFER shadow unavailable: memory exhausted; direct fallback");
        return;
    };
    let mut offset = 0;
    // Allocator zeroes newly funded pages. While artwork is visible, the
    // shadow starts blank and does not retain splash pixels.
    for segment in bytes.segments_mut().filter(|_| !splash) {
        let _output = lock_output();
        for dst in segment.chunks_mut(8) {
            let src = address + offset;
            // SAFETY: BSP exclusively owns this validated framebuffer aperture;
            // every chunk is in bounds. Widen only complete aligned qwords.
            unsafe {
                if dst.len() == 8 && src.is_multiple_of(8) {
                    dst.copy_from_slice(&(src as *const u64).read_volatile().to_le_bytes());
                } else {
                    for (i, byte) in dst.iter_mut().enumerate() {
                        *byte = ((src + i) as *const u8).read_volatile();
                    }
                }
            }
            offset += dst.len();
        }
    }
    lock_output().as_mut().unwrap().text.surface.shadow = Some(bytes);
    crate::klog::public!("FRAMEBUFFER RAM shadow bytes={} scroll-device-reads=0", len);
}

/// Serialize at most one glyph, cell-copy or cell-clear per lock acquisition. IRQ masking
/// excludes diagnostic reentry; release between steps keeps high-resolution row
/// scrolling preemptible. No scheduler/allocator lock is held, and writers share all
/// pending-clear state under this same device lock. While artwork is visible,
/// retain the stream for Escape or text fallback instead of drawing over it.
pub fn write(bytes: &[u8]) -> bool {
    write_stream(bytes, false)
}
/// Ordinary userspace terminal stream. Parser, attributes, pending pixel work
/// and cursor are owned by OUTPUT, shared across writers and syscall chunks.
pub fn terminal_write(bytes: &[u8]) -> bool {
    write_stream(bytes, true)
}
fn write_stream(bytes: &[u8], terminal: bool) -> bool {
    let mut remaining = bytes;
    loop {
        let guard = lock_output();
        let Some(o) = guard.as_ref() else {
            return false;
        };
        if !o.capturing {
            drop(guard);
            write_text(remaining, terminal);
            return true;
        }
        if remaining.is_empty() {
            return true;
        }
        let (chunk, rest) = remaining.split_at(remaining.len().min(64));
        let mut log = BOOT_LOG.lock();
        for &byte in chunk {
            if byte == b'\t' && !terminal {
                for _ in 0..4 {
                    log.push(u16::from(b' '));
                }
            } else {
                log.push(u16::from_le_bytes([byte, u8::from(terminal)]));
            }
        }
        remaining = rest;
    }
}

fn write_text(bytes: &[u8], terminal: bool) {
    for &byte in bytes {
        let (byte, count) = if !terminal && byte == b'\t' {
            (b' ', 4)
        } else {
            (byte, 1)
        };
        for _ in 0..count {
            loop {
                let mut output = lock_output();
                let output = output.as_mut().unwrap();
                if output.replaying && BOOT_LOG.lock().step(output) {
                    continue;
                }
                let consumed = if terminal {
                    output.text.terminal_byte(byte)
                } else {
                    output.text.byte(byte)
                };
                if consumed {
                    break;
                }
            }
        }
    }
    loop {
        let mut output = lock_output();
        let output = output.as_mut().unwrap();
        if !output.text.clear_line_step() {
            if terminal {
                output.text.show_cursor();
            }
            break;
        }
    }
    arch::display_fence();
}

/// Only replace a live boot panel. No allocation, input wait, or normal
/// console lock acquisition is safe here. Serial retains the full report.
pub fn panic_panel(info: &core::panic::PanicInfo<'_>) -> bool {
    if !crate::input::has_keyboard() {
        return false;
    }
    struct Message([u8; 64], usize);
    impl Write for Message {
        fn write_str(&mut self, text: &str) -> fmt::Result {
            for byte in text.bytes() {
                if self.1 == self.0.len() {
                    self.0[61..].copy_from_slice(b"...");
                    return Err(fmt::Error);
                }
                self.0[self.1] = if byte.is_ascii_control() { b' ' } else { byte };
                self.1 += 1;
            }
            Ok(())
        }
    }
    let mut message = Message([0; 64], 0);
    let _ = write!(message, "{}", info.message());
    let Some(mut guard) = try_output() else {
        return false;
    };
    let Some(output) = guard.as_mut() else {
        return false;
    };
    let Some(view) = output.splash.take() else {
        return false;
    };
    let content = gultall_core::splash::Content::panic(&message.0[..message.1]);
    let mut surface = Device {
        address: output.text.surface.device.address,
        visible: true,
    };
    for y in 0..output.layout.height() {
        for x in (0..output.layout.width()).step_by(64) {
            view.span(&mut surface, y, x, &content, false);
        }
    }
    arch::display_fence();
    true
}

/// Fatal-path output never waits on the normal console lock. It is best effort
/// if another CPU or the faulting context already owns the framebuffer.
pub fn emergency(args: fmt::Arguments<'_>) {
    struct Emergency<'a>(&'a mut ConsoleText);
    impl Write for Emergency<'_> {
        fn write_str(&mut self, text: &str) -> fmt::Result {
            for byte in text.bytes() {
                while !self.0.byte(byte) {}
            }
            while self.0.clear_line_step() {}
            Ok(())
        }
    }
    if let Some(mut output) = try_output()
        && let Some(output) = output.as_mut()
    {
        if core::mem::take(&mut output.desktop) {
            output.text.surface.device.visible = true;
            output.text.surface.force_write = true;
            output.text.request_clear();
        }
        begin_details(output, false);
        while output.replaying && BOOT_LOG.lock().step(output) {}
        output.text.set_diagnostic_terminal_font(false);
        let _ = Emergency(&mut output.text).write_fmt(args);
        arch::display_fence();
    }
}

/// Clear through the same bounded state machine as ordinary output. Concurrent
/// writers drain pending clearing before rendering, so no glyph races pixel IO.
pub fn clear() -> Result<(), i64> {
    loop {
        let mut guard = lock_output();
        let o = guard.as_mut().ok_or(-95)?;
        if o.replaying && BOOT_LOG.lock().step(o) {
            continue;
        }
        o.text.request_clear();
        break;
    }
    loop {
        let mut guard = lock_output();
        let o = guard.as_mut().ok_or(-95)?;
        if !o.text.clear_line_step() {
            break;
        }
    }
    arch::display_fence();
    Ok(())
}

/// The session serializer excludes ordinary writes and controls while this
/// drains accepted pixel work. Diagnostics may interleave, using OUTPUT too.
pub fn recover_terminal() -> Result<(), i64> {
    #[cfg(feature = "console-tests")]
    if crate::console_tests::FAIL_RESET.load(core::sync::atomic::Ordering::Acquire) {
        return Err(-5);
    }
    crate::i8042::drain_leds()?;
    loop {
        let mut guard = lock_output();
        let output = guard.as_mut().ok_or(-5)?;
        if !output.text.clear_line_step() {
            output.text.recover_terminal();
            break;
        }
    }
    arch::display_fence();
    crate::serial::write(b"\x18\x1b[0m\x1b[?25h");
    Ok(())
}

/// Read the validated text grid under the existing output lock. No mutation.
pub fn geometry() -> Result<(u64, u64), i64> {
    let guard = lock_output();
    let (columns, rows) = guard.as_ref().ok_or(-95)?.text.geometry();
    if columns == 0 || rows == 0 {
        return Err(-95);
    }
    Ok((columns as u64, rows as u64))
}

// The desktop presents tightly packed BGRX. The firmware may pad rows and
// order the RGB channels differently. Use the established WC aperture.
pub fn desktop_mode() -> Option<Mode> {
    let guard = lock_output();
    let layout = guard.as_ref()?.layout;
    if layout.bytes_per_pixel() != 4 || !layout.pitch().is_multiple_of(4) {
        return None;
    }
    Mode::new(
        0,
        u32::try_from(layout.width()).ok()?,
        u32::try_from(layout.height()).ok()?,
    )
}

/// The graphics worker owns the switch, the initial clear and every later
/// write. The output lock excludes text output and fences each WC batch.
pub fn desktop_begin(mode: Mode) -> Result<(), i64> {
    loop {
        let mut guard = lock_output();
        let o = guard.as_mut().ok_or(-19)?;
        if o.desktop {
            return Err(-16);
        }
        // The firmware scanout is now needed by graphics. Stop an automatic
        // background replay at this boundary and retain the unread transcript.
        if o.capturing && core::mem::take(&mut o.replaying) {
            o.text.surface.force_write = false;
        }
        if o.replaying && BOOT_LOG.lock().step(o) {
            continue;
        }
        o.splash = None;
        o.desktop = true;
        o.text.surface.device.visible = false;
        break;
    }
    let zeros = [0; 1024];
    for offset in (0..mode.bytes).step_by(zeros.len()) {
        desktop_write(
            mode,
            offset,
            &zeros[..(mode.bytes - offset).min(zeros.len())],
        );
    }
    Ok(())
}

pub fn desktop_end() {
    {
        let mut guard = lock_output();
        let Some(o) = guard.as_mut() else { return };
        if !core::mem::take(&mut o.desktop) {
            return;
        }
        o.text.surface.device.visible = true;
        o.text.surface.force_write = true;
        o.text.request_clear();
    }
    // Text writers may also drain the clear. The graphics worker serializes
    // release with the next acquire. Never wait with OUTPUT locked.
    let mut guard = lock_output();
    while guard.as_mut().unwrap().text.clear_line_step() {
        drop(guard);
        guard = lock_output();
    }
    guard.as_mut().unwrap().text.surface.force_write = false;
}

/// A span from the validated staging chain. Iterate one row or 1 KiB at
/// a time to bound IRQ-off work. Do not overwrite pitch padding.
pub fn desktop_write(mode: Mode, mut offset: usize, mut bytes: &[u8]) {
    assert!((offset | bytes.len()).is_multiple_of(4));
    assert!(
        offset
            .checked_add(bytes.len())
            .is_some_and(|end| end <= mode.bytes)
    );
    let stride = mode.stride as usize;
    while !bytes.is_empty() {
        let x = offset % stride;
        let count = bytes.len().min(stride - x).min(1024);
        let mut guard = lock_output();
        let o = guard.as_mut().unwrap();
        if !o.desktop {
            return;
        }
        assert_eq!(stride, o.layout.width() * 4);
        assert!(offset / stride < o.layout.height());
        let dst = offset / stride * o.layout.pitch() + x;
        let masks = o.layout.masks();
        let mut scanout = Device {
            address: o.text.surface.device.address,
            visible: true,
        };
        for (i, &[b, g, r, _]) in bytes[..count].as_chunks::<4>().0.iter().enumerate() {
            let pixel = match masks {
                [(8, 16), (8, 8), (8, 0)] => u32::from_le_bytes([b, g, r, 0]),
                [(8, 0), (8, 8), (8, 16)] => u32::from_le_bytes([r, g, b, 0]),
                _ => o.layout.rgb([r, g, b]),
            };
            scanout.pixel(dst + i * 4, pixel, 4);
        }
        bytes = &bytes[count..];
        offset += count;
    }
}
