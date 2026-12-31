//! Guest checks for sparse demand regions and the production population mechanism.
use crate::{arch, memory, sync::PreemptGuard, task};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use gultall_core::{Error, PAGE};

static POPULATED: AtomicU64 = AtomicU64::new(0);
static FAULT_POPULATED: AtomicU64 = AtomicU64::new(0);
static DONE: AtomicU64 = AtomicU64::new(0);
static DEAD: AtomicU64 = AtomicU64::new(0);
static EXHAUSTED: AtomicU64 = AtomicU64::new(0);
static EXPECT_ERROR: AtomicU64 = AtomicU64::new(u64::MAX);
static READY: AtomicBool = AtomicBool::new(false);
static GO: AtomicBool = AtomicBool::new(false);
static SURVIVE_TARGET: AtomicU64 = AtomicU64::new(u64::MAX);
static COMMIT_READY: AtomicBool = AtomicBool::new(false);
static COMMIT_GO: AtomicBool = AtomicBool::new(false);
static COMMIT_VERIFIED: AtomicBool = AtomicBool::new(false);
static SURVIVED: AtomicU64 = AtomicU64::new(0);
static TIMERS: AtomicU64 = AtomicU64::new(0);
static MIGRATIONS: AtomicU64 = AtomicU64::new(0);
static WATCH_TIMER: AtomicBool = AtomicBool::new(false);
static PAIR_OWNER: AtomicU64 = AtomicU64::new(u64::MAX);
static PAIR_PEER: AtomicBool = AtomicBool::new(false);
static PAIR_DONE: AtomicBool = AtomicBool::new(false);

#[track_caller]
fn wait(mut f: impl FnMut() -> bool) {
    let deadline = crate::clock::monotonic_ns().unwrap() + 20_000_000_000;
    while !f() {
        assert!(
            crate::clock::monotonic_ns().unwrap() < deadline,
            "M4 guest deadline populated={} done={} timers={}",
            POPULATED.load(Ordering::Relaxed),
            DONE.load(Ordering::Relaxed),
            TIMERS.load(Ordering::Relaxed)
        );
        core::hint::spin_loop();
    }
}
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
            "single-CPU demand rendezvous deadline"
        );
        crate::process::sleep_for(task, 1_000_000).unwrap();
    }
}
fn quiesce(task: &task::Task) {
    wait_for_peer(task, crate::qualification::quiescent);
}
fn spawn(image: &[u8], label: u8, cpu: usize) {
    let p = task::construct(image, label).unwrap();
    // SAFETY: transfers the fully initialized private owner to the queue.
    unsafe {
        task::publish(p, cpu);
    }
}
pub fn timer(task: &task::Task) {
    if task.demand_active.load(Ordering::Relaxed) {
        TIMERS.fetch_add(1, Ordering::Relaxed);
    }
}
pub fn populated(fault: bool) {
    POPULATED.fetch_add(1, Ordering::Relaxed);
    if !fault {
        return;
    }
    let count = FAULT_POPULATED.fetch_add(1, Ordering::Relaxed);
    let (source, worker) = {
        let _guard = PreemptGuard::new();
        let p = arch::cpu().current.load(Ordering::Relaxed);
        // SAFETY: guard pins the current task for this immutable label read.
        (arch::cpu().index, unsafe { (*p).label == b'J' })
    };
    if !worker {
        return;
    }
    let cpus = arch::CPU_COUNT.load(Ordering::Relaxed) as usize;
    if cpus > 1 && !PAIR_DONE.load(Ordering::Acquire) {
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
    if WATCH_TIMER.swap(false, Ordering::AcqRel) {
        let before = TIMERS.load(Ordering::Relaxed);
        // Deliberate IF-enabled observation window in qualification only. The
        // hardware timer must suspend a live demand continuation on its own stack.
        wait(|| TIMERS.load(Ordering::Relaxed) > before);
    }
    if cpus > 1 && count & 7 == 0 {
        let _guard = PreemptGuard::new();
        let c = arch::cpu();
        let dest = (c.index + 1) % cpus;
        let p = c.current.load(Ordering::Relaxed);
        // SAFETY: current owner requests migration of this complete continuation.
        unsafe {
            (*p).target.store(dest as u64, Ordering::Relaxed);
            core::arch::asm!("int 0x41");
        }
        // PreemptGuard intentionally prohibits migration, so defer the request
        // until its drop honors pending scheduling, as in vm_tests::migrate.
        drop(_guard);
        MIGRATIONS.fetch_add(1, Ordering::Relaxed);
    }
}
pub fn failed(t: &task::Trap, exhausted: bool) {
    let expected = EXPECT_ERROR.load(Ordering::Acquire);
    if expected != u64::MAX {
        assert_eq!(t.error, expected);
        if exhausted {
            EXHAUSTED.fetch_add(1, Ordering::Release);
        }
        DEAD.fetch_add(1, Ordering::Release);
    }
}
pub fn syscall(task: &task::Task, t: &mut task::Trap) {
    t.rax = match t.rax {
        0x120 => task.id,
        0x121 => {
            DONE.fetch_add(1, Ordering::Release);
            0
        }
        0x123 => {
            READY.store(true, Ordering::Release);
            wait_for_peer(task, || GO.load(Ordering::Acquire));
            0
        }
        0x125 => {
            COMMIT_READY.store(true, Ordering::Release);
            wait_for_peer(task, || COMMIT_GO.load(Ordering::Acquire));
            0
        }
        0x126 => {
            assert_eq!(memory::free_count(), 0);
            COMMIT_VERIFIED.store(true, Ordering::Release);
            0
        }
        0x124 => {
            if DEAD.load(Ordering::Acquire) >= SURVIVE_TARGET.load(Ordering::Acquire) {
                SURVIVED.fetch_add(1, Ordering::Release);
                1
            } else {
                0
            }
        }
        _ => unreachable!(),
    };
}

pub fn mechanisms(task: &task::Task) {
    let baseline = memory::free_count();
    let heap_baseline = crate::heap::counts();
    let root = task.space.cr3().value();
    let nonresident = |base| {
        assert_eq!(task.space.test_counts(base), (0, 0));
        assert_eq!(crate::memory::Space::lookup_root(root, base), Ok(None));
    };
    // SAFETY: sole driver continuation owns this active Space, including metadata.
    let call = |n, a, b, c| unsafe { task.space.vm_call(n, a, b, c) };
    for (a, b, c) in [
        (0, 0, 3),
        (0, 1, 3),
        (0, PAGE, 7),
        (1, PAGE, 3),
        (task::CODE, PAGE, 3),
        (task::USER_STACK - PAGE, PAGE, 3),
    ] {
        assert_eq!(call(5, a, b, c), Err(Error::Invalid));
    }
    memory::fail_after(0);
    assert_eq!(call(5, 0, PAGE, 3), Err(Error::Exhausted));
    memory::fail_after(u64::MAX);
    assert_eq!(memory::free_count(), baseline);
    for existing in [false, true] {
        let reserved = if existing {
            call(2, PAGE, 0, 0).unwrap()
        } else {
            0
        };
        let before = memory::free_count();
        let base = call(5, reserved, PAGE, 3).unwrap();
        assert!((before - u64::from(!existing)..=before).contains(&memory::free_count()));
        assert_eq!(crate::heap::counts().1, heap_baseline.1 + 1);
        nonresident(base);
        assert_eq!(call(5, base, PAGE, 3), Err(Error::Invalid));
        assert_eq!(call(3, base, PAGE, 3), Err(Error::Invalid));
        call(4, base, PAGE, 0).unwrap();
        assert_eq!(memory::free_count(), baseline);
    }
    let reserved = call(2, PAGE, 0, 0).unwrap();
    memory::fail_after(0);
    assert_eq!(call(5, reserved, PAGE, 3), Ok(reserved));
    memory::fail_after(u64::MAX);
    call(4, reserved, PAGE, 0).unwrap();
    // Adjacent regions may share a table; sparse release must preserve neighbors.
    let a = call(5, 0, 2 * PAGE, 3).unwrap();
    let b = call(5, 0, PAGE, 3).unwrap();
    // SAFETY: driver owns both dynamic regions and the active root exclusively.
    unsafe {
        task.space.demand_page(a + PAGE, 2, false).unwrap();
        task.space.demand_page(b, 2, false).unwrap();
        (b as *mut u64).write_volatile(0xdeadbeef);
    }
    call(4, a, 2 * PAGE, 0).unwrap();
    // SAFETY: b remains a live owned RW mapping after releasing its neighbor.
    unsafe {
        assert_eq!((b as *const u64).read_volatile(), 0xdeadbeef);
    }
    call(4, b, PAGE, 0).unwrap();
    assert_eq!(memory::free_count(), baseline);
    // Larger than the guest's RAM and crossing a PML4 boundary. No eager backing.
    let length = 1u64 << 40;
    let base = call(5, 0, length, 3).unwrap();
    assert!((baseline - 1..=baseline).contains(&memory::free_count()));
    assert_eq!(crate::heap::counts().1, heap_baseline.1 + 1);
    nonresident(base);
    let empty = memory::free_count();
    let address = base + (1u64 << 39);
    let mut sites = 0;
    loop {
        memory::fail_after(sites);
        // SAFETY: driver is the sole preemptible execution owner of this Space.
        let result = unsafe { task.space.demand_page(address, 2, false) };
        memory::fail_after(u64::MAX);
        match result {
            Ok(()) => break,
            Err(Error::Exhausted) => assert_eq!(memory::free_count(), empty),
            other => panic!("unexpected demand population result: {:?}", other),
        }
        sites += 1;
    }
    assert_eq!(sites, 4, "leaf plus three intermediate tables");
    // SAFETY: installed RW page in active root owned by this driver.
    unsafe {
        assert_eq!((address as *const u64).read_volatile(), 0);
        (address as *mut u64).write_volatile(u64::MAX);
    }
    let mut bytes = [1u8; 8];
    // SAFETY: sole execution owner; copying a second sparse page populates it.
    unsafe {
        task.space
            .copy_user(base + length - PAGE, &mut bytes)
            .unwrap();
    }
    assert_eq!(bytes, [0u8; 8]);
    assert_eq!(call(4, base, PAGE, 0), Err(Error::Invalid));
    call(4, base, length, 0).unwrap();
    assert_eq!(
        memory::free_count(),
        baseline,
        "sparse release leaked frames"
    );
    for permissions in [1, 5] {
        let base = call(5, 0, PAGE, permissions).unwrap();
        let before = memory::free_count();
        // SAFETY: sole driver continuation uses the production permission checks.
        unsafe {
            assert_eq!(task.space.demand_page(base, 2, false), Err(Error::Invalid));
        }
        assert_eq!(memory::free_count(), before);
        nonresident(base);
        call(4, base, PAGE, 0).unwrap();
    }
    assert_eq!(memory::free_count(), baseline);
    assert_eq!(crate::heap::counts(), heap_baseline);
    crate::log!(
        "DEMAND_TEST mechanisms PASS sparse=1 transitions=1 copy=1 rollback-sites={} baseline={}\n",
        sites,
        baseline
    );
}

pub fn integration(driver: &task::Task) {
    quiesce(driver);
    let cpus = arch::CPU_COUNT.load(Ordering::Acquire) as usize;
    let baseline = memory::free_count();
    let committed = memory::committed_count();
    for (image, error, pages) in [
        (b"/tests/demand_ro_write".as_slice(), 6, 0),
        (b"/tests/demand_ro_present".as_slice(), 7, 1),
        (b"/tests/demand_nx".as_slice(), 20, 0),
        (b"/tests/demand_nx_present".as_slice(), 21, 1),
        (b"/tests/demand_rx".as_slice(), 7, 1),
        (b"/tests/demand_released".as_slice(), 4, 1),
        (b"/tests/demand_boundary".as_slice(), 4, 0),
    ] {
        let before = POPULATED.load(Ordering::Acquire);
        let dead = DEAD.load(Ordering::Acquire);
        EXPECT_ERROR.store(error, Ordering::Release);
        spawn(image, b'F', cpus - 1);
        quiesce(driver);
        assert_eq!(DEAD.load(Ordering::Acquire), dead + 1);
        assert_eq!(POPULATED.load(Ordering::Acquire), before + pages);
        assert_eq!(
            memory::free_count(),
            baseline,
            "demand fault retirement leak"
        );
    }
    EXPECT_ERROR.store(u64::MAX, Ordering::Release);
    crate::log!(
        "DEMAND_TEST permissions PASS forbidden-missing=1 protection=1 nx=1 rx=1 boundary=1 released=1\n"
    );
    let before = POPULATED.load(Ordering::Acquire);
    let faults = FAULT_POPULATED.load(Ordering::Acquire);
    let done = DONE.load(Ordering::Acquire);
    spawn(b"/tests/demand_copy".as_slice(), b'K', 0);
    quiesce(driver);
    assert_eq!(DONE.load(Ordering::Acquire), done + 1);
    assert_eq!(POPULATED.load(Ordering::Acquire), before + 2);
    assert_eq!(FAULT_POPULATED.load(Ordering::Acquire), faults);
    assert_eq!(memory::free_count(), baseline);
    crate::log!("DEMAND_TEST copy PASS nonresident=1 crossing=1 hardware-faults=0\n");

    let quantum = arch::qualification_quantum(None);
    let before = FAULT_POPULATED.load(Ordering::Acquire);
    let done = DONE.load(Ordering::Acquire);
    WATCH_TIMER.store(true, Ordering::Release);
    for cpu in 0..cpus.min(4) {
        spawn(b"/tests/demand_worker".as_slice(), b'J', cpu);
    }
    quiesce(driver);
    assert_eq!(DONE.load(Ordering::Acquire), done + cpus.min(4) as u64);
    assert_eq!(
        FAULT_POPULATED.load(Ordering::Acquire),
        before + 128 * cpus.min(4) as u64
    );
    assert_eq!(memory::free_count(), baseline);
    assert!(TIMERS.load(Ordering::Acquire) > 0);
    if cpus > 1 {
        assert!(MIGRATIONS.load(Ordering::Acquire) > 0);
        assert!(PAIR_DONE.load(Ordering::Acquire));
    }
    // A second process reuses reclaimed frames and leaves sparse mappings to Drop.
    let done = DONE.load(Ordering::Acquire);
    spawn(b"/tests/demand_retire".as_slice(), b'J', 0);
    quiesce(driver);
    assert_eq!(DONE.load(Ordering::Acquire), done + 1);
    assert_eq!(
        FAULT_POPULATED.load(Ordering::Acquire),
        before + 128 * (cpus.min(4) as u64 + 1)
    );
    assert_eq!(memory::free_count(), baseline);
    arch::qualification_quantum(Some(quantum));
    crate::log!(
        "DEMAND_TEST smp PASS workers={} faults={} timers={} migrations={} independent={} state-preserved=1 baseline={}\n",
        cpus.min(4),
        FAULT_POPULATED.load(Ordering::Acquire) - before,
        TIMERS.load(Ordering::Acquire),
        MIGRATIONS.load(Ordering::Acquire),
        u64::from(PAIR_DONE.load(Ordering::Acquire)),
        baseline
    );

    // Copy-time exhaustion returns -12 through the real console syscall.
    for site in 0..5 {
        READY.store(false, Ordering::Release);
        GO.store(false, Ordering::Release);
        let done = DONE.load(Ordering::Acquire);
        let dead = DEAD.load(Ordering::Acquire);
        spawn(b"/tests/demand_copy_oom".as_slice(), b'K', 0);
        wait_for_peer(driver, || READY.load(Ordering::Acquire));
        memory::fail_after(site);
        GO.store(true, Ordering::Release);
        quiesce(driver);
        memory::fail_after(u64::MAX);
        assert_eq!(DONE.load(Ordering::Acquire), done + 1);
        assert_eq!(DEAD.load(Ordering::Acquire), dead);
        assert_eq!(memory::free_count(), baseline);
    }
    crate::log!("DEMAND_TEST copy-exhaustion PASS sites=5 errno=-12 alive=1 reclaimed=1\n");

    // Every partial hardware-fault allocation failure must retire without leaks.
    // Failure injection is installed only after the victim has its metadata.
    for site in 0..4 {
        READY.store(false, Ordering::Release);
        GO.store(false, Ordering::Release);
        let exhausted = EXHAUSTED.load(Ordering::Acquire);
        EXPECT_ERROR.store(6, Ordering::Release);
        spawn(b"/tests/demand_oom".as_slice(), b'O', cpus - 1);
        wait_for_peer(driver, || READY.load(Ordering::Acquire));
        memory::fail_after(site);
        GO.store(true, Ordering::Release);
        quiesce(driver);
        memory::fail_after(u64::MAX);
        assert_eq!(EXHAUSTED.load(Ordering::Acquire), exhausted + 1);
        assert_eq!(memory::free_count(), baseline);
    }
    crate::log!("DEMAND_TEST fault-rollback PASS sites=4 reclaimed=1\n");

    // The survivor commits untouched pages before pressure. Both it and the
    // victim are fully constructed before the driver exhausts actual RAM.
    READY.store(false, Ordering::Release);
    GO.store(false, Ordering::Release);
    COMMIT_READY.store(false, Ordering::Release);
    COMMIT_GO.store(false, Ordering::Release);
    COMMIT_VERIFIED.store(false, Ordering::Release);
    let current = {
        let _guard = PreemptGuard::new();
        arch::cpu().current.load(Ordering::Relaxed)
    };
    // SAFETY: driver's sole continuation owns its active Space across preemption.
    let call = |n, a, b, c| unsafe { (*current).space.vm_call(n, a, b, c) };
    let reserved = call(2, PAGE, 0, 0).unwrap();
    let exhausted = EXHAUSTED.load(Ordering::Acquire);
    let survived = SURVIVED.load(Ordering::Acquire);
    SURVIVE_TARGET.store(DEAD.load(Ordering::Acquire) + 1, Ordering::Release);
    let victim = task::construct(b"/tests/demand_oom", b'O').unwrap();
    let survivor = task::construct(b"/tests/demand_survivor", b'Z').unwrap();
    let prepared_commitment = memory::committed_count();
    // SAFETY: both processes are fully constructed and privately owned here.
    unsafe {
        task::publish(victim, cpus - 1);
        task::publish(survivor, 0);
    }
    wait_for_peer(driver, || {
        READY.load(Ordering::Acquire) && COMMIT_READY.load(Ordering::Acquire)
    });
    assert_eq!(memory::committed_count(), prepared_commitment + 257);
    let mut head = 0;
    while let Ok(frame) = memory::Frame::alloc() {
        // SAFETY: uniquely owned temporary pressure list, never mapped to a user.
        unsafe {
            frame.test_store(head);
        }
        head = frame.into_raw();
    }
    assert_eq!(memory::free_count(), 0);
    assert_eq!(call(3, 0, PAGE, 3), Err(Error::Exhausted));
    assert_eq!(call(3, reserved, PAGE, 3), Err(Error::Exhausted));
    assert_eq!(memory::free_count(), 0);
    assert_eq!(memory::committed_count(), prepared_commitment + 257);
    let faults = FAULT_POPULATED.load(Ordering::Acquire);
    let populated = POPULATED.load(Ordering::Acquire);
    COMMIT_GO.store(true, Ordering::Release);
    wait_for_peer(driver, || COMMIT_VERIFIED.load(Ordering::Acquire));
    assert_eq!(FAULT_POPULATED.load(Ordering::Acquire), faults);
    assert_eq!(POPULATED.load(Ordering::Acquire), populated);
    // Only after the committed survivor has verified every page at zero free
    // frames do we release the demand victim to its real hardware fault.
    GO.store(true, Ordering::Release);
    quiesce(driver);
    assert_eq!(EXHAUSTED.load(Ordering::Acquire), exhausted + 1);
    assert_eq!(SURVIVED.load(Ordering::Acquire), survived + 1);
    while head != 0 {
        // SAFETY: driver still owns every pressure frame; read link before release.
        unsafe {
            let frame = memory::Frame::from_raw(head);
            head = frame.test_load();
            drop(frame);
        }
    }
    EXPECT_ERROR.store(u64::MAX, Ordering::Release);
    assert_eq!(memory::committed_count(), committed);
    // A failed conversion preserved the reservation. Actual reclaimed storage
    // makes this same conversion succeed again, without a replacement path.
    assert_eq!(call(3, reserved, PAGE, 3).unwrap(), reserved);
    assert_eq!(memory::committed_count(), committed + 1);
    call(4, reserved, PAGE, 0).unwrap();
    assert_eq!(memory::committed_count(), committed);
    assert_eq!(memory::free_count(), baseline);
    crate::log!(
        "COMMIT_TEST pressure PASS pages=257 untouched=1 zero-free=1 failure=-12 preserved=1 recovered=1 accounting=1\n"
    );
    crate::log!(
        "DEMAND_TEST exhaustion PASS zero-free=1 process-local=1 survivor=1 reclaimed=1 baseline={}\n",
        baseline
    );
}
