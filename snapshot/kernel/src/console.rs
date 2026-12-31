//! Mirrored console: copying/validation precedes either device lock. Device locks
//! never nest. Diagnostic boots also serialize complete preemptible writes
//! at the console to preserve on-screen records across SMP producers.
use crate::{arch, vfs::Sleeping};
use core::{
    fmt::{self, Write},
    sync::atomic::{AtomicBool, Ordering},
};

static DIAGNOSTICS: AtomicBool = AtomicBool::new(false);
static RECORD: Sleeping<()> = Sleeping::new(());

pub fn configure_diagnostics() {
    crate::framebuffer::diagnostic_terminal_font();
    DIAGNOSTICS.store(true, Ordering::Relaxed);
}

fn can_wait_for_record() -> bool {
    let flags = arch::disable();
    let cpu = arch::cpu();
    let allowed = flags & 512 != 0
        && !cpu.current.load(Ordering::Relaxed).is_null()
        && !cpu.in_interrupt.load(Ordering::Relaxed)
        && cpu.preempt.load(Ordering::Relaxed) == 0;
    arch::restore(flags);
    allowed
}
struct Writer;
impl Write for Writer {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        crate::framebuffer::write(s.as_bytes());
        Ok(())
    }
}
pub fn print(args: fmt::Arguments<'_>) {
    let serialize = DIAGNOSTICS.load(Ordering::Relaxed) && arch::START.load(Ordering::Acquire);
    if serialize && !can_wait_for_record() {
        // Atomic contexts cannot wait for the framebuffer record owner.
        crate::serial::print(args);
        return;
    }
    let _record = serialize.then(|| RECORD.cleanup());
    // Make progress visible even if a detected UART subsequently times out.
    let _ = Writer.write_fmt(args);
    crate::serial::print(args);
}
/// Returns bytes accepted by at least one output. Serial timeout yields a partial
/// count if no framebuffer exists. An available framebuffer accepts the whole
/// bounded syscall buffer even when the machine has no working serial port.
pub fn write(bytes: &[u8]) -> usize {
    let _record = DIAGNOSTICS
        .load(Ordering::Relaxed)
        .then(|| RECORD.cleanup());
    let displayed = crate::framebuffer::terminal_write(bytes);
    let serial = if bytes.contains(&8) {
        let mut accepted = 0;
        for byte in bytes {
            let encoded = if *byte == 8 {
                &b"\x08 \x08"[..]
            } else {
                core::slice::from_ref(byte)
            };
            if crate::serial::write(encoded) != encoded.len() {
                break;
            }
            accepted += 1;
        }
        accepted
    } else {
        crate::serial::write(bytes)
    };
    if displayed { bytes.len() } else { serial }
}

/// Native console control op 0 clears and homes the framebuffer. A serial-only
/// target has no negotiated terminal capability and returns EOPNOTSUPP.
pub fn control(op: u64) -> Result<u64, i64> {
    match op {
        0 => {}
        1 => return crate::framebuffer::geometry().map(|(columns, _)| columns),
        2 => return crate::framebuffer::geometry().map(|(_, rows)| rows),
        _ => return Err(-95),
    }
    crate::framebuffer::clear()?;
    crate::serial::write(b"\x1b[2J\x1b[H");
    Ok(0)
}
