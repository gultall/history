//! Private handoff between one desktop generation and init. The verifier and
//! credential channels belong to a fresh greeter on each lock.

use super::{
    Boot, Handle, Result, abi, desktop,
    devices::{self, Devices},
    greeter::{Greeter, Progress, Prompt},
    login::{self, Active},
    p, runas_prompt,
    supervisor::{self, RequestServices},
};
use core::{
    marker::PhantomData,
    mem::size_of,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};

const GREETER_ATTEMPTS: usize = 3;
const RETRY_DELAY: u64 = 100_000_000;

struct Work<'a> {
    boot: &'a Boot,
    devices: &'a Devices,
    greeter: RequestServices<'a>,
    session: u64,
    owner: [u8; 16],
    requests: u64,
    replies: u64,
    conceal: u64,
    broker: Option<[u64; 2]>,
    administrator: Option<u64>,
    input_domain: AtomicU64,
    active: AtomicBool,
}

enum PromptRoute {
    Runas { carrier: Handle, reply: u64 },
    Administrator { operation: u8, reply: Handle },
}

impl PromptRoute {
    fn reply(&self, request: &runas_prompt::Request, result: Result<u64>, rejected: u64) {
        let handle = match self {
            Self::Runas { reply, .. } => *reply,
            Self::Administrator { reply, .. } => reply.0,
        };
        let _ = desktop::send(
            handle,
            &runas_prompt::reply(request.id, result, rejected),
            None,
        );
    }

    fn brokered(&self) -> bool {
        matches!(self, Self::Runas { .. })
    }
}

impl Work<'_> {
    fn route_desktop(&self, suspended: bool) -> Result<()> {
        let domain = self.input_domain.load(Ordering::Acquire);
        match abi::seat(
            p::SEAT_ROUTE_DOMAIN,
            self.devices.seat.0,
            domain,
            u64::from(suspended),
        ) {
            1 => Ok(()),
            error if error < 0 => Err(error),
            _ => Err(-5),
        }
    }

    fn lock_once(&self, request: u8) -> Result<(bool, Option<u64>)> {
        let display = abi::open(
            &self.devices.graphics_path,
            0,
            desktop::DISPLAY_RIGHTS,
            None,
        )?;
        let seat = devices::subscribe(&self.devices.seat, desktop::GREETER_SEAT_RIGHTS)?;
        let mut greeter = Greeter::unlock(
            self.greeter,
            display,
            seat,
            self.boot.manager.0,
            self.session,
            self.owner,
            request,
        )?;
        loop {
            if !self.active.load(Ordering::Acquire) {
                greeter.retire(None);
            }
            let now = p::monotonic_time();
            let wait = match greeter.tick(now) {
                Ok(Progress::Finished { account, restart }) => {
                    return Ok((account.is_some(), restart));
                }
                Ok(Progress::Waiting(until)) => desktop::sleep_until(until),
                Err(error) => Err(error),
            };
            if let Err(error) = wait {
                greeter.retire(None);
                super::diag(format_args!("init: lock supervision errno={error}"));
                let _ = desktop::sleep(desktop::TICK);
            }
        }
    }

    fn lock(&self, request: u8) -> Result<()> {
        for attempt in 0..GREETER_ATTEMPTS {
            if !self.active.load(Ordering::Acquire) {
                return Err(-125);
            }
            let restart = match self.lock_once(request) {
                Ok((true, _)) => return Ok(()),
                Ok((false, restart)) => restart,
                Err(error) => {
                    super::diag(format_args!("init: lock greeter unavailable errno={error}"));
                    supervisor::restart_delay(self.greeter.program, p::monotonic_time())
                }
            };
            if attempt + 1 < GREETER_ATTEMPTS {
                let when =
                    restart.unwrap_or_else(|| p::monotonic_time().saturating_add(RETRY_DELAY));
                Self::wait_retry(when, || {
                    self.active
                        .load(Ordering::Acquire)
                        .then_some(())
                        .ok_or(-125)
                })?;
            }
        }
        Err(-125)
    }

    // The caller checks its request before every sleep and again before
    // relaunch, so cancellation can interrupt even a long configured delay.
    fn wait_retry(when: u64, mut check: impl FnMut() -> Result<()>) -> Result<()> {
        loop {
            check()?;
            let now = p::monotonic_time();
            if now >= when {
                return Ok(());
            }
            desktop::sleep_until(when.min(now.saturating_add(desktop::TICK)))?;
        }
    }

    fn live_prompt(&self, request: &runas_prompt::Request, route: &PromptRoute) -> Result<()> {
        if !self.active.load(Ordering::Acquire) {
            return Err(-125);
        }
        if p::monotonic_time() >= request.deadline {
            return Err(-110);
        }
        let context = p::runas_launch_context(self.session, &request.sender)?;
        if context != request.context
            || route.brokered()
                && p::runas_policy_update(p::RUNAS_POLICY_GENERATION, 0) != request.policy as i64
        {
            return Err(-125);
        }
        Ok(())
    }

    fn preempt(&self) -> Result<bool> {
        let mut request = [0];
        match desktop::try_receive(self.requests, &mut request, false) {
            Ok((1, _)) if request[0] == desktop::PREEMPT_AUTHORIZATION_REQUEST => {
                super::status(login::control(p::LOGIN_SUSPEND_VERIFICATION, self.session))?;
                Ok(true)
            }
            Err(-11) => Ok(false),
            Err(error) => Err(error),
            _ => Err(-74),
        }
    }

    fn prompt(
        &self,
        request: &runas_prompt::Request,
        route: &PromptRoute,
        locked: &mut bool,
        rejected: &mut u64,
    ) -> Result<u64> {
        self.live_prompt(request, route)?;
        let mapping;
        let program = match route {
            PromptRoute::Administrator { operation, .. } => {
                super::account_admin::prompt_action(*operation).ok_or(-22)?
            }
            PromptRoute::Runas { carrier, .. } => {
                let length = usize::try_from(request.path_bytes).map_err(|_| -75)?;
                if length == 0 {
                    return Err(-22);
                }
                mapping = desktop::Mapping::new(length)?;
                // SAFETY: this owned mapping has at least length resident, writable bytes.
                let path = unsafe { core::slice::from_raw_parts_mut(mapping.ptr.as_ptr(), length) };
                if desktop::try_receive(carrier.0, path, false)?.0 != length
                    || !path.starts_with(b"/")
                    || path.contains(&0)
                {
                    return Err(-74);
                }
                path
            }
        };
        let store = login::Store::load()?;
        let caller = store
            .find(|entry| entry.uuid == request.sender.effective && entry.enabled)
            .ok_or(-13)?;
        let target = store
            .find(|entry| entry.uuid == request.target)
            .ok_or(-13)?;
        let prompt = Prompt {
            caller: caller.uuid,
            caller_name: caller.name,
            target_name: target.name,
            program,
            action: !route.brokered(),
        };
        loop {
            self.check_prompt(request, route, locked)?;
            let attempt = self.prompt_attempt(request, route, prompt, locked, rejected);
            let restart = match attempt {
                Ok((Some(comparison), _)) => return Ok(comparison),
                Ok((None, Some(when))) => when,
                Ok((None, None)) => return Err(-125),
                Err(error) => {
                    self.check_prompt(request, route, locked)?;
                    supervisor::restart_delay(self.greeter.program, p::monotonic_time())
                        .ok_or(error)?
                }
            };
            Self::wait_retry(restart, || self.check_prompt(request, route, locked))?;
        }
    }

    fn check_prompt(
        &self,
        request: &runas_prompt::Request,
        route: &PromptRoute,
        locked: &mut bool,
    ) -> Result<()> {
        if !*locked && self.preempt()? {
            *locked = true;
        }
        if *locked {
            return Err(-125);
        }
        self.live_prompt(request, route)
    }

    fn prompt_attempt(
        &self,
        request: &runas_prompt::Request,
        route: &PromptRoute,
        prompt: Prompt<'_>,
        locked: &mut bool,
        rejected: &mut u64,
    ) -> Result<(Option<u64>, Option<u64>)> {
        let display = abi::open(
            &self.devices.graphics_path,
            0,
            desktop::DISPLAY_RIGHTS,
            None,
        )?;
        let seat = devices::subscribe(&self.devices.seat, desktop::GREETER_SEAT_RIGHTS)?;
        let mut greeter = Greeter::prompt(
            self.greeter,
            display,
            seat,
            self.boot.manager.0,
            self.session,
            prompt,
        )?;
        let mut cancelled = None;
        loop {
            if cancelled.is_none()
                && let Err(error) = self.check_prompt(request, route, locked)
            {
                cancelled = Some(error);
                greeter.retire(None);
            }
            let wait = match greeter.tick(p::monotonic_time()) {
                Ok(Progress::Finished { account, restart }) => {
                    *rejected = rejected.saturating_add(greeter.rejected());
                    if let Some(error) = cancelled {
                        return Err(error);
                    }
                    self.live_prompt(request, route)?;
                    return Ok((account.map(|_| greeter.comparison()), restart));
                }
                Ok(Progress::Waiting(until)) => desktop::sleep_until(until),
                Err(error) => Err(error),
            };
            if let Err(error) = wait {
                cancelled = Some(error);
                greeter.retire(None);
                let _ = desktop::sleep(desktop::TICK);
            }
        }
    }

    fn next_prompt(&self) -> Option<(runas_prompt::Request, PromptRoute)> {
        if let Some(input) = self.administrator {
            let mut bytes = [0; super::account_admin::PROMPT_BYTES];
            if let Ok((n, Some(reply))) = desktop::try_receive(input, &mut bytes, true)
                && n == bytes.len()
            {
                let prompt = runas_prompt::Request::decode(bytes[1..].try_into().unwrap());
                return Some((
                    prompt,
                    PromptRoute::Administrator {
                        operation: bytes[0],
                        reply,
                    },
                ));
            }
        }
        let [input, reply] = self.broker?;
        let mut bytes = [0; runas_prompt::REQUEST_BYTES];
        if let Ok((n, Some(carrier))) = desktop::try_receive(input, &mut bytes, true)
            && n == bytes.len()
        {
            return Some((
                runas_prompt::Request::decode(&bytes),
                PromptRoute::Runas { carrier, reply },
            ));
        }
        None
    }

    fn run(&self) -> Result<()> {
        let mut request = [0; 1];
        let mut pending: Option<(runas_prompt::Request, PromptRoute)> = None;
        loop {
            if !self.active.load(Ordering::Acquire) {
                return Ok(());
            }
            match desktop::try_receive(self.requests, &mut request, false) {
                Ok((1, _))
                    if matches!(
                        request[0],
                        desktop::LOCK_SESSION_REQUEST
                            | desktop::LOCK_CLOCK_REQUEST
                            | desktop::LOCK_FLURRY_REQUEST
                    ) =>
                {
                    super::status(login::control(p::LOGIN_SUSPEND_VERIFICATION, self.session))?;
                    if let Some((prompt, route)) = pending.take() {
                        route.reply(&prompt, Err(-125), 0);
                    }
                    self.route_desktop(true)?;
                    self.lock(request[0])?;
                    if !self.active.load(Ordering::Acquire) {
                        return Ok(());
                    }
                    self.route_desktop(false)?;
                    super::status(login::control(p::LOGIN_RESUME_VERIFICATION, self.session))?;
                    desktop::send(self.replies, &[desktop::SESSION_RESUMED], None)?;
                    super::diag(format_args!("init: current graphical session unlocked"));
                }
                Ok((1, _)) if request[0] == desktop::AUTHORIZE_SESSION_REQUEST => {
                    let mut reply = desktop::SESSION_RESUMED;
                    if let Some((prompt, route)) = pending.take() {
                        self.route_desktop(true)?;
                        let mut locked = false;
                        let mut rejected = 0;
                        let mut result = self.prompt(&prompt, &route, &mut locked, &mut rejected);
                        if !self.active.load(Ordering::Acquire) {
                            return Ok(());
                        }
                        if !locked {
                            locked = self.preempt()?;
                        }
                        if locked {
                            result = Err(-125);
                        }
                        route.reply(&prompt, result, rejected);
                        #[cfg(m37a_account_test)]
                        if result.is_ok() && route.brokered() {
                            super::diag(format_args!("M37a sent successful comparison"));
                        }
                        if locked {
                            self.lock(desktop::LOCK_SESSION_REQUEST)?;
                            reply = desktop::SESSION_UNLOCKED_AFTER_PREEMPTION;
                            super::status(login::control(
                                p::LOGIN_RESUME_VERIFICATION,
                                self.session,
                            ))?;
                        }
                        self.route_desktop(false)?;
                    }
                    desktop::send(self.replies, &[reply], None)?;
                }
                Ok((1, _)) if request[0] == desktop::PREEMPT_AUTHORIZATION_REQUEST => {}
                Ok(_) => return Err(-74),
                Err(-11) => {}
                Err(error) if !self.active.load(Ordering::Acquire) && error == -32 => return Ok(()),
                Err(error) => return Err(error),
            }
            if pending.is_none()
                && let Some((prompt, route)) = self.next_prompt()
            {
                match self.live_prompt(&prompt, &route) {
                    Ok(()) => {
                        desktop::send(self.conceal, &[1], None)?;
                        pending = Some((prompt, route));
                    }
                    Err(error) => route.reply(&prompt, Err(error), 0),
                }
            }
            desktop::sleep(desktop::TICK)?;
        }
    }
}

desktop::entry!(entry, worker);
extern "C" fn worker(pointer: u64) -> ! {
    // SAFETY: the service retains the initialized mapping and borrowed
    // supervisor resources through join. Work only shares its active flag.
    let work = unsafe { &*(pointer as *const Work<'_>) };
    if let Err(error) = work.run()
        && work.active.load(Ordering::Acquire)
    {
        super::diag(format_args!("init: session lock failed errno={error}"));
        // A failed handoff never resumes the compositor.
        while work.active.load(Ordering::Acquire)
            && login::control(p::LOGIN_CLOSE, work.session) == -16
        {
            if desktop::sleep(RETRY_DELAY).is_err() {
                break;
            }
        }
    }
    // SAFETY: no worker-owned stack resources remain.
    unsafe { p::thread_exit(0) }
}

pub(super) struct Service<'a> {
    worker: Handle,
    mapping: desktop::Mapping,
    requests: Handle,
    replies: Handle,
    conceal: Handle,
    input_domain: Option<Handle>,
    lifetime: PhantomData<Work<'a>>,
}

impl<'a> Service<'a> {
    pub(super) fn start(
        boot: &'a Boot,
        devices: &'a Devices,
        login: &Active,
        greeter: RequestServices<'a>,
    ) -> Result<Self> {
        let requests = desktop::endpoint(2, 1, 0)?;
        let replies = desktop::endpoint(1, 1, 0)?;
        let conceal = desktop::endpoint(1, 1, 0)?;
        let mapping = desktop::Mapping::new(size_of::<Work<'_>>())?;
        let address = mapping.ptr.cast::<Work<'_>>();
        // SAFETY: the mapping is properly aligned, private and resident.
        unsafe {
            address.as_ptr().write(Work {
                boot,
                devices,
                greeter,
                owner: login.owner,
                session: login.session.0,
                requests: requests.0,
                replies: replies.0,
                conceal: conceal.0,
                broker: login
                    .runasd
                    .as_ref()
                    .map(super::runasd::Service::prompt_channels),
                administrator: login
                    .accounts
                    .as_ref()
                    .and_then(super::account_admin::Service::prompt_channel),
                input_domain: AtomicU64::new(0),
                active: AtomicBool::new(true),
            });
        }
        let worker = desktop::thread_with_stack(entry, address.as_ptr() as u64, 64 * 1024)?;
        Ok(Self {
            worker,
            mapping,
            requests,
            replies,
            conceal,
            input_domain: None,
            lifetime: PhantomData,
        })
    }

    pub(super) fn bind_input_domain(&mut self, domain: Handle) {
        debug_assert!(self.input_domain.is_none());
        // SAFETY: start initialized the mapping; it remains resident through join.
        let work = unsafe { self.mapping.ptr.cast::<Work<'_>>().as_ref() };
        work.input_domain.store(domain.0, Ordering::Release);
        self.input_domain = Some(domain);
    }

    pub(super) fn grants(&self) -> [p::Attachment; 3] {
        [
            p::Attachment {
                handle: self.requests.0,
                rights: p::SEND,
            },
            p::Attachment {
                handle: self.replies.0,
                rights: p::RECEIVE,
            },
            p::Attachment {
                handle: self.conceal.0,
                rights: p::RECEIVE,
            },
        ]
    }
}

impl Drop for Service<'_> {
    fn drop(&mut self) {
        // SAFETY: the mapping stays resident through join.
        let work = unsafe { self.mapping.ptr.cast::<Work<'_>>().as_ref() };
        work.active.store(false, Ordering::Release);
        desktop::shutdown(self.requests.0);
        desktop::shutdown(self.conceal.0);
        // SAFETY: the worker and every resource it borrows remain live.
        if unsafe { p::thread_join(self.worker.0) } != 0 {
            super::fatal("session lock worker join failed");
        }
        if let Some(domain) = &self.input_domain {
            abi::console(16, domain.0, 0, 0);
        }
    }
}
