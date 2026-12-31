#![cfg_attr(not(test), no_std)]

#[path = "compositor/clipboard.rs"]
mod clipboard;
mod clipboard_wire;
#[path = "compositor/damage.rs"]
mod damage;
mod desktop;
mod desktop_geometry;
mod desktop_icon;
#[cfg(m17_test)]
#[path = "compositor_fixture.rs"]
mod fixture;
#[path = "lib/fs.rs"]
#[allow(dead_code)] // Power uses only the report reader's file operations.
mod fs;
mod graphics_trace;
#[path = "compositor/hover.rs"]
mod hover;
#[path = "compositor/m36i.rs"]
mod m36i;
#[path = "compositor/paint.rs"]
mod paint;
#[path = "lib/panel_status.rs"]
mod panel_status;
#[path = "compositor/power.rs"]
mod power;
#[path = "compositor/releases.rs"]
mod releases;
mod saver;
mod shell_protocol;
#[path = "compositor/shell_role.rs"]
mod shell_role;
#[path = "lib/buffer.rs"]
mod storage;
use storage as buffer;
#[path = "compositor/switcher.rs"]
mod switcher;
#[path = "lib/system_report.rs"]
#[allow(dead_code)] // Power reads a single report object.
mod system_report;
mod tray_wire;
#[cfg(not(any(test, m17_test)))]
#[path = "lib/ui_font.rs"]
#[allow(dead_code)] // Each payload uses the relevant shared entry points.
mod ui_font;
#[path = "compositor/window.rs"]
mod window;

use core::{
    cell::UnsafeCell,
    mem::{forget, size_of},
    ptr::NonNull,
    sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering},
};
use damage::Visual;
use desktop::*;
use gultall_settings::jsonc;
use gultall_syscall as p;
use shell_protocol::{self as wire, ICON_SIDE};
use storage::Buffer;
use window::{Point, Rect, Title, Windows};

// Bound the output mode handled by this software renderer. Client state and
// surfaces are limited by fallible memory funding rather than a window quota.
const RENDERER_STACK: u64 = 128 * 1024;
// The launcher calls the PNG decoder and sorts application records on its own
// native stack. It does not borrow the renderer or input worker's stack.
const SHELL_ROLE_STACK: u64 = 128 * 1024;
// Managed peers can decode bounded icon artwork on their own workers.
const MANAGED_STACK: u64 = 32 * 1024;
const FRAME_BUDGET: usize = wire::FRAME_BUDGET;
// The cadence fixture isolates event and animation wakes from maintenance.
const DEADLINE_TEST: bool = option_env!("GULTALL_M19D_DEADLINE_TEST").is_some();
const HEARTBEAT_PERIOD: u64 = if DEADLINE_TEST {
    10_000_000_000
} else {
    250_000_000
};
const EVENT_RETRY: u64 = 1_000_000;
// A blocked receiver can be preempted while its queue is full. Retry at
// 1, 2, 4, 8, 16 and 32 ms backoffs, then await an external notification.
const EVENT_RETRIES: u32 = 7;
const STARTUP_WORKERS: u64 = if cfg!(m17_test) { 6 } else { 8 };
// Internal mode, never accepted from the ordinary window rendezvous.
const TRAY_CONNECTION: u64 = 1 << 63;
const TRACE: bool = option_env!("GULTALL_M19D_TRACE").is_some();
const VERIFY_DAMAGE: bool = option_env!("GULTALL_M19D_VERIFY_DAMAGE").is_some();

fn trace(args: core::fmt::Arguments<'_>) {
    if !TRACE {
        return;
    }
    use core::fmt::Write;
    struct Record {
        bytes: [u8; 192],
        used: usize,
    }
    impl Write for Record {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            let end = self.used + s.len();
            self.bytes
                .get_mut(self.used..end)
                .ok_or(core::fmt::Error)?
                .copy_from_slice(s.as_bytes());
            self.used = end;
            Ok(())
        }
    }
    let mut record = Record {
        bytes: [0; 192],
        used: 0,
    };
    if writeln!(record, "M19d {args}").is_ok() {
        log(&record.bytes[..record.used]);
    }
}

fn trace_time() -> u64 {
    if TRACE { p::monotonic_time() } else { 0 }
}
const INVENTORY_BYTES: usize = 64 * 1024;
const REPORT_CAPACITY: usize = 64;
const REPLY_SLOTS: usize = 4;
#[cfg(m17_test)]
static IMAGE_BYTES: AtomicUsize = AtomicUsize::new(0);
static READY: AtomicU64 = AtomicU64::new(0);
static REPAINT: Wake = Wake::new();
static EXPORT_TRACE: AtomicBool = AtomicBool::new(false);
static EVENTS: Wake = Wake::new();
static EVENTS_CHANGED: AtomicBool = AtomicBool::new(false);
static REPEAT_REARMED: AtomicU32 = AtomicU32::new(0);
static SCENE: SceneLock = SceneLock {
    mutex: AtomicU64::new(0),
    value: UnsafeCell::new(Scene::new()),
};

#[cfg(not(test))]
#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    panic_log("compositor", info)
}

fn stop(message: &[u8]) -> ! {
    log(message);
    p::exit_status(1)
}

fn log_error(prefix: &[u8], error: i64) {
    let mut bytes = [0u8; 96];
    let mut n = prefix.len();
    bytes[..n].copy_from_slice(prefix);
    if error < 0 {
        bytes[n] = b'-';
        n += 1;
    }
    let mut digits = [0; 20];
    let decimal = decimal(error.unsigned_abs(), &mut digits);
    bytes[n..n + decimal.len()].copy_from_slice(decimal);
    n += decimal.len();
    bytes[n] = b'\n';
    log(&bytes[..=n]);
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

#[repr(C)]
struct Image {
    refs: AtomicUsize,
    width: usize,
    height: usize,
    mapping_bytes: usize,
    data_bytes: usize,
    revision: AtomicU64,
    external: Option<Mapping>,
    release: Option<releases::Notice>,
}

struct ImageRef(NonNull<Image>);

// SAFETY: ownership is refcounted. Only a private pending owner can mutate
// pixel storage. Scene publication changes it to shared immutable storage.
unsafe impl Send for ImageRef {}

impl ImageRef {
    fn new(width: usize, height: usize) -> Result<Self> {
        let data_bytes = width
            .checked_mul(height)
            .and_then(|n| n.checked_mul(4))
            .ok_or(-22)?;
        let allocation = data_bytes
            .checked_add(size_of::<Image>())
            .and_then(|n| n.checked_next_multiple_of(4096))
            .ok_or(-22)?;
        let storage = Mapping::new(allocation)?;
        #[cfg(m17_test)]
        fixture::charge_image(allocation)?;
        let ptr = storage.ptr.cast::<Image>();
        // SAFETY: owned, aligned mapping with enough room for header and pixels.
        unsafe {
            ptr.as_ptr().write(Image {
                refs: AtomicUsize::new(1),
                width,
                height,
                mapping_bytes: allocation,
                data_bytes,
                revision: AtomicU64::new(0),
                external: None,
                release: None,
            });
        }
        forget(storage);
        Ok(Self(ptr))
    }

    fn from_surface(
        width: usize,
        height: usize,
        data_bytes: usize,
        pixels: Mapping,
        release: releases::Notice,
    ) -> Result<Self> {
        let storage = Mapping::new(size_of::<Image>())?;
        let ptr = storage.ptr.cast::<Image>();
        // SAFETY: storage is aligned private memory for the image header.
        unsafe {
            ptr.as_ptr().write(Image {
                refs: AtomicUsize::new(1),
                width,
                height,
                mapping_bytes: storage.size,
                data_bytes,
                revision: AtomicU64::new(0),
                external: Some(pixels),
                release: Some(release),
            });
        }
        forget(storage);
        Ok(Self(ptr))
    }

    fn activate_release(&mut self) {
        assert_eq!(self.info().refs.load(Ordering::Relaxed), 1);
        // SAFETY: this pending image is private until the scene swap.
        if let Some(release) = unsafe { &mut self.0.as_mut().release } {
            release.published = true;
        }
    }

    fn same_storage(&self, other: &Self) -> bool {
        self.0 == other.0
    }

    fn info(&self) -> &Image {
        // SAFETY: this reference is itself a live allocation pin.
        unsafe { self.0.as_ref() }
    }

    fn copy_pending(&mut self, offset: usize, bytes: &[u8]) {
        assert_eq!(self.info().refs.load(Ordering::Relaxed), 1);
        assert!(self.info().external.is_none());
        assert!(offset <= self.info().data_bytes && bytes.len() <= self.info().data_bytes - offset);
        // SAFETY: pending storage is private and the byte interval was checked.
        unsafe {
            self.0
                .as_ptr()
                .add(1)
                .cast::<u8>()
                .add(offset)
                .copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
        }
    }

    fn from_icon(png: &[u8]) -> Result<Self> {
        let image = Self::new(ICON_SIDE, ICON_SIDE)?;
        // SAFETY: the new image is private and its aligned payload has exactly
        // this many pixels. Initialize margins before the decoder draws.
        let pixels = unsafe {
            &mut *image
                .0
                .as_ptr()
                .add(1)
                .cast::<[u32; ICON_SIDE * ICON_SIDE]>()
        };
        pixels.fill(0);
        desktop_icon::decode_into(png, pixels)?;
        Ok(image)
    }

    fn pixels(&self) -> &[u32] {
        // SAFETY: header size preserves u32 alignment; a pin prevents release.
        // Renderer owns only references obtained after immutable publication.
        unsafe {
            let pixels = self.info().external.as_ref().map_or_else(
                || self.0.as_ptr().add(1).cast(),
                |mapping| mapping.ptr.as_ptr().cast(),
            );
            core::slice::from_raw_parts(pixels, self.info().data_bytes / 4)
        }
    }
}

impl Clone for ImageRef {
    fn clone(&self) -> Self {
        self.info().refs.fetch_add(1, Ordering::Relaxed);
        Self(self.0)
    }
}

impl Drop for ImageRef {
    fn drop(&mut self) {
        if self.info().refs.fetch_sub(1, Ordering::AcqRel) == 1 {
            let bytes = self.info().mapping_bytes;
            // SAFETY: the final owner has exclusive release authority.
            unsafe { self.0.as_ptr().drop_in_place() };
            drop(Mapping {
                ptr: self.0.cast(),
                size: bytes,
            });
            #[cfg(m17_test)]
            IMAGE_BYTES.fetch_sub(bytes, Ordering::AcqRel);
            #[cfg(m17_test)]
            fixture::image_released(self.0.as_ptr() as usize);
        }
    }
}

struct Pending {
    image: ImageRef,
    used: usize,
    patch: Option<PixelRect>,
    serial: Option<u64>,
}

impl Pending {
    fn bytes(&self) -> usize {
        self.patch.map_or_else(
            || self.image.info().data_bytes,
            |rect| rect.width * rect.height * 4,
        )
    }

    fn append(&mut self, mut bytes: &[u8]) {
        if let Some(rect) = self.patch {
            let stride = self.image.info().width * 4;
            let row_bytes = rect.width * 4;
            while !bytes.is_empty() {
                let row = self.used / row_bytes;
                let column = self.used % row_bytes;
                let count = bytes.len().min(row_bytes - column);
                let offset = (rect.y + row) * stride + rect.x * 4 + column;
                self.image.copy_pending(offset, &bytes[..count]);
                self.used += count;
                bytes = &bytes[count..];
            }
        } else {
            self.image.copy_pending(self.used, bytes);
            self.used += bytes.len();
        }
    }
}

fn allocate_image(width: usize, height: usize) -> Result<ImageRef> {
    #[cfg(m17_test)]
    return fixture::allocate_image(width, height);
    #[cfg(not(m17_test))]
    ImageRef::new(width, height)
}

struct Peer {
    reply: Handle,
    updates: Handle,
    thread: Option<Handle>,
    touched: u64,
    retiring: bool,
    done: bool,
    image: Option<ImageRef>,
    image_serial: Option<u64>,
    pixel_copy_bytes: u64,
    icon: Option<ImageRef>,
    managed: bool,
    options: u64,
    owner: Option<window::WindowKey>,
    receive_buffer: Option<Mapping>,
    releases: Option<releases::Releases>,
    title: Option<Title>,
    task_actions: task_actions::Registration,
    tray: Buffer<tray_wire::Registration>,
    tray_event: Option<window::Event>,
}

struct Slot {
    clipboard: Option<ClipboardLink>,
    reserved: bool,
    peer: Option<Peer>,
    damage: SurfaceDamage,
    retry: EventRetry,
}

impl Slot {
    fn reserved() -> Self {
        Self {
            clipboard: None,
            reserved: true,
            peer: None,
            damage: SurfaceDamage::None,
            retry: EventRetry::new(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Pointer {
    x: usize,
    y: usize,
    alternate: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SurfaceDamage {
    None,
    Full,
    Patch(Rect),
}

impl SurfaceDamage {
    fn merge(&mut self, patch: Option<PixelRect>) {
        *self = match (*self, patch) {
            (Self::Full, _) | (_, None) => Self::Full,
            (previous, Some(rect)) => {
                let rect = Rect::new(
                    rect.x as i32,
                    rect.y as i32,
                    rect.width as i32,
                    rect.height as i32,
                );
                Self::Patch(match previous {
                    Self::Patch(area) => area.union(rect),
                    _ => rect,
                })
            }
        };
    }

    fn output(self, content: Rect) -> Option<Rect> {
        match self {
            Self::None => None,
            Self::Full => Some(content),
            Self::Patch(rect) => Some(content.intersection(Rect::new(
                content.x + rect.x,
                content.y + rect.y,
                rect.w,
                rect.h,
            ))),
        }
    }
}

use gultall_settings::input_preferences::Preferences;

struct Scene {
    preferences: Preferences,
    primary_right: bool,
    pointer_remainder: (i64, i64),
    slots: Buffer<Slot>,
    capacity: usize,
    prepared_render: Option<RenderStorage>,
    width: usize,
    height: usize,
    pointer: Pointer,
    dirty: bool,
    image_admission: bool,
    input: Option<Input>,
    windows: Windows,
    shell_role: shell_role::Role,
    generic_icon: Option<ImageRef>,
    lock_generation: u64,
    handing_off: bool,
    last_activity: u64,
    saver: gultall_settings::power_preferences::Saver,
    // An active locked animation is owned solely by the unlock greeter.
    saving: Option<bool>,
    clock_sample: Option<[u32; 6]>,
    lock_saver: Option<bool>,
    authorizing: bool,
    prompt_announced: bool,
    lock_after_prompt: bool,
    can_lock: bool,
    lock_on_lid_close: bool,
    lid_close_sequence: Option<u64>,
    next_tray_revision: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LidSample {
    Supported(u64),
    Unsupported,
    Unavailable,
}

fn lid_sample() -> LidSample {
    #[cfg(m44b_panel_test)]
    if M44B_FAIL_NEXT_LID_READ.swap(false, Ordering::AcqRel) {
        log(b"M44B: simulated final lid report failure\n");
        return LidSample::Unavailable;
    }
    match crate::panel_status::read() {
        Ok(Some((_, closes))) => LidSample::Supported(closes),
        Ok(None) => LidSample::Unsupported,
        Err(_) => LidSample::Unavailable,
    }
}

impl Scene {
    const fn new() -> Self {
        Self {
            slots: Buffer::new(),
            capacity: 0,
            prepared_render: None,
            width: 0,
            height: 0,
            pointer: Pointer {
                x: 0,
                y: 0,
                alternate: false,
            },
            dirty: true,
            image_admission: false,
            input: None,
            windows: Windows::new(),
            preferences: Preferences::DEFAULT,
            primary_right: false,
            pointer_remainder: (0, 0),
            shell_role: shell_role::Role::new(),
            generic_icon: None,
            lock_generation: 0,
            handing_off: false,
            last_activity: 0,
            saver: gultall_settings::power_preferences::Saver {
                minutes: 0,
                flurry: false,
                lock: false,
            },
            saving: None,
            clock_sample: None,
            lock_saver: None,
            authorizing: false,
            prompt_announced: false,
            lock_after_prompt: false,
            can_lock: false,
            lock_on_lid_close: false,
            lid_close_sequence: None,
            next_tray_revision: 1,
        }
    }

    fn observe_lid_sample(&mut self, generation: u64, pending: bool, closes: u64) -> (bool, bool) {
        // Reject samples captured before a handoff completed (including
        // obsolete lease latch results) and ignore maintenance polls while
        // already in a non-authorization lock handoff.
        if generation != self.lock_generation || (self.handing_off && !self.authorizing) {
            return (false, false);
        }
        let changed = match self.lid_close_sequence {
            Some(prior) if closes > prior => {
                self.lid_close_sequence = Some(closes);
                true
            }
            Some(_) => false,
            None => {
                // Only establish a brand-new baseline while the desktop lease is
                // armed; during an unarmed authorization prompt, keep None so
                // resume fails closed until a trustworthy baseline exists.
                if !self.handing_off {
                    self.lid_close_sequence = Some(closes);
                }
                false
            }
        };
        if pending || (changed && self.lock_on_lid_close) {
            if self.handing_off {
                if self.authorizing && !self.lock_after_prompt {
                    self.lock_after_prompt = true;
                    return (true, self.prompt_announced);
                }
                return (true, false);
            }
            self.handoff_to_lock();
            return (true, false);
        }
        (false, false)
    }

    fn lid_lock_before_resume(
        &mut self,
        owner_unlocked: bool,
        pending: bool,
        panel_supported: bool,
        sample: LidSample,
    ) -> bool {
        if owner_unlocked {
            self.lid_close_sequence = match sample {
                LidSample::Supported(now) => Some(now),
                LidSample::Unsupported | LidSample::Unavailable => None,
            };
            self.authorizing = false;
            self.lock_after_prompt = false;
            return false;
        }
        let (changed, untrusted) = match sample {
            LidSample::Supported(now) => match self.lid_close_sequence {
                Some(prior) if now > prior => {
                    self.lid_close_sequence = Some(now);
                    (true, false)
                }
                Some(_) => (false, false),
                // A supported sample without a prior baseline means coverage
                // over the unarmed interval is uncertain. Keep the baseline
                // unknown across preliminary checks and require authentication
                // immediately whenever lock-on-close is enabled.
                None => (false, true),
            },
            LidSample::Unsupported | LidSample::Unavailable => (false, panel_supported),
        };
        let need_lock =
            self.lock_after_prompt || pending || ((changed || untrusted) && self.lock_on_lid_close);
        if need_lock {
            self.authorizing = false;
            self.lock_after_prompt = false;
        }
        need_lock
    }

    /// The input worker and idle decision serialize on the scene lock. Once
    /// a trusted handoff wins, only init can return the seat.
    fn activity(&mut self, now: u64, entries: &mut [p::SeatEntry]) -> bool {
        self.last_activity = now;
        if self.saving.take().is_some() {
            // The input worker owns these snapshots. Mirror the cancellation
            // on every source before consuming the whole wake report, including
            // any releases. Later releases without fresh presses are ignored.
            for entry in entries {
                entry.keys.fill(0);
            }
            self.clock_sample = None;
            self.dirty = true;
            return true;
        }
        false
    }

    fn check_idle(&mut self, now: u64) {
        if self.last_activity == 0 {
            self.last_activity = now;
        }
        if !self.can_lock
            || self.handing_off
            || self.saving.is_some()
            || self.saver.minutes == 0
            || now.saturating_sub(self.last_activity)
                < u64::from(self.saver.minutes) * 60_000_000_000
        {
            return;
        }
        if self.saver.lock {
            self.lock_saver = Some(self.saver.flurry);
            self.handoff_to_lock();
        } else {
            // Stop repeat and cancel grabs before hiding the desktop. Never
            // turn a release over the saver into a click or file drop.
            self.windows.input_reset();
            self.shell_role.set_modifiers(self.windows.locks() << 3);
            self.shell_role.reconcile_buttons(0, 0);
            self.saving = Some(self.saver.flurry);
            self.dirty = true;
        }
    }

    fn begin_session_lock(&mut self) -> Result<()> {
        if !self.can_lock || self.shell_role.modal || self.handing_off {
            return Err(-13);
        }
        self.handoff_to_lock();
        Ok(())
    }

    fn handoff_to_lock(&mut self) {
        if !self.shell_role.modal {
            self.shell_role.security(&mut self.windows);
        }
        self.handing_off = true;
        self.dirty = true;
    }

    fn reserve_capacity(&mut self, capacity: usize) -> Result<()> {
        let render = RenderStorage::fund(capacity)?;
        self.slots.reserve(capacity)?;
        self.windows.reserve(capacity)?;
        // Publish funding last. An unsuccessful reserve leaves all published
        // indices usable and retains any successfully grown backing for retry.
        self.prepared_render = Some(render);
        self.capacity = capacity;
        Ok(())
    }

    fn reserve_slot(&mut self) -> Result<usize> {
        #[cfg(m17_test)]
        if fixture::connection_limit_reached(&self.slots) {
            return Err(-12);
        }
        if let Some(index) = self.slots.iter().position(|slot| !slot.reserved) {
            self.slots[index] = Slot::reserved();
            return Ok(index);
        }
        let index = self.slots.len();
        if index == self.capacity {
            let needed = index.checked_add(1).ok_or(-12)?;
            let growth = self.capacity.saturating_mul(2).max(needed);
            if self.reserve_capacity(growth).is_err() {
                self.reserve_capacity(needed)?;
            }
        }
        self.slots.push(Slot::reserved());
        self.windows.add_slot();
        Ok(index)
    }

    fn release_slot(&mut self, index: usize) -> bool {
        self.slots[index].reserved = false;
        if self.slots.iter().any(|slot| slot.reserved) {
            return false;
        }
        // No running, starting or retiring worker can still index these tables.
        // Replace the renderer's workspace at its next snapshot boundary.
        self.slots = Buffer::new();
        self.windows.release_slots();
        self.capacity = 0;
        self.prepared_render = Some(RenderStorage::new());
        self.dirty = true;
        true
    }

    fn resize(&mut self, width: usize, height: usize) {
        if self.width == 0 {
            self.pointer.x = width / 2;
            self.pointer.y = height / 2;
        } else {
            self.pointer.x = self.pointer.x.min(width - 1);
            self.pointer.y = self.pointer.y.min(height - 1);
        }
        self.width = width;
        self.height = height;
        self.dirty = true;
        self.shell_role.reset();
        self.update_work_area();
    }

    fn update_work_area(&mut self) {
        let reserve = self.shell_role.panel_height();
        self.windows.set_work_area(
            self.width as i32,
            (self.height as i32 - reserve).max(1),
            self.pointer.position(),
        );
    }
}

impl Pointer {
    fn position(self) -> Point {
        Point {
            x: self.x as i32,
            y: self.y as i32,
        }
    }
}

struct SceneLock {
    mutex: AtomicU64,
    value: UnsafeCell<Scene>,
}

// SAFETY: the native mutex serializes all accesses and Rust borrows to Scene.
unsafe impl Sync for SceneLock {}

impl SceneLock {
    fn with<T>(&self, f: impl FnOnce(&mut Scene) -> T) -> T {
        let h = self.mutex.load(Ordering::Acquire);
        // SAFETY: the handle was installed before workers were started.
        if unsafe { p::mutex_lock(h) } != 0 {
            stop(b"compositor: scene lock failure\n");
        }
        // SAFETY: the native mutex gives this continuation the only mutable borrow.
        let value = f(unsafe { &mut *self.value.get() });
        // SAFETY: the scene borrow ended and this continuation still holds h.
        if unsafe { p::mutex_unlock(h) } != 0 {
            stop(b"compositor: scene unlock failure\n");
        }
        value
    }
}

// One permit is enough: the consumer drains current work under the scene
// lock. A mutation during that drain leaves a permit for the next pass.
struct Wake(AtomicU64);

impl Wake {
    const fn new() -> Self {
        Self(AtomicU64::new(0))
    }

    fn install(&self) -> Result<Handle> {
        let descriptor = p::SemaphoreDesc {
            size: 40,
            version: 1,
            flags: 0,
            initial: 0,
            maximum: 1,
        };
        // SAFETY: initialized private descriptor; run retains the returned handle.
        let handle = Handle::new(unsafe { p::semaphore_create(&descriptor as *const _ as u64) })?;
        self.0.store(handle.0, Ordering::Release);
        Ok(handle)
    }

    fn signal(&self) {
        let handle = self.0.load(Ordering::Acquire);
        // SAFETY: workers only use installed handles owned by the renderer.
        match unsafe { p::semaphore_release(handle) } {
            0 | -75 => {}
            _ => stop(b"compositor: wake failed\n"),
        }
    }

    fn wait(&self) -> Result<()> {
        // SAFETY: startup publishes the semaphore before releasing the gate.
        status(unsafe { p::semaphore_acquire(self.0.load(Ordering::Acquire)) }).map(|_| ())
    }
}

fn bounded_send(handle: u64, bytes: &[u8], attachment: Option<&p::Attachment>) -> Result<()> {
    let deadline = p::monotonic_time().saturating_add(REPLY_DEADLINE);
    loop {
        match send(handle, bytes, attachment) {
            Err(-11) if p::monotonic_time() < deadline => sleep(TICK)?,
            result => return result,
        }
    }
}

fn reply(handle: u64, operation: u64, status: i64) -> Result<()> {
    bounded_send(handle, &header(REPLY, status as u64, operation), None)
}

fn check_configure(
    current: Option<Configure>,
    serial: Option<u64>,
    extent: Option<(u64, u64)>,
) -> Result<()> {
    match (current, serial) {
        (None, None) => Ok(()),
        (Some(current), Some(serial)) => {
            if current.serial != serial {
                return Err(STALE_CONFIGURE);
            }
            if extent
                .is_some_and(|size| size != (u64::from(current.width), u64::from(current.height)))
            {
                return Err(-22);
            }
            Ok(())
        }
        _ => Err(-22),
    }
}

#[test]
fn copied_configure_checks_distinguish_legacy_stale_and_wrong_extent() {
    let current = Configure::new(3, Configure::extent(100, 64));
    assert_eq!(
        check_configure(current, Some(1), Some((100, 64))),
        Err(STALE_CONFIGURE)
    );
    assert_eq!(check_configure(current, Some(3), Some((100, 63))), Err(-22));
    assert_eq!(check_configure(current, None, Some((100, 64))), Err(-22));
    assert_eq!(check_configure(current, Some(3), Some((100, 64))), Ok(()));
    assert_eq!(check_configure(None, None, Some((100, 64))), Ok(()));
    assert_eq!(check_configure(None, Some(3), Some((100, 64))), Err(-22));
    assert_eq!(request_serial(BEGIN_SERIAL, &[7; 7]), Err(-22));
    assert_eq!(request_serial(BEGIN_PATCH_SERIAL, &[0; 8]), Err(-22));
    assert_eq!(
        request_serial(PATCH_COMMIT_SERIAL, &[1, 0, 0, 0, 0, 0, 0, 0, 42]),
        Ok((Some(1), &[42][..]))
    );
}

fn request_serial(operation: u64, body: &[u8]) -> Result<(Option<u64>, &[u8])> {
    if matches!(
        operation,
        BEGIN_SERIAL | BEGIN_PATCH_SERIAL | PATCH_COMMIT_SERIAL
    ) {
        let (serial, tail) = body.split_first_chunk::<8>().ok_or(-22)?;
        let serial = u64::from_le_bytes(*serial);
        if serial == 0 {
            return Err(-22);
        }
        Ok((Some(serial), tail))
    } else {
        Ok((None, body))
    }
}

fn begin_patch(index: usize, rect: PixelRect, serial: Option<u64>) -> Result<Pending> {
    let source = SCENE.with(|s| {
        // A patch targets the peer's immutable base. Its publication can
        // proceed while the output lease is being reacquired.
        let peer = s.slots[index].peer.as_ref().unwrap();
        if !peer.managed {
            return Err(-22);
        }
        if (peer.options & CONNECTION_SERIAL != 0) != serial.is_some() {
            return Err(-22);
        }
        check_configure(s.windows.configure(index), serial, None)?;
        if serial.is_some() && peer.image_serial != serial {
            return Err(STALE_CONFIGURE);
        }
        peer.image.clone().ok_or(-22)
    })?;
    let (width, height) = (source.info().width, source.info().height);
    if !rect.fits(width, height) {
        return Err(-22);
    }
    let mut image = allocate_image(width, height)?;
    let copy_started = trace_time();
    // SAFETY: immutable source is pinned and has this exact pixel extent.
    let bytes = unsafe {
        core::slice::from_raw_parts(source.pixels().as_ptr().cast(), source.info().data_bytes)
    };
    image.copy_pending(0, bytes);
    if TRACE {
        trace(format_args!(
            "clone {index} {} {copy_started} {}",
            bytes.len(),
            trace_time()
        ));
    }
    Ok(Pending {
        image,
        used: 0,
        patch: Some(rect),
        serial,
    })
}

fn commit_image(index: usize, update: Pending, shared: bool) -> Result<()> {
    if update.used != update.bytes() {
        return Err(-22);
    }
    let held = m36i::hold_configure_round_trip(index, &update);
    let w = update.image.info().width as i32;
    let h = update.image.info().height as i32;
    let copy_bytes = if graphics_trace::COMPARISON {
        let image = update.image.info();
        match (image.external.is_some(), shared, update.patch) {
            (true, _, _) => 0,
            (false, false, Some(_)) => image.data_bytes + update.bytes(),
            (false, _, _) => image.data_bytes,
        }
    } else {
        0
    };
    let mut next = Some(update.image);
    let old = SCENE.with(|s| {
        let peer = s.slots[index].peer.as_mut().unwrap();
        if peer.retiring || peer.owner.is_some_and(|owner| !s.windows.live(owner)) {
            return Err(-32);
        }
        check_configure(
            s.windows.configure(index),
            update.serial,
            Some((w as u64, h as u64)),
        )?;
        if update.patch.is_some() && peer.image_serial != update.serial {
            return Err(STALE_CONFIGURE);
        }
        let title = peer.title;
        if graphics_trace::ENABLED {
            next.as_ref()
                .unwrap()
                .info()
                .revision
                .store(p::monotonic_time(), Ordering::Relaxed);
        }
        next.as_mut().unwrap().activate_release();
        let old = core::mem::replace(&mut peer.image, next.take());
        peer.image_serial = update.serial;
        peer.pixel_copy_bytes += copy_bytes as u64;
        if let Some(title) = title {
            s.windows
                .create_with_options(index, title, w, h, peer.options, peer.owner);
            s.windows.publish(index);
        }
        m36i::hold_configured_damage(title, update.patch);
        s.slots[index].damage.merge(update.patch);
        s.dirty = true;
        Ok(old)
    });
    if held {
        if update.serial.is_some() {
            assert_eq!(old.as_ref().err(), Some(&STALE_CONFIGURE));
            log(b"M36j configure round trip rejected stale publication\n");
        } else {
            assert!(old.is_ok());
            log(b"M36j legacy publication accepted after resize round trip\n");
        }
    }
    let old = old?;
    if TRACE {
        trace(format_args!(
            "commit {index} {} {} {}",
            trace_time(),
            update
                .patch
                .map_or(w as usize * h as usize, |r| r.width * r.height)
                * 4,
            if update.patch.is_some() {
                "patch"
            } else {
                "full"
            }
        ));
    }
    if old.is_none() {
        if graphics_trace::ENABLED
            && SCENE
                .with(|s| s.slots[index].peer.as_ref().and_then(|p| p.title))
                .is_some_and(|title| title.text() == b"Paint")
        {
            log(b"M36i Paint window opened\n");
        }
        wake_window_events();
    }
    REPAINT.signal();
    drop(old);
    Ok(())
}

fn update(
    index: usize,
    bytes: &[u8],
    pending: &mut Option<Pending>,
    bulk: bool,
) -> (u64, Result<()>) {
    let Some((operation, a, b)) = decode(bytes) else {
        *pending = None;
        return (0, Err(-22));
    };
    let result = (|| {
        if bytes.len() > PACKET
            && !(operation == FILE_DRAG_DESTINATION && bytes.len() <= FILE_DRAG_PACKET)
            && (!bulk
                || !matches!(
                    operation,
                    DATA | DATA_ACK | PATCH_COMMIT | PATCH_COMMIT_SERIAL
                ))
        {
            return Err(-22);
        }
        let (serial, body) = request_serial(operation, &bytes[HEADER..])?;
        match operation {
            PANEL_PREVIEW if body.is_empty() && b == 0 && pending.is_none() => {
                power::preview(index, a)?;
            }
            WINDOW_OPEN if pending.is_none() => {
                let (title, artwork) = if a == 0 {
                    (body, &[][..])
                } else {
                    body.split_at_checked(usize::try_from(a).map_err(|_| -22)?)
                        .ok_or(-22)?
                };
                let title = Title::new(title).ok_or(-22)?;
                SCENE.with(|s| {
                    let peer = s.slots[index].peer.as_ref().unwrap();
                    if !peer.managed || peer.title.is_some() {
                        return Err(-22);
                    }
                    Ok(())
                })?;
                // Only this peer's worker opens its window. Optional artwork
                // is client-supplied decoration and conveys no authority.
                let icon = (!artwork.is_empty())
                    .then(|| ImageRef::from_icon(artwork).ok())
                    .flatten();
                SCENE.with(|s| -> Result<()> {
                    let peer = s.slots[index].peer.as_mut().unwrap();
                    if peer.options & CONNECTION_SERIAL != 0 {
                        s.windows
                            .create_configured(index, title, b, peer.options, peer.owner)?;
                    } else if b != 0 {
                        return Err(-22);
                    }
                    peer.title = Some(title);
                    peer.icon = icon;
                    Ok(())
                })?;
            }
            FILE_DRAG_BEGIN if body.is_empty() && pending.is_none() => {
                SCENE.with(|s| s.windows.file_drag_begin(index, a, b))?;
                wake_window_events();
            }
            FILE_DRAG_CANCEL if b == 0 && body.is_empty() && pending.is_none() => {
                SCENE.with(|s| s.windows.file_drag_cancel(index, a));
                wake_window_events();
            }
            FILE_DRAG_DESTINATION
                if b <= 1
                    && pending.is_none()
                    && body.get(16) == Some(&b'/')
                    && !body[16..].contains(&0) =>
            {
                let mut path = storage::Buffer::new();
                path.append(body)?;
                SCENE.with(|s| {
                    s.windows
                        .file_destination(index, a, b, path, p::monotonic_time())
                })?;
                wake_window_events();
            }
            WINDOW_SET_ACTIONS if b == 0 && pending.is_none() => {
                let actions = task_actions::Actions::decode(body)?;
                SCENE.with(|s| -> Result<()> {
                    let peer = s.slots[index].peer.as_mut().unwrap();
                    if !peer.managed
                        || peer.title.is_none()
                        || peer.owner.is_some()
                        || peer.retiring
                    {
                        return Err(-22);
                    }
                    peer.task_actions.replace(a, actions)?;
                    s.windows.revision += 1;
                    Ok(())
                })?;
            }
            WINDOW_SET_TITLE if a == 0 && b == 0 && pending.is_none() => {
                let title = Title::new(body).ok_or(-22)?;
                SCENE.with(|s| {
                    let peer = s.slots[index].peer.as_mut().unwrap();
                    if !peer.managed || peer.title.is_none() {
                        return Err(-22);
                    }
                    peer.title = Some(title);
                    s.windows.set_title(index, title);
                    s.dirty = true;
                    Ok(())
                })?;
                REPAINT.signal();
            }
            WINDOW_PREFER_HEIGHT if b == 0 && body.is_empty() && pending.is_none() => {
                SCENE.with(|s| {
                    s.windows.prefer_height(index, a)?;
                    s.dirty = true;
                    Ok::<(), i64>(())
                })?;
                wake_window_events();
                REPAINT.signal();
            }
            WINDOW_MENU_STATE if a <= 1 && b == 0 && body.is_empty() && pending.is_none() => {
                SCENE.with(|s| {
                    if !s.slots[index].peer.as_ref().unwrap().managed {
                        return Err(-22);
                    }
                    s.windows.set_app_menu(index, a == 1);
                    if s.windows.app_menu_open() {
                        s.shell_role.hover.cancel();
                        s.dirty = true;
                    }
                    Ok(())
                })?;
                if a == 1 {
                    REPAINT.signal();
                }
            }
            BEGIN | BEGIN_SERIAL if body.is_empty() && pending.is_none() => {
                let (width, height) = SCENE.with(|s| -> Result<_> {
                    if !s.image_admission {
                        return Err(-11);
                    }
                    let peer = s.slots[index].peer.as_ref().unwrap();
                    if peer.managed && peer.title.is_none() {
                        return Err(-22);
                    }
                    if (peer.options & CONNECTION_SERIAL != 0) != serial.is_some() {
                        return Err(-22);
                    }
                    check_configure(s.windows.configure(index), serial, Some((a, b)))?;
                    Ok((s.width as u64, s.height as u64))
                })?;
                if a == 0 || b == 0 || a > width || b > height {
                    return Err(-22);
                }
                *pending = Some(Pending {
                    image: allocate_image(a as usize, b as usize)?,
                    used: 0,
                    patch: None,
                    serial,
                });
            }
            BEGIN_PATCH | BEGIN_PATCH_SERIAL if body.is_empty() && pending.is_none() => {
                *pending = Some(begin_patch(index, PixelRect::decode(a, b), serial)?);
            }
            PATCH_COMMIT | PATCH_COMMIT_SERIAL if bulk && pending.is_none() => {
                let rect = PixelRect::decode(a, b);
                if !rect
                    .width
                    .checked_mul(rect.height)
                    .and_then(|n| n.checked_mul(4))
                    .is_some_and(|n| n == body.len())
                {
                    return Err(-22);
                }
                let mut update = begin_patch(index, rect, serial)?;
                update.append(body);
                commit_image(index, update, false)?;
            }
            DATA | DATA_ACK if (operation == DATA || bulk) && b == 0 && !body.is_empty() => {
                let update = pending.as_mut().ok_or(-22)?;
                if a != update.used as u64 || body.len() > update.bytes() - update.used {
                    return Err(-22);
                }
                update.append(body);
            }
            COMMIT if a == 0 && b == 0 && body.is_empty() => {
                commit_image(index, pending.take().ok_or(-22)?, false)?;
            }
            ABORT if a == 0 && b == 0 && body.is_empty() => *pending = None,
            HEARTBEAT if a == 0 && b == 0 && body.is_empty() => {}
            _ => return Err(-22),
        }
        Ok(())
    })();
    if result.is_err() {
        *pending = None;
    }
    (operation, result)
}

#[derive(Clone, Copy)]
struct SurfaceUpload {
    serial: u64,
    slot: u64,
    revision: u64,
}

fn acquire_surface(index: usize, serial: u64, slot: u64, revision: u64) -> Result<SurfaceUpload> {
    if serial == 0 || revision == 0 || slot >= SURFACE_SPARES as u64 {
        return Err(-22);
    }
    let needs_queue = SCENE.with(|scene| -> Result<bool> {
        let peer = scene.slots[index].peer.as_ref().unwrap();
        if peer.options & CONNECTION_SURFACE == 0 {
            return Err(-22);
        }
        check_configure(scene.windows.configure(index), Some(serial), None)?;
        Ok(peer.releases.is_none())
    })?;
    if needs_queue {
        // The peer worker is the only initializer. Fund outside the scene
        // lock and fail the acquire so serial-aware copying is still usable.
        let queue = releases::Releases::new()?;
        SCENE.with(|scene| {
            let peer = scene.slots[index].peer.as_mut().unwrap();
            peer.releases = Some(queue);
        });
    }
    Ok(SurfaceUpload {
        serial,
        slot,
        revision,
    })
}

fn commit_surface(
    index: usize,
    acquire: SurfaceUpload,
    bytes: &[u8],
    grant: Handle,
) -> Result<bool> {
    let (_, a, b) = decode(bytes).ok_or(-22)?;
    let body = <&[u8; 32]>::try_from(bytes.get(HEADER..).ok_or(-22)?).map_err(|_| -22)?;
    let [serial, slot, revision, path] = body.as_chunks::<8>().0 else {
        unreachable!()
    };
    if u64::from_le_bytes(*serial) != acquire.serial
        || u64::from_le_bytes(*slot) != acquire.slot
        || u64::from_le_bytes(*revision) != acquire.revision
    {
        return Err(-22);
    }
    let serial = Some(acquire.serial);
    let (width, height, queue) = SCENE.with(|scene| -> Result<_> {
        let current = scene.windows.configure(index);
        check_configure(current, serial, None)?;
        let current = current.unwrap();
        let queue = scene.slots[index]
            .peer
            .as_ref()
            .unwrap()
            .releases
            .as_ref()
            .unwrap();
        Ok((
            current.width as usize,
            current.height as usize,
            queue.clone(),
        ))
    })?;
    let patch = if (a, b) == (0, 0) {
        None
    } else {
        let rect = PixelRect::decode(a, b);
        if !rect.fits(width, height) {
            return Err(-22);
        }
        Some(rect)
    };
    let size = width
        .checked_mul(height)
        .and_then(|n| n.checked_mul(4))
        .ok_or(-22)?;
    let length = size.checked_next_multiple_of(4096).ok_or(-22)?;
    let path = u64::from_le_bytes(*path);
    match path {
        0 => {}
        1 if PAINT_SURFACE_PATH == "direct" => {}
        1 => return Err(-95),
        _ => return Err(-22),
    }
    // SAFETY: the kernel checks the sealed grant length and maps it read-only.
    let address = status(unsafe { p::surface_read(grant.0, length as u64) })?;
    let pixels = Mapping {
        ptr: NonNull::new(address as *mut u8).ok_or(-5)?,
        size: length,
    };
    drop(grant);
    let mut notice = Some(releases::Notice {
        queue,
        slot: acquire.slot as usize,
        revision: acquire.revision,
        published: false,
    });
    let image = if path == 0 {
        let mut image = allocate_image(width, height)?;
        // SAFETY: this read pin covers the fully resident, immutable extent.
        let bytes = unsafe { core::slice::from_raw_parts(pixels.ptr.as_ptr(), size) };
        image.copy_pending(0, bytes);
        drop(pixels);
        image
    } else {
        ImageRef::from_surface(width, height, size, pixels, notice.take().unwrap())?
    };
    m36i::hold_session_grant(index, &image);
    let loses_reply = m36i::shared_loss_candidate(index, &image);
    let mut update = Pending {
        image,
        used: 0,
        patch,
        serial,
    };
    update.used = update.bytes();
    commit_image(index, update, true)?;
    if let Some(mut notice) = notice {
        notice.published = true;
    }
    if option_env!("GULTALL_M36J_SURFACE").is_some() && !graphics_trace::COMPARISON {
        log(if path == 0 {
            b"M36j shared staging published\n"
        } else {
            b"M36j direct shared surface published\n"
        });
    }
    Ok(loses_reply)
}

struct ClipboardLink {
    requests: Handle,
    replies: Handle,
    thread: Option<Handle>,
    buffers: Option<Mapping>,
}

impl Drop for ClipboardLink {
    fn drop(&mut self) {
        shutdown(self.requests.0);
        if let Some(worker) = &self.thread
            && join(worker).is_err()
        {
            p::exit_status(1);
        }
    }
}

entry!(clipboard_worker_entry, clipboard_worker);
extern "C" fn clipboard_worker(index: u64) -> ! {
    let (requests, replies, buffers) = SCENE.with(|s| {
        let link = s.slots[index as usize].clipboard.as_mut().unwrap();
        (
            link.requests.0,
            link.replies.0,
            link.buffers.take().unwrap(),
        )
    });
    // SAFETY: this worker owns both pages and their disjoint writable ranges.
    let bytes = unsafe {
        core::slice::from_raw_parts_mut(buffers.ptr.as_ptr(), 2 * clipboard_wire::PACKET)
    };
    let (input, output) = bytes.split_at_mut(clipboard_wire::PACKET);
    let grant = p::Attachment {
        handle: requests,
        rights: p::SEND | p::SHUTDOWN,
    };
    if send(
        replies,
        &header(REPLY, 0, clipboard_wire::CONNECT),
        Some(&grant),
    )
    .is_ok()
    {
        while let Ok((len, _)) = receive(requests, input, false) {
            let Ok(size) = clipboard::service(requests, &input[..len], output) else {
                break;
            };
            if send(replies, &output[..size], None).is_err() {
                break;
            }
        }
    }
    clipboard::retire(requests);
    shutdown(requests);
    shutdown(replies);
    drop(buffers);
    thread_exit()
}

fn clipboard_disconnect(index: usize) {
    let requests = SCENE.with(|s| {
        s.slots[index]
            .clipboard
            .as_ref()
            .map(|link| link.requests.0)
    });
    if let Some(requests) = requests {
        shutdown(requests);
        // The worker must first acquire its buffer and handles from the slot.
        // Move just its join handle out before waiting.
        let thread = SCENE.with(|s| s.slots[index].clipboard.as_mut().unwrap().thread.take());
        if let Some(thread) = thread
            && join(&thread).is_err()
        {
            p::exit_status(1);
        }
        let retired = SCENE.with(|s| s.slots[index].clipboard.take());
        drop(retired);
    }
}

fn clipboard_connect(index: usize, replies: Handle) -> Result<()> {
    let requests = endpoint(1, clipboard_wire::PACKET, 0)?;
    let buffers = Mapping::new(2 * clipboard_wire::PACKET)?;
    clipboard_disconnect(index);
    SCENE.with(|s| {
        s.slots[index].clipboard = Some(ClipboardLink {
            requests,
            replies,
            thread: None,
            buffers: Some(buffers),
        });
    });
    match thread_with_stack(clipboard_worker_entry, index as u64, MANAGED_STACK) {
        Ok(worker) => {
            SCENE.with(|s| {
                s.slots[index].clipboard.as_mut().unwrap().thread = Some(worker);
            });
            Ok(())
        }
        Err(code) => {
            let link = SCENE.with(|s| s.slots[index].clipboard.take().unwrap());
            let _ = send(
                link.replies.0,
                &header(REPLY, code as u64, clipboard_wire::CONNECT),
                None,
            );
            Err(code)
        }
    }
}

entry!(worker_entry, worker);
extern "C" fn worker(index: u64) -> ! {
    let index = index as usize;
    let (response, updates, mut receive_buffer, tray, bulk) = SCENE.with(|s| {
        let peer = s.slots[index].peer.as_mut().unwrap();
        (
            peer.reply.0,
            peer.updates.0,
            peer.receive_buffer.take(),
            peer.options == TRAY_CONNECTION,
            peer.options & CONNECTION_BULK != 0,
        )
    });
    let attach = p::Attachment {
        handle: updates,
        rights: p::SEND | p::SHUTDOWN,
    };
    #[cfg(m17_test)]
    fixture::before_connect_reply();
    let mut pending = None;
    let mut surface = None;
    let mut surface_revision = 0;
    let mut regular = [0; PACKET];
    let bytes = if let Some(storage) = &mut receive_buffer {
        // SAFETY: this worker exclusively owns the negotiated receive buffer.
        unsafe { core::slice::from_raw_parts_mut(storage.ptr.as_ptr(), storage.size) }
    } else {
        &mut regular[..]
    };
    let mut traced_bulk = 0u8;
    if tray {
        serve_tray(index, response, updates, &attach);
    } else if bounded_send(response, &header(REPLY, 0, CONNECT), Some(&attach)).is_ok() {
        while let Ok((n, attachment)) = receive(updates, bytes, true) {
            if !SCENE.with(|s| {
                let peer = s.slots[index].peer.as_mut().unwrap();
                peer.touched = p::monotonic_time();
                !peer.retiring
            }) {
                break;
            }
            if let Some(child) = attachment {
                if decode(&bytes[..n])
                    == Some((clipboard_wire::CONNECT, clipboard_wire::PACKET as u64, 0))
                    && n == HEADER
                    && SCENE.with(|s| {
                        s.slots[index]
                            .peer
                            .as_ref()
                            .is_some_and(|peer| peer.managed)
                    })
                {
                    let _ = clipboard_connect(index, child);
                    continue;
                }
                if matches!(decode(&bytes[..n]), Some((SURFACE_COMMIT, _, _))) {
                    let probe = m36i::PendingRejection::capture(index, decode(&bytes[..n]));
                    let result = surface
                        .take()
                        .ok_or(-22)
                        .and_then(|acquire| commit_surface(index, acquire, &bytes[..n], child));
                    if m36i::lose_shared_reply(result == Ok(true)) {
                        continue;
                    }
                    let code = result.err().unwrap_or(0);
                    let replied = reply(response, SURFACE_COMMIT, code);
                    if let Some(probe) = probe {
                        probe.finish(code);
                    }
                    if replied.is_err() {
                        break;
                    }
                    if option_env!("GULTALL_M36J_SPARE_PROBE") == Some("1")
                        && code == -22
                        && decode(&bytes[..n])
                            == Some((SURFACE_COMMIT, u32::MAX as u64, Configure::extent(1, 1)))
                    {
                        log(b"M36j rejected the abandoned spare\n");
                    }
                    continue;
                }
                if let Some((OWNED_CONNECT, a, options)) = decode(&bytes[..n]) {
                    let valid = n == HEADER
                        && a == 0
                        && pending.is_none()
                        && surface.is_none()
                        && options
                            & !(OWNED_PLAIN_CHROME
                                | OWNED_CLOSE_CHROME
                                | CONNECTION_SERIAL
                                | CONNECTION_LOCK_STATE
                                | CONNECTION_CLICK_TIMING
                                | CONNECTION_BUTTON_CANCEL)
                            == 0;
                    let valid = valid
                        && options & (OWNED_PLAIN_CHROME | OWNED_CLOSE_CHROME)
                            != (OWNED_PLAIN_CHROME | OWNED_CLOSE_CHROME);
                    connect_owned(index, child, options, valid);
                    continue;
                }
                pending = None;
                let Some((op, _, _)) = decode(&bytes[..n]) else {
                    break;
                };
                if reply(response, op, -22).is_err() {
                    break;
                }
                continue;
            }
            match decode(&bytes[..n]) {
                Some((SURFACE_ACQUIRE, serial, slot))
                    if n == HEADER + 8 && pending.is_none() && surface.is_none() =>
                {
                    let revision = u64::from_le_bytes(bytes[HEADER..n].try_into().unwrap());
                    let result = if revision <= surface_revision {
                        Err(-22)
                    } else {
                        acquire_surface(index, serial, slot, revision).map(|acquire| {
                            surface = Some(acquire);
                            surface_revision = revision;
                        })
                    };
                    if reply(response, SURFACE_ACQUIRE, result.err().unwrap_or(0)).is_err() {
                        break;
                    }
                    continue;
                }
                Some((SURFACE_CANCEL, 0, 0)) if n == HEADER && surface.is_some() => {
                    surface = None;
                    if reply(response, SURFACE_CANCEL, 0).is_err() {
                        break;
                    }
                    continue;
                }
                Some((op, _, _)) if surface.is_some() && op != HEARTBEAT => {
                    surface = None;
                    if reply(response, op, -22).is_err() {
                        break;
                    }
                    continue;
                }
                _ => {}
            }
            m36i::hold_before_patch(index, &bytes[..n]);
            let probe = m36i::PendingRejection::capture(index, decode(&bytes[..n]));
            let (op, result) = m36i::reject(index, &bytes[..n], &mut pending, bulk)
                .unwrap_or_else(|| update(index, &bytes[..n], &mut pending, bulk));
            if op == WINDOW_OPEN
                && result.is_ok()
                && let Some(configure) = SCENE.with(|s| s.windows.configure(index))
                && bounded_send(response, &configure.event(), None).is_err()
            {
                break;
            }
            if result.is_ok()
                && (m36i::lose_reply(index, &bytes[..n])
                    || m36i::lose_shared_reply(m36i::configured_copy_loss_candidate(index, op)))
            {
                continue;
            }
            if TRACE && result.is_ok() && matches!(op, PATCH_COMMIT | DATA_ACK) {
                let bit = 1 << (op - PATCH_COMMIT);
                if traced_bulk & bit == 0 {
                    traced_bulk |= bit;
                    trace(format_args!("bulk-op {index} {op}"));
                }
            }
            // DATA is pipelined. A rejected chunk clears staging, so the next
            // COMMIT cannot succeed even if the client sent the remaining data.
            if op != DATA && !(op == HEARTBEAT && result.is_ok()) {
                let code = result.err().unwrap_or(0);
                let replied = reply(response, op, code);
                if let Some(probe) = probe {
                    probe.finish(code);
                }
                if replied.is_err() {
                    break;
                }
            }
        }
    }
    drop(pending);
    shutdown(updates);
    clipboard_disconnect(index);
    let (image, tray) = SCENE.with(|s| {
        let peer = s.slots[index].peer.as_mut().unwrap();
        s.dirty = true;
        s.shell_role.hover.remove(index);
        s.windows.remove(index);
        if !peer.tray.is_empty() {
            s.windows.revision += 1;
        }
        (
            peer.image.take(),
            core::mem::replace(&mut peer.tray, Buffer::new()),
        )
    });
    drop(image);
    drop(tray);
    wake_window_events();
    REPAINT.signal();
    SCENE.with(|s| s.slots[index].peer.as_mut().unwrap().done = true);
    thread_exit()
}

fn serve_tray(index: usize, response: u64, updates: u64, attach: &p::Attachment) {
    if bounded_send(response, &header(REPLY, 0, CONNECT), Some(attach)).is_err() {
        return;
    }
    let mut bytes = [0; tray_wire::PACKET_BYTES];
    while let Ok((n, _)) = receive(updates, &mut bytes, false) {
        let Some((op, a, b)) = decode(&bytes[..n]) else {
            break;
        };
        if !SCENE.with(|s| {
            let peer = s.slots[index].peer.as_mut().unwrap();
            peer.touched = p::monotonic_time();
            !peer.retiring
        }) {
            break;
        }
        let result = match (op, a, b) {
            (HEARTBEAT, 0, 0) if n == HEADER => continue,
            (tray_wire::PUT, 0, 0) => tray_wire::Icon::decode(&bytes[HEADER..n]).and_then(|icon| {
                let mut replacement = Buffer::new();
                replacement.reserve(1)?;
                let retired = SCENE.with(|s| {
                    let peer = s.slots[index].peer.as_mut().unwrap();
                    if peer.retiring {
                        return Err(-32);
                    }
                    let revision = s.next_tray_revision;
                    s.next_tray_revision = revision.checked_add(1).ok_or(-75)?;
                    let id = peer.tray.first().map_or(revision, |item| item.id);
                    replacement.push(tray_wire::Registration { id, revision, icon });
                    s.windows.revision += 1;
                    Ok(core::mem::replace(&mut peer.tray, replacement))
                })?;
                drop(retired);
                Ok(())
            }),
            (tray_wire::REMOVE, 0, 0) if n == HEADER => {
                let retired = SCENE.with(|s| {
                    let peer = s.slots[index].peer.as_mut().unwrap();
                    if !peer.tray.is_empty() {
                        s.windows.revision += 1;
                    }
                    core::mem::replace(&mut peer.tray, Buffer::new())
                });
                drop(retired);
                Ok(())
            }
            _ => Err(-22),
        };
        if reply(response, op, result.err().unwrap_or(0)).is_err() {
            break;
        }
    }
}

entry!(tray_listener_entry, tray_listener);
extern "C" fn tray_listener(rendezvous: u64) -> ! {
    await_ready();
    let mut bytes = [0; HEADER];
    while let Ok((n, attachment)) = receive(rendezvous, &mut bytes, true) {
        let Some(response) = attachment else { continue };
        let result = if n == HEADER && decode(&bytes) == Some((CONNECT, 0, 0)) {
            match SCENE.with(Scene::reserve_slot) {
                Ok(index) => match admit(index, response, false, TRAY_CONNECTION, None) {
                    Ok(()) => continue,
                    Err((error, response)) => {
                        if SCENE.with(|s| s.release_slot(index)) {
                            REPAINT.signal();
                        }
                        (error, response)
                    }
                },
                Err(error) => (error, response),
            }
        } else {
            (-22, response)
        };
        let _ = send(result.1.0, &header(REPLY, result.0 as u64, CONNECT), None);
    }
    thread_exit()
}

fn admit(
    index: usize,
    response: Handle,
    managed: bool,
    options: u64,
    owner: Option<window::WindowKey>,
) -> core::result::Result<(), (i64, Handle)> {
    let packet = if options == TRAY_CONNECTION {
        tray_wire::PACKET_BYTES
    } else if options & CONNECTION_BULK != 0 {
        BULK_PACKET
    } else if options & CONNECTION_FILE_DRAG != 0 {
        FILE_DRAG_PACKET
    } else {
        PACKET
    };
    let receive_buffer = if packet > PACKET && options != TRAY_CONNECTION {
        match Mapping::new(packet) {
            Ok(mapping) => Some(mapping),
            Err(error) => return Err((error, response)),
        }
    } else {
        None
    };
    let endpoint = if managed && owner.is_none() && m36i::refuse_admission(options) {
        Err(-12)
    } else {
        endpoint(UPDATE_SLOTS, packet, u64::from(managed))
    };
    let updates = match endpoint {
        Ok(updates) => updates,
        Err(e) => return Err((e, response)),
    };
    SCENE.with(|s| {
        s.slots[index].peer = Some(Peer {
            reply: response,
            updates,
            thread: None,
            touched: p::monotonic_time(),
            retiring: false,
            done: false,
            image: None,
            image_serial: None,
            pixel_copy_bytes: 0,
            icon: None,
            managed,
            options,
            owner,
            receive_buffer,
            releases: None,
            title: None,
            task_actions: task_actions::Registration::default(),
            tray: Buffer::new(),
            tray_event: None,
        })
    });
    let stack = if managed || options == TRAY_CONNECTION {
        MANAGED_STACK
    } else {
        WORKER_STACK
    };
    match thread_with_stack(worker_entry, index as u64, stack) {
        Ok(handle) => {
            SCENE.with(|s| s.slots[index].peer.as_mut().unwrap().thread = Some(handle));
            Ok(())
        }
        Err(e) => {
            let peer = SCENE.with(|s| s.slots[index].peer.take().unwrap());
            Err((e, peer.reply))
        }
    }
}

/// The request arrives on the private updates queue of the parent, so the
/// caller must hold SEND authority to that window. No wire ID selects a parent.
fn connect_owned(parent: usize, response: Handle, options: u64, valid: bool) {
    let reserved = SCENE.with(|s| {
        if !valid
            || !s.slots[parent]
                .peer
                .as_ref()
                .is_some_and(|peer| peer.managed && !peer.retiring)
        {
            return Err(-22);
        }
        let owner = s
            .windows
            .window_key(parent)
            .filter(|&owner| s.windows.live(owner))
            .ok_or(-22)?;
        let index = s.reserve_slot()?;
        Ok((index, owner))
    });
    let (index, owner) = match reserved {
        Ok(reserved) => reserved,
        Err(error) => {
            let _ = reply(response.0, CONNECT, error);
            return;
        }
    };
    if let Err((error, response)) = admit(index, response, true, options, Some(owner)) {
        if SCENE.with(|s| s.release_slot(index)) {
            REPAINT.signal();
        }
        let _ = reply(response.0, CONNECT, error);
    }
}

entry!(listener_entry, listener);
extern "C" fn listener(rendezvous: u64) -> ! {
    await_ready();
    let mut bytes = [0; HEADER];
    loop {
        let Ok((n, attachment)) = receive(rendezvous, &mut bytes, true) else {
            stop(b"compositor: rendezvous receive failed\n");
        };
        let Some(response) = attachment else { continue };
        let mode = match decode(&bytes[..n]) {
            Some((CONNECT, MANAGED_CONNECTION, options))
                if options
                    & !(CONNECTION_LOCK_STATE
                        | CONNECTION_BULK
                        | CONNECTION_SERIAL
                        | CONNECTION_SURFACE
                        | CONNECTION_DESKTOP_DROP
                        | CONNECTION_FIT_INITIAL_WINDOW
                        | CONNECTION_REPEAT_TAB
                        | CONNECTION_FILE_DRAG
                        | CONNECTION_CLICK_TIMING
                        | CONNECTION_BUTTON_CANCEL)
                    == 0
                    && (options
                        & (CONNECTION_SURFACE
                            | CONNECTION_FIT_INITIAL_WINDOW
                            | CONNECTION_FILE_DRAG)
                        == 0
                        || options & CONNECTION_SERIAL != 0) =>
            {
                Some((true, options))
            }
            Some((CONNECT, 0, 0)) => Some((false, 0)),
            _ => None,
        };
        let mode = mode.filter(|&(_, options)| {
            (m36i::FAULT != Some("copied") || options & CONNECTION_BULK == 0)
                && (option_env!("GULTALL_M36J_REFUSE_SHARED") != Some("1")
                    || options & CONNECTION_SURFACE == 0)
        });
        let Some((managed, options)) = mode else {
            let _ = send(response.0, &header(REPLY, (-22i64) as u64, CONNECT), None);
            continue;
        };
        match SCENE.with(Scene::reserve_slot) {
            Ok(index) => {
                #[cfg(m17_test)]
                let fault = fixture::admission_start();
                if let Err((e, response)) = admit(index, response, managed, options, None) {
                    if SCENE.with(|s| s.release_slot(index)) {
                        REPAINT.signal();
                    }
                    let _ = send(response.0, &header(REPLY, e as u64, CONNECT), None);
                }
                #[cfg(m17_test)]
                fixture::admission_end(fault);
            }
            Err(error) => {
                let _ = send(response.0, &header(REPLY, error as u64, CONNECT), None);
            }
        }
    }
}

fn service_peers() -> Result<()> {
    clipboard::expire();
    SCENE.with(|s| s.check_idle(p::monotonic_time()));
    enum Action {
        Reap,
        Close(u64),
        Heartbeat(u64),
        None,
    }
    let now = p::monotonic_time();
    for index in 0..SCENE.with(|s| s.slots.len()) {
        let mut retired = None;
        let action = SCENE.with(|s| {
            let Some(slot) = s.slots.get_mut(index) else {
                return Action::None;
            };
            let Some(peer) = slot.peer.as_mut() else {
                return Action::None;
            };
            if peer.done && peer.thread.is_some() {
                retired = slot.peer.take();
                return Action::Reap;
            }
            if peer.retiring {
                return Action::None;
            }
            if peer.owner.is_some_and(|owner| !s.windows.live(owner))
                || now.saturating_sub(peer.touched) >= IDLE_DEADLINE
            {
                peer.retiring = true;
                return Action::Close(peer.updates.0);
            }
            Action::Heartbeat(peer.reply.0)
        });
        match action {
            Action::Reap => {
                let peer = retired.unwrap();
                join(peer.thread.as_ref().unwrap())?;
                drop(peer);
                if SCENE.with(|s| s.release_slot(index)) {
                    REPAINT.signal();
                }
            }
            Action::Close(handle) => shutdown(handle),
            Action::Heartbeat(handle) => {
                if matches!(
                    send(handle, &header(HEARTBEAT, 0, 0), None),
                    Err(-32 | -9 | -13)
                ) {
                    let updates = SCENE.with(|s| {
                        // Only maintenance reaps published workers. Check the
                        // captured reply ID before retiring the private queue.
                        let peer = s
                            .slots
                            .get_mut(index)?
                            .peer
                            .as_mut()
                            .filter(|p| p.reply.0 == handle)?;
                        peer.retiring = true;
                        Some(peer.updates.0)
                    });
                    if let Some(updates) = updates {
                        shutdown(updates);
                    }
                }
            }
            Action::None => {}
        }
    }
    Ok(())
}

fn wake_window_events() {
    EVENTS_CHANGED.store(true, Ordering::Release);
    EVENTS.signal();
}

#[derive(Clone, Copy)]
enum Delivery {
    Drained,
    Runnable,
    Blocked,
}

fn peer_event(scene: &Scene, index: usize, peer: &Peer) -> Option<(u64, window::Event)> {
    if let Some(event) = peer.tray_event {
        return Some((0, event));
    }
    scene.windows.event_for(index).or_else(|| {
        let (slot, revision) = peer.releases.as_ref()?.pending()?;
        Some((0, window::Event(SURFACE_RELEASE, slot as u64, revision)))
    })
}

fn flush_window_events(index: usize, response: u64) -> Delivery {
    // A pass is bounded by the client's reply FIFO depth. A slow
    // peer cannot stall presentation or delivery to other windows.
    let mut packet = [0; FILE_DRAG_PACKET];
    for attempt in 0..REPLY_SLOTS {
        let message = SCENE.with(|s| {
            let peer = s
                .slots
                .get(index)?
                .peer
                .as_ref()
                .filter(|p| p.reply.0 == response && !p.retiring)?;
            let (sequence, event) = peer_event(s, index, peer)?;
            packet[..HEADER].copy_from_slice(&event.bytes());
            let len = if event.0 == WINDOW_FILE_DESTINATION {
                let body = s
                    .windows
                    .file_destination_bytes(index, event.1)
                    .unwrap_or(&[]);
                packet[HEADER..HEADER + body.len()].copy_from_slice(body);
                HEADER + body.len()
            } else {
                HEADER
            };
            Some((sequence, event, len))
        });
        let Some((sequence, event, len)) = message else {
            return Delivery::Drained;
        };
        match send(response, &packet[..len], None) {
            Ok(()) => {
                if event.0 == SURFACE_RELEASE
                    && option_env!("GULTALL_M36J_SURFACE").is_some()
                    && !graphics_trace::COMPARISON
                {
                    log(b"M36j shared release delivered\n");
                }
                if TRACE && event.0 == WINDOW_KEY && event.2 == 1 {
                    trace(format_args!(
                        "delivery {index} {} {}",
                        event.1,
                        trace_time()
                    ));
                }
                let pending = SCENE.with(|s| {
                    // Maintenance may have recycled this slot since capture.
                    let Some(peer) = s
                        .slots
                        .get_mut(index)
                        .and_then(|slot| slot.peer.as_mut())
                        .filter(|p| p.reply.0 == response)
                    else {
                        return false;
                    };
                    if peer.options == TRAY_CONNECTION && event.0 == tray_wire::INVOKE {
                        peer.tray_event = None;
                    } else if event.0 == SURFACE_RELEASE {
                        peer.releases
                            .as_ref()
                            .unwrap()
                            .sent(event.1 as usize, event.2);
                    } else {
                        s.windows.sent(index, sequence, event);
                    }
                    peer_event(s, index, s.slots[index].peer.as_ref().unwrap()).is_some()
                });
                if !pending {
                    return Delivery::Drained;
                }
            }
            // A receiver that made room during this pass can keep draining.
            Err(-11 | -12) if attempt != 0 => return Delivery::Runnable,
            Err(-11 | -12) => return Delivery::Blocked,
            // Maintenance retires closed peers.
            Err(_) => return Delivery::Drained,
        }
    }
    Delivery::Runnable
}

#[derive(Clone, Copy)]
struct EventRetry {
    stalls: u32,
    after: u64,
}

impl EventRetry {
    const fn new() -> Self {
        Self {
            stalls: 0,
            after: 0,
        }
    }

    fn step(&mut self, now: u64, flush: impl FnOnce() -> Delivery) -> bool {
        if self.stalls == EVENT_RETRIES {
            return false;
        }
        if now < self.after {
            return true;
        }
        match flush() {
            Delivery::Drained => false,
            Delivery::Runnable => {
                *self = Self::new();
                true
            }
            Delivery::Blocked => {
                self.stalls += 1;
                self.after = now.saturating_add(EVENT_RETRY << (self.stalls - 1));
                self.stalls < EVENT_RETRIES
            }
        }
    }
}

fn pass_events(now: u64) -> bool {
    let mut more = false;
    for index in 0..SCENE.with(|s| s.slots.len()) {
        let state = SCENE.with(|s| {
            let slot = s.slots.get(index)?;
            let peer = slot.peer.as_ref().filter(|peer| !peer.retiring)?;
            peer_event(s, index, peer)?;
            Some((peer.reply.0, slot.retry))
        });
        let Some((response, mut retry)) = state else {
            continue;
        };
        more |= retry.step(now, || flush_window_events(index, response));
        SCENE.with(|s| {
            if let Some(slot) = s.slots.get_mut(index)
                && slot
                    .peer
                    .as_ref()
                    .is_some_and(|peer| peer.reply.0 == response)
            {
                slot.retry = retry;
            }
        });
    }
    more
}

entry!(events_entry, events);
extern "C" fn events(_: u64) -> ! {
    await_ready();
    loop {
        if EVENTS.wait().is_err() {
            stop(b"compositor: event wait failed\n");
        }
        loop {
            // Work published during a continuation must reactivate any
            // blocked peer. The binary permit also covers races with parking.
            if EVENTS_CHANGED.swap(false, Ordering::Acquire) {
                SCENE.with(|s| {
                    for slot in s.slots.iter_mut() {
                        slot.retry = EventRetry::new();
                    }
                });
            }
            if !pass_events(p::monotonic_time()) {
                break;
            }
            if sleep(EVENT_RETRY).is_err() {
                stop(b"compositor: event retry failed\n");
            }
        }
    }
}

entry!(maintenance_entry, maintenance);
extern "C" fn maintenance(_: u64) -> ! {
    await_ready();
    loop {
        if sleep(HEARTBEAT_PERIOD)
            .and_then(|()| service_peers())
            .is_err()
        {
            stop(b"compositor: maintenance failed\n");
        }
        wake_window_events();
        // Check for a changed or lost display even when no scene is dirty.
        REPAINT.signal();
    }
}

entry!(preferences_entry, preferences_worker);
extern "C" fn preferences_worker(startup: u64) -> ! {
    // SAFETY: the compositor retains the native startup record through exit.
    let startup = unsafe { &*(startup as *const p::Startup) };
    let mut environment = p::Environment::new();
    // SAFETY: native entry retains the validated startup environment.
    let _ = unsafe { environment.from_startup(startup) };
    let home = environment
        .get(b"HOME")
        .ok()
        .flatten()
        .filter(|home| !home.is_empty());
    await_ready();
    let mut power = home
        .filter(|_| SCENE.with(|scene| scene.can_lock))
        .map(power::Session::new);
    let mut zone = gultall_settings::timezone::LiveZone::default();
    let mut input_files = gultall_settings::FileChanges::new();
    loop {
        #[cfg(m44b_panel_test)]
        let delay_poll = {
            let handing_off = SCENE.with(|scene| scene.handing_off);
            (M44B_DELAY_POLL.load(Ordering::Acquire) && handing_off)
                || (M44B_SKIP_DESKTOP_POLL.load(Ordering::Acquire) && !handing_off)
        };
        #[cfg(not(m44b_panel_test))]
        let delay_poll = false;
        if !delay_poll && let (Some(power), Some(home)) = (&mut power, home) {
            power.poll(home);
            // Timezone refresh can read storage. Keep it off the renderer.
            if SCENE.with(|s| s.saving == Some(false)) {
                let sample = saver::clock_sample(&mut zone);
                SCENE.with(|s| s.clock_sample = sample);
            }
        }
        if sleep(HEARTBEAT_PERIOD).is_err() {
            stop(b"compositor: preference polling failed\n");
        }
        if let Some(home) = home
            && let Ok(Some(options)) = Preferences::refresh(home, &mut input_files)
        {
            SCENE.with(|scene| {
                if scene.preferences != options {
                    scene.windows.set_input_preferences(options);
                    scene.preferences = options;
                    scene.pointer_remainder = (0, 0);
                }
            });
        }
    }
}

entry!(key_repeat_entry, key_repeat);
extern "C" fn key_repeat(_: u64) -> ! {
    await_ready();
    loop {
        // Clear before sampling under the scene lock. An earlier arm is
        // visible in that snapshot. A later arm either defeats the futex
        // comparison or wakes this worker, even during a timed wait.
        REPEAT_REARMED.swap(0, Ordering::Acquire);
        let (deadline, emitted) = SCENE.with(|s| s.windows.repeat_at(p::monotonic_time()));
        if emitted {
            wake_window_events();
        }
        match p::futex_wait(&REPEAT_REARMED, 0, deadline) {
            0 | -11 | -110 => {} // Wake, concurrent arm, or deadline. Recheck the live candidate.
            _ => stop(b"compositor: key repeat wait failed\n"),
        }
    }
}

static RESUME_INPUT: Wake = Wake::new();

struct Input {
    inventory: Mapping,
    snapshot: Mapping,
    count: usize,
    sequence: u64,
    seat: Handle,
    lock_generation: u64,
    leds: Option<u64>,
    leds_warned: bool,
}

impl Input {
    fn new(seat: Handle) -> Result<Self> {
        let mut input = Self {
            inventory: Mapping::new(INVENTORY_BYTES)?,
            snapshot: Mapping::new(INVENTORY_BYTES)?,
            count: 0,
            sequence: 0,
            seat,
            lock_generation: 0,
            leds: None,
            leds_warned: false,
        };
        input.sync(false)?;
        Ok(input)
    }

    fn sync(&mut self, discard_held: bool) -> Result<()> {
        self.synchronize(discard_held, false)
    }

    fn synchronize(&mut self, discard_held: bool, check_membership: bool) -> Result<()> {
        let mut reply = p::SeatState {
            size: 80,
            version: 1,
            entries: self.snapshot.ptr.as_ptr() as u64,
            entry_capacity: (INVENTORY_BYTES / size_of::<p::SeatEntry>()) as u64,
            entry_count: 0,
            inventory_generation: 0,
            stream_sequence: 0,
            aggregate_modifiers: 0,
            flags: 0,
            reserved: 0,
        };
        loop {
            // SAFETY: descriptor and independent inventory mapping are resident and writable.
            match unsafe { p::seat_sync(self.seat.0, &mut reply) } {
                -11 => continue,
                result => status(result)?,
            };
            break;
        }
        if reply.entry_count > reply.entry_capacity {
            return Err(-5);
        }
        let count = reply.entry_count as usize;
        if check_membership {
            // SAFETY: successful SYNC initialized these entries in the private
            // scratch mapping, disjoint from the last delivered inventory.
            let current = unsafe {
                core::slice::from_raw_parts_mut(
                    self.snapshot.ptr.as_ptr().cast::<p::SeatEntry>(),
                    count,
                )
            };
            // SAFETY: the delivered inventory is private and was previously
            // initialized by SYNC. Only collect mutates it.
            let previous = unsafe {
                core::slice::from_raw_parts(
                    self.inventory.ptr.as_ptr().cast::<p::SeatEntry>(),
                    self.count,
                )
            };
            if !previous
                .iter()
                .map(|entry| entry.source)
                .eq(current.iter().map(|entry| entry.source))
            {
                let (keys, buttons) = reconcile_membership(previous, current);
                SCENE.with(|s| {
                    let buttons = buttons.logical(s.primary_right);
                    s.windows
                        .reconcile_input(&keys, buttons.surviving, buttons.lost);
                    let held = |code: usize| keys[code / 8] & (1 << (code % 8)) != 0;
                    let modifiers = u64::from(held(42) || held(54))
                        | (u64::from(held(29) || held(97)) << 1)
                        | (u64::from(held(56) || held(100)) << 2)
                        | (s.windows.locks() << 3);
                    s.shell_role.set_modifiers(modifiers);
                    s.shell_role
                        .reconcile_buttons(buttons.surviving, buttons.lost);
                    s.dirty = true;
                });
                core::mem::swap(&mut self.inventory, &mut self.snapshot);
                self.count = count;
                self.sequence = reply.stream_sequence;
                wake_window_events();
                REPAINT.signal();
                return Ok(());
            }
        }
        core::mem::swap(&mut self.inventory, &mut self.snapshot);
        self.count = count;
        self.sequence = reply.stream_sequence;
        if discard_held {
            for entry in self.entries() {
                let caps = held(entry, 58);
                let num = held(entry, 69);
                entry.keys.fill(0);
                entry.keys[58 / 8] = u8::from(caps) << (58 % 8);
                entry.keys[69 / 8] = u8::from(num) << (69 % 8);
            }
        }
        SCENE.with(|s| {
            s.windows.reset_locks();
            s.windows.input_reset();
            s.shell_role.reset();
            s.dirty = true;
        });
        self.leds = None;
        self.update_leds(0);
        REPAINT.signal();
        // Startup has no peers; subsequent synchronizations can enqueue RESET.
        wake_window_events();
        Ok(())
    }

    fn update_leds(&mut self, locks: u64) {
        if DESKTOP_SEAT_RIGHTS & p::SEAT_OUTPUT == 0 || self.leds == Some(locks) {
            return;
        }
        self.leds = Some(locks);
        if p::input_set_leds(self.seat.0, locks) < 0 && !self.leds_warned {
            self.leds_warned = true;
            log(b"compositor: keyboard indicators unavailable; input remains active\n");
        }
    }

    fn read_batch(&self, events: &mut [p::InputEvent]) -> Result<usize> {
        let record_bytes = size_of::<p::InputEvent>();
        let max_bytes = core::mem::size_of_val(events);
        let d = p::FsIoDesc {
            size: 56,
            version: 1,
            flags: 0,
            handle: self.seat.0,
            buffer: events.as_mut_ptr() as u64,
            bytes: max_bytes as u64,
            offset: 0,
        };
        // SAFETY: private descriptor and resident output slice.
        let got = status(unsafe { p::fs_read(&d as *const _ as u64) })? as usize;
        if got == 0 || !got.is_multiple_of(record_bytes) || got > max_bytes {
            return Err(-5);
        }
        Ok(got / record_bytes)
    }

    fn collect(&mut self) -> Result<()> {
        const ZERO_EVENT: p::InputEvent = p::InputEvent {
            time_ns: 0,
            source: 0,
            sequence: 0,
            kind: 0,
            code: 0,
            value: 0,
            flags: 0,
            modifiers: 0,
        };
        let mut packet = [ZERO_EVENT; REPORT_CAPACITY];
        let mut read_buf = [ZERO_EVENT; REPORT_CAPACITY];
        let mut read_pos = 0usize;
        let mut read_len = 0usize;
        let mut overflow_logs = 0u8;
        let mut pointer_seen = false;
        let mut keyboard_seen = false;
        loop {
            if self.resume_after_lock()? {
                read_pos = 0;
                read_len = 0;
                continue;
            }
            let mut used = 0;
            loop {
                if used == packet.len() {
                    read_pos = 0;
                    read_len = 0;
                    self.sync(true)?;
                    break;
                }
                if read_pos == read_len {
                    match self.read_batch(&mut read_buf) {
                        Ok(n) => {
                            read_pos = 0;
                            read_len = n;
                        }
                        Err(-13 | -75) if self.resume_after_lock()? => {
                            read_pos = 0;
                            read_len = 0;
                            break;
                        }
                        Err(-75) => {
                            read_pos = 0;
                            read_len = 0;
                            if overflow_logs < 8 {
                                overflow_logs += 1;
                                log(b"compositor: seat resync (-75)\n");
                            }
                            self.synchronize(true, true)?;
                            break;
                        }
                        Err(error) => return Err(error),
                    }
                }
                packet[used] = core::mem::replace(&mut read_buf[read_pos], ZERO_EVENT);
                read_pos += 1;
                used += 1;
                if packet[used - 1].kind != 0 || packet[used - 1].code != 0 {
                    continue;
                }
                let terminal = &packet[used - 1];
                if terminal.sequence <= self.sequence
                    || packet[..used].iter().any(|e| {
                        e.sequence != terminal.sequence
                            || e.source != terminal.source
                            || e.time_ns != terminal.time_ns
                    })
                {
                    read_pos = 0;
                    read_len = 0;
                    self.sync(true)?;
                    break;
                }
                self.sequence = terminal.sequence;
                // SAFETY: exclusive inventory, initialized through the last successful SYNC.
                let entries = unsafe {
                    core::slice::from_raw_parts_mut(
                        self.inventory.ptr.as_ptr().cast::<p::SeatEntry>(),
                        self.count,
                    )
                };
                let Some(source) = entries.iter().position(|s| s.source == terminal.source) else {
                    read_pos = 0;
                    read_len = 0;
                    self.sync(true)?;
                    break;
                };
                let pointer = entries[source].flags & p::SEAT_SOURCE_POINTER != 0;
                let keyboard = entries[source].flags & p::SEAT_SOURCE_KEYBOARD != 0;
                if pointer && !pointer_seen {
                    log(b"compositor: pointer input\n");
                    pointer_seen = true;
                }
                if keyboard && !keyboard_seen {
                    log(b"compositor: keyboard input\n");
                    keyboard_seen = true;
                }
                let report = &packet[..used - 1];
                if desktop::PROFILE {
                    for event in report {
                        if event.kind != 1 {
                            continue;
                        }
                        match (event.code, event.value) {
                            (p::BTN_LEFT, 0) => desktop::profile("pointer-release", event.time_ns),
                            (45 | 8, 1) => desktop::profile("probe-key", event.time_ns),
                            _ => {}
                        }
                    }
                }
                if DEADLINE_TEST && keyboard && report.len() > 1 {
                    log_error(
                        b"compositor: deadline-test keyboard report records ",
                        report.len() as i64,
                    );
                }
                if TRACE && keyboard {
                    for event in report.iter().filter(|e| e.kind == 1 && e.value == 1) {
                        trace(format_args!(
                            "receipt {} {} {}",
                            event.code,
                            event.time_ns,
                            trace_time()
                        ));
                    }
                }
                let (exit, repeat, repaint, locks) = SCENE.with(|s| {
                    if s.handing_off || s.lock_generation != self.lock_generation {
                        return (false, false, false, None);
                    }
                    if (keyboard || pointer)
                        && !report.is_empty()
                        && s.activity(p::monotonic_time(), entries)
                    {
                        return (false, false, true, None);
                    }
                    let (exit, repeat) = deliver_report(s, entries, source, report);
                    let export = graphics_trace::COMPARISON && EXPORT_TRACE.load(Ordering::Acquire);
                    (exit, repeat, s.dirty || export, Some(s.windows.locks()))
                });
                if let Some(locks) = locks {
                    self.update_leds(locks);
                }
                if exit {
                    log(b"compositor: exit requested by keyboard\n");
                    p::exit_status(0);
                }
                wake_window_events();
                if repeat
                    && REPEAT_REARMED.swap(1, Ordering::Release) == 0
                    && p::futex_wake(&REPEAT_REARMED, 1) < 0
                {
                    stop(b"compositor: key repeat wake failed\n");
                }
                if repaint {
                    REPAINT.signal();
                }
                self.wait_for_shell_click()?;
                break;
            }
        }
    }

    fn wait_for_shell_click(&self) -> Result<()> {
        let click = SCENE.with(|s| s.shell_role.pending_click);
        if click == 0 {
            return Ok(());
        }
        let deadline = p::monotonic_time().saturating_add(wire::PANEL_INPUT_DEADLINE);
        loop {
            if SCENE.with(|s| s.shell_role.pending_click != click) {
                return Ok(());
            }
            if p::monotonic_time() >= deadline {
                // An unresponsive shell cannot indefinitely block clients.
                // Drop its partial gesture and require a fresh input epoch.
                SCENE.with(|s| {
                    if s.shell_role.pending_click == click {
                        s.shell_role.dismiss(&mut s.windows);
                        s.dirty = true;
                    }
                });
                return Ok(());
            }
            sleep(EVENT_RETRY)?;
        }
    }

    fn resume_after_lock(&mut self) -> Result<bool> {
        let (locked, generation) = SCENE.with(|s| (s.handing_off, s.lock_generation));
        if self.lock_generation == generation && !locked {
            return Ok(false);
        }
        while SCENE.with(|s| s.handing_off) {
            RESUME_INPUT.wait()?;
        }
        self.lock_generation = SCENE.with(|s| s.lock_generation);
        self.sync(true)?;
        Ok(true)
    }

    fn entries(&mut self) -> &mut [p::SeatEntry] {
        // SAFETY: exclusive inventory, initialized by the last successful sync.
        unsafe {
            core::slice::from_raw_parts_mut(
                self.inventory.ptr.as_ptr().cast::<p::SeatEntry>(),
                self.count,
            )
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PointerButtons {
    surviving: u8,
    lost: u8,
}

impl PointerButtons {
    const fn logical(self, primary_right: bool) -> Self {
        Self {
            surviving: logical_buttons(self.surviving, primary_right),
            lost: logical_buttons(self.lost, primary_right),
        }
    }
}

const fn logical_buttons(physical: u8, primary_right: bool) -> u8 {
    let mask = physical & 0b111;
    if primary_right {
        ((mask & 1) << 1) | ((mask & 2) >> 1) | (mask & 4)
    } else {
        mask
    }
}

/// Retain only input observed both before and after the inventory change.
/// A newly bound device may enter with held keys from another input context.
fn reconcile_membership(
    previous: &[p::SeatEntry],
    current: &mut [p::SeatEntry],
) -> ([u8; p::INPUT_KEY_BYTES], PointerButtons) {
    let mut keys = [0; p::INPUT_KEY_BYTES];
    let pointer_buttons = |entries: &[p::SeatEntry]| {
        entries
            .iter()
            .filter(|entry| entry.flags & p::SEAT_SOURCE_POINTER != 0)
            .fold(0u8, |held, entry| {
                held | (entry.keys[usize::from(p::BTN_LEFT / 8)] & 0b111)
            })
    };
    let old_buttons = pointer_buttons(previous);
    for entry in current.iter_mut() {
        if let Ok(index) = previous.binary_search_by_key(&entry.source, |old| old.source) {
            for (key, old) in entry.keys.iter_mut().zip(previous[index].keys) {
                *key &= old;
            }
        } else {
            entry.keys.fill(0);
        }
        if entry.flags & p::SEAT_SOURCE_KEYBOARD != 0 {
            for (aggregate, key) in keys.iter_mut().zip(entry.keys) {
                *aggregate |= key;
            }
        }
    }
    let surviving = pointer_buttons(current);
    (
        keys,
        PointerButtons {
            surviving,
            lost: old_buttons & !surviving,
        },
    )
}

#[cfg(test)]
#[test]
fn seat_membership_keeps_surviving_held_input() {
    fn entry(source: u64, flags: u64, code: usize) -> p::SeatEntry {
        let mut keys = [0; p::INPUT_KEY_BYTES];
        keys[code / 8] = 1 << (code % 8);
        p::SeatEntry {
            source,
            sequence: 0,
            flags,
            modifiers: 0,
            reserved: 0,
            keys,
        }
    }

    let keyboard = p::SEAT_SOURCE_KEYBOARD;
    let pointer = p::SEAT_SOURCE_POINTER;
    let left = usize::from(p::BTN_LEFT);
    let right = usize::from(p::BTN_LEFT + 1);
    let middle = usize::from(p::BTN_LEFT + 2);
    let side = usize::from(p::BTN_LEFT + 3);

    // Two pointers sharing BTN_LEFT: removing one keeps BTN_LEFT surviving with no lost buttons.
    let previous = [
        entry(1, keyboard, 42),
        entry(2, pointer, left),
        entry(3, pointer, left),
    ];
    let mut current = [
        entry(1, keyboard, 42),
        entry(3, pointer, left),
        entry(4, keyboard, 29),
    ];
    let (keys, buttons) = reconcile_membership(&previous, &mut current);
    assert_eq!(keys[42 / 8], 1 << (42 % 8));
    assert!(!held(&current[2], 29));
    assert_eq!(
        buttons,
        PointerButtons {
            surviving: 1,
            lost: 0,
        }
    );

    // Two pointers holding different buttons: removing the secondary button
    // reports only right as lost while left survives.
    let previous = [entry(2, pointer, left), entry(3, pointer, right)];
    let mut current = [entry(2, pointer, left)];
    let (_, buttons) = reconcile_membership(&previous, &mut current);
    assert_eq!(
        buttons,
        PointerButtons {
            surviving: 1,
            lost: 2,
        }
    );
    assert_eq!(
        buttons.logical(true),
        PointerButtons {
            surviving: 2,
            lost: 1,
        }
    );

    // Removing the drag owner while another pointer holds right loses only left.
    let mut current = [entry(3, pointer, right)];
    let (_, buttons) = reconcile_membership(&previous, &mut current);
    assert_eq!(
        buttons,
        PointerButtons {
            surviving: 2,
            lost: 1,
        }
    );

    // Undelivered side buttons do not count as lost pointer buttons.
    let previous = [entry(2, pointer, middle), entry(3, pointer, side)];
    let mut current = [entry(2, pointer, middle)];
    let (_, buttons) = reconcile_membership(&previous, &mut current);
    assert_eq!(
        buttons,
        PointerButtons {
            surviving: 4,
            lost: 0,
        }
    );
    assert_eq!(buttons.logical(true), buttons);

    let (keys, buttons) = reconcile_membership(&current, &mut []);
    assert_eq!(keys, [0; p::INPUT_KEY_BYTES]);
    assert_eq!(
        buttons,
        PointerButtons {
            surviving: 0,
            lost: 4,
        }
    );
}

fn held(entry: &p::SeatEntry, code: u16) -> bool {
    entry
        .keys
        .get(usize::from(code / 8))
        .is_some_and(|byte| byte & (1 << (code % 8)) != 0)
}

// Match the seat's qualified EV_KEY range for mouse buttons. Only the first
// three map to window events, but every physical mouse button forms a chord.
const POINTER_BUTTONS: core::ops::Range<u16> = p::BTN_LEFT..0x120;

fn super_chord_held(entries: &[p::SeatEntry], super_code: u16) -> bool {
    entries.iter().any(|entry| {
        // Seat snapshots track physical buttons even if a focus boundary
        // cleared the window layer's logical button state.
        (entry.flags & p::SEAT_SOURCE_POINTER != 0
            && POINTER_BUTTONS.into_iter().any(|code| held(entry, code)))
            || (entry.flags & p::SEAT_SOURCE_KEYBOARD != 0
                && entry.keys.iter().enumerate().any(|(index, &keys)| {
                    let ignore = if index == usize::from(super_code / 8) {
                        1 << (super_code % 8)
                    } else {
                        0
                    };
                    keys & !ignore != 0
                }))
    })
}

#[cfg(test)]
#[test]
fn held_button_on_another_seat_source_disqualifies_super() {
    fn entry(source: u64, flags: u64) -> p::SeatEntry {
        p::SeatEntry {
            source,
            flags,
            sequence: 0,
            modifiers: 0,
            reserved: 0,
            keys: [0; 96],
        }
    }
    let mut s = Scene::new();
    s.resize(800, 600);
    s.shell_role.attach();
    let mut entries = [
        entry(1, p::SEAT_SOURCE_KEYBOARD),
        entry(2, p::SEAT_SOURCE_POINTER),
    ];
    let event = |code, value| p::InputEvent {
        kind: 1,
        code,
        value,
        time_ns: 0,
        source: 0,
        sequence: 0,
        flags: 0,
        modifiers: 0,
    };
    for button in [p::BTN_LEFT, p::BTN_LEFT + 3] {
        deliver_report(&mut s, &mut entries, 1, &[event(button, 1)]);
        for value in [1, 0] {
            deliver_report(&mut s, &mut entries, 0, &[event(125, value)]);
        }
        assert!(!s.shell_role.keyboard_captured());
        // Recovery can clear logical button state while the raw snapshot
        // still records a held physical button.
        s.windows.input_reset();
        for value in [1, 0] {
            deliver_report(&mut s, &mut entries, 0, &[event(126, value)]);
        }
        assert!(!s.shell_role.keyboard_captured());
        deliver_report(&mut s, &mut entries, 1, &[event(button, 0)]);
        // The reverse order also cancels the candidate for this button.
        deliver_report(&mut s, &mut entries, 0, &[event(125, 1)]);
        deliver_report(&mut s, &mut entries, 1, &[event(button, 1)]);
        deliver_report(&mut s, &mut entries, 0, &[event(125, 0)]);
        assert!(!s.shell_role.keyboard_captured());
        deliver_report(&mut s, &mut entries, 1, &[event(button, 0)]);
    }
    for value in [1, 0] {
        deliver_report(&mut s, &mut entries, 0, &[event(126, value)]);
    }
    assert!(s.shell_role.keyboard_captured());
}

fn wheel_delta(axis: u16, value: i32, source_flags: u64, natural_scroll: bool) -> i32 {
    if axis == p::REL_WHEEL && natural_scroll && source_flags & p::SEAT_SOURCE_TOUCHPAD != 0 {
        value.saturating_neg()
    } else {
        value
    }
}

#[cfg(test)]
#[test]
fn natural_scroll_reverses_vertical_touchpad_events_only() {
    let mouse = p::SEAT_SOURCE_POINTER;
    let touchpad = mouse | p::SEAT_SOURCE_TOUCHPAD;
    for delta in [-3, 2] {
        assert_eq!(wheel_delta(p::REL_WHEEL, delta, touchpad, false), delta);
        assert_eq!(wheel_delta(p::REL_WHEEL, delta, touchpad, true), -delta);
        assert_eq!(wheel_delta(p::REL_WHEEL, delta, mouse, true), delta);
        assert_eq!(wheel_delta(6, delta, touchpad, true), delta);
    }
    assert_eq!(
        wheel_delta(p::REL_WHEEL, i32::MIN, touchpad, true),
        i32::MAX
    );
}

fn scale_motion(delta: i64, scale: i64, remainder: i64) -> (i64, i64) {
    let scaled = delta * scale + remainder;
    (scaled / 10_000, scaled % 10_000)
}

#[cfg(test)]
#[test]
fn slow_pointer_motion_preserves_fractional_steps_in_both_directions() {
    for delta in [-1, 1] {
        let (mut moved, mut residue) = (0, 0);
        for _ in 0..4 {
            let (step, remainder) = scale_motion(delta, 2500, residue);
            moved += step;
            residue = remainder;
        }
        assert_eq!((moved, residue), (delta, 0));
        assert_eq!(scale_motion(delta, 10_000, 0), (delta, 0));
    }
}

#[cfg(test)]
#[test]
fn touchpad_motion_acceleration_and_held_mapping_change() {
    fn entry(source: u64, flags: u64) -> p::SeatEntry {
        p::SeatEntry {
            source,
            flags,
            sequence: 0,
            modifiers: 0,
            reserved: 0,
            keys: [0; 96],
        }
    }
    let rel = |code, value| p::InputEvent {
        kind: p::EV_REL,
        code,
        value,
        time_ns: 0,
        source: 0,
        sequence: 0,
        flags: 0,
        modifiers: 0,
    };
    let btn = |code, value| p::InputEvent {
        kind: 1,
        code,
        value,
        time_ns: 0,
        source: 0,
        sequence: 0,
        flags: 0,
        modifiers: 0,
    };
    let mut s = Scene::new();
    s.resize(800, 600);
    s.shell_role.attach();
    let mut entries = [
        entry(1, p::SEAT_SOURCE_POINTER),
        entry(2, p::SEAT_SOURCE_POINTER | p::SEAT_SOURCE_TOUCHPAD),
    ];

    // Touchpad motion with acceleration enabled doubles a 20-unit report to 40 pixels.
    s.preferences.0[4] = 100;
    s.preferences.0[5] = 1;
    let start_x = s.pointer.x;
    deliver_report(&mut s, &mut entries, 1, &[rel(p::REL_X, 20)]);
    assert_eq!(s.pointer.x, start_x + 40);

    // Mapping change during a held touchpad button waits until the physical gesture ends.
    deliver_report(&mut s, &mut entries, 1, &[btn(p::BTN_LEFT, 1)]);
    assert!(!s.primary_right);
    s.preferences.0[3] = 1;
    deliver_report(&mut s, &mut entries, 1, &[rel(p::REL_X, 4)]);
    assert!(!s.primary_right);
    deliver_report(&mut s, &mut entries, 1, &[btn(p::BTN_LEFT, 0)]);
    assert!(!s.primary_right);
    // Next touchpad event adopts the new mapping now that both physical buttons are up.
    deliver_report(&mut s, &mut entries, 1, &[btn(p::BTN_LEFT, 1)]);
    assert!(s.primary_right);
    deliver_report(&mut s, &mut entries, 1, &[btn(p::BTN_LEFT, 0)]);
}

fn deliver_report(
    s: &mut Scene,
    entries: &mut [p::SeatEntry],
    source: usize,
    report: &[p::InputEvent],
) -> (bool, bool) {
    let pointer = entries[source].flags & p::SEAT_SOURCE_POINTER != 0;
    let keyboard = entries[source].flags & p::SEAT_SOURCE_KEYBOARD != 0;
    if pointer {
        // Change the logical mapping only between physical button gestures.
        // All clients and chrome see matching press/release identities.
        if !entries.iter().any(|entry| {
            entry.flags & p::SEAT_SOURCE_POINTER != 0
                && [p::BTN_LEFT, p::BTN_LEFT + 1]
                    .iter()
                    .any(|&code| held(entry, code))
        }) {
            s.primary_right = s.preferences.0[3] != 0;
        }
        let (mut dx, mut dy) = (0i64, 0i64);
        for e in report.iter().filter(|e| e.kind == p::EV_REL) {
            match e.code {
                p::REL_X => dx += i64::from(e.value),
                p::REL_Y => dy += i64::from(e.value),
                _ => {}
            }
        }
        let gain = if s.preferences.0[5] != 0 {
            100 + (dx.abs().max(dy.abs()) * 5).min(100)
        } else {
            100
        };
        let scale = s.preferences.0[4] as i64 * gain;
        (dx, s.pointer_remainder.0) = scale_motion(dx, scale, s.pointer_remainder.0);
        (dy, s.pointer_remainder.1) = scale_motion(dy, scale, s.pointer_remainder.1);
        s.pointer.x = (s.pointer.x as i64 + dx).clamp(0, s.width.saturating_sub(1) as i64) as usize;
        s.pointer.y =
            (s.pointer.y as i64 + dy).clamp(0, s.height.saturating_sub(1) as i64) as usize;
        let time = report.first().map_or(0, |event| event.time_ns);
        s.shell_role
            .motion(&mut s.windows, s.pointer.position(), time);
        s.dirty |= dx != 0 || dy != 0;
    }
    let mut repeat_armed = false;
    for e in report {
        if pointer && e.kind == p::EV_REL && matches!(e.code, 6 | p::REL_WHEEL) {
            s.shell_role.wheel(
                &mut s.windows,
                s.pointer.position(),
                e.code,
                wheel_delta(
                    e.code,
                    e.value,
                    entries[source].flags,
                    s.preferences.0[7] != 0,
                ),
            );
        }
        // Raw typematic repeats may be present on PS/2 and absent on other
        // transports. The graphical seat uses one focus-bound repeat timer.
        if e.kind != 1 || !matches!(e.value, 0..=1) {
            continue;
        }
        let is_button = pointer && POINTER_BUTTONS.contains(&e.code);
        let is_key = keyboard && !is_button;
        if !is_button && !is_key {
            continue;
        }
        let was_held = held(&entries[source], e.code);
        let Some(byte) = entries[source].keys.get_mut(usize::from(e.code / 8)) else {
            continue;
        };
        let bit = 1 << (e.code % 8);
        if e.value == 1 {
            *byte |= bit;
        } else {
            *byte &= !bit;
        }
        let category = if is_button {
            p::SEAT_SOURCE_POINTER
        } else {
            p::SEAT_SOURCE_KEYBOARD
        };
        if was_held == (e.value == 1)
            || entries
                .iter()
                .enumerate()
                .any(|(i, entry)| i != source && entry.flags & category != 0 && held(entry, e.code))
        {
            continue;
        }
        if is_button {
            if e.code > p::BTN_LEFT + 2 {
                if e.value == 1 {
                    s.windows.cancel_super_tap();
                }
                continue;
            }
            #[cfg(m17_test)]
            if e.code == p::BTN_LEFT && e.value == 1 {
                s.pointer.alternate = !s.pointer.alternate;
            }
            s.shell_role.button(
                &mut s.windows,
                s.pointer.position(),
                if s.primary_right && e.code <= p::BTN_LEFT + 1 {
                    p::BTN_LEFT + 1 - (e.code - p::BTN_LEFT)
                } else {
                    e.code
                },
                e.value == 1,
                e.time_ns,
            );
            s.dirty = true;
        } else {
            let modifier = |codes: [u16; 2]| {
                entries.iter().any(|entry| {
                    entry.flags & p::SEAT_SOURCE_KEYBOARD != 0
                        && codes.iter().any(|&code| held(entry, code))
                })
            };
            let ctrl = modifier([29, 97]);
            let alt = modifier([56, 100]);
            if graphics_trace::COMPARISON && e.code == 88 && ctrl && alt {
                if e.value == 1 {
                    EXPORT_TRACE.store(true, Ordering::Release);
                }
                continue;
            }
            if s.windows.lock_key(e.code, e.value == 1) {
                s.windows.cancel_super_tap();
                continue;
            }
            let escape_pressed = e.code == 1 && e.value == 1;
            // Recovery takes priority over the switcher's keyboard grab.
            let shift = modifier([42, 54]);
            let shell_modifiers = u64::from(shift)
                | (u64::from(ctrl) << 1)
                | (u64::from(alt) << 2)
                | (s.windows.locks() << 3);
            if SHOW_SHELL && escape_pressed && ctrl && alt && shift {
                // An unattached role drops the request. Never fall through
                // to compositor recovery while init replaces the shell.
                s.shell_role.request_restart();
                continue;
            }
            if escape_pressed && (cfg!(m17_test) || (ctrl && alt)) {
                return (true, false);
            }
            // A physical power press follows the same modal path as Ctrl+Alt+Del.
            if e.code == p::KEY_POWER {
                if e.value == 1 && s.can_lock && !s.handing_off && !s.shell_role.modal {
                    s.shell_role.security(&mut s.windows);
                    s.dirty = true;
                    repeat_armed = false;
                }
                continue;
            }
            if s.can_lock && !s.shell_role.modal && ctrl && alt && e.code == 111 && e.value == 1 {
                s.shell_role.security(&mut s.windows);
                s.dirty = true;
                repeat_armed = false;
                continue;
            }
            const KEY_L: u16 = 38;
            if SHOW_SHELL
                && e.code == KEY_L
                && e.value == 1
                && ctrl
                && alt
                && !shift
                && !modifier([125, 126])
                && s.begin_session_lock().is_ok()
            {
                // Stop the report at the lock boundary. Seat resync after
                // unlock discards held keys, including the triggering L.
                return (false, false);
            }
            if SHOW_SHELL && s.can_lock && e.code == wire::KEY_SYSRQ {
                s.windows.cancel_super_tap();
                if e.value == 1
                    && !ctrl
                    && !alt
                    && !shift
                    && !s.handing_off
                    && !s.windows.switching()
                {
                    s.shell_role.print_screen();
                }
                continue;
            }
            if s.shell_role.modal {
                s.shell_role.key(e.code, shell_modifiers, e.value == 1);
                continue;
            }
            let another_held =
                e.value == 1 && matches!(e.code, 125 | 126) && super_chord_held(entries, e.code);
            if SHOW_SHELL && s.windows.super_tap(e.code, e.value, another_held) {
                s.shell_role.toggle(&mut s.windows);
                s.dirty = true;
                continue;
            }
            let was_switching = s.windows.switching();
            if SHOW_SHELL && s.windows.switch_key(e.code, e.value == 1, alt, shift, ctrl) {
                if !was_switching && s.windows.switching() {
                    s.shell_role.dismiss(&mut s.windows);
                }
                s.dirty = true;
                continue;
            }
            if escape_pressed && ctrl {
                if !s.windows.escape_file_drag() {
                    s.shell_role.toggle(&mut s.windows);
                }
                s.dirty = true;
                continue;
            }
            if !s.shell_role.key(e.code, shell_modifiers, e.value == 1) {
                const KEY_F4: u16 = 62;
                if e.code == KEY_F4 && e.value == 1 && alt && !ctrl && !shift {
                    s.windows.close_focused();
                    continue;
                }
                repeat_armed |= s.windows.key_transition(
                    e.code,
                    e.value,
                    p::monotonic_time(),
                    ctrl || alt || modifier([125, 126]),
                );
            }
        }
    }
    (false, repeat_armed)
}

entry!(input_entry, input_main);
extern "C" fn input_main(_: u64) -> ! {
    await_ready();
    let mut input = SCENE.with(|s| s.input.take().unwrap());
    if let Err(e) = input.collect() {
        log_error(b"compositor: input failed ", e);
    }
    p::exit_status(1)
}

fn await_ready() {
    let h = READY.load(Ordering::Acquire);
    // SAFETY: main publishes the funded semaphore before constructing workers.
    if unsafe { p::semaphore_acquire(h) } != 0 {
        thread_exit();
    }
}

const SHOW_SHELL: bool = !cfg!(m17_test);

#[derive(Clone, Copy)]
struct WindowMemory {
    copied: u64,
    private: usize,
    shared: usize,
    packet: usize,
}

/// Two reusable scene snapshots and the pins for the current composition.
/// Growth is funded during admission, before exposing the new slot.
struct RenderStorage {
    displayed: Visual,
    next: Visual,
    images: Buffer<Option<ImageRef>>,
    icons: Buffer<Option<ImageRef>>,
    updates: Buffer<SurfaceDamage>,
    paint_memory: Option<WindowMemory>,
}

impl RenderStorage {
    const fn new() -> Self {
        Self {
            displayed: Visual::new(),
            next: Visual::new(),
            images: Buffer::new(),
            icons: Buffer::new(),
            updates: Buffer::new(),
            paint_memory: None,
        }
    }

    fn fund(capacity: usize) -> Result<Self> {
        let mut storage = Self::new();
        storage.displayed.reserve(capacity)?;
        storage.next.reserve(capacity)?;
        storage.images.reserve(capacity)?;
        storage.icons.reserve(capacity)?;
        storage.updates.reserve(capacity)?;
        Ok(storage)
    }

    fn snapshot(&mut self, scene: &mut Scene) {
        debug_assert!(self.images.is_empty() && self.icons.is_empty());
        scene.windows.snapshot_into(&mut self.next.windows);
        self.updates.clear();
        for slot in scene.slots.iter_mut() {
            self.images
                .push(slot.peer.as_ref().and_then(|peer| peer.image.clone()));
            self.icons.push(
                slot.peer
                    .as_ref()
                    .filter(|peer| peer.managed)
                    .and_then(|peer| peer.icon.as_ref().or(scene.generic_icon.as_ref()))
                    .cloned(),
            );
            self.updates
                .push(core::mem::replace(&mut slot.damage, SurfaceDamage::None));
        }
        if graphics_trace::COMPARISON {
            self.paint_memory = self.next.windows.active.and_then(|index| {
                let peer = scene.slots[index].peer.as_ref()?;
                if peer.title?.text() != b"Paint" {
                    return None;
                }
                let image = self.images[index].as_ref()?.info();
                Some(WindowMemory {
                    copied: peer.pixel_copy_bytes,
                    private: image.mapping_bytes,
                    shared: image.external.as_ref().map_or(0, |mapping| mapping.size),
                    packet: if peer.options & CONNECTION_BULK != 0 {
                        BULK_PACKET
                    } else {
                        0
                    },
                })
            });
        }
        self.next.capture(scene.pointer, &self.images, &scene.slots);
        self.next.preview = scene.shell_role.hover.visible;
        self.next.shell = scene.shell_role.frame.clone();
        self.next.modal = scene.shell_role.modal;
        self.next.work_height = (scene.height as i32 - scene.shell_role.panel_height()).max(1);
    }

    fn publish(&mut self) {
        core::mem::swap(&mut self.displayed, &mut self.next);
    }
}

struct Frame {
    handle: u64,
    mode: p::GraphicsInfo,
    pixels: Mapping,
    displayed: bool,
    reference: Option<Mapping>,
}

fn graphics_info(handle: u64) -> Result<p::GraphicsInfo> {
    let mut info = p::GraphicsInfo {
        size: 72,
        version: 1,
        generation: 0,
        connected: 0,
        width: 0,
        height: 0,
        stride: 0,
        frame_bytes: 0,
        format: 0,
    };
    // SAFETY: initialized, private and resident output.
    status(unsafe { p::graphics_get_info(handle, &mut info) })?;
    Ok(info)
}

impl Frame {
    fn new(handle: u64, mode: p::GraphicsInfo) -> Result<Self> {
        if mode.connected == 0 {
            return Err(-11);
        }
        if mode.width == 0
            || mode.height == 0
            || mode.format != p::GRAPHICS_BGRX
            || mode.width.checked_mul(4) != Some(mode.stride)
            || mode.height.checked_mul(mode.stride) != Some(mode.frame_bytes)
        {
            return Err(-5);
        }
        if mode.frame_bytes > FRAME_BUDGET as u64 {
            return Err(-12);
        }
        let pixels = Mapping::new(mode.frame_bytes as usize)?;
        let reference = VERIFY_DAMAGE
            .then(|| Mapping::new(mode.frame_bytes as usize))
            .transpose()?;
        status(p::graphics_acquire(handle))?;
        SCENE.with(|s| s.resize(mode.width as usize, mode.height as usize));
        wake_window_events();
        Ok(Self {
            handle,
            mode,
            pixels,
            displayed: false,
            reference,
        })
    }

    fn repaint(
        &mut self,
        chrome: &mut paint::ChromeFont,
        render: &mut RenderStorage,
        output_trace: &mut graphics_trace::Trace,
    ) -> Result<bool> {
        if let (Some(flurry), fields) = SCENE.with(|s| (s.saving, s.clock_sample)) {
            // Force a complete desktop repaint after dismissal, even when
            // none of the underlying clients has submitted new content.
            self.displayed = false;
            let width = self.mode.width as usize;
            // SAFETY: Frame::new validated a tightly packed BGRX mapping, owned by this renderer.
            let pixels = unsafe {
                core::slice::from_raw_parts_mut(
                    self.pixels.ptr.as_ptr().cast(),
                    self.mode.frame_bytes as usize / 4,
                )
            };
            saver::Screen {
                pixels,
                width,
                stride: width,
            }
            .draw(flurry, fields, p::monotonic_time());
            self.present_full()?;
            return Ok(true);
        }
        let profile_render = desktop::profile_time();
        let started = if graphics_trace::ENABLED {
            p::monotonic_time()
        } else {
            trace_time()
        };
        // Release retired shell pixels outside the scene lock.
        drop(render.next.shell.take());
        let (ready, retired) = SCENE.with(|s| {
            if m36i::repaint_held() {
                return (false, None);
            }
            let retired = s.prepared_render.take().map(|funded| {
                self.displayed = false;
                core::mem::replace(render, funded)
            });
            if !s.dirty && self.displayed {
                return (false, retired);
            }
            s.dirty = false;
            render.snapshot(s);
            (true, retired)
        });
        drop(retired);
        if !ready {
            if graphics_trace::COMPARISON {
                output_trace.record(format_args!("idle wake {started}"));
            } else {
                output_trace.flush();
            }
            return Ok(false);
        }
        let width = self.mode.width as usize;
        let height = self.mode.height as usize;
        let screen = Rect::new(0, 0, width as i32, height as i32);
        let reader_probe = m36i::hold_renderer_read(render);
        let visual = &render.next;
        let images = &render.images;
        let icons = &render.icons;
        let pointer = visual.pointer;
        let mut damage = visual.damage(
            screen,
            self.displayed.then_some(&render.displayed),
            &render.updates,
        );
        let interrupt = m36i::repaint_probe(visual, &render.updates, &mut damage);
        let regions = damage.regions();
        if regions.is_empty() && self.reference.is_none() {
            output_trace.record(format_args!(
                "output {} {started} empty 0",
                self.mode.generation
            ));
            render.images.clear();
            render.icons.clear();
            render.publish();
            self.displayed = true;
            return Ok(false);
        }
        // SAFETY: sole renderer owns the mapping, which fits the validated mode.
        let frame = unsafe {
            core::slice::from_raw_parts_mut(self.pixels.ptr.as_ptr().cast::<u32>(), width * height)
        };
        let mut paint = |frame: &mut [u32], region| {
            let shell = visual.shell.as_ref().filter(|shell| {
                let image = shell.image.info();
                (image.width, image.height) == (width, height)
            });
            let shown = shell.filter(|shell| (shell.mode == wire::MODAL) == visual.modal);
            let background = if visual.modal {
                0
            } else {
                shown.map_or(0x001a2732, |shell| shell.background)
            };
            let work = visual.work_height;
            let mut canvas =
                paint::Canvas::new(frame, width, height, work, background, chrome, region);
            if visual.modal {
                if let Some(shell) = shown {
                    canvas.overlay(shell.image.pixels(), screen);
                }
                canvas.pointer(pointer.x, pointer.y, pointer.alternate);
                return;
            }
            if let Some(wallpaper) = shown.and_then(|shell| shell.wallpaper.as_ref()) {
                canvas.surface(screen, wallpaper.pixels(), width, height);
            }
            for (index, layer) in visual.layers.iter().enumerate() {
                if let Some(layer) = layer
                    && layer.chrome.is_none()
                    && let Some(image) = &images[index]
                {
                    let size = image.info();
                    canvas.surface(layer.bounds, image.pixels(), size.width, size.height);
                }
            }
            if SHOW_SHELL {
                for (index, chrome, maximized) in visual.windows.visible() {
                    if let Some(image) = &images[index] {
                        canvas.window(
                            *chrome,
                            visual.windows.active == Some(index),
                            maximized,
                            image,
                            icons[index].as_ref(),
                        );
                    }
                }
                if let Some(shell) = shown {
                    canvas.overlay(shell.image.pixels(), shell.panel);
                    canvas.overlay(shell.image.pixels(), shell.popup);
                }
                if let Some(preview) = visual.preview {
                    canvas.task_preview(preview, &visual.windows, images, icons);
                }
                canvas.switcher(&visual.windows, images, icons);
            }
            canvas.pointer(pointer.x, pointer.y, pointer.alternate);
        };
        for &region in regions {
            paint(frame, region);
        }
        if let Some(reference) = &mut self.reference {
            // SAFETY: independent verification mapping of the same dimensions.
            let reference = unsafe {
                core::slice::from_raw_parts_mut(
                    reference.ptr.as_ptr().cast::<u32>(),
                    width * height,
                )
            };
            paint(reference, screen);
            assert!(
                frame == reference,
                "retained composition differs from full repaint"
            );
        }
        if regions.is_empty() {
            output_trace.record(format_args!(
                "output {} {started} empty 0",
                self.mode.generation
            ));
            render.images.clear();
            render.icons.clear();
            render.publish();
            self.displayed = true;
            return Ok(false);
        }
        let composed = trace_time();
        #[cfg(m17_test)]
        fixture::before_present(images, self.mode.generation);
        let mut sampled = [0; 2];
        if graphics_trace::ENABLED && !visual.modal {
            for (i, chrome, _) in visual.windows.visible() {
                let kind = match chrome.title.text() {
                    b"Paint" if visual.windows.active == Some(i) => 0,
                    b"Scopa" => 1,
                    _ => continue,
                };
                if let Some(image) = &images[i]
                    && regions
                        .iter()
                        .any(|region| !region.intersection(chrome.bounds.content()).empty())
                {
                    sampled[kind] = image.info().revision.load(Ordering::Relaxed);
                }
            }
        }
        let profile_target = if desktop::PROFILE {
            visual.windows.visible().find_map(|(index, chrome, _)| {
                if visual.windows.active != Some(index)
                    || images[index].is_none()
                    || !regions
                        .iter()
                        .any(|region| !region.intersection(chrome.bounds.content()).empty())
                {
                    return None;
                }
                let title = chrome.title.text();
                if title == b"Editor" || title.ends_with(b"Editor") {
                    Some("compositor-editor")
                } else if title == b"Calculator" {
                    Some("compositor-calculator")
                } else {
                    None
                }
            })
        } else {
            None
        };
        m36i::renderer_read_finished(reader_probe, render);
        render.images.clear();
        render.icons.clear();
        let profile_submit = desktop::profile_time();
        let submitted = trace_time();
        for (sent, &region) in regions.iter().enumerate() {
            let mut present = p::GraphicsPresent {
                size: 48,
                version: 1,
                generation: self.mode.generation,
                pixels: self.pixels.ptr.as_ptr() as u64,
                frame_bytes: self.mode.frame_bytes,
                flags: 0,
            };
            // SAFETY: sole renderer holds the resident source stable until return.
            let result = unsafe {
                if region == screen {
                    p::graphics_present(self.handle, &present)
                } else {
                    present.size = 64;
                    p::graphics_present_region(
                        self.handle,
                        &p::GraphicsPresentRegion {
                            frame: present,
                            x: region.x as u32,
                            y: region.y as u32,
                            width: region.w as u32,
                            height: region.h as u32,
                        },
                    )
                }
            };
            if let Err(error) = status(result) {
                output_trace.record(format_args!(
                    "output {} {started} interrupted {sent} {} {error} {}",
                    self.mode.generation,
                    regions.len(),
                    sampled[0],
                ));
                if !graphics_trace::COMPARISON {
                    output_trace.flush();
                }
                return Err(error);
            }
            if interrupt && sent == 0 {
                m36i::interrupt(sampled[0]);
            }
        }
        if desktop::PROFILE {
            desktop::profile("compositor-present", profile_submit);
            desktop::profile(profile_target.unwrap_or("compositor-frame"), profile_render);
        }
        if graphics_trace::ENABLED {
            let completed = p::monotonic_time();
            let [paint, scopa] = sampled;
            output_trace.record(format_args!(
                "output {} {started} complete {} {completed} {paint} {scopa}",
                self.mode.generation,
                regions.len(),
            ));
        }
        if let Some(memory) = render.paint_memory
            && sampled[0] != 0
        {
            output_trace.record(format_args!(
                "compositor memory {started} {} {} {} {}",
                memory.copied, memory.private, memory.shared, memory.packet
            ));
        }
        if TRACE {
            let pixels: usize = regions.iter().map(|r| r.w as usize * r.h as usize).sum();
            trace(format_args!(
                "frame {started} {composed} {submitted} {} {} {pixels} {}",
                trace_time(),
                regions.len(),
                pixels * 4
            ));
        }
        render.publish();
        self.displayed = true;
        Ok(true)
    }

    fn conceal(&mut self) -> Result<()> {
        // SAFETY: the renderer exclusively owns the complete frame mapping.
        unsafe {
            core::slice::from_raw_parts_mut(
                self.pixels.ptr.as_ptr(),
                self.mode.frame_bytes as usize,
            )
        }
        .fill(0);
        self.present_full()
    }

    fn present_full(&self) -> Result<()> {
        let present = p::GraphicsPresent {
            size: 48,
            version: 1,
            generation: self.mode.generation,
            pixels: self.pixels.ptr.as_ptr() as u64,
            frame_bytes: self.mode.frame_bytes,
            flags: 0,
        };
        // SAFETY: the resident frame remains stable through fenced presentation.
        status(unsafe { p::graphics_present(self.handle, &present) }).map(drop)
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        p::graphics_release(self.handle);
    }
}

enum Acquired {
    Frame(Frame),
    LockRequired,
}

fn acquire_and_paint(
    handle: u64,
    chrome: &mut paint::ChromeFont,
    render: &mut RenderStorage,
    output_trace: &mut graphics_trace::Trace,
) -> Result<Frame> {
    match acquire_and_paint_checked(handle, true, false, chrome, render, output_trace)? {
        Acquired::Frame(frame) => Ok(frame),
        Acquired::LockRequired => unreachable!(),
    }
}

fn acquire_and_paint_checked(
    handle: u64,
    owner_unlocked: bool,
    dismiss_shell: bool,
    chrome: &mut paint::ChromeFont,
    render: &mut RenderStorage,
    output_trace: &mut graphics_trace::Trace,
) -> Result<Acquired> {
    let deadline = p::monotonic_time().saturating_add(START_DEADLINE);
    loop {
        let result = (|| -> Result<Acquired> {
            let mut frame = Frame::new(handle, graphics_info(handle)?)?;
            let lock_on_close = SCENE.with(|s| s.lock_on_lid_close);
            let arm = if lock_on_close {
                p::graphics_panel_lid_lock(handle, true)
            } else {
                -19
            };
            if arm == -125 {
                return Err(-125);
            }
            let panel_supported = arm != -19;
            let pending = arm == 1 || (arm < 0 && panel_supported);
            let sample = lid_sample();
            if SCENE.with(|s| {
                s.lid_lock_before_resume(owner_unlocked, pending, panel_supported, sample)
            }) {
                drop(frame);
                return Ok(Acquired::LockRequired);
            }
            if dismiss_shell {
                SCENE.with(|s| {
                    s.shell_role.dismiss(&mut s.windows);
                    s.dirty = true;
                });
            }
            m36i::before_recovery_snapshot()?;
            frame.repaint(chrome, render, output_trace)?;
            #[cfg(m44b_panel_test)]
            if dismiss_shell {
                log(b"M44B: desktop presented after handoff\n");
            }
            Ok(Acquired::Frame(frame))
        })();
        match result {
            Err(-11 | -16) if p::monotonic_time() < deadline => sleep(TICK)?,
            Ok(Acquired::Frame(frame)) => {
                if p::monotonic_time() >= deadline {
                    return Err(-110);
                }
                SCENE.with(|s| s.image_admission = true);
                return Ok(Acquired::Frame(frame));
            }
            Ok(Acquired::LockRequired) => return Ok(Acquired::LockRequired),
            other => return other,
        }
    }
}

fn comparison_trace(startup: &p::Startup) -> Result<graphics_trace::Trace> {
    let mut environment = p::Environment::new();
    // SAFETY: the compositor's startup record remains pinned by the entry task.
    unsafe { environment.from_startup(startup)? };
    let home = environment.get(b"HOME")?.ok_or(-2)?;
    let mut path = Buffer::new();
    path.append(home)?;
    path.append(b"/.gultall-m36j-output-trace")?;
    let descriptor = p::FsOpenDesc {
        size: size_of::<p::FsOpenDesc>() as u64,
        version: 1,
        flags: p::FS_CREATE,
        path: path.as_ptr() as u64,
        path_bytes: path.len() as u64,
        rights: p::FS_WRITE,
    };
    // SAFETY: descriptor and counted path remain live through the native open.
    let file = Handle::new(unsafe { p::fs_open(&descriptor as *const _ as u64) })?;
    graphics_trace::Trace::in_file(file)
}

desktop::entry!(authorization_entry, authorization_worker);
static LOCK_REQUESTS: AtomicU64 = AtomicU64::new(0);
static DISPLAY: AtomicU64 = AtomicU64::new(0);
#[cfg(m44b_panel_test)]
static M44B_DELAY_POLL: AtomicBool = AtomicBool::new(false);
#[cfg(m44b_panel_test)]
static M44B_SKIP_DESKTOP_POLL: AtomicBool = AtomicBool::new(false);
#[cfg(m44b_panel_test)]
static M44B_FAIL_NEXT_LID_READ: AtomicBool = AtomicBool::new(false);
#[cfg(m44b_panel_test)]
const M44B_TEST_PANEL_LID: u64 = 0x3f0;

fn lock_preempts_authorization() -> Result<()> {
    send(
        LOCK_REQUESTS.load(Ordering::Acquire),
        &[PREEMPT_AUTHORIZATION_REQUEST],
        None,
    )
}

extern "C" fn authorization_worker(endpoint: u64) -> ! {
    let mut command = [0];
    while receive(endpoint, &mut command, false).is_ok_and(|(length, _)| length == 1)
        && command[0] == 1
    {
        SCENE.with(|scene| {
            if !scene.handing_off {
                scene.handing_off = true;
                scene.authorizing = true;
            }
        });
        REPAINT.signal();
    }
    desktop::thread_exit()
}

fn run(startup: &p::Startup, mut chrome: paint::ChromeFont, natural_scroll: bool) -> Result<()> {
    let base = startup
        .grant_count
        .checked_sub(if cfg!(m17_test) { 1 } else { 2 })
        .ok_or(-13)?;
    if !matches!(base, 4 | 6 | 7) {
        return Err(-13);
    }
    let session = grant(startup, 0, p::DIRECTORY, p::LOOKUP | p::PUBLISH)?;
    let graphics = grant(startup, 1, 6, DISPLAY_RIGHTS)?;
    DISPLAY.store(graphics.0, Ordering::Release);
    let seat = grant(startup, 2, p::SEAT_SUBSCRIPTION, DESKTOP_SEAT_RIGHTS)?;
    let start = grant(startup, 3, p::ENDPOINT, p::RECEIVE)?;
    let lock_channels = (base >= 6)
        .then(|| {
            Ok::<_, i64>((
                grant(startup, 4, p::ENDPOINT, p::SEND)?,
                grant(startup, 5, p::ENDPOINT, p::RECEIVE)?,
            ))
        })
        .transpose()?;
    let authorization = (base == 7)
        .then(|| grant(startup, 6, p::ENDPOINT, p::RECEIVE))
        .transpose()?;
    if let Some((requests, _)) = &lock_channels {
        LOCK_REQUESTS.store(requests.0, Ordering::Release);
    }
    let shell = (!cfg!(m17_test))
        .then(|| grant(startup, base as usize, p::ENDPOINT, p::RECEIVE))
        .transpose()?;
    let domain = grant(
        startup,
        startup.grant_count as usize - 1,
        p::INPUT_MANAGER,
        0,
    )?;
    #[cfg(m17_test)]
    fixture::configure(startup);
    #[cfg(m38c_lifecycle_test)]
    // SAFETY: startup retains the immutable argument record for this process.
    let preempt_test = unsafe { desktop::argument(startup, 1) } == Some(b"m38c-preempt");
    #[cfg(m44b_panel_test)]
    let (m44b_lid_before, m44b_lid_after, m44b_lid_read_fail, m44b_missing_baseline) = {
        // SAFETY: startup retains the immutable argument record for this process.
        let arg = unsafe { desktop::argument(startup, 1) };
        let before = arg == Some(b"m44b-lid-before");
        let after = arg == Some(b"m44b-lid-after");
        let read_fail = arg == Some(b"m44b-lid-read-fail");
        let missing_baseline = arg == Some(b"m44b-missing-baseline");
        if before || after || read_fail {
            M44B_DELAY_POLL.store(true, Ordering::Release);
        }
        if missing_baseline {
            M44B_SKIP_DESKTOP_POLL.store(true, Ordering::Release);
            M44B_FAIL_NEXT_LID_READ.store(true, Ordering::Release);
        }
        (before, after, read_fail, missing_baseline)
    };
    let mut start_command = [0; HEADER];
    let (n, readiness) = receive(start.0, &mut start_command, !cfg!(m17_test))?;
    if n != HEADER || decode(&start_command) != Some((START, 0, 0)) {
        return Err(-22);
    }
    drop(start);
    drop(domain);

    #[cfg(m17_test)]
    {
        fixture::verify_inherited_lease(graphics.0)?;
        fixture::verify_grants(seat.0, graphics.0);
    }

    let descriptor = p::MutexDesc {
        size: 32,
        version: 1,
        flags: 0,
        reserved: 0,
    };
    // SAFETY: private resident descriptor.
    let lock = Handle::new(unsafe { p::mutex_create(&descriptor as *const _ as u64) })?;
    SCENE.mutex.store(lock.0, Ordering::Release);
    let _clipboard_lock = clipboard::install(startup)?;
    let gate = p::SemaphoreDesc {
        size: 40,
        version: 1,
        flags: 0,
        initial: 0,
        maximum: STARTUP_WORKERS,
    };
    // SAFETY: initialized resident descriptor is read synchronously.
    let ready = Handle::new(unsafe { p::semaphore_create(&gate as *const _ as u64) })?;
    READY.store(ready.0, Ordering::Release);
    let _repaint = REPAINT.install()?;
    let _events = EVENTS.install()?;
    let _resume_input = lock_channels
        .as_ref()
        .map(|_| RESUME_INPUT.install())
        .transpose()?;
    SCENE.with(|s| {
        s.can_lock = lock_channels.is_some();
        if SHOW_SHELL {
            s.generic_icon =
                ImageRef::from_icon(include_bytes!("../config/icons/generic.png")).ok();
        }
    });
    let _authorization = authorization
        .as_ref()
        .map(|channel| desktop::thread(authorization_entry, channel.0))
        .transpose()?;
    #[cfg(m17_test)]
    fixture::reserve_budget_workspace()?;
    let mut output_trace = if graphics_trace::COMPARISON {
        comparison_trace(startup).unwrap_or_else(|error| {
            log_error(b"M36j output trace file unavailable ", error);
            graphics_trace::Trace::new()
        })
    } else {
        graphics_trace::Trace::new()
    };
    let mut render = RenderStorage::new();
    let mut environment = p::Environment::new();
    // SAFETY: native entry retains the validated startup environment.
    let _ = unsafe { environment.from_startup(startup) };
    let home = environment
        .get(b"HOME")
        .ok()
        .flatten()
        .filter(|home| !home.is_empty());
    let lock_on_lid_close = lock_channels.is_some()
        && home.is_some_and(|home| {
            gultall_settings::power_preferences::Preferences::load(home)
                .unwrap_or_default()
                .lock_on_close
        });
    SCENE.with(|s| s.lock_on_lid_close = lock_on_lid_close);
    let mut frame = acquire_and_paint(graphics.0, &mut chrome, &mut render, &mut output_trace)?;
    let mut preferences = Preferences::DEFAULT;
    preferences.0[7] = natural_scroll.into();
    if let Some(home) = home
        && let Ok((options, _)) = Preferences::load(Some(home))
    {
        preferences = options;
    }
    SCENE.with(|scene| {
        scene.preferences = preferences;
        scene.windows.set_input_preferences(preferences);
    });
    let input = Input::new(seat)?;
    SCENE.with(|s| s.input = Some(input));
    #[cfg(m32a_recovery_test)]
    {
        let path = b"/data/etc/m32a-desktop-stall-test";
        let descriptor = p::FsOpenDesc {
            size: 48,
            version: 1,
            flags: 0,
            path: path.as_ptr() as u64,
            path_bytes: path.len() as u64,
            rights: p::FS_METADATA,
        };
        // SAFETY: the descriptor and counted constant path remain resident.
        if let Ok(_marker) = Handle::new(unsafe { p::fs_open(&descriptor as *const _ as u64) }) {
            log(b"M32a compositor holding seat before readiness\n");
            loop {
                sleep(1_000_000_000)?;
            }
        }
    }
    let rendezvous = endpoint(8, HEADER, 1)?;
    let tray_rendezvous = (!cfg!(m17_test))
        .then(|| endpoint_with_flags(8, HEADER, 1, p::ENDPOINT_REQUIRE_LOCAL_REPLY))
        .transpose()?;
    let _tray_listener = tray_rendezvous
        .as_ref()
        .map(|endpoint| thread(tray_listener_entry, endpoint.0))
        .transpose()?;
    let _input = thread(input_entry, 0)?;
    let _listener = thread(listener_entry, rendezvous.0)?;
    let _shell_worker = shell
        .as_ref()
        .map(|role| shell_role::start(role.0))
        .transpose()?;
    // A file drop can relay one full native pathname in the event packet.
    let _events_worker = thread_with_stack(events_entry, 0, 16 * 1024)?;
    let _maintenance = thread_with_stack(maintenance_entry, 0, 32 * 1024)?;
    // Preference reads can wait behind durable writes on the data volume.
    // Keep the managed clients' heartbeat deadlines independent of that I/O.
    let _preferences = thread_with_stack(preferences_entry, startup as *const _ as u64, 32 * 1024)?;
    let _repeat_worker = thread(key_repeat_entry, 0)?;
    #[cfg(m17_test)]
    let mut budget_fixture = fixture::Budget::new()?;
    #[cfg(m17_test)]
    fixture::before_publish()?;
    let mut _tray_published = None;
    let mut published = if cfg!(m17_test) {
        Some(publish(session.0, rendezvous.0)?)
    } else {
        None
    };
    #[cfg(m17_test)]
    fixture::after_publish();
    for _ in 0..STARTUP_WORKERS {
        // SAFETY: main owns the live activation gate for these workers.
        if unsafe { p::semaphore_release(ready.0) } != 0 {
            stop(b"compositor: worker activation failed\n");
        }
    }
    if let Some(signal) = &readiness {
        send(signal.0, &header(PRIVATE_ATTACHMENT_READY, 0, 0), None)?;
    }
    if DEADLINE_TEST {
        log(b"compositor: maintenance delayed for deadline checks\n");
    }
    if published.is_some() {
        log(b"compositor: published\n");
    }

    let Err(error) = (move || -> Result<()> {
        let mut cadence = FrameClock::default();
        #[cfg(m17_test)]
        let mut next_sample = 0u64;
        loop {
            let pending_at_wait = SCENE.with(|s| s.dirty);
            REPAINT.wait()?;
            let (dirty, handing_off) = SCENE.with(|s| (s.dirty, s.handing_off));
            if !dirty
                || (!pending_at_wait
                    && cadence
                        .deadline()
                        .is_some_and(|deadline| p::monotonic_time() >= deadline))
            {
                cadence.idle();
            }
            if dirty
                && !handing_off
                && let Some(deadline) = cadence.deadline()
                && p::monotonic_time() < deadline
            {
                sleep_until(deadline)?;
            }
            if SCENE.with(|s| s.handing_off) {
                clipboard::suspend()?;
                let (requests, replies) = lock_channels.as_ref().ok_or(-13)?;
                frame.conceal()?;
                drop(frame);
                let mut request = SCENE.with(|s| {
                    s.saving = None;
                    if s.authorizing && !s.lock_after_prompt {
                        AUTHORIZE_SESSION_REQUEST
                    } else {
                        s.authorizing = false;
                        match s.lock_saver.take() {
                            None => LOCK_SESSION_REQUEST,
                            Some(false) => LOCK_CLOCK_REQUEST,
                            Some(true) => LOCK_FLURRY_REQUEST,
                        }
                    }
                });
                let mut owner_unlocked = false;
                frame = loop {
                    send(requests.0, &[request], None)?;
                    if request == AUTHORIZE_SESSION_REQUEST
                        && SCENE.with(|s| {
                            s.prompt_announced = true;
                            s.lock_after_prompt
                        })
                    {
                        lock_preempts_authorization()?;
                    }
                    #[cfg(m38c_lifecycle_test)]
                    if request == AUTHORIZE_SESSION_REQUEST && preempt_test {
                        sleep_until(p::monotonic_time().saturating_add(1_500_000_000))?;
                        lock_preempts_authorization()?;
                    }
                    #[cfg(m44b_panel_test)]
                    if request == AUTHORIZE_SESSION_REQUEST
                        && (m44b_lid_before || m44b_missing_baseline)
                    {
                        sleep_until(p::monotonic_time().saturating_add(500_000_000))?;
                        // SAFETY: test ioctl takes immediate 0/1 with no pointers.
                        unsafe {
                            let _ = p::ioctl(graphics.0, M44B_TEST_PANEL_LID, 0);
                            let _ = p::ioctl(graphics.0, M44B_TEST_PANEL_LID, 1);
                        }
                        if m44b_missing_baseline {
                            log(b"M44B: lid toggled with missing baseline\n");
                        } else {
                            log(b"M44B: lid toggled before prompt completion\n");
                        }
                    } else if request == LOCK_SESSION_REQUEST
                        && (m44b_lid_before
                            || m44b_lid_after
                            || m44b_lid_read_fail
                            || m44b_missing_baseline)
                    {
                        sleep_until(p::monotonic_time().saturating_add(500_000_000))?;
                        // SAFETY: test ioctl takes immediate 0/1 with no pointers.
                        unsafe {
                            let _ = p::ioctl(graphics.0, M44B_TEST_PANEL_LID, 0);
                            let _ = p::ioctl(graphics.0, M44B_TEST_PANEL_LID, 1);
                        }
                        M44B_SKIP_DESKTOP_POLL.store(false, Ordering::Release);
                        log(b"M44B: lid toggled during lock\n");
                    }
                    let mut reply = [0; 1];
                    if receive(replies.0, &mut reply, false)?.0 != 1 {
                        return Err(-74);
                    }
                    if request == AUTHORIZE_SESSION_REQUEST {
                        if reply[0] == SESSION_UNLOCKED_AFTER_PREEMPTION {
                            owner_unlocked = true;
                            reply[0] = SESSION_RESUMED;
                        }
                        SCENE.with(|s| {
                            s.prompt_announced = false;
                            if owner_unlocked {
                                s.authorizing = false;
                                s.lock_after_prompt = false;
                            }
                        });
                    } else {
                        owner_unlocked = true;
                    }
                    if reply[0] != SESSION_RESUMED {
                        return Err(-74);
                    }
                    if let Some(home) = home
                        && let Ok(options) =
                            gultall_settings::power_preferences::Preferences::load(home)
                    {
                        SCENE.with(|s| s.lock_on_lid_close = options.lock_on_close);
                    }
                    if !owner_unlocked {
                        let sample = lid_sample();
                        if SCENE.with(|s| s.lid_lock_before_resume(false, false, false, sample)) {
                            request = LOCK_SESSION_REQUEST;
                            continue;
                        }
                        #[cfg(m44b_panel_test)]
                        if request == AUTHORIZE_SESSION_REQUEST
                            && (m44b_lid_after || m44b_lid_read_fail)
                        {
                            // SAFETY: test ioctl takes immediate 0/1 with no pointers.
                            unsafe {
                                let _ = p::ioctl(graphics.0, M44B_TEST_PANEL_LID, 0);
                                let _ = p::ioctl(graphics.0, M44B_TEST_PANEL_LID, 1);
                            }
                            if m44b_lid_read_fail {
                                M44B_FAIL_NEXT_LID_READ.store(true, Ordering::Release);
                            }
                            log(b"M44B: lid toggled after prompt completion\n");
                        }
                    }
                    match acquire_and_paint_checked(
                        graphics.0,
                        owner_unlocked,
                        true,
                        &mut chrome,
                        &mut render,
                        &mut output_trace,
                    )? {
                        Acquired::Frame(next) => break next,
                        Acquired::LockRequired => {
                            request = LOCK_SESSION_REQUEST;
                            continue;
                        }
                    }
                };
                let late_lock = SCENE.with(|s| {
                    if s.authorizing && s.lock_after_prompt {
                        s.authorizing = false;
                        s.lock_after_prompt = false;
                        return true;
                    }
                    s.last_activity = p::monotonic_time();
                    s.handing_off = false;
                    s.authorizing = false;
                    s.prompt_announced = false;
                    s.lock_after_prompt = false;
                    s.lock_generation += 1;
                    false
                });
                if late_lock {
                    REPAINT.signal();
                    continue;
                }
                clipboard::resume();
                RESUME_INPUT.signal();
                cadence.idle();
                continue;
            }
            let now = p::monotonic_time();
            let info = graphics_info(graphics.0)?;
            let result = if info.connected == 0 || info.generation != frame.mode.generation {
                Err(-11)
            } else {
                frame.repaint(&mut chrome, &mut render, &mut output_trace)
            };
            if result == Err(-11) {
                SCENE.with(|s| s.image_admission = false);
                drop(frame);
                frame = acquire_and_paint(graphics.0, &mut chrome, &mut render, &mut output_trace)?;
                cadence.idle();
                log(b"compositor: display refreshed\n");
            } else if result? {
                cadence.advance(now);
            } else {
                cadence.idle();
            }
            if graphics_trace::COMPARISON && EXPORT_TRACE.swap(false, Ordering::AcqRel) {
                log(if output_trace.export() {
                    b"M36j output trace exported\n"
                } else {
                    b"M36j output trace export failed\n"
                });
            }
            if let Some(flurry) = SCENE.with(|s| s.saving) {
                // Maintenance already wakes the clock every quarter second.
                if flurry {
                    sleep(33_000_000)?;
                    REPAINT.signal();
                }
                continue;
            }
            shell_role::capture_displayed(&frame, &render.displayed);
            if published.is_none() && render.displayed.shell.is_some() {
                if let Some(tray) = &tray_rendezvous {
                    _tray_published = Some(publish_name(session.0, tray.0, tray_wire::NAME)?);
                }
                published = Some(publish(session.0, rendezvous.0)?);
                if let Some(signal) = &readiness {
                    send(signal.0, &header(PUBLIC_DESKTOP_READY, 0, 0), None)?;
                    #[cfg(m38c_lifecycle_test)]
                    {
                        send(signal.0, &header(PUBLIC_DESKTOP_READY, 0, 0), None)?;
                        log(b"M38C duplicate public readiness sent\n");
                    }
                }
                log(b"compositor: published\n");
            }
            #[cfg(m17_test)]
            if now >= next_sample {
                if let Some(probe) = &mut budget_fixture {
                    probe.sample()?;
                }
                next_sample = now.saturating_add(HEARTBEAT_PERIOD);
            }
        }
    })() else {
        unreachable!()
    };
    // Keep the shared handles owned while the kernel terminates all workers.
    log_error(b"compositor: service failed ", error);
    p::exit_status(1)
}

entry!(renderer_entry, renderer);
extern "C" fn renderer(startup: u64) -> ! {
    // SAFETY: the entry continuation keeps the read-only startup record alive
    // while joining this worker.
    let startup = unsafe { &*(startup as *const p::Startup) };
    #[cfg(any(test, m17_test))]
    let (chrome, natural_scroll) = (paint::ChromeFont::bitmap(), false);
    #[cfg(not(any(test, m17_test)))]
    let (chrome, natural_scroll) = {
        let settings = gultall_settings::Settings::load(b"compositor.jsonc", None)
            .ok()
            .filter(|settings| settings.unsigned("version") == Ok(Some(1)));
        let natural_scroll = settings
            .as_ref()
            .and_then(|settings| settings.boolean("natural_scroll").ok().flatten())
            .unwrap_or(false);
        let override_face = settings
            .as_ref()
            .and_then(|settings| settings.string("font").ok().flatten())
            .filter(|path| path.starts_with(b"/") && !path.contains(&0))
            .and_then(|path| ui_font::checked(path, paint::FONT_WORK, paint::FONT_CACHE).ok());
        let face = override_face.map(Ok).unwrap_or_else(|| {
            // SAFETY: the renderer holds the validated native startup record.
            unsafe { ui_font::from_startup(startup, paint::FONT_WORK, paint::FONT_CACHE) }
        });
        let chrome = face
            .and_then(paint::ChromeFont::from_font)
            .unwrap_or_else(|error| {
                log_error(b"compositor: chrome font fallback ", i64::from(error));
                paint::ChromeFont::bitmap()
            });
        if natural_scroll {
            log(b"compositor: natural trackpad scrolling enabled\n");
        }
        (chrome, natural_scroll)
    };
    if let Err(error) = run(startup, chrome, natural_scroll) {
        log_error(b"compositor: service failed ", error);
        p::exit_status(1);
    }
    p::exit_status(0)
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    // Snapshots require a funded renderer stack in both desktop profiles.
    match thread_with_stack(renderer_entry, startup as *const _ as u64, RENDERER_STACK) {
        Ok(worker) => i32::from(join(&worker).is_err()),
        Err(error) => {
            log_error(b"compositor: renderer worker unavailable ", error);
            1
        }
    }
}

#[cfg(test)]
mod event_tests {
    use super::*;

    #[test]
    fn bulk_commands_require_opt_in_and_validate_the_envelope() {
        let mut pending = None;
        // An invalid envelope must be rejected before reading scene state.
        let mut patch = [0; HEADER + 4];
        patch[..HEADER].copy_from_slice(&header(PATCH_COMMIT, 0, (1 << 32) | 1));
        assert_eq!(
            update(usize::MAX, &patch, &mut pending, false),
            (PATCH_COMMIT, Err(-22))
        );
        patch[..HEADER].copy_from_slice(&header(PATCH_COMMIT, 0, u64::MAX));
        assert_eq!(
            update(usize::MAX, &patch, &mut pending, true),
            (PATCH_COMMIT, Err(-22))
        );

        let mut oversized = [0; PACKET + 1];
        oversized[..HEADER].copy_from_slice(&header(WINDOW_OPEN, 0, 0));
        assert_eq!(
            update(usize::MAX, &oversized, &mut pending, true),
            (WINDOW_OPEN, Err(-22))
        );
        assert!(pending.is_none());
    }

    #[test]
    fn a_single_activation_drains_a_mailbox_and_bounds_stalled_peers() {
        let mut retries = [EventRetry::new(); 2];
        let mut remaining = 24usize;
        let mut stalled = Vec::new();
        let mut drained_at = None;
        let mut turn = 0;
        loop {
            assert!(turn <= 63);
            let mut pending = false;
            for (peer, retry) in retries.iter_mut().enumerate() {
                pending |= retry.step(turn * EVENT_RETRY, || match peer {
                    0 => {
                        if remaining != 0 {
                            remaining = remaining.saturating_sub(REPLY_SLOTS);
                            if remaining == 0 {
                                drained_at = Some(turn);
                            }
                        }
                        if remaining == 0 {
                            Delivery::Drained
                        } else {
                            Delivery::Runnable
                        }
                    }
                    1 => {
                        stalled.push(turn);
                        Delivery::Blocked
                    }
                    _ => unreachable!(),
                });
            }
            if !pending {
                break;
            }
            turn += 1;
        }
        assert_eq!(drained_at, Some(5));
        assert_eq!(stalled, [0, 1, 3, 7, 15, 31, 63]);
    }
}

#[cfg(test)]
#[test]
fn scene_growth_funds_renderer_and_reuses_retired_slots() {
    let mut scene = Scene::new();
    for index in 0..33 {
        assert_eq!(scene.reserve_slot(), Ok(index));
    }

    assert_eq!(scene.reserve_capacity(usize::MAX), Err(-12));
    let mut render = scene.prepared_render.take().unwrap();
    render.snapshot(&mut scene);
    assert_eq!(render.images.len(), 33);
    render.images.clear();

    assert!(!scene.release_slot(3));
    assert_eq!(scene.reserve_slot(), Ok(3));
    for index in 0..32 {
        assert!(!scene.release_slot(index));
    }
    assert!(scene.release_slot(32));
    assert!(scene.slots.is_empty());
    assert_eq!(scene.reserve_slot(), Ok(0));
    let mut render = scene.prepared_render.take().unwrap();
    render.snapshot(&mut scene);
    assert_eq!(render.images.len(), 1);
}

#[cfg(test)]
#[test]
fn unlocked_saver_cancels_grabs_repeat_and_held_input_across_sources() {
    let mut scene = Scene::new();
    scene.resize(800, 600);
    scene.reserve_slot().unwrap();
    scene
        .windows
        .create(0, Title::new(b"Draft").unwrap(), 512, 284);
    scene.can_lock = true;
    scene.saver.minutes = 1;
    let entry = |source, flags| p::SeatEntry {
        source,
        flags,
        sequence: 0,
        modifiers: 0,
        reserved: 0,
        keys: [0; 96],
    };
    let mut entries = [
        entry(1, p::SEAT_SOURCE_KEYBOARD),
        entry(2, p::SEAT_SOURCE_POINTER),
    ];
    let press = |code| p::InputEvent {
        kind: 1,
        code,
        value: 1,
        time_ns: 0,
        source: 0,
        sequence: 0,
        flags: 0,
        modifiers: 0,
    };
    deliver_report(&mut scene, &mut entries, 1, &[press(p::BTN_LEFT)]);
    assert!(scene.windows.pointer_captured());
    assert!(deliver_report(&mut scene, &mut entries, 0, &[press(42), press(30)]).1);
    assert!(held(&entries[0], 42));
    scene.check_idle(1);
    scene.check_idle(60_000_000_001);
    assert_eq!(scene.saving, Some(false));
    assert_eq!(scene.windows.repeat_at(u64::MAX), (None, false));
    assert!(!scene.windows.pointer_captured());
    assert!(scene.activity(60_000_000_002, &mut entries));
    assert!(!held(&entries[0], 42));
    assert!(!held(&entries[0], 30));
    assert!(!held(&entries[1], p::BTN_LEFT));
    assert_eq!(
        scene.windows.event_for(0).unwrap().1.0,
        desktop::WINDOW_RESET
    );
    assert!(deliver_report(&mut scene, &mut entries, 0, &[press(30)]).1);
}

#[cfg(test)]
#[test]
fn idle_activity_resets_deadline_and_cannot_reverse_a_lock() {
    let mut scene = Scene::new();
    scene.can_lock = true;
    scene.saver.minutes = 1;
    let minute = 60_000_000_000;
    scene.check_idle(1);
    assert!(!scene.activity(minute, &mut []));
    scene.check_idle(2 * minute - 1);
    assert_eq!(scene.saving, None);
    scene.check_idle(2 * minute);
    assert_eq!(scene.saving, Some(false));
    assert!(scene.activity(2 * minute + 1, &mut []));
    assert!(!scene.handing_off);
    scene.saver.lock = true;
    scene.saver.flurry = true;
    scene.check_idle(3 * minute + 1);
    assert_eq!(scene.lock_saver, Some(true));
    assert!(!scene.activity(4 * minute, &mut []));
    assert!(scene.handing_off);
}

#[cfg(test)]
#[test]
fn lid_close_during_unarmed_prompt_requires_lock_before_resume() {
    let mut scene = Scene::new();
    scene.lock_on_lid_close = true;
    // Initial startup records sequence 0.
    assert!(!scene.lid_lock_before_resume(true, false, true, LidSample::Supported(0)));
    assert_eq!(scene.lid_close_sequence, Some(0));

    // Authorization prompt starts; maintenance poll is delayed and does not run.
    scene.handing_off = true;
    scene.authorizing = true;
    // Lid closed and reopened while prompt owned the display: sequence advanced to 1.
    assert!(scene.lid_lock_before_resume(false, false, true, LidSample::Supported(1)));
    assert!(!scene.authorizing);
    assert!(!scene.lock_after_prompt);
    assert_eq!(scene.lid_close_sequence, Some(1));

    // Owner unlocks after the lid lock (even if another lid close occurred on the lock screen).
    assert!(!scene.lid_lock_before_resume(true, false, true, LidSample::Supported(2)));
    assert_eq!(scene.lid_close_sequence, Some(2));
    scene.handing_off = false;
    scene.lock_generation += 1;
    // Subsequent poll at the same sequence must not re-lock.
    assert_eq!(
        scene.observe_lid_sample(scene.lock_generation, false, 2),
        (false, false)
    );
    assert!(!scene.handing_off);

    // Another prompt where poll already noticed the close before completion.
    scene.handing_off = true;
    scene.authorizing = true;
    scene.prompt_announced = true;
    assert_eq!(
        scene.observe_lid_sample(scene.lock_generation, false, 3),
        (true, true)
    );
    assert!(scene.lock_after_prompt);
    // Even though sequence now matches 3, lock_after_prompt still forces lock before resume.
    assert!(scene.lid_lock_before_resume(false, false, true, LidSample::Supported(3)));

    // Disabled lid locking allows prompt resume without locking.
    scene.lock_on_lid_close = false;
    scene.handing_off = true;
    scene.authorizing = true;
    assert!(!scene.lid_lock_before_resume(false, false, false, LidSample::Supported(4)));
    assert_eq!(scene.lid_close_sequence, Some(4));
}

#[cfg(test)]
#[test]
fn failed_final_lid_report_on_supported_panel_keeps_session_locked() {
    let mut scene = Scene::new();
    scene.lock_on_lid_close = true;
    assert!(!scene.lid_lock_before_resume(true, false, true, LidSample::Supported(0)));

    // Pre-arm check sees unchanged sequence 0, then post-arm report read fails.
    scene.handing_off = true;
    scene.authorizing = true;
    assert!(!scene.lid_lock_before_resume(false, false, false, LidSample::Supported(0)));
    assert!(scene.lid_lock_before_resume(false, false, true, LidSample::Unavailable));
    assert!(!scene.authorizing);
    assert!(!scene.lock_after_prompt);

    // If owner unlock could not read a trustworthy baseline, a subsequent prompt
    // resume on a supported panel must fail closed across the actual pair of
    // preliminary and post-arm checks rather than consuming the evidence.
    assert!(!scene.lid_lock_before_resume(true, false, true, LidSample::Unavailable));
    assert_eq!(scene.lid_close_sequence, None);
    scene.handing_off = true;
    scene.authorizing = true;
    // A poll during the unarmed prompt must not invent a baseline.
    assert_eq!(
        scene.observe_lid_sample(scene.lock_generation, false, 5),
        (false, false)
    );
    assert_eq!(scene.lid_close_sequence, None);
    // Preliminary check with a supported reading requires authentication
    // immediately and keeps the baseline unknown.
    assert!(scene.lid_lock_before_resume(false, false, false, LidSample::Supported(5)));
    assert_eq!(scene.lid_close_sequence, None);
    assert!(!scene.authorizing);
    assert!(!scene.lock_after_prompt);

    // If the preliminary check itself fails to read /sys/power, it preserves the
    // unknown baseline so the post-arm check still fails closed on both
    // supported and unavailable readings.
    scene.handing_off = true;
    scene.authorizing = true;
    assert!(!scene.lid_lock_before_resume(false, false, false, LidSample::Unavailable));
    assert_eq!(scene.lid_close_sequence, None);
    assert!(scene.lid_lock_before_resume(false, false, true, LidSample::Supported(5)));
    assert_eq!(scene.lid_close_sequence, None);
    scene.handing_off = true;
    scene.authorizing = true;
    assert!(!scene.lid_lock_before_resume(false, false, false, LidSample::Unavailable));
    assert!(scene.lid_lock_before_resume(false, false, true, LidSample::Unavailable));
    assert_eq!(scene.lid_close_sequence, None);

    // Unsupported panels (no built-in panel backend) still resume cleanly.
    let mut unsupported = Scene::new();
    unsupported.lock_on_lid_close = true;
    unsupported.handing_off = true;
    unsupported.authorizing = true;
    assert!(!unsupported.lid_lock_before_resume(false, false, false, LidSample::Unsupported));
    assert!(!unsupported.lid_lock_before_resume(false, false, false, LidSample::Unavailable));

    // Disabled locking resumes cleanly even with a missing baseline or failed read.
    scene.lock_on_lid_close = false;
    scene.handing_off = true;
    scene.authorizing = true;
    assert!(!scene.lid_lock_before_resume(false, false, false, LidSample::Supported(5)));
    assert!(!scene.lid_lock_before_resume(false, false, false, LidSample::Supported(5)));
    assert!(!scene.lid_lock_before_resume(false, false, false, LidSample::Unavailable));
}

#[cfg(test)]
#[test]
fn delayed_poll_across_owner_unlock_cannot_relock_but_new_closure_locks() {
    let mut scene = Scene::new();
    scene.lock_on_lid_close = true;
    assert!(!scene.lid_lock_before_resume(true, false, true, LidSample::Supported(1)));
    assert_eq!(scene.lock_generation, 0);

    // Session is locked; maintenance starts a poll and observes sequence 1 at gen 0.
    scene.handing_off = true;
    scene.authorizing = false;
    let stale_generation = scene.lock_generation;

    // Before that poll commits, the lid cycles (sequence 2) and the owner unlocks.
    assert!(!scene.lid_lock_before_resume(true, false, true, LidSample::Supported(2)));
    assert_eq!(scene.lid_close_sequence, Some(2));

    // Even if the delayed poll arrives during repaint before lock_generation bumps,
    // it must be ignored and must not corrupt the baseline.
    assert_eq!(
        scene.observe_lid_sample(stale_generation, true, 1),
        (false, false)
    );
    assert_eq!(scene.lid_close_sequence, Some(2));

    // Handoff finishes and advances lock_generation.
    scene.handing_off = false;
    scene.lock_generation += 1;

    // Delayed poll from gen 0 with older sequence (and even an obsolete pending latch)
    // must be rejected and leave the unlocked session intact.
    assert_eq!(
        scene.observe_lid_sample(stale_generation, false, 1),
        (false, false)
    );
    assert_eq!(
        scene.observe_lid_sample(stale_generation, true, 1),
        (false, false)
    );
    assert!(!scene.handing_off);
    assert_eq!(scene.lid_close_sequence, Some(2));

    // Older sequence within the same generation cannot regress the baseline or lock.
    assert_eq!(
        scene.observe_lid_sample(scene.lock_generation, false, 1),
        (false, false)
    );
    assert!(!scene.handing_off);
    assert_eq!(scene.lid_close_sequence, Some(2));

    // A genuinely new lid closure after unlock still locks the session.
    assert_eq!(
        scene.observe_lid_sample(scene.lock_generation, false, 3),
        (true, false)
    );
    assert!(scene.handing_off);
    assert_eq!(scene.lid_close_sequence, Some(3));
}
