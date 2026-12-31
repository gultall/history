//! Private init → compositor attachment and compositor ↔ desktop shell wire
//! protocol. The public desktop rendezvous accepts ordinary window clients only.
//! All messages use desktop IPC's little-endian v1 header. No user pointers.
#![allow(dead_code)]

use crate::{
    desktop::*,
    desktop_geometry::{Point, Rect},
};

pub const ATTACH: u64 = 101;
pub const POLL: u64 = 102;
pub const SNAPSHOT: u64 = 103;
pub const WINDOW: u64 = 104;
pub const END: u64 = 105;
/// Body carries input epoch, context-menu span, task strip horizontal
/// extents and top-level revision. Both processes hit-test the same strip.
pub const FRAME: u64 = 106;
pub const PIXELS: u64 = 107;
pub const COMMIT_FRAME: u64 = 108;
pub const WINDOW_ACTION: u64 = 109;
pub const SESSION_ACTION: u64 = 110;
pub const REPLY: u64 = 111;
pub const INPUT_DONE: u64 = 112;
/// Private screenshot request with the current shell input epoch in a.
pub const CAPTURE: u64 = 113;
/// After CAPTURE(width, height), dense little-endian BGRX chunks ordered by a (byte offset).
pub const CAPTURE_DATA: u64 = 114;
/// Begin a screen-sized wallpaper upload. a is packed dimensions (or zero
/// to clear), b is the input epoch. Bytes are dense little-endian BGRX.
pub const WALLPAPER: u64 = 115;
/// a is the exact next byte offset. Streaming chunks have no reply.
pub const WALLPAPER_DATA: u64 = 116;
/// Finish a complete upload for the next successful shell frame commit.
pub const WALLPAPER_END: u64 = 117;
/// Snapshot record with registration ID, revision, and an encoded tray icon.
pub const TRAY_ICON: u64 = 118;
/// a = registration ID, b = action. Body contains input epoch and icon revision.
pub const TRAY_ACTION: u64 = 119;

/// Launcher field exchange. a = input epoch, b = 0 for read or 1 for
/// publication. A successful reply carries at most SEARCH_LIMIT UTF-8 bytes.
pub const SEARCH_TEXT: u64 = 120;
/// Snapshot extension immediately after its WINDOW, with window ID and revision.
pub const TASK_ACTIONS: u64 = 122;
/// Window ID, action ID, then input epoch and publication revision as u64s.
pub const INVOKE_TASK_ACTION: u64 = 123;
pub const SEARCH_LIMIT: usize = 96;

pub const RESET: u64 = 1;
pub const TOGGLE_MENU: u64 = 2;
pub const MOTION: u64 = 4;
pub const BUTTON: u64 = 5;
pub const KEY: u64 = 6;
pub const WHEEL: u64 = 7;
pub const SECURITY: u64 = 8;
pub const RESTART: u64 = 9;
pub const PRINT_SCREEN: u64 = 10;
/// One or more held pointer buttons vanished due to input-device removal while
/// another button remained held. a carries the dropped logical button mask
/// (bit 0 = BTN_LEFT, bit 1 = BTN_RIGHT, bit 2 = BTN_MIDDLE) and b is 0.
pub const BUTTON_CANCEL: u64 = 11;
pub const KEY_SYSRQ: u16 = 99;

pub const NORMAL: u64 = 0;
pub const MENU: u64 = 1;
pub const MODAL: u64 = 2;

/// WINDOW state flags in addition to minimized (1) and active (2).
pub const MAXIMIZED: u64 = 4;
pub const ACTIVATE: u64 = 1;
pub const MINIMIZE: u64 = 2;
pub const RESTORE: u64 = 3;
pub const CLOSE: u64 = 4;
pub const MAXIMIZE: u64 = 5;
/// Restore normal bounds, distinct from unminimizing with RESTORE.
pub const UNMAXIMIZE: u64 = 6;
/// Raise the selected task before Close so its confirmation can take focus.
pub const ACTIVATE_AND_CLOSE: u64 = 7;
pub const LOCK: u64 = 3;
pub const CANCEL: u64 = 4;
/// Enter the normal lock handoff directly from the authenticated shell's Menu.
pub const MENU_LOCK: u64 = 5;

pub const ICON_SIDE: usize = 24;
pub const ICON_PIXELS: usize = ICON_SIDE * ICON_SIDE;
pub const FRAME_BUDGET: usize = 16 * 1024 * 1024;
pub const PACKET_BYTES: usize = 32 * 1024;
pub const CHANNEL_SLOTS: u64 = 2;
pub const INPUT_EVENTS: usize = 96;
pub const INTERVAL: u64 = 5_000_000;
pub const PANEL_INPUT_DEADLINE: u64 = 100_000_000;
pub const POLL_WORDS: usize = 3;
pub const POLL_HEADER: usize = HEADER + 8 * POLL_WORDS;
pub const TRANSPARENT: u32 = 0xff00_0000;

pub fn pair(a: i32, b: i32) -> u64 {
    u64::from(a as u32) | (u64::from(b as u32) << 32)
}

pub fn point(value: u64) -> Point {
    Point {
        x: value as i32,
        y: (value >> 32) as i32,
    }
}

pub fn rect(origin: u64, size: u64) -> Rect {
    let p = point(origin);
    let size = point(size);
    Rect::new(p.x, p.y, size.x, size.y)
}

pub fn word(bytes: &[u8]) -> u64 {
    u64::from_le_bytes(bytes[..8].try_into().unwrap())
}

pub fn send_header(handle: u64, operation: u64, a: u64, b: u64) -> Result<()> {
    let deadline = gultall_syscall::monotonic_time().saturating_add(REPLY_DEADLINE);
    send_before(handle, &header(operation, a, b), None, deadline)
}

pub fn send_before(
    handle: u64,
    bytes: &[u8],
    attachment: Option<&gultall_syscall::Attachment>,
    deadline: u64,
) -> Result<()> {
    loop {
        match send(handle, bytes, attachment) {
            Err(-11) if gultall_syscall::monotonic_time() < deadline => sleep(1_000_000)?,
            result => return result,
        }
    }
}

/// Buttons divide the strip in top-level snapshot order, with a small
/// gutter when the available width permits one.
pub fn task_button(
    start: i32,
    end: i32,
    top: i32,
    height: i32,
    count: usize,
    ordinal: usize,
) -> Rect {
    debug_assert!(ordinal < count);
    let span = (end - start).max(0) as usize;
    let position = |n: usize| (span as u128 * n as u128 / count as u128) as i32;
    let left = position(ordinal);
    let width = position(ordinal + 1) - left;
    let inset = if width >= 8 { 2 } else { 0 };
    Rect::new(
        start + left + inset,
        top + 6,
        width - 2 * inset,
        height - 12,
    )
}
