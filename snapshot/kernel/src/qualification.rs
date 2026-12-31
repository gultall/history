//! Opt-in guest qualification; assertions execute in the OS, not the host parser.
use crate::{
    arch,
    memory::{self, Frame},
    sync::PreemptGuard,
    task::{self, Task, Trap},
};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use gultall_core::Error;
static OOM_DONE: AtomicBool = AtomicBool::new(false);
static OOM_PROGRESS: AtomicU64 = AtomicU64::new(0);
static SURVIVAL_RELEASE: AtomicBool = AtomicBool::new(true);
static SURVIVED: AtomicU64 = AtomicU64::new(0);
static PHASE_START: AtomicU64 = AtomicU64::new(0);
static FINISHED: AtomicBool = AtomicBool::new(false);
static PEER: AtomicU64 = AtomicU64::new(0);
static FAULTS: AtomicU64 = AtomicU64::new(0);
static VICTIM: AtomicU64 = AtomicU64::new(0);
static POINTERS: AtomicU64 = AtomicU64::new(0);
static MIGRATIONS: AtomicU64 = AtomicU64::new(0);
static STATE: AtomicU64 = AtomicU64::new(0);
static USER_PREEMPT: AtomicU64 = AtomicU64::new(0);
static KERNEL_PREEMPT: AtomicU64 = AtomicU64::new(0);
static ABC: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
const EXIT: &[u8] = b"/tests/exit".as_slice();
fn now() -> u64 {
    arch::by_index(0).ticks.load(Ordering::Relaxed)
}
fn wait(mut condition: impl FnMut() -> bool) {
    let deadline = now() + 2000;
    while !condition() {
        assert!(now() < deadline, "guest test deadline expired");
        core::hint::spin_loop();
    }
}
/// Allocator baselines include the durable fixture's mounted indices but
/// exclude transient disk I/O and userspace retirement buffers.
pub(crate) fn retirement_idle() -> bool {
    task::REAP_PENDING.load(Ordering::Acquire) == 0 && crate::virtio_blk::qualification_idle()
}

pub(crate) fn quiescent() -> bool {
    task::LIVE.load(Ordering::Acquire) == 1 && retirement_idle()
}

fn quiesce() {
    wait(quiescent);
}
fn spawn(image: &[u8], label: u8, cpu: usize) -> Result<(), Error> {
    let p = task::construct(image, label)?;
    // SAFETY: construct transfers private ownership; publish consumes it once.
    unsafe {
        task::publish(p, cpu);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct FrameAccounting {
    pub(crate) free_frames: u64,
    pub(crate) va_tables: u64,
    pub(crate) va_live: u64,
    pub(crate) va_retired: u64,
    pub(crate) ext4_pages: u64,
    pub(crate) ext4_heap: u64,
    pub(crate) heap_slabs: u64,
    pub(crate) heap_live: u64,
}

impl FrameAccounting {
    pub(crate) fn sample() -> Self {
        let free_frames = memory::free_count();
        let (va_live, va_retired, va_tables) = memory::kernel_va::stats();
        let (ext4_pages, ext4_heap) = crate::filesystem::fixture_cache_stats();
        let (heap_slabs, heap_live) = crate::heap::counts();
        Self {
            free_frames,
            va_tables,
            va_live,
            va_retired,
            ext4_pages,
            ext4_heap,
            heap_slabs: heap_slabs as u64,
            heap_live: heap_live as u64,
        }
    }

    pub(crate) fn unaccounted_frames(&self, now: &Self) -> i64 {
        let base = self.free_frames + self.va_tables + self.ext4_pages + self.heap_slabs;
        let current = now.free_frames + now.va_tables + now.ext4_pages + now.heap_slabs;
        current as i64 - base as i64
    }

    pub(crate) fn unaccounted_heap(&self, now: &Self) -> i64 {
        let base = self.heap_live - self.ext4_heap;
        let current = now.heap_live - now.ext4_heap;
        current as i64 - base as i64
    }

    pub(crate) fn unaccounted_va(&self, now: &Self) -> i64 {
        let base = self.va_live - self.ext4_pages - self.heap_slabs;
        let current = now.va_live - now.ext4_pages - now.heap_slabs;
        current as i64 - base as i64
    }

    pub(crate) fn assert_recovered(&self, context: &str) -> Self {
        let now = Self::sample();
        assert_eq!(
            now.va_retired, 0,
            "{context}: unretired kernel VA pages (base={self:?}, now={now:?})"
        );
        assert_eq!(
            self.unaccounted_frames(&now),
            0,
            "{context}: unaccounted frame delta (base={self:?}, now={now:?})"
        );
        assert_eq!(
            self.unaccounted_heap(&now),
            0,
            "{context}: leaked heap allocation (base={self:?}, now={now:?})"
        );
        assert_eq!(
            self.unaccounted_va(&now),
            0,
            "{context}: leaked kernel VA page (base={self:?}, now={now:?})"
        );
        now
    }
}

pub fn construction_tests() -> Result<(), Error> {
    // Negative sensitivity checks: verify accounting detects a single held
    // physical frame, kernel VA page, or heap object.
    let probe_base = FrameAccounting::sample();
    {
        let frame = Frame::alloc()?;
        assert_eq!(
            probe_base.unaccounted_frames(&FrameAccounting::sample()),
            -1
        );
        drop(frame);
        probe_base.assert_recovered("frame leak sensitivity");
    }
    {
        let page = memory::kernel_va::Page::alloc()?;
        assert_eq!(probe_base.unaccounted_va(&FrameAccounting::sample()), 1);
        assert_eq!(
            probe_base.unaccounted_frames(&FrameAccounting::sample()),
            -1
        );
        drop(page);
        probe_base.assert_recovered("va leak sensitivity");
    }
    {
        let object = crate::heap::Owned::new(0u64)?;
        assert_eq!(probe_base.unaccounted_heap(&FrameAccounting::sample()), 1);
        drop(object);
        probe_base.assert_recovered("heap leak sensitivity");
    }

    let baseline = FrameAccounting::sample();
    assert!(task::construct(b"/tests/missing", b'T').is_err());
    assert!(task::construct(b"/tests", b'T').is_err());
    baseline.assert_recovered("construction missing/dir");
    let mut n = 0;
    let final_sample = loop {
        memory::fail_after(n);
        let result = task::construct(EXIT, b'T');
        memory::fail_after(u64::MAX);
        if let Ok(p) = result {
            // SAFETY: test owns this unpublished task, with no execution reference.
            unsafe {
                task::discard(p);
            }
            wait(retirement_idle);
            break baseline.assert_recovered("construction discard");
        }
        wait(retirement_idle);
        baseline.assert_recovered("constructor rollback");
        n += 1;
    };
    // Verify exact raw free-frame recovery once the target ELF's ext4 cache
    // blocks are warm (no persistent cache growth on repeated construct/discard).
    let warm = FrameAccounting::sample();
    for _ in 0..2 {
        let p = task::construct(EXIT, b'T')?;
        // SAFETY: test owns this unpublished task, with no execution reference.
        unsafe {
            task::discard(p);
        }
        wait(retirement_idle);
        let after = warm.assert_recovered("construction warm repeat");
        assert_eq!(
            after.free_frames, warm.free_frames,
            "warm construct/discard changed raw free frames"
        );
        assert_eq!(
            after.va_live, warm.va_live,
            "warm construct/discard changed live kernel VA pages"
        );
    }
    crate::log!(
        "TEST construction-failures PASS sites={} baseline={} final_free={} ext4_pages_delta={} ext4_heap_delta={} va_tables_delta={} heap_slabs_delta={}\n",
        n,
        baseline.free_frames,
        final_sample.free_frames,
        final_sample.ext4_pages - baseline.ext4_pages,
        final_sample.ext4_heap - baseline.ext4_heap,
        final_sample.va_tables - baseline.va_tables,
        final_sample.heap_slabs as i64 - baseline.heap_slabs as i64,
    );
    Ok(())
}
pub fn launch() -> Result<(), Error> {
    spawn(b"/tests/busy".as_slice(), b'N', 0)?;
    spawn(b"/tests/driver".as_slice(), b'D', 0)
}
pub fn fault(t: &Trap, page: Option<(u64, usize)>) {
    if crate::executable_tests::fault(t) {
        return;
    }
    assert!(matches!(t.vector, 13 | 14), "unexpected test process fault");
    crate::vm_tests::fault(t, page);
    FAULTS.fetch_add(1, Ordering::Relaxed);
}
pub fn preemption(t: &Trap) {
    if t.vector == 64 {
        if t.cs & 3 == 3 {
            USER_PREEMPT.fetch_add(1, Ordering::Relaxed);
        } else {
            KERNEL_PREEMPT.fetch_add(1, Ordering::Relaxed);
        }
    }
}
/// Start the scheduling deadline immediately before publishing prepared probes.
pub fn begin_progress_phase() {
    PHASE_START.store(now(), Ordering::Relaxed);
}

pub fn syscall(task: &Task, t: &Trap) {
    if task.progress.load(Ordering::Relaxed) == 1 && (b'A'..=b'C').contains(&task.label) {
        let _guard = PreemptGuard::new();
        assert!(
            now() - PHASE_START.load(Ordering::Relaxed) <= 100,
            "initial runnable payload starved for >100 quanta"
        );
        let previous = ABC[(task.label - b'A') as usize].fetch_add(1, Ordering::Relaxed);
        let record = if previous == 0 {
            "USER"
        } else {
            "SURVIVOR_START"
        };
        crate::log!(
            "\n{} label={} id={} cpu={} cpl={} cr3={:#x} rip={:#x} tick={}\n",
            record,
            task.label as char,
            task.id,
            arch::cpu().index,
            t.cs & 3,
            arch::read_cr3(),
            t.rip,
            now()
        );
        assert_eq!(t.cs & 3, 3);
    }
    if task.progress.load(Ordering::Relaxed) == 9
        && (b'A'..=b'C').contains(&task.label)
        && ABC[(task.label - b'A') as usize].load(Ordering::Relaxed) == 2
    {
        assert!(SURVIVAL_RELEASE.load(Ordering::Acquire));
        SURVIVED.fetch_add(1, Ordering::Release);
        crate::log!(
            "SURVIVOR_PROGRESS label={} id={} after_faults={}\n",
            task.label as char,
            task.id,
            FAULTS.load(Ordering::Acquire)
        );
    }
}
pub fn test_syscall(task: &Task, t: &mut Trap) {
    match t.rax {
        0x100 => driver(task),
        0x101 => {
            PEER.fetch_add(1, Ordering::Release);
        }
        0x102 => {
            let source;
            let dest;
            {
                let _g = PreemptGuard::new();
                source = arch::cpu().index;
                dest = (source + 1) % arch::CPU_COUNT.load(Ordering::Relaxed) as usize;
                task.target.store(dest as u64, Ordering::Relaxed);
                // SAFETY: saved kernel continuation can migrate; no local guard
                // survives the interrupt (migration is deferred until guard drop).
                unsafe {
                    core::arch::asm!("int 0x41");
                }
            }
            // Guard drop honors pending migration before this continuation runs.
            let _g = PreemptGuard::new();
            assert_eq!(arch::cpu().index, dest);
            crate::log!("MIGRATE id={} from={} to={}\n", task.id, source, dest);
        }
        0x103 => {
            POINTERS.fetch_add(1, Ordering::Release);
        }
        0x104 => {
            MIGRATIONS.fetch_add(1, Ordering::Release);
        }
        0x105 => {
            STATE.fetch_add(1, Ordering::Release);
        }
        0x106 => {
            VICTIM.fetch_add(1, Ordering::Release);
        }
        0x107 => {
            let deadline = now() + 2000;
            while !OOM_DONE.load(Ordering::Acquire) {
                OOM_PROGRESS.fetch_add(1, Ordering::Release);
                assert!(now() < deadline, "OOM survivor deadline");
                core::hint::spin_loop();
            }
        }
        0x108 => {
            wait(|| SURVIVAL_RELEASE.load(Ordering::Acquire));
        }
        0x152 => {
            crate::seat::tests::hook(task, t);
            return;
        }
        0x150 => {
            crate::process_tests::hook(task, t);
            return;
        }
        0x14f => {
            crate::line_tests::hook(task, t);
            return;
        }
        0x14e => {
            crate::keyboard_tests::hook(task, t);
            return;
        }
        0x14d => {
            crate::device_tests::hook(task, t);
            return;
        }
        0x14b => crate::executable_tests::worker(),
        0x14c => crate::executable_tests::passed(),
        0x148 => crate::heap_tests::hook(),
        0x14a => {
            crate::filesystem_tests::hook(task, t);
            return;
        }
        0x149 => crate::vfs_tests::hook(),
        0x147 => crate::ipc::attachment_tests::hook(task, t),
        0x146 => crate::threads::shared_tests::hook(task, t),
        0x140..=0x145 => {
            crate::ipc::tests::hook(task, t);
        }
        0x130..=0x13b => {
            crate::threads::tests::syscall(t);
            return;
        }
        0x120..=0x126 => {
            crate::demand_tests::syscall(task, t);
            return;
        }
        0x110..=0x11f | 0x127..=0x12d => {
            crate::vm_tests::syscall(task, t);
            return;
        }
        0x1ff => panic!(
            "userspace test assertion id={} rip={:#x} detail={}",
            task.id, t.rip, t.rdi
        ),
        _ => panic!("unknown test syscall"),
    }
    t.rax = 0;
}
/// Move the current test continuation onto an online CPU.
pub fn migrate(dest: usize) {
    {
        let _guard = PreemptGuard::new();
        let p = arch::cpu().current.load(Ordering::Relaxed);
        // SAFETY: current task remains owned by this continuation while preemption is guarded.
        unsafe {
            (*p).target.store(dest as u64, Ordering::Relaxed);
            core::arch::asm!("int 0x41");
        }
    }
}

fn vm_mechanisms() {
    let current = {
        let _guard = PreemptGuard::new();
        arch::cpu().current.load(Ordering::Acquire)
    };
    // SAFETY: driver's syscall owns this Task throughout preemption and migration.
    crate::vm_tests::mechanisms(unsafe { &*current });
    // SAFETY: the driver retains sole execution ownership across both checks.
    crate::demand_tests::mechanisms(unsafe { &*current });
}

fn driver(task: &Task) {
    quiesce();
    if cfg!(feature = "vm-tests-only") {
        crate::memory::qualify_sparse_runtime();
        crate::memory::kernel_va::qualify();
        vm_mechanisms();
        crate::vm_tests::integration(task);
        crate::demand_tests::integration(task);
        crate::threads::tests::integration();
        crate::log!("VM_TEST M21 focused qualification PASS\n");
        arch::exit_qemu(true);
    }
    if cfg!(feature = "seat-tests-only") {
        if option_env!("GULTALL_M34D_SEAT_TEST") == Some("1") {
            crate::seat::tests::lock_routing(task);
        } else if option_env!("GULTALL_M20_RECOVERY_TEST") == Some("1") {
            crate::seat::tests::physical_recovery();
        } else {
            crate::seat::tests::integration();
        }
        arch::exit_qemu(true);
    }
    if cfg!(feature = "ipc-tests-only") {
        crate::ipc::storage_tests::integration();
        crate::heap_tests::ipc_storage();
        crate::ipc::tests::integration();
        crate::ipc::attachment_tests::integration();
        arch::exit_qemu(true);
    }
    if cfg!(feature = "process-tests-only") {
        crate::process_tests::integration();
        arch::exit_qemu(true);
    }
    if cfg!(feature = "line-tests-only") {
        crate::line_tests::integration();
        arch::exit_qemu(true);
    }
    if cfg!(feature = "keyboard-tests-only") {
        crate::keyboard_tests::integration();
        arch::exit_qemu(true);
    }
    if cfg!(feature = "device-tests-only") {
        crate::device_tests::integration();
        arch::exit_qemu(true);
    }
    crate::memory::qualify_sparse_runtime();
    crate::memory::kernel_va::qualify();
    construction_tests().unwrap();
    crate::device_tests::integration();
    crate::executable_tests::integration();
    crate::ipc::storage_tests::integration();
    crate::heap_tests::integration();
    crate::vfs_tests::integration();
    crate::filesystem_tests::integration();
    vm_mechanisms();
    for a in &ABC {
        assert_eq!(a.load(Ordering::Relaxed), 1);
    }
    assert!(USER_PREEMPT.load(Ordering::Relaxed) > 0);
    crate::log!(
        "\nTEST userspace-preemption PASS involuntary={}\n",
        USER_PREEMPT.load(Ordering::Relaxed)
    );
    // A private victim page exists in the victim process; attacker processes have no
    // mapping at its virtual address. Attackers attempt both read and write.
    let p = task::construct(b"/tests/victim".as_slice(), b'V').unwrap();
    let secret = Frame::alloc().unwrap();
    // SAFETY: victim remains unpublished; ordinary Space owns the private leaf.
    unsafe {
        secret.test_store(0xdeadbeefcafe1234);
        (*p).space
            .map(
                gultall_core::VirtAddr::new(0xa00000).unwrap(),
                secret,
                memory::USER | memory::WRITE | memory::NX,
            )
            .unwrap();
    }
    // Stage the entire cohort before starting the scheduling deadline.
    let survivors: [_; 3] = core::array::from_fn(|index| {
        task::construct(b"/tests/user_progress", b'A' + index as u8).unwrap()
    });
    let pointers = task::construct(b"/tests/pointers", b'P').unwrap();
    let faults = [
        b"/tests/privileged".as_slice(),
        b"/tests/bad_rsp".as_slice(),
        b"/tests/kernel_read".as_slice(),
        b"/tests/kernel_write".as_slice(),
        b"/tests/text_write".as_slice(),
        b"/tests/private_read".as_slice(),
        b"/tests/private_write".as_slice(),
        b"/tests/stack_exec".as_slice(),
    ]
    .map(|image| task::construct(image, b'F').unwrap());
    SURVIVAL_RELEASE.store(false, Ordering::Release);
    begin_progress_phase();
    let cpus = arch::CPU_COUNT.load(Ordering::Relaxed) as usize;
    for (index, p) in survivors.into_iter().enumerate() {
        // SAFETY: transfer this private unpublished survivor to its queue.
        unsafe { task::publish(p, index % cpus) };
    }
    for p in core::iter::once(pointers).chain(faults) {
        // SAFETY: transfer each private fault or pointer probe to CPU0.
        unsafe { task::publish(p, 0) };
    }
    wait(|| POINTERS.load(Ordering::Acquire) == 1 && FAULTS.load(Ordering::Acquire) == 8);
    SURVIVAL_RELEASE.store(true, Ordering::Release);
    quiesce();
    assert_eq!(SURVIVED.load(Ordering::Acquire), 3);
    crate::log!("TEST fault-survivors PASS labels=ABC\n");
    assert_eq!(POINTERS.load(Ordering::Acquire), 1);
    assert_eq!(FAULTS.load(Ordering::Relaxed), 8);
    // SAFETY: retained private victim task is still unpublished and uniquely owned.
    unsafe {
        task::publish(p, 0);
    }
    quiesce();
    assert_eq!(VICTIM.load(Ordering::Acquire), 1);
    crate::log!("TEST isolation-copy PASS faults=8\n");
    crate::process_tests::integration();

    let local_peer = task::construct(b"/tests/peer", b'K').unwrap();
    let before = KERNEL_PREEMPT.load(Ordering::Relaxed);
    let peer = PEER.load(Ordering::Relaxed);
    {
        let _guard = PreemptGuard::new();
        // Disk acquisition may have moved the driver. Put the peer on this
        // CPU so it can run only after the driver's kernel continuation yields.
        // SAFETY: the driver owns the unpublished peer until queue publication.
        unsafe { task::publish(local_peer, arch::cpu().index) };
    }
    wait(|| PEER.load(Ordering::Acquire) > peer);
    assert!(KERNEL_PREEMPT.load(Ordering::Relaxed) > before);
    quiesce();
    crate::log!(
        "TEST kernel-preemption PASS involuntary={}\n",
        KERNEL_PREEMPT.load(Ordering::Relaxed) - before
    );
    let peer = PEER.load(Ordering::Relaxed);
    let cpu_index;
    let guarded_peer = task::construct(b"/tests/peer".as_slice(), b'G').unwrap();
    {
        let outer = PreemptGuard::new();
        cpu_index = arch::cpu().index;
        let switches = arch::cpu().switches.load(Ordering::Relaxed);
        let inner = PreemptGuard::new();
        // SAFETY: private task ownership transfers to the queue without allocating.
        unsafe {
            task::publish(guarded_peer, cpu_index);
        }
        arch::ipi(arch::cpu());
        let start = arch::cpu().ticks.load(Ordering::Relaxed);
        wait(|| arch::cpu().ticks.load(Ordering::Relaxed) >= start + 3);
        assert_eq!(arch::cpu().switches.load(Ordering::Relaxed), switches);
        assert!(arch::cpu().pending.load(Ordering::Relaxed));
        drop(inner);
        assert_eq!(arch::cpu().switches.load(Ordering::Relaxed), switches);
        drop(outer);
    }
    assert!(
        PEER.load(Ordering::Acquire) > peer,
        "pending switch not honored at outer guard release"
    );
    quiesce();
    crate::log!("TEST preemption-guards PASS cpu={}\n", cpu_index);

    for _ in 0..20 {
        spawn(b"/tests/migrate".as_slice(), b'M', 0).unwrap();
        spawn(b"/tests/zero_state".as_slice(), b'Z', 0).unwrap();
        quiesce();
    }
    assert_eq!(MIGRATIONS.load(Ordering::Acquire), 20);
    assert_eq!(STATE.load(Ordering::Acquire), 20);
    crate::log!("TEST migration-state PASS count=20\n");

    let baseline = memory::free_count();
    for batch in 0..100 {
        for i in 0..17 {
            spawn(
                EXIT,
                b'E',
                i % arch::CPU_COUNT.load(Ordering::Relaxed) as usize,
            )
            .unwrap();
        }
        quiesce();
        assert_eq!(memory::free_count(), baseline, "batch reclamation leak");
        if batch % 10 == 9 {
            crate::log!("BATCH count={} width=17 free={}\n", batch + 1, baseline);
        }
    }
    crate::log!("TEST population-teardown PASS batches=100 width=17\n");

    if memory::free_count() < 32768 {
        spawn(b"/tests/survivor".as_slice(), b'O', 0).unwrap();
        let mut head = 0;
        while let Ok(f) = Frame::alloc() {
            // SAFETY: private frame temporarily owns a link; raw list retains
            // unique frame ownership until the rollback loop below.
            unsafe {
                f.test_store(head);
            }
            head = f.into_raw();
        }
        assert!(task::construct(EXIT, b'O').is_err());
        let progress = OOM_PROGRESS.load(Ordering::Acquire);
        wait(|| OOM_PROGRESS.load(Ordering::Acquire) > progress);
        OOM_DONE.store(true, Ordering::Release);
        while head != 0 {
            // SAFETY: list owns each raw frame exactly once; next is read before release.
            unsafe {
                let f = Frame::from_raw(head);
                head = f.test_load();
                drop(f);
            }
        }
        quiesce();
        assert_eq!(memory::free_count(), baseline);
        crate::log!("TEST real-exhaustion PASS survivors=1\n");
    }

    if arch::CPU_COUNT.load(Ordering::Relaxed) >= 2 {
        let shared = Frame::alloc().unwrap();
        crate::log!("PARALLEL_BEGIN cpus=2 iterations=100000000\n");
        for (i, image) in [
            b"/tests/parallel0".as_slice(),
            b"/tests/parallel1".as_slice(),
        ]
        .iter()
        .enumerate()
        {
            let p = task::construct(image, b'R').unwrap();
            // SAFETY: driver retains the grant frame through quiesce, outliving
            // both process mappings. Only the explicit test grant aliases RAM.
            unsafe {
                (*p).space
                    .map_test_shared(
                        gultall_core::VirtAddr::new(0xb00000).unwrap(),
                        shared.physical(),
                    )
                    .unwrap();
                task::publish(p, i);
            }
        }
        quiesce();
        // SAFETY: workers retired and all translations quiesced; driver owns RAM.
        unsafe {
            crate::memory::access_frame(shared.physical().value(), false, |page| {
                let p = page.cast::<u64>();
                assert_eq!(p.read(), 100000000);
                assert_eq!(p.add(8).read(), 100000000);
                assert_eq!(p.add(2).read(), 1);
                assert_eq!(p.add(10).read(), 1);
            });
        }
        crate::log!("PARALLEL_DONE workers=2 progress0=100000000 progress1=100000000\n");
    }
    crate::vm_tests::integration(task);
    crate::demand_tests::integration(task);
    crate::threads::tests::integration();
    crate::ipc::tests::integration();
    crate::threads::shared_tests::integration();
    crate::ipc::attachment_tests::integration();
    let peer = PEER.load(Ordering::Relaxed);
    let target = (arch::CPU_COUNT.load(Ordering::Relaxed) - 1) as usize;
    let idle_peer = task::construct(b"/tests/peer", b'W').unwrap();
    if target != 0 {
        // Observe the target from CPU0 after the executable's disk I/O.
        migrate(0);
        let idle = arch::by_index(target).idle_count.load(Ordering::Relaxed);
        wait(|| arch::by_index(target).idle_count.load(Ordering::Relaxed) > idle);
    }
    // SAFETY: transfer the private unpublished peer to the target queue.
    unsafe { task::publish(idle_peer, target) };
    wait(|| PEER.load(Ordering::Acquire) > peer);
    quiesce();
    crate::log!("TEST idle-wakeup PASS cpu={}\n", target);
    FINISHED.store(true, Ordering::Release);
}
pub fn tick() {
    if !FINISHED.load(Ordering::Acquire)
        || task::LIVE.load(Ordering::Acquire) != 0
        || task::REAP_PENDING.load(Ordering::Acquire) != 0
    {
        return;
    }
    let mut all = true;
    arch::each_cpu(|c| {
        if c.sleep_wakes.load(Ordering::Relaxed) < 3 {
            all = false;
        }
    });
    if !all {
        return;
    }
    if FINISHED
        .compare_exchange(true, false, Ordering::AcqRel, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    arch::each_cpu(|c| {
        crate::log!(
            "CPU_RESULT cpu={} ticks={} switches={} idle={} sleep_wakes={}\n",
            c.index,
            c.ticks.load(Ordering::Relaxed),
            c.switches.load(Ordering::Relaxed),
            c.idle_count.load(Ordering::Relaxed),
            c.sleep_wakes.load(Ordering::Relaxed)
        )
    });
    crate::log!("M0_GUEST_PASS\n");
    arch::exit_qemu(true);
}
