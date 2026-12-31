//! Public boot events. Callers must supply only replay-safe fields. Fatal and
//! private diagnostics continue to use the console and emergency serial paths.
use crate::{
    arch, clock,
    sync::Lock,
    task::{self, Task, WakeBatch},
    threads::WaitQueue,
    vfs::Sleeping,
};
use core::fmt::{self, Write};

#[derive(Clone, Copy)]
struct Text<const N: usize> {
    bytes: [u8; N],
    len: usize,
}
impl<const N: usize> Text<N> {
    const EMPTY: Self = Self {
        bytes: [0; N],
        len: 0,
    };
}
impl<const N: usize> Write for Text<N> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for b in s.bytes() {
            if self.len == N {
                return Err(fmt::Error);
            }
            self.bytes[self.len] = if b.is_ascii_graphic() || b == b' ' {
                b
            } else {
                b'?'
            };
            self.len += 1;
        }
        Ok(())
    }
}
#[derive(Clone, Copy)]
struct Record {
    ns: u64,
    message: Text<512>,
}
const SLOTS: usize = (1024 * 1024) / size_of::<Record>();
struct Ring {
    end: u64,
    last_ns: u64,
    readers: WaitQueue,
    records: [Record; SLOTS],
}
impl Ring {
    fn oldest(&self) -> u64 {
        self.end.saturating_sub(SLOTS as u64)
    }
}
static RING: Lock<Ring> = Lock::new(Ring {
    end: 0,
    last_ns: 0,
    readers: WaitQueue::new(),
    records: [Record {
        ns: 0,
        message: Text::EMPTY,
    }; SLOTS],
});

pub fn event(args: fmt::Arguments<'_>) {
    let mut message = Text::<512>::EMPTY;
    if message.write_fmt(args).is_err() {
        message.bytes[509..].copy_from_slice(b"...");
    }
    let mut ring = RING.lock();
    // monotonic_ns uses only bounded, non-logging hardware clock paths.
    let Some(next) = ring.end.checked_add(1) else {
        return;
    };
    // Before the shared clock is available, records share timestamp zero.
    // A later clock error retains the last timestamp and insertion order.
    let ns = clock::monotonic_ns().unwrap_or(ring.last_ns);
    ring.last_ns = ns;
    let slot = (ring.end % SLOTS as u64) as usize;
    ring.records[slot] = Record { ns, message };
    ring.end = next;
    let waiting = ring.readers.len();
    drop(ring);

    // Claim one waiter per short critical section. A reader that joins after
    // publication either sees the record or has already consumed it.
    for _ in 0..waiting {
        let flags = arch::disable();
        let mut wake = WakeBatch::new();
        let mut ring = RING.lock();
        let reader = ring.readers.pop();
        if !reader.is_null() {
            wake.wake(reader);
        }
        drop(ring);
        wake.publish();
        arch::restore(flags);
        if reader.is_null() {
            break;
        }
    }
}

/// Retain a replay-safe diagnostic and report it on the live boot console.
/// The console write is outside the ring lock.
pub(crate) fn report(args: fmt::Arguments<'_>) {
    event(args);
    crate::log!("{}\n", args);
}

/// Public kernel diagnostics. Keep private fields on the live console path.
macro_rules! public {
    ($($t:tt)*) => { $crate::klog::report(format_args!($($t)*)) };
}
pub(crate) use public;

pub struct Reader(Sleeping<Cursor>);
struct Cursor {
    next: u64,
    snapshot_end: Option<u64>,
    staged: Text<544>,
    delivered: usize,
}
impl Reader {
    /// Open an independent cursor at the oldest retained record. A follower
    /// reads the same sequence across the end that existed at open time.
    pub fn open(follow: bool) -> Self {
        let ring = RING.lock();
        Self(Sleeping::new(Cursor {
            next: ring.oldest(),
            snapshot_end: (!follow).then_some(ring.end),
            staged: Text::EMPTY,
            delivered: 0,
        }))
    }
    pub fn read(&self, caller: &Task, address: u64, len: usize) -> Result<u64, i64> {
        if len == 0 {
            return Ok(0);
        }
        let mut cursor = loop {
            let mut cursor = self.0.lock().map_err(crate::filesystem::errno)?;
            if caller.cancellation_requested() {
                return Err(-125);
            }
            if cursor.delivered < cursor.staged.len {
                break cursor;
            }
            let ring = RING.lock();
            let end = cursor.snapshot_end.unwrap_or(ring.end);
            if cursor.next < ring.oldest().min(end) {
                cursor.next = ring.oldest().min(end);
                return Err(-75);
            }
            if cursor.next == end {
                if cursor.snapshot_end.is_some() {
                    return Ok(0);
                }
                drop(ring);
                let next = cursor.next;
                drop(cursor);
                wait_for_record(next);
                continue;
            }
            let record = ring.records[(cursor.next % SLOTS as u64) as usize];
            drop(ring);
            cursor.staged.len = 0;
            write!(
                cursor.staged,
                "[{:5}.{:06}] ",
                record.ns / 1_000_000_000,
                record.ns / 1000 % 1_000_000
            )
            .expect("bounded timestamp");
            let start = cursor.staged.len;
            let end = start + record.message.len;
            cursor.staged.bytes[start..end]
                .copy_from_slice(&record.message.bytes[..record.message.len]);
            cursor.staged.bytes[end] = b'\n';
            cursor.staged.len = end + 1;
            cursor.delivered = 0;
            cursor.next += 1;
            break cursor;
        };
        let n = len.min(cursor.staged.len - cursor.delivered);
        let vm = caller.space.resident().map_err(|_| -125)?;
        #[cfg(feature = "block-tests")]
        if fixture::cancelled(caller.id) {
            task::cancel(task::current());
        }
        if caller.cancellation_requested() {
            return Err(-125);
        }
        vm.writable(address, n as u64).map_err(|_| -14)?;
        vm.write(
            address,
            &cursor.staged.bytes[cursor.delivered..cursor.delivered + n],
        )
        .expect("validated resident output");
        cursor.delivered += n;
        Ok(n as u64)
    }
}

/// A follower waits without its shared cursor lock. Recheck ring publication
/// after dropping the cursor and recheck the cursor after any wake.
fn wait_for_record(next: u64) {
    let current = task::current();
    let flags = arch::disable();
    let mut ring = RING.lock();
    if ring.end != next {
        drop(ring);
        arch::restore(flags);
        return;
    }
    task::prepare_park(current);
    ring.readers.push(current);
    drop(ring);
    task::park_job_boundary(flags);
    RING.lock().readers.remove(current);
}

#[cfg(feature = "block-tests")]
pub mod fixture {
    use core::sync::atomic::{AtomicU64, Ordering};
    static CANCEL: AtomicU64 = AtomicU64::new(0);
    pub fn cancelled(id: u64) -> bool {
        CANCEL
            .compare_exchange(id, 0, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
    }
    /// Qualification accepts numeric fields only. Gate is absent in normal images.
    pub fn control(task: &crate::task::Task, op: u64, lane: u64, number: u64) -> u64 {
        match op {
            0 => super::SLOTS as u64,
            1 => {
                super::event(format_args!("writer {} record {} end", lane, number));
                0
            }
            2 => {
                CANCEL.store(task.id, Ordering::Release);
                0
            }
            3 => super::RING.lock().readers.len() as u64,
            4 => {
                let flags = crate::arch::disable();
                let mut wake = crate::task::WakeBatch::new();
                let mut ring = super::RING.lock();
                let reader = ring.readers.pop();
                if !reader.is_null() {
                    crate::task::cancel(reader);
                    wake.wake(reader);
                }
                drop(ring);
                wake.publish();
                crate::arch::restore(flags);
                u64::from(!reader.is_null())
            }
            _ => (-22i64) as u64,
        }
    }
}
