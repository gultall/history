//! Opt-in phase attribution for the single-threaded M46c benchmark.
use crate::{process::now, task};
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

static TOTALS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static RUNS: AtomicU64 = AtomicU64::new(0);

pub(super) struct Sample {
    begin: u64,
    tables: u64,
    publish: u64,
    zero: u64,
}

impl Sample {
    pub(super) fn new(length: u64) -> Self {
        let task = task::current();
        // SAFETY: the current continuation pins its immutable process name.
        let measured = !task.is_null()
            && unsafe { (&*task).space.observation.name.bytes() } == b"m46c_vm"
            && length == 1024 * 1024;
        Self {
            begin: if measured { now() } else { 0 },
            tables: 0,
            publish: 0,
            zero: 0,
        }
    }

    pub(super) fn time(&self) -> u64 {
        if self.begin == 0 { 0 } else { now() }
    }

    pub(super) fn zeroing(&mut self, begin: u64) {
        self.zero += self.time() - begin;
    }

    pub(super) fn start_tables(&mut self) {
        self.tables = self.time();
    }

    pub(super) fn start_publish(&mut self) {
        self.publish = self.time();
    }

    pub(super) fn finish(self) {
        if self.begin == 0 {
            return;
        }
        let stages = [
            self.tables - self.begin - self.zero,
            self.zero,
            self.publish - self.tables,
            now() - self.publish,
        ];
        for (total, elapsed) in TOTALS.iter().zip(stages) {
            total.fetch_add(elapsed, Relaxed);
        }
        if RUNS.fetch_add(1, Relaxed) % 1024 == 1023 {
            let [fund, zero, tables, publish] =
                TOTALS.each_ref().map(|total| total.swap(0, Relaxed));
            crate::log!(
                "M46C VM PROFILE fund={fund} zero={zero} tables={tables} publish={publish}\n"
            );
        }
    }
}
