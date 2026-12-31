//! Native process launch and immutable completion observation. No ambient process
//! lookup: only explicit completion handles confer WAIT authority.
use crate::{
    arch, clock,
    heap::{IndexedBuffer, Owned, Segmented},
    shared::Shared,
    sync::{Guard, Lock},
    task::{self, Task, WakeBatch},
};
use core::{
    cell::UnsafeCell,
    ops::{Deref, DerefMut},
    ptr,
    sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering},
};
use gultall_core::Error;
pub const COMPLETION: u8 = 7;

/// Track the outer notification lock in fixture images. The ordinary IRQ-safe
/// guard still owns exclusion and IF restoration; this adds no production lock.
struct NotificationGuard<'a, T>(Guard<'a, T>);
fn notification_lock<T>(lock: &Lock<T>) -> NotificationGuard<'_, T> {
    let guard = lock.lock();
    #[cfg(any(feature = "qualification", feature = "init-tests"))]
    arch::cpu()
        .process_notification_locks
        .fetch_add(1, Ordering::Relaxed);
    NotificationGuard(guard)
}
impl<T> Deref for NotificationGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}
impl<T> DerefMut for NotificationGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}
impl<T> Drop for NotificationGuard<'_, T> {
    fn drop(&mut self) {
        #[cfg(any(feature = "qualification", feature = "init-tests"))]
        assert!(
            arch::cpu()
                .process_notification_locks
                .fetch_sub(1, Ordering::Relaxed)
                > 0
        );
    }
}
pub(crate) fn errno(e: Error) -> i64 {
    if e == Error::Exhausted { -12 } else { -22 }
}
pub fn now() -> u64 {
    clock::monotonic_ns().expect("process monotonic clock unavailable/overflow")
}

/// Suspend the current continuation until a relative monotonic deadline.
/// Timer registration pins only the active continuation and is removed on return.
pub(crate) fn sleep_for(t: &Task, duration: u64) -> Result<u64, i64> {
    if t.cancellation_requested() {
        return Err(-125);
    }
    if duration == 0 {
        return Ok(0);
    }
    let deadline = now().checked_add(duration).ok_or(-75)?;
    let owner = task::current();
    with_deadline(t, Some(deadline), || {
        loop {
            let flags = arch::disable();
            if t.cancellation_requested() {
                arch::restore(flags);
                return Err(-125);
            }
            // Register before sampling so expiry cannot fall between the final
            // deadline check and parking. The timer and cancellation can both wake us.
            task::prepare_park(owner);
            if now() >= deadline {
                let mut wakes = WakeBatch::new();
                wakes.wake(owner);
                wakes.publish();
                task::park_job_boundary(flags);
                return Ok(0);
            }
            task::park_job_boundary(flags);
        }
    })
}

/// Attach a timer to the current continuation when it has a finite deadline.
/// The callback must prepare to park before its final clock check.
pub(crate) fn with_deadline<T>(t: &Task, deadline: Option<u64>, f: impl FnOnce() -> T) -> T {
    let timer = deadline.map(|deadline| {
        // SAFETY: this continuation exclusively owns its pinned inline timer.
        let timer = unsafe {
            Timer::inline_with_target(
                &t.process_wait,
                deadline,
                TimerTarget::Task(AtomicPtr::new(task::current())),
            )
        };
        timer.arm();
        timer
    });
    let result = f();
    drop(timer);
    result
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Grant {
    pub handle: u64,
    pub kind: u64,
    pub rights: u64,
}
/// Immutable after the release-published completed flag. Registration links are
/// independently protected by condition; callers pin each registration's task.
pub struct Completion {
    hosted: Shared<crate::process_observation::HostedPid>,
    pub id: u64,
    complete: AtomicBool,
    terminal: UnsafeCell<[u64; 3]>,
    condition: Lock<Links>,
}
// SAFETY: publication orders terminal; all registration mutation uses condition.
unsafe impl Send for Completion {}
// SAFETY: immutable terminal uses release/acquire; shared links are condition-locked.
unsafe impl Sync for Completion {}
struct Links {
    head: *mut Watch,
}
// SAFETY: accessed only with the owning condition lock.
unsafe impl Send for Links {}
pub(crate) fn hosted_pid(task: &Task, handle: u64) -> Result<u64, i64> {
    if handle == 0 {
        return Ok(u64::from(task.space.observation.hosted.as_ref().unwrap().0));
    }
    let object = crate::threads::lookup(&task.space, handle, COMPLETION, 1)?;
    Ok(u64::from(object.process.as_ref().unwrap().hosted.0))
}

impl Completion {
    #[cfg(any(feature = "console-tests", feature = "init-tests"))]
    pub(crate) fn has_observer(&self) -> bool {
        !self.condition.lock().head.is_null()
    }
    fn new(observation: &crate::process_observation::Observation) -> Result<Shared<Self>, Error> {
        Shared::new(Self {
            id: observation.pid,
            hosted: observation.hosted.as_ref().unwrap().clone(),
            complete: AtomicBool::new(false),
            terminal: UnsafeCell::new([0; 3]),
            condition: Lock::new(Links {
                head: ptr::null_mut(),
            }),
        })
    }
    pub fn read(&self) -> Option<[u64; 3]> {
        if self.complete.load(Ordering::Acquire) {
            // SAFETY: immutable after release publication, owner remains pinned.
            Some(unsafe { *self.terminal.get() })
        } else {
            None
        }
    }
    pub fn finish(&self, terminal: [u64; 3]) {
        // SAFETY: final process destruction has unique terminal publication duty.
        unsafe {
            self.terminal.get().write(terminal);
        }
        assert!(!self.complete.swap(true, Ordering::Release));
        loop {
            let flags = arch::disable();
            let mut wakes = WakeBatch::new();
            let mut list = notification_lock(&self.condition);
            let p = list.head;
            if p.is_null() {
                drop(list);
                arch::restore(flags);
                break;
            }
            // SAFETY: condition pins registered Watch and its suspended task.
            unsafe {
                unlink(&mut list, p);
                (*(*p).signal).notify(&mut wakes);
            }
            drop(list);
            wakes.publish();
            arch::restore(flags);
        }
    }
}
struct Signal {
    state: Lock<SignalState>,
}
struct SignalState {
    generation: u64,
    armed: bool,
    waiter: *mut Task,
}
// SAFETY: state is only accessed with Signal.state held.
unsafe impl Send for SignalState {}
impl Signal {
    const fn new(waiter: *mut Task) -> Self {
        Self {
            state: Lock::new(SignalState {
                generation: 0,
                armed: false,
                waiter,
            }),
        }
    }

    /// The caller pins this signal under its outer condition (or owns it), keeps
    /// IF clear, and publishes the claimed batch only after dropping all locks.
    fn notify(&self, wakes: &mut WakeBatch) {
        let mut s = self.state.lock();
        s.generation = s.generation.wrapping_add(1);
        if s.armed {
            wakes.wake(s.waiter);
        }
    }
}
struct Watch {
    next_owned: Option<Owned<Watch>>,
    target: Shared<Completion>,
    signal: *const Signal,
    index: u64,
    links: UnsafeCell<WatchLinks>,
}
struct WatchLinks {
    next: *mut Watch,
    prev: *mut Watch,
    linked: bool,
}
// SAFETY: caller owns storage until removal under the completion condition.
unsafe fn unlink(list: &mut Links, p: *mut Watch) {
    // SAFETY: caller holds condition; all live links belong to this list.
    unsafe {
        let l = &mut *(*p).links.get();
        if !l.linked {
            return;
        }
        if l.prev.is_null() {
            list.head = l.next;
        } else {
            (*(*l.prev).links.get()).next = l.next;
        }
        if !l.next.is_null() {
            (*(*l.next).links.get()).prev = l.prev;
        }
        l.linked = false;
        l.next = ptr::null_mut();
        l.prev = ptr::null_mut();
    }
}
/// Inline wait storage funded by the existing task frame. A task's kernel
/// stack is private to its address space, while this storage is reachable
/// through the physical direct map by completion and timer workers.
pub(crate) struct InlineWait {
    signal: Signal,
    single: UnsafeCell<Option<Watch>>,
    timer: UnsafeCell<Option<TimerNode>>,
}

struct InlineRegistration<'a>(&'a InlineWait);

impl InlineWait {
    pub const fn new() -> Self {
        Self {
            signal: Signal::new(ptr::null_mut()),
            single: UnsafeCell::new(None),
            timer: UnsafeCell::new(None),
        }
    }

    /// # Safety
    /// Only the owning task continuation may use or release this slot. It
    /// must remain pinned until the returned registration unlinks the watch.
    unsafe fn register(&self, watch: Watch) -> InlineRegistration<'_> {
        // SAFETY: the caller has exclusive access to the empty slot.
        unsafe {
            let slot = &mut *self.single.get();
            assert!(slot.is_none());
            *slot = Some(watch);
        }
        InlineRegistration(self)
    }
}

impl InlineRegistration<'_> {
    fn watch(&self) -> &Watch {
        // SAFETY: the registration owns the stable, initialized slot;
        // other CPUs access only the watch's condition-protected links.
        unsafe { (*self.0.single.get()).as_ref().unwrap() }
    }
}

impl Drop for InlineRegistration<'_> {
    fn drop(&mut self) {
        {
            let watch = self.watch();
            let mut list = watch.target.condition.lock();
            // SAFETY: the registration pins the watch until unlink completes.
            unsafe { unlink(&mut list, ptr::from_ref(watch).cast_mut()) };
        }
        // SAFETY: the condition no longer publishes a pointer into the slot.
        drop(unsafe { (*self.0.single.get()).take() });
    }
}

struct Watches<'a> {
    single: Option<&'a Watch>,
    head: Option<Owned<Watch>>,
}
impl Watches<'_> {
    fn first(&self) -> Option<&Watch> {
        self.single.or(self.head.as_deref())
    }
}
impl Drop for Watches<'_> {
    fn drop(&mut self) {
        while let Some(mut n) = self.head.take() {
            self.head = n.next_owned.take();
            let mut list = n.target.condition.lock();
            // SAFETY: exclusive owner holds the target condition until unlink.
            unsafe {
                unlink(&mut list, &*n as *const Watch as *mut Watch);
            }
        }
    }
}
pub fn descriptor<const N: usize>(t: &Task, address: u64) -> Result<[u64; N], i64> {
    let mut d = [0u64; N];
    let vm = t.space.resident().map_err(|_| -125)?;
    // SAFETY: all integer bit patterns are valid; this is private kernel storage.
    let bytes = unsafe { core::slice::from_raw_parts_mut(d.as_mut_ptr().cast(), N * 8) };
    vm.read(address, bytes).map_err(|_| -14)?;
    if d[0] != N as u64 * 8 || d[1] != 1 {
        return Err(-22);
    }
    Ok(d)
}
/// Validate all input mappings without populating demand pages.
pub fn input(t: &Task, address: u64, bytes: u64) -> Result<Segmented, i64> {
    let count = usize::try_from(bytes).map_err(|_| -22)?;
    if bytes != 0 {
        gultall_core::user_range(address, bytes).map_err(|_| -14)?;
    }
    let mut result = Segmented::new(count).map_err(errno)?;
    let vm = t.space.resident().map_err(|_| -125)?;
    let mut at = 0;
    for dst in result.segments_mut() {
        vm.read(address + at, dst).map_err(|_| -14)?;
        at += dst.len() as u64;
    }
    Ok(result)
}
pub fn wait(t: &Task, address: u64) -> Result<u64, i64> {
    use gultall_core::elf::Reader;
    let d = descriptor::<8>(t, address)?;
    if d[2] & !1 != 0 || d[7] != 0 || (d[2] == 0 && (d[4] == 0 || d[5] != 0)) {
        return Err(-22);
    }
    let bytes = d[4].checked_mul(8).ok_or(-22)?;
    let waiter = ptr::from_ref(t).cast_mut();
    let handles = (d[4] > 1).then(|| input(t, d[3], bytes)).transpose()?;
    let shared_signal = if handles.is_some() {
        Some(Owned::new(Signal::new(waiter)).map_err(errno)?)
    } else {
        None
    };
    let signal = shared_signal.as_deref().unwrap_or_else(|| {
        let signal = &t.process_wait.signal;
        *signal.state.lock() = SignalState {
            generation: 0,
            armed: false,
            waiter,
        };
        signal
    });
    let watch = |index, handle| -> Result<Watch, i64> {
        let object = crate::threads::lookup(&t.space, handle, COMPLETION, 1)?;
        Ok(Watch {
            next_owned: None,
            target: object.process.as_ref().unwrap().clone(),
            signal,
            index,
            links: UnsafeCell::new(WatchLinks {
                next: ptr::null_mut(),
                prev: ptr::null_mut(),
                linked: false,
            }),
        })
    };
    // The current kernel continuation exclusively owns the task's wait slot.
    // Timer and list cleanup precede its reuse by another syscall.
    let single = if d[4] == 1 {
        let mut entry = [0; 8];
        let vm = t.space.resident().map_err(|_| -125)?;
        vm.read(d[3], &mut entry).map_err(|_| -14)?;
        drop(vm);
        let watch = watch(0, u64::from_le_bytes(entry))?;
        // SAFETY: call 39 is serialized by this task's execution ownership.
        Some(unsafe { t.process_wait.register(watch) })
    } else {
        None
    };
    let mut watches = Watches {
        single: single.as_ref().map(InlineRegistration::watch),
        head: None,
    };
    if let Some(handles) = handles {
        let reader = handles.cursor();
        let mut tail = &mut watches.head;
        for i in 0..d[4] {
            let mut entry = [0; 8];
            reader.read(i as usize * 8, &mut entry);
            *tail = Some(Owned::new(watch(i, u64::from_le_bytes(entry))?).map_err(errno)?);
            tail = &mut tail.as_mut().unwrap().next_owned;
        }
    }
    {
        let vm = t.space.resident().map_err(|_| -125)?;
        vm.writable(d[6], 64).map_err(|_| -14)?;
    }
    let timer = if d[4] == 0 {
        // SAFETY: this continuation owns the task's wait slots, which remain
        // pinned in the direct map until the timer guard unlinks its node.
        Some(unsafe { Timer::inline(&t.process_wait, d[5]) })
    } else if d[2] == 1 && (d[4] != 1 || d[5] != 0) {
        Some(Timer::new(signal, d[5]).map_err(errno)?)
    } else {
        None
    };
    loop {
        if t.space.terminating.load(Ordering::Acquire) {
            return Err(-125);
        }
        let generation = signal.state.lock().generation;
        let sample = now();
        let mut n = watches.first();
        while let Some(w) = n {
            if let Some(terminal) = w.target.read() {
                let result = [
                    64u64,
                    1,
                    w.index,
                    w.target.id,
                    terminal[0],
                    terminal[1],
                    terminal[2],
                    0,
                ];
                #[cfg(feature = "qualification")]
                crate::process_tests::checkpoint(6);
                let vm = t.space.resident().map_err(|_| -125)?;
                vm.writable(d[6], 64).map_err(|_| -14)?;
                #[cfg(feature = "qualification")]
                crate::process_tests::copy_checkpoint();
                // SAFETY: fixed integer result; VM guard excludes output mutation.
                let bytes = unsafe { core::slice::from_raw_parts(result.as_ptr().cast(), 64) };
                if t.space.terminating.load(Ordering::Acquire) {
                    return Err(-125);
                }
                vm.write(d[6], bytes).expect("validated wait output");
                return Ok(0);
            }
            n = w.next_owned.as_deref();
        }
        if d[2] == 1 && sample >= d[5] {
            #[cfg(feature = "qualification")]
            if let Some(w) = watches.first() {
                crate::process_tests::registration(&w.target, 11);
            }
            return Err(-110);
        }
        let mut n = watches.first();

        while let Some(w) = n {
            #[cfg(feature = "qualification")]
            crate::process_tests::registration(&w.target, 12);
            let flags = arch::disable();
            let mut wakes = WakeBatch::new();
            let mut list = notification_lock(&w.target.condition);
            #[cfg(feature = "qualification")]
            crate::process_tests::registration(&w.target, 8);
            // One condition-locked observation chooses both outcomes. Publication
            // may precede acquiring condition: either request another decision
            // pass, or link so finish must notify after acquiring this lock.
            let complete = w.target.complete.load(Ordering::Acquire);
            #[cfg(feature = "qualification")]
            crate::process_tests::registration(&w.target, 7);
            if complete {
                signal.notify(&mut wakes);
            } else {
                // SAFETY: caller owns Watch and holds condition for shared links.
                unsafe {
                    let p = w as *const Watch as *mut Watch;
                    let l = &mut *w.links.get();
                    if !l.linked {
                        l.next = list.head;
                        l.prev = ptr::null_mut();
                        l.linked = true;
                        if !list.head.is_null() {
                            (*(*list.head).links.get()).prev = p;
                        }
                        list.head = p;
                    }
                }
            }
            #[cfg(feature = "qualification")]
            crate::process_tests::registration(&w.target, 9);
            drop(list);
            wakes.publish();
            arch::restore(flags);
            #[cfg(feature = "qualification")]
            crate::process_tests::registration(&w.target, 10);
            n = w.next_owned.as_deref();
        }
        if let Some(timer) = &timer {
            timer.arm();
        }
        #[cfg(feature = "qualification")]
        crate::process_tests::checkpoint(5);
        let flags = arch::disable();
        {
            let mut state = signal.state.lock();
            if state.generation != generation || (d[2] == 1 && now() >= d[5]) {
                drop(state);
                arch::restore(flags);
                continue;
            }
            task::prepare_park(t as *const Task as *mut Task);
            #[cfg(feature = "init-tests")]
            crate::init_tests::parked(t);
            state.armed = true;
        }
        task::park_job_boundary(flags);
        signal.state.lock().armed = false;
    }
}

// Timer interrupts only wake a permanent service. The service rotates one
// retained node per short list-locked step, scanning deadlines preemptibly.
struct TimerLinks {
    next: *mut TimerNode,
    prev: *mut TimerNode,
    linked: bool,
}
enum TimerTarget {
    Signal(*const Signal),
    Task(AtomicPtr<Task>),
}
struct TimerNode {
    deadline: AtomicU64,
    target: TimerTarget,
    links: UnsafeCell<TimerLinks>,
}
// SAFETY: links use TIMERS. The registering continuation pins the signal
// or task until disarm. The target and deadline are set before arm.
unsafe impl Send for TimerNode {}
// SAFETY: the timer condition serializes access to links and the pinned target.
unsafe impl Sync for TimerNode {}
struct TimerState {
    head: *mut TimerNode,
    tail: *mut TimerNode,
    count: usize,
    worker: *mut Task,
    next: u64,
    servicing: bool,
}
// SAFETY: TIMERS serializes all list and permanent-worker accesses.
unsafe impl Send for TimerState {}
static TIMERS: Lock<TimerState> = Lock::new(TimerState {
    head: ptr::null_mut(),
    tail: ptr::null_mut(),
    count: 0,
    worker: ptr::null_mut(),
    next: u64::MAX,
    servicing: false,
});
enum Timer<'a> {
    Owned(Owned<TimerNode>),
    Inline(&'a InlineWait),
}

impl<'a> Timer<'a> {
    fn new(signal: &Signal, deadline: u64) -> Result<Self, Error> {
        Ok(Self::Owned(Owned::new(TimerNode::new(
            deadline,
            TimerTarget::Signal(signal),
        ))?))
    }

    /// # Safety
    /// The owning task continuation has exclusive use of the pinned slot
    /// until this guard drops.
    unsafe fn inline(wait: &'a InlineWait, deadline: u64) -> Self {
        // SAFETY: forwarded exclusive pinned slot ownership.
        unsafe { Self::inline_with_target(wait, deadline, TimerTarget::Signal(&wait.signal)) }
    }

    /// # Safety
    /// The syscall owns the pinned slot and target until the guard drops.
    unsafe fn inline_with_target(wait: &'a InlineWait, deadline: u64, target: TimerTarget) -> Self {
        // SAFETY: the caller exclusively owns the unpublished slot.
        let slot = unsafe { &mut *wait.timer.get() };
        assert!(slot.is_none());
        *slot = Some(TimerNode::new(deadline, target));
        Self::Inline(wait)
    }

    fn node(&self) -> &TimerNode {
        match self {
            Self::Owned(node) => node,
            // SAFETY: the guard owns the initialized slot. The timer worker
            // accesses the node through its condition-protected list.
            Self::Inline(wait) => unsafe { (*wait.timer.get()).as_ref().unwrap() },
        }
    }

    fn arm(&self) {
        self.node().arm();
    }
}
impl TimerNode {
    fn new(deadline: u64, target: TimerTarget) -> Self {
        Self {
            deadline: AtomicU64::new(deadline),
            target,
            links: UnsafeCell::new(TimerLinks {
                next: ptr::null_mut(),
                prev: ptr::null_mut(),
                linked: false,
            }),
        }
    }
    fn arm(&self) {
        let mut q = TIMERS.lock();
        // SAFETY: caller pins the node through disarm; links use this condition.
        unsafe {
            let p = self as *const Self as *mut Self;
            let l = &mut *self.links.get();
            if l.linked {
                return;
            }
            l.prev = q.tail;
            l.next = ptr::null_mut();
            l.linked = true;
            if q.tail.is_null() {
                q.head = p;
            } else {
                (*(*q.tail).links.get()).next = p;
            }
            q.tail = p;
            q.count += 1;
        }
        if arch::idle_deadline_enabled() {
            let deadline = self.deadline.load(Ordering::Relaxed);
            if deadline < q.next {
                q.next = deadline;
                if !q.servicing {
                    drop(q);
                    arch::kick_clockevent();
                }
            }
        }
    }
    fn disarm(&self) {
        let mut q = TIMERS.lock();
        // SAFETY: caller pins the node until removal under the timer condition.
        unsafe { timer_remove(&mut q, self as *const Self as *mut Self) }
    }

    fn wait_task<T>(&self, armed: &AtomicBool, deadline: u64, f: impl FnOnce() -> T) -> T {
        struct Armed<'a>(&'a TimerNode, &'a AtomicBool);
        impl Drop for Armed<'_> {
            fn drop(&mut self) {
                self.0.disarm();
                self.1.store(false, Ordering::Release);
            }
        }
        assert!(!armed.swap(true, Ordering::Acquire));
        let _armed = Armed(self, armed);
        let TimerTarget::Task(target) = &self.target else {
            unreachable!()
        };
        target.store(task::current(), Ordering::Relaxed);
        self.deadline.store(deadline, Ordering::Relaxed);
        self.arm();
        f()
    }
}

fn park_for_deadline(deadline: u64, prepare: fn(*mut Task)) {
    let flags = arch::disable();
    let owner = task::current();
    prepare(owner);
    if now() >= deadline {
        let mut wakes = task::WakeBatch::new();
        wakes.wake(owner);
        wakes.publish();
    }
    task::park(flags);
}

/// The task object is pinned in shared kernel memory. Its storage poll timer
/// is independent of the syscall's wait registration and requires no allocation.
#[cfg(not(feature = "qualification"))]
pub(crate) struct StoragePoll {
    node: TimerNode,
    armed: AtomicBool,
}

#[cfg(not(feature = "qualification"))]
impl StoragePoll {
    pub(crate) fn new() -> Self {
        Self {
            node: TimerNode::new(0, TimerTarget::Task(AtomicPtr::new(ptr::null_mut()))),
            armed: AtomicBool::new(false),
        }
    }

    /// Only the running continuation uses its own timer. A submitted I/O
    /// must finish even when the caller is cancelled.
    pub(crate) fn park(deadline: u64, must_finish: bool) {
        // SAFETY: current execution pins the task through timer disarm.
        let Some(task) = (unsafe { task::current().as_ref() }) else {
            core::hint::spin_loop();
            return;
        };
        let prepare = if must_finish || task.storage_commit_active() {
            task::prepare_io_park
        } else {
            task::prepare_park
        };
        task.storage_poll
            .node
            .wait_task(&task.storage_poll.armed, deadline, || {
                park_for_deadline(deadline, prepare)
            });
    }
}

/// Permanent worker deadline. Fund the timer record before publishing the
/// worker. Its direct-map allocation is visible to the independent timer
/// service, including while the worker's private stack is parked.
pub struct TaskDeadline {
    node: Owned<TimerNode>,
    armed: AtomicBool,
}
impl TaskDeadline {
    pub fn new() -> Result<Self, Error> {
        Ok(Self {
            node: Owned::new(TimerNode::new(
                0,
                TimerTarget::Task(AtomicPtr::new(ptr::null_mut())),
            ))?,
            armed: AtomicBool::new(false),
        })
    }

    /// Sleep until this clock deadline or a concurrent wake. A timer may
    /// fire before park registration, so recheck the clock under IRQ mask.
    pub(crate) fn park_until(&self, deadline: u64) {
        self.park_until_with(deadline, task::prepare_park);
    }

    /// Preserve a controller completion's timed park during an admitted ext4 commit.
    #[cfg(any(not(feature = "qualification"), feature = "m27-vtd-tests"))]
    pub(crate) fn park_storage_until(&self, deadline: u64) {
        let owner = task::current();
        // SAFETY: the caller's kernel continuation keeps the current task live.
        let admitted = unsafe { (*owner).storage_commit_active() };
        let prepare = if admitted {
            task::prepare_io_park
        } else {
            task::prepare_park
        };
        self.park_until_with(deadline, prepare);
    }

    fn park_until_with(&self, deadline: u64, prepare: fn(*mut Task)) {
        self.wait(deadline, || park_for_deadline(deadline, prepare));
    }

    /// The callback checks time after registering to park, since the wake can
    /// occur before registration. On return the timer no longer retains a task.
    pub fn wait<T>(&self, deadline: u64, f: impl FnOnce() -> T) -> T {
        self.node.wait_task(&self.armed, deadline, f)
    }
}

unsafe fn timer_remove(q: &mut TimerState, p: *mut TimerNode) {
    // SAFETY: list condition pins caller-owned timer node and links.
    unsafe {
        let l = &mut *(*p).links.get();
        if !l.linked {
            return;
        }
        if l.prev.is_null() {
            q.head = l.next;
        } else {
            (*(*l.prev).links.get()).next = l.next;
        }
        if l.next.is_null() {
            q.tail = l.prev;
        } else {
            (*(*l.next).links.get()).prev = l.prev;
        }
        l.linked = false;
        q.count -= 1;
    }
}
impl Drop for Timer<'_> {
    fn drop(&mut self) {
        self.node().disarm();
        if let Self::Inline(wait) = self {
            // SAFETY: disarm synchronized with any worker access and removed
            // the node from the timer list. The guard still owns the slot.
            unsafe { *wait.timer.get() = None };
        }
    }
}
pub fn tick() {
    let flags = arch::disable();
    let mut wakes = WakeBatch::new();
    {
        let q = TIMERS.lock();
        if q.count != 0 && !q.worker.is_null() {
            wakes.wake(q.worker);
        }
    }
    wakes.publish();
    arch::restore(flags);
}
/// Conservative minimum. Cancellation can leave one harmless early
/// interrupt, and the worker recomputes the minimum as it scans.
pub(crate) fn next_clockevent() -> u64 {
    let q = TIMERS.lock();
    if q.servicing { u64::MAX } else { q.next }
}

pub(crate) fn clockevent(now: u64) {
    let mut wakes = WakeBatch::new();
    {
        let mut q = TIMERS.lock();
        if !q.servicing && now >= q.next && !q.worker.is_null() {
            q.servicing = true;
            wakes.wake(q.worker);
        }
    }
    wakes.publish();
}

pub fn bootstrap() -> Result<(), Error> {
    clock::monotonic_ns()?; // No-error public clock requires a qualified source.
    let p = task::construct_worker(timer_worker as *const () as u64)?;
    TIMERS.lock().worker = p;
    // SAFETY: private permanent service, now initialized before publication.
    unsafe {
        task::publish_worker(p);
    }
    Ok(())
}
extern "C" fn timer_worker() -> ! {
    let clockevent = arch::idle_deadline_enabled();
    loop {
        let count = {
            let mut q = TIMERS.lock();
            if clockevent {
                q.servicing = true;
                q.next = u64::MAX;
            }
            q.count
        };
        let mut next_deadline = u64::MAX;
        for _ in 0..count {
            let flags = arch::disable();
            let mut wakes = WakeBatch::new();
            {
                let mut q = notification_lock(&TIMERS);
                let p = q.head;
                if !p.is_null() {
                    // SAFETY: timer condition pins node and sleeping caller.
                    unsafe {
                        let deadline = (*p).deadline.load(Ordering::Relaxed);
                        if now() >= deadline {
                            timer_remove(&mut q, p);
                            match &(*p).target {
                                TimerTarget::Signal(signal) => (**signal).notify(&mut wakes),
                                TimerTarget::Task(task) => wakes.wake(task.load(Ordering::Relaxed)),
                            }
                        } else {
                            next_deadline = next_deadline.min(deadline);
                            if q.head != q.tail {
                                let next = (*(*p).links.get()).next;
                                q.head = next;
                                (*(*next).links.get()).prev = ptr::null_mut();
                                (*(*q.tail).links.get()).next = p;
                                (*(*p).links.get()).prev = q.tail;
                                (*(*p).links.get()).next = ptr::null_mut();
                                q.tail = p;
                            }
                        }
                    }
                }
            }
            wakes.publish();
            arch::restore(flags);
        }
        let flags = arch::disable();
        {
            let mut q = TIMERS.lock();
            task::prepare_park(q.worker);
            if clockevent {
                // Concurrent registrations contribute separately through
                // q.next, including any appended after the scan began.
                q.next = q.next.min(next_deadline);
                q.servicing = false;
            }
        }
        if clockevent {
            arch::kick_clockevent();
        }
        task::park(flags);
    }
}

struct Argument {
    bytes: Segmented,
    next: Option<Owned<Argument>>,
}
struct Arguments {
    head: Option<Owned<Argument>>,
}
impl Arguments {
    /// Replace argv[0] with INTERPRETER [OPTION] SCRIPT while preserving the
    /// remaining counted arguments. Private failures unwind the whole list.
    fn script(
        &mut self,
        directive: crate::executable::Shebang,
        path: Segmented,
        count: &mut u64,
        total: &mut u64,
    ) -> Result<(), i64> {
        if let Some(mut old) = self.head.take() {
            self.head = old.next.take();
            *count -= 1;
            *total -= old.bytes.len() as u64 + 9;
        }
        for bytes in [Some(path), directive.operand, Some(directive.interpreter)]
            .into_iter()
            .flatten()
        {
            *total = total
                .checked_add(bytes.len() as u64)
                .and_then(|n| n.checked_add(9)) // argv pointer and terminator
                .ok_or(-22)?;
            *count = count.checked_add(1).ok_or(-22)?;
            let mut node = Owned::new(Argument { bytes, next: None }).map_err(errno)?;
            node.next = self.head.take();
            self.head = Some(node);
        }
        Ok(())
    }
}
impl Drop for Arguments {
    fn drop(&mut self) {
        while let Some(mut n) = self.head.take() {
            self.head = n.next.take();
        }
    }
}
// The temporary name index uses separately funded nodes. Sorting linked runs
// avoids hash collision attacks and recursive destruction, with O(N log N)
// comparisons. The number of run heads follows address width, not a resource cap.
struct EnvironmentEntry {
    offset: usize,
    len: usize,
    name: usize,
    next: Option<Owned<EnvironmentEntry>>,
}
struct EnvironmentEntries {
    head: Option<Owned<EnvironmentEntry>>,
}
impl Drop for EnvironmentEntries {
    fn drop(&mut self) {
        while let Some(mut entry) = self.head.take() {
            self.head = entry.next.take();
        }
    }
}
struct EnvironmentIndex {
    entry: *const EnvironmentEntry,
    sorted: core::cell::Cell<*const EnvironmentIndex>,
    next: Option<Owned<EnvironmentIndex>>,
}
struct EnvironmentIndexes {
    head: Option<Owned<EnvironmentIndex>>,
}
impl Drop for EnvironmentIndexes {
    fn drop(&mut self) {
        while let Some(mut node) = self.head.take() {
            self.head = node.next.take();
        }
    }
}
#[cfg(feature = "qualification")]
pub fn environment_entry_bytes() -> usize {
    core::mem::size_of::<EnvironmentEntry>()
}
#[cfg(feature = "qualification")]
pub fn environment_index_bytes() -> usize {
    core::mem::size_of::<EnvironmentIndex>()
}
fn environment_name(bytes: &IndexedBuffer, offset: usize, len: usize) -> Result<usize, i64> {
    let mut name = None;
    let mut at = 0;
    while at < len {
        for &b in bytes.chunk(offset + at, len - at) {
            if b == 0 {
                return Err(-22);
            }
            if name.is_none() {
                if b == b'=' && at != 0 {
                    name = Some(at);
                } else if !(b.is_ascii_alphabetic() || b == b'_' || (at != 0 && b.is_ascii_digit()))
                {
                    return Err(-22);
                }
            }
            at += 1;
        }
    }
    name.ok_or(-22)
}
fn compare_names(
    bytes: &IndexedBuffer,
    a: &EnvironmentEntry,
    b: &EnvironmentEntry,
) -> core::cmp::Ordering {
    let end = a.name.min(b.name);
    let mut at = 0;
    while at < end {
        let x = bytes.chunk(a.offset + at, end - at);
        let y = bytes.chunk(b.offset + at, end - at);
        let len = x.len().min(y.len());
        let order = x[..len].cmp(&y[..len]);
        if !order.is_eq() {
            return order;
        }
        at += len;
    }
    a.name.cmp(&b.name)
}
// SAFETY: all input links refer to distinct sorted runs pinned by entries.
// Mutation only changes non-owning index links, never the ownership chain.
unsafe fn merge_names(
    bytes: &IndexedBuffer,
    mut a: *const EnvironmentIndex,
    mut b: *const EnvironmentIndex,
) -> *const EnvironmentIndex {
    let mut head = ptr::null();
    let mut tail: *const EnvironmentIndex = ptr::null();
    // SAFETY: the caller pins all nodes and provides disjoint acyclic runs.
    unsafe {
        while !a.is_null() && !b.is_null() {
            let node = if compare_names(bytes, &*(*a).entry, &*(*b).entry).is_le() {
                let n = a;
                a = (*a).sorted.get();
                n
            } else {
                let n = b;
                b = (*b).sorted.get();
                n
            };
            if tail.is_null() {
                head = node;
            } else {
                (*tail).sorted.set(node);
            }
            tail = node;
        }
        let rest = if a.is_null() { b } else { a };
        if tail.is_null() {
            rest
        } else {
            (*tail).sorted.set(rest);
            head
        }
    }
}
impl EnvironmentEntries {
    fn unique(&self, bytes: &IndexedBuffer) -> Result<(), i64> {
        let mut index = EnvironmentIndexes { head: None };
        let mut tail = &mut index.head;
        let mut entry = self.head.as_deref();
        let mut count = 0u64;
        while let Some(n) = entry {
            *tail = Some(
                Owned::new(EnvironmentIndex {
                    entry: n as *const EnvironmentEntry,
                    sorted: core::cell::Cell::new(ptr::null()),
                    next: None,
                })
                .map_err(errno)?,
            );
            tail = &mut tail.as_mut().unwrap().next;
            entry = n.next.as_deref();
            count += 1;
        }
        #[cfg(feature = "qualification")]
        crate::process_tests::environment_sample("index-overlap", count);
        #[cfg(not(feature = "qualification"))]
        let _ = count;
        let mut runs: [*const EnvironmentIndex; usize::BITS as usize] =
            [ptr::null(); usize::BITS as usize];
        let mut entry = index.head.as_deref();
        while let Some(n) = entry {
            let mut run = n as *const EnvironmentIndex;
            let mut i = 0;
            while !runs[i].is_null() {
                // SAFETY: entries pins all runs, each run is disjoint.
                run = unsafe { merge_names(bytes, runs[i], run) };
                runs[i] = ptr::null();
                i += 1;
            }
            runs[i] = run;
            entry = n.next.as_deref();
        }
        let mut run = ptr::null();
        for other in runs {
            // SAFETY: each node belongs to exactly one of the remaining runs.
            run = unsafe { merge_names(bytes, run, other) };
        }
        // SAFETY: self pins the whole sorted index until this scan completes.
        unsafe {
            while !run.is_null() {
                let next = (*run).sorted.get();
                if !next.is_null() && compare_names(bytes, &*(*run).entry, &*(*next).entry).is_eq()
                {
                    return Err(-22);
                }
                run = next;
            }
        }
        Ok(())
    }
}
fn spawn_descriptor(t: &Task, address: u64) -> Result<[u64; 21], i64> {
    let mut d = [0u64; 21];
    let vm = t.space.resident().map_err(|_| -125)?;
    // SAFETY: private integer storage accepts every bit pattern. Read the header
    // first so unsupported versions are rejected without reading their bodies.
    let bytes = unsafe { core::slice::from_raw_parts_mut(d.as_mut_ptr().cast(), 16) };
    vm.read(address, bytes).map_err(|_| -14)?;
    let version = d[1];
    let length = match (d[0], version) {
        (88, 2) => 88,
        (128, 3) => 128,
        (152, 4) => 152,
        (160, 5) => 160,
        (168, 6) => 168,
        (96, 7) => 96,
        (168, 8) => 168,
        _ => return Err(-22),
    };
    // Read the whole descriptor again, then check its header to reject races.
    // SAFETY: private integer storage, extent selected by the validated header.
    let bytes = unsafe { core::slice::from_raw_parts_mut(d.as_mut_ptr().cast(), length) };
    vm.read(address, bytes).map_err(|_| -14)?;
    if (d[0], d[1]) != (length as u64, version) {
        return Err(-22);
    }
    Ok(d)
}
pub(crate) fn load_errno(error: crate::executable::LoadError) -> i64 {
    use crate::executable::LoadError::*;
    match error {
        Filesystem(e) => crate::filesystem::errno(e),
        Elf(gultall_core::elf::Error::Unsupported) => -95,
        Elf(gultall_core::elf::Error::NoMemory) => -12,
        Elf(_) | Shebang => -8,
        Allocation(e) => errno(e),
    }
}
pub fn spawn(t: &Task, address: u64) -> Result<u64, i64> {
    let d = spawn_descriptor(t, address)?;
    spawn_prepared(t, d, None)
}

pub(crate) fn spawn_brokered(
    t: &Task,
    arguments: [u64; 2],
    environment: [u64; 2],
    broker: crate::login::BrokerLaunch,
) -> Result<u64, i64> {
    let mut d = [0; 21];
    d[1] = 4;
    d[5..7].copy_from_slice(&arguments);
    d[9..11].copy_from_slice(&environment);
    spawn_prepared(t, d, Some(broker))
}

fn spawn_prepared(
    t: &Task,
    d: [u64; 21],
    mut broker: Option<crate::login::BrokerLaunch>,
) -> Result<u64, i64> {
    use crate::process_observation::SystemService;
    use gultall_core::elf::Reader;
    #[cfg(feature = "m42b-profile")]
    let spawn_start = crate::process::now();
    if t.space
        .login
        .as_ref()
        .is_some_and(|session| session.greeter())
    {
        return Err(-13);
    }
    let bootstrap = t.space.critical.load(Ordering::Acquire);
    let mut service = if d[1] == 6 {
        if !bootstrap {
            return Err(-13);
        }
        (d[20] != 0)
            .then(|| SystemService::from_launch(d[20]))
            .transpose()?
    } else {
        None
    };
    let explicit_login = d[1] == 5 || d[1] == 6 && d[19] != 0;
    let login = if let Some(broker) = &broker {
        Some(broker.session.clone())
    } else if explicit_login {
        Some(crate::login::for_spawn(t, d[19])?)
    } else {
        t.space.login.clone()
    };
    if matches!(service, Some(SystemService::Crash | SystemService::Runas)) && login.is_some()
        || service == Some(SystemService::Greeter)
            && !login.as_ref().is_some_and(|session| session.greeter())
        || service == Some(SystemService::Compositor)
            && login.as_ref().is_some_and(|session| !session.signed_in())
    {
        return Err(-13);
    }
    let principal = if let Some(broker) = &broker {
        Some(broker.target.clone())
    } else if explicit_login {
        login.as_ref().and_then(|s| s.principal.clone())
    } else {
        t.space.principal.clone()
    };
    let folder_action = d[1] == 7;
    let hosted = d[1] == 8;
    let console = (3..=6).contains(&d[1]) || hosted;
    if hosted && (d[2] != 0 || d[7..9] != [0; 2] || d[12..16] != [0; 4]) {
        return Err(-22);
    }
    let action_directory = folder_action
        .then(|| crate::filesystem::opened_directory(t, d[11]))
        .transpose()?;
    let hosted_directory = (hosted && d[11] != 0)
        .then(|| crate::filesystem::hosted_directory(t, d[11]))
        .transpose()?;
    let new_job = d[2] & 1 != 0;
    let background = d[2] & 2 != 0;
    if (d[2] != 0 && (!console || !new_job || d[11] == 0)) || d[2] & !3 != 0 {
        return Err(-22);
    }
    if console && d[14] == 0 && d[15] != 0 {
        return Err(-22);
    }
    if console && !hosted && ((d[11] == 0 && d[12] != 0) || (d[11] != 0 && d[13] != u64::MAX)) {
        return Err(-22);
    }
    let ordinary_grants = d[8]
        .checked_sub(u64::from(console && d[11] == 0 && d[13] != 0))
        .ok_or(-22)?;
    let grant_count = ordinary_grants
        .checked_add(u64::from(console && d[14] != 0))
        .ok_or(-22)?;
    let path = broker.is_none().then(|| input(t, d[3], d[4])).transpose()?;
    let argdesc = input(t, d[5], d[6].checked_mul(16).ok_or(-22)?)?;
    let grantdesc = input(t, d[7], d[8].checked_mul(16).ok_or(-22)?)?;
    let hosted_desc = if hosted {
        Some(input(t, d[19], d[20].checked_mul(16).ok_or(-22)?)?)
    } else {
        None
    };
    let mut args = Arguments { head: None };
    let mut tail = &mut args.head;
    let record_bytes = if console { 96u64 } else { 80u64 };
    let mut total = record_bytes
        .checked_add(
            d[6].checked_add(1)
                .and_then(|n| n.checked_mul(8))
                .ok_or(-22)?,
        )
        .and_then(|n| n.checked_add(grant_count.checked_mul(24)?))
        .ok_or(-22)?;
    let reader = argdesc.cursor();
    for i in 0..d[6] {
        let mut entry = [0; 16];
        reader.read(i as usize * 16, &mut entry);
        let at = u64::from_le_bytes(entry[..8].try_into().unwrap());
        let len = u64::from_le_bytes(entry[8..].try_into().unwrap());
        let bytes = input(t, at, len)?;
        if bytes.segments().any(|chunk| chunk.contains(&0)) {
            return Err(-22);
        }
        total = total
            .checked_add(len)
            .and_then(|n| n.checked_add(1))
            .ok_or(-22)?;
        let node = Owned::new(Argument { bytes, next: None }).map_err(errno)?;
        *tail = Some(node);
        tail = &mut tail.as_mut().unwrap().next;
    }
    drop(argdesc);
    let mut environment = EnvironmentEntries { head: None };
    total = total
        .checked_add(
            d[10]
                .checked_add(1)
                .and_then(|n| n.checked_mul(8))
                .ok_or(-22)?,
        )
        .ok_or(-22)?;
    let descriptors = input(t, d[9], d[10].checked_mul(16).ok_or(-22)?)?;
    let reader = descriptors.cursor();
    let descriptor = |i| {
        let mut raw = [0; 16];
        reader.read(i * 16, &mut raw);
        (
            u64::from_le_bytes(raw[..8].try_into().unwrap()),
            u64::from_le_bytes(raw[8..].try_into().unwrap()),
        )
    };
    let mut bytes = 0u64;
    for i in 0..d[10] as usize {
        let (at, len) = descriptor(i);
        if len == 0 {
            return Err(-22);
        }
        gultall_core::user_range(at, len).map_err(|_| -14)?;
        bytes = bytes.checked_add(len).ok_or(-22)?;
    }
    total = total
        .checked_add(bytes)
        .and_then(|n| n.checked_add(d[10]))
        .ok_or(-22)?;
    let mut storage = Segmented::new(bytes as usize).map_err(errno)?;
    {
        let vm = t.space.resident().map_err(|_| -125)?;
        let mut chunks = storage.segments_mut();
        let mut chunk = chunks.next().unwrap_or_default();
        for i in 0..d[10] as usize {
            let (mut at, mut len) = descriptor(i);
            while len != 0 {
                if chunk.is_empty() {
                    chunk = chunks.next().unwrap();
                }
                let count = len.min(chunk.len() as u64) as usize;
                vm.read(at, &mut chunk[..count]).map_err(|_| -14)?;
                at += count as u64;
                len -= count as u64;
                chunk = &mut chunk[count..];
            }
        }
    }
    let packed = IndexedBuffer::new(storage).map_err(errno)?;
    let mut offset = 0;
    let mut tail = &mut environment.head;
    for i in 0..d[10] as usize {
        let (_, len) = descriptor(i);
        let len = len as usize;
        let name = environment_name(&packed, offset, len)?;
        let node = Owned::new(EnvironmentEntry {
            offset,
            len,
            name,
            next: None,
        })
        .map_err(errno)?;
        *tail = Some(node);
        tail = &mut tail.as_mut().unwrap().next;
        offset += len;
    }
    drop(descriptors);
    environment.unique(&packed)?;
    #[cfg(feature = "qualification")]
    crate::process_tests::environment_sample("snapshot", d[10]);
    let broker_client = broker.as_ref().map(|broker| broker.client.clone());
    let source = broker_client.as_ref().unwrap_or(&t.space);
    let mut ctx = source.fs.as_ref().ok_or(-22)?.fork();
    if let Some(directory) = action_directory.as_ref().or(hosted_directory.as_ref()) {
        ctx.replace(directory.clone());
    }
    let mut argc = d[6];
    let name = crate::process_observation::Name::from_path(
        &broker
            .as_ref()
            .map_or_else(
                || path.as_ref().unwrap(),
                |broker| broker.witness.location(),
            )
            .cursor(),
    );
    #[cfg(not(feature = "qualification"))]
    let mut installer_review = false;
    #[cfg(feature = "m42b-profile")]
    let load_start = crate::process::now();
    let mut format_input = None;
    let mut recovery_power = None;
    #[cfg(not(feature = "qualification"))]
    let mut recovery_mount = false;
    let mut dynamic_entry = None;
    let image_protection = match &broker {
        Some(broker) if broker.witness.protected() => Some(crate::login::Subject {
            session: broker.session.clone(),
            principal: broker.client.principal.as_ref().ok_or(-13)?.clone(),
        }),
        Some(_) => None,
        None => t.space.image_protection.clone(),
    };
    let child = if let Some(broker) = &broker {
        ctx.replace(broker.target.home.clone());
        if let Some((directive, script)) = broker.witness.script()? {
            let source = crate::filesystem::SCRIPT_SOURCE_PATH;
            let mut private = Segmented::new(source.len()).map_err(errno)?;
            private.write(0, source).map_err(errno)?;
            args.script(directive, private, &mut argc, &mut total)?;
            ctx.install_script(script)?;
        }
        if let Some(program) = broker
            .witness
            .dynamic_program(image_protection.clone())
            .map_err(load_errno)?
        {
            let (child, entry) = task::construct_dynamic(ctx, program).map_err(errno)?;
            dynamic_entry = Some(entry);
            child
        } else {
            task::construct_native(
                ctx,
                crate::executable::Source::Staged(broker.witness.native_image()),
                broker.witness.native_path(),
            )
            .map_err(load_errno)?
        }
    } else if d[1] == 6 {
        let (image, image_path) =
            crate::executable::service_snapshot(t, &ctx, path.as_ref().unwrap())
                .map_err(load_errno)?;
        if service.is_none()
            && crate::filesystem::boot_recovery()
            && login.is_none()
            && d[11] != 0
            && d[12] & 1 != 0
            && !image_path.truncated
            && &image_path.bytes[..image_path.len] == b"/bin/shell"
        {
            service = Some(SystemService::RecoveryShell);
        }
        if let Some(home) = &principal {
            ctx.replace(home.home.clone());
        }
        task::construct_native(ctx, crate::executable::Source::Staged(&image), image_path)
            .map_err(load_errno)?
    } else {
        let path = path.unwrap();
        let access = crate::filesystem::access(t);
        #[cfg(not(feature = "qualification"))]
        let installer = crate::filesystem::live_installer()
            && login.as_ref().is_some_and(|session| session.signed_in())
            && principal.is_some()
            && crate::fs_bytes::Bytes::equals(&path, crate::executable::INSTALLER_PATH);
        #[cfg(not(feature = "qualification"))]
        let (script_loc, image, image_path) = if installer {
            installer_review = true;
            let (bytes, image_path) =
                crate::executable::installer_snapshot(&ctx, &access, action_directory.as_ref())
                    .map_err(load_errno)?;
            (
                None,
                crate::executable::Executable::Staged(bytes),
                image_path,
            )
        } else {
            let (loc, image) = crate::executable::open_action(
                &ctx,
                &access,
                &path.cursor(),
                action_directory.as_ref(),
            )
            .map_err(load_errno)?;
            let image_path = loc.crash_path();
            (Some(loc), image, image_path)
        };
        #[cfg(feature = "qualification")]
        let (script_loc, image, image_path) = {
            let (loc, image) = crate::executable::open_action(
                &ctx,
                &access,
                &path.cursor(),
                action_directory.as_ref(),
            )
            .map_err(load_errno)?;
            let image_path = loc.crash_path();
            (Some(loc), image, image_path)
        };
        let (directive, registered) = crate::executable::dispatch(
            image.source(),
            !explicit_login && principal.is_some() && script_loc.is_some(),
        )
        .map_err(load_errno)?;
        let (location, image, image_path) = if let Some(directive) = directive {
            let script = script_loc.as_ref().ok_or(-8)?;
            if registered {
                // Access::Execute already requires READ | EXECUTE. Keep the
                // admitted bytes, never resolve the original path again.
                format_input = Some(Owned::new(image).map_err(errno)?);
            } else {
                drop(image);
            }
            let (location, interpreter) = crate::executable::open_interpreter(
                &ctx,
                &access,
                &directive.interpreter.cursor(),
                script,
                action_directory.as_ref(),
            )
            .map_err(load_errno)?;
            drop(script_loc);
            args.script(directive, path, &mut argc, &mut total)?;
            let image_path = location.crash_path();
            (Some(location), interpreter, image_path)
        } else {
            if t.space.observation.system_service == Some(SystemService::RecoveryShell)
                && new_job
                && !background
                && !image_path.truncated
            {
                let path = &image_path.bytes[..image_path.len];
                #[cfg(not(feature = "qualification"))]
                {
                    recovery_mount = path == b"/bin/disk";
                }
                recovery_power = match path {
                    b"/bin/shutdown" => Some(crate::platform_power::Action::Shutdown),
                    b"/bin/reboot" => Some(crate::platform_power::Action::Reboot),
                    _ => None,
                };
            }
            (script_loc, image, image_path)
        };
        if explicit_login && let Some(principal) = &principal {
            ctx.replace(principal.home.clone());
        }
        if crate::executable::dynamic::is_dynamic(image.source()).map_err(load_errno)? {
            let location = location.ok_or(-8)?;
            let dynamic_access = if explicit_login {
                match (&login, &principal) {
                    (Some(session), Some(principal)) => {
                        crate::vfs::AccessContext::Authenticated(crate::login::Subject {
                            session: session.clone(),
                            principal: principal.clone(),
                        })
                    }
                    (Some(session), _) if session.greeter() => crate::vfs::AccessContext::Greeter,
                    _ => access,
                }
            } else {
                access
            };
            let program = crate::executable::dynamic::Program::prepare(
                &ctx,
                &dynamic_access,
                image_protection.clone(),
                location,
                image,
            )
            .map_err(load_errno)?;
            let (child, entry) = task::construct_dynamic(ctx, program).map_err(errno)?;
            dynamic_entry = Some(entry);
            child
        } else {
            task::construct_native(ctx, image.source(), image_path).map_err(load_errno)?
        }
    };
    #[cfg(feature = "init-tests")]
    crate::init_tests::checkpoint(t, 3);
    #[cfg(feature = "m42b-profile")]
    let load_end = crate::process::now();
    // SAFETY: this call is the sole owner of a completely unpublished child.
    let result = unsafe {
        (|| {
            let child_ref = &mut *child;
            child_ref.space.observation.name = name;
            #[cfg(not(feature = "qualification"))]
            {
                child_ref.space.installer_review = installer_review;
                child_ref.space.recovery_mount = recovery_mount;
            }
            child_ref.space.observation.system_service = service;
            child_ref.space.format_input = format_input;
            child_ref.space.recovery_power = recovery_power;
            if service == Some(SystemService::Crash) {
                *child_ref.space.crash_consumer.get_mut() =
                    Some(crate::crash::Consumer::reserve()?);
            }
            child_ref.space.startup_reporter = login.is_none()
                && !matches!(service, Some(SystemService::Runas | SystemService::Crash))
                && bootstrap;
            #[cfg(all(feature = "m38c-storage-fixture", not(feature = "qualification")))]
            if service == Some(SystemService::StorageFixture) {
                if login.is_some() {
                    return Err(-13);
                }
                child_ref.space.storage_fixture =
                    Some(crate::block::admin::StorageFixture::resolve()?);
                child_ref.space.startup_reporter = false;
            }
            child_ref.space.login = login;
            child_ref.space.principal = principal;
            #[cfg(feature = "qualification")]
            let delegation = (!explicit_login)
                .then(|| crate::process_tests::delegation_owner(t))
                .flatten();
            #[cfg(not(feature = "qualification"))]
            let delegation: Option<bool> = None;
            if let Some(broker) = &broker {
                child_ref.space.identity_transition = child_ref.id;
                child_ref.space.audit_transition = broker.audit_id;
                child_ref
                    .space
                    .remount_grant
                    .store(broker.remount, Ordering::Relaxed);
                child_ref.space.delegation_owner = Some(broker.client.clone());
                crate::console_session::inherit_terminal(&broker.client, &child_ref.space)?;
            } else if !explicit_login {
                child_ref.space.identity_transition = t.space.identity_transition;
                child_ref.space.audit_transition = t.space.audit_transition;
                child_ref.space.delegation_owner = t.space.delegation_owner.clone();
                crate::console_session::inherit_terminal(&t.space, &child_ref.space)?;
                if delegation.is_some() {
                    child_ref.space.delegation_owner = Some(t.space.clone());
                }
            }
            child_ref.space.completion =
                Some(Completion::new(&child_ref.space.observation).map_err(errno)?);
            let domain_grant = if console && d[14] != 0 {
                if d[15] & !25 != 0 {
                    return Err(-22);
                }
                let source = crate::threads::lookup(&t.space, d[14], 8, d[15] | 8)?;
                let parent = source.authority.as_ref().ok_or(-13)?;
                if !parent.active() {
                    return Err(-13);
                }
                let token = crate::authority::Token::new(
                    child_ref.space.life.clone(),
                    Some(parent.clone()),
                    crate::authority::ACTIVE,
                )?;
                let mut object = crate::threads::Object::new(8, 0).map_err(errno)?;
                object.seat = Some(crate::seat::Object::Manager);
                object.authority = Some(token.clone());
                child_ref.space.input_domain = Some(token);
                let handle = crate::threads::install_exact(&child_ref.space, object, d[15])?;
                Some(Grant {
                    handle,
                    kind: 8,
                    rights: d[15],
                })
            } else {
                None
            };
            let owned_job = if new_job {
                Some(crate::console_job::Job::new(&t.space, &child_ref.space)?)
            } else {
                None
            };
            child_ref.space.job = owned_job.clone().or_else(|| source.job.clone());
            if child_ref.space.job.is_some() {
                child_ref.space.io_recovery.store(true, Ordering::Release);
            }
            let launch = if console && !hosted && d[11] != 0 {
                Some(crate::console_session::Launch::prepare(
                    t,
                    &child_ref.space,
                    d[11],
                    d[12],
                    background,
                    owned_job,
                )?)
            } else {
                None
            };
            let delegated_io = if broker.is_some() || delegation == Some(true) {
                if !console || launch.is_some() || d[13] != 0 || d[16..19] != [0; 3] {
                    return Err(-22);
                }
                Some(crate::console_session::DelegatedIo::prepare(
                    source,
                    &mut child_ref.space,
                )?)
            } else if folder_action {
                for i in 0..3 {
                    child_ref.space.standard.get_mut().values[i] =
                        crate::streams::Binding::resolve(
                            &t.space,
                            crate::streams::INHERIT_IF_AVAILABLE,
                            i,
                            false,
                        )?;
                }
                child_ref.space.standard.get_mut().exact = true;
                None
            } else {
                for (i, &handle) in d[16..19].iter().enumerate() {
                    child_ref.space.standard.get_mut().values[i] =
                        crate::streams::Binding::resolve(
                            &t.space,
                            handle,
                            i,
                            i == 0 && launch.is_some(),
                        )?;
                }
                if hosted {
                    child_ref.space.standard.get_mut().exact = true;
                }
                None
            };
            if let Some(descriptors) = &hosted_desc {
                child_ref.space.hosted_startup =
                    Some(hosted_startup(t, &child_ref.space, descriptors)?);
            }
            let mut output_handle = delegated_io
                .as_ref()
                .map_or_else(|| launch.as_ref().map_or(0, |l| l.handle), |io| io.output);
            let input_handle = delegated_io.as_ref().map_or(output_handle, |io| io.input);
            let mut grants =
                Segmented::new(usize::try_from(d[8].checked_mul(24).ok_or(-22)?).map_err(|_| -22)?)
                    .map_err(errno)?;
            let reader = grantdesc.cursor();
            {
                let mut chunks = grants.segments_mut();
                let mut output = chunks.next().unwrap_or(&mut []);
                for i in 0..d[8] {
                    let mut entry = [0; 16];
                    reader.read(i as usize * 16, &mut entry);
                    let handle = u64::from_le_bytes(entry[..8].try_into().unwrap());
                    let rights = u64::from_le_bytes(entry[8..].try_into().unwrap());
                    let grant =
                        crate::threads::startup_grant(&t.space, &child_ref.space, handle, rights)?;
                    if console && d[11] == 0 && d[13] == i + 1 {
                        crate::console_session::bind_grant(&child_ref.space, grant.handle, rights)?;
                        output_handle = grant.handle;
                        continue;
                    }
                    let raw = core::slice::from_raw_parts((&grant as *const Grant).cast(), 24);
                    let mut left = raw;
                    while !left.is_empty() {
                        if output.is_empty() {
                            output = chunks.next().unwrap();
                        }
                        let count = left.len().min(output.len());
                        output[..count].copy_from_slice(&left[..count]);
                        output = &mut output[count..];
                        left = &left[count..];
                    }
                }
            }
            if console && d[11] == 0 && d[13] > d[8] {
                return Err(-22);
            }
            let base = child_ref.space.space.private_region(total).map_err(errno)?;
            let argv = base + record_bytes;
            let grantbase = argv + (argc + 1) * 8;
            let envp = grantbase + grant_count * 24;
            let mut strings = envp + (d[10] + 1) * 8;
            let record = [
                record_bytes,
                if console { 4 } else { 3 },
                0,
                argc,
                argv,
                grant_count,
                if grant_count == 0 { 0 } else { grantbase },
                0,
                d[10],
                envp,
                output_handle,
                input_handle,
            ];
            child_ref.space.private_write(
                base,
                core::slice::from_raw_parts(record.as_ptr().cast(), record_bytes as usize),
            );
            let mut n = args.head.as_deref();
            let mut i = 0;
            while let Some(arg) = n {
                child_ref
                    .space
                    .private_write(argv + i * 8, &strings.to_le_bytes());
                for chunk in arg.bytes.segments() {
                    child_ref.space.private_write(strings, chunk);
                    strings += chunk.len() as u64;
                }
                strings += 1; // private_region zeroed the string's NUL terminator
                i += 1;
                n = arg.next.as_deref();
            }
            let mut n = environment.head.as_deref();
            let mut i = 0;
            while let Some(entry) = n {
                child_ref
                    .space
                    .private_write(envp + i * 8, &strings.to_le_bytes());
                let mut at = 0;
                while at < entry.len {
                    let chunk = packed.chunk(entry.offset + at, entry.len - at);
                    child_ref.space.private_write(strings, chunk);
                    strings += chunk.len() as u64;
                    at += chunk.len();
                }
                strings += 1;
                i += 1;
                n = entry.next.as_deref();
            }
            #[cfg(feature = "qualification")]
            crate::process_tests::environment_sample("child-overlap", d[10]);
            drop(environment);
            drop(packed);
            drop(args);
            let mut at = grantbase;
            for chunk in grants.segments() {
                let n = chunk
                    .len()
                    .min((grantbase + ordinary_grants * 24 - at) as usize);
                child_ref.space.private_write(at, &chunk[..n]);
                at += n as u64;
            }
            if let Some(grant) = &domain_grant {
                child_ref.space.private_write(
                    grantbase + ordinary_grants * 24,
                    core::slice::from_raw_parts((grant as *const Grant).cast(), 24),
                );
            }
            if child_ref
                .space
                .input_domain
                .as_ref()
                .is_some_and(|a| !a.active())
            {
                return Err(-13);
            }
            if let Some(entry) = dynamic_entry {
                let stack = entry
                    .finish(&mut child_ref.space.space, base, argc, argv, d[10], envp)
                    .map_err(errno)?;
                child_ref.replace_dynamic_startup(base, stack);
            } else {
                child_ref.space.image_protection = image_protection;
                child_ref.replace_startup(base);
            }
            #[cfg(feature = "m42b-profile")]
            crate::performance::spawn(name, child_ref.id, spawn_start, load_start, load_end);
            if let Some(io) = delegated_io {
                if let Some(broker) = &mut broker {
                    broker.revalidate()?;
                }
                io.publish(t, child, broker.as_ref())
            } else if let Some(l) = launch {
                l.publish(t, child)
            } else {
                crate::threads::publish_process(t, child)
            }
        })()
    };
    if result.is_err() {
        // SAFETY: failure before commit leaves sole unpublished ownership here.
        unsafe {
            task::discard(child);
        }
    } else {
        #[cfg(feature = "m23-tests")]
        crate::m23_tests::visit(crate::m23_tests::Work::Spawn);
        // Wake outside every commit lock; target choice matches commit_process.
        let flags = arch::disable();
        // SAFETY: do not dereference child after publication; process ID was
        // already selected but no CPU identity is retained, so wake all CPUs.
        for i in 0..arch::CPU_COUNT.load(Ordering::Acquire) as usize {
            arch::ipi(arch::by_index(i));
        }
        arch::restore(flags);
    }
    #[cfg(feature = "init-tests")]
    if result.is_ok() {
        crate::init_tests::checkpoint(t, 4);
    }
    #[cfg(feature = "qualification")]
    if let Ok(handle) = result {
        crate::process_tests::published(handle);
        crate::process_tests::checkpoint(4);
    }
    result
}

fn hosted_startup(
    t: &Task,
    child: &crate::threads::Process,
    input: &Segmented,
) -> Result<Segmented, i64> {
    use gultall_core::elf::Reader;
    let count = input.len() / 16;
    let mut records = Segmented::new(count.checked_mul(32).ok_or(-22)?).map_err(errno)?;
    let reader = input.cursor();
    let mut previous = None;
    for index in 0..count {
        let mut pair = [0; 16];
        reader.read(index * 16, &mut pair);
        let fd = u64::from_le_bytes(pair[..8].try_into().unwrap());
        let source = u64::from_le_bytes(pair[8..].try_into().unwrap());
        if fd > i32::MAX as u64 || previous.is_some_and(|old| fd <= old) {
            return Err(-22);
        }
        previous = Some(fd);
        let (object, rights) = crate::threads::hosted_descriptor(&t.space, source)?;
        let kind = if let Some(file) = &object.fs {
            match file.location.kind() {
                crate::vfs::Kind::File => 1,
                crate::vfs::Kind::Directory => 2,
                _ => return Err(-95),
            }
        } else {
            u64::from(object.kind)
        };
        let handle = crate::threads::install_exact(child, object, rights)?;
        let mut record = [0; 32];
        for (field, value) in record
            .as_chunks_mut::<8>()
            .0
            .iter_mut()
            .zip([fd, handle, kind, rights])
        {
            field.copy_from_slice(&value.to_le_bytes());
        }
        records.write(index * 32, &record).map_err(errno)?;
    }
    Ok(records)
}
