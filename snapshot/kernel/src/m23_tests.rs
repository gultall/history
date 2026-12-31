//! M23 qualification controls. A real device used entry can be held before
//! consumption or delivered as an I/O error. Production builds omit the hooks.
use crate::{
    arch,
    sync::Lock,
    task::{self, Task, WakeBatch},
    threads::WaitQueue,
};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

#[derive(Clone, Copy)]
pub(crate) enum Completion {
    Normal,
    Hold,
    Fail,
}

struct Control {
    thread: u64,
    process: usize,
    remaining: u64,
    fail: bool,
    held: bool,
}

static CONTROL: Lock<Option<Control>> = Lock::new(None);
static FAIL_COOKIE: AtomicU64 = AtomicU64::new(0);
static SHORT_TRANSACTION: AtomicU64 = AtomicU64::new(0);
static FAIL_WRITE_ALLOCATION: AtomicU64 = AtomicU64::new(0);
static FS007_WRITER: AtomicU64 = AtomicU64::new(0);
static FAIL_NEXT_ALLOCATION: AtomicU64 = AtomicU64::new(0);
static MEASURE: AtomicU64 = AtomicU64::new(0);
static COUNTS: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
static HOLD_BACKGROUND_CHECKPOINT: AtomicBool = AtomicBool::new(false);
static DISABLE_LOG_BATCH: AtomicBool = AtomicBool::new(false);
static FAIL_NEXT_LOG_FLUSH: AtomicBool = AtomicBool::new(false);
static FAIL_NEXT_LOG_WRITE: AtomicBool = AtomicBool::new(false);
static CUT_RETIREMENT: AtomicBool = AtomicBool::new(false);
static IN_RETIREMENT: AtomicBool = AtomicBool::new(false);
static M42E_STATS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static SUPERBLOCK_CUT: Lock<Option<(u64, u64)>> = Lock::new(None);

fn current_id() -> Option<u64> {
    // SAFETY: the running continuation pins its immutable task ID.
    unsafe { crate::task::current().as_ref() }.map(|task| task.id)
}

pub(crate) fn complete(thread: u64) -> Completion {
    let mut control = CONTROL.lock();
    let Some(c) = control.as_mut().filter(|c| c.thread == thread) else {
        return Completion::Normal;
    };
    if c.remaining > 1 {
        c.remaining -= 1;
        return Completion::Normal;
    }
    if c.fail {
        *control = None;
        Completion::Fail
    } else {
        c.held = true;
        Completion::Hold
    }
}

pub(crate) fn cancelled(thread: u64) {
    let mut control = CONTROL.lock();
    if control.as_ref().is_some_and(|c| c.thread == thread) {
        *control = None;
    }
}

pub(crate) fn cookie_link() -> Result<(), gultall_core::Error> {
    let owner = FAIL_COOKIE.load(Ordering::Relaxed);
    if owner != 0 && current_id() == Some(owner) {
        FAIL_COOKIE.store(0, Ordering::Relaxed);
        return Err(gultall_core::Error::Exhausted);
    }
    Ok(())
}

pub(crate) enum Work {
    Name,
    Cookie,
    Insert,
    DiskRead,
    Decode,
    Spawn,
    WriteCommit,
    Flush,
}

pub(crate) fn visit(work: Work) {
    let owner = MEASURE.load(Ordering::Relaxed);
    if owner != 0 && current_id() == Some(owner) {
        COUNTS[work as usize].fetch_add(1, Ordering::Relaxed);
    }
}

pub(crate) fn control(t: &Task, op: u64, arg: u64) -> Result<u64, i64> {
    match op {
        0 | 1 if arg != 0 => {
            let mut state = CONTROL.lock();
            if state.is_some() {
                return Err(-16);
            }
            *state = Some(Control {
                thread: t.id,
                process: t.space.as_ptr().addr(),
                remaining: arg,
                fail: op == 1,
                held: false,
            });
            Ok(0)
        }
        2 => Ok(u64::from(CONTROL.lock().as_ref().is_some_and(|c| {
            c.process == t.space.as_ptr().addr() && c.held
        }))),
        3 => {
            let mut state = CONTROL.lock();
            if state
                .as_ref()
                .is_none_or(|c| c.process != t.space.as_ptr().addr())
            {
                return Err(-22);
            }
            *state = None;
            Ok(0)
        }
        4 => {
            FAIL_COOKIE.store(t.id, Ordering::Relaxed);
            Ok(0)
        }
        5 => {
            for counter in &COUNTS {
                counter.store(0, Ordering::Relaxed);
            }
            MEASURE.store(t.id, Ordering::Relaxed);
            Ok(0)
        }
        6 if (arg as usize) < COUNTS.len() => Ok(COUNTS[arg as usize].load(Ordering::Relaxed)),
        7 => {
            MEASURE.store(0, Ordering::Relaxed);
            Ok(0)
        }
        8 => Ok(boot_case()),
        9 if arg <= 1 => {
            SHORT_TRANSACTION.store(if arg == 1 { t.id } else { 0 }, Ordering::Relaxed);
            Ok(0)
        }
        10 => {
            if arg == 0 {
                ALLOC_OWNER.store(0, Ordering::Release);
            } else {
                ALLOC_LEFT.store(arg - 1, Ordering::Relaxed);
                ALLOC_OWNER.store(t.id, Ordering::Release);
            }
            Ok(0)
        }
        11 if arg == 0 => {
            FAIL_WRITE_ALLOCATION.store(t.id, Ordering::Release);
            Ok(0)
        }
        12 if arg == 0 => {
            FAIL_NEXT_ALLOCATION.store(t.id, Ordering::Relaxed);
            Ok(0)
        }
        13 if arg == 0 => {
            FAIL_WRITEBACK.store(true, Ordering::Release);
            Ok(0)
        }
        14 if arg < 3 => {
            match arg {
                0 => crate::klog::public!("ext4 buffered visibility and sync handles PASS"),
                1 => crate::klog::public!("ext4 delayed writeback error PASS"),
                _ => crate::klog::public!("ext4 buffered interrupt prefix accepted"),
            }
            Ok(0)
        }
        15 if arg < 6 => {
            *SUPERBLOCK_CUT.lock() = Some((t.id, 30 + arg));
            Ok(0)
        }
        16 if arg == 0 => {
            crate::klog::public!("ext4 synchronous flush counts PASS");
            Ok(0)
        }
        17 if arg == 0 => {
            WRITEBACK_ALLOC_REQUESTER.store(t.id, Ordering::Release);
            Ok(0)
        }
        18 if arg < 2 => {
            if arg == 0 {
                crate::klog::public!("ext4 foreground writeback allocation retry PASS");
            } else {
                crate::klog::public!("ext4 sync open combinations PASS");
            }
            Ok(0)
        }
        19 if arg < 2 => {
            HOLD_BACKGROUND_CHECKPOINT.store(arg == 1, Ordering::Release);
            Ok(0)
        }
        20 if arg < 2 => {
            crate::klog::public!("M42e checkpoint held after sync mode={}", arg);
            Ok(0)
        }
        21 if arg < 2 => {
            DISABLE_LOG_BATCH.store(arg == 1, Ordering::Release);
            Ok(0)
        }
        22 if (1..=3).contains(&arg) => {
            match arg {
                1 => FAIL_NEXT_LOG_FLUSH.store(true, Ordering::Release),
                2 => FAIL_NEXT_LOG_WRITE.store(true, Ordering::Release),
                _ => CUT_RETIREMENT.store(true, Ordering::Release),
            }
            Ok(0)
        }
        23 if arg <= 4 => {
            if arg == 0 {
                for slot in &M42E_STATS {
                    slot.store(0, Ordering::Relaxed);
                }
                Ok(0)
            } else {
                Ok(M42E_STATS[arg as usize - 1].load(Ordering::Relaxed))
            }
        }
        24 if arg < 4 => {
            match arg {
                0 => crate::klog::public!("M42e log pressure and wrap PASS"),
                1 => crate::klog::public!("M42e journal flush fault PASS"),
                2 => crate::klog::public!("M42e journal write fault PASS"),
                _ => crate::klog::public!("M42e batch attrib PASS"),
            }
            Ok(0)
        }
        _ => Err(-22),
    }
}

const SELECTED: u32 = 0x3800; // 00:07.0 in the qualification command.
const UNRELATED: u32 = 0x7800; // 00:0f.0 in the qualification command.
static BOOT_CASE: AtomicU64 = AtomicU64::new(0);
static WAITED: AtomicU64 = AtomicU64::new(0);
static INIT: AtomicU64 = AtomicU64::new(0);
static OTHER: Gate = Gate::new();
static INIT_GATE: Gate = Gate::new();
static WAIT_GATE: Gate = Gate::new();
static FINISH_GATE: Gate = Gate::new();
#[cfg(all(feature = "disk-fixtures", not(feature = "qualification")))]
static OBSERVER_READY: Gate = Gate::new();
static BEFORE_COMMIT: Gate = Gate::new();
static COMMIT_ALLOWED: Gate = Gate::new();
static ALLOC_OWNER: AtomicU64 = AtomicU64::new(0);
static ALLOC_LEFT: AtomicU64 = AtomicU64::new(0);
static ALLOC_FAILED: AtomicU64 = AtomicU64::new(0);

struct Gate(Lock<(bool, WaitQueue)>);

impl Gate {
    const fn new() -> Self {
        Self(Lock::new((false, WaitQueue::new())))
    }

    fn wait(&self) {
        let me = task::current();
        loop {
            let flags = arch::disable();
            let mut state = self.0.lock();
            if state.0 {
                drop(state);
                arch::restore(flags);
                return;
            }
            task::prepare_park(me);
            state.1.push(me);
            drop(state);
            task::park(flags);
            self.0.lock().1.remove(me);
        }
    }

    fn open(&self) {
        let flags = arch::disable();
        let mut wakes = WakeBatch::new();
        let mut state = self.0.lock();
        state.0 = true;
        state.1.wake_all(&mut wakes);
        drop(state);
        wakes.publish();
        arch::restore(flags);
    }
}

pub(crate) fn set_boot_case(case: u64) {
    BOOT_CASE.store(case, Ordering::Relaxed);
}

pub(crate) fn boot_case() -> u64 {
    BOOT_CASE.load(Ordering::Relaxed)
}

pub(crate) fn cut_m24_replay() -> bool {
    boot_case() == 20
}

pub(crate) fn cut_m24_after_publish() -> bool {
    matches!(boot_case(), 21 | 22)
}

pub(crate) fn fail_m24_checkpoint() -> bool {
    boot_case() == 25
}

pub(crate) fn fail_write_allocation() -> bool {
    if let Some(id) = current_id()
        && WRITEBACK_ALLOC_OWNER
            .compare_exchange(id, 0, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    {
        crate::klog::public!("ext4 writeback worker injecting pre-submission allocation failure");
        return true;
    }
    let owner = FAIL_WRITE_ALLOCATION.load(Ordering::Acquire);
    owner != 0
        && current_id() == Some(owner)
        && FAIL_WRITE_ALLOCATION
            .compare_exchange(owner, 0, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
}

pub(crate) fn cut_m24_marker(checkpointed: bool) {
    if !checkpointed && boot_case() == 27 {
        crate::log!("M24 recovery marker stable; awaiting power cut\n");
        crate::arch::halt();
    }
    if checkpointed && boot_case() == 28 {
        crate::log!("M24 checkpoint stable before clearing recovery; awaiting power cut\n");
        crate::arch::halt();
    }
}

pub(crate) enum Fs007Phase {
    Prepared,
    RecoveryFlush,
    Journal,
    Checkpoint,
    Clear,
}

/// Select the first foreground-job contents write. Namespace creation and
/// output redirection setup can commit before the writer reaches this point.
pub(crate) fn arm_fs007() {
    if !(40..=45).contains(&boot_case()) || FS007_WRITER.load(Ordering::Relaxed) != 0 {
        return;
    }
    // SAFETY: this code runs on the pinned writer's continuation.
    let writer = unsafe { &*task::current() };
    if writer.space.job.is_some() {
        let _ = FS007_WRITER.compare_exchange(0, writer.id, Ordering::Relaxed, Ordering::Relaxed);
    }
}

pub(crate) fn force_durable_write() -> bool {
    (40..=45).contains(&boot_case())
}

static FAIL_WRITEBACK: AtomicBool = AtomicBool::new(false);
static WRITEBACK_OWNER: AtomicU64 = AtomicU64::new(0);
static WRITEBACK_ALLOC_REQUESTER: AtomicU64 = AtomicU64::new(0);
static WRITEBACK_ALLOC_OWNER: AtomicU64 = AtomicU64::new(0);

pub(crate) struct WritebackCheckpoint {
    completion_error: bool,
    allocation_error: bool,
}

pub(crate) fn hold_background_checkpoint() -> bool {
    HOLD_BACKGROUND_CHECKPOINT.load(Ordering::Acquire)
}

pub(crate) fn disable_log_batch() -> bool {
    DISABLE_LOG_BATCH.load(Ordering::Acquire)
}

pub(crate) fn take_log_flush_error() -> bool {
    FAIL_NEXT_LOG_FLUSH.swap(false, Ordering::AcqRel)
}

pub(crate) fn take_log_write_error() -> bool {
    FAIL_NEXT_LOG_WRITE.swap(false, Ordering::AcqRel)
}

pub(crate) fn record_m42e_stat(index: usize) {
    M42E_STATS[index].fetch_add(1, Ordering::Relaxed);
}

pub(crate) struct RetirementScope;

impl RetirementScope {
    pub(crate) fn enter() -> Self {
        IN_RETIREMENT.store(true, Ordering::Release);
        Self
    }
}

impl Drop for RetirementScope {
    fn drop(&mut self) {
        IN_RETIREMENT.store(false, Ordering::Release);
    }
}

pub(crate) fn should_cut_retirement() -> bool {
    IN_RETIREMENT.load(Ordering::Acquire) && CUT_RETIREMENT.swap(false, Ordering::AcqRel)
}

pub(crate) fn writeback_checkpoint() -> WritebackCheckpoint {
    let current = current_id().unwrap();
    let completion_error = FAIL_WRITEBACK.swap(false, Ordering::AcqRel);
    if completion_error {
        WRITEBACK_OWNER.store(current, Ordering::Release);
    }
    let requester = WRITEBACK_ALLOC_REQUESTER.load(Ordering::Acquire);
    // SAFETY: execution pins the current task. The volume worker has no job.
    let worker = unsafe { &*task::current() }.space.job.is_none();
    let allocation_error = worker
        && requester != 0
        && requester != current
        && WRITEBACK_ALLOC_REQUESTER
            .compare_exchange(requester, 0, Ordering::AcqRel, Ordering::Acquire)
            .is_ok();
    if allocation_error {
        WRITEBACK_ALLOC_OWNER.store(current, Ordering::Release);
    }
    WritebackCheckpoint {
        completion_error,
        allocation_error,
    }
}

impl Drop for WritebackCheckpoint {
    fn drop(&mut self) {
        if self.completion_error {
            WRITEBACK_OWNER.store(0, Ordering::Release);
        }
        if self.allocation_error {
            WRITEBACK_ALLOC_OWNER.store(0, Ordering::Release);
        }
    }
}

pub(crate) fn inject_writeback_checkpoint_error() {
    let current = current_id().unwrap();
    if WRITEBACK_OWNER
        .compare_exchange(current, 0, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    // SAFETY: current execution pins the checkpoint owner.
    let writer = unsafe { &*task::current() };
    *CONTROL.lock() = Some(Control {
        thread: current,
        process: writer.space.as_ptr().addr(),
        remaining: 1,
        fail: true,
        held: false,
    });
    crate::klog::public!("ext4 writeback injecting checkpoint device completion error");
}

pub(crate) fn fs007_pause(phase: Fs007Phase) {
    if boot_case() != 40 + phase as u64 {
        return;
    }
    // SAFETY: this code runs on the pinned writer's continuation.
    let writer = unsafe { &*task::current() };
    if FS007_WRITER
        .compare_exchange(writer.id, u64::MAX, Ordering::Relaxed, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    let timer = crate::process::TaskDeadline::new().expect("FS007 timer");
    let deadline = crate::process::now() + 15_000_000_000;
    crate::klog::public!("FS007 awaiting Ctrl+C at case {}", boot_case());
    while !writer.cancellation_requested() {
        assert!(
            crate::process::now() < deadline,
            "FS007 timed out waiting for Ctrl+C"
        );
        timer.park_until(deadline);
    }
    crate::klog::public!("FS007 observed cancellation at case {}", boot_case());
}

/// Report an I/O error at the first home-write completion, after journal
/// publication. The submitted write can still reach the disk.
pub(crate) fn fs007_inject_checkpoint_error() {
    if boot_case() != 45 {
        return;
    }
    // SAFETY: this code runs on the pinned writer's continuation.
    let writer = unsafe { &*task::current() };
    if FS007_WRITER
        .compare_exchange(writer.id, u64::MAX, Ordering::Relaxed, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    let mut state = CONTROL.lock();
    assert!(state.is_none());
    *state = Some(Control {
        thread: writer.id,
        process: writer.space.as_ptr().addr(),
        remaining: 1,
        fail: true,
        held: false,
    });
    drop(state);
    crate::klog::public!("FS007 injecting checkpoint device completion error");
}

pub(crate) fn m25_cut_sector(phase: u64) -> Option<usize> {
    let case = SUPERBLOCK_CUT
        .lock()
        .filter(|&(thread, _)| phase != 0 || current_id() == Some(thread))
        .map_or_else(boot_case, |(_, case)| case);
    let first = 30 + phase * 2;
    (phase < 3 && (first..first + 2).contains(&case)).then(|| (case - first) as usize)
}

pub(crate) fn transaction_capacity(actual: usize) -> usize {
    let owner = SHORT_TRANSACTION.load(Ordering::Relaxed);
    if owner != 0 && current_id() == Some(owner) {
        actual.min(5)
    } else {
        actual
    }
}

#[cfg(all(feature = "disk-fixtures", not(feature = "qualification")))]
fn wait_until(mut condition: impl FnMut() -> bool) {
    let start = crate::clock::monotonic_ns().unwrap();
    while !condition() {
        assert!(crate::clock::monotonic_ns().unwrap() - start < 2_000_000_000);
        core::hint::spin_loop();
    }
}

pub(crate) fn selected_wait() {
    WAITED.store(1, Ordering::Release);
    WAIT_GATE.open();
}

pub(crate) fn selected_finished() {
    FINISH_GATE.open();
}

pub(crate) fn worker_allocation(function: crate::pci::Function) -> Result<(), gultall_core::Error> {
    if boot_case() == 3 && function.0 == SELECTED {
        return Err(gultall_core::Error::Exhausted);
    }
    Ok(())
}

pub(crate) fn before_attach(function: crate::pci::Function) -> Result<(), gultall_core::Error> {
    let case = boot_case();
    if function.0 == UNRELATED && (1..=4).contains(&case) {
        OTHER.open();
        INIT_GATE.wait();
    }
    if function.0 == SELECTED {
        if case == 1 {
            WAIT_GATE.wait();
            assert_eq!(INIT.load(Ordering::Acquire), 0);
        }
        if case == 4 {
            return Err(gultall_core::Error::Unsupported);
        }
    }
    Ok(())
}

#[cfg(all(feature = "disk-fixtures", not(feature = "qualification")))]
pub(crate) fn before_mount_worker() {
    let case = boot_case();
    if (1..=4).contains(&case) {
        OTHER.wait();
    }
    if case == 2 {
        FINISH_GATE.wait();
    }
    if case == 5 || (10..19).contains(&case) {
        let next = crate::task::construct_worker(observer as *const () as u64).unwrap();
        // SAFETY: this continuation owns the private observer until publication.
        unsafe { crate::task::publish_worker(next) };
        OBSERVER_READY.wait();
    }
}

pub(crate) struct AllocationFixture;

impl Drop for AllocationFixture {
    fn drop(&mut self) {
        ALLOC_OWNER.store(0, Ordering::Release);
    }
}

pub(crate) fn mount_allocations() -> AllocationFixture {
    let case = boot_case();
    if (10..19).contains(&case) {
        ALLOC_LEFT.store(case - 10, Ordering::Relaxed);
        ALLOC_OWNER.store(current_id().unwrap(), Ordering::Release);
    }
    AllocationFixture
}

pub(crate) fn allocation() -> Result<(), gultall_core::Error> {
    let once = FAIL_NEXT_ALLOCATION.load(Ordering::Relaxed);
    if once != 0
        && current_id() == Some(once)
        && FAIL_NEXT_ALLOCATION
            .compare_exchange(once, 0, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
    {
        return Err(gultall_core::Error::Exhausted);
    }
    let owner = ALLOC_OWNER.load(Ordering::Acquire);
    if owner != 0
        && current_id() == Some(owner)
        && ALLOC_LEFT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |left| {
                left.checked_sub(1)
            })
            .is_err()
    {
        ALLOC_FAILED.store(1, Ordering::Release);
        return Err(gultall_core::Error::Exhausted);
    }
    Ok(())
}

pub(crate) fn before_mount_commit() {
    if boot_case() == 5 {
        BEFORE_COMMIT.open();
        COMMIT_ALLOWED.wait();
    }
}

#[cfg(all(feature = "disk-fixtures", not(feature = "qualification")))]
pub(crate) fn init_published() {
    INIT.store(1, Ordering::Release);
    INIT_GATE.open();
    match boot_case() {
        1 => {
            assert_eq!(WAITED.load(Ordering::Acquire), 1);
            crate::log!("M23 selected waited and unrelated pending at init PASS\n");
        }
        2 => {
            assert_eq!(WAITED.load(Ordering::Acquire), 0);
            crate::log!("M23 selected early outcome and unrelated pending at init PASS\n");
        }
        3 | 4 => {
            crate::log!("M23 selected failure and unrelated pending at init PASS\n");
        }
        _ => {}
    }
}

#[cfg(all(feature = "disk-fixtures", not(feature = "qualification")))]
extern "C" fn observer() -> ! {
    use crate::vfs::{AccessContext, FsError, Kind};

    let context = crate::filesystem::context().unwrap();
    let ctx = AccessContext::Kernel;
    let ns = context.namespace;
    let root = context.snapshot();
    let parent = ns.resolve(&ctx, &root, b"/mount").unwrap();
    let lookup = || match ns.resolve(&ctx, &parent, b"disk") {
        Ok(location) => {
            let inode = ns.metadata(&ctx, &location).unwrap();
            assert_eq!((inode.inode, inode.kind), (2, Kind::Directory));
            true
        }
        Err(FsError::NotFound) => false,
        Err(error) => panic!("mount lookup: {:?}", error),
    };
    let list = || {
        let mut name = [0; 4];
        if let Some(entry) = ns.enumerate(&ctx, &parent, 2, &mut name).unwrap() {
            assert_eq!(
                (entry.inode, entry.kind, name),
                (2, Kind::Directory, *b"disk")
            );
            true
        } else {
            false
        }
    };
    assert!(!lookup() && !list());
    OBSERVER_READY.open();
    if boot_case() == 5 {
        BEFORE_COMMIT.wait();
        assert!(!lookup() && !list());
        COMMIT_ALLOWED.open();
        wait_until(|| {
            let visible = lookup();
            list();
            visible
        });
        assert!(lookup() && list());
        let data = ns.resolve(&ctx, &parent, b"disk/data").unwrap();
        let mut byte = [0];
        assert_eq!(ns.read(&ctx, &data, 0, &mut byte), Ok(1));
        assert_eq!(byte, *b"A");
        let above = ns.resolve(&ctx, &parent, b"disk/..").unwrap();
        assert!(above.same(&parent));
        crate::log!("M23 boot mount atomic visibility PASS\n");
    } else {
        INIT_GATE.wait();
        assert_eq!(ALLOC_FAILED.load(Ordering::Acquire), 1);
        assert!(!lookup() && !list());
        crate::log!(
            "M23 boot mount allocation rollback case={} PASS\n",
            boot_case()
        );
    }
    drop(parent);
    drop(root);
    drop(context);
    crate::task::finish_worker()
}
