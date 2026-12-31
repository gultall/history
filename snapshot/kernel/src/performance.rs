//! Opt-in installed-guest timing records. Fault records contain no address or
//! payload data. The existing klog ring bounds memory and decouples hot faults
//! from serial transport. Audit the retained sequence when reading it.
use crate::{process::now, process_observation::Name, task::Task};
use core::sync::atomic::{AtomicU64, Ordering};

// Relaxed totals are observed at phase boundaries. Concurrent requests may
// finish on either side of a checkpoint. Elapsed requests can overlap.
static BLOCK_COUNT: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static BLOCK_NS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

pub(crate) fn block_start() -> Option<u64> {
    crate::clock::monotonic_ns().ok()
}

pub(crate) fn block_complete(operation: usize, start: Option<u64>) {
    if let Some(start) = start {
        BLOCK_NS[operation].fetch_add(now().saturating_sub(start), Ordering::Relaxed);
        BLOCK_COUNT[operation].fetch_add(1, Ordering::Relaxed);
    }
}

static BLOCK_PARK_NS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn block_park(task: &Task, start: Option<u64>) {
    if let Some(start) = start {
        let elapsed = now().saturating_sub(start);
        BLOCK_PARK_NS.fetch_add(elapsed, Ordering::Relaxed);
        task.space
            .observation
            .block_park_ns
            .fetch_add(elapsed, Ordering::Relaxed);
    }
}

static USER_RECORDS: AtomicU64 = AtomicU64::new(0);
static FAULTS: AtomicU64 = AtomicU64::new(0);

fn target(name: Name) -> Option<&'static str> {
    match name.bytes() {
        b"editor" => Some("editor"),
        b"calculator" => Some("calculator"),
        b"greeter" => Some("greeter"),
        _ => None,
    }
}

pub(crate) fn checkpoint(label: &str) {
    let counts = BLOCK_COUNT
        .each_ref()
        .map(|counter| counter.load(Ordering::Relaxed));
    let elapsed = BLOCK_NS
        .each_ref()
        .map(|counter| counter.load(Ordering::Relaxed));
    crate::serial::print(format_args!(
        "M42B KERNEL {label} {} block_ops={counts:?} block_ns={elapsed:?} park_ns={}\n",
        now(),
        BLOCK_PARK_NS.load(Ordering::Relaxed)
    ));
}

pub(crate) fn spawn(name: Name, pid: u64, start: u64, load: u64, loaded: u64) {
    if let Some(app) = target(name) {
        crate::serial::print(format_args!(
            "M42B SPAWN {app} {pid} {start} {load} {loaded} {}\n",
            now()
        ));
    }
}

pub(crate) fn sample_fault(task: &Task) -> Option<u64> {
    target(task.space.observation.name).map(|_| now())
}

pub(crate) fn fault(task: &Task, start: Option<u64>, code: u64, success: bool) {
    if let Some(start) = start {
        let end = now();
        let index = FAULTS.fetch_add(1, Ordering::Relaxed);
        crate::klog::event(format_args!(
            "M42B FAULT {index} {} {} {code} {success} {start} {end}",
            task.space.observation.pid, task.id,
        ));
    }
}

/// The profiled applications send only fixed event names and clock values.
/// No serial I/O or display update takes place on the sample path.
pub(crate) fn user_trace(task: &Task, address: u64, length: u64) -> Result<u64, i64> {
    if !matches!(
        task.space.observation.name.bytes(),
        b"editor" | b"calculator" | b"desktop-shell" | b"compositor" | b"greeter"
    ) {
        return Err(-13);
    }
    if length == 0 || length > 128 {
        return Err(-22);
    }
    let mut bytes = [0; 128];
    let bytes = &mut bytes[..length as usize];
    // SAFETY: the private bounded destination is resident and the current
    // task remains pinned for this synchronous copy.
    unsafe { task.space.copy_user(address, bytes) }.map_err(crate::filesystem::copy_error)?;
    let Some(record) = bytes
        .strip_prefix(b"M42B USER ")
        .and_then(|text| text.strip_suffix(b"\n"))
        .and_then(|text| core::str::from_utf8(text).ok())
    else {
        return Err(-22);
    };
    let mut fields = record.split(' ');
    let (Some(label), Some(start), Some(end), None) =
        (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        return Err(-22);
    };
    if !matches!(
        label,
        "editor-input"
            | "editor-draw"
            | "editor-publish"
            | "editor-worker"
            | "editor-resources"
            | "editor-ui-font"
            | "editor-emoji"
            | "editor-font-settings"
            | "editor-regular-font"
            | "editor-preview-style-font"
            | "calculator-input"
            | "calculator-draw"
            | "calculator-publish"
            | "calculator-worker"
            | "calculator-resources"
            | "greeter-worker"
            | "greeter-font"
            | "greeter-first-paint"
            | "greeter-input-ready"
            | "menu-dispatch"
            | "menu-descriptor"
            | "compositor-present"
            | "compositor-frame"
            | "compositor-editor"
            | "compositor-calculator"
            | "pointer-release"
            | "probe-key"
    ) || start.parse::<u64>().is_err()
        || end.parse::<u64>().is_err()
    {
        return Err(-22);
    }
    let index = USER_RECORDS.fetch_add(1, Ordering::Relaxed);
    crate::klog::event(format_args!(
        "M42B USER {index} {} {record} {} {}",
        task.space.observation.pid,
        task.space.observation.block_park_ns.load(Ordering::Relaxed),
        task.space.observation.cpu_samples()
    ));
    Ok(0)
}

#[cfg(feature = "m42b-kernel-bench")]
pub(crate) mod bench {
    use crate::{arch, heap::Allocation, memory, process::now, task};
    use core::{
        hint::{black_box, spin_loop},
        sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    };

    const SIZES: [usize; 3] = [64, 1024, 4096];
    const BATCH: usize = 32;
    const TRIALS: usize = 7;
    const MAX_CPUS: usize = 4;
    static PHASE: AtomicUsize = AtomicUsize::new(0);
    static READY: AtomicUsize = AtomicUsize::new(0);
    static DONE: AtomicUsize = AtomicUsize::new(0);
    const STOP: usize = usize::MAX;
    static MEASURE_FRAMES: AtomicBool = AtomicBool::new(false);
    static FRAME_COUNT: AtomicU64 = AtomicU64::new(0);
    static FRAME_POP_NS: AtomicU64 = AtomicU64::new(0);
    static FRAME_ZERO_NS: AtomicU64 = AtomicU64::new(0);

    pub(crate) fn frame_start() -> Option<u64> {
        MEASURE_FRAMES.load(Ordering::Relaxed).then(now)
    }

    pub(crate) fn frame_sample(begin: u64, popped: u64) {
        let done = now();
        FRAME_COUNT.fetch_add(1, Ordering::Relaxed);
        FRAME_POP_NS.fetch_add(popped.saturating_sub(begin), Ordering::Relaxed);
        FRAME_ZERO_NS.fetch_add(done.saturating_sub(popped), Ordering::Relaxed);
    }

    fn frames() -> [u64; 3] {
        [&FRAME_COUNT, &FRAME_POP_NS, &FRAME_ZERO_NS].map(|counter| counter.load(Ordering::Relaxed))
    }

    fn sample(size: usize) -> (u64, u64) {
        let mut batch = [const { None }; BATCH];
        let start = now();
        for slot in &mut batch {
            *slot = Some(Allocation::new(size, 8).expect("benchmark allocation"));
        }
        let allocated = now();
        for slot in &mut batch {
            let block = slot.take().unwrap();
            assert_eq!(black_box(block.as_slice())[0], 0);
            *slot = Some(block);
        }
        let releasing = now();
        drop(batch);
        (allocated - start, now() - releasing)
    }

    fn wait(counter: &AtomicUsize, expected: usize) {
        let deadline = now() + 5_000_000_000;
        while counter.load(Ordering::Acquire) != expected {
            assert!(
                now() < deadline,
                "M42B allocator benchmark barrier timed out"
            );
            spin_loop();
        }
    }

    extern "C" fn worker(id: usize) -> ! {
        let mut phase = 0;
        loop {
            let published = PHASE.load(Ordering::Acquire);
            if published == STOP {
                task::finish_worker();
            }
            if published == phase {
                spin_loop();
                continue;
            }
            phase = published;
            let (allocate, release) = sample(SIZES[(phase - 1) / TRIALS]);
            crate::serial::print(format_args!(
                "M42B HEAP sample {phase} {id} {BATCH} {allocate} {release}\n"
            ));
            DONE.fetch_add(1, Ordering::AcqRel);
        }
    }

    extern "C" fn secondary(id: usize) -> ! {
        READY.fetch_add(1, Ordering::AcqRel);
        worker(id)
    }

    pub(crate) fn run() {
        let cpus = (arch::CPU_COUNT.load(Ordering::Acquire) as usize).min(MAX_CPUS);
        for workers in [1, cpus] {
            if workers == 1 && PHASE.load(Ordering::Relaxed) != 0 {
                break;
            }
            PHASE.store(0, Ordering::Release);
            for cpu in 1..workers {
                let worker =
                    task::construct_worker_with_argument(secondary as *const () as u64, cpu as u64)
                        .expect("benchmark continuation");
                // SAFETY: this coordinator owns the unpublished worker and
                // selects one live CPU from the published inventory.
                unsafe { task::publish_performance_worker(worker, cpu) };
            }
            wait(&READY, workers - 1);
            for (index, size) in SIZES.into_iter().enumerate() {
                for trial in 0..TRIALS {
                    let phase = 1 + index * TRIALS + trial;
                    DONE.store(0, Ordering::Relaxed);
                    let before = memory::free_count();
                    let before_frames = frames();
                    MEASURE_FRAMES.store(true, Ordering::Release);
                    PHASE.store(phase, Ordering::Release);
                    let (allocate, release) = sample(size);
                    wait(&DONE, workers - 1);
                    MEASURE_FRAMES.store(false, Ordering::Release);
                    let after = memory::free_count();
                    let frames = frames();
                    let [count, pop, zero] =
                        core::array::from_fn(|index| frames[index] - before_frames[index]);
                    crate::serial::print(format_args!(
                        "M42B HEAP case {phase} {size} {workers} {BATCH} {allocate} {release} {before} {after} {count} {pop} {zero}\n"
                    ));
                }
            }
        }
        PHASE.store(STOP, Ordering::Release);
        checkpoint("heap-bench-complete");
    }

    use super::checkpoint;
}
