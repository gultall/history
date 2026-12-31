//! Coherent bounded snapshots of the two monotonically increasing classes
//! of CPU activity samples. Only the owning CPU (with interrupts masked)
//! writes these counters, either on periodic timer ticks or on idle/running
//! transitions when deadline timers suppress idle ticks.
use core::sync::atomic::{AtomicU64, Ordering, fence};

pub(crate) const SAMPLE_PERIOD_NS: u64 = 10_000_000;
const NOT_IDLE: u64 = u64::MAX;

pub(crate) struct Samples {
    seq: AtomicU64,
    busy: AtomicU64,
    idle: AtomicU64,
    idle_rem_ns: AtomicU64,
    idle_since_ns: AtomicU64,
}

impl Samples {
    pub(crate) const fn new() -> Self {
        Self {
            seq: AtomicU64::new(0),
            busy: AtomicU64::new(0),
            idle: AtomicU64::new(0),
            idle_rem_ns: AtomicU64::new(0),
            idle_since_ns: AtomicU64::new(NOT_IDLE),
        }
    }

    pub(crate) fn tick(&self, busy: bool) {
        let s = self.seq.load(Ordering::Relaxed);
        self.seq.store(s.wrapping_add(1), Ordering::Release);
        fence(Ordering::SeqCst);
        let counter = if busy { &self.busy } else { &self.idle };
        // The owning CPU is the sole writer with IRQs masked and cannot reenter.
        // Saturation preserves monotonicity and makes an exhausted sample unavailable.
        counter.store(
            counter.load(Ordering::Relaxed).saturating_add(1),
            Ordering::Relaxed,
        );
        self.seq.store(s.wrapping_add(2), Ordering::Release);
    }

    /// Begin accounting an uninterrupted idle interval when deadline timers
    /// suppress idle ticks. No-op if the CPU is already in an idle interval.
    pub(crate) fn enter_idle(&self, now: impl FnOnce() -> u64) {
        if self.idle_since_ns.load(Ordering::Relaxed) != NOT_IDLE {
            return;
        }
        let s = self.seq.load(Ordering::Relaxed);
        self.seq.store(s.wrapping_add(1), Ordering::Release);
        fence(Ordering::SeqCst);
        let start = now().min(NOT_IDLE - 1);
        self.idle_since_ns.store(start, Ordering::Relaxed);
        self.seq.store(s.wrapping_add(2), Ordering::Release);
    }

    /// Commit elapsed idle time upon returning to a runnable task. Preserves
    /// sub-sample remainders so repeated short idle periods are not lost.
    pub(crate) fn exit_idle(&self, now: impl FnOnce() -> u64) {
        let since = self.idle_since_ns.load(Ordering::Relaxed);
        if since == NOT_IDLE {
            return;
        }
        let s = self.seq.load(Ordering::Relaxed);
        self.seq.store(s.wrapping_add(1), Ordering::Release);
        fence(Ordering::SeqCst);
        let elapsed = now().saturating_sub(since);
        let total_ns = u128::from(self.idle_rem_ns.load(Ordering::Relaxed)) + u128::from(elapsed);
        let added = u64::try_from(total_ns / u128::from(SAMPLE_PERIOD_NS)).unwrap_or(u64::MAX);
        let new_rem = (total_ns % u128::from(SAMPLE_PERIOD_NS)) as u64;
        self.idle.store(
            self.idle.load(Ordering::Relaxed).saturating_add(added),
            Ordering::Relaxed,
        );
        self.idle_rem_ns.store(new_rem, Ordering::Relaxed);
        self.idle_since_ns.store(NOT_IDLE, Ordering::Relaxed);
        self.seq.store(s.wrapping_add(2), Ordering::Release);
    }

    pub(crate) fn read(&self, now: impl FnOnce() -> u64) -> Option<(u64, u64)> {
        // Sample the shared monotonic clock before reading the sequence counter
        // so the reader's seqlock window contains only atomic loads and never
        // races with a writer's clock read. Because writers sample `now()` only
        // after marking `seq` odd, `now_read <= now_exit` holds for any
        // subsequent `exit_idle`, preserving monotonicity across reads.
        let now_ns = (self.idle_since_ns.load(Ordering::Relaxed) != NOT_IDLE).then(now);
        snapshot(|| {
            let mut s1 = self.seq.load(Ordering::Acquire);
            for _ in 0..10_000 {
                if s1 & 1 == 0 {
                    break;
                }
                core::hint::spin_loop();
                s1 = self.seq.load(Ordering::Acquire);
            }
            if s1 & 1 != 0 {
                return None;
            }
            let busy = self.busy.load(Ordering::Relaxed);
            let idle = self.idle.load(Ordering::Relaxed);
            let idle_rem = self.idle_rem_ns.load(Ordering::Relaxed);
            let idle_since = self.idle_since_ns.load(Ordering::Relaxed);
            fence(Ordering::SeqCst);
            let s2 = self.seq.load(Ordering::Relaxed);
            if s1 != s2 {
                return None;
            }
            let extra_idle = if idle_since != NOT_IDLE {
                let elapsed = now_ns.unwrap_or(0).saturating_sub(idle_since);
                let total_ns = u128::from(idle_rem) + u128::from(elapsed);
                u64::try_from(total_ns / u128::from(SAMPLE_PERIOD_NS)).unwrap_or(u64::MAX)
            } else {
                0
            };
            Some((busy, idle, extra_idle))
        })
    }
}

fn snapshot(mut attempt: impl FnMut() -> Option<(u64, u64, u64)>) -> Option<(u64, u64)> {
    for _ in 0..3 {
        if let Some((active, inactive, extra_inactive)) = attempt() {
            let idle = inactive.checked_add(extra_inactive)?;
            let total = active.checked_add(idle)?;
            return (total != u64::MAX).then_some((total, active));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;

    #[test]
    fn counts_both_classes() {
        let samples = Samples::new();
        assert_eq!(samples.read(|| 0), Some((0, 0)));
        samples.tick(true);
        samples.tick(false);
        samples.tick(false);
        assert_eq!(samples.read(|| 0), Some((3, 1)));
    }

    #[test]
    fn accounts_idle_periods_on_read_and_transition() {
        let samples = Samples::new();
        samples.tick(true);
        samples.enter_idle(|| 100_000_000);
        // Re-entering idle while already idle keeps the original start time.
        samples.enter_idle(|| 150_000_000);
        // Live read while idle includes elapsed idle periods.
        assert_eq!(samples.read(|| 135_000_000), Some((4, 1)));
        // Exiting idle commits samples and retains the 5 ms remainder.
        samples.exit_idle(|| 135_000_000);
        assert_eq!(samples.read(|| 200_000_000), Some((4, 1)));
        // A second short idle period (6 ms) combines with the 5 ms remainder -> +1 sample, 1 ms rem.
        samples.enter_idle(|| 200_000_000);
        samples.exit_idle(|| 206_000_000);
        assert_eq!(samples.read(|| 300_000_000), Some((5, 1)));
    }

    #[test]
    fn idle_accounting_is_monotonic_across_live_read_and_exit() {
        let samples = Samples::new();
        samples.enter_idle(|| 1_000_000_000);
        let mut prev = (0, 0);
        for t in (1_000_000_000..=1_100_000_000).step_by(3_000_000) {
            let cur = samples.read(|| t).unwrap();
            assert!(cur.0 >= prev.0 && cur.1 == 0);
            prev = cur;
        }
        samples.exit_idle(|| 1_100_000_000);
        let after = samples.read(|| 1_200_000_000).unwrap();
        assert!(after.0 >= prev.0 && after.0 == 10 && after.1 == 0);
    }

    #[test]
    fn retries_a_changed_sample_and_returns_the_coherent_pair() {
        let reads = Cell::new(0);
        let result = snapshot(|| {
            let n = reads.get() + 1;
            reads.set(n);
            if n == 1 { None } else { Some((2, 5, 0)) }
        });
        assert_eq!(result, Some((7, 2)));
        assert_eq!(reads.get(), 2);
    }

    #[test]
    fn reports_unavailable_after_three_interrupted_attempts_or_exhaustion() {
        let reads = Cell::new(0);
        let result = snapshot(|| {
            reads.set(reads.get() + 1);
            None
        });
        assert_eq!(result, None);
        assert_eq!(reads.get(), 3);
        assert_eq!(snapshot(|| Some((u64::MAX - 1, 1, 0))), None);
        assert_eq!(snapshot(|| Some((u64::MAX, 1, 0))), None);
        assert_eq!(snapshot(|| Some((0, u64::MAX - 1, 1))), None);
    }
}
