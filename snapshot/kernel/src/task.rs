//! Intrusive, per-CPU round-robin queues. Queue/CPU owns a unique Task pointer.
//! Scheduling traps pivot to a permanent scheduler stack before execution ownership
//! can transfer. CPL3 page faults retain a preemptible task-stack continuation. CR3 is flushed to the kernel root before release or reclamation.
use crate::{
    arch,
    memory::{self, Frame, Space, kernel_va},
    sync::Lock,
};
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU8, AtomicU64, Ordering};
use gultall_core::{Error, Ids, TaskState, VirtAddr};
#[cfg(feature = "qualification")]
pub const CODE: u64 = 0x400000;
pub const DATA: u64 = 0x600000;
pub const USER_STACK: u64 = 0x800000;
const NONE: u64 = u64::MAX;
static IDS: Lock<Ids> = Lock::new(Ids::new());
pub static LIVE: AtomicU64 = AtomicU64::new(0);

#[repr(C)]
pub struct Trap {
    pub r15: u64,
    pub r14: u64,
    pub r13: u64,
    pub r12: u64,
    pub r11: u64,
    pub r10: u64,
    pub r9: u64,
    pub r8: u64,
    pub rdi: u64,
    pub rsi: u64,
    pub rbp: u64,
    pub rdx: u64,
    pub rcx: u64,
    pub rbx: u64,
    pub rax: u64,
    pub vector: u64,
    pub error: u64,
    pub rip: u64,
    pub cs: u64,
    pub flags: u64,
    pub rsp: u64,
    pub ss: u64,
}
#[repr(C, align(16))]
pub struct Context {
    pub fx: [u8; 512],
    pub trap: u64,
    pub segments: u64,
    // Owned by this saved continuation, including across CPU migration.
    fs_base: u64,
}
const _: () =
    assert!(core::mem::size_of::<Trap>() == 176 && core::mem::size_of::<Context>() == 544);
const _: () = assert!(
    core::mem::offset_of!(Context, trap) == 512
        && core::mem::offset_of!(Context, segments) == 520
        && core::mem::offset_of!(Context, fs_base) == 528
        && core::mem::offset_of!(Trap, cs) == 144
);
/// Validate IRET state controlled by userspace, including an arbitrary user RSP.
/// Preserve arithmetic/debug/DF flags; force IF and clear IOPL, VM and NT.
fn user_return(t: &mut Trap) -> bool {
    if t.cs & 3 == 0 {
        return true;
    }
    let valid = gultall_core::user_range(t.rip, 1).is_ok()
        && (4096..=gultall_core::USER_END).contains(&t.rsp)
        && t.cs == 35
        && t.ss == 27;
    t.flags = (t.flags & 0x250dd5) | 0x202;
    valid
}
/// Distinct links for protocol admission and internal sleeping-lock contention.
/// Each lane is owned by at most one condition queue; that condition serializes
/// every access. The suspended continuation pins the task until it removes both.
pub struct WaitLinks {
    pub next: UnsafeCell<*mut Task>,
    pub prev: UnsafeCell<*mut Task>,
    pub linked: UnsafeCell<bool>,
}
impl WaitLinks {
    const fn new() -> Self {
        Self {
            next: UnsafeCell::new(core::ptr::null_mut()),
            prev: UnsafeCell::new(core::ptr::null_mut()),
            linked: UnsafeCell::new(false),
        }
    }
}
pub struct Task {
    pub space: crate::shared::Shared<crate::threads::Process>,
    pub member_next: UnsafeCell<*mut Task>,
    pub wait: WaitLinks,
    pub internal_wait: WaitLinks,
    pub(crate) process_wait: crate::process::InlineWait,
    #[cfg(not(feature = "qualification"))]
    pub(crate) storage_poll: crate::process::StoragePoll,
    pub(crate) futex_address: AtomicU64,
    wake_next: UnsafeCell<*mut Task>,
    pub ownership: Lock<()>,
    cancelled: AtomicBool,
    storage_commit: AtomicBool,
    ownership_closed: AtomicBool,
    pub owned: UnsafeCell<*mut crate::threads::Object>,
    /// Semaphore direct grant, protected by the semaphore condition lock.
    pub semaphore_granted: UnsafeCell<bool>,
    pub completion: Option<crate::shared::Shared<crate::threads::Object>>,
    pub exit_status: AtomicU64,
    pub vm_owned: AtomicU64,
    protection_retry: UnsafeCell<(u64, u64, u64, u64)>,
    park: Lock<u8>,
    job_execution: UnsafeCell<bool>,
    job_cpu: UnsafeCell<Option<usize>>,
    job_boundary: AtomicBool,
    stack_base: u64,
    stack_top: u64,
    user_stack: u64,
    startup: u64,
    member: bool,
    pub id: u64,
    observation_entry: Option<crate::process_observation::Entry>,
    context: UnsafeCell<u64>,
    next: UnsafeCell<*mut Task>,
    pub target: AtomicU64,
    pub progress: AtomicU64,
    #[cfg(feature = "m44c-io-trace")]
    pub(crate) idle_io_context: AtomicU8,
    #[cfg(feature = "qualification")]
    pub vm_active: core::sync::atomic::AtomicBool,
    #[cfg(feature = "qualification")]
    pub demand_active: core::sync::atomic::AtomicBool,
    #[cfg(feature = "qualification")]
    pub vm_phase: AtomicU8,
    #[cfg(feature = "qualification")]
    pub wait_ticket: AtomicU64,
    state: AtomicU8,
    kernel: bool,
    counted: bool,
    #[cfg(feature = "qualification")]
    scheduled: AtomicU64,
    #[cfg(feature = "qualification")]
    pub label: u8,
}
impl Task {
    /// Mapped kernel stack range `[lo, hi)`, excluding the bottom guard page.
    pub fn kernel_stack_bounds(&self) -> (u64, u64) {
        (
            self.stack_base.saturating_add(gultall_core::PAGE),
            self.stack_top,
        )
    }
    fn fatal_fault(
        &self,
        trap: &Trap,
        flags: u64,
        address: u64,
        reason: crate::crash::Reason,
        report: impl FnOnce(),
    ) {
        use crate::crash::Reason;
        let cause = match reason {
            Reason::Exception => [2, 0, trap.vector],
            Reason::DemandExhaustion => [3, 0, 0],
            Reason::InvalidReturn => [4, 0, 1],
        };
        if self.space.terminal(cause) {
            report();
            crate::crash::publish(self, trap, flags, address, reason);
        }
        self.space.terminate();
    }

    pub fn cancellation_requested(&self) -> bool {
        self.space.terminating.load(Ordering::Acquire) || self.cancelled.load(Ordering::Acquire)
    }

    /// The current continuation owns admission. A block-lock releaser can
    /// also inspect a queued waiter under the lock that pins its task.
    pub(crate) fn storage_commit_active(&self) -> bool {
        self.storage_commit.load(Ordering::Relaxed)
    }
    pub fn wait_links<const INTERNAL: bool>(&self) -> &WaitLinks {
        if INTERNAL {
            &self.internal_wait
        } else {
            &self.wait
        }
    }

    #[cfg(feature = "qualification")]
    pub fn test_stack_base(&self) -> u64 {
        self.stack_base
    }
    fn transition(&self, from: TaskState, to: TaskState) {
        assert!(from.permits(to));
        assert_eq!(
            self.state
                .compare_exchange(from as u8, to as u8, Ordering::AcqRel, Ordering::Relaxed),
            Ok(from as u8),
            "duplicate execution/queue ownership"
        );
    }
}
const _: () = assert!(core::mem::size_of::<Task>() <= 4096);
pub struct Queue {
    head: *mut Task,
    tail: *mut Task,
}
// SAFETY: queue links are accessed exclusively with the corresponding CPU queue lock.
unsafe impl Send for Queue {}
impl Queue {
    pub const fn new() -> Self {
        Self {
            head: core::ptr::null_mut(),
            tail: core::ptr::null_mut(),
        }
    }
    /// # Safety
    /// Caller transfers sole runnable ownership of p; it is not executing or queued.
    unsafe fn push(&mut self, p: *mut Task) {
        // SAFETY: caller transfers the unique link; tail belongs to this locked queue.
        unsafe {
            (*p).transition(TaskState::Ready, TaskState::Queued);
            (*p).next.get().write(core::ptr::null_mut());
            if self.tail.is_null() {
                self.head = p;
            } else {
                (*self.tail).next.get().write(p);
            }
            self.tail = p;
        }
    }
    fn pop(&mut self) -> *mut Task {
        let p = self.head;
        if !p.is_null() {
            // SAFETY: head belongs exclusively to this locked queue; ownership transfers out.
            unsafe {
                (*p).transition(TaskState::Queued, TaskState::Running);
                self.head = (*p).next.get().read();
                (*p).next.get().write(core::ptr::null_mut());
            }
            if self.head.is_null() {
                self.tail = core::ptr::null_mut();
            }
        }
        p
    }
    pub(crate) fn empty(&self) -> bool {
        self.head.is_null()
    }

    pub(crate) fn append(&mut self, other: &mut Self) -> bool {
        if other.empty() {
            return false;
        }
        // SAFETY: both queue owners are exclusive and the entries remain queued.
        unsafe {
            if self.tail.is_null() {
                self.head = other.head;
            } else {
                (*self.tail).next.get().write(other.head);
            }
        }
        self.tail = other.tail;
        *other = Self::new();
        true
    }
}

/// Move detached suspended continuations to a runnable queue. Their normal
/// selection gate rechecks suspension and cancellation before execution.
pub(crate) fn release_job_queue(queue: &mut Queue) {
    let cpu = arch::cpu();
    if cpu.queue.lock().append(queue) {
        arch::ipi(cpu);
    }
}

/// Construct privately; failed shells enter the same allocation-free reap path.
pub fn construct(path: &[u8], label: u8) -> Result<*mut Task, Error> {
    construct_path(crate::filesystem::context()?, path, label as u64).map_err(Error::from)
}
/// Caller owns the unpublished result until publication or discard. The explicit
/// filesystem context becomes the child's context; failure retains no child.
pub fn construct_path<B: crate::fs_bytes::Bytes + ?Sized>(
    ctx: crate::filesystem::Context,
    path: &B,
    argument: u64,
) -> Result<*mut Task, crate::executable::LoadError> {
    let (bytes, image_path) =
        crate::executable::open(&ctx, &crate::vfs::AccessContext::Kernel, path)?;
    let task = construct_image(ctx, bytes.source(), image_path, Some(argument))?;
    // SAFETY: the caller still exclusively owns this unpublished process.
    unsafe {
        let task = &mut *task;
        task.space.observation.set_name(path);
    }
    Ok(task)
}
/// Native spawn prepares its variable startup storage before publication, so it
/// does not allocate a redundant bootstrap record. Both callers share this loader.
pub fn construct_native(
    ctx: crate::filesystem::Context,
    source: crate::executable::Source<'_>,
    path: crate::crash::Path,
) -> Result<*mut Task, crate::executable::LoadError> {
    construct_image(ctx, source, path, None)
}
fn construct_image(
    ctx: crate::filesystem::Context,
    source: crate::executable::Source<'_>,
    path: crate::crash::Path,
    argument: Option<u64>,
) -> Result<*mut Task, crate::executable::LoadError> {
    #[cfg(feature = "qualification")]
    crate::executable_tests::checkpoint(2);
    // The immutable snapshot and validated plan are each acquired exactly once.
    let plan = crate::executable::validate(source)?;
    let task = construct_inner(
        Some(InitialImage::Static(source, &plan)),
        argument.unwrap_or(0),
        Some(ctx),
        argument.is_some(),
    )
    .map_err(crate::executable::LoadError::Allocation)?;
    let image = crate::crash::Image::new(path, source);
    // SAFETY: construction succeeded and the caller still owns the private task.
    unsafe {
        let task = &mut *task;
        task.space.crash_image = Some(image);
    }
    Ok(task)
}
enum InitialImage<'a> {
    Static(crate::executable::Source<'a>, &'a crate::executable::Plan),
    Dynamic(
        &'a mut Option<crate::executable::dynamic::Program>,
        &'a mut Option<crate::executable::dynamic::Entry>,
    ),
}

pub(crate) fn construct_dynamic(
    ctx: crate::filesystem::Context,
    program: crate::executable::dynamic::Program,
) -> Result<(*mut Task, crate::executable::dynamic::Entry), Error> {
    let mut crash_image = program.crash_image();
    let mut entry = None;
    let mut image = Some(program);
    let task = construct_inner(
        Some(InitialImage::Dynamic(&mut image, &mut entry)),
        0,
        Some(ctx),
        false,
    )?;
    // SAFETY: the task remains unpublished and independently owned.
    let unpublished = unsafe { &mut *task };
    let entry = entry.expect("dynamic construction produced entry metadata");
    crash_image.load_bias = entry.main_bias;
    unpublished.space.crash_image = Some(crash_image);
    Ok((task, entry))
}

fn construct_inner(
    image: Option<InitialImage<'_>>,
    argument: u64,
    fs: Option<crate::filesystem::Context>,
    bootstrap: bool,
) -> Result<*mut Task, Error> {
    let kernel = image.is_none();
    #[cfg(feature = "qualification")]
    let label = argument as u8;
    let node = kernel_va::Page::alloc()?;
    let p = node.ptr::<Task>();
    // SAFETY: private, page-aligned storage owns a fully initialized retirement shell.
    unsafe {
        p.write(Task {
            space: crate::threads::Process::new(fs)?,
            member_next: UnsafeCell::new(core::ptr::null_mut()),
            wait: WaitLinks::new(),
            internal_wait: WaitLinks::new(),
            process_wait: crate::process::InlineWait::new(),
            #[cfg(not(feature = "qualification"))]
            storage_poll: crate::process::StoragePoll::new(),
            futex_address: AtomicU64::new(0),
            wake_next: UnsafeCell::new(core::ptr::null_mut()),
            ownership: Lock::new(()),
            cancelled: AtomicBool::new(false),
            storage_commit: AtomicBool::new(false),
            ownership_closed: AtomicBool::new(false),
            owned: UnsafeCell::new(core::ptr::null_mut()),
            semaphore_granted: UnsafeCell::new(false),
            completion: None,
            exit_status: AtomicU64::new(0),
            vm_owned: AtomicU64::new(0),
            protection_retry: UnsafeCell::new((0, 0, 0, u64::MAX)),
            park: Lock::new(0),
            job_execution: UnsafeCell::new(false),
            job_cpu: UnsafeCell::new(None),
            job_boundary: AtomicBool::new(false),
            stack_base: memory::STACK,
            stack_top: memory::STACK_TOP,
            user_stack: 0,
            startup: 0,
            member: false,
            id: 0,
            observation_entry: None,
            context: UnsafeCell::new(0),
            next: UnsafeCell::new(core::ptr::null_mut()),
            target: AtomicU64::new(NONE),
            progress: AtomicU64::new(0),
            #[cfg(feature = "m44c-io-trace")]
            idle_io_context: AtomicU8::new(0),
            #[cfg(feature = "qualification")]
            vm_active: core::sync::atomic::AtomicBool::new(false),
            #[cfg(feature = "qualification")]
            demand_active: core::sync::atomic::AtomicBool::new(false),
            #[cfg(feature = "qualification")]
            vm_phase: AtomicU8::new(0),
            #[cfg(feature = "qualification")]
            wait_ticket: AtomicU64::new(0),
            state: AtomicU8::new(TaskState::Constructing as u8),
            kernel,
            counted: false,
            #[cfg(feature = "qualification")]
            scheduled: AtomicU64::new(0),
            #[cfg(feature = "qualification")]
            label,
        });
    }
    node.into_raw();
    // SAFETY: this constructing context exclusively owns the initialized shell.
    let result = unsafe { initialize(&mut *p, image, argument, kernel, bootstrap) };
    if let Err(error) = result {
        // SAFETY: unpublished shell has no stack/root execution references.
        unsafe {
            retire(p, TaskState::Constructing);
        }
        return Err(error);
    }
    // SAFETY: private initialization completed before any runnable publication.
    unsafe {
        (*p).transition(TaskState::Constructing, TaskState::Ready);
        if !kernel {
            assert!((*p).space.add(p));
            (*p).member = true;
        }
    }
    Ok(p)
}
fn initialize(
    task: &mut Task,
    image: Option<InitialImage<'_>>,
    argument: u64,
    kernel: bool,
    bootstrap: bool,
) -> Result<(), Error> {
    task.space.space = Space::new()?;
    let space = &mut task.space;
    let mut entry = 0;
    if let Some(image) = image {
        match image {
            InitialImage::Static(source, plan) => {
                space.fixed(USER_STACK - 4096, 4096)?;
                space.fixed(USER_STACK + 4096, 4096)?;
                entry = crate::executable::map(space, source, plan)?;
                let mut data = Frame::alloc()?;
                data.write_bytes(0, &[argument as u8]);
                space.map(
                    VirtAddr::new(DATA)?,
                    data,
                    memory::USER | memory::WRITE | memory::NX,
                )?;
                space.map(
                    VirtAddr::new(USER_STACK)?,
                    Frame::alloc()?,
                    memory::USER | memory::WRITE | memory::NX,
                )?;
            }
            InitialImage::Dynamic(program, output) => {
                let image_entry = program.take().expect("unpublished image").install(space)?;
                entry = image_entry.pc;
                *output = Some(image_entry);
            }
        }
    }
    let mut last = 0;
    for i in 1..=memory::STACK_PAGES {
        let f = Frame::alloc()?;
        last = f.physical().value();
        space.map(
            VirtAddr::new(memory::STACK + i * 4096)?,
            f,
            memory::WRITE | memory::NX,
        )?;
    }
    if !kernel && bootstrap {
        crate::console_session::bootstrap(space)?;
        task.startup = space.private_region(4096)?;
        // SAFETY: construction exclusively owns the initialized private mapping.
        unsafe {
            task.startup_record(0, 0, argument);
        }
    }
    let trap_va = memory::STACK_TOP - core::mem::size_of::<Trap>() as u64;
    let context_va = (trap_va - core::mem::size_of::<Context>() as u64) & !15;
    // SAFETY: last private stack frame contains both aligned saved context and trap.
    unsafe {
        memory::access_frame(last, true, |page| {
            let trap = page.add((trap_va & 4095) as usize).cast::<Trap>();
            let context = page.add((context_va & 4095) as usize).cast::<Context>();
            trap.write(core::mem::zeroed());
            (*trap).rip = if kernel {
                if argument == 0 {
                    reaper_entry as *const () as u64
                } else {
                    argument
                }
            } else {
                entry
            };
            (*trap).rdi = task.startup;
            (*trap).cs = if kernel { 8 } else { 35 };
            (*trap).ss = if kernel { 16 } else { 27 };
            (*trap).flags = 0x202;
            (*trap).rsp = if kernel {
                memory::STACK_TOP - 1032
            } else {
                USER_STACK + 4096
            };
            context.write(Context {
                fx: [0; 512],
                trap: trap_va,
                segments: 0,
                fs_base: 0,
            });
            // Architectural clean x87 control word and MXCSR. SSE state starts zeroed.
            (*context).fx[0] = 0x7f;
            (*context).fx[1] = 3;
            (*context).fx[24] = 0x80;
            (*context).fx[25] = 0x1f;
        })
    }
    task.id = IDS.lock().next_id()?;
    if !kernel {
        task.space.observation.pid = task.id;
        task.space.observation.hosted = Some(crate::process_observation::HostedPid::reserve()?);
        task.observation_entry = Some(crate::process_observation::prepare(task.id)?);
    }
    *task.context.get_mut() = context_va;
    Ok(())
}
/// # Safety
/// Consumes an unpublished Task from construct(). No other owner may retain it.
pub unsafe fn publish(p: *mut Task, cpu: usize) {
    let c = arch::by_index(cpu);
    // SAFETY: caller exclusively owns this unpublished task.
    unsafe {
        (*p).counted = true;
    }
    LIVE.fetch_add(1, Ordering::Relaxed);
    // SAFETY: caller transfers unique ownership; queue publication is release-locked.
    unsafe {
        let mut queue = c.queue.lock();
        let entry = (*p).observation_entry.take();
        queue.push(p);
        if let Some(entry) = entry {
            crate::process_observation::publish(entry, &(*p).space);
        }
    }
    if arch::START.load(Ordering::Acquire) {
        let flags = arch::disable();
        if c.index != arch::cpu().index {
            arch::ipi(c);
        }
        arch::restore(flags);
    }
}
/// # Safety
/// No CPU, queue or borrowed accessor may still use this Task/stack. Siblings
/// may retain the process; its VM lock and shootdown protect stack reclamation.
unsafe fn destroy(p: *mut Task) {
    // SAFETY: caller proves task execution quiescence; process remains pinned.
    unsafe {
        assert!(
            matches!((*p).state.load(Ordering::Relaxed),x if x==TaskState::Ready as u8 || x==TaskState::Retired as u8)
        );
        (*p).space
            .remove_thread_stack((*p).stack_base, (*p).user_stack);
        if (*p).member {
            (*p).space.complete(p);
            (*p).member = false;
        }
        assert!(
            (*p).owned.get().read().is_null(),
            "retired thread retains mutex ownership"
        );
        assert_eq!((*p).vm_owned.load(Ordering::Relaxed), 0);
        assert!(!(*p).wait.linked.get().read(), "retired protocol waiter");
        assert!(
            !(*p).internal_wait.linked.get().read(),
            "retired internal-lock waiter"
        );
        core::ptr::drop_in_place(p);
        drop(kernel_va::Page::from_raw(p as u64));
    }
}
/// # Safety
/// Consumes exclusive ownership of an unpublished task.
pub unsafe fn discard(p: *mut Task) {
    // SAFETY: caller proves the same quiescence required by destroy.
    unsafe {
        retire(p, TaskState::Ready);
    }
}
pub fn boot_workloads() -> Result<(), Error> {
    let reaper = construct_inner(None, 0, None, false)?;
    REAPER.store(reaper, Ordering::Release);
    // SAFETY: fully initialized permanent worker; not a counted userspace workload.
    unsafe {
        arch::by_index(0).queue.lock().push(reaper);
    }
    let io_reaper = construct_worker(io_reaper_entry as *const () as u64)?;
    IO_REAPER.store(io_reaper, Ordering::Release);
    // SAFETY: permanent funded I/O worker, excluded from user-workload counts.
    unsafe {
        arch::by_index(0).queue.lock().push(io_reaper);
    }
    crate::process::bootstrap()?;
    crate::crash::bootstrap()?;
    #[cfg(feature = "m27-vtd-tests")]
    if crate::m27_vtd_tests::start_storage_worker()? {
        return Ok(());
    }
    crate::virtio_blk::activate();
    #[cfg(feature = "qualification")]
    let entry = start_disk_fixture;
    #[cfg(all(feature = "disk-fixtures", not(feature = "qualification")))]
    let entry = if crate::block::boot_disk::system_selected() {
        start_disk_system
    } else {
        start_disk_fixture
    };
    #[cfg(not(feature = "disk-fixtures"))]
    let entry = start_disk_system;
    let worker = construct_worker(entry as *const () as u64)?;
    // SAFETY: this continuation alone initializes the system namespace.
    unsafe { publish_worker(worker) };
    Ok(())
}

fn start_boot_devices() -> bool {
    let virtio_keyboard = crate::virtio_input::activate();
    let virtio_display = crate::virtio_gpu::activate();
    if crate::boot::profile() == crate::boot::Profile::FirmwareDesktop
        || (!cfg!(feature = "qualification")
            && crate::boot::profile() == crate::boot::Profile::Default
            && !virtio_display)
    {
        crate::graphics::activate_firmware();
    }
    crate::acpi_events::enter_boot_mode();
    crate::i8042::probe(crate::boot::profile() == crate::boot::Profile::TrackpadDiagnostics);
    let ps2_keyboard = crate::i8042::activate();
    crate::i2c_trackpad::activate();
    crate::aml::start_runtime();
    if virtio_keyboard || ps2_keyboard {
        crate::framebuffer::show_escape_hint();
    }
    virtio_keyboard || ps2_keyboard
}

#[cfg(feature = "disk-fixtures")]
extern "C" fn start_disk_fixture() -> ! {
    crate::startup::kernel(b"Mounting qualification root...", 52);
    crate::filesystem::mount_fixture().expect("qualification root mount failed");
    start_boot_devices();
    launch_fixture().expect("qualification workloads failed to launch");
    finish_worker()
}

#[cfg(feature = "disk-fixtures")]
fn launch_fixture() -> Result<(), Error> {
    let (system, session) = crate::ipc::bootstrap()?;
    #[cfg(feature = "qualification")]
    if !cfg!(any(
        feature = "vm-tests-only",
        feature = "line-tests-only",
        feature = "process-tests-only",
        feature = "ipc-tests-only"
    )) {
        // Retain all three address spaces until publication. Disk I/O between
        // individual launches can give an early probe time to exit and free
        // its page-table root before the next one is constructed.
        let mut probes = [core::ptr::null_mut(); 3];
        let prepared = (|| -> Result<(), Error> {
            for (index, probe) in probes.iter_mut().enumerate() {
                let label = b'A' + index as u8;
                let p = construct(b"/tests/user_progress", label)?;
                *probe = p;
                // SAFETY: private task owns its space until publication.
                unsafe {
                    let (sys, ses) = crate::ipc::startup(&(*p).space, &system, &session, false)?;
                    (*p).startup_record(sys, ses, u64::from(label));
                }
            }
            Ok(())
        })();
        if let Err(error) = prepared {
            for p in probes.into_iter().filter(|p| !p.is_null()) {
                // SAFETY: each non-null entry owns a distinct unpublished task.
                unsafe { discard(p) };
            }
            return Err(error);
        }
        let cpus = arch::CPU_COUNT.load(Ordering::Acquire) as usize;
        crate::qualification::begin_progress_phase();
        for (index, p) in probes.into_iter().enumerate() {
            // SAFETY: successful preparation owns every task and initialized grant.
            unsafe { publish(p, index % cpus) };
        }
    }
    #[cfg(not(feature = "qualification"))]
    {
        let p = construct_init(&system, &session, None, false)?;
        crate::startup::kernel(b"Starting system services...", 57);
        // SAFETY: bootstrap owns the fully initialized unpublished init task.
        unsafe {
            match construct_worker_with_argument(
                mount_then_start_init as *const () as u64,
                p as u64,
            ) {
                Ok(worker) => publish_worker(worker),
                Err(error) => {
                    crate::klog::event(format_args!("storage: boot worker unavailable: {error:?}"));
                    publish(p, 0);
                }
            }
        }
    }
    #[cfg(feature = "qualification")]
    crate::qualification::launch()?;
    Ok(())
}
#[cfg(not(feature = "qualification"))]
fn construct_init(
    system: &crate::shared::Shared<crate::threads::Object>,
    session: &crate::shared::Shared<crate::threads::Object>,
    mode: Option<&[u8]>,
    usb_input: bool,
) -> Result<*mut Task, Error> {
    let p = construct(b"/bin/init", 0)?;
    // SAFETY: bootstrap exclusively owns the initial process before publication.
    unsafe {
        let grants = match crate::ipc::startup(&(*p).space, system, session, true) {
            Ok(g) => g,
            Err(e) => {
                discard(p);
                return Err(e);
            }
        };
        let bootstrap_space = &mut (*p).space;
        bootstrap_space.observation.system_service =
            Some(crate::process_observation::SystemService::Init);
        let root_domain = match crate::authority::Token::new(
            bootstrap_space.life.clone(),
            None,
            crate::authority::ACTIVE,
        ) {
            Ok(domain) => domain,
            Err(_) => {
                discard(p);
                return Err(Error::Exhausted);
            }
        };
        bootstrap_space.input_domain = Some(root_domain);
        let manager = match crate::seat::bootstrap(&(*p).space) {
            Ok(h) => h,
            Err(e) => {
                discard(p);
                return Err(e);
            }
        };
        (*p).startup_record(grants.0, grants.1, 0);
        let grant = crate::threads::describe(&(*p).space, manager).expect("bootstrap manager");
        (*p).space.private_write(
            (*p).startup + 176,
            core::slice::from_raw_parts((&grant as *const crate::process::Grant).cast(), 24),
        );
        (*p).space
            .private_write((*p).startup + 40, &4u64.to_le_bytes());
        let bootstrap_space = &(*p).space;
        let control = bootstrap_space.console.cleanup().bootstrap_control;
        let grant = crate::threads::describe(&(*p).space, control).expect("bootstrap console");
        (*p).space.private_write(
            (*p).startup + 200,
            core::slice::from_raw_parts((&grant as *const crate::process::Grant).cast(), 24),
        );
        (*p).space
            .private_write((*p).startup + 72, &((*p).startup + 240).to_le_bytes());
        (*p).space
            .private_write((*p).startup + 240, &0u64.to_le_bytes());
        let base = (*p).startup;
        (*p).space.private_write(base + 24, &1u64.to_le_bytes());
        (*p).space.private_write(base + 88, &0u64.to_le_bytes());
        (*p).space.private_write(base + 112, b"init\0");
        if let Some(mode) = mode {
            // The inline bootstrap argv ends before the executable name at +112.
            assert!(mode.len() <= 16 && mode.last() == Some(&0));
            (*p).space.private_write(base + 24, &2u64.to_le_bytes());
            (*p).space
                .private_write(base + 88, &(base + 224).to_le_bytes());
            (*p).space.private_write(base + 224, mode);
            (*p).space.private_write(base + 96, &0u64.to_le_bytes());
            if usb_input {
                (*p).space.private_write(base + 24, &3u64.to_le_bytes());
                (*p).space
                    .private_write(base + 96, &(base + 248).to_le_bytes());
                (*p).space.private_write(base + 104, &0u64.to_le_bytes());
                (*p).space.private_write(base + 248, b"--usb-input\0");
            }
        }
        let initial = &*p;
        initial.space.critical.store(true, Ordering::Release);
    }
    Ok(p)
}

#[cfg(not(feature = "qualification"))]
extern "C" fn start_disk_system() -> ! {
    crate::startup::kernel(b"Mounting system volumes...", 52);
    #[cfg(feature = "m42b-profile")]
    crate::performance::checkpoint("mount-enter");
    let recovery = crate::filesystem::mount_system().expect("system root mount failed");
    #[cfg(feature = "m45f-nvme-tests")]
    crate::nvme_tests::run();
    #[cfg(feature = "m42b-profile")]
    crate::performance::checkpoint("mount-exit");
    let usb_input = crate::usb::start_workers();
    let keyboard = start_boot_devices();
    if keyboard && !cfg!(feature = "boot-panic-test") {
        crate::framebuffer::start_boot_input_window();
    }
    let (system, session) = crate::ipc::bootstrap().expect("system IPC bootstrap failed");
    let mode: &[u8] = if recovery {
        b"--recovery\0"
    } else if crate::filesystem::live_installer() {
        b"--live\0"
    } else {
        b"--installed\0"
    };
    #[cfg(feature = "m42b-profile")]
    crate::performance::checkpoint("init-load-enter");
    let p = construct_init(&system, &session, Some(mode), usb_input)
        .expect("system /bin/init unavailable");
    #[cfg(feature = "m42b-profile")]
    crate::performance::checkpoint("init-load-exit");
    #[cfg(feature = "m42b-kernel-bench")]
    crate::performance::bench::run();
    if mode == b"--live\0" {
        crate::framebuffer::wait_for_boot_input();
    }
    crate::startup::kernel(b"Starting system services...", 57);
    crate::klog::public!("BOOT: starting /bin/init from system root");
    // SAFETY: this continuation owns the fully initialized unpublished task.
    unsafe { publish(p, 0) };
    finish_worker()
}

#[cfg(all(feature = "disk-fixtures", not(feature = "qualification")))]
extern "C" fn mount_then_start_init(argument: u64) -> ! {
    #[cfg(feature = "m23-tests")]
    crate::m23_tests::before_mount_worker();
    let mut mounted = None;
    if crate::block::boot_disk::selected() {
        match crate::block::boot_disk::wait() {
            Ok((disk, profile)) => match crate::filesystem::mount_boot_disk(disk, profile) {
                Ok(()) => {
                    let mode = match profile {
                        crate::ext4::Profile::ReadOnly => "read-only",
                        crate::ext4::Profile::Journaled => "journaled",
                        crate::ext4::Profile::System => unreachable!(),
                    };
                    mounted = Some(crate::block::admin::BootMount {
                        disk,
                        partition: None,
                        path: b"/mount/disk",
                    });
                    crate::klog::event(format_args!("ext4: mounted /mount/disk {mode}"));
                }
                Err(error) => {
                    #[cfg(feature = "m23-tests")]
                    crate::log!("M23 mount failure: {:?}\n", error);
                    crate::klog::event(format_args!("ext4: mount failed: {error:?}"));
                }
            },
            Err(error) => crate::klog::event(format_args!("ext4: device unavailable: {error:?}")),
        }
    }
    if let Err(error) = crate::filesystem::register_fixture_block_devices(mounted) {
        crate::klog::public!("disk: inventory registration failed: {error:?}");
    }
    #[cfg(not(feature = "boot-panic-test"))]
    crate::framebuffer::wait_for_boot_input();
    // SAFETY: bootstrap transferred the unpublished, initialized init task to
    // this continuation, the sole publisher on the selected-disk path.
    unsafe { publish(argument as *mut Task, 0) };
    #[cfg(feature = "m23-tests")]
    crate::m23_tests::init_published();
    finish_worker()
}

pub fn start() -> ! {
    // Create a kernel idle continuation on this CPU's permanent boot stack.
    let c = arch::cpu();
    let trap = c.idle_top - 176;
    let context = (trap - core::mem::size_of::<Context>() as u64) & !15;
    // SAFETY: idle stack is permanent, mapped and unused during construction.
    unsafe {
        (trap as *mut Trap).write(core::mem::zeroed());
        let t = &mut *(trap as *mut Trap);
        t.rip = arch::idle_entry as *const () as u64;
        t.cs = 8;
        t.ss = 16;
        t.flags = 2;
        t.rsp = c.idle_top - 1024;
        (context as *mut Context).write(Context {
            fx: [0; 512],
            trap,
            segments: 0,
            fs_base: 0,
        });
        (*(context as *mut Context)).fx[0] = 0x7f;
        (*(context as *mut Context)).fx[1] = 3;
        (*(context as *mut Context)).fx[24] = 0x80;
        (*(context as *mut Context)).fx[25] = 0x1f;
        c.idle_context.get().write(context);
        arch::restore_context(select());
    }
}
fn select() -> u64 {
    crate::memory::temporary::assert_idle();
    loop {
        let c = arch::cpu();
        let p = c.queue.lock().pop();
        if p.is_null() {
            arch::set_kernel_top(c.boot_top);
            arch::rearm_clockevent(false);
            // SAFETY: local CPU initializes idle context before enabling interrupts.
            return unsafe { *c.idle_context.get() };
        }
        // SAFETY: the CPU owns the popped continuation until gate admission
        // transfers it back to a queue or permits dispatch.
        if !unsafe { enter_job(p) } {
            continue;
        }
        c.current.store(p, Ordering::Release);
        c.switches.fetch_add(1, Ordering::Relaxed);
        // SAFETY: pop transfers unique execution ownership to this CPU; root flush
        // occurs before restoring any continuation in the selected address space.
        unsafe {
            c.active_root
                .store((*p).space.cr3().value(), Ordering::SeqCst);
            arch::activate((*p).space.cr3());
            arch::set_kernel_top((*p).stack_top);
            #[cfg(feature = "qualification")]
            if (*p).scheduled.fetch_add(1, Ordering::Relaxed) == 0 && (*p).label == b'R' {
                crate::log!(
                    "PARALLEL_WORKER id={} cpu={} cr3={:#x}\n",
                    (*p).id,
                    c.index,
                    (*p).space.cr3().value()
                );
            }
            let ctx = (*p).context.get().read();
            let trap = &*((*(ctx as *const Context)).trap as *const Trap);
            let process = &*(*p).space;
            if !(*p).kernel && trap.cs & 3 == 3 && process.terminating.load(Ordering::Acquire) {
                c.current.store(core::ptr::null_mut(), Ordering::Release);
                arch::activate(
                    gultall_core::PhysAddr::new(memory::ROOT.load(Ordering::Acquire)).unwrap(),
                );
                c.active_root.store(0, Ordering::SeqCst);
                leave_job(p);
                (*p).transition(TaskState::Running, TaskState::Retired);
                enqueue_retired(p);
                continue;
            }
            arch::rearm_clockevent(true);
            return ctx;
        }
    }
}
#[unsafe(no_mangle)]
extern "C" fn interrupt_dispatch(ctx: u64) -> u64 {
    // SAFETY: entry.S passes a complete saved context on the interrupted stack.
    let t = unsafe { &mut *((*(ctx as *const Context)).trap as *mut Trap) };
    #[cfg(feature = "m44c-attribution")]
    if t.vector == 13
        && t.cs & 3 == 0
        && t.error == 0
        && crate::power_attribution::recover_msr_fault(&mut t.rip)
    {
        return ctx;
    }
    #[cfg(feature = "qualification")]
    if t.vector == 14 && t.cs & 3 == 0 && t.error == 0 {
        let address: u64;
        // SAFETY: trap entry masked interrupts and this reads its fault address.
        unsafe {
            core::arch::asm!("mov {}, cr2", out(reg) address, options(nomem, nostack, preserves_flags));
        }
        if memory::recover_alias_probe(&mut t.rip, address, t.rdi) {
            return ctx;
        }
    }
    let c = arch::cpu();
    memory::service_tlb();
    struct Interrupt<'a>(&'a core::sync::atomic::AtomicBool);
    impl Drop for Interrupt<'_> {
        fn drop(&mut self) {
            self.0.store(false, Ordering::Relaxed);
        }
    }
    assert!(
        !c.in_interrupt.swap(true, Ordering::Relaxed),
        "nested scheduler entry vector={} error={:#x} rip={:#x}",
        t.vector,
        t.error,
        t.rip,
    );
    let _interrupt = Interrupt(&c.in_interrupt);
    let p = c.current.load(Ordering::Acquire);
    if t.vector == 64 {
        let bsp = arch::is_bootstrap_cpu(c);
        let clockevent = arch::idle_deadline_enabled();
        let sample = if bsp && clockevent {
            arch::clockevent_interrupt()
        } else {
            if bsp {
                crate::pm_timer::tick();
            }
            if !clockevent {
                crate::process::tick();
            }
            crate::i8042::tick();
            true
        };
        if sample {
            c.ticks.fetch_add(1, Ordering::Relaxed);
            if !clockevent || !p.is_null() {
                c.observation.tick(!p.is_null());
            }
            // SAFETY: the interrupted continuation remains owned by this CPU.
            if let Some(task) = unsafe { p.as_ref() }
                && !task.kernel
            {
                task.space.observation.tick();
            }
        }
        arch::eoi();
    } else if t.vector == 65
        || (t.vector == 66 && crate::i8042::interrupt())
        || ((67..255).contains(&t.vector)
            && (crate::virtio_input::interrupt(t.vector as usize)
                || crate::graphics::interrupt(t.vector as usize)
                || crate::virtio_blk::interrupt(t.vector as usize)
                || crate::i2c_trackpad::interrupt(t.vector as usize)
                || crate::acpi_events::interrupt(t.vector as usize)
                || crate::i8042::aux_interrupt(t.vector)))
    {
        arch::eoi();
    } else if t.vector >= 32 && t.vector != 255 {
        panic!("unexpected interrupt vector={}", t.vector);
    }
    if p.is_null() && t.rip == arch::idle_woke as *const () as u64 {
        c.sleep_wakes.fetch_add(1, Ordering::Relaxed);
    }
    let saved_flags = t.flags;
    let invalid_return = !user_return(t);
    if invalid_return {
        t.vector = 13;
        t.error = 0;
    }
    let fault = t.vector < 32;
    #[cfg(feature = "qualification")]
    {
        crate::qualification::preemption(t);
        if !p.is_null() && t.vector == 64 {
            // SAFETY: scheduler still owns the interrupted task before publication.
            crate::vm_tests::timer(unsafe { &*p });
            // SAFETY: scheduler owns the interrupted task before publication.
            crate::demand_tests::timer(unsafe { &*p });
            // SAFETY: interrupted task remains exclusively scheduler-owned.
            if unsafe { (*p).vm_active.load(Ordering::Relaxed) } {
                crate::vm_tests::VM_TIMERS.fetch_add(1, Ordering::Relaxed);
            }
        }
        if t.vector == 64
            && p == REAPER.load(Ordering::Relaxed)
            && REAP_ACTIVE.load(Ordering::Relaxed)
        {
            REAP_PREEMPT.fetch_add(1, Ordering::Relaxed);
        }
    }
    if fault && (t.cs & 3 == 0 || p.is_null()) {
        panic!(
            "kernel exception vector={} rip={:#x} error={:#x}",
            t.vector, t.rip, t.error
        );
    }
    if !fault && c.preempt.load(Ordering::Relaxed) != 0 {
        c.pending.store(true, Ordering::Relaxed);
        arch::rearm_clockevent(!p.is_null());
        return ctx;
    }
    c.pending.store(false, Ordering::Relaxed);
    if !p.is_null() {
        // SAFETY: local CPU owns p until its queue publication below. Trap and
        // context are no longer touched after releasing the old execution owner.
        unsafe {
            (*p).context.get().write(ctx);
            if fault {
                #[cfg(feature = "qualification")]
                crate::qualification::fault(t, None);
                crate::log!(
                    "USER_FAULT id={} cpu={} vector={} rip={:#x}\n",
                    (*p).id,
                    c.index,
                    t.vector,
                    t.rip
                );
            }
            let target = (*p).target.swap(NONE, Ordering::Relaxed);
            if fault {
                (*p).fatal_fault(
                    t,
                    saved_flags,
                    0,
                    if invalid_return {
                        crate::crash::Reason::InvalidReturn
                    } else {
                        crate::crash::Reason::Exception
                    },
                    || {},
                );
            }
            let process = &*(*p).space;
            let user = t.cs & 3 == 3;
            let cancelled_user = user && process.terminating.load(Ordering::Acquire);
            c.current.store(core::ptr::null_mut(), Ordering::Release);
            arch::activate(
                gultall_core::PhysAddr::new(memory::ROOT.load(Ordering::Acquire)).unwrap(),
            );
            c.active_root.store(0, Ordering::SeqCst);
            let boundary = (*p).job_boundary.swap(false, Ordering::Relaxed);
            if fault || target == NONE - 1 || user || boundary {
                leave_job(p);
            }
            if fault || target == NONE - 1 || cancelled_user {
                (*p).transition(TaskState::Running, TaskState::Retired);
                enqueue_retired(p);
            } else if thread_park_complete(p) {
                // Wait protocol owns the quiescent continuation.
            } else if (p == REAPER.load(Ordering::Relaxed) && park_complete(p))
                || (p == IO_REAPER.load(Ordering::Relaxed) && io_park_complete(p))
            {
                // Park completion owns publication or leaves the worker blocked.
            } else {
                (*p).transition(TaskState::Running, TaskState::Ready);
                let dest = if target == NONE {
                    c
                } else {
                    arch::by_index(target as usize)
                };
                dest.queue.lock().push(p);
                if dest.index != c.index {
                    arch::ipi(dest);
                }
            }
        }
    } else {
        arch::activate(gultall_core::PhysAddr::new(memory::ROOT.load(Ordering::Acquire)).unwrap());
        c.active_root.store(0, Ordering::SeqCst);
    }
    #[cfg(feature = "qualification")]
    crate::qualification::tick();
    select()
}
#[unsafe(no_mangle)]
extern "C" fn idle_poll() -> u64 {
    let c = arch::cpu();
    c.idle_count.fetch_add(1, Ordering::Relaxed);
    if !c.queue.lock().empty() {
        return 1;
    }
    memory::refill_zeroed_on_idle();
    #[cfg(feature = "m44c-attribution")]
    if c.idle_mwait.load(Ordering::Relaxed) {
        c.idle_mwait_entries.fetch_add(1, Ordering::Relaxed);
        // The CPU object is permanent WB memory. Queued work and TLB
        // requests continue to send IPIs and use interrupt-break wakeups.
        return (&raw const c.ticks) as u64;
    }
    0
}
/// entry.S captures CR2 with IF clear, then calls on the owning task's stack
/// with interrupts enabled. Timer preemption preserves this whole continuation.
#[unsafe(no_mangle)]
extern "C" fn page_fault_dispatch(ctx: u64, address: u64) -> u64 {
    let (p, _fault_cpu) = {
        let _guard = crate::sync::PreemptGuard::new();
        let cpu = arch::cpu();
        (cpu.current.load(Ordering::Acquire), cpu.index)
    };
    assert!(!p.is_null());
    // SAFETY: this is the sole execution continuation; nested scheduler interrupts
    // may suspend/migrate it but cannot read or mutate its Trap or VM metadata.
    unsafe {
        let t = &mut *((*(ctx as *const Context)).trap as *mut Trap);
        let task = &*p;
        assert_eq!(t.vector, 14);
        assert_eq!(t.cs & 3, 3);
        #[cfg(feature = "qualification")]
        task.demand_active.store(true, Ordering::Relaxed);
        use memory::PageError;
        #[cfg(feature = "m42b-profile")]
        let sample = crate::performance::sample_fault(task);
        let saved_flags = t.flags;
        let result = if user_return(t) {
            match gultall_core::vm::protection_access(t.error) {
                Ok(access) => {
                    let retry = &mut *task.protection_retry.get();
                    task.space
                        .retry_protection(address, access, t.rip, *retry)
                        .map(|key| *retry = key)
                        .map_err(PageError::Vm)
                }
                Err(_) => gultall_core::vm::demand_access(t.error)
                    .map_err(PageError::Vm)
                    .and_then(|access| task.space.fault_page(address, access, true)),
            }
        } else {
            Err(PageError::Vm(Error::Invalid))
        };
        #[cfg(feature = "qualification")]
        task.demand_active.store(false, Ordering::Relaxed);
        #[cfg(feature = "m42b-profile")]
        crate::performance::fault(task, sample, t.error, result.is_ok());
        if result.is_ok() {
            crate::ipc::attachments::drain();
            cancellation_point(task);
            job_return_boundary(task);
            return ctx;
        }
        // Cancellation can interrupt a page-in and surface an ordinary error.
        // The VM operation has unwound, so this is a safe retirement point.
        cancellation_point(task);
        task.fatal_fault(
            t,
            saved_flags,
            address,
            if result == Err(PageError::Vm(Error::Exhausted)) {
                crate::crash::Reason::DemandExhaustion
            } else {
                crate::crash::Reason::Exception
            },
            // A concurrent exit may win after the cancellation check above.
            // Publish fault diagnostics only if this fault wins the cause.
            || {
                #[cfg(feature = "qualification")]
                {
                    crate::demand_tests::failed(t, result == Err(PageError::Vm(Error::Exhausted)));
                    crate::qualification::fault(t, Some((address, _fault_cpu)));
                }
                crate::log!(
                    "USER_FAULT id={} vector=14 address={:#x} rip={:#x} reason={}\n",
                    task.id,
                    address,
                    t.rip,
                    match result {
                        Err(PageError::Vm(Error::Exhausted)) => "demand-exhausted",
                        Err(PageError::Backing) => "executable-io",
                        Err(PageError::FileIo) => "file-mapping-io",
                        Err(PageError::FileEof) => "file-mapping-eof",
                        _ => "invalid-access",
                    }
                );
            },
        );
        task.target.store(NONE - 1, Ordering::Relaxed);
        arch::disable();
        core::arch::asm!("int 0x41", options(noreturn));
    }
}
#[unsafe(no_mangle)]
extern "C" fn syscall_dispatch(ctx: u64) -> u64 {
    let p = {
        let _guard = crate::sync::PreemptGuard::new();
        arch::cpu().current.load(Ordering::Acquire)
    };
    assert!(!p.is_null());
    // SAFETY: current thread owns its saved syscall context and process for the
    // whole call, even if preempted/migrated. Its VM state has one execution owner.
    unsafe {
        let t = &mut *((*(ctx as *const Context)).trap as *mut Trap);
        let task = &*p;
        match t.rax {
            #[cfg(feature = "m46c-image-tests")]
            0x16d => {
                t.rax = crate::memory::image_reclaim_probe(task, t.rdi, t.rsi, t.rdx);
            }
            #[cfg(feature = "m42b-profile")]
            0x16c => {
                t.rax = crate::performance::user_trace(task, t.rdi, t.rsi)
                    .unwrap_or_else(|error| error as u64);
            }
            #[cfg(feature = "m33-tests")]
            0x16a => {
                t.rax = crate::m33_tests::control(task, t.rdi, t.rsi).unwrap_or_else(|e| e as u64);
            }
            #[cfg(feature = "m23-tests")]
            0x163 => {
                t.rax = crate::m23_tests::control(task, t.rdi, t.rsi).unwrap_or_else(|e| e as u64);
            }
            #[cfg(feature = "block-tests")]
            0x162 => {
                t.rax = crate::klog::fixture::control(task, t.rdi, t.rsi, t.rdx);
            }
            #[cfg(feature = "console-tests")]
            0x15e => {
                t.rax = crate::console_tests::syscall(task, t.rdi, t.rsi, t.rdx)
                    .unwrap_or_else(|e| e as u64);
            }
            #[cfg(feature = "graphics-tests")]
            0x160 => {
                t.rax = crate::graphics_tests::syscall(task, t.rdi, t.rsi, t.rdx)
                    .unwrap_or_else(|e| e as u64);
            }
            0 => {
                t.rax = crate::streams::transfer(task, 1, t.rdi, t.rsi.min(256))
                    .unwrap_or_else(|e| e as u64);
                if (t.rax as i64) >= 0 {
                    task.progress.fetch_add(1, Ordering::Relaxed);
                }
                #[cfg(feature = "qualification")]
                crate::qualification::syscall(task, t);
            }
            2..=5 => {
                #[cfg(feature = "qualification")]
                task.vm_active.store(true, Ordering::Relaxed);
                t.rax = match task.space.vm_call(t.rax, t.rdi, t.rsi, t.rdx) {
                    Ok(value) => value,
                    Err(Error::Exhausted) => (-12i64) as u64,
                    Err(_) => (-22i64) as u64,
                };
                #[cfg(feature = "qualification")]
                task.vm_active.store(false, Ordering::Relaxed);
            }
            1 => {
                task.space.terminal([1, t.rdi & 0xffff_ffff, 0]);
                task.space.terminate();
                task.target.store(NONE - 1, Ordering::Relaxed);
                arch::disable();
                core::arch::asm!("int 0x41", options(noreturn));
            }
            7 => {
                task.exit_status
                    .store(t.rdi & 0xffff_ffff, Ordering::Relaxed);
                task.target.store(NONE - 1, Ordering::Relaxed);
                arch::disable();
                core::arch::asm!("int 0x41", options(noreturn));
            }
            51 => {
                t.rax = crate::streams::create(task, t.rdi).unwrap_or_else(|e| e as u64);
            }
            52 => {
                t.rax =
                    crate::streams::syscall(task, t.rdi, t.rsi, t.rdx).unwrap_or_else(|e| e as u64);
            }
            38 => {
                t.rax = crate::process::spawn(task, t.rdi).unwrap_or_else(|e| e as u64);
            }
            39 => {
                t.rax = crate::process::wait(task, t.rdi).unwrap_or_else(|e| e as u64);
            }
            47 => {
                t.rax = crate::power::transition(task, t.rdi).unwrap_or_else(|e| e as u64);
            }
            43 => {
                t.rax = crate::wall_clock::now().unwrap_or_else(|e| e as u64);
            }
            44 => {
                t.rax = crate::console_session::legacy_control(task, t.rdi)
                    .unwrap_or_else(|e| e as u64);
            }
            45 => {
                t.rax = crate::console_session::control(task, t.rdi).unwrap_or_else(|e| e as u64);
            }
            42 => {
                t.rax = crate::seat::control(task, t.rdi).unwrap_or_else(|e| e as u64);
            }
            41 => {
                t.rax =
                    crate::startup::report(task, t.rdi, t.rsi, t.rdx).unwrap_or_else(|e| e as u64);
            }
            40 => {
                t.rax = crate::process::now();
            }
            37 => {
                t.rax =
                    crate::device::ioctl(task, t.rdi, t.rsi, t.rdx).unwrap_or_else(|e| e as u64);
            }
            27..=36 | 46 | 48 | 50 | 55 | 62 | 66 | 68 => {
                #[cfg(feature = "init-tests")]
                let failure = crate::init_tests::filesystem_error(task, t.rax);
                #[cfg(not(feature = "init-tests"))]
                let failure: Option<i64> = None;
                t.rax = if let Some(error) = failure {
                    error as u64
                } else {
                    crate::filesystem::syscall(task, t.rax, t.rdi).unwrap_or_else(|e| e as u64)
                };
            }
            63 => {
                // Only this thread owns its outer syscall frame. A nested trap
                // saves its own FS base, then returns to this continuation.
                t.rax = if t.rdi == 0 || gultall_core::user_range(t.rdi, 1).is_ok() {
                    (*(ctx as *mut Context)).fs_base = t.rdi;
                    0
                } else {
                    (-22i64) as u64
                };
            }
            64 => {
                t.rax = crate::process::sleep_for(task, t.rdi).unwrap_or_else(|e| e as u64);
            }
            65 => {
                t.rax = crate::futex::syscall(task, t.rdi).unwrap_or_else(|e| e as u64);
            }
            67 => {
                t.rax =
                    crate::streams::hosted(task, t.rdi, t.rsi, t.rdx).unwrap_or_else(|e| e as u64);
            }
            60 => {
                t.rax = memory::file::mmap(task, t.rdi, t.rsi, t.rdx, t.r10, t.r8, t.r9)
                    .unwrap_or_else(|error| error as u64);
            }
            61 => {
                t.rax = task
                    .space
                    .munmap(t.rdi, t.rsi)
                    .unwrap_or_else(|error| error as u64);
            }
            69 => {
                t.rax = task
                    .space
                    .mprotect(t.rdi, t.rsi, t.rdx, t.r10)
                    .unwrap_or_else(|error| error as u64);
            }
            70 => {
                t.rax = crate::executable::dynamic::image_map(
                    task, t.rdi, t.rsi, t.rdx, t.r10, t.r8, t.r9,
                )
                .unwrap_or_else(|error| error as u64);
            }
            71 => {
                t.rax = task.space.observation.pid;
            }
            75 => {
                t.rax =
                    crate::executable::formats::update(task, t.rdi).unwrap_or_else(|e| e as u64);
            }
            76 => {
                t.rax = crate::executable::formats::read(task, t.rdi, t.rsi, t.rdx)
                    .unwrap_or_else(|e| e as u64);
            }
            74 => {
                t.rax = task
                    .space
                    .msync(t.rdi, t.rsi, t.rdx)
                    .unwrap_or_else(|error| error as u64);
            }
            73 => {
                t.rax = crate::process::hosted_pid(task, t.rdi).unwrap_or_else(|e| e as u64);
            }
            72 => {
                t.rax = crate::filesystem::check_access(task, t.rdi, t.rsi, t.rdx)
                    .unwrap_or_else(|error| error as u64);
            }
            #[cfg(not(feature = "qualification"))]
            59 => {
                t.rax = crate::block::admin::review_control(task, t.rdi, t.rsi, t.rdx)
                    .unwrap_or_else(|error| error as u64);
            }
            58 => {
                t.rax =
                    crate::crash::control(task, t.rdi, t.rsi, t.rdx).unwrap_or_else(|e| e as u64);
            }
            57 => {
                t.rax = crate::process_observation::terminate(task, t.rdi, t.rsi, t.rdx)
                    .unwrap_or_else(|e| e as u64);
            }
            56 => {
                t.rax =
                    crate::surface::control(task, t.rdi, t.rsi, t.rdx).unwrap_or_else(|e| e as u64);
            }
            53 => {
                t.rax = crate::login::control(task, t.rdi).unwrap_or_else(|e| e as u64);
            }
            54 => {
                t.rax =
                    crate::power::local_control(task, t.rdi, t.rsi).unwrap_or_else(|e| e as u64);
            }
            17..=26 => {
                t.rax = crate::ipc::syscall(task, t.rax, t.rdi).unwrap_or_else(|e| e as u64);
            }
            6 | 8..=16 => {
                t.rax = crate::threads::syscall(task, t.rax, t.rdi).unwrap_or_else(|e| e as u64);
            }
            #[cfg(feature = "init-tests")]
            0x151 => crate::init_tests::syscall(task, t),
            #[cfg(feature = "m39e-mapping-tests")]
            0x16b => t.rax = crate::mapping_tests::control(task, t.rdi, t.rsi, t.rdx) as u64,
            #[cfg(feature = "qualification")]
            0x100..=0x1ff => {
                crate::qualification::test_syscall(task, t);
            }
            _ => t.rax = (-38i64) as u64,
        }
        // Syscall-local object pins and guards have unwound. Reclaim retired
        // attachment queues before cancellation can discard this continuation.
        crate::ipc::attachments::drain();
        cancellation_point(task);
        let saved_flags = t.flags;
        if !user_return(t) {
            t.vector = 13;
            t.error = 0;
            task.fatal_fault(
                t,
                saved_flags,
                0,
                crate::crash::Reason::InvalidReturn,
                || {},
            );
            #[cfg(feature = "qualification")]
            crate::qualification::fault(t, None);
            crate::log!(
                "USER_RETURN_FAULT id={} rip={:#x} rsp={:#x}\n",
                task.id,
                t.rip,
                t.rsp
            );
            task.target.store(NONE - 1, Ordering::Relaxed);
            arch::disable();
            core::arch::asm!("int 0x41", options(noreturn));
        }
        job_return_boundary(task);
    }
    ctx
}

// Reap links are disjoint from run-queue ownership. No reap/run-queue locks nest.
#[derive(Clone, Copy, PartialEq, Eq)]
enum WaitState {
    Running,
    Parking,
    Blocked,
    Ready,
}
struct ReapQueue {
    head: *mut Task,
    tail: *mut Task,
    processes: *mut crate::threads::Process,
    process_tail: *mut crate::threads::Process,
    wait: WaitState,
    wake_pending: bool,
}
// SAFETY: raw links and wait state are accessed only under REAP's IRQ-safe lock.
unsafe impl Send for ReapQueue {}
static REAP: Lock<ReapQueue> = Lock::new(ReapQueue {
    head: core::ptr::null_mut(),
    tail: core::ptr::null_mut(),
    processes: core::ptr::null_mut(),
    process_tail: core::ptr::null_mut(),
    wait: WaitState::Running,
    wake_pending: false,
});
static REAPER: AtomicPtr<Task> = AtomicPtr::new(core::ptr::null_mut());
pub static REAP_PENDING: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "qualification")]
pub static REAP_PREEMPT: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "qualification")]
pub static REAP_ACTIVE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Exclusive claim, created under REAP only after the worker has left its stack.
/// Publication is infallible and happens with IF clear, outside the reap lock.
#[must_use = "a claimed quiescent reaper must be published before interrupts are restored"]
struct Wake(*mut Task);
impl Wake {
    fn publish(self) {
        #[cfg(feature = "qualification")]
        {
            crate::vm_tests::claim_window();
            crate::vm_tests::WAKE_PUBLICATIONS.fetch_add(1, Ordering::Release);
        }
        let dest = arch::by_index(0);
        // SAFETY: token owns the sole quiescent Ready continuation. No use after push.
        unsafe {
            dest.queue.lock().push(self.0);
        }
        if arch::START.load(Ordering::Acquire) && arch::cpu().index != dest.index {
            arch::ipi(dest);
        }
    }
}
/// # Safety
/// Consumes the exclusive unpublished/quiescent Task owner; no references survive.
unsafe fn retire(p: *mut Task, from: TaskState) {
    // SAFETY: caller transfers sole ownership; retired is terminal.
    unsafe {
        (*p).transition(from, TaskState::Retired);
        enqueue_retired(p);
    }
}
/// # Safety
/// Consumes a Retired task after root and stack quiescence. Never touches p after publication.
unsafe fn enqueue_retired(p: *mut Task) {
    let flags = arch::disable();
    // SAFETY: sole retiring owner, once per task; membership remains pinned
    // until the VM reaper finishes stack and ownership cleanup.
    unsafe {
        if (*p).member {
            (*p).space
                .exit_admission((*p).exit_status.load(Ordering::Relaxed));
        }
    }
    REAP_PENDING.fetch_add(1, Ordering::Relaxed);
    let wake = {
        let mut q = REAP.lock();
        // SAFETY: p is uniquely owned, tail belongs exclusively to this locked queue.
        unsafe {
            assert_eq!((*p).state.load(Ordering::Relaxed), TaskState::Retired as u8);
            (*p).next.get().write(core::ptr::null_mut());
            if q.tail.is_null() {
                q.head = p;
            } else {
                (*q.tail).next.get().write(p);
            }
            q.tail = p;
        }
        match q.wait {
            WaitState::Parking => {
                q.wake_pending = true;
                None
            }
            WaitState::Blocked => {
                let worker = REAPER.load(Ordering::Acquire);
                q.wait = WaitState::Ready;
                // SAFETY: Blocked proves scheduler completed stack/root quiescence.
                unsafe {
                    (*worker).transition(TaskState::Blocked, TaskState::Ready);
                }
                Some(Wake(worker))
            }
            _ => None,
        }
    };
    if let Some(wake) = wake {
        wake.publish();
    }
    arch::restore(flags);
}
/// Give a trusted, private diagnostic process explicit input-domain authority.
/// Returns the scoped manager handle for use in a custom startup record.
/// # Safety
/// Caller exclusively owns an initialized, unpublished task with startup storage.
#[cfg(feature = "qualification")]
pub unsafe fn diagnostic_input(p: *mut Task, argument: u64) -> u64 {
    // SAFETY: caller retains sole unpublished task/process ownership.
    unsafe {
        let process = &mut (*p).space;
        process.input_domain = Some(
            crate::authority::Token::new(process.life.clone(), None, crate::authority::ACTIVE)
                .expect("diagnostic input domain"),
        );
        let manager = crate::seat::bootstrap(process).expect("diagnostic input manager");
        (*p).startup_record(manager, 0, argument);
        manager
    }
}
/// Exact-resource fixtures must include finalization queued by their own last
/// process pin, after execution and task retirement have already quiesced.
#[cfg(any(feature = "qualification", feature = "graphics-tests"))]
pub fn drain_retirement() {
    let deadline = crate::process::now() + 5_000_000_000;
    while REAP_PENDING.load(Ordering::Acquire) != 0 {
        assert!(
            crate::process::now() < deadline,
            "process finalization timeout"
        );
        core::hint::spin_loop();
    }
}
/// Commit termination-side I/O work without waiting for a victim kernel
/// continuation or VM fault. The embedded queue link and retained count are the
/// funded continuation; no interrupt-context object walk is performed.
pub(crate) fn recover_process(process: &crate::threads::Process) {
    if process.recovery_requested.swap(true, Ordering::AcqRel) {
        return;
    }
    // SAFETY: every Process belongs to its Task's pinned Shared allocation.
    let pin = unsafe { crate::shared::Shared::retain(process) };
    let pointer = pin.as_ptr();
    core::mem::forget(pin);
    // SAFETY: transfers one retained count into the intrusive reaper queue.
    unsafe {
        enqueue_io_recovery(pointer);
    }
}
/// # Safety
/// Transfers exclusive zero-reference process retirement storage with an unused
/// embedded link. Only the VM reaper destroys this allocation.
pub(crate) unsafe fn enqueue_process(process: *mut crate::threads::Process) {
    let flags = arch::disable();
    REAP_PENDING.fetch_add(1, Ordering::Relaxed);
    let wake = {
        let mut q = REAP.lock();
        // SAFETY: caller transfers the unused link; tail belongs to this queue.
        unsafe {
            (*process).recovery_next.get().write(core::ptr::null_mut());
            if q.process_tail.is_null() {
                q.processes = process;
            } else {
                (*q.process_tail).recovery_next.get().write(process);
            }
            q.process_tail = process;
        }
        match q.wait {
            WaitState::Parking => {
                q.wake_pending = true;
                None
            }
            WaitState::Blocked => {
                let worker = REAPER.load(Ordering::Acquire);
                q.wait = WaitState::Ready;
                // SAFETY: Blocked means the worker has left its stack and root.
                unsafe {
                    (*worker).transition(TaskState::Blocked, TaskState::Ready);
                }
                Some(Wake(worker))
            }
            _ => None,
        }
    };
    if let Some(wake) = wake {
        wake.publish();
    }
    arch::restore(flags);
}
/// Called by the scheduler only after it stops accessing the worker stack/root.
fn park_complete(p: *mut Task) -> bool {
    let wake = {
        let mut q = REAP.lock();
        if q.wait != WaitState::Parking {
            return false;
        }
        if q.head.is_null() && q.processes.is_null() && !q.wake_pending {
            q.wait = WaitState::Blocked;
            // SAFETY: scheduler owns the quiescent Running worker.
            unsafe {
                (*p).transition(TaskState::Running, TaskState::Blocked);
            }
            None
        } else {
            q.wait = WaitState::Ready;
            q.wake_pending = false;
            // SAFETY: only parking completion can claim this quiescent continuation.
            unsafe {
                (*p).transition(TaskState::Running, TaskState::Ready);
            }
            Some(Wake(p))
        }
    };
    if let Some(wake) = wake {
        wake.publish();
    }
    true
}
extern "C" fn reaper_entry() -> ! {
    loop {
        let flags = arch::disable();
        let (p, process) = {
            let mut q = REAP.lock();
            q.wait = WaitState::Running;
            let process = q.processes;
            if !process.is_null() {
                // SAFETY: queue ownership pins either a live or retired process.
                unsafe {
                    q.processes = (*process).recovery_next.get().read();
                }
                if q.processes.is_null() {
                    q.process_tail = core::ptr::null_mut();
                }
            }
            let p = if process.is_null() {
                q.head
            } else {
                core::ptr::null_mut()
            };
            if p.is_null() && process.is_null() {
                q.wait = WaitState::Parking;
                q.wake_pending = false;
            } else if !p.is_null() {
                // SAFETY: REAP owns this retired node; pop transfers destruction ownership.
                unsafe {
                    q.head = (*p).next.get().read();
                }
                if q.head.is_null() {
                    q.tail = core::ptr::null_mut();
                }
            }
            (p, process)
        };
        if !process.is_null() {
            arch::restore(flags);
            #[cfg(feature = "qualification")]
            {
                REAP_ACTIVE.store(true, Ordering::Relaxed);
                crate::vm_tests::churn_reap(process);
            }
            // SAFETY: queue transfers live-count ownership or exclusive retired
            // storage. No process pointer is touched after either release.
            unsafe {
                assert!((*process).finalizing.load(Ordering::Acquire));
                let completion = (*process).take_completion();
                let login = (*process)
                    .login_links
                    .admitted()
                    .then(|| (*process).login.clone().unwrap());
                // Release this waiter's pin only after the member's resources
                // and completion have retired, including its nested branches.
                let delegation_owner = (*process).delegation_owner.take();
                #[cfg(feature = "m39d-paging-tests")]
                let probe_root = (*process).paging_probe_root();
                crate::shared::Shared::destroy_retired(process);
                if let Some(login) = login {
                    login.finish();
                }
                if let Some((done, terminal)) = completion {
                    done.finish(terminal);
                }
                drop(delegation_owner);
                #[cfg(feature = "m39d-paging-tests")]
                if let Some(root) = probe_root {
                    crate::paging_tests::completed(root);
                }
            }
            #[cfg(feature = "qualification")]
            {
                REAP_ACTIVE.store(false, Ordering::Relaxed);
                crate::vm_tests::churn_end();
            }
            REAP_PENDING.fetch_sub(1, Ordering::Release);
            continue;
        }
        if p.is_null() {
            #[cfg(feature = "qualification")]
            crate::vm_tests::park_window();
            // SAFETY: IF stays clear from Parking through saving this continuation.
            // Scheduler finalizes the park after switching off this stack/root.
            unsafe {
                core::arch::asm!("int 0x41");
            }
            arch::restore(flags);
            continue;
        }
        arch::restore(flags);
        // SAFETY: pop acquired the sole retired owner, with no active victim root.
        let counted = unsafe { (*p).counted };
        #[cfg(feature = "qualification")]
        REAP_ACTIVE.store(true, Ordering::Relaxed);
        #[cfg(feature = "qualification")]
        crate::process_tests::environment_reaper_checkpoint();
        // SAFETY: exclusive retired ownership; destruction runs preemptibly here.
        unsafe { destroy(p) };
        crate::ipc::attachments::drain();
        #[cfg(feature = "qualification")]
        REAP_ACTIVE.store(false, Ordering::Relaxed);
        if counted {
            LIVE.fetch_sub(1, Ordering::Release);
        }
        REAP_PENDING.fetch_sub(1, Ordering::Release);
    }
}

/// Current continuation is pinned by execution ownership, even across migration.
pub fn current() -> *mut Task {
    if !arch::START.load(Ordering::Acquire) {
        return core::ptr::null_mut();
    }
    let _guard = crate::sync::PreemptGuard::new();
    arch::cpu().current.load(Ordering::Acquire)
}

/// Admit consistency-critical native storage work under an already held
/// checkpoint. Callers own prepared kernel buffers and hold no spinlock or
/// process VM guard. Cancellation stays recorded and device waits keep their
/// own completion and timeout rules.
pub(crate) fn admit_storage_commit() -> Option<StorageCommit> {
    let owner = current();
    // SAFETY: the current execution pins the task across parking and migration.
    let task = unsafe { owner.as_ref() }.expect("storage commit requires a running task");
    let _park = task.park.lock();
    if task.cancellation_requested() {
        return None;
    }
    assert!(!task.storage_commit.swap(true, Ordering::Relaxed));
    Some(StorageCommit(owner))
}

/// This scope belongs to its admitting continuation. The pointer also makes
/// the scope non-Send, and Drop verifies that ownership.
pub(crate) struct StorageCommit(*mut Task);

impl Drop for StorageCommit {
    fn drop(&mut self) {
        assert_eq!(current(), self.0);
        // SAFETY: this is the admitted task's still-running continuation.
        assert!(unsafe { (*self.0).storage_commit.swap(false, Ordering::Relaxed) });
    }
}
/// Qualification observes the intrinsic handshake while its continuation is pinned.
#[cfg(any(feature = "qualification", feature = "console-tests"))]
pub fn test_park_state(t: &Task) -> u8 {
    *t.park.lock()
}
/// Serialize cancellation/admission with an ownership or semaphore grant. The
/// caller pins p and holds the object condition (and ownership lock for mutexes).
/// The closure must neither park nor acquire another park lock.
pub fn grant(p: *mut Task, commit: impl FnOnce()) -> bool {
    // SAFETY: caller pins the candidate through the condition queue/execution.
    let t = unsafe { &*p };
    let _park = t.park.lock();
    if t.cancelled.load(Ordering::Relaxed) || t.ownership_closed.load(Ordering::Relaxed) {
        return false;
    }
    commit();
    true
}
pub fn cancel(p: *mut Task) {
    // SAFETY: caller holds membership, pinning p until the request is recorded.
    let t = unsafe { &*p };
    let _park = t.park.lock();
    t.cancelled.store(true, Ordering::Relaxed);
}
pub fn close_ownership(p: *mut Task) {
    // SAFETY: retirement owns p. This terminal flag is never reset by parking.
    let t = unsafe { &*p };
    let _park = t.park.lock();
    t.ownership_closed.store(true, Ordering::Relaxed);
}
/// Must be called with IF clear, while holding the condition's short lock.
pub fn prepare_park(p: *mut Task) {
    prepare_wait(p, true);
}

/// A required I/O or controller-lock completion can park after cancellation.
/// The registered device, deadline, or current lock owner still owns waking.
pub(crate) fn prepare_io_park(p: *mut Task) {
    prepare_wait(p, false);
}

fn prepare_wait(p: *mut Task, cancellable: bool) {
    // SAFETY: only the running continuation initiates its own parking handshake.
    unsafe {
        let mut state = (*p).park.lock();
        assert_eq!(*state, 0);
        // Termination stores its request before acquiring this same park lock.
        // If its wake saw Running, this acquire observes the request; if it
        // arrives later, it sees Parking. Neither side can lose cancellation.
        let task = &*p;
        *state = if cancellable
            && (task.space.terminating.load(Ordering::Acquire)
                || task.cancelled.load(Ordering::Relaxed)
                || task.ownership_closed.load(Ordering::Relaxed))
        {
            3
        } else {
            1
        };
    }
}
/// IF must remain clear between registration and this trap. The scheduler pivots
/// to its permanent stack/root before marking the continuation Blocked/Ready.
pub fn park(flags: u64) {
    crate::memory::temporary::assert_idle();
    #[cfg(feature = "qualification")]
    crate::threads::tests::park_window(current());
    #[cfg(feature = "qualification")]
    crate::threads::shared_tests::parking(current());
    // SAFETY: caller registered this current continuation with IF clear.
    unsafe {
        core::arch::asm!("int 0x41");
    }
    let p = current();
    // Keep IF clear until Woken is consumed. A timer in this window must not
    // mistake a resumed Woken continuation for another unfinished park.
    // SAFETY: resumed execution owns p; the park lock serializes racing wakes.
    unsafe {
        let mut state = (*p).park.lock();
        assert_eq!(*state, 3);
        *state = 0;
    }
    arch::restore(flags);
}

/// Park a continuation that holds no shared kernel resources that require its
/// execution to make progress. Its condition may wake while the job is stopped.
pub(crate) fn park_job_boundary(flags: u64) {
    // SAFETY: IF is clear, and only this continuation owns the task.
    let task = unsafe { &*current() };
    if task.space.job.is_some() && task.vm_owned.load(Ordering::Relaxed) == 0 {
        task.job_boundary.store(true, Ordering::Relaxed);
    }
    park(flags);
}

/// # Safety
/// The scheduler owns p exclusively and has removed it from its CPU queue.
unsafe fn enter_job(p: *mut Task) -> bool {
    // SAFETY: execution ownership pins the task and owns its token field.
    unsafe {
        let t = &*p;
        let Some(job) = &t.space.job else { return true };
        let token = &mut *t.job_execution.get();
        if *token {
            return true;
        }
        let cpu = arch::cpu().index;
        if let Some(index) = (*t.job_cpu.get()).take()
            && index != cpu
        {
            let destination = arch::by_index(index);
            t.transition(TaskState::Running, TaskState::Ready);
            destination.queue.lock().push(p);
            arch::ipi(destination);
            return false;
        }
        job.enter(t, |queue| {
            *t.job_cpu.get() = Some(cpu);
            t.transition(TaskState::Running, TaskState::Ready);
            queue.push(p);
        }) && {
            *token = true;
            true
        }
    }
}

/// # Safety
/// The scheduler has exclusive ownership after switching off p's stack/root.
unsafe fn leave_job(p: *mut Task) {
    // SAFETY: the scheduler owns both the task and its execution-token field.
    unsafe {
        let t = &*p;
        if *t.job_execution.get() {
            *t.job_execution.get() = false;
            t.space.job.as_ref().unwrap().leave();
        }
    }
}

fn job_return_boundary(task: &Task) {
    if task.space.job.as_ref().is_some_and(|job| job.stopping()) {
        let flags = arch::disable();
        task.job_boundary.store(true, Ordering::Relaxed);
        // SAFETY: the return path has dropped syscall-local guards and pins.
        unsafe { core::arch::asm!("int 0x41", options(nostack)) };
        arch::restore(flags);
        cancellation_point(task);
    }
}
/// Claims quiescent continuations under condition locks and publishes them only
/// after those locks are dropped. The batch itself owns each publication token.
#[must_use]
pub struct WakeBatch {
    head: *mut Task,
}
impl WakeBatch {
    pub fn new() -> Self {
        Self {
            head: core::ptr::null_mut(),
        }
    }
    pub fn wake(&mut self, p: *mut Task) {
        // SAFETY: caller's condition queue or membership pins p during the claim.
        unsafe {
            let mut state = (*p).park.lock();
            match *state {
                1 => {
                    #[cfg(feature = "qualification")]
                    crate::threads::tests::wake(true);
                    *state = 3;
                }
                2 => {
                    #[cfg(feature = "qualification")]
                    crate::threads::tests::wake(false);
                    *state = 3;
                    (*p).transition(TaskState::Blocked, TaskState::Ready);
                    (*p).wake_next.get().write(self.head);
                    self.head = p;
                }
                _ => {}
            }
        }
    }
    pub fn publish(mut self) {
        // Callers keep IF clear from claiming to publication. No cancellation,
        // blocking or fallible step intervenes, and no condition lock is held.
        #[cfg(any(feature = "qualification", feature = "init-tests"))]
        {
            assert_eq!(
                arch::disable() & 512,
                0,
                "wake publication requires IF clear"
            );
            assert_eq!(
                arch::cpu()
                    .process_notification_locks
                    .load(Ordering::Relaxed),
                0,
                "wake publication under process notification condition"
            );
        }
        while !self.head.is_null() {
            let p = self.head;
            // SAFETY: this batch exclusively owns the quiescent publication token.
            unsafe {
                self.head = (*p).wake_next.get().read();
                let dest =
                    arch::by_index(((*p).id % arch::CPU_COUNT.load(Ordering::Acquire)) as usize);
                #[cfg(feature = "qualification")]
                crate::ipc::tests::publication(&*p);
                #[cfg(feature = "qualification")]
                crate::threads::shared_tests::publication(&*p);
                #[cfg(feature = "qualification")]
                crate::seat::tests::publication(&*p);
                dest.queue.lock().push(p);
                arch::ipi(dest);
            }
        }
    }
}
fn thread_park_complete(p: *mut Task) -> bool {
    // SAFETY: scheduler owns this continuation after stack/root quiescence.
    unsafe {
        let mut state = (*p).park.lock();
        match *state {
            0 => false,
            1 => {
                *state = 2;
                (*p).transition(TaskState::Running, TaskState::Blocked);
                true
            }
            3 => {
                #[cfg(feature = "qualification")]
                crate::ipc::tests::publication(&*p);
                #[cfg(feature = "qualification")]
                crate::threads::shared_tests::publication(&*p);
                #[cfg(feature = "qualification")]
                crate::seat::tests::publication(&*p);
                (*p).transition(TaskState::Running, TaskState::Ready);
                drop(state);
                arch::cpu().queue.lock().push(p);
                true
            }
            _ => panic!("invalid parking state"),
        }
    }
}
fn cancellation_point(task: &Task) {
    if task.space.terminating.load(Ordering::Acquire) {
        task.target.store(NONE - 1, Ordering::Relaxed);
        arch::disable();
        // SAFETY: no internal resources remain at this explicit retirement point.
        unsafe {
            core::arch::asm!("int 0x41", options(noreturn));
        }
    }
}
pub fn construct_thread(
    parent: &Task,
    entry: u64,
    argument: u64,
    length: u64,
) -> Result<*mut Task, Error> {
    let node = kernel_va::Page::alloc()?;
    let id = IDS.lock().next_id()?;
    let completion = crate::threads::completion(id)?;
    let (base, user_stack, last) = parent.space.thread_stack(entry, length)?;
    let top = base + memory::STACK_SPAN;
    let trap_va = top - 176;
    let context_va = (trap_va - core::mem::size_of::<Context>() as u64) & !15;
    let p = node.ptr::<Task>();
    // SAFETY: the new stack is pinned and still private to construction.
    unsafe {
        memory::access_frame(last, true, |page| {
            let trap = page.add((trap_va & 4095) as usize).cast::<Trap>();
            let context = page.add((context_va & 4095) as usize).cast::<Context>();
            trap.write(core::mem::zeroed());
            (*trap).rip = entry;
            (*trap).rdi = argument;
            (*trap).cs = 35;
            (*trap).ss = 27;
            (*trap).flags = 0x202;
            (*trap).rsp = user_stack + 4096 + length;
            context.write(Context {
                fx: [0; 512],
                trap: trap_va,
                segments: 0,
                fs_base: 0,
            });
            (*context).fx[0] = 0x7f;
            (*context).fx[1] = 3;
            (*context).fx[24] = 0x80;
            (*context).fx[25] = 0x1f;
        })
    }
    // SAFETY: p belongs to the unpublished task owner.
    unsafe {
        p.write(Task {
            space: parent.space.clone(),
            id,
            observation_entry: None,
            context: UnsafeCell::new(context_va),
            next: UnsafeCell::new(core::ptr::null_mut()),
            target: AtomicU64::new(NONE),
            progress: AtomicU64::new(0),
            #[cfg(feature = "m44c-io-trace")]
            idle_io_context: AtomicU8::new(0),
            member_next: UnsafeCell::new(core::ptr::null_mut()),
            wait: WaitLinks::new(),
            internal_wait: WaitLinks::new(),
            process_wait: crate::process::InlineWait::new(),
            #[cfg(not(feature = "qualification"))]
            storage_poll: crate::process::StoragePoll::new(),
            futex_address: AtomicU64::new(0),
            wake_next: UnsafeCell::new(core::ptr::null_mut()),
            ownership: Lock::new(()),
            cancelled: AtomicBool::new(false),
            storage_commit: AtomicBool::new(false),
            ownership_closed: AtomicBool::new(false),
            owned: UnsafeCell::new(core::ptr::null_mut()),
            semaphore_granted: UnsafeCell::new(false),
            completion: Some(completion),
            exit_status: AtomicU64::new(0),
            vm_owned: AtomicU64::new(0),
            protection_retry: UnsafeCell::new((0, 0, 0, u64::MAX)),
            park: Lock::new(0),
            job_execution: UnsafeCell::new(false),
            job_cpu: UnsafeCell::new(None),
            job_boundary: AtomicBool::new(false),
            stack_base: base,
            stack_top: top,
            user_stack,
            startup: 0,
            member: true,
            #[cfg(feature = "qualification")]
            vm_active: core::sync::atomic::AtomicBool::new(false),
            #[cfg(feature = "qualification")]
            demand_active: core::sync::atomic::AtomicBool::new(false),
            #[cfg(feature = "qualification")]
            vm_phase: AtomicU8::new(0),
            #[cfg(feature = "qualification")]
            wait_ticket: AtomicU64::new(0),
            state: AtomicU8::new(TaskState::Ready as u8),
            kernel: false,
            counted: false,
            #[cfg(feature = "qualification")]
            scheduled: AtomicU64::new(0),
            #[cfg(feature = "qualification")]
            label: 0,
        });
    }
    node.into_raw();
    Ok(p)
}
/// # Safety
/// Exclusive unpublished thread owner. No membership or execution references.
pub unsafe fn discard_thread(p: *mut Task) {
    // SAFETY: caller transfers the sole unpublished owner.
    unsafe {
        (*p).member = false;
        retire(p, TaskState::Ready);
    }
}

/// Retire the current, uncounted kernel worker after it has released its
/// resources and withdrawn all externally wakeable task pointers.
pub fn finish_worker() -> ! {
    let p = current();
    // SAFETY: current execution pins this kernel worker. All its
    // I/O and locks have unwound. Scheduler retirement releases the stack.
    unsafe {
        (*p).target.store(NONE - 1, Ordering::Relaxed);
    }
    arch::disable();
    // SAFETY: same terminal scheduling handoff as thread_exit.
    unsafe { core::arch::asm!("int 0x41", options(noreturn)) }
}
/// Construct a private kernel service with its own stack and address space.
pub fn construct_worker(entry: u64) -> Result<*mut Task, Error> {
    construct_worker_with_argument(entry, 0)
}

pub fn construct_worker_with_argument(entry: u64, argument: u64) -> Result<*mut Task, Error> {
    let worker = construct_inner(None, entry, None, false)?;
    // SAFETY: the private continuation's initial trap frame is owned by worker.
    unsafe {
        (*worker).set_initial_argument(argument);
    }
    Ok(worker)
}
/// # Safety
/// Transfers one fully initialized, unpublished permanent kernel service to CPU0.
/// It is not counted as a retiring userspace workload.
pub unsafe fn publish_worker(p: *mut Task) {
    // SAFETY: caller owns the private Ready worker; queue becomes sole owner.
    unsafe {
        arch::by_index(0).queue.lock().push(p);
    }
}

#[cfg(any(feature = "m42b-kernel-bench", feature = "m45f-nvme-tests"))]
/// Transfers a private benchmark worker to a live secondary CPU.
pub(crate) unsafe fn publish_performance_worker(p: *mut Task, cpu: usize) {
    let target = arch::by_index(cpu);
    // SAFETY: the queue receives sole ownership of the private Ready worker.
    unsafe { target.queue.lock().push(p) };
    let flags = arch::disable();
    arch::ipi(target);
    arch::restore(flags);
}

/// The caller holds the recipient table lock. Park arbitrates cancellation
/// and queue insertion is the linearization point. Linking is infallible
/// after the final admission checks.
pub(crate) fn commit_process(
    parent: &Task,
    child: *mut Task,
    broker: Option<&crate::login::BrokerLaunch>,
    link: impl FnOnce(),
) -> Result<(), i64> {
    let _park = parent.park.lock();
    // SAFETY: the caller owns the unpublished child through this check.
    let child_job = unsafe { &*child }.space.job.as_ref();
    // A terminating job can still have a running lender while wake delivery is
    // pending. It cannot publish even a separately scoped console job.
    if parent.space.job.as_ref().is_some_and(|job| {
        job.terminal_cause().is_some()
            || (job.stopping() && child_job.is_some_and(|child| !core::ptr::eq(&**job, &**child)))
    }) || parent.space.terminating.load(Ordering::Acquire)
        || parent.cancelled.load(Ordering::Relaxed)
        || parent.ownership_closed.load(Ordering::Relaxed)
    {
        return Err(-125);
    }
    // SAFETY: caller owns the fully initialized unpublished child.
    unsafe {
        let id = (*child).id;
        let cpu = arch::by_index((id % arch::CPU_COUNT.load(Ordering::Acquire)) as usize);
        let mut power = crate::power::admit()?;
        let mut q = cpu.queue.lock();
        let _files = broker
            .map(crate::login::BrokerLaunch::pin_files)
            .transpose()?;
        // No fallible action follows the final deadline check.
        if broker.is_some_and(|broker| crate::process::now() >= broker.proof.deadline) {
            return Err(-110);
        }
        power.link(&(*child).space);
        link();
        (*child).counted = true;
        LIVE.fetch_add(1, Ordering::Relaxed);
        let entry = (*child)
            .observation_entry
            .take()
            .expect("prepared process observation");
        q.push(child);
        crate::process_observation::publish(entry, &(*child).space);
        if let Some(broker) = broker {
            broker.witness.record_publication(id);
        }
        Ok(())
    }
}

impl Task {
    /// # Safety
    /// Caller exclusively owns an unpublished task. Internal launch helpers
    /// encode workload selectors as decimal argv strings, using the same v3 ABI.
    pub unsafe fn startup_record(&self, first: u64, second: u64, argument: u64) {
        let mut digits = [0u8; 21];
        let mut at = 20;
        let mut n = argument;
        loop {
            at -= 1;
            digits[at] = b'0' + (n % 10) as u8;
            n /= 10;
            if n == 0 {
                break;
            }
        }
        let base = self.startup;
        let mut grants = [crate::process::Grant {
            handle: 0,
            kind: 0,
            rights: 0,
        }; 2];
        let mut count = 0;
        for h in [first, second] {
            if h != 0 {
                grants[count] =
                    crate::threads::describe(&self.space, h).expect("private startup handle");
                count += 1;
            }
        }
        let words = [
            80u64,
            3,
            0,
            2,
            base + 80,
            count as u64,
            if count == 0 { 0 } else { base + 128 },
            0,
            0,
            base + 208,
        ];
        let argv = [base + 112, base + 224, 0];
        // SAFETY: private page; every extent is within its initial 4096 bytes.
        unsafe {
            self.space
                .private_write(base, core::slice::from_raw_parts(words.as_ptr().cast(), 80));
            self.space.private_write(
                base + 80,
                core::slice::from_raw_parts(argv.as_ptr().cast(), 24),
            );
            self.space.private_write(base + 112, b"payload\0");
            self.space.private_write(base + 224, &digits[at..]);
            self.space.private_write(
                base + 128,
                core::slice::from_raw_parts(grants.as_ptr().cast(), count * 24),
            );
        }
    }
    /// # Safety
    /// Sole unpublished owner updates initial trap after preparing all startup data.
    pub unsafe fn replace_startup(&mut self, base: u64) {
        self.startup = base;
        self.set_initial_argument(base);
    }
    /// # Safety
    /// The caller owns the unpublished task and has set up its SysV entry vector.
    pub(crate) unsafe fn replace_dynamic_startup(&mut self, native: u64, stack: u64) {
        self.startup = native;
        self.update_initial_trap(|trap| {
            trap.rsp = stack;
            trap.rdi = 0;
        });
    }
    fn set_initial_argument(&mut self, argument: u64) {
        self.update_initial_trap(|trap| trap.rdi = argument);
    }
    fn update_initial_trap(&mut self, update: impl FnOnce(&mut Trap)) {
        let root = self.space.cr3().value();
        let context_va = *self.context.get_mut();
        let context_pa = Space::lookup_root(root, context_va).unwrap().unwrap() & memory::MASK;
        // SAFETY: the unpublished task owns the initialized, aligned context.
        let trap_va = unsafe {
            memory::access_frame(context_pa, false, |page| {
                (*page.add((context_va & 4095) as usize).cast::<Context>()).trap
            })
        };
        let trap_pa = Space::lookup_root(root, trap_va).unwrap().unwrap() & memory::MASK;
        // SAFETY: the task exclusively owns this initialized trap frame.
        unsafe {
            memory::access_frame(trap_pa, true, |page| {
                update(&mut *page.add((trap_va & 4095) as usize).cast::<Trap>());
            });
        }
    }
}

struct IoReapQueue {
    head: *mut crate::threads::Process,
    tail: *mut crate::threads::Process,
    cancelled: crate::console_job::Members,
    delegated: crate::process_members::Members<true>,
    prefer_cancel: bool,
    prefer_delegated: bool,
    wait: WaitState,
    wake_pending: bool,
}
// SAFETY: intrusive links and the worker park protocol belong to IO_REAP.
unsafe impl Send for IoReapQueue {}
static IO_REAP: Lock<IoReapQueue> = Lock::new(IoReapQueue {
    head: core::ptr::null_mut(),
    tail: core::ptr::null_mut(),
    cancelled: crate::console_job::Members::new(),
    delegated: crate::process_members::Members::new(),
    prefer_cancel: false,
    prefer_delegated: false,
    wait: WaitState::Running,
    wake_pending: false,
});
static IO_REAPER: AtomicPtr<Task> = AtomicPtr::new(core::ptr::null_mut());
/// # Safety
/// Transfers exactly one retained process count with its unused embedded link.
unsafe fn enqueue_io_recovery(process: *mut crate::threads::Process) {
    schedule_io(1, |q| {
        // SAFETY: the retained process and queue-owned tail pin these links.
        unsafe {
            (*process).recovery_next.get().write(core::ptr::null_mut());
            if q.tail.is_null() {
                q.head = process;
            } else {
                (*q.tail).recovery_next.get().write(process);
            }
            q.tail = process;
        }
    });
}

/// Each closed member contributes one funded continuation. Splicing the chain
/// is bounded even when called with the input route and job lock still held.
pub(crate) fn cancel_job_members(members: crate::console_job::Members) {
    schedule_io(members.len(), |q| q.cancelled.append(members));
}

pub(crate) fn cancel_delegations(members: crate::process_members::Members<true>) {
    if members.len() != 0 {
        schedule_io(members.len(), |q| q.delegated.append(members));
    }
}

fn schedule_io(count: u64, enqueue: impl FnOnce(&mut IoReapQueue)) {
    let flags = arch::disable();
    REAP_PENDING.fetch_add(count, Ordering::Relaxed);
    let wake = {
        let mut q = IO_REAP.lock();
        enqueue(&mut q);
        match q.wait {
            WaitState::Parking => {
                q.wake_pending = true;
                None
            }
            WaitState::Blocked => {
                let worker = IO_REAPER.load(Ordering::Acquire);
                q.wait = WaitState::Ready;
                // SAFETY: Blocked proves completed stack/root quiescence.
                unsafe {
                    (*worker).transition(TaskState::Blocked, TaskState::Ready);
                }
                Some(Wake(worker))
            }
            _ => None,
        }
    };
    if let Some(wake) = wake {
        wake.publish();
    }
    arch::restore(flags);
}
fn io_park_complete(p: *mut Task) -> bool {
    let wake = {
        let mut q = IO_REAP.lock();
        if q.wait != WaitState::Parking {
            return false;
        }
        if q.head.is_null() && q.cancelled.len() == 0 && q.delegated.len() == 0 && !q.wake_pending {
            q.wait = WaitState::Blocked;
            // SAFETY: scheduler owns the stopped worker's sole continuation.
            unsafe {
                (*p).transition(TaskState::Running, TaskState::Blocked);
            }
            None
        } else {
            q.wait = WaitState::Ready;
            q.wake_pending = false;
            // SAFETY: only parking completion can claim this stopped worker.
            unsafe {
                (*p).transition(TaskState::Running, TaskState::Ready);
            }
            Some(Wake(p))
        }
    };
    if let Some(wake) = wake {
        wake.publish();
    }
    true
}
enum IoWork {
    Cancel(crate::shared::Shared<crate::threads::Process>),
    CancelDelegated(crate::shared::Shared<crate::threads::Process>),
    Recover(crate::shared::Shared<crate::threads::Process>),
}
extern "C" fn io_reaper_entry() -> ! {
    loop {
        let flags = arch::disable();
        let work = {
            let mut q = IO_REAP.lock();
            q.wait = WaitState::Running;
            let jobs = q.cancelled.len() != 0;
            let delegations = q.delegated.len() != 0;
            if (jobs || delegations) && (q.head.is_null() || q.prefer_cancel) {
                q.prefer_cancel = false;
                if delegations && (!jobs || q.prefer_delegated) {
                    q.prefer_delegated = false;
                    q.delegated.pop().map(IoWork::CancelDelegated)
                } else {
                    q.prefer_delegated = true;
                    q.cancelled.pop().map(IoWork::Cancel)
                }
            } else if !q.head.is_null() {
                q.prefer_cancel = true;
                let p = q.head;
                // SAFETY: the queue's retained reference pins the embedded
                // link. Pop transfers that count to the worker.
                unsafe {
                    q.head = (*p).recovery_next.get().read();
                    if q.head.is_null() {
                        q.tail = core::ptr::null_mut();
                    }
                    Some(IoWork::Recover(crate::shared::Shared::from_ptr(p)))
                }
            } else {
                q.wait = WaitState::Parking;
                q.wake_pending = false;
                None
            }
        };
        let Some(work) = work else {
            // SAFETY: IF remains clear through saving the Parking continuation.
            unsafe {
                core::arch::asm!("int 0x41");
            }
            arch::restore(flags);
            continue;
        };
        arch::restore(flags);
        match work {
            IoWork::Cancel(pin) => {
                #[cfg(feature = "qualification")]
                crate::process_tests::job_cancellation_checkpoint();
                if pin.life.0.load(Ordering::Acquire) {
                    pin.terminate();
                }
                pin.job.as_ref().unwrap().cancelled_member();
            }
            IoWork::CancelDelegated(pin) => {
                #[cfg(feature = "qualification")]
                crate::process_tests::delegation_cancellation_checkpoint();
                if pin.life.0.load(Ordering::Acquire) {
                    pin.terminate();
                }
            }
            IoWork::Recover(pin) => pin.recover_io(),
        }
        REAP_PENDING.fetch_sub(1, Ordering::Release);
    }
}
