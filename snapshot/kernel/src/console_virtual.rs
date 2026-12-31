//! Private userspace-presented console backend. The session lock owns geometry,
//! the input producer and the foreground member list. The output FIFO has its
//! own short condition lock; neither copying caller memory nor parking a writer
//! holds the session lock.
use crate::{
    arch,
    fs_ref::Strong,
    heap::Allocation,
    input,
    ipc::Condition,
    task::{self, Task, WakeBatch},
    threads::WaitQueue,
};

// 4 KiB of queued payload per session. Backpressure keeps a fast writer from
// allocating unbounded kernel memory while the graphical client is busy.
const SLOTS: usize = 16;
pub const CHUNK: usize = 256;
pub const DRAIN_RESET: u64 = CHUNK as u64 + 1;
const _: () = assert!(SLOTS < u32::BITS as usize);
pub struct Output(Condition<Fifo>);
struct Fifo {
    bytes: Allocation,
    lengths: [u16; SLOTS],
    head: usize,
    len: usize,
    // Bit i marks a reset immediately before record i (or after the tail
    // for i == len). At most one reset is needed per gap: reset is idempotent
    // and cannot change visible cells or cursor position.
    resets: u32,
    closed: bool,
    draining: bool,
    writers: WaitQueue,
    readers: WaitQueue,
}
impl Fifo {
    fn is_empty(&self) -> bool {
        self.len == 0 && self.resets == 0
    }
}

impl Output {
    pub fn new() -> Result<Self, i64> {
        Ok(Self(Condition::new(
            Fifo {
                bytes: Allocation::new(SLOTS * CHUNK, 8).map_err(|_| -12)?,
                lengths: [0; SLOTS],
                head: 0,
                len: 0,
                resets: 0,
                closed: false,
                draining: false,
                writers: WaitQueue::new(),
                readers: WaitQueue::new(),
            },
            true,
        )))
    }

    // Empty records are ordered clear/home requests, not byte writes.
    pub fn push(&self, bytes: &[u8]) -> Result<u64, i64> {
        let current = task::current();
        loop {
            let flags = arch::disable();
            let mut fifo = self.0.lock();
            if fifo.closed || !task::grant(current, || {}) {
                let error = if fifo.closed { -13 } else { -125 };
                drop(fifo);
                arch::restore(flags);
                return Err(error);
            }
            if fifo.len < SLOTS {
                let was_empty = fifo.is_empty();
                let granted = task::grant(current, || {
                    let index = (fifo.head + fifo.len) % SLOTS;
                    let start = index * CHUNK;
                    fifo.lengths[index] = bytes.len() as u16;
                    fifo.bytes.as_mut_slice()[start..start + bytes.len()].copy_from_slice(bytes);
                    fifo.len += 1;
                });
                let mut wakes = WakeBatch::new();
                if granted && was_empty {
                    fifo.readers.wake_each(&mut wakes);
                }
                drop(fifo);
                wakes.publish();
                arch::restore(flags);
                return if granted {
                    Ok(bytes.len() as u64)
                } else {
                    Err(-125)
                };
            }
            task::prepare_park(current);
            fifo.writers.push(current);
            drop(fifo);
            task::park_job_boundary(flags);
            self.0.lock().writers.remove(current);
        }
    }

    /// Queue a presentation reset before activating the next foreground
    /// owner. This must never park under the session lock, even with a full
    /// FIFO. The same condition lock orders it against ordinary output.
    pub fn reset_presentation(&self) {
        let flags = arch::disable();
        let mut wakes = WakeBatch::new();
        let mut fifo = self.0.lock();
        if !fifo.closed {
            let was_empty = fifo.is_empty();
            fifo.resets |= 1 << fifo.len;
            if was_empty {
                fifo.readers.wake_each(&mut wakes);
            }
        }
        drop(fifo);
        wakes.publish();
        arch::restore(flags);
    }

    /// Observe readiness without reserving or consuming the next output record.
    pub fn wait(&self) -> Result<u64, i64> {
        let current = task::current();
        loop {
            let flags = arch::disable();
            let mut fifo = self.0.lock();
            let ready = if fifo.closed {
                Some(Err(-13))
            } else if !task::grant(current, || {}) {
                Some(Err(-125))
            } else if !fifo.is_empty() {
                Some(Ok(0))
            } else {
                None
            };
            if let Some(result) = ready {
                drop(fifo);
                arch::restore(flags);
                return result;
            }
            task::prepare_park(current);
            fifo.readers.push(current);
            drop(fifo);
            task::park_job_boundary(flags);
            self.0.lock().readers.remove(current);
        }
    }

    pub fn drain(&self, task: &Task, address: u64) -> Result<u64, i64> {
        let vm = task.space.resident().map_err(|_| -125)?;
        vm.writable(address, CHUNK as u64).map_err(|_| -14)?;
        let mut bytes = [0; CHUNK];
        let (len, reset) = {
            let mut fifo = self.0.lock();
            if fifo.closed {
                return Err(-13);
            }
            if fifo.is_empty() || fifo.draining {
                return Err(-11);
            }
            fifo.draining = true;
            let reset = fifo.resets & 1 != 0;
            if reset {
                (0, true)
            } else {
                let len = usize::from(fifo.lengths[fifo.head]);
                let start = fifo.head * CHUNK;
                bytes[..len].copy_from_slice(&fifo.bytes.as_slice()[start..start + len]);
                (len, false)
            }
        };
        vm.write(address, &bytes[..len])
            .expect("resident writable console output");
        drop(vm);
        let flags = arch::disable();
        let mut wakes = WakeBatch::new();
        let mut fifo = self.0.lock();
        fifo.draining = false;
        let result = if fifo.closed {
            Err(-13)
        } else if task::grant(task::current(), || {
            if reset {
                fifo.resets &= !1;
            } else {
                fifo.head = (fifo.head + 1) % SLOTS;
                fifo.len -= 1;
                fifo.resets >>= 1;
            }
        }) {
            // Grant has released the drainer's park lock. The FIFO lock still
            // pins the writers while wake collection takes their park locks.
            if reset {
                Ok(DRAIN_RESET)
            } else {
                fifo.writers.wake_each(&mut wakes);
                Ok(len as u64)
            }
        } else {
            Err(-125)
        };
        drop(fifo);
        wakes.publish();
        arch::restore(flags);
        result
    }

    pub fn close(&self) {
        let flags = arch::disable();
        let mut wakes = WakeBatch::new();
        let mut fifo = self.0.lock();
        fifo.closed = true;
        fifo.writers.wake_each(&mut wakes);
        fifo.readers.wake_each(&mut wakes);
        drop(fifo);
        wakes.publish();
        arch::restore(flags);
    }
}

pub struct Backend {
    pub keyboard: Strong<input::Source>,
    pub columns: u64,
    pub rows: u64,
    pub features: u64,
    pub lock_flags: u32,
}

fn input_error(error: gultall_core::Error) -> i64 {
    match error {
        gultall_core::Error::Unsupported => -75,
        gultall_core::Error::Invalid => -22,
        _ => -5,
    }
}

impl Backend {
    pub fn geometry(geometry: u64) -> Result<(u64, u64), i64> {
        let columns = geometry as u32;
        let rows = (geometry >> 32) as u32;
        if columns == 0 || rows == 0 {
            return Err(-22);
        }
        Ok((u64::from(columns), u64::from(rows)))
    }

    pub fn resize(&mut self, geometry: u64) -> Result<(), i64> {
        let next = Self::geometry(geometry)?;
        if next != (self.columns, self.rows) {
            // The session lock makes the new dimensions visible to readers
            // awakened by this empty input report.
            self.keyboard
                .report_with_flags(&[(0, 0, 0)], None, self.lock_flags)
                .map_err(input_error)?;
            (self.columns, self.rows) = next;
        }
        Ok(())
    }

    pub fn key(&self, event: u64) -> Result<(), i64> {
        let code = event as u32;
        let value = event >> 32;
        if code >= (input::KEY_BYTES * 8) as u32 || value > 2 {
            return Err(-22);
        }
        self.keyboard
            .report_with_flags(
                &[(1, code as u16, value as i32), (0, 0, 0)],
                None,
                self.lock_flags,
            )
            .map_err(input_error)
    }

    /// The host owns lock policy. This sets metadata for subsequent reports
    /// and has no effect on held keys, leases, routing, or physical indicators.
    pub fn set_locks(&mut self, mask: u64) -> Result<(), i64> {
        if mask & !3 != 0 {
            return Err(-22);
        }
        self.lock_flags = input::LOCK_STATE | mask as u32;
        Ok(())
    }

    // The session lock excludes injection while we release held keys. Release
    // reports preserve the active editor and its already accepted input.
    pub fn reset_keys(&self) -> Result<(), i64> {
        let keys = self.keyboard.state.cleanup().keys;
        let mut report = [(0, 0, 0); input::CAPACITY];
        let mut count = 0;
        for (i, byte) in keys.into_iter().enumerate() {
            for bit in 0..8 {
                if byte & (1 << bit) != 0 {
                    report[count] = (1, (8 * i + bit) as u16, 0);
                    count += 1;
                    if count == report.len() - 1 {
                        self.keyboard
                            .report_with_flags(&report, None, self.lock_flags)
                            .map_err(input_error)?;
                        count = 0;
                    }
                }
            }
        }
        if count != 0 {
            report[count] = (0, 0, 0);
            self.keyboard
                .report_with_flags(&report[..=count], None, self.lock_flags)
                .map_err(input_error)?;
        }
        Ok(())
    }
}
