//! Explicit text-console capabilities and foreground ownership. Only session
//! transitions/output take `Session::state`; empty reads never hold that lock.
//! Queues check their lease token at reservation and successful commit. Recovery
//! invalidates old queues before activating the next owner, without allocation.
use crate::{
    authority::{self, ACTIVE, RELEASED, REVOKED, SUSPENDED, Token},
    console_job::Job,
    console_virtual::{Backend, Output},
    fs_ref::{Pending, Retire, Strong},
    heap::Owned,
    shared::Shared,
    streams::Binding,
    task::Task,
    threads::{self, Process},
    vfs::Sleeping,
};
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
pub const CONTROL: u8 = 11;
pub const ENDPOINT: u8 = 12;
pub const CONTROLLER: u8 = 13;
pub const WRITE: u64 = 1;
pub const READ: u64 = 2;
pub const QUERY: u64 = 4;
pub const PRESENT: u64 = 8;
pub const INDICATORS: u64 = 16;
pub const TRANSFER: u64 = 32;
pub const DELEGATE: u64 = 64;
pub const RIGHTS: u64 = 127;
const FEATURE_ANSI: u64 = 1;
pub const READY: u8 = 1;
pub const TRANSITIONING: u8 = 2;
pub const RECOVERY_FAILED: u8 = 3;
pub const CLOSED: u8 = 4;

pub enum Object {
    Control(Strong<Session>),
    Endpoint(Strong<Endpoint>),
    Controller(Strong<Controller>),
}
pub struct Bindings {
    pub default: Option<(Strong<Endpoint>, u64)>,
    inherited_terminal: Option<Strong<Session>>,
    owner: Option<Strong<Endpoint>>,
    pub default_handle: u64,
    pub bootstrap_control: u64,
}
impl Bindings {
    pub const fn new() -> Self {
        Self {
            default: None,
            inherited_terminal: None,
            owner: None,
            default_handle: 0,
            bootstrap_control: 0,
        }
    }

    /// Publish the kernel console identity with the default binding, while
    /// the caller owns the process's console lock.
    fn bind(&mut self, process: &Process, endpoint: Strong<Endpoint>, rights: u64, handle: u64) {
        let instance = endpoint.session.instance;
        self.default = Some((endpoint, rights));
        self.inherited_terminal = None;
        self.default_handle = handle;
        process.hosted_terminal.store(instance, Ordering::Release);
    }

    fn terminal(&self) -> Option<&Strong<Session>> {
        self.default
            .as_ref()
            .map(|(endpoint, _)| &endpoint.session)
            .or(self.inherited_terminal.as_ref())
    }
}

static HOSTED_CONSOLES: AtomicU64 = AtomicU64::new(1);

pub struct Session {
    instance: u64,
    verification: AtomicU64,
    state: Sleeping<State>,
    status: AtomicU8,
    output: Option<Output>,
}
struct State {
    seat: Option<Strong<crate::seat::Owner>>,
    leaf: Option<Strong<Lease>>,
    generation: u64,
    selected: bool,
    domain: Option<Strong<Token>>,
    virtual_console: Option<Backend>,
    members: Option<Owned<Member>>,
}
struct Member {
    process: Shared<Process>,
    owned_job: Option<Strong<Job>>,
    job_loan: Option<Strong<JobLoan>>,
    next: Option<Owned<Member>>,
}
// SAFETY: the session lock owns all links and the Shared pin refers to a
// live process with synchronized state.
unsafe impl Send for Member {}

impl Member {
    fn close_all(mut members: Option<Owned<Self>>) {
        while let Some(mut member) = members {
            members = member.next.take();
            if let Some(job) = &member.owned_job {
                job.close();
            } else if member.process.life.0.load(Ordering::Acquire) {
                member.process.terminate();
            }
        }
    }
}

pub struct Lease {
    job: Option<Strong<Job>>,
    token: Strong<Token>,
    parent: Option<Strong<Lease>>,
    reader: Option<Strong<crate::seat::Reader>>,
    reader_watch: Option<authority::Registration>,
    isolated: AtomicBool,
    offer: Sleeping<Option<crate::heap::Owned<Offer>>>,
}
pub struct Endpoint {
    session: Strong<Session>,
    lease: Option<Strong<Lease>>,
}
pub struct Controller {
    session: Strong<Session>,
    parent: Strong<Lease>,
    child: Strong<Lease>,
    recipient: Strong<authority::Life>,
    lender: Strong<authority::Life>,
    result: Strong<OfferResult>,
    job_loan: Option<Strong<JobLoan>>,
}
// Shared by the session member and all controllers for this job's direct
// loans. The session lock serializes handback with release, acceptance and
// resume. Leases keep their own immutable input identity.
struct JobLoan {
    handback: crate::sync::Lock<Handback>,
}
#[derive(Default)]
enum Handback {
    #[default]
    Pending,
    Released,
    Suspended(Strong<Lease>),
}
impl Retire for JobLoan {
    fn retire(&mut self, pending: &mut Pending) {
        if let Handback::Suspended(leaf) = core::mem::take(self.handback.get_mut()) {
            pending.release(Some(leaf));
        }
    }
}
struct OfferResult {
    handle: AtomicU64,
    open: AtomicBool,
}
impl Retire for OfferResult {
    fn retire(&mut self, _: &mut Pending) {}
}
struct Offer {
    registration: OfferRegistration,
    endpoint: Strong<Endpoint>,
    result: Strong<OfferResult>,
    returned: threads::ReturnSlot,
    generation: u64,
    rights: u64,
    job_loan: Option<Strong<JobLoan>>,
}
pub(crate) struct OfferWatch {
    id: u64,
    target: Strong<Lease>,
    next: Option<crate::heap::Owned<OfferWatch>>,
}
struct OfferRegistration {
    life: Strong<authority::Life>,
    id: u64,
}
static OFFER_IDS: AtomicU64 = AtomicU64::new(1);
impl OfferRegistration {
    fn new(life: &Strong<authority::Life>, target: Strong<Lease>) -> Result<Self, i64> {
        let id = OFFER_IDS
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_add(1))
            .map_err(|_| -75)?;
        let mut watch = crate::heap::Owned::new(OfferWatch {
            id,
            target,
            next: None,
        })
        .map_err(alloc)?;
        let mut offers = life.1.lock().map_err(crate::filesystem::errno)?;
        if !life.0.load(Ordering::Acquire) {
            return Err(-13);
        }
        watch.next = offers.take();
        *offers = Some(watch);
        Ok(Self {
            life: life.clone(),
            id,
        })
    }
}
impl Drop for OfferRegistration {
    fn drop(&mut self) {
        let mut offers = self.life.1.cleanup();
        let mut at = &mut *offers;
        while at.as_ref().is_some_and(|w| w.id != self.id) {
            at = &mut at.as_mut().unwrap().next;
        }
        let old = at.take().map(|mut w| {
            *at = w.next.take();
            w
        });
        drop(offers);
        drop(old);
    }
}
/// Allocation-free recipient-death cleanup, independent of which terminal
/// endpoint the process retained or most recently accepted. Pop before taking
/// lease locks; no lifetime-registry lock nests with a lease/session lock.
pub(crate) fn cancel_recipient_offers(life: &Strong<authority::Life>) {
    loop {
        let watch = {
            let mut offers = life.1.cleanup();
            offers.take().map(|mut w| {
                *offers = w.next.take();
                w
            })
        };
        let Some(watch) = watch else { break };
        let mut pending = watch.target.offer.cleanup();
        let old = if pending
            .as_ref()
            .is_some_and(|o| o.registration.id == watch.id)
        {
            pending.take()
        } else {
            None
        };
        drop(pending);
        drop(old);
        drop(watch);
    }
}
#[cfg(feature = "console-tests")]
pub(crate) fn pending_offer_count(t: &Task, handle: u64) -> Result<u64, i64> {
    let object = threads::lookup(&t.space, handle, CONTROLLER, 1)?;
    let Some(Object::Controller(controller)) = &object.console else {
        unreachable!()
    };
    let offers = controller.recipient.1.cleanup();
    let mut at = offers.as_deref();
    let mut count = 0;
    while let Some(watch) = at {
        count += 1;
        at = watch.next.as_deref();
    }
    Ok(count)
}
impl Retire for Session {
    fn retire(&mut self, p: &mut Pending) {
        assert!(self.state.get_mut().members.is_none());
        p.release(self.state.get_mut().leaf.take());
        p.release(self.state.get_mut().seat.take());
        p.release(self.state.get_mut().domain.take());
    }
}
impl Retire for Lease {
    fn retire(&mut self, p: &mut Pending) {
        drop(self.offer.get_mut().take());
        drop(self.reader_watch.take());
        p.release(self.job.take());
        p.release(self.reader.take());
        p.release(self.parent.take());
    }
}
impl Retire for Endpoint {
    fn retire(&mut self, p: &mut Pending) {
        p.release(self.lease.take());
    }
}
impl Retire for Controller {
    fn retire(&mut self, pending: &mut Pending) {
        self.close();
        pending.release(self.job_loan.take());
    }
}
fn alloc(_: gultall_core::Error) -> i64 {
    -12
}
fn same<T: Retire>(a: &Strong<T>, b: &Strong<T>) -> bool {
    core::ptr::eq(&**a, &**b)
}
fn endpoint(process: &Process, handle: u64, rights: u64) -> Result<Strong<Endpoint>, i64> {
    let o = threads::lookup(process, handle, ENDPOINT, rights)?;
    let Some(Object::Endpoint(e)) = &o.console else {
        unreachable!()
    };
    Ok(e.clone())
}
fn object(value: Object, kind: u8) -> Result<Shared<threads::Object>, i64> {
    let mut o = threads::Object::new(kind, 0).map_err(alloc)?;
    o.console = Some(value);
    Ok(o)
}
fn lease(
    session: &State,
    process: &Process,
    parent: Option<Strong<Lease>>,
    job: Option<Strong<Job>>,
) -> Result<Strong<Lease>, i64> {
    let reader = parent.as_ref().and_then(|lease| lease.reader.clone());
    lease_for(session, process.life.clone(), parent, reader, job)
}
fn lease_for(
    session: &State,
    life: Strong<authority::Life>,
    parent: Option<Strong<Lease>>,
    shared: Option<Strong<crate::seat::Reader>>,
    job: Option<Strong<Job>>,
) -> Result<Strong<Lease>, i64> {
    let token = Token::new(
        life,
        parent
            .as_ref()
            .map(|p| p.token.clone())
            .or_else(|| session.domain.clone()),
        SUSPENDED,
    )?;
    let reader = match shared {
        Some(reader) => reader,
        None => crate::seat::Owner::subscribe_console(session.seat.as_ref().ok_or(-19)?)?,
    };
    let reader_watch = reader.watch_console(&token)?;
    Strong::new(Lease {
        job,
        token,
        parent,
        reader: Some(reader),
        reader_watch: Some(reader_watch),
        isolated: AtomicBool::new(false),
        offer: Sleeping::new(None),
    })
    .map_err(alloc)
}
impl Lease {
    fn branch_has_live_leader(mut leaf: Option<&Self>, leader: &Strong<authority::Life>) -> bool {
        while let Some(lease) = leaf {
            if same(&lease.token.leader, leader) && lease.token.live() {
                return true;
            }
            leaf = lease.parent.as_deref();
        }
        false
    }

    fn route(&self, selected: bool, accepting: bool, discard: bool) -> Result<(), i64> {
        let job = if selected {
            self.job.as_ref().map(|job| crate::seat::JobRoute {
                token: self.token.clone(),
                job: job.clone(),
            })
        } else {
            None
        };
        self.reader.as_ref().unwrap().route_console(
            selected.then_some(self.token.id),
            accepting,
            discard,
            job,
        )
    }
}

impl State {
    fn detach(&mut self, process: &Process) -> Option<Owned<Member>> {
        let mut retired = None;
        let mut link = &mut self.members;
        while let Some(member) = link {
            if core::ptr::eq(&*member.process, process)
                || member
                    .owned_job
                    .as_ref()
                    .is_some_and(|job| same(&job.owner, &process.life))
            {
                let mut member = link.take().unwrap();
                *link = member.next.take();
                member.next = retired.take();
                retired = Some(member);
            } else {
                link = &mut link.as_mut().unwrap().next;
            }
        }
        retired
    }

    fn contains(&self, target: &Lease) -> bool {
        let mut at = self.leaf.as_deref();
        while let Some(lease) = at {
            if core::ptr::eq(lease, target) {
                return true;
            }
            at = lease.parent.as_deref();
        }
        false
    }

    fn branch_below(&self, parent: &Lease) -> Option<&Lease> {
        let mut at = self.leaf.as_deref();
        while let Some(lease) = at {
            at = lease.parent.as_deref();
            if at.is_some_and(|p| core::ptr::eq(p, parent)) {
                return Some(lease);
            }
        }
        None
    }

    // A stopped branch can remain live after its lender regains the route,
    // even if its controller handles close. Private offers are not members
    // or route leaves and therefore do not count as live leases here.
    fn recipient_has_live_lease(&self, leader: &Strong<authority::Life>) -> bool {
        if Lease::branch_has_live_leader(self.leaf.as_deref(), leader) {
            return true;
        }
        let mut at = self.members.as_deref();
        while let Some(member) = at {
            if let Some(loan) = &member.job_loan {
                let leaf = match &*loan.handback.lock() {
                    Handback::Suspended(leaf) => Some(leaf.clone()),
                    _ => None,
                };
                if Lease::branch_has_live_leader(leaf.as_deref(), leader) {
                    return true;
                }
            }
            at = member.next.as_deref();
        }
        false
    }

    fn next(&mut self) -> Result<(), i64> {
        self.generation = self.generation.checked_add(1).ok_or(-75)?;
        Ok(())
    }
}
impl Session {
    /// Hand back the active branch while retaining the stopped route for fg.
    fn stop_loan(
        &self,
        state: &mut State,
        controller: &Controller,
        job: &Strong<Job>,
    ) -> Result<Handback, i64> {
        let old = state.leaf.as_ref().ok_or(-13)?.clone();
        let owns_branch = state
            .branch_below(&controller.parent)
            .is_some_and(|branch| {
                same(&branch.token.leader, &controller.recipient)
                    && branch.job.as_ref().is_some_and(|other| same(other, job))
            });
        if !owns_branch {
            // A borrower can finish an explicit RELEASE after the key report
            // but before the stop reaches a safe boundary. Input is already
            // back with the lender. Preserve the stop for background resume.
            if same(&old, &controller.parent)
                && controller.child.token.state.load(Ordering::Acquire) >= RELEASED
            {
                return Ok(Handback::Released);
            }
            return Err(-13);
        }
        state.next()?;
        self.status.store(TRANSITIONING, Ordering::Release);
        old.token.state.store(SUSPENDED, Ordering::Release);
        let result = old
            .route(false, false, true)
            .and_then(|()| self.reset_presentation(state))
            .and_then(|()| {
                controller
                    .parent
                    .route(state.selected, state.selected, false)
            });
        if let Err(error) = result {
            self.status.store(RECOVERY_FAILED, Ordering::Release);
            return Err(error);
        }
        state.leaf = Some(controller.parent.clone());
        if state.selected {
            controller
                .parent
                .token
                .state
                .store(ACTIVE, Ordering::Release);
        }
        self.status.store(READY, Ordering::Release);
        Ok(Handback::Suspended(old))
    }

    fn reset_presentation(&self, state: &State) -> Result<(), i64> {
        if let Some(backend) = &state.virtual_console {
            if backend.features & FEATURE_ANSI != 0 {
                self.output.as_ref().unwrap().reset_presentation();
            }
            Ok(())
        } else {
            crate::framebuffer::recover_terminal()
        }
    }

    fn close_virtual(&self) -> Result<u64, i64> {
        let mut state = self.state.cleanup();
        if self.status.load(Ordering::Acquire) == CLOSED {
            return Err(-13);
        }
        self.status.store(CLOSED, Ordering::Release);
        self.output.as_ref().unwrap().close();
        let mut at = state.leaf.as_deref();
        while let Some(lease) = at {
            lease.token.end(REVOKED);
            at = lease.parent.as_deref();
        }
        let members = state.members.take();
        drop(state);
        Member::close_all(members);
        Ok(0)
    }

    /// The caller holds the session state and has validated the current lender.
    fn activate(
        &self,
        state: &mut State,
        lender: &Lease,
        child: &Strong<Lease>,
    ) -> Result<(), i64> {
        self.activate_job(state, lender, child, None)
    }

    fn activate_job(
        &self,
        state: &mut State,
        lender: &Lease,
        child: &Strong<Lease>,
        resume: Option<&Job>,
    ) -> Result<(), i64> {
        state.next()?;
        self.status.store(TRANSITIONING, Ordering::Release);
        lender.token.state.store(SUSPENDED, Ordering::Release);
        let result = child
            .route(true, true, false)
            .and_then(|()| self.reset_presentation(state));
        if let Err(error) = result {
            self.status.store(RECOVERY_FAILED, Ordering::Release);
            return Err(error);
        }
        let mut ready = || {
            state.leaf = Some(child.clone());
            self.status.store(READY, Ordering::Release);
            child.token.state.store(ACTIVE, Ordering::Release);
        };
        if let Some(job) = resume {
            job.resume_with(ready);
        } else {
            ready();
        }
        Ok(())
    }

    fn usable(&self) -> Result<(), i64> {
        match self.status.load(Ordering::Acquire) {
            READY => Ok(()),
            CLOSED => Err(-13),
            _ => Err(-5),
        }
    }
    /// Under session serialization. A direct foreground loan shares its FIFO
    /// with its parent. Replacing sessions/routes or returning from an isolated
    /// interaction clears the affected stream at a core report boundary.
    fn recover(&self, state: &mut State, keep_input: bool) -> Result<(), i64> {
        self.status.store(TRANSITIONING, Ordering::Release);
        let outgoing = state.leaf.clone();
        if let Some(old) = &outgoing
            && old.token.state.load(Ordering::Acquire) < RELEASED
        {
            old.token.state.store(SUSPENDED, Ordering::Release);
        }
        let result = (|| {
            state.next()?;
            let mut isolated = false;
            while let Some(old) = &state.leaf {
                if old.token.live() {
                    break;
                }
                isolated |= old.isolated.load(Ordering::Acquire);
                old.token.end(REVOKED);
                state.leaf = old.parent.clone();
            }
            let shared = outgoing
                .as_ref()
                .zip(state.leaf.as_ref())
                .is_some_and(|(old, next)| {
                    same(old.reader.as_ref().unwrap(), next.reader.as_ref().unwrap())
                });
            let preserve = keep_input && shared && !isolated;
            if let Some(old) = &outgoing {
                old.route(false, preserve && state.selected, !preserve)?;
            }
            self.reset_presentation(state)?;
            if let Some(next) = &state.leaf {
                next.route(state.selected, state.selected, !shared)?;
                if state.selected {
                    next.token.state.store(ACTIVE, Ordering::Release);
                }
            }
            self.status.store(READY, Ordering::Release);
            Ok(())
        })();
        if result.is_err() {
            self.status.store(RECOVERY_FAILED, Ordering::Release);
        }
        result
    }
}
impl Endpoint {
    fn input(&self) -> Result<&Lease, i64> {
        let l = self.lease.as_ref().ok_or(-13)?;
        if !l.token.active() {
            return Err(-13);
        }
        self.session.usable()?;
        Ok(l)
    }
    pub fn read(&self, t: &Task, address: u64, len: usize) -> Result<u64, i64> {
        let lease = self.input()?;
        lease
            .reader
            .as_ref()
            .unwrap()
            .read_for(t, address, len, Some(&lease.token))
    }
    pub fn write(&self, t: &Task, address: u64, len: usize) -> Result<u64, i64> {
        let mut bytes = [0u8; 256];
        let n = len.min(bytes.len());
        // SAFETY: private bounded buffer, current continuation pins the caller.
        unsafe {
            t.space.copy_user(address, &mut bytes[..n]).map_err(|e| {
                if e == gultall_core::Error::Exhausted {
                    -12
                } else {
                    -14
                }
            })?;
        }
        if let Some(output) = &self.session.output {
            return if n == 0 {
                if self.session.status.load(Ordering::Acquire) == CLOSED {
                    Err(-13)
                } else {
                    Ok(0)
                }
            } else {
                output.push(&bytes[..n])
            };
        }
        let _state = self
            .session
            .state
            .lock()
            .map_err(crate::filesystem::errno)?;
        self.session.usable()?;
        Ok(crate::console::write(&bytes[..n]) as u64)
    }
    pub fn present(&self, op: u64) -> Result<u64, i64> {
        if op == 0
            && let Some(output) = &self.session.output
        {
            return output.push(&[]);
        }
        let state = self
            .session
            .state
            .lock()
            .map_err(crate::filesystem::errno)?;
        self.session.usable()?;
        match (&state.virtual_console, op) {
            (Some(backend), 1) => Ok(backend.columns),
            (Some(backend), 2) => Ok(backend.rows),
            (Some(backend), 3) => Ok(backend.features),
            (None, 3) => crate::console::control(1).map(|_| FEATURE_ANSI),
            _ => crate::console::control(op),
        }
    }
    pub fn ioctl(&self, t: &Task, op: u64, arg: u64) -> Result<u64, i64> {
        match op {
            0..=3 => self.present(op),
            0x200 | 0x201 => {
                let lease = self.input()?;
                lease
                    .reader
                    .as_ref()
                    .unwrap()
                    .ioctl_for(t, op, arg, Some(&lease.token))
            }
            crate::input::SET_LEDS => {
                let _state = self
                    .session
                    .state
                    .lock()
                    .map_err(crate::filesystem::errno)?;
                let lease = self.input()?;
                lease
                    .reader
                    .as_ref()
                    .unwrap()
                    .ioctl_for(t, op, arg, Some(&lease.token))
            }
            _ => Err(-25),
        }
    }
}
pub fn write(t: &Task, handle: u64, address: u64, len: usize) -> Result<u64, i64> {
    endpoint(&t.space, handle, WRITE)?.write(t, address, len)
}
pub fn read(t: &Task, handle: u64, address: u64, len: usize) -> Result<u64, i64> {
    endpoint(&t.space, handle, READ)?.read(t, address, len)
}
pub fn ioctl(t: &Task, handle: u64, op: u64, arg: u64) -> Result<u64, i64> {
    let right = match op {
        0 => PRESENT,
        1..=3 => QUERY,
        0x200 | 0x201 => READ,
        crate::input::SET_LEDS => INDICATORS,
        _ => return Err(-25),
    };
    endpoint(&t.space, handle, right)?.ioctl(t, op, arg)
}
/// Derive a read-only endpoint from a binding that already has input rights.
pub(crate) fn hosted_input_handle(t: &Task, endpoint: &Strong<Endpoint>) -> Result<u64, i64> {
    let object = object(Object::Endpoint(endpoint.clone()), ENDPOINT)?;
    threads::install_exact(&t.space, object, READ)
}

pub fn default_endpoint(process: &Process, write: bool) -> Result<Strong<Endpoint>, i64> {
    stream_console(process, write).map(|(endpoint, _)| endpoint)
}

pub(crate) fn stream_console(
    process: &Process,
    write: bool,
) -> Result<(Strong<Endpoint>, u64), i64> {
    let bindings = process.console.lock().map_err(crate::filesystem::errno)?;
    let (endpoint, rights) = bindings.default.as_ref().ok_or(-13)?;
    if rights & if write { WRITE } else { READ } == 0 {
        return Err(-13);
    }
    Ok((endpoint.clone(), *rights))
}

/// Origin terminal identity is metadata. It carries over through pipelines
/// and redirections even when the child holds no default console endpoint.
pub(crate) fn inherit_terminal(parent: &Process, child: &Process) -> Result<(), i64> {
    if parent.hosted_terminal.load(Ordering::Acquire) == 0 {
        return Ok(());
    }
    let terminal = parent
        .console
        .lock()
        .map_err(crate::filesystem::errno)?
        .terminal()
        .filter(|terminal| terminal.instance != 0)
        .cloned();
    if let Some(terminal) = terminal {
        let instance = terminal.instance;
        child
            .console
            .lock()
            .map_err(crate::filesystem::errno)?
            .inherited_terminal = Some(terminal);
        child.hosted_terminal.store(instance, Ordering::Release);
    }
    Ok(())
}

/// Prepared I/O for a child in the waiting client's existing job. It
/// retains exact stream descriptions and borrows the current lease without
/// moving the foreground route or creating a controller.
pub(crate) struct DelegatedIo {
    terminal: Option<Strong<Session>>,
    default: Option<(Strong<Endpoint>, u64)>,
    terminal_epoch: u64,
    job_epoch: u64,
    input_lease: Option<Strong<Lease>>,
    pub input: u64,
    pub output: u64,
}

impl DelegatedIo {
    pub(crate) fn prepare(client: &Process, child: &mut Process) -> Result<Self, i64> {
        let job_epoch = client
            .job
            .as_ref()
            .map_or(Ok(0), |job| job.launch_generation())?;
        let (terminal, default) = {
            let source = client.console.lock().map_err(crate::filesystem::errno)?;
            (source.terminal().cloned(), source.default.clone())
        };
        let source = client.standard.lock().clone();
        let terminal = terminal.or_else(|| match source.values[0].as_deref() {
            Some(Binding::Console(endpoint, _)) => Some(endpoint.session.clone()),
            _ => None,
        });
        let terminal_epoch = terminal
            .as_ref()
            .map_or(0, |s| s.verification.load(Ordering::Acquire));
        let mut values = source.values;
        if !source.exact
            && let Some((endpoint, rights)) = &default
        {
            for (index, stream) in values.iter_mut().enumerate() {
                let direction = if index == 0 { READ } else { WRITE };
                if stream.is_none() && rights & direction != 0 {
                    *stream = Some(crate::streams::Bound {
                        binding: Shared::new(Binding::Console(endpoint.clone(), *rights))
                            .map_err(alloc)?,
                        metadata: false,
                    });
                }
            }
        }

        let input_lease = if let Some(Binding::Console(endpoint, _)) = values[0].as_deref() {
            let lease = endpoint.lease.as_ref().ok_or(-13)?;
            if !terminal
                .as_ref()
                .is_some_and(|origin| same(origin, &endpoint.session))
                || client.job.as_ref().is_some_and(|job| {
                    !lease
                        .job
                        .as_ref()
                        .is_some_and(|route_job| same(route_job, job))
                })
            {
                return Err(-116);
            }
            Some(lease.clone())
        } else {
            None
        };
        let raw_console = |index: usize, direction: u64| -> Result<_, i64> {
            let Some(Binding::Console(endpoint, rights)) = values[index].as_deref() else {
                return Ok((0, None));
            };
            let rights = rights & (direction | QUERY | PRESENT);
            let handle = threads::install_exact(
                child,
                object(Object::Endpoint(endpoint.clone()), ENDPOINT)?,
                rights,
            )?;
            Ok((handle, Some((endpoint.clone(), rights))))
        };
        let (input, input_binding) = raw_console(0usize, READ)?;
        let (output, output_binding) = raw_console(1usize, WRITE)?;
        *child.standard.get_mut() = crate::streams::Standard {
            values,
            exact: true,
        };
        if let Some((endpoint, rights)) = input_binding.or(output_binding)
            && terminal
                .as_ref()
                .is_some_and(|origin| same(origin, &endpoint.session))
        {
            let handle = if input != 0 { input } else { output };
            child
                .console
                .lock()
                .map_err(crate::filesystem::errno)?
                .bind(child, endpoint, rights, handle);
        }
        Ok(Self {
            terminal,
            default,
            terminal_epoch,
            job_epoch,
            input_lease,
            input,
            output,
        })
    }

    /// # Safety
    /// The caller exclusively owns the unpublished child until successful
    /// publication. Its delegation owner is the client used for preparation.
    pub(crate) unsafe fn publish(
        self,
        parent: &Task,
        child: *mut Task,
        broker: Option<&crate::login::BrokerLaunch>,
    ) -> Result<u64, i64> {
        // SAFETY: caller owns the private child through commit.
        let child_ref = unsafe { &*child };
        let client = child_ref.space.delegation_owner.as_ref().ok_or(-13)?;
        let terminal_id = self.terminal.as_ref().map_or(0, |s| s.instance);
        if broker.map(|broker| &broker.proof).is_some_and(|proof| {
            proof.terminal != terminal_id
                || proof.terminal_epoch != self.terminal_epoch
                || proof.job_epoch != self.job_epoch
        }) {
            return Err(-125);
        }
        let recipient = if broker.is_some() {
            client
        } else {
            &parent.space
        };
        let publication = threads::Publication::new_for(recipient, child_ref, None)?;
        let _route = self
            .terminal
            .as_ref()
            .map(|s| s.state.lock())
            .transpose()
            .map_err(crate::filesystem::errno)?;
        let binding = client.console.lock().map_err(crate::filesystem::errno)?;
        let same_default = match (&self.default, &binding.default) {
            (None, None) => true,
            (Some((before, a)), Some((after, b))) => same(before, after) && a == b,
            _ => false,
        };
        if !same_default {
            return Err(-116);
        }
        if self
            .input_lease
            .as_ref()
            .is_some_and(|lease| !lease.token.live())
        {
            return Err(-125);
        }
        if client.hosted_terminal.load(Ordering::Acquire) != terminal_id {
            return Err(-116);
        }
        if let Some(terminal) = &self.terminal {
            if terminal.status.load(Ordering::Acquire) == CLOSED
                || terminal.verification.load(Ordering::Acquire) != self.terminal_epoch
            {
                return Err(-125);
            }
            terminal.usable()?;
        }
        // SAFETY: private child; terminal and job admission remain checked up
        // to the same runnable publication used by ordinary spawn.
        unsafe { publication.commit_for(parent, recipient, child, Some(self.job_epoch), broker) }
    }
}
/// Return the live hosted terminal's verification generation for this process.
pub(crate) fn terminal_verification(
    process: &Process,
    instance: u64,
    forget: bool,
) -> Result<u64, i64> {
    let terminal = {
        let binding = process.console.lock().map_err(crate::filesystem::errno)?;
        let terminal = binding.terminal();
        if terminal.map_or(0, |session| session.instance) != instance {
            return Err(-116);
        }
        if instance == 0 {
            return if forget { Err(-13) } else { Ok(0) };
        }
        terminal.expect("nonzero hosted terminal instance").clone()
    };
    // Console handoff can take process.console while holding terminal.state.
    // Recheck the published binding without taking the process lock here.
    let _state = terminal.state.lock().map_err(crate::filesystem::errno)?;
    if process.hosted_terminal.load(Ordering::Acquire) != instance {
        return Err(-116);
    }
    if terminal.status.load(Ordering::Acquire) == CLOSED {
        return Err(-125);
    }
    let value = terminal.verification.load(Ordering::Acquire);
    if forget {
        let next = value.checked_add(1).ok_or(-75)?;
        terminal.verification.store(next, Ordering::Release);
        Ok(next)
    } else {
        Ok(value)
    }
}

pub fn legacy_control(t: &Task, op: u64) -> Result<u64, i64> {
    let (e, rights) = t
        .space
        .console
        .lock()
        .map_err(crate::filesystem::errno)?
        .default
        .clone()
        .ok_or(-13)?;
    let right = match op {
        0 => PRESENT,
        1..=3 => QUERY,
        _ => return Err(-95),
    };
    if rights & right == 0 {
        return Err(-13);
    }
    e.present(op)
}
pub fn owner_died(process: &Process) {
    let endpoint = process.console.cleanup().owner.take();
    if let Some(e) = endpoint {
        if let Some(l) = &e.lease {
            l.token.end(REVOKED);
            let pending = l.offer.cleanup().take();
            drop(pending);
        }
        let mut s = e.session.state.cleanup();
        let retired = s.detach(process);
        let affected = e.lease.as_ref().is_some_and(|own| s.contains(own));
        if affected
            && e.session.status.load(Ordering::Acquire) != CLOSED
            && let Err(error) = e.session.recover(&mut s, true)
        {
            crate::log!("CONSOLE recovery failed errno={}\n", error);
        }
        drop(s);
        Member::close_all(retired);
    }
}

pub struct Launch {
    lender: Strong<Endpoint>,
    borrower: Strong<Endpoint>,
    controller: Shared<threads::Object>,
    generation: u64,
    background: bool,
    owned_job: Option<Strong<Job>>,
    pub handle: u64,
}
impl Launch {
    pub fn prepare(
        parent: &Task,
        child: &Process,
        source: u64,
        rights: u64,
        background: bool,
        owned_job: Option<Strong<Job>>,
    ) -> Result<Self, i64> {
        if rights & !RIGHTS != 0 {
            return Err(-22);
        }
        let lender = endpoint(&parent.space, source, TRANSFER | rights)?;
        let s = lender
            .session
            .state
            .lock()
            .map_err(crate::filesystem::errno)?;
        lender.session.usable()?;
        let p = lender.lease.as_ref().ok_or(-13)?;
        if !same(&p.token.leader, &parent.space.life) || !p.token.active() {
            return Err(-13);
        }
        let route_job = owned_job.as_ref().or(p.job.as_ref()).cloned();
        let child_lease = lease(&s, child, Some(p.clone()), route_job)?;
        let borrower = Strong::new(Endpoint {
            session: lender.session.clone(),
            lease: Some(child_lease.clone()),
        })
        .map_err(alloc)?;
        let job_loan = if owned_job.is_some() {
            Some(
                Strong::new(JobLoan {
                    handback: crate::sync::Lock::new(Handback::Pending),
                })
                .map_err(alloc)?,
            )
        } else {
            None
        };
        let controller = Strong::new(Controller {
            session: lender.session.clone(),
            parent: p.clone(),
            child: child_lease,
            recipient: child.life.clone(),
            lender: parent.space.life.clone(),
            job_loan,
            result: Strong::new(OfferResult {
                handle: AtomicU64::new(0),
                open: AtomicBool::new(true),
            })
            .map_err(alloc)?,
        })
        .map_err(alloc)?;
        let handle = threads::install_exact(
            child,
            object(Object::Endpoint(borrower.clone()), ENDPOINT)?,
            rights,
        )?;
        let generation = s.generation;
        drop(s);
        {
            let mut bindings = child.console.lock().map_err(crate::filesystem::errno)?;
            bindings.bind(child, borrower.clone(), rights, handle);
            bindings.owner = Some(borrower.clone());
            child.io_recovery.store(true, Ordering::Release);
        }
        Ok(Self {
            lender,
            borrower,
            controller: object(Object::Controller(controller), CONTROLLER)?,
            generation,
            background,
            owned_job,
            handle,
        })
    }
    /// # Safety
    /// Takes the privately prepared child only on success, like Publication.
    pub unsafe fn publish(self, parent: &Task, child: *mut Task) -> Result<u64, i64> {
        // SAFETY: caller exclusively owns the unpublished child until commit.
        let prepared = unsafe { &*child };
        let session = &self.lender.session;
        // The caller has finished all unique address-space initialization.
        // Fund the list entry before admission and keep it private on rollback.
        let member = if session.output.is_some() || self.owned_job.is_some() {
            let Some(Object::Controller(controller)) = &self.controller.console else {
                unreachable!()
            };
            Some(
                Owned::new(Member {
                    process: prepared.space.clone(),
                    owned_job: self.owned_job,
                    job_loan: controller.job_loan.clone(),
                    next: None,
                })
                .map_err(alloc)?,
            )
        } else {
            None
        };
        let publication =
            threads::Publication::new(parent, prepared, Some(self.controller.clone()))?;
        let mut s = session.state.lock().map_err(crate::filesystem::errno)?;
        session.usable()?;
        let lender = self.lender.lease.as_ref().unwrap();
        if !lender.token.active() || !s.leaf.as_ref().is_some_and(|l| same(l, lender)) {
            return Err(-13);
        }
        if self.generation != s.generation {
            return Err(-16);
        }
        let child_lease = self.borrower.lease.as_ref().unwrap();
        if !self.background {
            session.activate(&mut s, lender, child_lease)?;
        }
        // SAFETY: all backing is funded. Session serialization preserves the
        // selected lease until the scheduler transaction publishes the child.
        let result = unsafe { publication.commit(parent, child, None) };
        if result.is_err() && !self.background {
            child_lease.token.end(REVOKED);
            session.recover(&mut s, true)?;
        } else if result.is_ok()
            && let Some(mut member) = member
        {
            member.next = s.members.take();
            s.members = Some(member);
        }
        result
    }
}

pub fn bind_grant(child: &Process, handle: u64, rights: u64) -> Result<(), i64> {
    let e = endpoint(child, handle, 0)?;
    let mut bindings = child.console.lock().map_err(crate::filesystem::errno)?;
    bindings.bind(child, e, rights, handle);
    Ok(())
}
pub fn validate_grant(object: &threads::Object, rights: u64) -> Result<(), i64> {
    match &object.console {
        Some(Object::Endpoint(e)) => {
            if e.session.status.load(Ordering::Acquire) == CLOSED {
                return Err(-13);
            }
            if rights & (READ | INDICATORS | TRANSFER) != 0
                && e.lease.as_ref().is_none_or(|l| !l.token.live())
            {
                return Err(-13);
            }
            Ok(())
        }
        Some(Object::Control(s))
            if s.output.is_none() && s.status.load(Ordering::Acquire) != CLOSED =>
        {
            Ok(())
        }
        _ => Err(-13),
    }
}
impl Controller {
    fn close(&self) {
        let mut pending = self.child.offer.cleanup();
        self.result.open.store(false, Ordering::Release);
        let old = if pending
            .as_ref()
            .is_some_and(|o| same(&o.result, &self.result))
        {
            pending.take()
        } else {
            None
        };
        drop(pending);
        drop(old);
    }
}
pub fn is_virtual_control(object: &threads::Object) -> bool {
    matches!(&object.console, Some(Object::Control(s)) if s.output.is_some())
}

pub fn closed(object: &threads::Object) {
    match &object.console {
        Some(Object::Controller(c)) => c.close(),
        Some(Object::Control(s)) if s.output.is_some() => {
            let _ = s.close_virtual();
        }
        _ => {}
    }
}
fn result() -> Result<Strong<OfferResult>, i64> {
    Strong::new(OfferResult {
        handle: AtomicU64::new(0),
        open: AtomicBool::new(true),
    })
    .map_err(alloc)
}
#[cfg(feature = "console-tests")]
pub(crate) fn activation_generation(t: &Task, handle: u64) -> Result<u64, i64> {
    let endpoint = endpoint(&t.space, handle, QUERY)?;
    Ok(endpoint.session.state.cleanup().generation)
}
#[cfg(feature = "console-tests")]
pub(crate) fn test_authority(t: &Task, handle: u64, control: bool) -> Result<u64, i64> {
    let e = endpoint(&t.space, handle, QUERY)?;
    let o = if control {
        object(Object::Control(e.session.clone()), CONTROL)?
    } else {
        object(Object::Endpoint(e), ENDPOINT)?
    };
    threads::install_exact(&t.space, o, if control { 1 } else { RIGHTS })
}
#[cfg(feature = "console-tests")]
pub(crate) fn test_session(t: &Task, handle: u64) -> Result<u64, i64> {
    let e = endpoint(&t.space, handle, QUERY)?;
    let source = e.session.state.lock().map_err(crate::filesystem::errno)?;
    let session = Strong::new(Session {
        instance: 0,
        verification: AtomicU64::new(0),
        state: Sleeping::new(State {
            seat: source.seat.clone(),
            leaf: None,
            generation: 1,
            selected: true,
            domain: source.domain.clone(),
            virtual_console: None,
            members: None,
        }),
        status: AtomicU8::new(READY),
        output: None,
    })
    .map_err(alloc)?;
    threads::install_exact(&t.space, object(Object::Control(session), CONTROL)?, 1)
}
pub fn bootstrap(process: &Process) -> Result<u64, gultall_core::Error> {
    let session = Strong::new(Session {
        instance: 0,
        verification: AtomicU64::new(0),
        state: Sleeping::new(State {
            seat: None,
            leaf: None,
            generation: 1,
            selected: true,
            domain: None,
            virtual_console: None,
            members: None,
        }),
        status: AtomicU8::new(READY),
        output: None,
    })?;
    let output = Strong::new(Endpoint {
        session: session.clone(),
        lease: None,
    })?;
    let rights = WRITE | QUERY | PRESENT | DELEGATE;
    let handle = threads::install(
        process,
        object(Object::Endpoint(output.clone()), ENDPOINT)
            .map_err(|_| gultall_core::Error::Exhausted)?,
        rights,
    )?;
    process
        .console
        .cleanup()
        .bind(process, output, rights, handle);
    let o =
        object(Object::Control(session), CONTROL).map_err(|_| gultall_core::Error::Exhausted)?;
    let control = threads::install(process, o, 1 | DELEGATE)?;
    process.console.cleanup().bootstrap_control = control;
    Ok(control)
}

fn paste_words<const N: usize>(t: &Task, address: u64) -> Result<[u64; N], i64> {
    let mut words = [0u64; N];
    // SAFETY: private integer storage is writable and valid for every bit pattern.
    let bytes = unsafe { core::slice::from_raw_parts_mut(words.as_mut_ptr().cast(), N * 8) };
    paste_copy(t, address, bytes)?;
    if words[0] != N as u64 * 8 || words[1] != 1 {
        return Err(-22);
    }
    Ok(words)
}

fn paste_copy(t: &Task, address: u64, bytes: &mut [u8]) -> Result<(), i64> {
    // SAFETY: the continuation pins the current task and the destination is private.
    unsafe {
        t.space.copy_user(address, bytes).map_err(|error| {
            if error == gultall_core::Error::Exhausted {
                -12
            } else {
                -14
            }
        })
    }
}

fn host_paste(t: &Task, operation: u64, handle: u64, argument: u64) -> Result<u64, i64> {
    let object = threads::lookup(&t.space, handle, CONTROL, 1)?;
    let Some(Object::Control(session)) = &object.console else {
        unreachable!()
    };
    if session.output.is_none() {
        return Err(-95);
    }
    let begin = if operation == 40 {
        Some(paste_words::<5>(t, argument)?)
    } else {
        None
    };
    let mut payload = [0; crate::seat::PASTE_CHUNK_BYTES];
    let append = if operation == 41 {
        let [_, _, sequence, offset, address, length] = paste_words::<6>(t, argument)?;
        if !(1..=payload.len() as u64).contains(&length) {
            return Err(-22);
        }
        let bytes = &mut payload[..length as usize];
        paste_copy(t, address, bytes)?;
        Some((
            sequence,
            offset,
            core::str::from_utf8(bytes).map_err(|_| -22)?,
        ))
    } else {
        None
    };
    let state = session.state.lock().map_err(crate::filesystem::errno)?;
    session.usable()?;
    let backend = state.virtual_console.as_ref().ok_or(-95)?;
    let lease = state
        .leaf
        .as_ref()
        .filter(|lease| lease.token.active())
        .ok_or(-13)?;
    let reader = lease.reader.as_ref().unwrap();
    if let Some([_, _, route, total, flags]) = begin {
        if total == 0 || flags > 1 {
            return Err(-22);
        }
        return reader.paste_begin(&lease.token, backend.keyboard.id, route, total, flags == 1);
    }
    if let Some((sequence, offset, text)) = append {
        // Parking under the session mutex would obstruct the foreground route
        // change that must cancel a stalled transfer.
        let reader = reader.clone();
        let token = lease.token.clone();
        drop(state);
        return reader.paste_append(&token, sequence, offset, text);
    }
    match operation {
        39 if argument == 0 => reader.paste_route(&lease.token),
        42 | 43 => reader.paste_end(&lease.token, argument, operation == 43),
        _ => Err(-22),
    }
}

/// Fixed 64-byte descriptor: size, version, operation, handle, argument, rights,
/// reserved[2]. All operations return scalar results; no fallible output copy
/// follows an ownership transition.
pub fn control(t: &Task, address: u64) -> Result<u64, i64> {
    let mut d = [0u64; 8];
    // SAFETY: every bit pattern is valid integer storage; private snapshot.
    let bytes = unsafe { core::slice::from_raw_parts_mut(d.as_mut_ptr().cast(), 64) };
    // SAFETY: private bounded descriptor, caller process pinned by continuation.
    unsafe {
        t.space.copy_user(address, bytes).map_err(|e| {
            if e == gultall_core::Error::Exhausted {
                -12
            } else {
                -14
            }
        })?;
    }
    if d[0] != 64 || d[6] != 0 || d[7] != 0 {
        return Err(-22);
    }
    if d[1] != 1 {
        return Err(-95);
    }
    match d[2] {
        39..=43 if d[5] == 0 => host_paste(t, d[2], d[3], d[4]),
        39..=43 => Err(-22),
        24 => {
            if d[3] != 0 || d[5] & !FEATURE_ANSI != 0 {
                return Err(-22);
            }
            let (columns, rows) = Backend::geometry(d[4])?;
            let (seat, keyboard) = crate::seat::Owner::virtual_keyboard()?;
            let output = Output::new()?;
            let instance = HOSTED_CONSOLES
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
                .map_err(|_| -75)?;
            let session = Strong::new(Session {
                instance,
                verification: AtomicU64::new(1),
                state: Sleeping::new(State {
                    seat: Some(seat),
                    leaf: None,
                    generation: 1,
                    selected: true,
                    domain: None,
                    virtual_console: Some(Backend {
                        keyboard,
                        columns,
                        rows,
                        features: d[5],
                        lock_flags: 0,
                    }),
                    members: None,
                }),
                status: AtomicU8::new(READY),
                output: Some(output),
            })
            .map_err(alloc)?;
            let control = object(Object::Control(session), CONTROL)?;
            let handle = threads::PreparedHandle::new(&t.space, control, 1)?;
            handle.commit(t, || t.space.io_recovery.store(true, Ordering::Release))
        }
        1 | 2 | 8 | 9 | 20..=22 | 25..=29 | 35 => {
            let o = threads::lookup(&t.space, d[3], CONTROL, 1)?;
            let Some(Object::Control(session)) = &o.console else {
                unreachable!()
            };
            if let Some(output) = &session.output {
                match d[2] {
                    1 | 21 | 22 => return Err(-95),
                    9 | 28 | 29 => {
                        if d[5] != 0 || (d[2] != 28 && d[4] != 0) {
                            return Err(-22);
                        }
                        return match d[2] {
                            9 => session.close_virtual(),
                            28 => output.drain(t, d[4]),
                            _ => output.wait(),
                        };
                    }
                    _ => {}
                }
            }
            let mut s = session.state.lock().map_err(crate::filesystem::errno)?;
            if session.status.load(Ordering::Acquire) == CLOSED {
                return Err(-13);
            }
            match d[2] {
                25..=27 | 35 => {
                    if d[5] != 0 || (d[2] == 27 && d[4] != 0) {
                        return Err(-22);
                    }
                    let backend = s.virtual_console.as_mut().ok_or(-95)?;
                    match d[2] {
                        25 => backend.resize(d[4])?,
                        26 => backend.key(d[4])?,
                        27 => backend.reset_keys()?,
                        35 => backend.set_locks(d[4])?,
                        _ => unreachable!(),
                    }
                    Ok(0)
                }
                28 | 29 => Err(-95),
                1 => {
                    if d[5] != 0 {
                        return Err(-22);
                    }
                    if s.leaf.is_some() {
                        return Err(-16);
                    }
                    let o = threads::lookup(&t.space, d[4], 9, 1)?;
                    let Some(crate::seat::Object::Control(owner)) = &o.seat else {
                        unreachable!()
                    };
                    if o.authority.as_ref().is_none_or(|a| !a.active()) {
                        return Err(-13);
                    }
                    s.domain = o.authority.clone();
                    s.seat = Some(owner.clone());
                    Ok(0)
                }
                2 => {
                    if d[4] != 0
                        || d[5] & !RIGHTS != 0
                        || (session.output.is_some() && d[5] & DELEGATE != 0)
                    {
                        return Err(-22);
                    }
                    if s.leaf.as_ref().is_some_and(|l| l.token.live()) {
                        return Err(-16);
                    }
                    let mut bindings = t.space.console.lock().map_err(crate::filesystem::errno)?;
                    let l = lease(&s, &t.space, None, None)?;
                    let e = Strong::new(Endpoint {
                        session: session.clone(),
                        lease: Some(l.clone()),
                    })
                    .map_err(alloc)?;
                    let o = object(Object::Endpoint(e.clone()), ENDPOINT)?;
                    let handle = threads::PreparedHandle::new(&t.space, o, d[5])?;
                    s.leaf = Some(l.clone());
                    session.recover(&mut s, false)?;
                    let mut previous = None;
                    let published = handle.commit(t, || {
                        if session.output.is_none() {
                            previous = bindings.owner.replace(e);
                            t.space.io_recovery.store(true, Ordering::Release);
                        }
                    });
                    drop(bindings);
                    drop(previous);
                    if published.is_err() {
                        l.token.end(REVOKED);
                        session.recover(&mut s, false)?;
                    }
                    published
                }
                8 => {
                    if d[4] != 0 || d[5] != 0 {
                        return Err(-22);
                    }
                    session.recover(&mut s, false).map(|()| 0)
                }
                9 => {
                    if d[4] != 0 || d[5] != 0 {
                        return Err(-22);
                    }
                    session.status.store(CLOSED, Ordering::Release);
                    let mut at = s.leaf.as_deref();
                    while let Some(l) = at {
                        l.token.end(REVOKED);
                        at = l.parent.as_deref();
                    }
                    let route = s
                        .leaf
                        .as_ref()
                        .map_or(Ok(()), |leaf| leaf.route(false, false, true));
                    let members = s.members.take();
                    drop(s);
                    Member::close_all(members);
                    route?;
                    Ok(0)
                }
                20 => {
                    if d[5] != 0 {
                        return Err(-22);
                    }
                    let e = endpoint(&t.space, d[4], 0)?;
                    if !same(&e.session, session) {
                        return Err(-13);
                    }
                    let l = e.lease.as_ref().ok_or(-13)?;
                    if l.token.state.load(Ordering::Acquire) >= RELEASED {
                        return Ok(0);
                    }
                    l.token.end(REVOKED);
                    if s.contains(l) {
                        session.recover(&mut s, true)?;
                    }
                    Ok(0)
                }
                21 | 22 => {
                    if d[4] != 0 || d[5] != 0 {
                        return Err(-22);
                    }
                    s.selected = d[2] == 22;
                    session.recover(&mut s, false).map(|()| 0)
                }
                _ => unreachable!(),
            }
        }
        30 => {
            if d[4] != 0 || d[5] != 0 {
                return Err(-22);
            }
            let e = endpoint(&t.space, d[3], READ)?;
            let state = e.session.state.lock().map_err(crate::filesystem::errno)?;
            let lease = e.input()?;
            if !(same(&lease.token.leader, &t.space.life)
                || lease
                    .job
                    .as_ref()
                    .is_some_and(|job| job.terminal_peer(&t.space)))
                || !state
                    .leaf
                    .as_ref()
                    .is_some_and(|leaf| same(&leaf.token, &lease.token))
            {
                return Err(-13);
            }
            if !lease.isolated.load(Ordering::Acquire) {
                lease.route(true, true, true)?;
                lease.isolated.store(true, Ordering::Release);
            }
            Ok(0)
        }
        38 if [d[3], d[4], d[5]] == [0; 3] => {
            let output = crate::streams::console_output(&t.space)?;
            let job = t.space.job.as_ref().ok_or(-13)?;
            let session = &output.session;
            let state = session.state.lock().map_err(crate::filesystem::errno)?;
            session.usable()?;
            let active = state
                .leaf
                .as_ref()
                .filter(|lease| {
                    lease.token.active()
                        && lease
                            .job
                            .as_ref()
                            .is_some_and(|route| same(route, job) && route.terminal_peer(&t.space))
                })
                .ok_or(-13)?;
            let borrow = Strong::new(Endpoint {
                session: session.clone(),
                lease: Some(active.clone()),
            })
            .map_err(alloc)?;
            drop(state);
            threads::install_exact(
                &t.space,
                object(Object::Endpoint(borrow), ENDPOINT)?,
                READ | WRITE | QUERY,
            )
        }
        38 => Err(-22),
        31 => {
            if d[4] != 0 || d[5] != 0 {
                return Err(-22);
            }
            let o = threads::lookup(&t.space, d[3], CONTROLLER, 1)?;
            let Some(Object::Controller(controller)) = &o.console else {
                unreachable!()
            };
            if !same(&controller.lender, &t.space.life) {
                return Err(-13);
            }
            Ok(u64::from(controller.child.isolated.load(Ordering::Acquire)))
        }
        37 => {
            if d[4] != 0 || d[5] != 0 {
                return Err(-22);
            }
            let endpoint = endpoint(&t.space, d[3], READ)?;
            let lease = endpoint.lease.as_ref().ok_or(-13)?;
            let rights = threads::describe(&t.space, d[3])?.rights;
            Ok(u64::from(
                rights & TRANSFER != 0 && same(&lease.token.leader, &t.space.life),
            ))
        }
        3 => {
            if d[4] != 0 || d[5] != 0 {
                return Err(-22);
            }
            let rights = threads::describe(&t.space, d[3])?.rights;
            let e = endpoint(&t.space, d[3], WRITE)?;
            e.session.usable()?;
            let mut bindings = t.space.console.lock().map_err(crate::filesystem::errno)?;
            bindings.bind(&t.space, e, rights, d[3]);
            Ok(0)
        }
        4 | 5 | 18 | 19 => {
            if d[4] != 0 || d[5] != 0 {
                return Err(-22);
            }
            let e = endpoint(&t.space, d[3], if d[2] != 4 { QUERY } else { 0 })?;
            if d[2] == 18 {
                return Ok(e.session.status.load(Ordering::Acquire) as u64);
            }
            let l = e.lease.as_ref().ok_or(-13)?;
            if d[2] == 19 {
                return Ok(l.token.id);
            }
            if d[2] == 5 {
                let state = l.token.state.load(Ordering::Acquire);
                return Ok(if state < RELEASED && !l.token.live() {
                    REVOKED
                } else {
                    state
                } as u64);
            }
            if !same(&l.token.leader, &t.space.life) {
                return Err(-13);
            }
            let mut s = e.session.state.lock().map_err(crate::filesystem::errno)?;
            if e.session.status.load(Ordering::Acquire) == CLOSED {
                return Err(-13);
            }
            if l.token.state.load(Ordering::Acquire) < RELEASED && !l.token.live() {
                l.token.end(REVOKED);
                return Err(-13);
            }
            match l.token.state.load(Ordering::Acquire) {
                RELEASED => return Ok(0),
                REVOKED => return Err(-13),
                _ => {}
            }
            l.token.end(RELEASED);
            if s.contains(l) {
                e.session.recover(&mut s, true)?;
            }
            Ok(0)
        }
        7 => {
            let o = threads::lookup(&t.space, d[3], CONTROLLER, 1)?;
            let Some(Object::Controller(c)) = &o.console else {
                unreachable!()
            };
            if d[5] != 0 {
                return Err(-22);
            }
            if !same(&c.lender, &t.space.life) {
                return Err(-13);
            }
            let e = endpoint(&t.space, d[4], TRANSFER)?;
            if !e.lease.as_ref().is_some_and(|p| same(p, &c.parent))
                || !same(&e.session, &c.session)
            {
                return Err(-13);
            }
            let mut s = c.session.state.lock().map_err(crate::filesystem::errno)?;
            if !c.parent.token.live() || c.session.status.load(Ordering::Acquire) == CLOSED {
                return Err(-13);
            }
            if c.child.token.state.load(Ordering::Acquire) >= RELEASED {
                return Ok(0);
            }
            c.child.token.end(REVOKED);
            if s.contains(&c.child) {
                c.session.recover(&mut s, true)?;
            }
            Ok(0)
        }
        32..=34 => {
            if d[4] != 0 || d[5] != 0 {
                return Err(-22);
            }
            let o = threads::lookup(&t.space, d[3], CONTROLLER, 1)?;
            let Some(Object::Controller(c)) = &o.console else {
                unreachable!()
            };
            let Some(loan) = &c.job_loan else {
                return Err(-13);
            };
            if !same(&c.lender, &t.space.life) {
                return Err(-13);
            }
            let job = c.child.job.as_ref().unwrap();
            if d[2] == 33 {
                if !job.wait_stop(t)? {
                    return Ok(1);
                }
                let mut state = c.session.state.lock().map_err(crate::filesystem::errno)?;
                if job.terminal_cause().is_some() || !c.recipient.0.load(Ordering::Acquire) {
                    return Ok(1);
                }
                c.session.usable()?;
                if !job.quiescent_stop() {
                    return Err(-11);
                }
                if matches!(*loan.handback.lock(), Handback::Pending) {
                    let handback = c.session.stop_loan(&mut state, c, job)?;
                    *loan.handback.lock() = handback;
                }
                return Ok(0);
            }
            let mut state = c.session.state.lock().map_err(crate::filesystem::errno)?;
            c.session.usable()?;
            if !c.parent.token.active() || !state.leaf.as_ref().is_some_and(|l| same(l, &c.parent))
            {
                return Err(-13);
            }
            if !c.recipient.0.load(Ordering::Acquire) || job.terminal_cause().is_some() {
                return Ok(1);
            }
            if d[2] == 34 {
                if matches!(*loan.handback.lock(), Handback::Pending) || !job.quiescent_stop() {
                    return Err(-16);
                }
                job.resume();
                return Ok(0);
            }
            let mut leaf = match &*loan.handback.lock() {
                Handback::Pending => c.child.clone(),
                Handback::Released => return Err(-13),
                Handback::Suspended(leaf) => leaf.clone(),
            };
            loop {
                if same(&leaf, &c.parent) {
                    return Err(-13);
                }
                if leaf.token.state.load(Ordering::Acquire) == SUSPENDED && leaf.token.live() {
                    break;
                }
                leaf = leaf.parent.as_ref().ok_or(-13)?.clone();
            }
            c.session
                .activate_job(&mut state, &c.parent, &leaf, Some(job))?;
            let handback = core::mem::take(&mut *loan.handback.lock());
            drop(handback);
            Ok(0)
        }
        10 | 12 | 13 => {
            let controller_object = threads::lookup(&t.space, d[3], CONTROLLER, 1)?;
            let Some(Object::Controller(c)) = &controller_object.console else {
                unreachable!()
            };
            if !same(&c.lender, &t.space.life) {
                return Err(-13);
            }
            let mut state = c.session.state.lock().map_err(crate::filesystem::errno)?;
            if d[2] == 12 {
                if d[4] != 0 || d[5] != 0 {
                    return Err(-22);
                }
                let handle = c.result.handle.load(Ordering::Acquire);
                return if handle != 0 { Ok(handle) } else { Err(-11) };
            }
            if d[2] == 13 {
                if d[4] != 0 || d[5] != 0 {
                    return Err(-22);
                }
                let mut pending = c.child.offer.lock().map_err(crate::filesystem::errno)?;
                let old = if pending.as_ref().is_some_and(|o| same(&o.result, &c.result)) {
                    pending.take()
                } else {
                    None
                };
                drop(pending);
                drop(old);
                return Ok(0);
            }
            if c.session.output.is_some() {
                return Err(-95);
            }
            if d[5] & !RIGHTS != 0 {
                return Err(-22);
            }
            let lender = endpoint(&t.space, d[4], TRANSFER | d[5])?;
            if !same(&lender.session, &c.session)
                || !lender.lease.as_ref().is_some_and(|l| same(l, &c.parent))
            {
                return Err(-13);
            }
            c.session.usable()?;
            if !c.parent.token.active()
                || !c.recipient.0.load(Ordering::Acquire)
                || !c.result.open.load(Ordering::Acquire)
            {
                return Err(-13);
            }
            if c.child.token.live() || state.recipient_has_live_lease(&c.recipient) {
                return Err(-16);
            }
            let mut pending = c.child.offer.lock().map_err(crate::filesystem::errno)?;
            if pending.as_ref().is_some_and(|o| {
                o.generation == state.generation && o.endpoint.lease.as_ref().unwrap().token.live()
            }) {
                return Err(-16);
            }
            let stale = pending.take();
            drop(stale);
            let child = lease_for(
                &state,
                c.recipient.clone(),
                Some(c.parent.clone()),
                None,
                c.child.job.clone(),
            )?;
            let e = Strong::new(Endpoint {
                session: c.session.clone(),
                lease: Some(child.clone()),
            })
            .map_err(alloc)?;
            let controller = Strong::new(Controller {
                session: c.session.clone(),
                parent: c.parent.clone(),
                child,
                job_loan: c.job_loan.clone(),
                recipient: c.recipient.clone(),
                lender: c.lender.clone(),
                result: result()?,
            })
            .map_err(alloc)?;
            let returned = threads::ReturnSlot::new(
                &t.space,
                object(Object::Controller(controller), CONTROLLER)?,
                1,
            )?;
            let registration = OfferRegistration::new(&c.recipient, c.child.clone())?;
            let offer = crate::heap::Owned::new(Offer {
                registration,
                endpoint: e,
                result: c.result.clone(),
                returned,
                generation: state.generation,
                rights: d[5],
                job_loan: c.job_loan.clone(),
            })
            .map_err(alloc)?;
            c.result.handle.store(0, Ordering::Release);
            *pending = Some(offer);
            // No input transition occurs until the recipient accepts.
            let _ = &mut state;
            Ok(0)
        }
        11 | 23 => {
            if d[4] != 0 || d[5] != 0 {
                return Err(-22);
            }
            let old = endpoint(&t.space, d[3], 0)?;
            let prior = old.lease.as_ref().ok_or(-13)?;
            if !same(&prior.token.leader, &t.space.life) {
                return Err(-13);
            }
            let mut state = old.session.state.lock().map_err(crate::filesystem::errno)?;
            if prior.token.live() {
                return Err(-16);
            }
            let mut pending = prior.offer.lock().map_err(crate::filesystem::errno)?;
            let mut offer = pending.take().ok_or(-11)?;
            if d[2] == 23 {
                drop(pending);
                drop(offer);
                return Ok(0);
            }
            if !offer.result.open.load(Ordering::Acquire)
                || offer.generation != state.generation
                || !offer.endpoint.lease.as_ref().unwrap().token.live()
            {
                return Err(-13);
            }
            let source = offer
                .endpoint
                .lease
                .as_ref()
                .unwrap()
                .parent
                .as_ref()
                .unwrap();
            if !source.token.active() || !state.leaf.as_ref().is_some_and(|p| same(p, source)) {
                return Err(-13);
            }
            old.session.usable()?;
            if state.recipient_has_live_lease(&t.space.life) {
                return Err(-16);
            }
            let handle = threads::PreparedHandle::new(
                &t.space,
                object(Object::Endpoint(offer.endpoint.clone()), ENDPOINT)?,
                offer.rights,
            )?;
            let mut bindings = t.space.console.lock().map_err(crate::filesystem::errno)?;
            state.next()?;
            old.session.status.store(TRANSITIONING, Ordering::Release);
            source.token.state.store(SUSPENDED, Ordering::Release);
            source.route(false, false, true)?;
            source.token.notify();
            if let Err(e) = crate::framebuffer::recover_terminal() {
                old.session.status.store(RECOVERY_FAILED, Ordering::Release);
                return Err(e);
            }
            let replacement = offer.endpoint.lease.as_ref().unwrap().clone();
            replacement.route(true, true, true)?;
            let mut previous = None;
            let offer_result = offer.result.clone();
            let accepted = handle.commit_checked(
                t,
                || {
                    if !replacement.token.live() || !offer_result.open.load(Ordering::Acquire) {
                        Err(-13)
                    } else {
                        Ok(())
                    }
                },
                || {
                    previous = bindings.owner.replace(offer.endpoint.clone());
                    replacement.token.state.store(ACTIVE, Ordering::Release);
                    state.leaf = Some(replacement.clone());
                    offer.returned.publish();
                    offer
                        .result
                        .handle
                        .store(offer.returned.id, Ordering::Release);
                    old.session.status.store(READY, Ordering::Release);
                },
            );
            drop(bindings);
            drop(previous);
            drop(pending);
            if accepted.is_err() {
                replacement.route(false, false, true)?;
                old.session.recover(&mut state, false)?;
            } else if let Some(loan) = &offer.job_loan {
                // Acceptance installs a new branch. Any retained handback
                // belongs to the previous loan and must not mask a new stop.
                let handback = core::mem::take(&mut *loan.handback.lock());
                drop(handback);
            }
            accepted
        }
        16 => {
            if d[4] != 0 || d[5] != 0 {
                return Err(-22);
            }
            let o = threads::lookup(&t.space, d[3], 14, 1)?;
            let a = o.authority.as_ref().ok_or(-13)?;
            if !a
                .parent
                .as_ref()
                .is_some_and(|p| same(&p.leader, &t.space.life))
            {
                return Err(-13);
            }
            a.end(REVOKED);
            Ok(0)
        }
        17 => {
            if d[5] != 0 {
                return Err(-22);
            }
            let completion = threads::lookup(&t.space, d[3], crate::process::COMPLETION, 1)?;
            let a = completion.authority.as_ref().ok_or(-2)?;
            let source = threads::lookup(&t.space, d[4], 8, 8)?;
            if !a.parent.as_ref().is_some_and(|p| {
                source.authority.as_ref().is_some_and(|s| same(s, p))
                    && same(&p.leader, &t.space.life)
                    && p.active()
            }) {
                return Err(-13);
            }
            let mut o = threads::Object::new(14, a.id).map_err(alloc)?;
            o.authority = Some(a.clone());
            threads::install_exact(&t.space, o, 1)
        }
        14 => {
            if d[3] != 0 || d[4] != 0 || d[5] != 0 {
                return Err(-22);
            }
            let bindings = t.space.console.lock().map_err(crate::filesystem::errno)?;
            if bindings.default.is_none() {
                return Err(-13);
            }
            Ok(bindings.default_handle)
        }
        6 => {
            let o = threads::lookup(&t.space, d[3], crate::process::COMPLETION, 1)?;
            if d[4] != 0 || d[5] != 0 {
                return Err(-22);
            }
            if o.loan_controller == 0 {
                return Err(-2);
            }
            Ok(o.loan_controller)
        }
        _ => Err(-95),
    }
}
