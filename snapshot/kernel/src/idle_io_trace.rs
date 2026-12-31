//! Opt-in correlation of desktop file operations with completed block reads.
//! Log only fixed names and retain the context across blocking and migration.
use crate::{fs_bytes::Bytes, task::Task, vfs::Place};
use core::sync::atomic::Ordering::Relaxed;

const FILES: &[&str] = &[
    "power.jsonc",
    "input.jsonc",
    "compositor.jsonc",
    "appearance.jsonc",
    "timezone.jsonc",
    "Denver",
];

pub(crate) enum Operation {
    Open = 1,
    Read,
    Stat,
    Write,
}

pub(crate) struct Scope<'a> {
    task: &'a Task,
    previous: u8,
}

impl Drop for Scope<'_> {
    fn drop(&mut self) {
        self.task.idle_io_context.store(self.previous, Relaxed);
    }
}

fn scoped(task: &Task, operation: Operation, file: Option<usize>, layer: u8) -> Scope<'_> {
    let name = file.map_or(0, |index| index as u8 + 1);
    let previous = task
        .idle_io_context
        .swap((operation as u8) << 5 | layer << 3 | name, Relaxed);
    Scope { task, previous }
}

pub(crate) fn open<'a>(task: &'a Task, path: &impl Bytes) -> Scope<'a> {
    let len = path.len();
    let mut bytes = [0; 64];
    let (name, layer) = if let Some(bytes) = bytes.get_mut(..len) {
        path.read(0, bytes);
        let file = bytes
            .rsplit(|&byte| byte == b'/')
            .next()
            .unwrap_or_default();
        let layer = if bytes.starts_with(b"/etc/") {
            1
        } else if bytes.starts_with(b"/data/etc/") {
            2
        } else if bytes.starts_with(b"/home/") {
            3
        } else {
            0
        };
        (FILES.iter().position(|name| name.as_bytes() == file), layer)
    } else {
        (None, 0)
    };
    scoped(task, Operation::Open, name, layer)
}

pub(crate) fn location<'a>(task: &'a Task, operation: Operation, place: &Place) -> Scope<'a> {
    let file = FILES
        .iter()
        .position(|name| place.trace_name_is(name.as_bytes()));
    scoped(task, operation, file, 0)
}

pub(crate) fn completed(device: &str, sector: u64, bytes: usize) {
    emit(
        format_args!("M44C_IO {device}"),
        format_args!("lba={sector} bytes={bytes}"),
    );
}

pub(crate) fn emit(prefix: core::fmt::Arguments<'_>, detail: core::fmt::Arguments<'_>) {
    // SAFETY: the device call is synchronous. Its running continuation keeps
    // the current task alive through the snapshot, including across preemption.
    let Some(task) = (unsafe { crate::task::current().as_ref() }) else {
        crate::klog::event(format_args!("{prefix} boot {detail}"));
        return;
    };
    let process = match task.space.observation.name.bytes() {
        b"desktop-shell" => "desktop-shell",
        b"compositor" => "compositor",
        b"init" => "init",
        b"crashd" => "crashd",
        _ => "other",
    };
    let context = task.idle_io_context.load(Relaxed);
    let operation = ["other", "open", "read", "stat", "write"][(context >> 5) as usize];
    let layer = ["unknown", "system", "machine", "home"][((context >> 3) & 3) as usize];
    let file = FILES
        .get(usize::from(context & 7).wrapping_sub(1))
        .copied()
        .unwrap_or("other");
    crate::klog::event(format_args!(
        "{prefix} pid={} tid={} {process} {operation} {layer} {file} {detail}",
        task.space.observation.pid, task.id
    ));
}
