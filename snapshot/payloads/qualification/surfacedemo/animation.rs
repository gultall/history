//! One monotonic deadline worker per animated connection. One tick may be
//! outstanding across both the endpoint queue and the client's local state.
use crate::desktop::*;
use core::sync::atomic::{AtomicBool, Ordering};
use gultall_syscall as p;

pub(super) const TICK_EVENT: u64 = u64::MAX - 1;
const PERIOD: u64 = 90_000_000;

pub(super) struct Signal {
    reply: u64,
    acknowledged: Handle,
    stopping: AtomicBool,
}

impl Signal {
    pub fn new(reply: u64) -> Result<Self> {
        let descriptor = p::SemaphoreDesc {
            size: 40,
            version: 1,
            flags: 0,
            initial: 0,
            maximum: 1,
        };
        // SAFETY: resident descriptor, read synchronously.
        let acknowledged =
            Handle::new(unsafe { p::semaphore_create(&descriptor as *const _ as u64) })?;
        Ok(Self {
            reply,
            acknowledged,
            stopping: AtomicBool::new(false),
        })
    }

    pub fn acknowledge(&self) -> Result<()> {
        // SAFETY: the semaphore is live until its borrowed worker joins.
        status(unsafe { p::semaphore_release(self.acknowledged.0) }).map(|_| ())
    }

    fn notify(&self) -> Result<()> {
        let event = header(TICK_EVENT, 0, 0);
        while !self.stopping.load(Ordering::Acquire) {
            sleep(PERIOD)?;
            let deadline = p::monotonic_time().saturating_add(REPLY_DEADLINE);
            while !self.stopping.load(Ordering::Acquire) {
                match send(self.reply, &event, None) {
                    Err(-11) if p::monotonic_time() < deadline => sleep(1_000_000)?,
                    result => {
                        result?;
                        // SAFETY: the owning continuation joins this worker
                        // before closing the semaphore or reply endpoint.
                        status(unsafe { p::semaphore_acquire(self.acknowledged.0) })?;
                        break;
                    }
                }
            }
        }
        Ok(())
    }
}

entry!(animation_entry, animation_worker);
extern "C" fn animation_worker(argument: u64) -> ! {
    // SAFETY: Timer holds a borrow of this signal through worker retirement.
    let signal = unsafe { &*(argument as *const Signal) };
    if signal.notify().is_err() && !signal.stopping.load(Ordering::Acquire) {
        shutdown(signal.reply);
    }
    thread_exit()
}

pub(super) struct Timer<'a> {
    signal: &'a Signal,
    thread: Handle,
}

impl<'a> Timer<'a> {
    pub fn start(signal: &'a Signal) -> Result<Self> {
        let thread = thread(animation_entry, signal as *const _ as u64)?;
        Ok(Self { signal, thread })
    }
}

impl Drop for Timer<'_> {
    fn drop(&mut self) {
        self.signal.stopping.store(true, Ordering::Release);
        let _ = self.signal.acknowledge();
        let _ = join(&self.thread);
    }
}
