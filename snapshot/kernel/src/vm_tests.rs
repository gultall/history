//! Guest-only M3 checks using the same live Space operations as production syscalls.
use crate::{memory, qualification::migrate, task};
use core::sync::atomic::Ordering;
use gultall_core::{Error, PAGE};

// Qualification-only counters sampled by the isolated mechanism driver.
static REGION_VISITS: AtomicU64 = AtomicU64::new(0);
static FUNDED_BATCHES: AtomicU64 = AtomicU64::new(0);
static RETIRED_BATCHES: AtomicU64 = AtomicU64::new(0);

static FRAME_BATCH_LOCKS: AtomicU64 = AtomicU64::new(0);
static FRAME_BATCH_COLLISIONS: AtomicU64 = AtomicU64::new(0);

pub fn frame_batch_lock(contended: bool) {
    FRAME_BATCH_LOCKS.fetch_add(1, Ordering::Relaxed);
    if contended {
        FRAME_BATCH_COLLISIONS.fetch_add(1, Ordering::Relaxed);
    }
}

pub fn region_visit() {
    REGION_VISITS.fetch_add(1, Ordering::Relaxed);
}

pub fn count_batch(retiring: bool) {
    let counter = if retiring {
        &RETIRED_BATCHES
    } else {
        &FUNDED_BATCHES
    };
    counter.fetch_add(1, Ordering::Relaxed);
}

fn shared_surface(task: &task::Task) {
    use crate::{
        memory::surface::{Backing, Reader},
        shared::Shared,
    };

    const LENGTH: u64 = 3 * PAGE;
    const PATTERN: [u8; 128] = [0xa5; 128];
    let free = memory::free_count();
    let committed = memory::committed_count();
    for checkpoint in 0..4 {
        memory::fail_after(checkpoint);
        assert!(matches!(Backing::new(LENGTH), Err(Error::Exhausted)));
        memory::fail_after(u64::MAX);
        assert_eq!(memory::free_count(), free);
        assert_eq!(memory::committed_count(), committed);
    }

    let backing = Backing::new(LENGTH).unwrap();
    let writer = task.space.map_surface_write(&backing).unwrap();
    assert_eq!(task.space.map_surface_write(&backing), Err(-16));
    let pages =
        core::array::from_fn::<_, 3, _>(|i| task.space.test_physical(writer + i as u64 * PAGE));
    let offset = PAGE - 64; // Exercise a copy crossing two borrowed leaves.
    let mut observed = [0xff; PATTERN.len()];
    {
        let vm = task.space.resident().unwrap();
        vm.read(writer + offset, &mut observed).unwrap();
        assert_eq!(observed, [0; PATTERN.len()]);
        vm.write(writer + offset, &PATTERN).unwrap();
    }
    let mut grant = Shared::new(Reader::empty()).unwrap();
    assert_eq!(
        task.space.seal_surface(&backing, writer + PAGE, &mut grant),
        Err(-22)
    );
    task.space
        .seal_surface(&backing, writer, &mut grant)
        .unwrap();
    assert!(
        task.space
            .resident()
            .unwrap()
            .read(writer, &mut observed)
            .is_err()
    );
    let reader = task.space.map_surface_read(grant.clone()).unwrap();
    assert_eq!(task.space.map_surface_write(&backing), Err(-16));
    drop(grant);
    drop(backing);
    assert_eq!(memory::committed_count(), committed + 3);
    let mut pressure = core::array::from_fn::<_, 32, _>(|_| {
        let frame = memory::Frame::alloc().unwrap();
        assert!(
            !pages.contains(&frame.physical().value()),
            "live surface frame was reused"
        );
        frame
    });
    for frame in &mut pressure {
        // SAFETY: each frame remains exclusively owned by the pressure fixture.
        unsafe { frame.test_store(u64::MAX) };
    }
    {
        let vm = task.space.resident().unwrap();
        vm.read(reader + offset, &mut observed).unwrap();
        assert_eq!(observed, PATTERN);
        assert!(vm.write(reader, &PATTERN).is_err());
    }
    // SAFETY: this qualification syscall owns the active space and its test mapping.
    unsafe { task.space.vm_call(4, reader, LENGTH, 0) }.unwrap();
    assert_eq!(memory::committed_count(), committed);
    drop(pressure);
    assert_eq!(memory::free_count(), free);
    crate::log!(
        "VM_TEST shared surface PASS zeroed=1 sealed=1 read-only=1 pin=1 charge=1 rollback=1\n"
    );
}

fn image_placement() {
    let mut private = memory::Space::new().unwrap();
    let alignment = 2 * 1024 * 1024;
    let minimum = 4 * alignment + PAGE;
    private.fixed(minimum, PAGE).unwrap();
    private.fixed(minimum + alignment + 2 * PAGE, PAGE).unwrap();
    // The first candidate is occupied. The next aligned candidate has only
    // two pages before the following occupied region.
    assert_eq!(
        private.initial_image_placement(0, 4 * PAGE, alignment, PAGE, minimum, false),
        Ok(minimum + 2 * alignment)
    );
    assert_eq!(
        private.initial_image_placement(PAGE, PAGE, alignment, PAGE, minimum, true),
        Err(-22)
    );
}

fn mmap_protections(task: &task::Task) {
    const PRIVATE_ANON: u64 = 2 | 0x20;
    const EXACT: u64 = 0x100000;
    let resident_before = task.space.resident_bytes();
    let committed = memory::committed_count();
    let base = memory::file::mmap(task, 0, 4 * PAGE, 3, PRIVATE_ANON, u64::MAX, 0).unwrap();
    task.space.munmap(base + 3 * PAGE, PAGE).unwrap();
    assert_eq!(
        memory::file::mmap(
            task,
            base + 3 * PAGE,
            PAGE,
            3,
            PRIVATE_ANON | EXACT,
            u64::MAX,
            0
        ),
        Ok(base + 3 * PAGE)
    );
    assert_eq!(
        memory::file::mmap(
            task,
            base + PAGE,
            PAGE,
            3,
            PRIVATE_ANON | EXACT,
            u64::MAX,
            0
        ),
        Err(-17)
    );
    // A stale present fault can see a new, unpopulated RW admission.
    let retry = task
        .space
        .retry_protection(base, 2, 0x400000, (0, 0, 0, 0))
        .unwrap();
    assert_eq!(task.space.resident_bytes(), resident_before);
    assert_eq!(
        task.space.retry_protection(base, 2, 0x400000, retry),
        Err(Error::Invalid)
    );
    task.space.prefault_writable(base, 4 * PAGE).unwrap();
    for index in 0..4 {
        task.space
            .resident()
            .unwrap()
            .write(base + index * PAGE, &[index as u8 + 1])
            .unwrap();
    }
    assert_eq!(task.space.mprotect(base + PAGE, PAGE, 1, 0), Ok(0));
    assert_eq!(task.space.mprotect(base + 2 * PAGE, 2 * PAGE, 0, 0), Ok(0));
    assert_eq!(task.space.resident_bytes(), resident_before + 4 * PAGE);
    assert!(
        task.space
            .resident()
            .unwrap()
            .write(base + PAGE, &[0])
            .is_err()
    );
    assert!(
        task.space
            .resident()
            .unwrap()
            .read(base + 2 * PAGE, &mut [0])
            .is_err()
    );
    assert_eq!(task.space.mprotect(base + 2 * PAGE, PAGE, 3, 0), Ok(0));
    let mut byte = [0];
    task.space
        .resident()
        .unwrap()
        .read(base + 2 * PAGE, &mut byte)
        .unwrap();
    assert_eq!(byte, [3]);
    task.space.munmap(base + PAGE, 3 * PAGE).unwrap();
    assert_eq!(task.space.resident_bytes(), resident_before + PAGE);
    task.space.munmap(base, PAGE).unwrap();
    assert_eq!(task.space.resident_bytes(), resident_before);
    assert_eq!(memory::committed_count(), committed);

    // Legacy call-3/call-5 regions allow whole-region mprotect and reject
    // partial updates without disturbing commitment accounting.
    // SAFETY: sole driver continuation owns this active Space.
    let call = |n, a, b, c| unsafe { task.space.vm_call(n, a, b, c) };
    for kind in [3u64, 5u64] {
        let legacy = call(kind, 0, 2 * PAGE, 3).unwrap();
        let charge = memory::committed_count();
        assert_eq!(task.space.mprotect(legacy, PAGE, 1, 0), Err(-22));
        assert_eq!(memory::committed_count(), charge);
        assert_eq!(task.space.mprotect(legacy, 2 * PAGE, 5, 0), Ok(0));
        assert_eq!(task.space.mprotect(legacy, 2 * PAGE, 3, 0), Ok(0));
        call(4, legacy, 2 * PAGE, 0).unwrap();
        assert_eq!(memory::committed_count(), committed);
    }

    // Split and detached-page funding failures leave mappings and accounting intact.
    let rollback = memory::file::mmap(task, 0, 3 * PAGE, 3, PRIVATE_ANON, u64::MAX, 0).unwrap();
    task.space.prefault_writable(rollback, 3 * PAGE).unwrap();
    let funded = task.space.resident_bytes();
    for budget in [0u64, 1] {
        memory::fail_after(budget);
        assert_eq!(task.space.mprotect(rollback + PAGE, PAGE, 0, 0), Err(-12));
        memory::fail_after(u64::MAX);
        assert_eq!(task.space.resident_bytes(), funded);
        assert_eq!(memory::committed_count(), committed);
    }
    task.space.munmap(rollback, 3 * PAGE).unwrap();
    assert_eq!(task.space.resident_bytes(), resident_before);
    assert_eq!(memory::committed_count(), committed);
    crate::log!(
        "VM_TEST M46A mmap protections PASS fixed=1 splits=1 detached=1 legacy=1 rollback=1 accounted=1\n"
    );
}

pub fn mechanisms(task: &task::Task) {
    image_placement();
    mmap_protections(task);
    shared_surface(task);
    let baseline = memory::free_count();
    let committed = memory::committed_count();
    let heap_before = crate::heap::counts();
    // SAFETY: qualification is the driver's sole running syscall continuation.
    let call = |n, a, b, c| unsafe { task.space.vm_call(n, a, b, c) };
    for (n, a, b, c) in [
        (2, 0, 0, 0),
        (2, 1, 0, 0),
        (3, 0, PAGE, 7),
        (3, 4097, PAGE, 3),
        (4, 0x400000, PAGE, 0),
        (4, 0x800000, PAGE, 0),
        (4, u64::MAX, PAGE, 0),
    ] {
        assert_eq!(call(n, a, b, c), Err(Error::Invalid));
    }
    assert_eq!(call(3, 0, gultall_core::USER_END, 3), Err(Error::Exhausted));
    assert_eq!(memory::free_count(), baseline);
    for existing in [false, true] {
        let reserved = if existing {
            call(2, 17 * PAGE, 0, 0).unwrap()
        } else {
            0
        };
        let before = memory::free_count();
        let mut n = 0;
        loop {
            memory::fail_after(n);
            let result = call(3, reserved, 17 * PAGE, 3);
            memory::fail_after(u64::MAX);
            match result {
                Ok(base) => {
                    assert_eq!(memory::committed_count(), committed + 17);
                    // SAFETY: this driver owns these populated RW user pages in its active root.
                    unsafe {
                        for offset in (0..17 * PAGE).step_by(PAGE as usize) {
                            let p = (base + offset) as *mut u64;
                            assert_eq!(p.read_volatile(), 0);
                            p.write_volatile(0x1122334455667788);
                        }
                    }
                    assert_eq!(call(3, base, 17 * PAGE, 3), Err(Error::Invalid));
                    assert_eq!(call(4, base, PAGE, 0), Err(Error::Invalid));
                    call(4, base, 17 * PAGE, 0).unwrap();
                    assert_eq!(memory::free_count(), baseline);
                    assert_eq!(memory::committed_count(), committed);
                    break;
                }
                Err(Error::Exhausted) => {
                    assert_eq!(memory::committed_count(), committed);
                    assert_eq!(memory::free_count(), before, "population rollback leak")
                }
                Err(error) => panic!("unexpected allocation failure: {:?}", error),
            }
            n += 1;
        }
        crate::log!("VM_TEST rollback PASS existing={} sites={}\n", existing, n);
    }
    // Fill the three image-layout holes (the dynamic startup page owns 0x1000),
    // then reserve 512 GiB without backing.
    // The next single-page allocation crosses a PML4 boundary and needs all
    // three intermediate levels; inject every failure there as well.
    let mut reserved = [0u64; 4];
    let lengths = [0x3fe000, 0x1ff000, 0x1fe000, 1u64 << 39];
    for i in 0..4 {
        reserved[i] = call(2, lengths[i], 0, 0).unwrap();
    }
    let before = memory::free_count();
    let mut sites = 0;
    loop {
        memory::fail_after(sites);
        let result = call(3, 0, PAGE, 3);
        memory::fail_after(u64::MAX);
        match result {
            Ok(base) => {
                assert!(base >= (1u64 << 39));
                call(4, base, PAGE, 0).unwrap();
                break;
            }
            Err(Error::Exhausted) => {
                assert_eq!(memory::free_count(), before, "sparse table rollback leak")
            }
            Err(error) => panic!("unexpected sparse failure: {:?}", error),
        }
        sites += 1;
    }
    assert!(sites >= 5);
    for i in 0..4 {
        call(4, reserved[i], lengths[i], 0).unwrap();
    }
    assert_eq!(memory::free_count(), baseline);
    crate::log!("VM_TEST sparse-rollback PASS sites={} levels=3\n", sites);
    for _ in 0..32 {
        let base = call(3, 0, 2 * PAGE, 3).unwrap();
        // SAFETY: owned RW pages; verify zeroing after prior writes/reuse and set actual A/D bits.
        unsafe {
            assert_eq!((base as *const u64).read_volatile(), 0);
            (base as *mut u64).write_volatile(u64::MAX);
        }
        call(4, base, 2 * PAGE, 0).unwrap();
        assert_eq!(memory::free_count(), baseline, "synchronous release leak");
    }
    // First-fit placement must skip subtrees even when every interior hole
    // is too short. Generate and reclaim a large slab-backed population.
    let mut baseline = baseline;
    for places in [512usize, 4096] {
        let arena_tables = memory::kernel_va::table_frames();
        let offsets = call(3, 0, (places * size_of::<u64>()) as u64, 3).unwrap();
        // SAFETY: this driver uniquely holds a committed RW scratch allocation
        // with one initialized word for each reservation address.
        let starts = unsafe { core::slice::from_raw_parts_mut(offsets as *mut u64, places) };
        let before = memory::free_count();
        let visits = REGION_VISITS.load(Ordering::Relaxed);
        let clock = crate::clock::monotonic_ns().unwrap();
        for start in starts.iter_mut() {
            *start = call(2, PAGE, 0, 0).unwrap();
        }
        let reserve_ns = crate::clock::monotonic_ns().unwrap() - clock;
        let metadata = before - memory::free_count();
        assert!(metadata < (places as u64).div_ceil(8));
        for &start in starts.iter().step_by(2) {
            call(4, start, PAGE, 0).unwrap();
        }
        let &first = starts.first().unwrap();
        assert_eq!(call(2, PAGE, 0, 0).unwrap(), first);
        call(4, first, PAGE, 0).unwrap();
        let larger = call(2, 2 * PAGE, 0, 0).unwrap();
        assert!(!starts.contains(&larger));
        call(4, larger, 2 * PAGE, 0).unwrap();
        let clock = crate::clock::monotonic_ns().unwrap();
        for &start in starts.iter().skip(1).step_by(2).rev() {
            call(4, start, PAGE, 0).unwrap();
        }
        let release_ns = crate::clock::monotonic_ns().unwrap() - clock;
        let visits = REGION_VISITS.load(Ordering::Relaxed) - visits;
        assert!(visits < places as u64 * 110);
        call(4, offsets, (places * size_of::<u64>()) as u64, 0).unwrap();
        let new_tables = memory::kernel_va::table_frames() - arena_tables;
        // The shared allocator retains its reusable page-table hierarchy.
        // Charge only the observed growth; private frames still recover exactly.
        assert!(new_tables <= 3);
        baseline -= new_tables;
        assert_eq!(memory::free_count(), baseline);
        crate::log!(
            "VM_TEST M21 regions={} metadata_frames={} visits={} reserve_ns={} release_half_ns={}\n",
            places,
            metadata,
            visits,
            reserve_ns,
            release_ns
        );
    }
    for pages in [256u64, 2048, 8192] {
        let batches = FUNDED_BATCHES.load(Ordering::Relaxed);
        let clock = crate::clock::monotonic_ns().unwrap();
        let addr = call(3, 0, pages * PAGE, 3).unwrap();
        let allocate_ns = crate::clock::monotonic_ns().unwrap() - clock;
        let funded = FUNDED_BATCHES.load(Ordering::Relaxed) - batches;
        assert_eq!(funded, pages.div_ceil(128));
        let batches = RETIRED_BATCHES.load(Ordering::Relaxed);
        let clock = crate::clock::monotonic_ns().unwrap();
        call(4, addr, pages * PAGE, 0).unwrap();
        let release_ns = crate::clock::monotonic_ns().unwrap() - clock;
        let retired = RETIRED_BATCHES.load(Ordering::Relaxed) - batches;
        assert!(retired <= funded + pages.div_ceil(512) + 1);
        assert_eq!(memory::free_count(), baseline);
        crate::log!(
            "VM_TEST M21 pages={} funded_batches={} invalidation_batches={} allocate_ns={} release_ns={}\n",
            pages,
            funded,
            retired,
            allocate_ns,
            release_ns
        );
    }
    // On KVM a complete operation can fit between timer interrupts. Exercise
    // real transactions until each phase has admitted an actual timer tick.
    let quantum = arch::qualification_quantum(None);
    wait(|| {
        if PHASE_TIMERS[1].load(Ordering::Relaxed) > 0
            && PHASE_TIMERS[2].load(Ordering::Relaxed) > 0
        {
            return true;
        }
        let base = call(3, 0, 8192 * PAGE, 3).unwrap();
        call(4, base, 8192 * PAGE, 0).unwrap();
        assert_eq!(memory::free_count(), baseline);
        false
    });
    let before = PHASE_TIMERS[3].load(Ordering::Relaxed);
    wait(|| {
        memory::fail_after(4096);
        assert_eq!(call(3, 0, 8192 * PAGE, 3), Err(Error::Exhausted));
        memory::fail_after(u64::MAX);
        assert_eq!(memory::free_count(), baseline);
        PHASE_TIMERS[3].load(Ordering::Relaxed) > before
    });
    arch::qualification_quantum(Some(quantum));
    assert_eq!(crate::heap::counts(), heap_before);
    assert_eq!(memory::committed_count(), committed);
    assert_eq!(task::REAP_PENDING.load(Ordering::Acquire), 0);
    crate::log!("VM_TEST mechanisms PASS synchronous=1 zero-reuse=1 invalid=1\n");
}

use crate::{arch, sync::PreemptGuard};
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64};
pub static VM_TIMERS: AtomicU64 = AtomicU64::new(0);
static PHASE_TIMERS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static SUCCESSES: AtomicU64 = AtomicU64::new(0);
static RECOVERED: AtomicU64 = AtomicU64::new(0);
static PRESSURE_RELEASED: AtomicBool = AtomicBool::new(true);
static CHURN_OVERLAP: AtomicBool = AtomicBool::new(false);
static CHURN_ARMED: AtomicBool = AtomicBool::new(false);
static CHURN_ACTIVE: AtomicBool = AtomicBool::new(false);
static CHURN_PROCESS: AtomicPtr<crate::threads::Process> = AtomicPtr::new(core::ptr::null_mut());

pub fn churn_reap(process: *mut crate::threads::Process) {
    CHURN_ACTIVE.store(
        CHURN_PROCESS.load(Ordering::Acquire) == process,
        Ordering::Release,
    );
}
pub fn churn_end() {
    CHURN_ACTIVE.store(false, Ordering::Release);
}
pub fn reap_step() {
    if CHURN_ACTIVE.load(Ordering::Acquire) && CHURN_ARMED.swap(false, Ordering::AcqRel) {
        let successes = SUCCESSES.load(Ordering::Acquire);
        // Pause after an actual frame return with IF enabled. Midpoint workers
        // resume and complete a real VM transaction before destruction finishes.
        PRESSURE_RELEASED.store(true, Ordering::Release);
        wait(|| SUCCESSES.load(Ordering::Acquire) > successes);
        CHURN_OVERLAP.store(true, Ordering::Release);
    }
}
static HALF_DONE: AtomicU64 = AtomicU64::new(0);
pub struct Operation(u8);
pub fn set_phase(phase: u8) -> u8 {
    let _guard = PreemptGuard::new();
    let p = arch::cpu().current.load(Ordering::Relaxed);
    // SAFETY: caller is the current sole task continuation, pinned by the guard.
    unsafe { (*p).vm_phase.swap(phase, Ordering::Relaxed) }
}
impl Operation {
    pub fn new(number: u64) -> Self {
        Self(set_phase(match number {
            3 => 1,
            4 => 2,
            _ => 0,
        }))
    }
}
impl Drop for Operation {
    fn drop(&mut self) {
        set_phase(self.0);
    }
}
pub fn timer(task: &task::Task) {
    PHASE_TIMERS[task.vm_phase.load(Ordering::Relaxed) as usize].fetch_add(1, Ordering::Relaxed);
}

static PAIR_OWNER: AtomicU64 = AtomicU64::new(u64::MAX);
static PAIR_PEER: AtomicBool = AtomicBool::new(false);
static PAIR_DONE: AtomicBool = AtomicBool::new(false);
static STEPS: AtomicU64 = AtomicU64::new(0);
static MIGRATIONS: AtomicU64 = AtomicU64::new(0);
static PROGRESS: AtomicU64 = AtomicU64::new(0);
static FAILURES: AtomicU64 = AtomicU64::new(0);
static REUSE_PHYSICAL: AtomicU64 = AtomicU64::new(0);
static REUSE_RECEIVER_ENTERED: AtomicBool = AtomicBool::new(false);
static REUSE_RELEASED: AtomicBool = AtomicBool::new(false);
static REUSE_READY: AtomicBool = AtomicBool::new(false);
static REUSE_FAULT: AtomicBool = AtomicBool::new(false);
static FUNDING_TASK: AtomicU64 = AtomicU64::new(0);
static FUNDING_READY: AtomicBool = AtomicBool::new(false);
static FUNDING_DONE: AtomicBool = AtomicBool::new(false);

pub fn funding_step() {
    let owner = FUNDING_TASK.load(Ordering::Acquire);
    if owner == 0 {
        return;
    }
    // SAFETY: the current continuation pins its task through this check.
    if unsafe { (*task::current()).id } == owner && !FUNDING_READY.swap(true, Ordering::AcqRel) {
        wait(|| FUNDING_DONE.load(Ordering::Acquire));
    }
}

static OOM_EXIT: AtomicBool = AtomicBool::new(false);
static DONE: AtomicU64 = AtomicU64::new(0);
static SURFACE_FRAME: AtomicU64 = AtomicU64::new(0);
static SURFACE_PIN: core::sync::atomic::AtomicPtr<memory::surface::Reader> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());
static SURFACE_FAULT: AtomicBool = AtomicBool::new(false);
static SURFACE_ROOT: AtomicU64 = AtomicU64::new(0);
static SURFACE_TLB_HELD: AtomicBool = AtomicBool::new(false);
static SURFACE_TLB_RELEASE: AtomicBool = AtomicBool::new(false);
static EXPECT_FAULT: AtomicU64 = AtomicU64::new(u64::MAX);
static VM_FAULTS: AtomicU64 = AtomicU64::new(0);
static PROTECT_PRIMED: AtomicU64 = AtomicU64::new(0);
static PROTECT_REVOKED: AtomicBool = AtomicBool::new(false);
static PROTECT_FAULT: AtomicU64 = AtomicU64::new(0);

// A single qualification process arms one executable disk-fill rendezvous
// at a time. Publishing its mode makes the target root and VA visible.
static IMAGE_FILL_ROOT: AtomicU64 = AtomicU64::new(0);
static IMAGE_FILL_ADDRESS: AtomicU64 = AtomicU64::new(0);
static IMAGE_FILL_MODE: AtomicU64 = AtomicU64::new(0);
static IMAGE_FILL_READY: AtomicBool = AtomicBool::new(false);
static IMAGE_FILL_RELEASE: AtomicBool = AtomicBool::new(false);
static IMAGE_FILL_COMPLETIONS: AtomicU64 = AtomicU64::new(0);
static IMAGE_FILL_PAGING: AtomicBool = AtomicBool::new(false);

pub(crate) fn image_fill_paging() -> bool {
    IMAGE_FILL_PAGING.load(Ordering::Acquire)
}
static ARM_PARK: AtomicBool = AtomicBool::new(false);
static PARK_READY: AtomicBool = AtomicBool::new(false);
static PARK_RELEASE: AtomicBool = AtomicBool::new(false);
static ARM_CLAIM: AtomicBool = AtomicBool::new(false);
static CLAIM_READY: AtomicBool = AtomicBool::new(false);
static CLAIM_RELEASE: AtomicBool = AtomicBool::new(false);
pub static WAKE_PUBLICATIONS: AtomicU64 = AtomicU64::new(0);

#[track_caller]
fn wait(mut f: impl FnMut() -> bool) {
    // Stress reduces the APIC quantum to force preemption. Keep the
    // safety timeout independent of that timer period.
    let deadline = crate::clock::monotonic_ns().unwrap() + 20_000_000_000;
    while !f() {
        assert!(
            crate::clock::monotonic_ns().unwrap() < deadline,
            "M3 guest deadline progress={} half={} done={} recovered={}",
            PROGRESS.load(Ordering::Relaxed),
            HALF_DONE.load(Ordering::Relaxed),
            DONE.load(Ordering::Relaxed),
            RECOVERED.load(Ordering::Relaxed)
        );
        core::hint::spin_loop();
    }
}
fn quiesce() {
    wait(crate::qualification::quiescent);
}
fn spawn(image: &[u8], label: u8, cpu: usize) {
    let p = task::construct(image, label).unwrap();
    if label == b'S' && image == b"/tests/vm_surface" {
        // SAFETY: the unpublished task has sole ownership of its process.
        crate::login::test_surface_scope(unsafe { &mut (*p).space });
        // Disk-backed construction may sleep and resume on CPU1, where this
        // test will hold the target acknowledgement with interrupts masked.
        // Move the driver after acquisition so CPU0 can release that barrier.
        migrate(0);
    }
    if label == b'A' && image == b"/tests/vm_image_admission" {
        // SAFETY: this fixture owns the unpublished address space and assigns
        // the same protected-admission field a brokered process would carry.
        let space = unsafe { &mut (*p).space };
        let root = space.fs.as_ref().unwrap().namespace.root().unwrap();
        space.image_protection = Some(crate::login::test_image_subject(root));
    }
    if label == b'H' && CHURN_ARMED.load(Ordering::Acquire) {
        // SAFETY: the unpublished task uniquely retains its process owner.
        let process = unsafe { (*p).space.as_ptr() };
        let _ = CHURN_PROCESS.compare_exchange(
            core::ptr::null_mut(),
            process,
            Ordering::Release,
            Ordering::Relaxed,
        );
    }
    // SAFETY: sole fully initialized owner transferred to its run queue.
    unsafe {
        task::publish(p, cpu);
    }
}
/// Force migration inside a live VM operation, leaving all ordinary operations preemptible.
pub fn step() {
    let source = {
        let _guard = PreemptGuard::new();
        let p = arch::cpu().current.load(Ordering::Relaxed);
        // SAFETY: current is pinned for the guarded label read; no pointer escapes.
        if p.is_null() || unsafe { (*p).label != b'M' } {
            return;
        }
        arch::cpu().index
    };
    if arch::CPU_COUNT.load(Ordering::Relaxed) > 1 && !PAIR_DONE.load(Ordering::Acquire) {
        // The first worker waits inside its live VM call with IF enabled. A second
        // CPU must enter another Space's VM code and satisfy it. A hidden global
        // VM execution lock would deadlock this handshake and fail the deadline.
        match PAIR_OWNER.compare_exchange(
            u64::MAX,
            source as u64,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => {
                wait(|| PAIR_PEER.load(Ordering::Acquire));
                PAIR_DONE.store(true, Ordering::Release);
            }
            Err(owner) if owner != source as u64 => {
                PAIR_PEER.store(true, Ordering::Release);
            }
            _ => {}
        }
    }
    if STEPS.fetch_add(1, Ordering::Relaxed) & 63 != 0 {
        return;
    }
    let dest = (source + 1) % arch::CPU_COUNT.load(Ordering::Relaxed) as usize;
    migrate(dest);
    MIGRATIONS.fetch_add(1, Ordering::Relaxed);
}

// Most rendezvous need only preemption. Park the single-CPU waiters in
// the reuse and stress phases so the driver, workers and pager share the CPU.
#[track_caller]
fn wait_for_peer(task: &task::Task, mut ready: impl FnMut() -> bool) {
    if arch::CPU_COUNT.load(Ordering::Acquire) > 1 {
        wait(ready);
        return;
    }
    let deadline = crate::process::now() + 20_000_000_000;
    while !ready() {
        assert!(
            crate::process::now() < deadline,
            "single-CPU VM rendezvous deadline"
        );
        crate::process::sleep_for(task, 1_000_000).unwrap();
    }
}

pub(crate) fn image_fill<T>(
    space: &memory::Space,
    address: u64,
    result: Result<T, memory::PageError>,
) -> Result<T, memory::PageError> {
    let mode = IMAGE_FILL_MODE.load(Ordering::Acquire);
    if mode == 0
        || space.cr3().value() != IMAGE_FILL_ROOT.load(Ordering::Relaxed)
        || address != IMAGE_FILL_ADDRESS.load(Ordering::Relaxed)
    {
        return result;
    }
    assert!(
        result.is_ok(),
        "fixture failed before its completion rendezvous"
    );
    assert!(!IMAGE_FILL_READY.swap(true, Ordering::Release));
    // SAFETY: the synchronous VM fill is still running on its owning task.
    let task = unsafe { &*task::current() };
    let deadline = crate::process::now() + 20_000_000_000;
    while !IMAGE_FILL_RELEASE.load(Ordering::Acquire) && !task.cancellation_requested() {
        assert!(
            crate::process::now() < deadline,
            "image fill completion deadline"
        );
        // Use the non-sleeping path after seeing cancellation so teardown
        // can unwind this fill normally while holding the disk admission.
        let _ = crate::process::sleep_for(task, 1_000_000);
    }
    assert_eq!(task.cancellation_requested(), mode == 4);
    IMAGE_FILL_MODE.store(0, Ordering::Release);
    IMAGE_FILL_COMPLETIONS.fetch_add(1, Ordering::Release);
    if mode == 2 {
        Err(memory::PageError::Backing)
    } else if mode == 3 {
        Err(Error::Exhausted.into())
    } else {
        result
    }
}

fn image_admission_failures(task: &task::Task, path: u64, path_len: u64, output: u64) {
    use crate::executable::dynamic::image_map;

    let sample = || {
        let mut bytes = [0; 104];
        let vm = task.space.resident().unwrap();
        vm.read(output, &mut bytes).unwrap();
        bytes
    };
    let original = sample();
    let word = |bytes: &[u8], index: usize| {
        u64::from_le_bytes(bytes[index * 8..(index + 1) * 8].try_into().unwrap())
    };
    let name_address = word(&original, 10);
    let sample_name = || {
        let mut bytes = [0; 64];
        task.space
            .resident()
            .unwrap()
            .read(name_address, &mut bytes)
            .unwrap();
        bytes
    };
    let original_name = sample_name();
    let warm = image_map(task, path, path_len, 0, 0, output, 0);
    assert_eq!(warm, Ok(0));
    let published = sample();
    task.space
        .munmap(word(&published, 2), word(&published, 3))
        .unwrap();
    task.space
        .resident()
        .unwrap()
        .write(output, &original)
        .unwrap();
    task.space
        .resident()
        .unwrap()
        .write(name_address, &original_name)
        .unwrap();
    let resident = task.space.resident_bytes();
    let committed = memory::committed_count();

    for budget in 0.. {
        memory::fail_after(budget);
        let attempt = image_map(task, path, path_len, word(&published, 2), 1, output, 0);
        memory::fail_after(u64::MAX);
        match attempt {
            Ok(0) => {
                let published = sample();
                task.space
                    .munmap(word(&published, 2), word(&published, 3))
                    .unwrap();
                assert!(budget > 0);
                assert_eq!(task.space.resident_bytes(), resident);
                assert_eq!(memory::committed_count(), committed);
                crate::log!(
                    "VM_TEST M46a image admission rollback PASS protected=1 allocations={budget}\n"
                );
                break;
            }
            Err(-12) => {
                assert_eq!(sample(), original);
                assert_eq!(sample_name(), original_name);
                assert_eq!(task.space.resident_bytes(), resident);
                assert_eq!(memory::committed_count(), committed);
            }
            other => panic!("unexpected image admission result {other:?} at {budget}"),
        }
    }
}

pub fn syscall(task: &task::Task, t: &mut task::Trap) {
    match t.rax {
        0x110 => {
            t.rax = task.id;
            return;
        }
        0x111 => {
            PROGRESS.fetch_add(1, Ordering::Release);
        }
        0x112 => {
            FAILURES.fetch_add(1, Ordering::Relaxed);
        }
        0x113 => {
            DONE.fetch_add(1, Ordering::Release);
        }
        0x114 => {
            SUCCESSES.fetch_add(1, Ordering::Release);
            if PRESSURE_RELEASED.load(Ordering::Acquire) {
                RECOVERED.fetch_add(1, Ordering::Release);
            }
        }
        0x115 => wait_for_peer(task, || OOM_EXIT.load(Ordering::Acquire)),
        0x116 => {
            HALF_DONE.fetch_add(1, Ordering::Release);
            wait_for_peer(task, || PRESSURE_RELEASED.load(Ordering::Acquire));
        }
        0x117 => {
            REUSE_PHYSICAL.store(task.space.test_physical(t.rdi), Ordering::Release);
        }
        0x118 => {
            REUSE_RELEASED.store(true, Ordering::Release);
            wait_for_peer(task, || REUSE_READY.load(Ordering::Acquire));
        }
        0x119 if t.rdi == 0 => {
            REUSE_RECEIVER_ENTERED.store(true, Ordering::Release);
            wait_for_peer(task, || REUSE_RELEASED.load(Ordering::Acquire));
        }
        0x119 => {
            let physical = REUSE_PHYSICAL.load(Ordering::Acquire);
            assert!(
                (0..17).any(|i| task.space.test_physical(t.rdi + i * PAGE) == physical),
                "released frame {physical:#x} absent from receiver data; receiver instruction frame {:#x}",
                task.space.test_physical(t.rip),
            );
            REUSE_READY.store(true, Ordering::Release);
            wait_for_peer(task, || REUSE_FAULT.load(Ordering::Acquire));
        }
        0x11a => {
            wait_for_peer(task, || FUNDING_READY.load(Ordering::Acquire));
        }
        0x11b => {
            FUNDING_DONE.store(true, Ordering::Release);
        }
        0x11c if t.rdi == 1 => {
            t.rax = crate::ipc::test_unscoped_endpoint(task);
            return;
        }
        0x11c => {
            t.rax = crate::login::test_control_handle(&task.space);
            return;
        }
        0x11d => {
            migrate(1);
            assert_eq!(arch::cpu().index, 1);
        }
        0x11e if t.rdi == 0 => {
            SURFACE_ROOT.store(task.space.cr3().value(), Ordering::Release);
        }
        0x11e => {
            crate::log!(
                "VM_TEST surface ABI PASS wrong-kind=1 producer=1 rights=1 scope=1 transfer=1\n"
            );
            let pin = crate::surface::test_pin(task, t.rdi);
            assert!(SURFACE_PIN.swap(pin.as_ptr(), Ordering::AcqRel).is_null());
            core::mem::forget(pin);
        }
        0x11f => {
            SURFACE_FRAME.store(task.space.test_physical(t.rdi), Ordering::Release);
        }
        0x127 => {
            let cpu = if t.rdi == 0 { 0 } else { 1 };
            migrate(cpu);
            assert_eq!(arch::cpu().index, cpu);
        }
        0x128 => {
            assert_eq!(arch::cpu().index, 1);
            assert_ne!(task.space.test_physical(t.rdi), 0);
            assert_eq!(PROTECT_PRIMED.swap(t.rdi, Ordering::Release), 0);
        }
        0x129 => {
            assert_eq!(arch::cpu().index, 0);
            assert_eq!(PROTECT_PRIMED.load(Ordering::Acquire), t.rdi);
            assert!(!PROTECT_REVOKED.swap(true, Ordering::Release));
        }
        0x12a => image_admission_failures(task, t.rdi, t.rsi, t.rdx),
        0x12b => {
            assert_eq!(IMAGE_FILL_MODE.load(Ordering::Acquire), 0);
            assert!((1..=4).contains(&t.rdi));
            IMAGE_FILL_ROOT.store(task.space.cr3().value(), Ordering::Relaxed);
            IMAGE_FILL_ADDRESS.store(t.rsi, Ordering::Relaxed);
            IMAGE_FILL_READY.store(false, Ordering::Relaxed);
            IMAGE_FILL_RELEASE.store(false, Ordering::Relaxed);
            IMAGE_FILL_MODE.store(t.rdi, Ordering::Release);
        }
        0x12c => wait_for_peer(task, || IMAGE_FILL_READY.load(Ordering::Acquire)),
        0x12d => IMAGE_FILL_RELEASE.store(true, Ordering::Release),
        _ => unreachable!(),
    }
    t.rax = 0;
}
pub fn fault(t: &task::Trap, page: Option<(u64, usize)>) {
    let primed = PROTECT_PRIMED.load(Ordering::Acquire);
    if primed != 0 {
        assert!(PROTECT_REVOKED.load(Ordering::Acquire));
        assert_eq!((t.vector, t.cs & 3), (14, 3));
        assert_eq!(page, Some((primed, 1)));
        assert_eq!(PROTECT_FAULT.swap(t.error, Ordering::Release), 0);
        return;
    }
    if !SURFACE_PIN.load(Ordering::Acquire).is_null() {
        assert_eq!((t.vector, t.error), (14, 6), "stale surface writer fault");
        assert!(!SURFACE_FAULT.swap(true, Ordering::AcqRel));
    }
    let expected = EXPECT_FAULT.load(Ordering::Acquire);
    if expected != u64::MAX {
        assert_eq!(t.vector, 14);
        assert_eq!(t.error, expected, "VM fault permissions inconsistent");
        VM_FAULTS.fetch_add(1, Ordering::Release);
        if REUSE_READY.load(Ordering::Acquire) {
            REUSE_FAULT.store(true, Ordering::Release);
        }
    }
}
// Bounded qualification-only race windows. IF is intentionally clear here;
// the driver runs on another CPU. No such waits exist in production kernels.
fn barrier(armed: &AtomicBool, ready: &AtomicBool, release: &AtomicBool) {
    if !armed.swap(false, Ordering::AcqRel) {
        return;
    }
    ready.store(true, Ordering::Release);
    for _ in 0..100_000_000 {
        if release.load(Ordering::Acquire) {
            return;
        }
        core::hint::spin_loop();
    }
    panic!("M3 reaper race barrier timed out");
}
pub fn park_window() {
    barrier(&ARM_PARK, &PARK_READY, &PARK_RELEASE);
}
pub fn claim_window() {
    barrier(&ARM_CLAIM, &CLAIM_READY, &CLAIM_RELEASE);
}
/// Delay a single remote acknowledgement for the test address space.
pub fn surface_tlb_barrier(cpu: usize, root: u64) {
    if cpu == 1
        && SURFACE_ROOT
            .compare_exchange(root, 0, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    {
        SURFACE_TLB_HELD.store(true, Ordering::Release);
        for _ in 0..100_000_000 {
            if SURFACE_TLB_RELEASE.load(Ordering::Acquire) {
                return;
            }
            core::hint::spin_loop();
        }
        panic!("test surface shootdown acknowledgement timed out");
    }
}

fn surface_exit_retention(baseline: u64, committed: u64) {
    let flushes = crate::threads::tests::REMOTE_FLUSHES.load(Ordering::Acquire);
    spawn(b"/tests/vm_surface", b'S', 0);
    wait(|| SURFACE_TLB_HELD.load(Ordering::Acquire));
    assert!(SURFACE_PIN.load(Ordering::Acquire).is_null());
    SURFACE_TLB_RELEASE.store(true, Ordering::Release);
    quiesce();
    assert!(SURFACE_FAULT.load(Ordering::Acquire));
    assert!(crate::threads::tests::REMOTE_FLUSHES.load(Ordering::Acquire) > flushes);
    let physical = SURFACE_FRAME.load(Ordering::Acquire);
    let pin = SURFACE_PIN.swap(core::ptr::null_mut(), Ordering::AcqRel);
    assert!(!pin.is_null());
    assert_eq!(memory::committed_count(), committed + 1);
    assert!(!memory::Space::test_frame_free(physical));
    // SAFETY: the quiescent producer transferred one pinned count into the fixture.
    let reader = unsafe { crate::shared::Shared::from_ptr(pin) };
    let pressure = core::array::from_fn::<_, 64, _>(|_| {
        let frame = memory::Frame::alloc().unwrap();
        assert_ne!(frame.physical().value(), physical);
        // SAFETY: the fixture has unique access to this newly allocated page.
        unsafe { frame.test_store(u64::MAX) };
        frame
    });
    // SAFETY: this qualification continuation pins its Task throughout the probe.
    let task = unsafe { &*task::current() };
    let address = task.space.map_surface_read(reader).unwrap();
    assert_eq!(task.space.test_physical(address), physical);
    let mut bytes = [0; 8];
    task.space
        .resident()
        .unwrap()
        .read(address, &mut bytes)
        .unwrap();
    assert_eq!(u64::from_ne_bytes(bytes), 0x1234abcd);
    // SAFETY: only the fixture owns this exact mapping in the active root.
    unsafe { task.space.vm_call(4, address, PAGE, 0) }.unwrap();
    assert!(memory::Space::test_frame_free(physical));
    assert_eq!(memory::committed_count(), committed);
    drop(pressure);
    assert_eq!(memory::free_count(), baseline);
    crate::log!(
        "VM_TEST shared surface SMP PASS remote-flush=1 ack-barrier=1 writer-fault=1 producer-exit=1 pin=1 charge=1\n"
    );
}

pub fn integration(driver: &task::Task) {
    let committed = memory::committed_count();
    let cpus = arch::CPU_COUNT.load(Ordering::Acquire) as usize;
    wait_for_peer(driver, crate::qualification::quiescent);
    let baseline = memory::free_count();
    let worker = task::construct(b"/tests/vm_siblings".as_slice(), b'J').unwrap();
    // SAFETY: assign the private test owner before publishing its first syscall.
    let owner = unsafe { (*worker).id };
    FUNDING_TASK.store(owner, Ordering::Release);
    // SAFETY: this transfers the fully initialized private task to the scheduler.
    unsafe { task::publish(worker, 0) };
    wait_for_peer(driver, crate::qualification::quiescent);
    FUNDING_TASK.store(0, Ordering::Release);
    assert!(FUNDING_READY.load(Ordering::Acquire));
    assert!(FUNDING_DONE.load(Ordering::Acquire));
    assert_eq!(memory::free_count(), baseline);
    assert_eq!(memory::committed_count(), committed);
    crate::log!("VM_TEST M21 sibling progress during funding PASS\n");

    let accounting = crate::qualification::FrameAccounting::sample();
    spawn(b"/tests/vm_image_admission", b'A', 0);
    wait_for_peer(driver, crate::qualification::quiescent);
    assert_eq!(memory::committed_count(), committed);
    let accounting = accounting.assert_recovered("m46a image admission rollback");
    IMAGE_FILL_PAGING.store(true, Ordering::Release);
    spawn(b"/tests/vm_image_fill", b'I', 0);
    wait_for_peer(driver, crate::qualification::quiescent);
    IMAGE_FILL_PAGING.store(false, Ordering::Release);
    assert_eq!(IMAGE_FILL_COMPLETIONS.load(Ordering::Acquire), 4);
    assert_eq!(memory::committed_count(), committed);
    accounting.assert_recovered("m46a disk fill races");
    let after_fill = memory::free_count();
    crate::log!(
        "VM_TEST M46a disk fill races PASS frame=1 io-error=1 alloc-reload=1 teardown=1 free-before={baseline} free-after={after_fill}\n"
    );
    let baseline = after_fill;

    for (image, error) in [
        (b"/tests/vm_reserved".as_slice(), 4),
        (b"/tests/vm_unmapped".as_slice(), 4),
        (b"/tests/vm_unmapped_local".as_slice(), 4),
        (b"/tests/vm_ro".as_slice(), 7),
        (b"/tests/vm_nx".as_slice(), 21),
        (b"/tests/vm_rx".as_slice(), 7),
    ] {
        EXPECT_FAULT.store(error, Ordering::Release);
        if image == b"/tests/vm_unmapped" {
            memory::test_lifo_reuse(true);
            // Enter the receiver before releasing the source mapping. Its
            // lazy executable page-in would otherwise compete for the freed
            // frame before the receiver's checked data allocation.
            spawn(b"/tests/vm_reuse", b'V', cpus - 1);
            wait_for_peer(driver, || REUSE_RECEIVER_ENTERED.load(Ordering::Acquire));
        }
        spawn(image, b'F', 0);
        wait_for_peer(driver, crate::qualification::quiescent);
        if image == b"/tests/vm_unmapped" {
            memory::test_lifo_reuse(false);
        }
        assert_eq!(memory::free_count(), baseline);
    }
    assert!(REUSE_FAULT.load(Ordering::Acquire));
    crate::log!("VM_TEST cross-process-reuse PASS fault=1 pattern-intact=1\n");
    EXPECT_FAULT.store(u64::MAX, Ordering::Release);
    assert_eq!(VM_FAULTS.load(Ordering::Acquire), 6);
    crate::log!(
        "VM_TEST faults PASS reserved=1 released=1 released-local=1 readonly=1 nx=1 rx=1\n"
    );

    if cpus > 1 {
        for (image, expected) in [
            (b"/tests/vm_protect_write".as_slice(), 7),
            (b"/tests/vm_protect_exec".as_slice(), 21),
        ] {
            spawn(image, b'T', 0);
            wait_for_peer(driver, crate::qualification::quiescent);
            assert_eq!(PROTECT_FAULT.swap(0, Ordering::AcqRel), expected);
            assert!(PROTECT_REVOKED.swap(false, Ordering::AcqRel));
            let base = PROTECT_PRIMED.swap(0, Ordering::AcqRel);
            assert_ne!(base, 0);
            assert_eq!(memory::free_count(), baseline);
            assert_eq!(memory::committed_count(), committed);
            crate::log!(
                "VM_TEST M46a remote protection PASS va={base:#x} primed_cpu=1 revoke_cpu=0 fault_cpu=1 cpl=3 error={expected}\n"
            );
        }
        surface_exit_retention(baseline, committed);
        // Acquire every disk-backed image before holding CPU0's interrupts.
        // The virtio worker needed by construction runs on that same CPU.
        let [first, second, third] =
            core::array::from_fn(|_| task::construct(b"/tests/exit", b'E').unwrap());
        migrate(1);
        ARM_PARK.store(true, Ordering::Release);
        // SAFETY: each discard consumes a distinct unpublished task.
        unsafe { task::discard(first) };
        wait(|| PARK_READY.load(Ordering::Acquire));
        let publications = WAKE_PUBLICATIONS.load(Ordering::Acquire);
        ARM_CLAIM.store(true, Ordering::Release);
        // SAFETY: the private second task meets Parking without publishing the live worker.
        unsafe { task::discard(second) };
        PARK_RELEASE.store(true, Ordering::Release);
        wait(|| CLAIM_READY.load(Ordering::Acquire));
        // SAFETY: the private third task meets Ready while the sole token is between locks.
        unsafe { task::discard(third) };
        CLAIM_RELEASE.store(true, Ordering::Release);
        wait_for_peer(driver, crate::qualification::quiescent);
        assert_eq!(WAKE_PUBLICATIONS.load(Ordering::Acquire), publications + 1);
        assert_eq!(memory::free_count(), baseline);
        crate::log!("VM_TEST reaper-races PASS parking=1 ready-claim=1 publication=1\n");
    }

    migrate(0);
    let quantum = arch::qualification_quantum(None);
    let preempt = task::REAP_PREEMPT.load(Ordering::Relaxed);
    // Driver and reaper share CPU 0. Running this syscall continuation while
    // destruction is still active proves a real switch and unrelated progress.
    wait(|| {
        if task::REAP_ACTIVE.load(Ordering::Acquire)
            && task::REAP_PREEMPT.load(Ordering::Relaxed) > preempt
        {
            return true;
        }
        // If a teardown finished within one quantum, start another one.
        if task::LIVE.load(Ordering::Acquire) == 1
            && task::REAP_PENDING.load(Ordering::Acquire) == 0
        {
            spawn(b"/tests/vm_retire".as_slice(), b'L', 0);
        }
        false
    });

    wait_for_peer(driver, crate::qualification::quiescent);
    assert_eq!(memory::free_count(), baseline);
    assert!(
        task::REAP_PREEMPT.load(Ordering::Relaxed) > preempt,
        "large destruction was not observed preempting"
    );
    arch::qualification_quantum(Some(quantum));
    crate::log!(
        "VM_TEST reaper-preempt PASS survivor-progress=1 count={}\n",
        task::REAP_PREEMPT.load(Ordering::Relaxed) - preempt
    );

    if memory::free_count() < 32768 {
        spawn(b"/tests/vm_exhaust_exit".as_slice(), b'O', 0);
        let mut head = 0;
        while let Ok(f) = memory::Frame::alloc() {
            // SAFETY: exclusive temporary pressure list; next stored before ownership transfer.
            unsafe {
                f.test_store(head);
            }
            head = f.into_raw();
        }
        assert_eq!(memory::free_count(), 0);
        // Leave exactly one frame for the failed constructor's retirement shell.
        // SAFETY: driver owns this pressure list, and reads next before releasing its head.
        unsafe {
            let f = memory::Frame::from_raw(head);
            head = f.test_load();
            drop(f);
        }
        assert!(task::construct(b"/tests/exit".as_slice(), b'E').is_err());
        wait_for_peer(driver, || task::REAP_PENDING.load(Ordering::Acquire) == 0);
        while let Ok(f) = memory::Frame::alloc() {
            // SAFETY: retain every returned frame in the same uniquely owned list.
            unsafe {
                f.test_store(head);
            }
            head = f.into_raw();
        }
        assert_eq!(memory::free_count(), 0);
        OOM_EXIT.store(true, Ordering::Release);
        wait_for_peer(driver, crate::qualification::quiescent); // No pressure frame is returned until the worker has been destroyed.
        while head != 0 {
            // SAFETY: pressure list is still exclusively driver-owned.
            unsafe {
                let f = memory::Frame::from_raw(head);
                head = f.test_load();
                drop(f);
            }
        }
        assert_eq!(memory::free_count(), baseline);
        crate::log!("VM_TEST zero-free-retire PASS failed-shell=1 exit=1 reclaimed=1\n");
    } else {
        crate::log!("VM_TEST zero-free-retire SKIP dedicated-low-memory-case\n");
    }

    let locks = FRAME_BATCH_LOCKS.load(Ordering::Relaxed);
    let contention = FRAME_BATCH_COLLISIONS.load(Ordering::Relaxed);
    let stress_quantum = arch::qualification_quantum(None);
    crate::log!("VM_PARALLEL_BEGIN workers={}\n", cpus.min(4));
    for pressure in [false, true] {
        PRESSURE_RELEASED.store(false, Ordering::Release);
        let half = HALF_DONE.load(Ordering::Acquire);
        let recovered = RECOVERED.load(Ordering::Acquire);
        let mut head = 0;
        if pressure {
            // Each worker requests 2 MiB plus page-table backing. Leave at
            // most its data-page budget so even serially scheduled workers
            // encounter real ENOMEM before the driver releases pressure.
            // Independent-Space overlap is verified separately by PAIR_DONE.
            while memory::free_count() > 2 * 1024 * 1024 / PAGE {
                let f = memory::Frame::alloc().unwrap();
                // SAFETY: owned frame is an intrusive pressure-storage node.
                unsafe {
                    f.test_store(head);
                }
                head = f.into_raw();
            }
        }
        let done = DONE.load(Ordering::Acquire);

        for cpu in 0..cpus.min(4) {
            spawn(b"/tests/vm_worker".as_slice(), b'M', cpu);
        }
        wait_for_peer(driver, || {
            HALF_DONE.load(Ordering::Acquire) == half + cpus.min(4) as u64
        });
        while head != 0 {
            // SAFETY: the driver owns every pressure frame; read link before returning it.
            unsafe {
                let f = memory::Frame::from_raw(head);
                head = f.test_load();
                drop(f);
            }
        }
        if pressure {
            PRESSURE_RELEASED.store(true, Ordering::Release);
            wait_for_peer(driver, || {
                RECOVERED.load(Ordering::Acquire) >= recovered + cpus.min(4) as u64
            });
            crate::log!(
                "VM_TEST pressure-recovery PASS successful={}\n",
                RECOVERED.load(Ordering::Acquire) - recovered
            );
        }
        if !pressure {
            CHURN_ARMED.store(true, Ordering::Release);
            // Ordinary workers remain live while short-lived processes leave
            // resident regions to the production reaper.
            for _ in 0..4 {
                spawn(b"/tests/vm_churn".as_slice(), b'H', 0);
            }
        }
        wait_for_peer(driver, || {
            DONE.load(Ordering::Acquire) == done + cpus.min(4) as u64
        });
        wait_for_peer(driver, crate::qualification::quiescent);
        assert_eq!(
            memory::free_count(),
            baseline,
            "VM retirement baseline leak"
        );
    }
    migrate(0);
    arch::qualification_quantum(Some(stress_quantum));
    crate::log!(
        "VM_TEST M21 frame_batch_locks={} contended={}\n",
        FRAME_BATCH_LOCKS.load(Ordering::Relaxed) - locks,
        FRAME_BATCH_COLLISIONS.load(Ordering::Relaxed) - contention
    );
    assert!(
        CHURN_OVERLAP.load(Ordering::Acquire),
        "no retirement while VM workers live"
    );
    crate::log!("VM_TEST churn-overlap PASS successful-worker-during-destruction=1\n");
    if cpus > 1 {
        assert!(PAIR_DONE.load(Ordering::Acquire));
        crate::log!("VM_TEST independent-vm PASS distinct-cpus=1\n");
    }
    assert!(MIGRATIONS.load(Ordering::Relaxed) > 0);
    assert!(
        VM_TIMERS.load(Ordering::Relaxed) > 0,
        "no involuntary preemption inside live VM call"
    );
    if cpus > 1 {
        assert!(
            FAILURES.load(Ordering::Relaxed) > 0,
            "pressure produced no expected allocation failure"
        );
    }
    crate::log!(
        "VM_PARALLEL_DONE progress={} migrations={} timer_preempt={} allocation_failures={} baseline={}\n",
        PROGRESS.load(Ordering::Relaxed),
        MIGRATIONS.load(Ordering::Relaxed),
        VM_TIMERS.load(Ordering::Relaxed),
        FAILURES.load(Ordering::Relaxed),
        baseline
    );
    for counter in PHASE_TIMERS.iter().skip(1) {
        assert!(
            counter.load(Ordering::Relaxed) > 0,
            "missing VM operation preemption"
        );
    }
    crate::log!(
        "VM_TEST operation-preemption PASS allocate={} release={} rollback={}\n",
        PHASE_TIMERS[1].load(Ordering::Relaxed),
        PHASE_TIMERS[2].load(Ordering::Relaxed),
        PHASE_TIMERS[3].load(Ordering::Relaxed)
    );
    assert_eq!(
        memory::committed_count(),
        committed,
        "SMP commitment accounting leak"
    );
    crate::log!("COMMIT_TEST accounting PASS smp=1 rollback=1 release=1 retirement=1\n");
    crate::log!("VM_TEST ownership PASS allocated-free=1 private-pte-references=1\n");
    crate::log!("VM_TEST stress PASS isolation=1 zero-reuse=1 retirement=1 pressure=1\n");
}
