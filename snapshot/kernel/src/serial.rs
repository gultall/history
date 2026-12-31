//! Bounded COM1 diagnostics. Emergency output never waits on the ordinary lock.
use crate::{arch, sync::Lock};
use core::fmt::{self, Write};
use core::sync::atomic::{AtomicBool, Ordering};
static AVAILABLE: AtomicBool = AtomicBool::new(false);
static OUTPUT: Lock<()> = Lock::new(());
pub fn init() {
    // A missing legacy UART commonly reads as 0xff. Confirm the 16550 scratch
    // register before enabling the diagnostic path; avoid long polls per message
    // on a laptop with no COM1. Preserve the scratch register after probing.
    if arch::inb(0x3fd) == 0xff {
        return;
    }
    let saved = arch::inb(0x3ff);
    arch::outb(0x3ff, 0x5a);
    let first = arch::inb(0x3ff) == 0x5a;
    arch::outb(0x3ff, 0xa5);
    let second = arch::inb(0x3ff) == 0xa5;
    arch::outb(0x3ff, saved);
    if !first || !second {
        return;
    }
    arch::outb(0x3f9, 0);
    arch::outb(0x3fb, 0x80);
    arch::outb(0x3f8, 1);
    arch::outb(0x3f9, 0);
    arch::outb(0x3fb, 3);
    arch::outb(0x3fa, 0xc7);
    arch::outb(0x3fc, 0x0b);
    AVAILABLE.store(true, Ordering::Release);
}
pub fn byte(b: u8) -> bool {
    if !AVAILABLE.load(Ordering::Acquire) {
        return false;
    }
    for _ in 0..100_000 {
        if arch::inb(0x3fd) & 0x20 != 0 {
            arch::outb(0x3f8, b);
            return true;
        }
        core::hint::spin_loop();
    }
    false
}
struct Writer;
impl Write for Writer {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for b in s.bytes() {
            if !byte(b) {
                return Err(fmt::Error);
            }
        }
        Ok(())
    }
}
pub fn print(args: fmt::Arguments<'_>) {
    let _guard = OUTPUT.lock();
    let _ = Writer.write_fmt(args);
}
pub fn emergency(args: fmt::Arguments<'_>) {
    let _ = Writer.write_fmt(args);
}
pub fn write(bytes: &[u8]) -> usize {
    let _guard = OUTPUT.lock();
    bytes.iter().take_while(|&&b| byte(b)).count()
}
#[macro_export]
macro_rules! log { ($($t:tt)*) => { $crate::console::print(format_args!($($t)*)) }; }
