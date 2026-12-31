//! M8c production-call qualification. These hooks observe/control guest timing;
//! they never provide transport, handle installation or application computation.
use super::*;
use crate::memory::Frame;
use core::sync::atomic::{AtomicBool, AtomicU64};
static TARGET: AtomicU64 = AtomicU64::new(0);
static STAGE: AtomicU64 = AtomicU64::new(0);
static REACHED: AtomicBool = AtomicBool::new(false);
static RELEASE: AtomicBool = AtomicBool::new(false);
static SUCCESS: AtomicBool = AtomicBool::new(false);
static FIRST: AtomicU64 = AtomicU64::new(0);
static COUNT: AtomicU64 = AtomicU64::new(0);
static SECOND: AtomicU64 = AtomicU64::new(0);
static READY_SENDS: AtomicU64 = AtomicU64::new(0);
static SEND_OK: AtomicU64 = AtomicU64::new(0);
static CYCLES: AtomicU64 = AtomicU64::new(0);
static SYSCALL_BASELINE: AtomicU64 = AtomicU64::new(0);
pub(crate) fn checkpoint(t: &Task, stage: u64, first: u64, count: u64) {
    if stage == 6
        && STAGE.load(Ordering::Acquire) == 6
        && [
            TARGET.load(Ordering::Acquire),
            SECOND.load(Ordering::Acquire),
        ]
        .contains(&t.id)
    {
        READY_SENDS.fetch_add(1, Ordering::Release);
        wait(|| RELEASE.load(Ordering::Acquire));
        return;
    }
    if t.id != TARGET.load(Ordering::Acquire) || stage != STAGE.load(Ordering::Acquire) {
        return;
    }
    FIRST.store(first, Ordering::Relaxed);
    COUNT.store(count, Ordering::Relaxed);
    REACHED.store(true, Ordering::Release);
    wait(|| RELEASE.load(Ordering::Acquire));
}
fn wait(mut f: impl FnMut() -> bool) {
    let deadline = arch::by_index(0).ticks.load(Ordering::Relaxed) + 15000;
    while !f() {
        assert!(
            arch::by_index(0).ticks.load(Ordering::Relaxed) < deadline,
            "M8c deadline"
        );
        core::hint::spin_loop();
    }
}
// Shared kernel VA tables remain provisioned after their leaf owners retire.
// Include that permanent allocator backing when comparing exact test budgets.
fn available_frame_budget() -> u64 {
    let free = memory::free_count();
    free + memory::kernel_va::table_frames()
}

fn quiesce() {
    wait(crate::qualification::quiescent);
}
pub(crate) fn hook(t: &Task, trap: &mut task::Trap) {
    match trap.rdi {
        1 => SUCCESS.store(true, Ordering::Release),
        2 => {
            SEND_OK.fetch_add(1, Ordering::Release);
        }
        3 => {
            CYCLES.fetch_add(1, Ordering::Release);
        }
        4 => {
            wait(crate::qualification::retirement_idle);
            SYSCALL_BASELINE.store(available_frame_budget(), Ordering::Release);
        }
        5 => {
            wait(crate::qualification::retirement_idle);
            assert_eq!(
                available_frame_budget(),
                SYSCALL_BASELINE.load(Ordering::Acquire)
            );
        }
        _ => checkpoint(t, 4, 0, 0),
    }
    trap.rax = 0;
}

fn write(t: &Task, address: u64, words: &[u64]) {
    // SAFETY: initialized native fixed-width integers, synchronous resident copy.
    let bytes = unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 8) };
    t.space.resident().unwrap().write(address, bytes).unwrap();
}
fn call(t: &Task, base: u64, number: u64, words: &[u64]) -> Result<u64, i64> {
    write(t, base, words);
    super::syscall(t, number, base)
}
fn make(t: &Task, base: u64, count: u64) -> u64 {
    call(t, base, 24, &[48, 1, 0, 2, 4096, count]).unwrap()
}
fn send(t: &Task, base: u64, queue: u64, grants: &[(u64, u64)]) -> Result<u64, i64> {
    for (i, &(h, r)) in grants.iter().enumerate() {
        write(t, base + 256 + i as u64 * 16, &[h, r]);
    }
    call(
        t,
        base,
        25,
        &[
            64,
            1,
            0,
            queue,
            base + 4096,
            8,
            base + 256,
            grants.len() as u64,
        ],
    )
}
fn recv(t: &Task, base: u64, queue: u64, count: u64) -> Result<u64, i64> {
    call(
        t,
        base,
        26,
        &[
            72,
            1,
            0,
            queue,
            base + 4096,
            4096,
            base + 512,
            count,
            base + 1024,
        ],
    )
}
fn values(t: &Task, address: u64) -> [u64; 4] {
    let mut words = [0u64; 4];
    // SAFETY: local initialized integer array; read copies no uninitialized bytes.
    let bytes = unsafe { core::slice::from_raw_parts_mut(words.as_mut_ptr().cast(), 32) };
    t.space.resident().unwrap().read(address, bytes).unwrap();
    words
}
struct Pressure(u64);
impl Pressure {
    fn new() -> Self {
        let mut p = Self(0);
        while let Ok(f) = Frame::alloc() {
            // SAFETY: exclusively owned pressure frame; head retains ownership.
            unsafe {
                f.test_store(p.0);
            }
            p.0 = f.into_raw();
        }
        p
    }
}
impl Drop for Pressure {
    fn drop(&mut self) {
        while self.0 != 0 {
            // SAFETY: exclusive intrusive pressure list, pop before freeing.
            unsafe {
                let f = Frame::from_raw(self.0);
                self.0 = f.test_load();
                drop(f);
            }
        }
    }
}
fn close(t: &Task, h: u64) {
    threads::close(&t.space, h).unwrap();
}
fn drain() {
    attachments::drain();
}
pub(crate) fn integration() {
    quiesce();
    // SAFETY: the driver continuation pins its task and process throughout.
    let t = unsafe { &*task::current() };
    let initial = available_frame_budget();
    let initial_heap = crate::heap::counts();
    // SAFETY: current process, standard committed private RW scratch region.
    let base = unsafe { t.space.vm_call(3, 0, 3 * 4096, 3).unwrap() };
    let baseline = available_frame_budget();
    let mut sites = 0;
    loop {
        let heap_before_failure = crate::heap::counts();
        storage_tests::fail_after(sites);
        let result = call(t, base, 24, &[48, 1, 0, 2, 4096, 4]);
        storage_tests::fail_after(u64::MAX);
        match result {
            Ok(h) => {
                close(t, h);
                drain();
                break;
            }
            Err(e) => assert_eq!(e, -12),
        }
        drain();
        assert_eq!(available_frame_budget(), baseline);
        assert_eq!(crate::heap::counts(), heap_before_failure);
        sites += 1;
    }
    let q = make(t, base, 4);
    let target = make(t, base, 4);
    let target_object = threads::lookup(&t.space, target, ENDPOINT, 7).unwrap();
    let steady = available_frame_budget();
    let mut send_sites = 0;
    loop {
        let heap_before_failure = crate::heap::counts();
        storage_tests::fail_after(send_sites);
        let result = send(t, base, q, &[(target, 7), (target, 0), (target, 1)]);
        storage_tests::fail_after(u64::MAX);
        match result {
            Ok(8) => break,
            Err(e) => assert_eq!(e, -12),
            other => panic!("unexpected send result {other:?}"),
        }
        drain();
        assert_eq!(endpoint(&target_object).receivers(), 1);
        assert_eq!(available_frame_budget(), steady);
        assert_eq!(crate::heap::counts(), heap_before_failure);
        send_sites += 1;
    }
    assert_eq!(endpoint(&target_object).receivers(), 2);
    assert_eq!(
        call(t, base, 22, &[48, 1, 0, q, base + 4096, 4096]),
        Err(-90)
    );
    assert_eq!(recv(t, base, q, 2), Err(-90));
    assert_eq!(
        call(
            t,
            base,
            26,
            &[72, 1, 0, q, base + 4096, 4096, base + 4096, 3, base + 1024]
        ),
        Err(-22)
    );
    assert_eq!(
        call(
            t,
            base,
            26,
            &[72, 1, 0, q, base + 8192, 4096, base + 512, 3, 0]
        ),
        Err(-14)
    );
    assert_eq!(send(t, base, q, &[(target, 8)]), Err(-22));
    assert_eq!(send(t, base, q, &[(u64::MAX, 1)]), Err(-9));
    let denied = threads::install_exact(&t.space, target_object.clone(), 0).unwrap();
    assert_eq!(send(t, base, q, &[(denied, 1)]), Err(-13));
    close(t, denied);
    let dir = Object::ipc(DIRECTORY, Kind::Directory(Directory::new().unwrap())).unwrap();
    let dh = threads::install_exact(&t.space, dir.clone(), 3).unwrap();
    assert_eq!(send(t, base, q, &[(dh, 0)]), Err(-95));
    // Export from a real named cleanup handle, then remove and replace its name.
    write(t, base + 128, &[0x65707974]);
    let binding = call(t, base, 18, &[64, 1, 0, dh, base + 128, 4, target, 7]).unwrap();
    assert_eq!(send(t, base, q, &[(binding, 0)]), Ok(8));
    assert_eq!(super::syscall(t, 20, binding), Ok(0));
    close(t, binding);
    let replacement = make(t, base, 0);
    let replacement_binding =
        call(t, base, 18, &[64, 1, 0, dh, base + 128, 4, replacement, 7]).unwrap();
    let full_baseline = available_frame_budget();
    assert_eq!(send(t, base, q, &[(target, 7)]), Err(-11));
    assert_eq!(available_frame_budget(), full_baseline);
    assert_eq!(endpoint(&target_object).receivers(), 2);
    assert_eq!(super::syscall(t, 23, q), Ok(0));
    assert_eq!(send(t, base, q, &[(target, 7)]), Err(-32));
    assert_eq!(available_frame_budget(), full_baseline);
    close(t, target);
    assert_eq!(endpoint(&target_object).receivers(), 1);
    let pressure = Pressure::new();
    assert_eq!(memory::free_count(), 0);
    assert_eq!(recv(t, base, q, 4), Ok(8));
    let h = values(t, base + 512);
    assert_eq!(values(t, base + 1024)[..2], [8, 3]);
    for &id in &h[..3] {
        let o = threads::lookup(&t.space, id, ENDPOINT, 0).unwrap();
        assert_eq!(o.as_ptr(), target_object.as_ptr());
        assert_eq!(threads::lookup_binding(&t.space, id).err(), Some(-22));
    }
    assert_eq!(
        threads::lookup(&t.space, h[1], ENDPOINT, 1).err(),
        Some(-13)
    );
    close(t, h[1]);
    close(t, h[0]);
    assert_eq!(endpoint(&target_object).receivers(), 0);
    assert!(endpoint(&target_object).closed());
    close(t, h[2]);
    assert_eq!(recv(t, base, q, 4), Ok(8));
    let named = values(t, base + 512)[0];
    assert_eq!(threads::lookup_binding(&t.space, named).err(), Some(-22));
    close(t, named);
    drop(pressure);
    assert_eq!(super::syscall(t, 20, replacement_binding), Ok(0));
    close(t, replacement_binding);
    close(t, replacement);
    close(t, dh);
    drop(dir);
    drop(target_object);
    close(t, q);
    drain();
    assert_eq!(available_frame_budget(), baseline);
    crate::log!(
        "M8C_TEST transactions PASS constructor-sites={} send-sites={} duplicates=1 rights=1 identity=1 unbound=1 retry=1 queued-receive=1 zero-free=1 exact=1\n",
        sites,
        send_sites
    );

    // Self, mutual, length-three cycles. Byte-only and zero-byte/zero-attachment
    // messages continue to use the existing ring reservation path.
    let a = make(t, base, 4);
    let b = make(t, base, 4);
    let c = make(t, base, 4);
    let graph_baseline = available_frame_budget();
    assert_eq!(send(t, base, a, &[(a, 0)]), Err(-40));
    assert_eq!(available_frame_budget(), graph_baseline);
    assert_eq!(send(t, base, a, &[(b, 0)]), Ok(8));
    assert_eq!(send(t, base, b, &[(a, 0)]), Err(-40));
    assert_eq!(send(t, base, b, &[(c, 0)]), Ok(8));
    assert_eq!(send(t, base, c, &[(a, 0)]), Err(-40));
    assert_eq!(call(t, base, 25, &[64, 1, 0, c, 0, 0, 0, 0]), Ok(0));
    assert_eq!(
        call(t, base, 26, &[72, 1, 0, c, 0, 0, 0, 0, base + 1024]),
        Ok(0)
    );
    close(t, a);
    close(t, b);
    close(t, c);
    let pressure = Pressure::new();
    drain();
    drop(pressure);
    assert_eq!(available_frame_budget(), baseline);
    // A chain much deeper than a kernel stack can recursively destroy. Keep only
    // its head externally, and reclaim at zero frames with mandatory cleanup.
    let head = make(t, base, 1);
    let mut tail = head;
    for _ in 0..384 {
        let next = make(t, base, 1);
        assert_eq!(send(t, base, tail, &[(next, 0)]), Ok(8));
        if tail != head {
            close(t, tail);
        }
        tail = next;
    }
    close(t, tail);
    let pressure = Pressure::new();
    close(t, head);
    drain();
    drop(pressure);
    assert_eq!(available_frame_budget(), baseline);
    crate::log!(
        "M8C_TEST graph PASS self=1 mutual=1 indirect=1 zero-message=1 chain=384 zero-free=1 iterative=1 exact=1\n"
    );

    binding_cycle(t, base, baseline);
    batch_publication(t, base, baseline);
    concurrent_delivery(t, base, baseline);
    syscall_cleanup(baseline);
    // SAFETY: exact scratch allocation, all continuations/output copies quiescent.
    unsafe {
        t.space.vm_call(4, base, 3 * 4096, 0).unwrap();
    }
    drain();
    assert_eq!(available_frame_budget(), initial);
    assert_eq!(crate::heap::counts(), initial_heap);
    crate::log!("M8C_TEST cleanup PASS exact=1 baseline={}\n", initial);
}
fn syscall_cleanup(baseline: u64) {
    // Fully resident ring-3 workload. The observation hooks wait for earlier
    // retirements and sample the frame budget outside the operations under test.
    let p = task::construct(b"/tests/attach_probe".as_slice(), b'c').unwrap();
    // SAFETY: private unpublished process and initialized startup mapping.
    unsafe {
        (*p).startup_record(0, 0, 5);
    }
    SUCCESS.store(false, Ordering::Release);
    run(p);
    quiesce();
    assert!(SUCCESS.load(Ordering::Acquire));
    assert_eq!(available_frame_budget(), baseline);
    crate::log!(
        "M8C_TEST syscall-cleanup PASS resident=1 repeated-close=64 queued-grant=1 exact=1\n"
    );
}
fn batch_publication(t: &Task, base: u64, baseline: u64) {
    let q = make(t, base, 3);
    let target = make(t, base, 0);
    let source = threads::lookup(&t.space, target, ENDPOINT, 7).unwrap();
    // Mechanism checks of every consumer while a complete record is pending;
    // then rollback and reserve fresh IDs before atomically publishing it.
    let batch = threads::Batch::new().unwrap();
    batch.export(&t.space, target, 1, None).unwrap();
    batch.export(&t.space, target, 0, None).unwrap();
    batch.prepare_ids(&t.space).unwrap();
    // SAFETY: private batch, no concurrent entry access before linkage.
    let first = unsafe { (*batch.data.get()).first_id };
    threads::Batch::link(&batch, &t.space);
    assert_eq!(
        threads::lookup(&t.space, first, ENDPOINT, 0).err(),
        Some(-9)
    );
    assert_eq!(threads::lookup_export(&t.space, first, 0).err(), Some(-9));
    assert_eq!(threads::lookup_binding(&t.space, first).err(), Some(-9));
    assert_eq!(threads::close(&t.space, first), Err(-9));
    let probe = threads::Batch::new().unwrap();
    assert_eq!(probe.export(&t.space, first, 0, None), Err(-9));
    drop(probe);
    threads::Batch::rollback(&batch, &t.space);
    batch.prepare_ids(&t.space).unwrap();
    // SAFETY: queued private batch.
    let fresh = unsafe { (*batch.data.get()).first_id };
    assert!(fresh > first + 1);
    threads::Batch::link(&batch, &t.space);
    batch.state.store(threads::COMMITTED, Ordering::Release);
    close(t, fresh);
    let surviving = threads::lookup(&t.space, fresh + 1, ENDPOINT, 0).unwrap();
    assert_eq!(surviving.as_ptr(), source.as_ptr());
    drop(surviving);
    close(t, fresh + 1);
    drop(batch);
    close(t, q);
    close(t, target);
    drop(source);
    drain();
    assert_eq!(available_frame_budget(), baseline);
    crate::log!(
        "M8C_TEST publication PASS pending-invisible=1 rollback=1 fresh-ids=1 partial-close=1 exact=1\n"
    );
}

fn spawn(
    queue: &Shared<Object>,
    source: Option<&Shared<Object>>,
    mode: u64,
) -> (*mut Task, Shared<Process>) {
    let p = task::construct(b"/tests/attach_probe".as_slice(), b'c').unwrap();
    // SAFETY: unpublished process construction, explicit startup grants only.
    unsafe {
        let q = threads::install_exact(&(*p).space, queue.clone(), 7).unwrap();
        let s = source.map_or(0, |o| {
            threads::install_exact(&(*p).space, o.clone(), 7).unwrap()
        });
        (*p).startup_record(s, q, mode);
        (p, (*p).space.clone())
    }
}
fn arm(p: *mut Task, stage: u64) {
    // SAFETY: caller retains unpublished task through immediate scheduler transfer.
    TARGET.store(unsafe { (*p).id }, Ordering::Release);
    STAGE.store(stage, Ordering::Release);
    REACHED.store(false, Ordering::Release);
    RELEASE.store(false, Ordering::Release);
    SUCCESS.store(false, Ordering::Release);
}
fn run(p: *mut Task) {
    // SAFETY: sole unpublished runnable ownership transfers to scheduler.
    unsafe {
        task::publish(p, 0);
    }
}
fn neighboring_batch(
    source: &Process,
    receiver: &Process,
    handle: u64,
) -> (Shared<threads::Batch>, u64) {
    let batch = threads::Batch::new().unwrap();
    batch.export(source, handle, 0, None).unwrap();
    batch.prepare_ids(receiver).unwrap();
    // SAFETY: private fully initialized entries, before table linkage/publication.
    let id = unsafe { (*batch.data.get()).first_id };
    threads::Batch::link(&batch, receiver);
    batch.state.store(threads::COMMITTED, Ordering::Release);
    (batch, id)
}
fn concurrent_delivery(t: &Task, base: u64, baseline: u64) {
    // Actual ring-3 receive paused at pending linkage, after output, immediately
    // after publication, and before identity reservation. The driver is a foreign
    // continuation using the production table consumers against the same table.
    for stage in [1, 2, 3, 4, 8, 9] {
        let q = make(t, base, 3);
        let target = make(t, base, 0);
        let queue = threads::lookup(&t.space, q, ENDPOINT, 7).unwrap();
        let source = threads::lookup(&t.space, target, ENDPOINT, 7).unwrap();
        assert_eq!(
            send(t, base, q, &[(target, 7), (target, 1), (target, 0)]),
            Ok(8)
        );
        let mode = if stage == 3 {
            2
        } else if stage == 4 {
            1
        } else {
            0
        };
        let (p, process) = spawn(&queue, None, mode);
        let neighbor = (stage == 9).then(|| neighboring_batch(&t.space, &process, target));
        arm(p, if stage == 8 { 3 } else { stage });
        run(p);
        wait(|| REACHED.load(Ordering::Acquire));
        if let Some((batch, id)) = neighbor {
            // The receiver is inside output copy with its batch still PENDING.
            // Remove its next table neighbor, insert a new previous neighbor,
            // then remove that neighbor. Entry metadata remains receiver-owned.
            threads::close(&process, id).unwrap();
            drop(batch);
            let (batch, id) = neighboring_batch(&t.space, &process, target);
            threads::close(&process, id).unwrap();
            drop(batch);
        }
        if stage == 4 {
            threads::exhaust_handle_ids(&process);
        } else {
            let first = FIRST.load(Ordering::Acquire);
            assert_eq!(COUNT.load(Ordering::Acquire), 3);
            for id in first..first + 3 {
                if stage == 3 {
                    threads::close(&process, id).unwrap();
                } else if stage != 8 {
                    assert_eq!(threads::lookup(&process, id, ENDPOINT, 0).err(), Some(-9));
                    assert_eq!(threads::lookup_export(&process, id, 0).err(), Some(-9));
                    assert_eq!(threads::lookup_binding(&process, id).err(), Some(-9));
                    assert_eq!(threads::close(&process, id), Err(-9));
                    let export = threads::Batch::new().unwrap();
                    assert_eq!(export.export(&process, id, 0, None), Err(-9));
                }
            }
        }
        if stage == 3 {
            // Reuse the old slot while its receiver still pins the batch control
            // block. Byte-only sends have no graph dependency.
            assert_eq!(super::send(t, endpoint(&queue), base + 4096, 8), Ok(8));
            assert_eq!(super::send(t, endpoint(&queue), base + 4096, 8), Ok(8));
        }
        let pressure = Pressure::new();
        assert_eq!(memory::free_count(), 0);
        if stage == 1 || stage == 2 || stage == 8 {
            process.terminate();
        }
        RELEASE.store(true, Ordering::Release);
        quiesce();
        if stage == 3 || stage == 4 || stage == 9 {
            assert!(SUCCESS.load(Ordering::Acquire));
        }
        drop(process);
        crate::task::drain_retirement();
        STAGE.store(0, Ordering::Release);
        TARGET.store(0, Ordering::Release);
        if stage == 3 {
            assert_eq!(
                super::receive(t, endpoint(&queue), base + 4096, 4096),
                Ok(8)
            );
            assert_eq!(
                super::receive(t, endpoint(&queue), base + 4096, 4096),
                Ok(8)
            );
        } else if stage == 8 || stage == 9 {
            assert_eq!(endpoint(&queue).state.lock().count, 0);
            assert_eq!(endpoint(&source).receivers(), 1);
        } else {
            assert_eq!(endpoint(&queue).state.lock().count, 1);
            assert_eq!(recv(t, base, q, 3), Ok(8));
            for id in values(t, base + 512).into_iter().take(3) {
                close(t, id);
            }
        }
        drop(pressure);
        drop(source);
        drop(queue);
        close(t, target);
        close(t, q);
        drain();
        assert_eq!(available_frame_budget(), baseline);
        let kind = match stage {
            1 => "pending-cancel",
            2 => "output-cancel",
            3 => "committed-close-slot-reuse",
            4 => "id-exhaustion",
            9 => "pending-table-neighbors",
            _ => "committed-receiver-death",
        };
        crate::log!(
            "M8C_TEST delivery-race PASS stage={} kind={} zero-free=1 exact=1\n",
            stage,
            kind
        );
    }
    // A real sender exports private endpoint, mutex and semaphore objects and
    // dies with only queued authority left. Pause after atomic RECEIVE export to
    // close the source table entry before enqueue; the retained grant survives.
    for stage in [0, 5, 7] {
        let q = make(t, base, 3);
        let queue = threads::lookup(&t.space, q, ENDPOINT, 7).unwrap();
        let (p, process) = spawn(&queue, None, 3);
        arm(p, stage);
        run(p);
        if stage != 0 {
            wait(|| REACHED.load(Ordering::Acquire));
            if stage == 5 {
                let id = FIRST.load(Ordering::Acquire);
                assert_eq!(COUNT.load(Ordering::Acquire), 7);
                threads::close(&process, id).unwrap();
            } else {
                // Final release under a suspended graph owner must defer, not
                // recursively acquire GRAPH. Cancellation must still drain it.
                let retired = make(t, base, 1);
                close(t, retired);
                process.terminate();
            }
            RELEASE.store(true, Ordering::Release);
        }
        quiesce();
        drop(process);
        crate::task::drain_retirement();
        STAGE.store(0, Ordering::Release);
        TARGET.store(0, Ordering::Release);
        if stage == 7 {
            assert_eq!(endpoint(&queue).state.lock().count, 0);
        } else {
            assert!(SUCCESS.load(Ordering::Acquire));
            let pressure = Pressure::new();
            assert_eq!(recv(t, base, q, 3), Ok(8));
            let handles = values(t, base + 512);
            let private = threads::lookup(&t.space, handles[0], ENDPOINT, 7).unwrap();
            assert!(!endpoint(&private).closed());
            assert_eq!(threads::syscall(t, 11, handles[1]), Ok(0));
            assert_eq!(threads::syscall(t, 12, handles[1]), Ok(0));
            assert_eq!(threads::syscall(t, 16, handles[2]), Err(-13));
            assert_eq!(threads::syscall(t, 15, handles[2]), Ok(0));
            for &h in &handles[..3] {
                close(t, h);
            }
            assert!(endpoint(&private).closed());
            drop(private);
            drain();
            drop(pressure);
        }
        drop(queue);
        close(t, q);
        drain();
        assert_eq!(available_frame_budget(), baseline);
        let kind = match stage {
            0 => "sender-death",
            5 => "export-close",
            _ => "cancelled-graph-owner-retirement",
        };
        crate::log!(
            "M8C_TEST sender-race PASS stage={} kind={} exact=1\n",
            stage,
            kind
        );
    }
    // Concurrent individually acyclic sends would jointly form a mutual cycle.
    let a = make(t, base, 1);
    let b = make(t, base, 1);
    let ao = threads::lookup(&t.space, a, ENDPOINT, 7).unwrap();
    let bo = threads::lookup(&t.space, b, ENDPOINT, 7).unwrap();
    let (p, pp) = spawn(&ao, Some(&bo), 4);
    let (r, rp) = spawn(&bo, Some(&ao), 4);
    arm(p, 6);
    // SAFETY: r is still unpublished and privately pinned by its constructor.
    SECOND.store(unsafe { (*r).id }, Ordering::Release);
    READY_SENDS.store(0, Ordering::Release);
    SEND_OK.store(0, Ordering::Release);
    CYCLES.store(0, Ordering::Release);
    run(p);
    run(r);
    wait(|| READY_SENDS.load(Ordering::Acquire) == 2);
    RELEASE.store(true, Ordering::Release);
    quiesce();
    assert_eq!(SEND_OK.load(Ordering::Acquire), 1);
    assert_eq!(CYCLES.load(Ordering::Acquire), 1);
    drop(pp);
    drop(rp);
    task::drain_retirement();
    STAGE.store(0, Ordering::Release);
    TARGET.store(0, Ordering::Release);
    SECOND.store(0, Ordering::Release);
    drop(ao);
    drop(bo);
    close(t, a);
    close(t, b);
    drain();
    assert_eq!(available_frame_budget(), baseline);
    crate::log!("M8C_TEST concurrent-cycle PASS accepted=1 rejected=1 exact=1\n");
    let p = task::construct(b"/tests/attach_binding_rust".as_slice(), b'R').unwrap();
    arm(p, 4);
    run(p);
    wait(|| REACHED.load(Ordering::Acquire));
    let pressure = Pressure::new();
    RELEASE.store(true, Ordering::Release);
    quiesce();
    assert!(SUCCESS.load(Ordering::Acquire));
    drop(pressure);
    drain();
    STAGE.store(0, Ordering::Release);
    TARGET.store(0, Ordering::Release);
    assert_eq!(available_frame_budget(), baseline);
    crate::log!("M8C_TEST rust-binding PASS zero-bytes=1 zero-free=1 reduced=1 exact=1\n");
}

fn binding_cycle(t: &Task, base: u64, baseline: u64) {
    let q = make(t, base, 1);
    let target = make(t, base, 0);
    let dir = Object::ipc(DIRECTORY, Kind::Directory(Directory::new().unwrap())).unwrap();
    let dh = threads::install_exact(&t.space, dir.clone(), 3).unwrap();
    write(t, base + 128, &[0x31313131]);
    let qb = call(t, base, 18, &[64, 1, 0, dh, base + 128, 4, q, 7]).unwrap();
    write(t, base + 128, &[0x32323232]);
    let tb = call(t, base, 18, &[64, 1, 0, dh, base + 128, 4, target, 7]).unwrap();
    assert_eq!(send(t, base, q, &[(tb, 0)]), Ok(8));
    // No unlink: a copied Binding would retain directory -> destination queue,
    // forming a hidden return edge through an otherwise harmless target grant.
    close(t, qb);
    close(t, tb);
    close(t, dh);
    drop(dir);
    close(t, target);
    close(t, q);
    let pressure = Pressure::new();
    drain();
    drop(pressure);
    assert_eq!(available_frame_budget(), baseline);
    crate::log!(
        "M8C_TEST binding-cycle PASS stripped=1 directory-to-destination=1 zero-free=1 exact=1\n"
    );
}
