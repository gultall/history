//! The kernel broker supplies verified local requests to the transition worker.
use super::{Handle, desktop, p, required};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

static PENDING: AtomicBool = AtomicBool::new(false);
static RESUME: AtomicU64 = AtomicU64::new(0);

pub(super) struct Power {
    resume: Handle,
}

impl Power {
    pub(super) fn setup() -> Self {
        let d = p::SemaphoreDesc {
            size: size_of::<p::SemaphoreDesc>() as u64,
            version: 1,
            flags: 0,
            initial: 0,
            maximum: 1,
        };
        // SAFETY: initialized descriptor is resident through return.
        let resume = required(
            Handle::new(unsafe { p::semaphore_create(&d as *const _ as u64) }),
            "power endpoint setup",
        );
        RESUME.store(resume.0, Ordering::Release);
        required(
            desktop::thread_with_stack(local_entry, 0, 16384),
            "local power worker setup",
        );
        Self { resume }
    }

    pub(super) fn pending(&self) -> bool {
        PENDING.load(Ordering::Acquire)
    }

    pub(super) fn park(&self) {
        // SAFETY: resident immediate handle owned for the lifetime of init.
        unsafe { p::semaphore_acquire(self.resume.0) };
    }
}

// The kernel enters at a 16-byte-aligned RSP without a return address.
// The call supplies the SysV entry stack shape and leaves RDI unchanged.
desktop::entry!(local_entry, local);

extern "C" fn local(_: u64) -> ! {
    let resume = RESUME.load(Ordering::Acquire);
    loop {
        required(desktop::status(p::local_power_wait()), "local power wait");
        #[cfg(m32a_power_test)]
        {
            super::diag(format_args!("M32a power request queued"));
            required(desktop::sleep(2_000_000_000), "power queue test window");
        }
        PENDING.store(true, Ordering::Release);
        let served = p::local_power_serve();
        PENDING.store(false, Ordering::Release);
        // SAFETY: init owns this wake semaphore for its entire lifetime.
        unsafe { p::semaphore_release(resume) };
        if served != -11 {
            required(desktop::status(served), "local power broker");
        }
    }
}
