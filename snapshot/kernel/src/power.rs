//! Init's system transition. Process admission and retirement share a short
//! lock. Pending operations run and unwind in their normal contexts.
use crate::{
    arch,
    authority::Life,
    filesystem,
    fs_ref::Strong,
    login::{Principal, Session},
    platform_power,
    process::{self, TaskDeadline},
    shared::Shared,
    sync::{Guard, Lock},
    task::{self, Task, WakeBatch},
    threads::{Process, WaitQueue},
};
use core::{
    cell::UnsafeCell,
    ptr,
    sync::atomic::{AtomicBool, Ordering},
};

const NULL: *const Process = ptr::null();

struct Links {
    previous: *const Process,
    next: *const Process,
    linked: bool,
}

pub(crate) struct ProcessLinks(UnsafeCell<Links>);

impl ProcessLinks {
    pub(crate) const fn new() -> Self {
        Self(UnsafeCell::new(Links {
            previous: NULL,
            next: NULL,
            linked: false,
        }))
    }
}

struct Registry {
    head: *const Process,
    next_to_stop: *const Process,
    closed: bool,
}

// SAFETY: the lock covers the list and all embedded links. A linked process
// has a member task that pins it until the last task removes it on retirement.
unsafe impl Send for Registry {}

static PROCESSES: Lock<Registry> = Lock::new(Registry {
    head: NULL,
    next_to_stop: NULL,
    closed: false,
});
static ACTIVE: AtomicBool = AtomicBool::new(false);
const REMOUNT_ROOT: u64 = 3;

struct Reply {
    result: Option<i64>,
    cancelled: bool,
    waiter: WaitQueue,
}

/// The kernel captures the requester's process lifetime and login generation.
/// These tokens pin identity without holding its task, process VM or handles.
struct Request {
    caller: Strong<Life>,
    authority: RequestAuthority,
    action: platform_power::Action,
    force: bool,
    reply: Lock<Reply>,
}

enum RequestAuthority {
    Login {
        session: Strong<Session>,
        caller: CallerAuthority,
    },
    Recovery,
}

enum CallerAuthority {
    Principal {
        principal: Strong<Principal>,
        delegated: bool,
    },
    SignInGreeter,
}

impl CallerAuthority {
    fn capture(task: &Task, session: &Session) -> Result<Self, i64> {
        if session.signed_in() {
            task.space
                .principal
                .clone()
                .map(|principal| Self::Principal {
                    principal,
                    delegated: task.space.identity_transition != 0 && filesystem::installed(),
                })
                .ok_or(-13)
        } else if session.sign_in_greeter()
            && task.space.observation.system_service
                == Some(crate::process_observation::SystemService::Greeter)
        {
            Ok(Self::SignInGreeter)
        } else {
            Err(-13)
        }
    }

    fn verify(&self, _task: &Task, session: &Session) -> Result<Option<u64>, i64> {
        match self {
            Self::SignInGreeter if session.sign_in_greeter() => Ok(None),
            Self::Principal {
                principal,
                delegated,
            } if session.signed_in() => {
                // Ordinary account retirement refuses to retire a pinned
                // principal. Administrator may be disabled during delegation.
                if principal.account != gultall_core::account::ADMIN_ID {
                    return Ok(None);
                }
                let epoch = session.power_credentials()?;
                #[cfg(not(feature = "qualification"))]
                match filesystem::service_administrator(_task).map(|(registered, enabled)| {
                    registered == principal.uuid && (enabled || *delegated)
                }) {
                    Ok(true) => return Ok(Some(epoch)),
                    Ok(false) | Err(-2 | -13 | -74 | -95 | -116) => {}
                    Err(error) => return Err(error),
                }
                #[cfg(feature = "qualification")]
                let _ = (epoch, delegated);
                Err(-13)
            }
            _ => Err(-13),
        }
    }
}

struct Broker {
    queued: Option<Shared<Request>>,
    serving: bool,
    listener: WaitQueue,
}

// SAFETY: the broker lock owns the queued reference. Request contents are
// immutable after creation apart from the reply, which has its own lock.
unsafe impl Send for Broker {}

// There is one local power transition at a time. Backpressure never queues
// unbounded transitions or holds a lock across user execution or device I/O.
static BROKER: Lock<Broker> = Lock::new(Broker {
    queued: None,
    serving: false,
    listener: WaitQueue::new(),
});

fn request(task: &Task, action: platform_power::Action, force: bool) -> Result<u64, i64> {
    let authority = if let Some(session) = task.space.login.as_ref() {
        let caller = CallerAuthority::capture(task, session)?;
        if !session.active() || task.cancellation_requested() {
            return Err(-125);
        }
        if let Some(epoch) = caller.verify(task, session)?
            && session.power_credentials()? != epoch
        {
            return Err(-125);
        }
        RequestAuthority::Login {
            session: session.clone(),
            caller,
        }
    } else if task.space.recovery_power == Some(action) {
        if task.cancellation_requested() {
            return Err(-125);
        }
        RequestAuthority::Recovery
    } else {
        return Err(-13);
    };
    let request = Shared::new(Request {
        caller: task.space.life.clone(),
        authority,
        action,
        force,
        reply: Lock::new(Reply {
            result: None,
            cancelled: false,
            waiter: WaitQueue::new(),
        }),
    })
    .map_err(|_| -12)?;
    {
        let flags = arch::disable();
        let mut broker = BROKER.lock();
        if broker.serving || broker.queued.is_some() {
            drop(broker);
            arch::restore(flags);
            return Err(-16);
        }
        broker.queued = Some(request.clone());
        let mut wakes = WakeBatch::new();
        broker.listener.wake_all(&mut wakes);
        drop(broker);
        wakes.publish();
        arch::restore(flags);
    }

    let current = ptr::from_ref(task).cast_mut();
    loop {
        let flags = arch::disable();
        let mut reply = request.reply.lock();
        reply.waiter.remove(current);
        if let Some(result) = reply.result {
            drop(reply);
            arch::restore(flags);
            return Err(result);
        }
        if task.cancellation_requested() {
            reply.cancelled = true;
            drop(reply);
            arch::restore(flags);
            let removed = {
                let mut broker = BROKER.lock();
                if broker
                    .queued
                    .as_ref()
                    .is_some_and(|queued| ptr::eq(&**queued, &*request))
                {
                    broker.queued.take()
                } else {
                    None
                }
            };
            drop(removed);
            return Err(-125);
        }
        reply.waiter.push(current);
        task::prepare_park(current);
        drop(reply);
        task::park_job_boundary(flags);
    }
}

fn wait_request(task: &Task) -> Result<u64, i64> {
    let current = ptr::from_ref(task).cast_mut();
    loop {
        let flags = arch::disable();
        let mut broker = BROKER.lock();
        broker.listener.remove(current);
        if task.cancellation_requested() || broker.queued.is_some() {
            let cancelled = task.cancellation_requested();
            drop(broker);
            arch::restore(flags);
            return if cancelled { Err(-125) } else { Ok(0) };
        }
        broker.listener.push(current);
        task::prepare_park(current);
        drop(broker);
        task::park_job_boundary(flags);
    }
}

fn serve_request(task: &Task) -> Result<u64, i64> {
    let request = {
        let mut broker = BROKER.lock();
        let request = broker.queued.take().ok_or(-11)?;
        broker.serving = true;
        request
    };
    let run = || {
        let check_caller = || {
            let reply = request.reply.lock();
            if reply.cancelled || !request.caller.0.load(Ordering::Acquire) {
                return Err(-125);
            }
            Ok(())
        };
        let _attempt = match &request.authority {
            RequestAuthority::Login { session, caller } => {
                let credentials = caller.verify(task, session)?;
                Some(session.accept_power(credentials, check_caller)?)
            }
            RequestAuthority::Recovery => {
                check_caller()?;
                None
            }
        };
        #[cfg(feature = "m32a-power-tests")]
        {
            let timer = TaskDeadline::new().map_err(|_| -12)?;
            crate::klog::public!("M32a power request accepted");
            timer.park_until(process::now().saturating_add(2_000_000_000));
        }
        transition_inner(Some(request.action), request.force)
    };
    // A successful transition retires the caller and never returns. On
    // failure both transition guards have been released before wakeup.
    let result = run().err().unwrap_or(-5);
    BROKER.lock().serving = false;
    let flags = arch::disable();
    let mut reply = request.reply.lock();
    reply.result = Some(result);
    let mut wakes = WakeBatch::new();
    reply.waiter.wake_all(&mut wakes);
    drop(reply);
    wakes.publish();
    arch::restore(flags);
    Ok(0)
}

pub(crate) fn local_control(task: &Task, operation: u64, action: u64) -> Result<u64, i64> {
    match (operation, action) {
        (1 | 5, action) => request(
            task,
            platform_power::Action::from_raw(action).ok_or(-22)?,
            operation == 5,
        ),
        (2 | 3, 0) if !task.space.critical.load(Ordering::Acquire) => Err(-13),
        (2, 0) => wait_request(task),
        (3, 0) => serve_request(task),
        (4, 0) => {
            let session = task.space.login.as_ref().ok_or(-13)?;
            if !session.signed_in()
                || task.space.observation.system_service
                    != Some(crate::process_observation::SystemService::Compositor)
            {
                return Err(-13);
            }
            let closed = session.close();
            #[cfg(feature = "m32a-power-tests")]
            if closed == Err(-16) {
                crate::klog::public!("M32a logout busy during accepted power request");
            }
            closed?;
            Ok(0)
        }
        _ => Err(-22),
    }
}

/// Publication holds the existing parent park interlock. Retirement obtains
/// the registry only after releasing its process state.
pub(crate) fn admit() -> Result<Admission<'static>, i64> {
    let registry = PROCESSES.lock();
    if registry.closed {
        return Err(-125);
    }
    Ok(Admission(registry))
}

pub(crate) struct Admission<'a>(Guard<'a, Registry>);

impl Admission<'_> {
    /// # Safety
    /// The caller owns the unpublished child and commits runnable ownership
    /// without a fallible step. Its last task removes this entry exactly once.
    pub(crate) unsafe fn link(&mut self, child: &Process) {
        // SAFETY: this guard owns links and pins linked neighbors.
        unsafe {
            let links = &mut *child.power_links.0.get();
            debug_assert!(!links.linked);
            links.linked = true;
            links.next = self.0.head;
            if let Some(previous_head) = self.0.head.as_ref() {
                (*previous_head.power_links.0.get()).previous = child;
            }
            self.0.head = child;
        }
    }
}

/// Called by the last reaped task, which still pins this owner. Constructor
/// rollback and bootstrap-only processes can arrive here without admission.
pub(crate) fn retired(process: &Process) {
    let mut registry = PROCESSES.lock();
    // SAFETY: the lock protects the links and pins each listed neighbor.
    unsafe {
        let links = &mut *process.power_links.0.get();
        if !links.linked {
            return;
        }
        if let Some(previous) = links.previous.as_ref() {
            (*previous.power_links.0.get()).next = links.next;
        } else {
            registry.head = links.next;
        }
        if let Some(next) = links.next.as_ref() {
            (*next.power_links.0.get()).previous = links.previous;
        }
        if ptr::eq(registry.next_to_stop, process) {
            registry.next_to_stop = links.next;
        }
        links.linked = false;
    }
}

/// Bootstrap can serve legacy live recovery. The installed operation needs
/// the one-shot grant on the broker's freshly verified native child.
pub(crate) fn transition(task: &Task, action: u64) -> Result<u64, i64> {
    let bootstrap = task.space.critical.load(Ordering::Acquire);
    let authorized = if bootstrap {
        filesystem::bootstrap_remount_allowed()
    } else {
        task.space.login.as_ref().is_some_and(|s| s.active())
            && task.space.remount_grant.load(Ordering::Acquire)
    };
    if !authorized {
        return Err(-13);
    }
    if action != REMOUNT_ROOT {
        return Err(-22);
    }
    if !bootstrap && !task.space.remount_grant.swap(false, Ordering::AcqRel) {
        return Err(-13);
    }
    let result = transition_inner(None, false);
    if !bootstrap {
        crate::klog::public!(
            "runas: remount request {:02x?} result={}",
            task.space.audit_transition,
            result.as_ref().map_or_else(|error| *error, |_| 0)
        );
    }
    result
}

/// Only called after a physical X press in the bootstrap failure prompt.
pub(crate) fn retry_boot() -> Result<u64, i64> {
    transition_inner(Some(platform_power::Action::Reboot), false)
}

fn transition_inner(action: Option<platform_power::Action>, force: bool) -> Result<u64, i64> {
    let firmware = action.map(platform_power::prepare).transpose()?;
    if ACTIVE.swap(true, Ordering::AcqRel) {
        return Err(-16);
    }
    struct Attempt;
    impl Drop for Attempt {
        fn drop(&mut self) {
            ACTIVE.store(false, Ordering::Release);
        }
    }
    let _attempt = Attempt;
    let Some(firmware) = firmware else {
        filesystem::remount_root().map_err(filesystem::errno)?;
        crate::klog::public!("ext4: system root remounted read-write");
        return Ok(0);
    };
    let timer = TaskDeadline::new().map_err(|_| -12)?;
    if force {
        crate::klog::public!("power: forced transition requested, recent writes may be lost");
    }
    let checkpoint = filesystem::power_flush(force).map_err(filesystem::errno)?;

    {
        let mut registry = PROCESSES.lock();
        registry.closed = true;
        registry.next_to_stop = registry.head;
    }
    loop {
        let next = {
            let mut registry = PROCESSES.lock();
            // SAFETY: the registry lock pins the cursor, allows advancing it
            // and holds last-task removal behind this pin acquisition.
            unsafe {
                registry.next_to_stop.as_ref().map(|process| {
                    registry.next_to_stop = (*process.power_links.0.get()).next;
                    Shared::retain(process)
                })
            }
        };
        let Some(process) = next else { break };
        if !process.terminating.load(Ordering::Acquire) {
            process.terminate();
        }
    }
    while !PROCESSES.lock().head.is_null() || task::REAP_PENDING.load(Ordering::Acquire) != 0 {
        timer.park_until(process::now().saturating_add(1_000_000));
    }
    if let Err(error) = checkpoint.finish_mapped() {
        let message =
            format_args!("Mapped data flush after service retirement failed: {error:?}\n");
        crate::framebuffer::emergency(message);
        crate::serial::emergency(message);
        if !force {
            arch::halt();
        }
    }
    if force {
        crate::klog::public!("power: services retired after forced storage preflight");
    } else {
        crate::klog::public!("power: services retired and native storage flushed");
    }
    if let Err(status) = firmware.prepare_firmware() {
        let error = format_args!("Power transition firmware preparation failed: {status}\n");
        crate::framebuffer::emergency(error);
        crate::serial::emergency(error);
        arch::halt();
    }
    let flags = arch::disable();
    platform_power::enter(firmware);
    arch::restore(flags);
    timer.park_until(process::now().saturating_add(100_000_000));
    let error = format_args!("Power transition failed after service retirement\n");
    crate::framebuffer::emergency(error);
    crate::serial::emergency(error);
    arch::halt()
}
