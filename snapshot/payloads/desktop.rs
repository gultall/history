//! Native desktop IPC v1 shared by init, the compositor, and its clients.
//! No pointer or local handle is sent as data.
#![allow(dead_code)]

#[path = "lib/ui/menu_icon.rs"]
pub mod menu_icon;
#[path = "task_actions.rs"]
pub mod task_actions;

use core::{mem::size_of, ptr::NonNull};
use gultall_syscall as p;

pub const NAME: &[u8] = b"gultall.compositor";
pub const TICK: u64 = 10_000_000;
pub const START_DEADLINE: u64 = 5_000_000_000;
pub const REPLY_DEADLINE: u64 = 2_000_000_000;
pub const IDLE_DEADLINE: u64 = 5_000_000_000;
pub const WORKER_STACK: u64 = 8192;
pub const HEADER: usize = 32;
pub const PACKET: usize = 1024;
pub const BULK_PACKET: usize = 64 * 1024;
pub const UPDATE_SLOTS: u64 = 4;
pub const CONNECT: u64 = 1;
pub const BEGIN: u64 = 2;
pub const DATA: u64 = 3;
pub const COMMIT: u64 = 4;
pub const ABORT: u64 = 5;
pub const REPLY: u64 = 6;
pub const HEARTBEAT: u64 = 7;
pub const START: u64 = 8;
pub const PRIVATE_ATTACHMENT_READY: u64 = 9;
pub const PUBLIC_DESKTOP_READY: u64 = 10;
// Private compositor/init lock channel. A delayed authorization preemption
// must never be mistaken for an ordinary lock after the prompt completes.
pub const LOCK_SESSION_REQUEST: u8 = 1;
/// Same trusted handoff as Lock, with an initial greeter animation.
pub const LOCK_CLOCK_REQUEST: u8 = 4;
pub const LOCK_FLURRY_REQUEST: u8 = 5;
pub const AUTHORIZE_SESSION_REQUEST: u8 = 2;
pub const PREEMPT_AUTHORIZATION_REQUEST: u8 = 3;
pub const SESSION_RESUMED: u8 = 1;
pub const SESSION_UNLOCKED_AFTER_PREEMPTION: u8 = 2;
pub const MANAGED_CONNECTION: u64 = 1;
pub const WINDOW_LOCK_STATE: u64 = 21;
pub const OWNED_CONNECT: u64 = 22;
/// Owned dialogs may omit title-bar controls and use a fixed frame.
pub const OWNED_PLAIN_CHROME: u64 = 4;
/// Owned dialog with a movable title bar and only a Close control.
pub const OWNED_CLOSE_CHROME: u64 = 32;
pub const PATCH_COMMIT: u64 = 23;
pub const DATA_ACK: u64 = 24;
pub const WINDOW_CONFIGURE_SERIAL: u64 = 25;
pub const BEGIN_SERIAL: u64 = 26;
pub const BEGIN_PATCH_SERIAL: u64 = 27;
pub const PATCH_COMMIT_SERIAL: u64 = 28;
pub const SURFACE_ACQUIRE: u64 = 29;
pub const SURFACE_COMMIT: u64 = 30;
pub const SURFACE_CANCEL: u64 = 31;
pub const SURFACE_RELEASE: u64 = 32;
/// An opted-in left-button grab ended on the exposed desktop. A carries screen
/// coordinates and B carries the desktop work-area extent.
pub const WINDOW_DESKTOP_DROP: u64 = 33;
// File drag messages travel on the private managed connection. The compositor
// owns the gesture, routes to the topmost eligible content, and relays at most
// one destination proposal per physical release. It never receives a source path.
pub const WINDOW_FILE_PRESS: u64 = 37;
pub const WINDOW_FILE_HOVER: u64 = 38;
pub const WINDOW_FILE_HOVER_COPY: u64 = 39;
pub const WINDOW_FILE_HOVER_MOVE: u64 = 40;
pub const WINDOW_FILE_LEAVE: u64 = 41;
pub const WINDOW_FILE_RELEASE: u64 = 42;
pub const WINDOW_FILE_END: u64 = 43;
pub const WINDOW_FILE_DESTINATION: u64 = 44;
pub const FILE_DRAG_BEGIN: u64 = 45;
pub const FILE_DRAG_DESTINATION: u64 = 46;
pub const FILE_DRAG_CANCEL: u64 = 47;
pub const FILE_DRAG_PATH: usize = 4096; // Match the shared graphical folder-picker budget.
pub const FILE_DRAG_PACKET: usize = HEADER + 16 + FILE_DRAG_PATH;
pub const FILE_DRAG_TIMEOUT: u64 = 2_000_000_000;
pub const STALE_CONFIGURE: i64 = -116;
/// Preserve one readable image while the producer prepares its replacement.
pub const SURFACE_SPARES: usize = 2;
/// CONNECT option for WINDOW_LOCK_STATE and lock masks in WINDOW_RESET.
pub const CONNECTION_LOCK_STATE: u64 = 1;
/// Managed CONNECT option for larger packets and acknowledged upload bursts.
pub const CONNECTION_BULK: u64 = 2;
/// Managed CONNECT option for configure-bound surface publication.
pub const CONNECTION_SERIAL: u64 = 8;
pub const CONNECTION_SURFACE: u64 = 16;
pub const CONNECTION_DESKTOP_DROP: u64 = 64;
/// Create a configure-bound top-level window entirely inside the work area.
pub const CONNECTION_FIT_INITIAL_WINDOW: u64 = 128;
/// Managed top-level clients can opt in to Tab key repeats for document input.
pub const CONNECTION_REPEAT_TAB: u64 = 256;
pub const CONNECTION_FILE_DRAG: u64 = 512;
/// Include the signed-in compositor's double-click interval in WINDOW_BUTTON.
pub const CONNECTION_CLICK_TIMING: u64 = 1024;
/// Opt in to per-button cancellation (`WINDOW_BUTTON_CANCEL`) when a departing
/// input source drops a held button while another button survives.
pub const CONNECTION_BUTTON_CANCEL: u64 = 2048;
pub const DEFAULT_DOUBLE_CLICK_NS: u64 = 500_000_000;

/// Paint and its compositor share this build policy. The trace and comparison
/// profiles retain their historical copied baseline unless given a path.
pub const PAINT_SURFACE_PATH: &str = match option_env!("GULTALL_M36J_SURFACE") {
    Some(path) => path,
    None if option_env!("GULTALL_M36I_TRACE").is_some()
        || option_env!("GULTALL_M36J_COMPARE").is_some() =>
    {
        "copied"
    }
    None => "direct",
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Configure {
    pub serial: u64,
    pub width: u32,
    pub height: u32,
}

impl Configure {
    pub fn extent(width: u32, height: u32) -> u64 {
        u64::from(width) | (u64::from(height) << 32)
    }

    pub fn new(serial: u64, extent: u64) -> Option<Self> {
        let width = extent as u32;
        let height = (extent >> 32) as u32;
        (serial != 0 && width != 0 && height != 0).then_some(Self {
            serial,
            width,
            height,
        })
    }

    pub fn event(self) -> [u8; HEADER] {
        header(
            WINDOW_CONFIGURE_SERIAL,
            self.serial,
            Self::extent(self.width, self.height),
        )
    }
}
pub const WINDOW_OPEN: u64 = 9;
pub const WINDOW_RESET: u64 = 10;
pub const WINDOW_CONFIGURE: u64 = 11;
pub const WINDOW_CLOSE: u64 = 12;
pub const WINDOW_KEY: u64 = 13;
/// Motion carries signed local coordinates in a and the monotonic input
/// report timestamp in b. Zero denotes an unstamped or synthetic motion.
pub const WINDOW_MOTION: u64 = 14;
/// For opted-in clients, B holds the button code in bits 0–31, the down
/// flag in bit 32, and the double-click interval in milliseconds above it.
pub const WINDOW_BUTTON: u64 = 15;
/// Local client notification synthesized from a negotiated button event.
/// A is the compositor's effective double-click interval in nanoseconds.
pub const WINDOW_CLICK_INTERVAL: u64 = 48;
/// Foreground managed window request. A is 1–10000 hundredths of a percent.
pub const PANEL_PREVIEW: u64 = 49;
/// One or more held pointer buttons vanished due to input-device removal while
/// another button remained held. A carries the dropped logical button mask
/// (bit 0 = BTN_LEFT, bit 1 = BTN_RIGHT, bit 2 = BTN_MIDDLE) and B is 0.
pub const WINDOW_BUTTON_CANCEL: u64 = 50;
/// Request a content height for the caller's serial-configured window.
pub const WINDOW_PREFER_HEIGHT: u64 = 51;
/// Client request with strictly increasing revision in a, b = 0, encoded actions in body.
pub const WINDOW_SET_ACTIONS: u64 = 52;
/// Asynchronous event with selected ID in a and publication revision in b.
pub const WINDOW_INVOKE_ACTION: u64 = 53;
pub const WINDOW_WHEEL: u64 = 16;
pub const BEGIN_PATCH: u64 = 17;
pub const WINDOW_SET_TITLE: u64 = 18;
pub const WINDOW_MENU_STATE: u64 = 19;
pub const WINDOW_MENU_DISMISS: u64 = 20;
pub const WINDOW_TITLE_MAX: usize = 36;
pub const DEMO_WIDTH: usize = 248;
pub const DEMO_HEIGHT: usize = 148;
pub const DISPLAY_RIGHTS: u64 = 42;
pub const DESKTOP_SEAT_RIGHTS: u64 =
    p::SEAT_CONSUME | if cfg!(m17_test) { 0 } else { p::SEAT_OUTPUT };
pub const GREETER_SEAT_RIGHTS: u64 = p::SEAT_CONSUME | p::SEAT_OUTPUT;

/// Rectangle within the last committed surface. DATA is dense row-major
/// pixels inside this rectangle, with offsets relative to the rectangle.
#[derive(Clone, Copy)]
pub struct PixelRect {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

impl PixelRect {
    pub fn decode(position: u64, size: u64) -> Self {
        Self {
            x: position as u32 as usize,
            y: (position >> 32) as usize,
            width: size as u32 as usize,
            height: (size >> 32) as usize,
        }
    }

    pub fn fits(self, width: usize, height: usize) -> bool {
        self.width != 0
            && self.height != 0
            && self.x <= width
            && self.y <= height
            && self.width <= width - self.x
            && self.height <= height - self.y
    }

    pub fn union(self, other: Self) -> Self {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Self {
            x,
            y,
            width: (self.x + self.width).max(other.x + other.width) - x,
            height: (self.y + self.height).max(other.y + other.height) - y,
        }
    }
}

pub type Result<T> = core::result::Result<T, i64>;

pub fn status(rc: i64) -> Result<u64> {
    if rc < 0 { Err(rc) } else { Ok(rc as u64) }
}

pub fn log(message: &[u8]) {
    for chunk in message.chunks(256) {
        // SAFETY: resident readable bytes remain live through the synchronous call.
        unsafe { p::console_write(chunk.as_ptr() as u64, chunk.len() as u64) };
    }
}

pub(crate) const PROFILE: bool = option_env!("GULTALL_M42B_PROFILE").is_some();

#[allow(dead_code)]
pub(crate) fn profile_time() -> u64 {
    if PROFILE { p::monotonic_time() } else { 0 }
}

#[allow(dead_code)]
pub(crate) fn profile(label: &str, start: u64) {
    if PROFILE {
        use core::fmt::{self, Write};
        struct Line([u8; 128], usize);
        impl Write for Line {
            fn write_str(&mut self, text: &str) -> fmt::Result {
                let end = self.1 + text.len();
                self.0
                    .get_mut(self.1..end)
                    .ok_or(fmt::Error)?
                    .copy_from_slice(text.as_bytes());
                self.1 = end;
                Ok(())
            }
        }
        let end = profile_time();
        let mut line = Line([0; 128], 0);
        if writeln!(line, "M42B USER {label} {start} {end}").is_ok() {
            let _ = p::performance_trace(&line.0[..line.1]);
        }
    }
}

pub fn printable(code: u64, shift: bool, caps: bool) -> Option<u8> {
    let letter = match code {
        16..=25 => b"qwertyuiop"[(code - 16) as usize],
        30..=38 => b"asdfghjkl"[(code - 30) as usize],
        44..=50 => b"zxcvbnm"[(code - 44) as usize],
        _ => 0,
    };
    if letter != 0 {
        return Some(if shift != caps {
            letter.to_ascii_uppercase()
        } else {
            letter
        });
    }
    let pair = match code {
        2..=13 => [
            b"1234567890-="[(code - 2) as usize],
            b"!@#$%^&*()_+"[(code - 2) as usize],
        ],
        26 => *b"[{",
        27 => *b"]}",
        39 => *b";:",
        40 => *b"'\"",
        41 => *b"\x60~",
        43 => *b"\\|",
        51 => *b",<",
        52 => *b".>",
        53 => *b"/?",
        57 => *b"  ",
        55 => *b"**",
        74 => *b"--",
        78 => *b"++",
        98 => *b"//",
        _ => return None,
    };
    Some(pair[usize::from(shift)])
}

pub fn printable_with_locks(code: u64, shift: bool, locks: u64) -> Option<u8> {
    if locks & p::LED_NUM != 0 && (71..=83).contains(&code) {
        return Some(b"789-456+1230."[(code - 71) as usize]);
    }
    printable(code, shift, locks & p::LED_CAPS != 0)
}

pub fn panic_log(program: &str, info: &core::panic::PanicInfo<'_>) -> ! {
    use core::fmt::Write;
    struct Console;
    impl Write for Console {
        fn write_str(&mut self, text: &str) -> core::fmt::Result {
            log(text.as_bytes());
            Ok(())
        }
    }
    let _ = writeln!(Console, "{program}: {info}");
    p::exit_status(1)
}

/// Smallest patch containing the changed pixels of two equal-size frames.
pub fn frame_damage(previous: &[u32], next: &[u32], width: usize) -> Option<PixelRect> {
    assert!(width != 0 && previous.len() == next.len() && next.len().is_multiple_of(width));
    let (mut left, mut top, mut right, mut bottom) = (width, next.len() / width, 0, 0);
    for (y, (before, after)) in previous
        .chunks_exact(width)
        .zip(next.chunks_exact(width))
        .enumerate()
    {
        if before == after {
            continue;
        }
        let mut pairs = before.iter().zip(after);
        left = left.min(pairs.clone().position(|(a, b)| a != b).unwrap());
        right = right.max(pairs.rposition(|(a, b)| a != b).unwrap() + 1);
        top = top.min(y);
        bottom = y + 1;
    }
    if top < bottom {
        Some(PixelRect {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        })
    } else {
        None
    }
}

/// A software drawing cadence. Record the start of useful work, advancing
/// from the previous slot and skipping expired slots. A caller that can
/// establish idle resets the cadence so its next update starts immediately.
#[allow(dead_code)] // Only timed drawing loops use this cadence.
#[derive(Default)]
pub(crate) struct FrameClock {
    next: Option<u64>,
}

#[allow(dead_code)]
impl FrameClock {
    pub(crate) const PERIOD: u64 = 16_666_667;

    pub(crate) fn deadline(&self) -> Option<u64> {
        self.next
    }

    pub(crate) fn advance(&mut self, now: u64) {
        let target = self.next.unwrap_or(now).min(now);
        let slot = now - (now - target) % Self::PERIOD;
        self.next = Some(slot.saturating_add(Self::PERIOD));
    }

    pub(crate) fn idle(&mut self) {
        self.next = None;
    }
}

#[cfg(test)]
#[test]
fn frame_clock_skips_missed_slots_without_moving_the_phase() {
    let mut clock = FrameClock::default();
    assert_eq!(clock.deadline(), None);
    clock.advance(100);
    let period = FrameClock::PERIOD;
    assert_eq!(clock.deadline(), Some(100 + period));
    clock.advance(103 + 3 * period);
    assert_eq!(clock.deadline(), Some(100 + 4 * period));
    clock.idle();
    assert_eq!(clock.deadline(), None);
    clock.advance(200);
    assert_eq!(clock.deadline(), Some(200 + period));
}

pub fn sleep_until(deadline: u64) -> Result<()> {
    let mut output = p::WaitResult::default();
    let d = p::WaitDesc {
        size: 64,
        version: 1,
        flags: 1,
        handles: 0,
        count: 0,
        deadline_ns: deadline,
        result: &mut output as *mut _ as u64,
        reserved: 0,
    };
    // SAFETY: private, resident descriptor and disjoint writable output.
    let rc = unsafe { p::process_wait(&d as *const _ as u64) };
    if rc == -110 {
        Ok(())
    } else {
        Err(if rc < 0 { rc } else { -5 })
    }
}

pub fn sleep(duration: u64) -> Result<()> {
    sleep_until(p::monotonic_time().saturating_add(duration))
}

pub struct Handle(pub u64);

impl Handle {
    pub fn new(rc: i64) -> Result<Self> {
        status(rc).and_then(|id| if id == 0 { Err(-5) } else { Ok(Self(id)) })
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: this owner closes its local handle once.
        unsafe { p::handle_close(self.0) };
    }
}

pub fn grant(startup: &p::Startup, index: usize, kind: u64, rights: u64) -> Result<Handle> {
    if index as u64 >= startup.grant_count {
        return Err(-13);
    }
    // SAFETY: native entry validates and passes the unchanged startup record.
    let g = unsafe { &*(startup.grants as *const p::StartupGrant).add(index) };
    if g.kind != kind || g.rights != rights || g.handle == 0 {
        return Err(-13);
    }
    Ok(Handle(g.handle))
}

/// Applications launched without an explicit grant use their kernel-owned
/// login membership to acquire lookup rights to the same session directory.
pub fn application_directory(startup: &p::Startup) -> Result<Handle> {
    if startup.grant_count != 0 {
        return grant(startup, 0, p::DIRECTORY, p::LOOKUP);
    }
    login_directory()
}

pub fn login_directory() -> Result<Handle> {
    let desc = p::LoginDesc {
        size: core::mem::size_of::<p::LoginDesc>() as u64,
        version: 1,
        operation: p::LOGIN_LOOKUP_DIRECTORY,
        ..p::LoginDesc::default()
    };
    // SAFETY: the descriptor is resident through return and has no pointers.
    Handle::new(unsafe { p::login_control(&desc) })
}

/// Read a literal argument from a validated native startup record.
///
/// # Safety
/// The kernel-provided argument array and strings must remain live and immutable.
pub unsafe fn argument(startup: &p::Startup, index: u64) -> Option<&[u8]> {
    if index >= startup.argc {
        return None;
    }
    // SAFETY: the caller owns the validated startup lifetime, and index is bounded.
    unsafe {
        let pointer = *(startup.argv as *const *const core::ffi::c_char).add(index as usize);
        Some(core::ffi::CStr::from_ptr(pointer).to_bytes())
    }
}

/// Launch a graphical application with literal counted arguments and explicit
/// grants. The kernel copies inputs synchronously and the process owns its window.
pub fn spawn_application(
    path: &[u8],
    arguments: &[p::Arg],
    grants: &[p::Attachment],
    environment: &p::Environment,
) -> Result<()> {
    spawn_application_waitable(path, arguments, grants, environment).map(drop)
}

/// Launch with the usual application startup layout and return its completion.
#[allow(dead_code)] // Only callers that track startup retain the completion.
pub fn spawn_application_waitable(
    path: &[u8],
    arguments: &[p::Arg],
    grants: &[p::Attachment],
    environment: &p::Environment,
) -> Result<Handle> {
    environment.with_spawn_args(|environment| {
        let desc = p::SpawnEnvironmentDesc {
            size: size_of::<p::SpawnEnvironmentDesc>() as u64,
            version: 2,
            flags: 0,
            path: path.as_ptr() as u64,
            path_bytes: path.len() as u64,
            arguments: arguments.as_ptr() as u64,
            argument_count: arguments.len() as u64,
            grants: grants.as_ptr() as u64,
            grant_count: grants.len() as u64,
            environment: environment.as_ptr() as u64,
            environment_count: environment.len() as u64,
        };
        // SAFETY: these slices and the descriptor remain live through return.
        Handle::new(unsafe { p::process_spawn(&desc as *const _ as u64) })
    })
}

/// Return whether a Unicode scalar is safe for managed window titles and chrome labels.
/// Rejects C0/C1 controls, Unicode line/paragraph separators, and bidi controls.
#[allow(dead_code)]
pub fn is_title_char(ch: char) -> bool {
    !ch.is_control()
        && !matches!(
            ch,
            '\u{061C}'
                | '\u{200E}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2066}'..='\u{2069}'
        )
}

/// Display arbitrary native path bytes without letting controls reach the UI.
pub fn path_chars(bytes: &[u8], escape_backslash: bool) -> impl Iterator<Item = char> + '_ {
    fn escape(byte: u8) -> [char; 4] {
        let digit = |n| char::from(b"0123456789ABCDEF"[usize::from(n)]);
        ['\\', 'x', digit(byte >> 4), digit(byte & 15)]
    }
    bytes.utf8_chunks().flat_map(move |chunk| {
        let valid = chunk.valid().chars().flat_map(move |ch| {
            let mut encoding = [0; 4];
            let bytes = ch.encode_utf8(&mut encoding).as_bytes();
            let mut output = ['\0'; 16];
            let len = if ch.is_control() || (escape_backslash && ch == '\\') {
                for (&byte, range) in bytes.iter().zip(output.as_chunks_mut::<4>().0) {
                    range.copy_from_slice(&escape(byte));
                }
                bytes.len() * 4
            } else {
                output[0] = ch;
                1
            };
            output.into_iter().take(len)
        });
        valid.chain(chunk.invalid().iter().copied().flat_map(escape))
    })
}

/// Sanitize arbitrary native bytes into printable UTF-8 scalars accepted by managed titles.
#[allow(dead_code)]
pub fn title_chars(bytes: &[u8]) -> impl Iterator<Item = char> + '_ {
    fn escape(byte: u8) -> [char; 4] {
        let digit = |n| char::from(b"0123456789ABCDEF"[usize::from(n)]);
        ['\\', 'x', digit(byte >> 4), digit(byte & 15)]
    }
    bytes.utf8_chunks().flat_map(move |chunk| {
        let valid = chunk.valid().chars().flat_map(move |ch| {
            let mut encoding = [0; 4];
            let bytes = ch.encode_utf8(&mut encoding).as_bytes();
            let mut output = ['\0'; 16];
            let len = if !is_title_char(ch) || ch == '\\' {
                for (&byte, range) in bytes.iter().zip(output.as_chunks_mut::<4>().0) {
                    range.copy_from_slice(&escape(byte));
                }
                bytes.len() * 4
            } else {
                output[0] = ch;
                1
            };
            output.into_iter().take(len)
        });
        valid.chain(chunk.invalid().iter().copied().flat_map(escape))
    })
}

/// Bounded UTF-8 managed window title guaranteed to stay within `WINDOW_TITLE_MAX`
/// on a valid UTF-8 scalar boundary using only `is_title_char` scalars.
#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct WindowTitle {
    bytes: [u8; WINDOW_TITLE_MAX],
    len: usize,
}

#[allow(dead_code)]
impl WindowTitle {
    fn push_str(&mut self, text: &str, limit: usize) {
        for ch in text.chars() {
            if !is_title_char(ch) {
                continue;
            }
            let mut utf8 = [0u8; 4];
            let bytes = ch.encode_utf8(&mut utf8).as_bytes();
            if self.len + bytes.len() > limit {
                break;
            }
            self.bytes[self.len..self.len + bytes.len()].copy_from_slice(bytes);
            self.len += bytes.len();
        }
    }

    fn push_sanitized(&mut self, bytes: &[u8], limit: usize) {
        let available = limit.saturating_sub(self.len);
        let truncated = title_chars(bytes).map(char::len_utf8).sum::<usize>() > available;
        let body_limit = if truncated && available >= 3 {
            limit - 3
        } else {
            limit
        };
        for ch in title_chars(bytes) {
            let mut utf8 = [0u8; 4];
            let encoded = ch.encode_utf8(&mut utf8).as_bytes();
            if self.len + encoded.len() > body_limit {
                break;
            }
            self.bytes[self.len..self.len + encoded.len()].copy_from_slice(encoded);
            self.len += encoded.len();
        }
        if truncated && available >= 3 {
            self.bytes[self.len..self.len + 3].copy_from_slice(b"...");
            self.len += 3;
        }
    }

    /// Build `<name><suffix>` truncated on a UTF-8 boundary, or `fallback` when `name` is empty.
    pub fn with_suffix(name: &[u8], suffix: &str, fallback: &str) -> Self {
        let mut title = Self {
            bytes: [0; WINDOW_TITLE_MAX],
            len: 0,
        };
        if name.is_empty() {
            title.push_str(fallback, WINDOW_TITLE_MAX);
            return title;
        }
        let suffix_len = suffix.len().min(WINDOW_TITLE_MAX);
        let available = WINDOW_TITLE_MAX - suffix_len;
        title.push_sanitized(name, available);
        title.push_str(suffix, WINDOW_TITLE_MAX);
        title
    }

    /// Build `<prefix><name>` truncated on a UTF-8 boundary within `WINDOW_TITLE_MAX`.
    pub fn with_prefix(prefix: &str, name: &[u8]) -> Self {
        let mut title = Self {
            bytes: [0; WINDOW_TITLE_MAX],
            len: 0,
        };
        title.push_str(prefix, WINDOW_TITLE_MAX);
        title.push_sanitized(name, WINDOW_TITLE_MAX);
        title
    }

    pub fn text(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

pub struct Mapping {
    pub ptr: NonNull<u8>,
    pub size: usize,
}

// SAFETY: this owns the mapping; moving it transfers its unique release duty.
unsafe impl Send for Mapping {}

impl Mapping {
    pub fn new(bytes: usize) -> Result<Self> {
        let size = bytes
            .checked_next_multiple_of(4096)
            .filter(|&n| n != 0 && n <= isize::MAX as usize)
            .ok_or(-22)?;
        #[cfg(not(any(test, gultall_host_test)))]
        let ptr = {
            // SAFETY: requests a fresh, private, resident read/write mapping.
            let ptr = status(unsafe { p::allocate(0, size as u64, 3) })?;
            NonNull::new(ptr as *mut u8).ok_or(-5)?
        };
        #[cfg(any(test, gultall_host_test))]
        let ptr = {
            let layout = std::alloc::Layout::from_size_align(size, 4096).map_err(|_| -22)?;
            // SAFETY: the checked layout has nonzero size.
            NonNull::new(unsafe { std::alloc::alloc_zeroed(layout) }).ok_or(-12)?
        };
        Ok(Self { ptr, size })
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        #[cfg(not(any(test, gultall_host_test)))]
        // SAFETY: owner releases its exact allocation after all borrows end.
        unsafe {
            p::release(self.ptr.as_ptr() as u64, self.size as u64)
        };
        #[cfg(any(test, gultall_host_test))]
        // SAFETY: this owner holds the allocation returned for the same layout.
        unsafe {
            std::alloc::dealloc(
                self.ptr.as_ptr(),
                std::alloc::Layout::from_size_align(self.size, 4096).unwrap(),
            );
        }
    }
}

pub fn endpoint(slots: u64, max: usize, attachments: u64) -> Result<Handle> {
    endpoint_with_flags(slots, max, attachments, 0)
}

pub fn endpoint_with_flags(slots: u64, max: usize, attachments: u64, flags: u64) -> Result<Handle> {
    let d = p::EndpointExDesc {
        size: 48,
        version: 1,
        flags,
        slots,
        maximum: max as u64,
        attachments,
    };
    // SAFETY: private initialized descriptor, no separate user buffers.
    Handle::new(unsafe { p::endpoint_create_ex(&d as *const _ as u64) })
}

pub fn shutdown(handle: u64) {
    // SAFETY: immediate handle argument; concurrent admitted reads are pinned.
    unsafe { p::endpoint_shutdown(handle) };
}

pub fn publish(directory: u64, handle: u64) -> Result<Handle> {
    publish_name(directory, handle, NAME)
}

pub fn publish_name(directory: u64, handle: u64, name: &[u8]) -> Result<Handle> {
    let d = p::PublishDesc {
        size: 64,
        version: 1,
        flags: 0,
        directory,
        name: name.as_ptr() as u64,
        name_bytes: name.len() as u64,
        object: handle,
        rights: p::SEND,
    };
    // SAFETY: immutable name and descriptor persist until synchronous return.
    Handle::new(unsafe { p::object_publish(&d as *const _ as u64) })
}

pub fn lookup(directory: u64) -> Result<Handle> {
    open_binding(directory, 0, p::SEND)
}

pub fn open_binding(directory: u64, flags: u64, rights: u64) -> Result<Handle> {
    open_name(directory, flags, rights, NAME)
}

pub fn open_name(directory: u64, flags: u64, rights: u64, name: &[u8]) -> Result<Handle> {
    let d = p::OpenDesc {
        size: 64,
        version: 1,
        flags,
        directory,
        name: name.as_ptr() as u64,
        name_bytes: name.len() as u64,
        object_type: p::ENDPOINT,
        rights,
    };
    // SAFETY: immutable name and descriptor persist until synchronous return.
    Handle::new(unsafe { p::object_open(&d as *const _ as u64) })
}

pub fn send(handle: u64, bytes: &[u8], attachment: Option<&p::Attachment>) -> Result<()> {
    let d = p::SendExDesc {
        size: 64,
        version: 1,
        flags: 0,
        endpoint: handle,
        buffer: bytes.as_ptr() as u64,
        bytes: bytes.len() as u64,
        attachments: attachment.map_or(0, |a| a as *const _ as u64),
        count: u64::from(attachment.is_some()),
    };
    // SAFETY: resident inputs are borrowed throughout the synchronous send.
    status(unsafe { p::message_send_ex(&d as *const _ as u64) })?;
    Ok(())
}

pub fn receive(
    handle: u64,
    buffer: &mut [u8],
    attachment: bool,
) -> Result<(usize, Option<Handle>)> {
    receive_with_flags(handle, buffer, attachment, 0)
}

pub fn try_receive(
    handle: u64,
    buffer: &mut [u8],
    attachment: bool,
) -> Result<(usize, Option<Handle>)> {
    receive_with_flags(handle, buffer, attachment, p::RECEIVE_NONBLOCK)
}

fn receive_with_flags(
    handle: u64,
    buffer: &mut [u8],
    attachment: bool,
    flags: u64,
) -> Result<(usize, Option<Handle>)> {
    let mut received = 0u64;
    let mut result = p::MessageResult {
        bytes: 0,
        handles: 0,
    };
    let d = p::ReceiveExDesc {
        size: 72,
        version: 1,
        flags,
        endpoint: handle,
        buffer: buffer.as_mut_ptr() as u64,
        bytes: buffer.len() as u64,
        handles: &mut received as *mut _ as u64,
        count: u64::from(attachment),
        result: &mut result as *mut _ as u64,
    };
    // SAFETY: all three outputs are disjoint, privately owned and resident.
    let n = status(unsafe { p::message_receive_ex(&d as *const _ as u64) })?;
    Ok((n as usize, (result.handles == 1).then(|| Handle(received))))
}

pub fn header(operation: u64, a: u64, b: u64) -> [u8; HEADER] {
    let mut bytes = [0; HEADER];
    for (word, value) in bytes
        .as_chunks_mut::<8>()
        .0
        .iter_mut()
        .zip([1u64, operation, a, b])
    {
        word.copy_from_slice(&value.to_le_bytes());
    }
    bytes
}

pub fn decode(bytes: &[u8]) -> Option<(u64, u64, u64)> {
    let mut words = bytes
        .get(..HEADER)?
        .as_chunks::<8>()
        .0
        .iter()
        .copied()
        .map(u64::from_le_bytes);
    (words.next()? == 1).then_some((words.next()?, words.next()?, words.next()?))
}

pub fn thread(entry: extern "C" fn(), argument: u64) -> Result<Handle> {
    thread_with_stack(entry, argument, WORKER_STACK)
}

pub fn thread_with_stack(
    entry: extern "C" fn(),
    argument: u64,
    stack_bytes: u64,
) -> Result<Handle> {
    let d = p::ThreadDesc {
        size: size_of::<p::ThreadDesc>() as u64,
        version: 1,
        flags: 0,
        entry: entry as usize as u64,
        argument,
        stack_bytes,
    };
    // SAFETY: entry is a native executable trampoline, and callers use only
    // immediate arguments or resident pointers kept alive until completion.
    Handle::new(unsafe { p::thread_create(&d as *const _ as u64) })
}

pub fn join(handle: &Handle) -> Result<()> {
    // SAFETY: immediate, owned completion handle. Caller holds no scene guard.
    status(unsafe { p::thread_join(handle.0) })?;
    Ok(())
}

pub fn thread_exit() -> ! {
    // SAFETY: terminates the current thread; any owned resources were dropped.
    unsafe { p::thread_exit(0) }
}

#[allow(unused_macros)] // Parser-only host builds omit native thread entry points.
macro_rules! entry {
    ($trampoline:ident, $body:ident) => {
        #[unsafe(naked)]
        extern "C" fn $trampoline() {
            core::arch::naked_asm!("and rsp, -16", "call {}", "ud2", sym $body);
        }
    };
}
#[allow(unused_imports)]
pub(crate) use entry;

#[cfg(test)]
mod patch_tests {
    use super::{PixelRect, frame_damage};

    #[test]
    fn frame_damage_contains_both_moving_and_erased_pixels() {
        let (mut previous, mut next) = ([0; 24], [0; 24]);
        assert!(frame_damage(&previous, &next, 6).is_none());
        previous[8] = 1;
        next[21] = 2;
        let rect = frame_damage(&previous, &next, 6).unwrap();
        assert_eq!((rect.x, rect.y, rect.width, rect.height), (2, 1, 2, 3));
    }

    #[test]
    fn patch_union_covers_disjoint_changes() {
        let area = PixelRect {
            x: 1,
            y: 2,
            width: 3,
            height: 2,
        };
        let result = area.union(PixelRect {
            x: 9,
            y: 1,
            width: 2,
            height: 1,
        });
        assert_eq!(
            (result.x, result.y, result.width, result.height),
            (1, 1, 10, 3)
        );
    }

    #[test]
    fn patch_coordinates_reject_empty_and_out_of_surface_regions() {
        let rect = PixelRect::decode((2 << 32) | 1, (3 << 32) | 4);
        assert_eq!((rect.x, rect.y, rect.width, rect.height), (1, 2, 4, 3));
        assert!(rect.fits(5, 5));
        assert!(!PixelRect::decode(u64::MAX, (1 << 32) | 1).fits(5, 5));
        assert!(!PixelRect::decode(0, 1).fits(5, 5));
    }
}
