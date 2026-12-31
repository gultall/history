//! Turn a monotonic deadline into a message on the window's ordered event FIFO.
use crate::desktop::*;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use gultall_syscall as p;

pub(super) const FRAME_DUE: u64 = 0x36c;
const CANCELLATION_INTERVAL: u64 = 20_000_000;

pub(super) struct Signal {
    reply: u64,
    wake: Handle,
    deadline: AtomicU64,
    stopping: AtomicBool,
}

impl Signal {
    pub(super) fn new(reply: u64) -> Result<Self> {
        let d = p::SemaphoreDesc {
            size: 40,
            version: 1,
            flags: 0,
            initial: 0,
            maximum: 1,
        };
        // SAFETY: the descriptor is private and resident until return.
        let wake = Handle::new(unsafe { p::semaphore_create(&d as *const _ as u64) })?;
        Ok(Self {
            reply,
            wake,
            deadline: AtomicU64::new(0),
            stopping: AtomicBool::new(false),
        })
    }

    pub(super) fn arm(&self, deadline: Option<u64>) -> Result<()> {
        if self.deadline.swap(deadline.unwrap_or(0), Ordering::AcqRel) == 0 && deadline.is_some() {
            self.notify()?;
        }
        Ok(())
    }

    fn notify(&self) -> Result<()> {
        // SAFETY: Signal owns the live semaphore. EOVERFLOW means it is already posted.
        match unsafe { p::semaphore_release(self.wake.0) } {
            0 | -75 => Ok(()),
            e => Err(e),
        }
    }

    fn work(&self) -> Result<()> {
        loop {
            // SAFETY: Signal and its semaphore remain live until worker join.
            status(unsafe { p::semaphore_acquire(self.wake.0) })?;
            while !self.stopping.load(Ordering::Acquire) {
                let deadline = self.deadline.load(Ordering::Acquire);
                if deadline == 0 {
                    break;
                }
                let now = p::monotonic_time();
                if now < deadline {
                    sleep_until(deadline.min(now.saturating_add(CANCELLATION_INTERVAL)))?;
                } else if self
                    .deadline
                    .compare_exchange(deadline, 0, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
                {
                    while !self.stopping.load(Ordering::Acquire) {
                        match send(self.reply, &header(FRAME_DUE, deadline, 0), None) {
                            Err(-11) => sleep(1_000_000)?,
                            result => {
                                result?;
                                break;
                            }
                        }
                    }
                }
            }
            if self.stopping.load(Ordering::Acquire) {
                return Ok(());
            }
        }
    }
}

entry!(timer_entry, worker);

extern "C" fn worker(context: u64) -> ! {
    // SAFETY: Worker borrows the signal at this address and Drop joins before
    // the parent can move or release it or close its reply endpoint.
    let signal = unsafe { &*(context as *const Signal) };
    if signal.work().is_err() && !signal.stopping.load(Ordering::Acquire) {
        shutdown(signal.reply);
    }
    thread_exit()
}

pub(super) struct Worker<'a> {
    signal: &'a Signal,
    handle: Handle,
}

impl<'a> Worker<'a> {
    pub(super) fn start(signal: &'a Signal) -> Result<Self> {
        let handle = thread(timer_entry, signal as *const _ as u64)?;
        Ok(Self { signal, handle })
    }
}

impl Drop for Worker<'_> {
    fn drop(&mut self) {
        self.signal.stopping.store(true, Ordering::Release);
        let _ = self.signal.notify();
        let _ = join(&self.handle);
    }
}
