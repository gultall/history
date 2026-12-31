//! Guest-only tests call production storage from preemptible task continuations.
//! Timing barriers never run with a class lock held. No host allocator simulation.
use crate::{
    arch,
    heap::{self, Allocation, Owned, Segmented},
    memory::{self, Frame},
    sync::{Lock, PreemptGuard},
    task,
};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use gultall_core::Error;
static TARGET_PTR: AtomicU64 = AtomicU64::new(0);
static TARGET: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static STAGE: AtomicU64 = AtomicU64::new(0);
static REACHED: AtomicU64 = AtomicU64::new(0);
static RELEASE: AtomicBool = AtomicBool::new(false);
static READY: AtomicU64 = AtomicU64::new(0);
static CPU_MASK: AtomicU64 = AtomicU64::new(0);
static DONE: AtomicU64 = AtomicU64::new(0);
static FINISH: AtomicBool = AtomicBool::new(false);
static MODE: AtomicU64 = AtomicU64::new(0);
static MAIL: Lock<Option<Allocation>> = Lock::new(None);
static DROP_COUNT: AtomicU64 = AtomicU64::new(0);
fn wait(mut f: impl FnMut() -> bool) {
    let deadline = arch::by_index(0).ticks.load(Ordering::Relaxed) + 5000;
    while !f() {
        assert!(
            arch::by_index(0).ticks.load(Ordering::Relaxed) < deadline,
            "M9a deadline"
        );
        core::hint::spin_loop();
    }
}
fn quiesce() {
    wait(crate::qualification::quiescent);
}
pub fn checkpoint(stage: u64, _header: usize) {
    if STAGE.load(Ordering::Acquire) != stage {
        return;
    }
    let id = {
        let _guard = PreemptGuard::new();
        let cpu = arch::cpu();
        let p = cpu.current.load(Ordering::Acquire);
        // A disk completion can retire an allocation on an idle CPU or
        // interrupt a target at an unrelated operation. Never park that IRQ.
        if p.is_null() || cpu.in_interrupt.load(Ordering::Relaxed) {
            return;
        }
        // SAFETY: the running task is pinned while preemption is disabled.
        unsafe { (*p).id }
    };
    if !TARGET.iter().any(|t| t.load(Ordering::Acquire) == id) {
        return;
    }
    REACHED.fetch_add(1, Ordering::Release);
    wait(|| RELEASE.load(Ordering::Acquire));
}
fn arm(stage: u64, mode: u64) {
    TARGET[0].store(0, Ordering::Relaxed);
    TARGET[1].store(0, Ordering::Relaxed);
    REACHED.store(0, Ordering::Relaxed);
    RELEASE.store(false, Ordering::Relaxed);
    DONE.store(0, Ordering::Relaxed);
    FINISH.store(false, Ordering::Relaxed);
    MODE.store(mode, Ordering::Relaxed);
    STAGE.store(stage, Ordering::Release);
}
fn spawn(index: usize) {
    let p = task::construct(b"/tests/heap_probe".as_slice(), b'H').unwrap();
    // SAFETY: unpublished sole task owner; target ID set before scheduler publication.
    unsafe {
        if index == 0 {
            TARGET_PTR.store(p as u64, Ordering::Release);
        }
        if index < 2 {
            TARGET[index].store((*p).id, Ordering::Release);
        }
        task::publish(p, index % arch::CPU_COUNT.load(Ordering::Relaxed) as usize);
    }
}
pub fn hook() {
    match MODE.load(Ordering::Acquire) {
        1 | 4 => {
            let mut a = Allocation::test_slot().unwrap();
            assert!(a.as_slice().iter().all(|&b| b == 0));
            a.as_mut_slice().fill(0xa7);
            DONE.fetch_add(1, Ordering::Release);
            wait(|| FINISH.load(Ordering::Acquire));
            assert!(a.as_slice().iter().all(|&b| b == 0xa7));
        }
        2 | 3 => {
            let a = MAIL.lock().take().unwrap();
            drop(a);
            DONE.fetch_add(1, Ordering::Release);
        }
        5 => {
            // Failed typed construction rolls a reserved slot back via normal Drop.
            let failed = Owned::<[u8; 512]>::test_init(|| Err(Error::Invalid));
            assert!(matches!(failed, Err(Error::Invalid)));
            DONE.fetch_add(1, Ordering::Release);
        }
        6 => {
            let mut a = Allocation::test_slot().unwrap();
            a.as_mut_slice().fill(0x5c);
            DONE.fetch_add(1, Ordering::Release);
            wait(|| FINISH.load(Ordering::Acquire));
            assert!(a.as_slice().iter().all(|&b| b == 0x5c));
            // Cancellation is observed on syscall return; ordinary stack owners
            // have been destroyed first, including during zero-memory retirement.
        }
        7 | 8 => {
            let cpu = {
                let _guard = PreemptGuard::new();
                arch::cpu().index
            };
            CPU_MASK.fetch_or(1u64.checked_shl(cpu as u32).unwrap_or(0), Ordering::Relaxed);
            READY.fetch_add(1, Ordering::Release);
            wait(|| FINISH.load(Ordering::Acquire));
            if MODE.load(Ordering::Acquire) == 8 {
                crate::ipc::storage_tests::worker();
                DONE.fetch_add(1, Ordering::Release);
                return;
            }
            for cycle in 0..80 {
                let mut batch: [Option<Allocation>; 48] = core::array::from_fn(|_| None);
                for (i, a) in batch.iter_mut().enumerate() {
                    let mut value = Allocation::new(17 + (i % 5) * 27, 16).unwrap();
                    value.as_mut_slice().fill((i + cycle) as u8);
                    *a = Some(value);
                }
                for (i, a) in batch.iter().enumerate() {
                    assert!(
                        a.as_ref()
                            .unwrap()
                            .as_slice()
                            .iter()
                            .all(|&b| b == (i + cycle) as u8)
                    );
                }
            }
            DONE.fetch_add(1, Ordering::Release);
        }
        _ => panic!("invalid heap test mode"),
    }
}
// Give the typed failure fixture the same layout as the isolated race class.
#[repr(align(512))]
struct Dropped(u64);
impl Drop for Dropped {
    fn drop(&mut self) {
        assert_eq!(self.0, 73);
        DROP_COUNT.fetch_add(1, Ordering::Relaxed);
    }
}
#[inline(never)]
fn layout_tests() {
    let baseline = memory::free_count();
    let heap_baseline = heap::counts();
    assert!(matches!(Allocation::new(1, 3), Err(Error::Invalid)));
    assert!(matches!(
        Allocation::new(usize::MAX, 1),
        Err(Error::Invalid)
    ));
    assert!(matches!(Allocation::new(4097, 1), Err(Error::Unsupported)));
    assert!(matches!(Allocation::new(1, 8192), Err(Error::Unsupported)));
    for align in [1, 16, 4096, 8192] {
        let zero = Allocation::new(0, align).unwrap();
        assert_eq!(zero.as_ptr() as usize % align, 0);
        assert!(zero.as_slice().is_empty());
    }
    for size in [
        1, 15, 16, 17, 31, 32, 33, 63, 64, 65, 127, 128, 129, 255, 256, 257, 511, 512, 513, 1023,
        1024, 1025, 2048, 4095, 4096,
    ] {
        for align in [1, 16, 64, 256, 1024, 4096] {
            let mut a = Allocation::new(size, align).unwrap();
            assert_eq!(a.layout().size(), size);
            assert_eq!(a.layout().align(), align);
            assert_eq!(a.as_ptr() as usize % align, 0);
            assert!(a.as_slice().iter().all(|&b| b == 0));
            a.as_mut_slice().fill(0xd3);
            let b = a; // moving the opaque token preserves the release obligation
            assert!(b.as_slice().iter().all(|&v| v == 0xd3));
        }
        assert_eq!(memory::free_count(), baseline);
    }
    let mut slots: [Option<Allocation>; 64] = core::array::from_fn(|_| None);
    for a in &mut slots {
        *a = Some(Allocation::new(16, 16).unwrap());
    }
    assert_eq!(heap::counts().1, heap_baseline.1 + 64);
    assert!(memory::free_count() >= baseline - 1); // existing VFS name slab may have room
    for a in &mut slots {
        *a = None;
    }
    assert_eq!(heap::counts(), heap_baseline);
    let owned = Owned::new(Dropped(73)).unwrap();
    let moved = owned;
    assert_eq!(DROP_COUNT.load(Ordering::Relaxed), 0);
    drop(moved);
    assert_eq!(DROP_COUNT.load(Ordering::Relaxed), 1);
    let zst = Owned::new(()).unwrap();
    drop(zst);
    assert!(matches!(
        Owned::<Dropped>::try_init(|| Err(Error::Invalid)),
        Err(Error::Invalid)
    ));
    assert_eq!(DROP_COUNT.load(Ordering::Relaxed), 1);
    let mut segments = Segmented::new(20001).unwrap();
    assert_eq!(segments.len(), 20001);
    assert_eq!(segments.segments().map(|s| s.len()).sum::<usize>(), 20001);
    assert!(segments.segments().all(|s| s.iter().all(|&b| b == 0)));
    let mut pieces = segments.segments_mut();
    let first = pieces.next().unwrap();
    let second = pieces.next().unwrap();
    first.fill(3);
    second.fill(7);
    assert!(first.iter().all(|&b| b == 3) && second.iter().all(|&b| b == 7));
    for piece in segments.segments_mut() {
        piece.fill(0);
    }
    let pattern = [0x9a; 512];
    let mut copy = [0; 512];
    for boundary in [4080, 8160, 12240, 16320] {
        segments.write(boundary - 17, &pattern).unwrap();
        segments.read(boundary - 17, &mut copy).unwrap();
        assert_eq!(copy, pattern);
    }
    assert_eq!(segments.write(20000, &[1, 2]), Err(Error::Invalid));
    assert_eq!(segments.read(usize::MAX, &mut copy), Err(Error::Invalid));
    segments.read(20001, &mut []).unwrap();
    segments.write(20001, &[]).unwrap();
    assert!(Segmented::new(usize::MAX).is_err());
    drop(Segmented::new(0).unwrap());
    drop(segments);
    assert_eq!(memory::free_count(), baseline);
    crate::log!(
        "M9A_TEST layouts PASS packing=64 align=1 boundaries=1 zero=1 tokens=1 typed=1 segmented=1 exact=1\n"
    );
}
#[inline(never)]
fn failures() {
    let baseline = memory::free_count();
    assert_eq!(heap::test_slot_counts(), (0, 0));
    memory::fail_after(0);
    assert!(matches!(Allocation::test_slot(), Err(Error::Exhausted)));
    assert!(matches!(Allocation::new(4096, 4096), Err(Error::Exhausted)));
    let value = Dropped(73);
    assert!(matches!(
        Owned::test_init(move || Ok(value)),
        Err(Error::Exhausted)
    ));
    memory::fail_after(u64::MAX);
    assert_eq!(DROP_COUNT.load(Ordering::Relaxed), 2); // value consumed on failure
    // One metadata+payload frame per segment: fail at every partial-build site.
    for n in 0..6 {
        memory::fail_after(n);
        assert!(matches!(Segmented::new(24001), Err(Error::Exhausted)));
        memory::fail_after(u64::MAX);
        assert_eq!(memory::free_count(), baseline);
    }
    let mut packed = Allocation::test_slot().unwrap();
    packed.as_mut_slice().fill(11);
    memory::fail_after(0);
    let another = Allocation::test_slot().unwrap(); // existing slab needs no frame
    drop(another);
    drop(packed);
    memory::fail_after(u64::MAX);
    assert_eq!(memory::free_count(), baseline);
    crate::log!("M9A_TEST failures PASS refill=1 page=1 segment-sites=6 init-rollback=1 exact=1\n");
}
#[inline(never)]
fn races() {
    for mode in [1, 5] {
        let baseline = memory::free_count();
        let class_baseline = heap::test_slot_counts();
        let a = Allocation::test_slot().unwrap();
        arm(1, mode);
        spawn(0);
        wait(|| REACHED.load(Ordering::Acquire) == 1);
        memory::fail_after(0);
        drop(a);
        assert_eq!(heap::test_slot_counts(), (1, 1));
        RELEASE.store(true, Ordering::Release);
        wait(|| DONE.load(Ordering::Acquire) == 1);
        if mode == 1 {
            assert_eq!(heap::test_slot_counts(), (1, 1));
        } else {
            assert_eq!(heap::test_slot_counts(), class_baseline);
        }
        FINISH.store(true, Ordering::Release);
        quiesce();
        memory::fail_after(u64::MAX);
        assert_eq!(memory::free_count(), baseline);
    }
    for mode in [2, 3] {
        let baseline = memory::free_count();
        let class_baseline = heap::test_slot_counts();
        let a = Allocation::test_slot().unwrap();
        let old_page = a.as_ptr() as usize & !4095;
        let last = if mode == 3 {
            Some(Allocation::test_slot().unwrap())
        } else {
            None
        };
        *MAIL.lock() = Some(a);
        arm(mode, mode);
        spawn(0);
        wait(|| REACHED.load(Ordering::Acquire) == 1);
        if mode == 2 {
            // Final free has detached but not yet returned its frame.
            assert_eq!(heap::test_slot_counts(), class_baseline);
            memory::fail_after(0);
            assert!(matches!(Allocation::test_slot(), Err(Error::Exhausted)));
            memory::fail_after(u64::MAX);
            let mut new = Allocation::test_slot().unwrap();
            assert_ne!(new.as_ptr() as usize & !4095, old_page);
            new.as_mut_slice().fill(91);
            RELEASE.store(true, Ordering::Release);
            quiesce();
            assert!(new.as_slice().iter().all(|&b| b == 91));
            drop(new);
        } else {
            // The paused nonfinal free must not read the header after unlocking.
            // Drain the final release and immediately reuse the exact virtual slot.
            memory::kernel_va::drain();
            drop(last);
            memory::kernel_va::drain();
            let reused = memory::kernel_va::Page::alloc().unwrap();
            assert_eq!(reused.ptr::<u8>() as usize, old_page);
            // SAFETY: private recycled frame, no prior reservation remains.
            unsafe {
                reused.ptr::<u8>().write_bytes(0xee, 4096);
            }
            RELEASE.store(true, Ordering::Release);
            quiesce();
            drop(reused);
        }
        assert_eq!(memory::free_count(), baseline);
    }
    let baseline = memory::free_count();
    let class_baseline = heap::test_slot_counts();
    arm(4, 4);
    spawn(0);
    spawn(1);
    wait(|| REACHED.load(Ordering::Acquire) == 2);
    RELEASE.store(true, Ordering::Release);
    wait(|| DONE.load(Ordering::Acquire) == 2);
    assert_eq!(
        heap::test_slot_counts(),
        (class_baseline.0 + 1, class_baseline.1 + 2)
    );
    FINISH.store(true, Ordering::Release);
    quiesce();
    STAGE.store(0, Ordering::Release);
    assert_eq!(memory::free_count(), baseline);
    crate::log!(
        "M9A_TEST races PASS reservation=1 rollback=1 detach=1 nonfinal-reuse=1 simultaneous-refill=1 exact=1\n"
    );
}
fn drain() -> u64 {
    let mut head = 0;
    while let Ok(f) = Frame::alloc() {
        // SAFETY: private owned page stores next link until iterative release.
        unsafe {
            f.test_store(head);
        }
        head = f.into_raw();
    }
    assert_eq!(memory::free_count(), 0);
    head
}
fn restore(mut head: u64) {
    while head != 0 {
        // SAFETY: exclusive test chain; read next before returning its frame.
        unsafe {
            let f = Frame::from_raw(head);
            head = f.test_load();
            drop(f);
        }
    }
}
#[inline(never)]
fn exhaustion() {
    let baseline = memory::free_count();
    let heap_baseline = heap::counts();
    arm(0, 6);
    spawn(0);
    wait(|| DONE.load(Ordering::Acquire) == 1);
    let process = {
        let p = TARGET_PTR.load(Ordering::Acquire) as *mut task::Task;
        // SAFETY: blocked hook cannot retire until FINISH; retain before cancellation.
        unsafe { (*p).space.clone() }
    };
    let pressure = drain();
    process.terminate();
    FINISH.store(true, Ordering::Release);
    quiesce();
    drop(process);
    crate::task::drain_retirement();
    restore(pressure);
    assert_eq!(memory::free_count(), baseline);
    crate::log!("M9A_TEST cancellation PASS zero-free=1 stack-cleanup=1 exact=1\n");
    let owned = Owned::test_init(|| Ok(Dropped(73))).unwrap();
    let small = Allocation::test_slot().unwrap();
    let page = Allocation::new(4096, 4096).unwrap();
    let segments = Segmented::new(24001).unwrap();
    let released = baseline - memory::free_count();
    let head = drain();
    // One 512-byte slab has fewer than 4096/512 slots. Existing free
    // slots still work at zero frames; the next refill must fail.
    let mut spare: [Option<Allocation>; 8] = core::array::from_fn(|_| None);
    let mut refill_failed = false;
    for slot in &mut spare {
        match Allocation::test_slot() {
            Ok(a) => *slot = Some(a),
            Err(Error::Exhausted) => {
                refill_failed = true;
                break;
            }
            Err(_) => panic!("unexpected slab allocation error"),
        }
    }
    assert!(refill_failed);
    drop(spare);
    assert!(matches!(Allocation::new(4096, 1), Err(Error::Exhausted)));
    assert!(matches!(Segmented::new(1), Err(Error::Exhausted)));
    drop(owned);
    drop(small);
    drop(page);
    drop(segments);
    assert_eq!(heap::counts(), heap_baseline);
    assert_eq!(memory::free_count(), released);
    restore(head);
    assert_eq!(memory::free_count(), baseline);
    // Grow the actual allocator to RAM exhaustion: metadata bootstraps in slab
    // backing; each typed object owns the next object without a host-side table.
    struct Link {
        next: Option<Owned<Link>>,
        bytes: [u8; 113],
    }
    let table_baseline = memory::kernel_va::table_frames();
    let mut chain = None;
    let mut count = 0;
    loop {
        match Owned::<Link>::try_init(|| {
            Ok(Link {
                next: chain.take(),
                bytes: [0xb6; 113],
            })
        }) {
            Ok(link) => {
                chain = Some(link);
                count += 1;
            }
            Err(Error::Exhausted) => break,
            Err(_) => panic!("unexpected allocation error"),
        }
    }
    assert_eq!(memory::free_count(), 0);
    assert!(count > 200);
    while let Some(mut link) = chain {
        assert!(link.bytes.iter().all(|&b| b == 0xb6));
        chain = link.next.take(); // iterative destruction at zero free frames
    }
    assert_eq!(heap::counts(), heap_baseline);
    let free = memory::free_count();
    let table_growth = memory::kernel_va::table_frames() - table_baseline;
    assert_eq!(free + table_growth, baseline);
    crate::log!(
        "M9A_TEST exhaustion PASS real=1 objects={} zero-free=1 iterative=1 exact=1\n",
        count
    );
}
pub fn integration() {
    quiesce();
    layout_tests();
    failures();
    races();
    exhaustion();
    let baseline = memory::free_count();
    let table_baseline = memory::kernel_va::table_frames();
    let heap_baseline = heap::counts();
    arm(0, 7);
    READY.store(0, Ordering::Relaxed);
    CPU_MASK.store(0, Ordering::Relaxed);
    for i in 0..4 {
        spawn(i);
    }
    wait(|| READY.load(Ordering::Acquire) == 4);
    if arch::CPU_COUNT.load(Ordering::Relaxed) > 1 {
        assert!(CPU_MASK.load(Ordering::Relaxed).count_ones() >= 2);
    }
    FINISH.store(true, Ordering::Release);
    wait(|| DONE.load(Ordering::Acquire) == 4);
    quiesce();
    assert_eq!(heap::counts(), heap_baseline);
    let free = memory::free_count();
    let table_growth = memory::kernel_va::table_frames() - table_baseline;
    assert_eq!(free + table_growth, baseline);
    crate::log!(
        "M9A_TEST concurrency PASS workers=4 cycles=80 batch=48 barrier=1 intact=1 exact=1\n"
    );
    ipc_storage();
}

pub(crate) fn ipc_storage() {
    quiesce();
    let baseline = memory::free_count();
    let table_baseline = memory::kernel_va::table_frames();
    let heap_baseline = heap::counts();
    arm(0, 8);
    READY.store(0, Ordering::Relaxed);
    CPU_MASK.store(0, Ordering::Relaxed);
    for i in 0..4 {
        spawn(i);
    }
    wait(|| READY.load(Ordering::Acquire) == 4);
    if arch::CPU_COUNT.load(Ordering::Relaxed) > 1 {
        assert!(CPU_MASK.load(Ordering::Relaxed).count_ones() >= 2);
    }
    FINISH.store(true, Ordering::Release);
    wait(|| DONE.load(Ordering::Acquire) == 4);
    quiesce();
    crate::ipc::attachments::drain();
    assert_eq!(heap::counts(), heap_baseline);
    let free = memory::free_count();
    let table_growth = memory::kernel_va::table_frames() - table_baseline;
    assert_eq!(free + table_growth, baseline);
    crate::log!(
        "M9D_TEST concurrency PASS workers=4 cycles=40 handles=24 grants=48 sync=1 reuse=1 exact=1\n"
    );
}
