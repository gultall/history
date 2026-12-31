//! Private futex queues. VM pin -> bucket -> task park is the registration
//! order. A suspended waiter owns no VM pin. Addresses are process-local keys.
use crate::{
    arch, process,
    sync::Lock,
    task::{self, Task, WakeBatch},
    threads::WaitQueue,
};
use core::sync::atomic::Ordering;

// Buckets divide contention. Waiters are linked in their existing task slots.
const BUCKETS: usize = 16;

pub(crate) struct Futexes([Lock<WaitQueue>; BUCKETS]);

impl Futexes {
    pub(crate) const fn new() -> Self {
        Self([const { Lock::new(WaitQueue::new()) }; BUCKETS])
    }

    fn bucket(&self, address: u64) -> &Lock<WaitQueue> {
        &self.0[((address >> 2) ^ (address >> 12)) as usize % BUCKETS]
    }
}

pub(crate) fn syscall(t: &Task, descriptor: u64) -> Result<u64, i64> {
    let [_, version, operation, address, value, deadline] =
        crate::filesystem::read_descriptor(t, descriptor)?;
    if version != 1 || address & 3 != 0 {
        return Err(-22);
    }
    let value = u32::try_from(value).map_err(|_| -22)?;
    gultall_core::user_range(address, 4).map_err(|_| -14)?;
    if t.cancellation_requested() {
        return Err(-125);
    }
    let bucket = t.space.futexes.bucket(address);
    match operation {
        0 => wait(
            t,
            bucket,
            address,
            value,
            (deadline != u64::MAX).then_some(deadline),
        ),
        1 if deadline == 0 => {
            let flags = arch::disable();
            let mut wakes = WakeBatch::new();
            let count = bucket.lock().wake_matching(&mut wakes, value, |waiter| {
                waiter.futex_address.load(Ordering::Relaxed) == address
            });
            wakes.publish();
            arch::restore(flags);
            Ok(u64::from(count))
        }
        _ => Err(-22),
    }
}

fn wait(
    t: &Task,
    bucket: &Lock<WaitQueue>,
    address: u64,
    expected: u32,
    deadline: Option<u64>,
) -> Result<u64, i64> {
    process::with_deadline(t, deadline, || {
        let vm = t.space.resident().map_err(|_| -125)?;
        let word = vm
            .futex_word(address)
            .map_err(crate::filesystem::copy_error)?;
        let owner = task::current();
        let flags = arch::disable();
        {
            let mut waiters = bucket.lock();
            let failure = if word.load() != expected {
                Some(-11)
            } else if deadline.is_some_and(|end| process::now() >= end) {
                Some(-110)
            } else {
                None
            };
            if let Some(error) = failure {
                drop(waiters);
                arch::restore(flags);
                return Err(error);
            }
            t.futex_address.store(address, Ordering::Relaxed);
            waiters.push(owner);
            task::prepare_park(owner);
        }
        drop(vm);
        // The timer may have expired between the condition check and prepare.
        if deadline.is_some_and(|end| process::now() >= end) {
            let mut wakes = WakeBatch::new();
            wakes.wake(owner);
            wakes.publish();
        }
        task::park_job_boundary(flags);
        let queued = {
            let mut waiters = bucket.lock();
            // SAFETY: this continuation owns its protocol slot. The bucket
            // protects its membership bit until a wake or this removal wins.
            let linked = unsafe { *t.wait.linked.get() };
            waiters.remove(owner);
            linked
        };
        if t.cancellation_requested() {
            Err(-125)
        } else if queued && deadline.is_some_and(|end| process::now() >= end) {
            Err(-110)
        } else {
            Ok(0)
        }
    })
}
