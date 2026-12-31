//! M8b guest qualification. Ring-3 probes use production named opens and sync
//! calls; hooks only expose progress and choose race/cancellation timing.
use super::*;
use crate::memory::{self, Frame};
use core::sync::atomic::AtomicU64;
struct Probe {
    id: AtomicU64,
    stage: AtomicU64,
    gate: AtomicU64,
    queued: AtomicBool,
    publications: AtomicU64,
}
impl Probe {
    const fn new() -> Self {
        Self {
            id: AtomicU64::new(0),
            stage: AtomicU64::new(0),
            gate: AtomicU64::new(0),
            queued: AtomicBool::new(false),
            publications: AtomicU64::new(0),
        }
    }
}
static PROBES: [Probe; 3] = [Probe::new(), Probe::new(), Probe::new()];
fn wait(mut ready: impl FnMut() -> bool) {
    let deadline = arch::by_index(0).ticks.load(Ordering::Relaxed) + 15000;
    while !ready() {
        assert!(
            arch::by_index(0).ticks.load(Ordering::Relaxed) < deadline,
            "M8b deadline"
        );
        core::hint::spin_loop();
    }
}
fn quiesce() {
    wait(crate::qualification::quiescent);
}
fn probe(t: &Task) -> Option<&'static Probe> {
    PROBES.iter().find(|p| p.id.load(Ordering::Acquire) == t.id)
}
pub fn registered(t: &Task) {
    if let Some(p) = probe(t) {
        p.queued.store(true, Ordering::Release);
    }
}
pub fn hook(t: &Task, trap: &mut task::Trap) {
    if trap.rdi == 4 {
        wait(|| HANDOFF_REACHED.load(Ordering::Acquire));
        let victim = RETIRE_TARGET.load(Ordering::Acquire) as *mut Task;
        // SAFETY: test retains the sole unscheduled Task owner through DONE.
        unsafe {
            (*victim).space.exit_admission(0);
            (*victim).space.complete(victim);
        }
        RETIRE_DONE.store(true, Ordering::Release);
        trap.rax = 0;
        return;
    }
    let p = probe(t).expect("registered sync probe");
    let stage = trap.rdi;
    assert!((1..=3).contains(&stage));
    p.stage.store(stage, Ordering::Release);
    if stage != 3 {
        wait(|| p.gate.load(Ordering::Acquire) >= stage);
    }
    trap.rax = 0;
}
fn spawn(dir: &Shared<Object>, index: usize, mode: u64) -> Shared<Process> {
    spawn_image(dir, index, mode, b"/tests/sync_probe".as_slice())
}
fn spawn_image(dir: &Shared<Object>, index: usize, mode: u64, image: &[u8]) -> Shared<Process> {
    let p = task::construct(image, b'S').unwrap();
    let observation = &PROBES[index];
    observation.stage.store(0, Ordering::Relaxed);
    observation.gate.store(0, Ordering::Relaxed);
    observation.queued.store(false, Ordering::Relaxed);
    observation.publications.store(0, Ordering::Relaxed);
    // SAFETY: private constructed process; take observer before runnable transfer.
    unsafe {
        observation.id.store((*p).id, Ordering::Release);
        let h = install(&(*p).space, dir.clone(), 3).unwrap();
        (*p).startup_record(0, h, mode);
        let process = (*p).space.clone();
        task::publish(p, index % arch::CPU_COUNT.load(Ordering::Acquire) as usize);
        process
    }
}
fn gate(index: usize, value: u64) {
    PROBES[index].gate.store(value, Ordering::Release);
}
fn stage(index: usize, value: u64) {
    wait(|| PROBES[index].stage.load(Ordering::Acquire) >= value);
}
fn queued(index: usize) {
    wait(|| PROBES[index].queued.load(Ordering::Acquire));
}
fn write(t: &Task, base: u64, bytes: &[u8]) {
    t.space.resident().unwrap().write(base, bytes).unwrap();
}
fn call(t: &Task, base: u64, n: u64, words: &[u64]) -> Result<u64, i64> {
    // SAFETY: native fixed-width LE descriptor, live across synchronous copy.
    write(t, base, unsafe {
        core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 8)
    });
    crate::ipc::syscall(t, n, base)
}
fn publish(t: &Task, base: u64, dir: u64, h: u64, rights: u64) -> Result<u64, i64> {
    write(t, base + 128, b"sync");
    call(t, base, 18, &[64, 1, 0, dir, base + 128, 4, h, rights])
}
fn open(t: &Task, base: u64, dir: u64, kind: u64, rights: u64) -> Result<u64, i64> {
    write(t, base + 128, b"sync");
    call(t, base, 19, &[64, 1, 0, dir, base + 128, 4, kind, rights])
}
fn unlink(t: &Task, binding: u64) {
    assert_eq!(crate::ipc::syscall(t, 20, binding), Ok(0));
    close(&t.space, binding).unwrap();
}
struct Pressure(u64);
impl Pressure {
    fn new() -> Self {
        let mut p = Self(0);
        while let Ok(f) = Frame::alloc() {
            // SAFETY: private intrusive frame list owns all nodes.
            unsafe {
                f.test_store(p.0);
            }
            p.0 = f.into_raw();
        }
        assert_eq!(memory::free_count(), 0);
        p
    }
}
impl Drop for Pressure {
    fn drop(&mut self) {
        while self.0 != 0 {
            // SAFETY: each retained list node owns exactly one frame.
            unsafe {
                let f = Frame::from_raw(self.0);
                self.0 = f.test_load();
                drop(f);
            }
        }
    }
}
fn make(kind: u8) -> Shared<Object> {
    let o = Object::new(kind, 0).unwrap();
    // SAFETY: unpublished object, before sharing with handles/names.
    unsafe {
        (*o.data.get()).maximum = 1;
    }
    o
}
pub fn integration() {
    quiesce();
    // SAFETY: current execution pins the driver throughout the suite.
    let t = unsafe { &*task::current() };
    let initial = memory::free_count();
    let initial_heap = crate::heap::counts();
    // SAFETY: driver owns its process and resulting committed scratch interval.
    let base = unsafe { t.space.vm_call(3, 0, 4096, 3).unwrap() };
    let directory = crate::ipc::Directory::new().unwrap();
    let dir = Object::ipc(
        crate::ipc::DIRECTORY,
        crate::ipc::Kind::Directory(directory.clone()),
    )
    .unwrap();
    let dh = install(&t.space, dir.clone(), 3).unwrap();
    let baseline = memory::free_count();
    for kind in [1, 3] {
        let o = make(kind);
        let h = install(&t.space, o.clone(), 7).unwrap();
        // Exercise every fallible publication/open site, including backing and
        // output-handle provisioning. Failed calls leave no name or reference.
        let before = memory::free_count();
        let mut sites = 0;
        let binding = loop {
            let heap_before_failure = crate::heap::counts();
            crate::ipc::storage_tests::fail_after(sites);
            let result = publish(t, base, dh, h, 6);
            crate::ipc::storage_tests::fail_after(u64::MAX);
            if let Ok(b) = result {
                break b;
            }
            assert_eq!(result, Err(-12));
            assert_eq!(memory::free_count(), before);
            assert_eq!(crate::heap::counts(), heap_before_failure);
            sites += 1;
        };
        assert_eq!(open(t, base, dh, if kind == 1 { 3 } else { 1 }, 6), Err(-9));
        assert_eq!(open(t, base, dh, kind as u64, 7), Err(-13));
        let before_open = memory::free_count();
        let mut open_sites = 0;
        let reduced = loop {
            let heap_before_failure = crate::heap::counts();
            crate::ipc::storage_tests::fail_after(open_sites);
            let result = open(t, base, dh, kind as u64, 2);
            crate::ipc::storage_tests::fail_after(u64::MAX);
            if let Ok(h) = result {
                break h;
            }
            assert_eq!(result, Err(-12));
            assert_eq!(memory::free_count(), before_open);
            assert_eq!(crate::heap::counts(), heap_before_failure);
            open_sites += 1;
        };
        assert_eq!(
            syscall(t, if kind == 1 { 12 } else { 16 }, reduced),
            Err(-13)
        );
        assert_eq!(publish(t, base, dh, reduced, 6), Err(-13));
        close(&t.space, reduced).unwrap();
        assert_eq!(
            syscall(t, if kind == 1 { 11 } else { 15 }, reduced),
            Err(-9)
        );
        assert_eq!(crate::ipc::syscall(t, 20, h), Err(-22));
        assert_eq!(syscall(t, if kind == 1 { 15 } else { 11 }, h), Err(-9));
        let pressure = Pressure::new();
        if kind == 1 {
            assert_eq!(syscall(t, 10, h), Ok(0));
            assert_eq!(syscall(t, 12, h), Ok(0));
            assert_eq!(syscall(t, 11, h), Ok(0));
            assert_eq!(syscall(t, 12, h), Ok(0));
        } else {
            assert_eq!(syscall(t, 16, h), Ok(0));
            assert_eq!(syscall(t, 16, h), Err(-75));
            assert_eq!(syscall(t, 15, h), Ok(0));
        }
        assert_eq!(memory::free_count(), 0);
        drop(pressure);
        unlink(t, binding);
        close(&t.space, h).unwrap();
        drop(o);
        assert_eq!(memory::free_count(), baseline);
        crate::log!(
            "M8B_TEST abi PASS type={} rights=1 stale=1 wrong-type=1 publish-sites={} open-sites={} exact=1\n",
            kind,
            sites,
            open_sites
        );
    }
    let rust = spawn_image(&dir, 0, 0, b"/tests/sync_binding_rust".as_slice());
    stage(0, 3);
    quiesce();
    drop(rust);
    task::drain_retirement();
    assert_eq!(memory::free_count(), baseline);
    crate::log!("M8B_TEST rust-binding PASS types=2 rights=1 unlink=1 exact=1\n");
    contention(t, base, &dir, dh, baseline);
    lifetime(t, base, &dir, dh, baseline);
    semaphore_lifetime(t, base, &dir, dh, baseline);
    parking_cancel(t, base, &dir, dh, baseline);
    cancelled_release(t, base, &dir, dh, baseline);
    retirement(t, baseline);
    handoff_retirement(t, baseline);
    teardown(t, base, baseline);
    directory.teardown();
    close(&t.space, dh).unwrap();
    drop(dir);
    drop(directory);
    // SAFETY: driver releases the whole private scratch interval it owns.
    unsafe {
        t.space.vm_call(4, base, 4096, 0).unwrap();
    }
    assert_eq!(memory::free_count(), initial);
    assert_eq!(crate::heap::counts(), initial_heap);
    crate::log!("M8B_TEST cleanup PASS exact=1 baseline={}\n", initial);
}
fn contention(t: &Task, base: u64, dir: &Shared<Object>, dh: u64, baseline: u64) {
    for kind in [1, 3] {
        let o = make(kind);
        let h = install(&t.space, o.clone(), 7).unwrap();
        let binding = publish(t, base, dh, h, 6).unwrap();
        if kind == 1 {
            assert_eq!(syscall(t, 10, h), Ok(0));
        }
        let mut peers = [None, None, None];
        for (i, peer) in peers.iter_mut().enumerate() {
            *peer = Some(spawn(dir, i, if kind == 1 { 0 } else { 1 }));
            stage(i, 1);
            gate(i, 1);
            queued(i);
        }
        // Cancel one process while two independent peers remain queued.
        peers[0].as_ref().unwrap().terminate();
        // Remove discovery and close the last releasing handle after pinning an
        // alias. Existing calls must not be revoked by either operation.
        unlink(t, binding);
        let alias = install(&t.space, o.clone(), 7).unwrap();
        close(&t.space, h).unwrap();
        let pressure = Pressure::new();
        assert_eq!(syscall(t, if kind == 1 { 12 } else { 16 }, alias), Ok(0));
        stage(1, 2);
        assert_eq!(PROBES[2].stage.load(Ordering::Acquire), 1);
        // Grant has committed. Cancellation now abandons mutex ownership, but
        // semaphore death must not restore the already consumed permit.
        if kind == 1 {
            gate(1, 2);
            stage(1, 3);
            stage(2, 2);
            gate(2, 2);
            stage(2, 3);
        } else {
            peers[1].as_ref().unwrap().terminate();
            gate(1, 2);
            assert_eq!(syscall(t, 16, alias), Ok(0));
            stage(2, 2);
            gate(2, 2);
            stage(2, 3);
        }
        quiesce();
        drop(peers);
        task::drain_retirement();
        if kind == 3 {
            assert_eq!(syscall(t, 16, alias), Err(-75));
            assert_eq!(syscall(t, 15, alias), Ok(0));
        }
        drop(pressure);
        close(&t.space, alias).unwrap();
        drop(o);
        assert_eq!(memory::free_count(), baseline);
        crate::log!(
            "M8B_TEST contention PASS type={} fifo=1 cancelled-peer=1 unlink=1 close=1 zero-free=1 exact=1\n",
            kind
        );
    }
}
fn lifetime(t: &Task, base: u64, dir: &Shared<Object>, dh: u64, baseline: u64) {
    // Publisher exits while a peer owns the mutex. Publication and ownership
    // references independently retain state; publisher death is not owner death.
    let publisher = spawn(dir, 0, 10);
    stage(0, 1);
    gate(0, 1);
    stage(0, 2);
    let binding = call(t, base, 19, &[64, 1, 2, dh, base + 128, 4, 1, 6]).unwrap();
    let o = lookup(&t.space, binding, 1, 0).unwrap();
    let owner = spawn(dir, 1, 6);
    stage(1, 1);
    gate(1, 1);
    stage(1, 2);
    let waiter = spawn(dir, 2, 8);
    stage(2, 1);
    gate(2, 1);
    queued(2);
    gate(0, 2);
    wait(|| publisher.terminating.load(Ordering::Acquire));
    // Condition and ownership can be inspected without process locks.
    {
        let _s = o.condition.lock();
        // SAFETY: condition pins the committed owner identity until detachment.
        unsafe {
            assert!(!(*o.data.get()).abandoned);
            assert!(!(*o.data.get()).owner.is_null());
        }
    }
    let pressure = Pressure::new();
    assert_eq!(syscall(t, 11, binding), Err(-16));
    // Owner already closed its last handle. Exit must still abandon the object.
    gate(1, 2);
    stage(2, 3);
    quiesce();
    drop(waiter);
    drop(owner);
    drop(publisher);
    task::drain_retirement();
    assert_eq!(syscall(t, 10, binding), Err(-130));
    drop(pressure);
    let peer = spawn(dir, 2, 4);
    stage(2, 1);
    gate(2, 2);
    stage(2, 3);
    quiesce();
    drop(peer);
    task::drain_retirement();
    unlink(t, binding);
    drop(o);
    assert_eq!(memory::free_count(), baseline);
    crate::log!(
        "M8B_TEST lifetime PASS publisher-exit=1 close-owned=1 owner-death=1 reopen-abandoned=1 zero-free=1 exact=1\n"
    );
}
fn retirement(t: &Task, baseline: u64) {
    // Force both serializations at the exact production admission helper,
    // including an empty completed drain before a would-be handoff attachment.
    for grant_first in [false, true] {
        let p = task::construct_thread(t, task::CODE, 0, 4096).unwrap();
        assert!(t.space.add(p));
        let o = make(1);
        if grant_first {
            let _s = o.condition.lock();
            // SAFETY: unpublished/quiescent task owned by test, condition held.
            unsafe {
                assert!(attach_owner(p, &o, &mut *o.data.get()));
            }
        }
        // Test owns this unscheduled task and drives both retirement steps
        // synchronously. Discard below must not repeat either step.
        t.space.exit_admission(0);
        t.space.complete(p);
        {
            let _s = o.condition.lock();
            // SAFETY: p remains exclusively pinned, retirement drained its list.
            unsafe {
                assert!((*p).owned.get().read().is_null());
                assert!((*o.data.get()).owner.is_null());
                assert_eq!((*o.data.get()).abandoned, grant_first);
                assert!(!attach_owner(p, &o, &mut *o.data.get()));
            }
        }
        // Both uncontended syscall paths must also reject the retired candidate.
        let fresh = make(1);
        // SAFETY: sole constructed owner pins p through direct nonblocking calls.
        unsafe {
            let h = install(&(*p).space, fresh.clone(), 7).unwrap();
            assert_eq!(syscall(&*p, 10, h), Err(-125));
            assert_eq!(syscall(&*p, 11, h), Err(-125));
            close(&(*p).space, h).unwrap();
            task::discard_thread(p);
        }
        drop(fresh);
        drop(o);
        quiesce();
        assert_eq!(memory::free_count(), baseline);
        crate::log!(
            "M8B_TEST retirement PASS grant-first={} no-cancel=1 empty-final-drain=1 lock=1 try-lock=1 exact=1\n",
            grant_first as u8
        );
    }
}

static PARK_CANCEL: AtomicU64 = AtomicU64::new(0);
pub fn parking(p: *mut Task) {
    // SAFETY: invoked on the current, pinned continuation, outside conditions.
    let t = unsafe { &*p };
    if PARK_CANCEL
        .compare_exchange(t.id, 0, Ordering::AcqRel, Ordering::Relaxed)
        .is_ok()
    {
        assert_eq!(memory::free_count(), 0);
        assert_eq!(task::test_park_state(t), 1);
        t.space.terminate();
        t.space.terminate();
        assert_eq!(task::test_park_state(t), 3);
    }
}
pub fn publication(t: &Task) {
    if let Some(p) = probe(t) {
        assert_eq!(
            p.publications.fetch_add(1, Ordering::AcqRel),
            0,
            "duplicate sync publication"
        );
    }
}
fn parking_cancel(t: &Task, base: u64, dir: &Shared<Object>, dh: u64, baseline: u64) {
    for kind in [1, 3] {
        let o = make(kind);
        let h = install(&t.space, o.clone(), 7).unwrap();
        let binding = publish(t, base, dh, h, 6).unwrap();
        if kind == 1 {
            assert_eq!(syscall(t, 10, h), Ok(0));
        }
        let victim = spawn(dir, 0, if kind == 1 { 0 } else { 1 });
        stage(0, 1);
        let peer = spawn(dir, 1, if kind == 1 { 0 } else { 1 });
        stage(1, 1);
        gate(1, 1);
        queued(1);
        PARK_CANCEL.store(PROBES[0].id.load(Ordering::Acquire), Ordering::Release);
        let pressure = Pressure::new();
        gate(0, 1);
        wait(|| victim.terminating.load(Ordering::Acquire));
        assert_eq!(syscall(t, if kind == 1 { 12 } else { 16 }, h), Ok(0));
        stage(1, 2);
        gate(1, 2);
        stage(1, 3);
        quiesce();
        assert_eq!(PROBES[0].publications.load(Ordering::Acquire), 1);
        assert_eq!(PROBES[1].publications.load(Ordering::Acquire), 1);
        drop(peer);
        drop(victim);
        task::drain_retirement();
        drop(pressure);
        unlink(t, binding);
        close(&t.space, h).unwrap();
        drop(o);
        assert_eq!(memory::free_count(), baseline);
        crate::log!(
            "M8B_TEST parking PASS type={} cancellation=1 peer-progress=1 publications=2 zero-free=1 exact=1\n",
            kind
        );
    }
}
fn semaphore_lifetime(t: &Task, base: u64, dir: &Shared<Object>, dh: u64, baseline: u64) {
    let publisher = spawn(dir, 0, 11);
    stage(0, 1);
    gate(0, 1);
    stage(0, 2);
    let binding = call(t, base, 19, &[64, 1, 2, dh, base + 128, 4, 3, 6]).unwrap();
    let o = lookup(&t.space, binding, 3, 0).unwrap();
    let peer = spawn(dir, 1, 3);
    stage(1, 1);
    gate(1, 1);
    stage(1, 2);
    gate(0, 2);
    gate(1, 2);
    quiesce();
    drop(publisher);
    drop(peer);
    task::drain_retirement();
    // SAFETY: object condition protects count; both publisher and consumer died.
    {
        let _s = o.condition.lock();
        // SAFETY: this guard protects the shared semaphore count.
        unsafe {
            assert_eq!((*o.data.get()).count, 0);
        }
    }
    let pressure = Pressure::new();
    assert_eq!(syscall(t, 16, binding), Ok(0));
    assert_eq!(syscall(t, 16, binding), Err(-75));
    assert_eq!(syscall(t, 15, binding), Ok(0));
    drop(pressure);
    unlink(t, binding);
    drop(o);
    assert_eq!(memory::free_count(), baseline);
    crate::log!(
        "M8B_TEST semaphore-death PASS publisher=1 consumer=1 no-restored-permits=1 overflow=1 zero-free=1 exact=1\n"
    );
}
fn cancelled_release(t: &Task, base: u64, dir: &Shared<Object>, dh: u64, baseline: u64) {
    for kind in [1, 3] {
        let o = make(kind);
        let h = install(&t.space, o.clone(), 7).unwrap();
        let binding = publish(t, base, dh, h, 6).unwrap();
        let releaser = task::construct(b"/tests/sync_probe".as_slice(), b'R').unwrap();
        // SAFETY: this unscheduled process is exclusively owned; direct calls
        // cannot block. Cancelled release must examine the *waiter's* eligibility.
        let (rh, process) = unsafe {
            let process = (*releaser).space.clone();
            let h = install(&process, o.clone(), 7).unwrap();
            if kind == 1 {
                assert_eq!(syscall(&*releaser, 10, h), Ok(0));
            }
            (h, process)
        };
        let peer = spawn(dir, 0, if kind == 1 { 0 } else { 1 });
        stage(0, 1);
        gate(0, 1);
        queued(0);
        process.terminate();
        let pressure = Pressure::new();
        // SAFETY: test retains sole unscheduled Task owner through release.
        unsafe {
            assert_eq!(
                syscall(&*releaser, if kind == 1 { 12 } else { 16 }, rh),
                Ok(0)
            );
        }
        stage(0, 2);
        gate(0, 2);
        stage(0, 3);
        // SAFETY: consuming the sole unscheduled owner transfers it to reaping.
        unsafe {
            task::discard(releaser);
        }
        quiesce();
        drop(peer);
        drop(process);
        crate::task::drain_retirement();
        drop(pressure);
        unlink(t, binding);
        close(&t.space, h).unwrap();
        drop(o);
        assert_eq!(memory::free_count(), baseline);
        crate::log!(
            "M8B_TEST cancelled-release PASS type={} live-peer=1 zero-free=1 exact=1\n",
            kind
        );
    }
}
fn teardown(t: &Task, base: u64, baseline: u64) {
    for kind in [1, 3] {
        let directory = crate::ipc::Directory::new().unwrap();
        let dir = Object::ipc(
            crate::ipc::DIRECTORY,
            crate::ipc::Kind::Directory(directory.clone()),
        )
        .unwrap();
        let dh = install(&t.space, dir.clone(), 3).unwrap();
        let o = make(kind);
        let h = install(&t.space, o.clone(), 7).unwrap();
        let binding = publish(t, base, dh, h, 6).unwrap();
        if kind == 1 {
            assert_eq!(syscall(t, 10, h), Ok(0));
        }
        let peer = spawn(&dir, 0, if kind == 1 { 0 } else { 1 });
        stage(0, 1);
        gate(0, 1);
        queued(0);
        let pressure = Pressure::new();
        directory.teardown();
        assert_eq!(syscall(t, if kind == 1 { 12 } else { 16 }, h), Ok(0));
        stage(0, 2);
        gate(0, 2);
        stage(0, 3);
        quiesce();
        assert_eq!(crate::ipc::syscall(t, 20, binding), Err(-125));
        drop(peer);
        drop(pressure);
        task::drain_retirement();
        close(&t.space, binding).unwrap();
        close(&t.space, h).unwrap();
        close(&t.space, dh).unwrap();
        drop(o);
        drop(dir);
        drop(directory);
        assert_eq!(memory::free_count(), baseline);
        crate::log!(
            "M8B_TEST directory-teardown PASS type={} pinned-wait=1 existing-handle=1 zero-free=1 exact=1\n",
            kind
        );
    }
}

static RETIRE_TARGET: AtomicU64 = AtomicU64::new(0);
static HANDOFF_REACHED: AtomicBool = AtomicBool::new(false);
static RETIRE_CLOSED: AtomicBool = AtomicBool::new(false);
static RETIRE_DONE: AtomicBool = AtomicBool::new(false);
static GRANT_FIRST: AtomicBool = AtomicBool::new(false);
pub fn admission_closed(p: *mut Task) {
    if p as u64 == RETIRE_TARGET.load(Ordering::Acquire) {
        RETIRE_CLOSED.store(true, Ordering::Release);
    }
}
pub fn handoff_window(p: *mut Task, granted: bool) {
    if p as u64 == RETIRE_TARGET.load(Ordering::Acquire)
        && granted == GRANT_FIRST.load(Ordering::Acquire)
    {
        HANDOFF_REACHED.store(true, Ordering::Release);
        // Other CPU runs the real completion path while this CPU retains the
        // condition: empty drain may finish before grant, but a committed owner
        // must wait for this condition before it can be abandoned.
        wait(|| {
            if granted {
                RETIRE_CLOSED.load(Ordering::Acquire)
            } else {
                RETIRE_DONE.load(Ordering::Acquire)
            }
        });
    }
}
fn handoff_retirement(t: &Task, baseline: u64) {
    if arch::CPU_COUNT.load(Ordering::Acquire) == 1 {
        return;
    }
    for grant_first in [false, true] {
        let p = task::construct_thread(t, task::CODE, 0, 4096).unwrap();
        assert!(t.space.add(p));
        let o = make(1);
        let h = install(&t.space, o.clone(), 7).unwrap();
        assert_eq!(syscall(t, 10, h), Ok(0));
        // Synthetic quiescent candidate tests ownership admission independently
        // of wait cleanup. It is never published or resumed; test owns its life.
        {
            let _s = o.condition.lock();
            // SAFETY: exclusive unscheduled p stays pinned until both CPUs finish.
            unsafe {
                (*p).wait_ticket.store(
                    tests::CONTENTIONS.fetch_add(1, Ordering::AcqRel) + 1,
                    Ordering::Relaxed,
                );
                (*o.data.get()).wait.push(p);
            }
        }
        RETIRE_TARGET.store(p as u64, Ordering::Release);
        HANDOFF_REACHED.store(false, Ordering::Release);
        RETIRE_CLOSED.store(false, Ordering::Release);
        RETIRE_DONE.store(false, Ordering::Release);
        GRANT_FIRST.store(grant_first, Ordering::Release);
        let worker = task::construct(b"/tests/sync_probe".as_slice(), b'R').unwrap();
        // Keep this CPU fixed until unlock finishes. The retirement helper must
        // execute on another CPU because the tested condition keeps IF clear.
        let flags = arch::disable();
        // SAFETY: private worker startup then exclusive transfer to other CPU.
        let process = unsafe {
            (*worker).startup_record(0, 0, 12);
            let process = (*worker).space.clone();
            task::publish(
                worker,
                (arch::cpu().index + 1) % arch::CPU_COUNT.load(Ordering::Acquire) as usize,
            );
            process
        };
        assert_eq!(syscall(t, 12, h), Ok(0));
        arch::restore(flags);
        wait(|| RETIRE_DONE.load(Ordering::Acquire));
        RETIRE_TARGET.store(0, Ordering::Release);
        {
            let _s = o.condition.lock();
            // SAFETY: retirement completed, p still exclusively pinned by test.
            unsafe {
                assert!((*p).owned.get().read().is_null());
                assert!((*o.data.get()).owner.is_null());
                assert_eq!((*o.data.get()).abandoned, grant_first);
            }
        }
        // SAFETY: completed candidate already detached from membership.
        unsafe {
            task::discard_thread(p);
        }
        quiesce();
        drop(process);
        crate::task::drain_retirement();
        close(&t.space, h).unwrap();
        drop(o);
        assert_eq!(memory::free_count(), baseline);
        crate::log!(
            "M8B_TEST handoff-retirement PASS grant-first={} detached-old-owner=1 completed-drain=1 no-late-owner=1 exact=1\n",
            grant_first as u8
        );
    }
}
