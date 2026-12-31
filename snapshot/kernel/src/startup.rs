//! Bootstrap init owns the service and session milestones. Direct children
//! may report informational service events before init closes that phase.
use crate::{task::Task, vfs::Sleeping};
use core::{
    fmt::{self, Write},
    sync::atomic::{AtomicU64, Ordering},
};

include!("../../build/version.rs");

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Services,
    Session,
    Failed,
    Complete,
}
static PHASE: Sleeping<Phase> = Sleeping::new(Phase::Services);

// The BSP publishes inventory before starting secondary processors. Keeping
// values by copy avoids borrowing loader storage after its reclamation.
static PROCESSORS: AtomicU64 = AtomicU64::new(0);
static MEMORY_MIB: AtomicU64 = AtomicU64::new(0);

pub fn inventory(processors: u64, memory_bytes: u64) {
    MEMORY_MIB.store(memory_bytes / (1 << 20), Ordering::Relaxed);
    PROCESSORS.store(processors, Ordering::Release);
}

struct Label {
    bytes: [u8; 64],
    len: usize,
}
impl Label {
    fn new(args: fmt::Arguments<'_>) -> Self {
        let mut label = Self {
            bytes: [0; 64],
            len: 0,
        };
        label.write_fmt(args).expect("bounded splash label");
        label
    }

    fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}
impl Write for Label {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len + text.len();
        self.bytes
            .get_mut(self.len..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

pub fn version() -> &'static [u8] {
    LABEL.unwrap_or("Version unknown").as_bytes()
}

pub fn build_label() -> impl AsRef<[u8]> {
    match LABEL {
        Some(label) => {
            if let Some(milestone) = label.strip_prefix("Milestone ") {
                Label::new(format_args!("Build M{milestone} ({BUILD_DATE})"))
            } else {
                Label::new(format_args!("{label} ({BUILD_DATE})"))
            }
        }
        None => Label::new(format_args!("Version unknown ({BUILD_DATE})")),
    }
}
impl AsRef<[u8]> for Label {
    fn as_ref(&self) -> &[u8] {
        self.as_bytes()
    }
}

fn hardware() -> Label {
    let cpus = PROCESSORS.load(Ordering::Acquire);
    if cpus == 0 {
        Label::new(format_args!("Detecting system hardware..."))
    } else {
        let mib = MEMORY_MIB.load(Ordering::Relaxed);
        let processors = if cpus == 1 { "processor" } else { "processors" };
        Label::new(format_args!("{cpus} {processors}, {mib} MiB usable memory"))
    }
}

fn render(stage: &[u8], progress: u8) {
    crate::framebuffer::stage(hardware().as_bytes(), stage, progress);
}

const WAITING: u64 = 1;
const RECOVER: u64 = 2;
const RETRY: u64 = 3;
static CHOICE: AtomicU64 = AtomicU64::new(0);

/// Only fresh physical key presses delivered while the question is visible.
pub(crate) fn choose(events: &[(u16, u16, i32)], held: &[u8; crate::input::KEY_BYTES]) {
    if CHOICE.load(Ordering::Acquire) != WAITING {
        return;
    }
    for &(kind, code, value) in events {
        let choice = match (kind, code, value) {
            (1, 19, 1) => RECOVER,
            (1, 45, 1) => RETRY,
            _ => continue,
        };
        let key = usize::from(code);
        if held[key / 8] & (1 << (key % 8)) != 0 {
            continue;
        }
        let _ = CHOICE.compare_exchange(WAITING, choice, Ordering::AcqRel, Ordering::Relaxed);
        break;
    }
}

fn failure(t: &Task, reason: &[u8]) -> Result<u64, i64> {
    crate::klog::public!("Startup failed: {}", core::str::from_utf8(reason).unwrap());
    if !crate::input::has_keyboard() {
        crate::framebuffer::finish_splash();
        return Err(-19);
    }
    crate::framebuffer::show_escape_hint();
    crate::framebuffer::startup_failure(hardware().as_bytes(), reason);
    CHOICE.store(WAITING, Ordering::Release);
    crate::klog::public!("Startup stopped: [R] Recovery shell   [X] Reboot and retry");
    // Keep all device locks and the startup phase mutex out of the wait.
    let choice = loop {
        let choice = CHOICE.load(Ordering::Acquire);
        if choice != WAITING || !crate::input::has_keyboard() {
            break Ok(choice);
        }
        if let Err(error) = crate::process::sleep_for(t, 25_000_000) {
            break Err(error);
        }
    };
    CHOICE.store(0, Ordering::Release);
    crate::framebuffer::finish_splash();
    match choice? {
        RECOVER => Ok(0),
        RETRY => crate::power::retry_boot(),
        _ => Err(-19),
    }
}

/// Kernel phases are published by the boot continuation before init can report.
pub fn kernel(stage: &[u8], progress: u8) {
    render(stage, progress);
    crate::klog::public!("STARTUP kernel: {}", core::str::from_utf8(stage).unwrap());
}

/// Call 41 serializes phase transitions after validating and copying text.
/// Rendering never retains the user pointer or holds VM/scheduler locks.
pub fn report(t: &Task, op: u64, address: u64, length: u64) -> Result<u64, i64> {
    let init = t.space.critical.load(Ordering::Acquire);
    if !init && (!t.space.startup_reporter || matches!(op, 1 | 3 | 4)) {
        return Err(-13);
    }
    if op > 4 || !(1..=40).contains(&length) {
        return Err(-22);
    }
    let mut bytes = [0; 40];
    let text = &mut bytes[..length as usize];
    // SAFETY: this syscall pins the caller; the VM copier validates and
    // serializes the entire source range before returning owned stack bytes.
    unsafe { t.space.copy_user(address, text) }.map_err(|_| -14)?;
    if !text.iter().all(|c| (32..=126).contains(c)) {
        return Err(-22);
    }
    let mut phase = PHASE.lock().map_err(|_| -125)?;
    if matches!(*phase, Phase::Complete | Phase::Failed)
        || (*phase == Phase::Session && (!init || op == 3))
    {
        return Err(-114);
    }
    if op == 4 {
        *phase = Phase::Failed;
        drop(phase);
        let result = failure(t, text);
        *PHASE.lock().map_err(|_| -125)? = Phase::Session;
        return result;
    }
    let progress = match op {
        1 => {
            *phase = Phase::Complete;
            100
        }
        3 => {
            *phase = Phase::Session;
            80
        }
        _ if *phase == Phase::Session => 92,
        _ => 60,
    };
    render(text, progress);
    crate::klog::public!(
        "STARTUP {} pid={} event={op}: {}",
        if init { "init" } else { "service" },
        t.id,
        core::str::from_utf8(text).unwrap()
    );
    if op == 1 {
        crate::framebuffer::complete_startup();
    }
    Ok(0)
}
