//! Installed-only coordination of a warmed remote writer and a reentering CPU.
use crate::desktop::*;
use core::sync::atomic::{AtomicBool, Ordering};
use gultall_syscall as p;

pub(super) const ENABLED: bool = option_env!("GULTALL_M36J_REVOKE_PROBE").is_some();
static USED: AtomicBool = AtomicBool::new(false);

fn diagnostic(op: u64, a: u64, b: u64) -> u64 {
    // SAFETY: enabled only with the corresponding diagnostic kernel.
    status(unsafe { p::raw(0x160, op, a, b) }).unwrap()
}

entry!(remote_entry, remote);
extern "C" fn remote(address: u64) -> ! {
    assert_eq!(diagnostic(14, 1, 0), 1);
    // SAFETY: the producer owned this writer when launching the fixture and
    // does not seal it until this continuation has warmed its remote TLB.
    unsafe {
        let pixel = address as *mut u32;
        pixel.write_volatile(pixel.read_volatile());
    }
    diagnostic(15, 0, 0);
    thread_exit()
}

entry!(reentry_entry, reentry);
extern "C" fn reentry(_: u64) -> ! {
    assert_eq!(diagnostic(14, 2, 0), 2);
    while diagnostic(16, 0, 0) < 2 {
        core::hint::spin_loop();
    }
    diagnostic(17, 0, 0);
    thread_exit()
}

pub(super) fn start(address: u64, test_stroke: bool) -> Option<[Handle; 2]> {
    if !ENABLED || !test_stroke || USED.swap(true, Ordering::AcqRel) {
        return None;
    }
    assert_eq!(diagnostic(14, 0, 0), 0);
    let reentry = thread(reentry_entry, 0).unwrap();
    let remote = thread(remote_entry, address).unwrap();
    while diagnostic(16, 0, 0) == 0 {
        sleep(TICK).unwrap();
    }
    Some([remote, reentry])
}

pub(super) fn finish(address: u64, probe: Option<[Handle; 2]>) {
    if let Some(threads) = probe {
        diagnostic(18, address, 0);
        for thread in threads {
            join(&thread).unwrap();
        }
    }
}
