//! Opt-in guest qualification on explicitly identified disposable namespaces.
use crate::{
    arch,
    block::{Device, WriteError},
    clock, nvme,
    process::StoragePoll,
    task,
};
use core::sync::atomic::{AtomicUsize, Ordering};
use gultall_core::{PAGE, block::BlockError};

const WORKERS: usize = 12;
const STALLED_WORKERS: usize = 4;
const OPERATIONS: usize = 256;
const FIRST: u64 = 2048;
const PAGE_BYTES: usize = PAGE as usize;

static FINISHED: AtomicUsize = AtomicUsize::new(0);
static START: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy)]
enum Scenario {
    Write,
    Read,
    Rejected,
    Stalled,
    Flush,
}

impl Scenario {
    fn serial(self) -> &'static [u8] {
        match self {
            Self::Write | Self::Read => b"M45F-BENCH",
            Self::Rejected => b"M45F-REJECT",
            Self::Stalled => b"M45F-TIMEOUT",
            Self::Flush => b"M45F-FLUSH",
        }
    }
}

fn fixture(serial: &[u8]) -> Option<&'static nvme::Disk> {
    let mut matches = nvme::disks().filter(|disk| disk.serial.trim_ascii_end() == serial);
    let disk = matches.next()?;
    assert!(matches.next().is_none());
    assert_eq!(disk.geometry().logical_size, 512);
    assert!(disk.geometry().blocks >= FIRST + (WORKERS * OPERATIONS * PAGE_BYTES / 512) as u64);
    Some(disk)
}

fn pause() {
    StoragePoll::park(clock::monotonic_ns().unwrap() + 100_000, true);
}

fn wait_for(count: &AtomicUsize, expected: usize) {
    while count.load(Ordering::Acquire) < expected {
        pause();
    }
}

fn start_workers(scenario: Scenario, workers: usize) -> u64 {
    FINISHED.store(0, Ordering::Relaxed);
    START.store(0, Ordering::Relaxed);
    let cpus = arch::CPU_COUNT.load(Ordering::Acquire) as usize;
    for index in 0..workers {
        let argument = (scenario as u64) << 32 | index as u64;
        let worker = task::construct_worker_with_argument(run_worker as *const () as u64, argument)
            .expect("NVMe worker");
        // SAFETY: this new worker is private and owns its integer argument.
        unsafe { task::publish_performance_worker(worker, index % cpus) };
    }
    let start = clock::monotonic_ns().unwrap();
    START.store(1, Ordering::Release);
    start
}

fn run_workers(scenario: Scenario, workers: usize) -> u64 {
    let start = start_workers(scenario, workers);
    wait_for(&FINISHED, workers);
    clock::monotonic_ns().unwrap() - start
}

extern "C" fn run_worker(argument: u64) -> ! {
    let scenario = match argument >> 32 {
        0 => Scenario::Write,
        1 => Scenario::Read,
        2 => Scenario::Rejected,
        3 => Scenario::Stalled,
        4 => Scenario::Flush,
        _ => unreachable!(),
    };
    let worker = argument as u32 as usize;
    let disk = fixture(scenario.serial()).unwrap();
    wait_for(&START, 1);
    let mut page = [0; PAGE_BYTES];
    let first = FIRST + (worker * OPERATIONS * PAGE_BYTES / 512) as u64;
    match scenario {
        Scenario::Write | Scenario::Read => {
            for operation in 0..OPERATIONS {
                let lba = first + (operation * PAGE_BYTES / 512) as u64;
                let pattern = (worker * OPERATIONS + operation) as u64;
                if matches!(scenario, Scenario::Write) {
                    for (index, word) in page.as_chunks_mut::<8>().0.iter_mut().enumerate() {
                        word.copy_from_slice(&(pattern ^ !(index as u64)).to_le_bytes());
                    }
                    disk.write(lba, &page).expect("NVMe benchmark write");
                } else {
                    disk.read(lba, &mut page).expect("NVMe benchmark read");
                    assert!(
                        page.as_chunks::<8>()
                            .0
                            .iter()
                            .enumerate()
                            .all(|(index, word)| {
                                *word == (pattern ^ !(index as u64)).to_le_bytes()
                            }),
                        "misdirected or corrupted NVMe read"
                    );
                }
            }
        }
        Scenario::Rejected => {
            let result = disk.read(first, &mut page);
            if worker == 0 {
                assert_eq!(result, Err(BlockError::Io));
                disk.read(first, &mut page)
                    .expect("NVMe retry after command rejection");
            } else {
                result.expect("unrelated NVMe read after command rejection");
            }
        }
        Scenario::Stalled => {
            // Each QEMU blkdebug breakpoint holds one submission. Leave time
            // for the harness to arm the next before this worker issues it.
            let deadline = clock::monotonic_ns().unwrap() + 250_000_000 * worker as u64;
            while clock::monotonic_ns().unwrap() < deadline {
                pause();
            }
            assert_eq!(disk.read(first, &mut page), Err(BlockError::DeviceLost));
        }
        Scenario::Flush => {
            page.fill(0x3b);
            disk.write(first, &page)
                .expect("write spanning flush admission");
        }
    }
    FINISHED.fetch_add(1, Ordering::Release);
    task::finish_worker()
}

pub(crate) fn run() {
    if let Some(disk) = fixture(Scenario::Write.serial()) {
        let write_ns = run_workers(Scenario::Write, WORKERS);
        disk.flush().expect("NVMe benchmark flush");
        let read_ns = run_workers(Scenario::Read, WORKERS);
        crate::klog::public!(
            "M45f benchmark PASS bytes={} workers={WORKERS} write_ns={write_ns} read_ns={read_ns}",
            WORKERS * OPERATIONS * PAGE_BYTES
        );
    }
    if let Some(disk) = fixture(Scenario::Rejected.serial()) {
        run_workers(Scenario::Rejected, WORKERS);
        disk.flush().expect("NVMe flush after command rejection");
        crate::klog::public!("M45f isolated command rejection PASS");
    }
    if let Some(disk) = fixture(Scenario::Flush.serial()) {
        crate::klog::public!("M45f waiting to submit held write");
        pause_for(2_000_000_000);
        start_workers(Scenario::Flush, 1);
        pause_for(250_000_000);
        disk.flush().expect("flush across an outstanding write");
        wait_for(&FINISHED, 1);
        let mut page = [0; PAGE_BYTES];
        disk.read(FIRST, &mut page)
            .expect("read after overlapping flush");
        assert!(page.iter().all(|byte| *byte == 0x3b));
        crate::klog::public!("M45f flush across an outstanding write PASS");
    }
    if let Some(disk) = fixture(Scenario::Stalled.serial()) {
        crate::klog::public!("M45f waiting to submit stalled reads");
        pause_for(2_000_000_000);
        run_workers(Scenario::Stalled, STALLED_WORKERS);
        assert_eq!(disk.read(FIRST, &mut [0; 512]), Err(BlockError::DeviceLost));
        let witness = fixture(b"M45F-WITNESS").expect("second NVMe controller");
        witness
            .read(FIRST, &mut [0; 512])
            .expect("other controller after timeout");
        crate::klog::public!("M45f timeout retirement and surviving controller PASS");
    }
    backing_write_stall();
}

fn backing_write_stall() {
    const MARKER: &[u8] = b"GULTALL M45G DISPOSABLE NVME STALL FIXTURE";
    const BLOCKS: u64 = (64 << 20) / 512;
    let mut marker_sector = [0; 512];
    marker_sector[..MARKER.len()].copy_from_slice(MARKER);
    let mut probes = nvme::disks().filter(|disk| {
        let geometry = disk.geometry();
        if geometry.logical_size != 512 || geometry.blocks != BLOCKS {
            return false;
        }
        let mut sector = [0; 512];
        disk.read(FIRST, &mut sector).is_ok() && sector == marker_sector
    });
    let Some(probe) = probes.next() else {
        return;
    };
    assert!(probes.next().is_none(), "ambiguous NVMe stall fixture");
    let witness = nvme::disks()
        .find(|disk| disk.function.0 != probe.function.0)
        .expect("independent NVMe controller");
    let mut before = [0; 512];
    witness.read(1, &mut before).expect("baseline NVMe read");

    crate::klog::public!("M45g submitting backing-stalled NVMe write");
    let data = [0x3b; PAGE_BYTES];
    let lba = FIRST + PAGE / 512;
    let start = clock::monotonic_ns().unwrap();
    assert_eq!(
        probe.write(lba, &data),
        Err(WriteError::MayHaveWritten(BlockError::DeviceLost))
    );
    let elapsed = clock::monotonic_ns().unwrap() - start;
    assert!(elapsed >= 5_000_000_000, "write failed before its deadline");
    assert_eq!(
        probe.write(lba + PAGE / 512, &data),
        Err(WriteError::NotSubmitted(BlockError::DeviceLost))
    );
    assert_eq!(
        probe.function.word(4) & 4,
        0,
        "bus mastering still enabled after isolation"
    );
    let mut after = [0; 512];
    witness
        .read(1, &mut after)
        .expect("NVMe read after timeout");
    assert_eq!(before, after);
    crate::klog::public!("M45g backing-stalled NVMe write PASS elapsed_ns={elapsed} bus_master=0");
}

fn pause_for(ns: u64) {
    let deadline = clock::monotonic_ns().unwrap() + ns;
    while clock::monotonic_ns().unwrap() < deadline {
        pause();
    }
}
