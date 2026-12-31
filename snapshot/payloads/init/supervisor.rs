//! Completion is observed in configuration order before any new launch.
//! A single wait set covers the live jobs and the earliest eligible deadline.
use super::{
    Boot, Budget, Handle, Job, Storage, abi,
    config::{Activation, DesktopRole, Grant, Policy, Scope},
    devices::{self, Devices},
    fatal, job_log, p,
    power::Power,
    required,
    session::Session,
    stage, targets,
};

pub(super) enum State {
    Pending,
    Running(Handle),
    Restart(u64),
    Finished,
    Ignored,
}

/// State belonging to one active scope. The owner must close the kernel
/// session before dropping a running instance at whole-scope teardown.
pub(super) struct ScopedInstance {
    state: State,
    stopping: bool,
}

impl ScopedInstance {
    pub(super) const fn new() -> Self {
        Self {
            state: State::Pending,
            stopping: false,
        }
    }

    pub(super) fn finished(&self) -> bool {
        matches!(self.state, State::Finished)
    }

    pub(super) fn completion(&self) -> Option<u64> {
        match &self.state {
            State::Running(child) => Some(child.0),
            _ => None,
        }
    }

    pub(super) fn tick(
        &mut self,
        job: &Job,
        now: u64,
        keep: bool,
        start: bool,
        spawn: impl FnOnce() -> super::Result<Handle>,
    ) -> Option<u64> {
        let retry = now.saturating_add(100_000_000);
        if let Some(child) = self.completion() {
            if !self.stopping && !keep {
                let error = p::service_terminate(child);
                if !matches!(error, 0 | -116) {
                    job_log(
                        &job.filename,
                        format_args!("retirement failed errno={error}"),
                    );
                    return Some(retry);
                }
                self.stopping = true;
                job_log(
                    &job.filename,
                    format_args!("retiring after membership or binding release"),
                );
            }
            let exit = match abi::wait(&[child], Some(0)) {
                Ok(None) => return None,
                Ok(Some(exit)) => exit,
                Err(error) => {
                    job_log(&job.filename, format_args!("wait failed errno={error}"));
                    return Some(retry);
                }
            };
            job_log(
                &job.filename,
                format_args!(
                    "exited kind={} status={} pid={}",
                    exit.kind, exit.status, exit.process_id
                ),
            );
            self.state = if core::mem::take(&mut self.stopping) {
                if job.config.policy == Policy::Respawn {
                    State::Pending
                } else {
                    State::Finished
                }
            } else {
                completion_policy(job, &exit, now).map_or(State::Finished, State::Restart)
            };
        }
        if !start {
            return None;
        }
        match self.state {
            State::Restart(deadline) if now < deadline => return Some(deadline),
            State::Pending | State::Restart(_) => {}
            _ => return None,
        }
        match spawn() {
            Ok(child) => {
                job_log(&job.filename, format_args!("launched handle={}", child.0));
                self.state = State::Running(child);
                None
            }
            Err(error) => {
                job_log(&job.filename, format_args!("launch failed errno={error}"));
                let deadline = restart_delay(job, now);
                self.state = deadline.map_or(State::Finished, State::Restart);
                deadline
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct RequestServices<'a> {
    pub program: &'a Job,
    pub auxiliary: &'a [&'a Job],
}

/// Immutable records for jobs triggered by the session and request supervisor.
#[derive(Clone, Copy)]
pub(super) struct ScopedServices<'a> {
    jobs: &'a [Job],
    targets: &'a targets::Plan,
    offset: usize,
}

impl<'a> ScopedServices<'a> {
    pub(super) fn new(jobs: &'a [Job], targets: &'a targets::Plan, offset: usize) -> Self {
        Self {
            jobs,
            targets,
            offset,
        }
    }

    pub(super) fn selected(self, index: usize, scope: Scope) -> bool {
        self.targets.selected(index, scope)
    }

    pub(super) fn ready(self, index: usize, attachment: bool, desktop: bool) -> bool {
        self.targets.ready(index, attachment, desktop)
    }

    pub(super) fn select_graphical_startup(self, active: bool) {
        self.targets.select_graphical_startup(active);
    }

    pub(super) fn bindings_ready(self, index: usize, attachment: bool, desktop: bool) -> bool {
        self.targets.bindings_ready(index, attachment, desktop)
    }

    pub(super) fn login_jobs(self) -> impl Iterator<Item = (usize, &'a Job)> {
        self.jobs.iter().enumerate().filter_map(move |(i, job)| {
            (job.config.scope == Scope::Login
                && job.config.enabled
                && job.config.policy != Policy::Ignore
                && job
                    .config
                    .grants
                    .iter()
                    .all(|grant| matches!(grant, Grant::System(_) | Grant::Session(_))))
            .then_some((self.offset + i, job))
        })
    }

    pub(super) fn matching(self, activation: Activation) -> impl Iterator<Item = (usize, &'a Job)> {
        self.jobs
            .iter()
            .enumerate()
            .filter_map(move |(index, job)| {
                let index = self.offset + index;
                (job.config.enabled
                    && job.config.policy != Policy::Ignore
                    && job.config.activation == activation
                    && self.selected(index, job.config.scope))
                .then_some((index, job))
            })
    }

    pub(super) fn configured(self, activation: Activation) -> Option<(usize, &'a Job)> {
        self.matching(activation)
            .filter(|(_, job)| match activation {
                Activation::GreeterRequest => matches!(&*job.config.grants, [Grant::Greeter]),
                Activation::Login => matches!(&*job.config.grants, [Grant::RunasBroker]),
                Activation::DesktopAttachment | Activation::DesktopReady => {
                    matches!(&*job.config.grants, [Grant::DesktopShell])
                }
                _ => true,
            })
            .min_by_key(|(index, job)| (!job.shipped, *index))
    }

    pub(super) fn program(
        self,
        activation: Activation,
        attachment: bool,
        desktop: bool,
    ) -> Option<&'a Job> {
        let (index, job) = self.configured(activation)?;
        self.ready(index, attachment, desktop).then_some(job)
    }

    pub(super) fn shell(self) -> Option<(usize, &'a Job)> {
        self.matching(Activation::Login)
            .find(|(_, job)| matches!(&*job.config.grants, [Grant::DesktopShell]))
            .or_else(|| self.configured(Activation::DesktopAttachment))
            .or_else(|| self.configured(Activation::DesktopReady))
    }

    fn request_programs(self, auxiliary: &mut Storage<&'a Job>) -> super::Result<Option<&'a Job>> {
        let mut budget = Budget::default();
        for (index, job) in self.matching(Activation::GreeterRequest) {
            if job.config.grants.is_empty() && self.ready(index, false, false) {
                auxiliary.push(job, &mut budget)?;
            }
        }
        Ok(self.program(Activation::GreeterRequest, false, false))
    }

    pub(super) fn broker(self) -> Option<(usize, &'a Job)> {
        self.configured(Activation::Login)
    }
}

pub(super) fn foreground(job: &Job) -> bool {
    job.config
        .grants
        .iter()
        .any(|grant| matches!(grant, Grant::ForegroundConsole))
}

/// Resolve scoped directory grants using the current session directory.
/// The caller retains both directories through the synchronous spawn.
pub(super) fn scoped_grants(
    job: &Job,
    system: u64,
    session: u64,
) -> super::Result<Storage<p::Attachment>> {
    let mut grants = Storage::new();
    let mut budget = Budget::default();
    for grant in job.config.grants.iter() {
        let (handle, rights) = match grant {
            Grant::System(rights) => (system, *rights),
            Grant::Session(rights) => (session, *rights),
            Grant::ForegroundConsole => continue,
            _ => return Err(-13),
        };
        grants.push(p::Attachment { handle, rights }, &mut budget)?;
    }
    Ok(grants)
}

pub(super) fn restart_delay(job: &Job, now: u64) -> Option<u64> {
    (job.config.policy == Policy::Respawn)
        .then(|| now.saturating_add(job.config.delay_ms * 1_000_000))
}

pub(super) fn completion_policy(job: &Job, result: &p::WaitResult, now: u64) -> Option<u64> {
    let success = result.kind == p::PROCESS_EXITED && result.status == 0;
    if job.config.policy == Policy::Fatal || (job.config.policy == Policy::FatalNonzero && !success)
    {
        fatal("service exit policy");
    }
    restart_delay(job, now)
}

fn crash_consumer(job: &Job) -> bool {
    matches!(&*job.config.grants, [Grant::CrashConsumer])
}

fn eligible(job: &Job, desktop: &Session) -> bool {
    match job.config.desktop_role {
        DesktopRole::Compositor => false,
        DesktopRole::Client => desktop.ready,
        DesktopRole::Generic => desktop.text_available() || !foreground(job),
    }
}

fn launch(job: &mut Job, boot: &Boot, devices: &Devices, power: &Power, budget: &mut Budget) {
    let mut grants = Storage::new();
    let foreground = foreground(job);
    for grant in job.config.grants.iter_mut() {
        let (handle, rights) = match grant {
            Grant::System(rights) => (boot.system.0, *rights),
            Grant::Session(rights) => (boot.session.0, *rights),
            Grant::DiagnosticSeat {
                rights,
                subscription,
            } => {
                // Keep the parent subscription until the next launch, then
                // create a fresh queue for the new service instance.
                *subscription = None;
                let fresh = required(
                    devices::subscribe(&devices.seat, *rights),
                    "seat subscription",
                );
                let id = fresh.0;
                *subscription = Some(fresh);
                (id, *rights)
            }
            Grant::ForegroundConsole | Grant::CrashConsumer | Grant::StorageFixture => continue,
            Grant::RunasBroker | Grant::Greeter | Grant::DesktopShell => {
                unreachable!("scoped grants use their activation context")
            }
        };
        required(
            grants.push(p::Attachment { handle, rights }, budget),
            "grant preparation",
        );
    }
    if job.config.after_startup {
        // Report intent before the child can present its initial prompt.
        job_log(&job.filename, format_args!("starting"));
    }
    let result = if boot.recovery {
        abi::spawn_recovery_shell(&boot.environment, job)
    } else {
        abi::spawn(
            &boot.environment,
            job,
            job.config.args.len(),
            &grants,
            foreground,
            job.config
                .input_profile
                .map(|profile| (boot.manager.0, profile)),
            None,
        )
    };
    let handle = match result {
        Ok(handle) => handle,
        Err(-125) if power.pending() => return,
        Err(error) => {
            job_log(&job.filename, format_args!("spawn failed errno={error}"));
            if crash_consumer(job) {
                job.state =
                    restart_delay(job, p::monotonic_time()).map_or(State::Finished, State::Restart);
                return;
            }
            if matches!(&*job.config.grants, [Grant::StorageFixture]) {
                job.state =
                    restart_delay(job, p::monotonic_time()).map_or(State::Finished, State::Restart);
                return;
            }
            fatal("service spawn failed");
        }
    };
    if !job.config.after_startup {
        job_log(&job.filename, format_args!("launched handle={}", handle.0));
    }
    if crash_consumer(job) {
        super::diag(format_args!("init: started crashd"));
    }
    job.state = State::Running(handle);
}

#[cfg(any(
    init_race_before,
    init_race_after,
    init_race_construct,
    init_race_publish
))]
const RACE_STAGE: u64 = if cfg!(init_race_before) {
    1
} else if cfg!(init_race_after) {
    2
} else if cfg!(init_race_construct) {
    3
} else {
    4
};

pub(super) fn run(
    jobs: &mut [Job],
    boot: &Boot,
    devices: &Devices,
    power: &Power,
    login: super::login::Policy,
    services: ScopedServices<'_>,
    crashes: bool,
) -> ! {
    let mut budget = Budget::default();
    let mut handles = Storage::new();
    let mut startup_done = false;
    #[cfg(init_equal_deadlines)]
    let common_deadline = p::monotonic_time() + 2_000_000_000;
    let crash_job = crashes
        .then(|| {
            jobs.iter()
                .enumerate()
                .filter(|(index, job)| {
                    job.config.enabled
                        && job.config.policy != Policy::Ignore
                        && services.selected(*index, job.config.scope)
                        && crash_consumer(job)
                })
                .min_by_key(|(index, job)| (!job.shipped, *index))
                .map(|(index, _)| index)
        })
        .flatten();
    let mut desktop_job = None;
    for (index, job) in jobs.iter_mut().enumerate() {
        if !job.config.enabled
            || job.config.policy == Policy::Ignore
            || !services.selected(index, job.config.scope)
        {
            job.state = State::Ignored;
            continue;
        }
        if job.config.desktop_role == DesktopRole::Compositor {
            if desktop_job.is_some() {
                job_log(&job.filename, format_args!("duplicate compositor; skipped"));
                job.state = State::Ignored;
            } else {
                desktop_job = Some(index);
            }
        }
        if crash_consumer(job) && Some(index) != crash_job {
            job_log(
                &job.filename,
                format_args!("crash consumer unavailable; skipped"),
            );
            job.state = State::Ignored;
        }
    }
    let mut request_jobs = Storage::new();
    let requests = required(
        services.request_programs(&mut request_jobs),
        "request service allocation",
    )
    .map(|program| RequestServices {
        program,
        auxiliary: &request_jobs,
    });
    let mut desktop = Session::new(
        desktop_job,
        login.managed,
        login.automatic,
        login.installed,
        services,
        requests,
    );
    loop {
        if power.pending() {
            power.park();
            continue;
        }
        let usb_deadline = devices.refresh_usb(boot.manager.0);
        #[cfg(init_race_before)]
        if jobs
            .iter()
            .any(|job| matches!(job.state, State::Restart(_)))
        {
            abi::test_call(2, 0, 0);
        }
        for (index, job) in jobs.iter_mut().enumerate() {
            let State::Running(handle) = &job.state else {
                continue;
            };
            let observation = abi::wait(&[handle.0], Some(0));
            if power.pending() {
                break;
            }
            let Some(result) = required(observation, "completion observation failed") else {
                continue;
            };
            job_log(
                &job.filename,
                format_args!(
                    "exited kind={} status={} pid={}",
                    result.kind, result.status, result.process_id
                ),
            );
            let success = result.kind == p::PROCESS_EXITED && result.status == 0;
            if !startup_done && job.config.startup_completed && !success {
                fatal("startup completion failed");
            }
            if !startup_done {
                stage(
                    if success {
                        p::STARTUP_STAGE
                    } else {
                        p::STARTUP_FAILURE
                    },
                    "Init observed service completion",
                );
            }
            // Query and release any loan controller before closing completion.
            let _ = Handle::new(abi::console(6, handle.0, 0, 0));
            job.state = State::Finished;
            if Some(index) == desktop.job {
                desktop.exited(index, job, &result);
                continue;
            }
            if job.config.policy == Policy::Fatal
                || (job.config.policy == Policy::FatalNonzero && !success)
            {
                fatal("service exit policy");
            }
            if job.config.policy == Policy::Respawn {
                let delay = job.config.delay_ms * 1_000_000;
                let deadline = required(
                    p::monotonic_time().checked_add(delay).ok_or(-22),
                    "restart deadline overflow",
                );
                #[cfg(init_equal_deadlines)]
                let deadline = if core::mem::replace(&mut job.restarted, true) {
                    deadline
                } else {
                    common_deadline
                };
                job.state = State::Restart(deadline);
            }
        }
        if power.pending() {
            continue;
        }
        let desktop_deadline = if startup_done {
            desktop.tick(jobs, boot, devices)
        } else {
            None
        };
        let pending = jobs.iter().enumerate().find_map(|(index, job)| {
            (matches!(job.state, State::Pending)
                && (!job.config.after_startup || startup_done)
                && eligible(job, &desktop)
                && services.ready(index, false, desktop.ready))
            .then_some(index)
        });
        let restart = jobs
            .iter()
            .enumerate()
            .filter_map(|(index, job)| match job.state {
                State::Restart(when)
                    if eligible(job, &desktop) && services.ready(index, false, desktop.ready) =>
                {
                    Some((when, index))
                }
                _ => None,
            })
            .min();
        let next = pending.or_else(|| {
            restart
                .filter(|&(when, _)| when <= p::monotonic_time())
                .map(|(_, index)| index)
        });
        if let Some(index) = next {
            #[cfg(init_race_after)]
            if matches!(jobs[index].state, State::Restart(_)) {
                abi::test_call(2, 0, 0);
            }
            #[cfg(any(init_race_construct, init_race_publish))]
            if matches!(jobs[index].state, State::Restart(_))
                && let State::Running(handle) = &jobs[0].state
            {
                abi::test_call(1, handle.0, RACE_STAGE);
            }
            if !startup_done {
                stage(p::STARTUP_STAGE, "Init launching service");
            }
            launch(&mut jobs[index], boot, devices, power, &mut budget);
            #[cfg(any(
                init_race_before,
                init_race_after,
                init_race_construct,
                init_race_publish
            ))]
            if index == 0
                && let State::Running(handle) = &jobs[index].state
            {
                abi::test_call(1, handle.0, if RACE_STAGE <= 2 { RACE_STAGE } else { 0 });
            }
            continue;
        }
        if !startup_done {
            if jobs.iter().any(|job| {
                job.config.startup_completed
                    && !matches!(job.state, State::Finished | State::Ignored)
            }) {
                stage(p::STARTUP_STAGE, "Init waiting for startup work");
            } else {
                desktop.services_ready();
                startup_done = true;
                continue;
            }
        }
        handles.clear();
        for job in jobs.iter() {
            if let State::Running(handle) = &job.state {
                required(handles.push(handle.0, &mut budget), "wait-set allocation");
            }
        }
        for maintenance in desktop.maintenance_completions() {
            required(
                handles.push(maintenance, &mut budget),
                "maintenance wait-set allocation",
            );
        }
        if let Some(broker) = desktop.broker_completion() {
            required(
                handles.push(broker, &mut budget),
                "runasd wait-set allocation",
            );
        }
        for actions in desktop.login_job_completions() {
            required(
                handles.push(actions, &mut budget),
                "login actions wait-set allocation",
            );
        }
        let deadline = restart
            .map(|(when, _)| when)
            .into_iter()
            .chain(desktop_deadline)
            .min();
        if handles.is_empty() && deadline.is_none() {
            fatal("no processes remain to monitor");
        }
        #[cfg(init_observe_wait)]
        let parks = abi::test_call(7, 0, 0) as u64;
        let observation = abi::wait(&handles, deadline.into_iter().chain(usb_deadline).min());
        #[cfg(init_observe_wait)]
        super::diag(format_args!(
            "INIT_TEST wait handles={} park_delta={}",
            handles.len(),
            (abi::test_call(7, 0, 0) as u64).wrapping_sub(parks)
        ));
        required(observation, "supervision wait failed");
    }
}
