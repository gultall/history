//! Local sign-in and desktop startup share the supervisor's wait loop.
//! Namespace retirement and input-domain revocation precede each handoff.
//! A system desktop can restart while its scope remains open.
use super::{
    Boot, Budget, Handle, Job, Storage, abi,
    config::Activation,
    desktop,
    devices::{self, Devices},
    diag,
    greeter::{Greeter, Progress},
    job_log, p, stage, status,
    supervisor::{self, RequestServices, ScopedInstance, ScopedServices, State},
};

const TEXT_RETRY: u64 = 100_000_000;
const GREETER_ATTEMPTS: u8 = 3;

pub(super) struct Session<'a> {
    pub job: Option<usize>,
    deselected: bool,
    pub ready: bool,
    timed_out: bool,
    cleaning: bool,
    desktop_restarts: u64,
    fallback: bool,
    supervisor: Option<Handle>,
    binding: Option<Handle>,
    signals: Option<Handle>,
    attachment_ready: bool,
    desktop_announced: bool,
    deadline: u64,
    poll: u64,
    login: Option<super::login::Active>,
    shell: Option<super::desktop_shell::Service>,
    lock_screen: Option<super::lock_screen::Service<'a>>,
    draining: bool,
    managed: bool,
    greeter: Option<Greeter<'a>>,
    requests: Option<RequestServices<'a>>,
    greeter_failures: u8,
    installed: bool,
    boot_pending: bool,
    maintenance: Option<Maintenance<'a>>,
    services: ScopedServices<'a>,
    login_jobs: Storage<LoginJob>,
}

struct LoginJob {
    index: usize,
    instance: ScopedInstance,
}

struct Maintenance<'a> {
    _settings: super::sign_in_settings::Service,
    session: Handle,
    directory: Handle,
    environment: p::Environment,
    jobs: Storage<(&'a Job, ScopedInstance)>,
    closing: bool,
}

impl<'a> Maintenance<'a> {
    fn start(services: ScopedServices<'a>) -> super::Result<Self> {
        use super::login::control;
        let mut budget = Budget::default();
        let mut jobs = Storage::new();
        for (index, job) in services.matching(Activation::Maintenance) {
            if services.ready(index, false, false) {
                jobs.push((job, ScopedInstance::new()), &mut budget)?;
            }
        }
        if jobs.is_empty() {
            return Err(-2);
        }
        let mut environment = p::Environment::new();
        environment.set(b"HOME", b"/")?;
        environment.set(b"USER", b"maintenance")?;
        environment.set(b"LOGNAME", b"maintenance")?;
        environment.set(b"PATH", b"/bin")?;
        let session = Handle::new(control(p::LOGIN_CREATE_MAINTENANCE, 0))?;
        let start = || {
            let directory = Handle::new(control(p::LOGIN_DIRECTORY, session.0))?;
            let settings = super::sign_in_settings::Service::start(session.0, directory.0, true)?;
            Ok((directory, settings))
        };
        match start() {
            Ok((directory, _settings)) => Ok(Self {
                _settings,
                session,
                directory,
                environment,
                jobs,
                closing: false,
            }),
            Err(error) => {
                control(p::LOGIN_CLOSE, session.0);
                Err(error)
            }
        }
    }

    fn tick(&mut self, boot: &Boot, now: u64) -> Option<u64> {
        let mut deadline = None;
        let mut foreground_finished = false;
        for (job, instance) in self.jobs.iter_mut() {
            let foreground = supervisor::foreground(job);
            let was_active = instance.completion().is_some();
            let next = instance.tick(job, now, true, true, || {
                let grants = supervisor::scoped_grants(job, boot.system.0, self.directory.0)?;
                abi::spawn(
                    &self.environment,
                    job,
                    job.config.args.len(),
                    &grants,
                    foreground,
                    None,
                    Some(self.session.0),
                )
            });
            if foreground && !was_active && instance.completion().is_some() {
                diag(format_args!("init: local maintenance shell active"));
            }
            foreground_finished |= foreground && instance.finished();
            deadline = deadline.into_iter().chain(next).min();
        }
        self.closing =
            foreground_finished || self.jobs.iter().all(|(_, instance)| instance.finished());
        deadline
    }
}

fn diagnostic(operation: &str, error: i64) {
    diag(format_args!(
        "init: desktop {operation} errno=-{}",
        if error < 0 { error.unsigned_abs() } else { 0 }
    ));
}

impl<'a> Session<'a> {
    pub(super) fn new(
        job: Option<usize>,
        managed: bool,
        login: Option<super::login::Active>,
        installed: bool,
        services: ScopedServices<'a>,
        requests: Option<RequestServices<'a>>,
    ) -> Self {
        Self {
            job,
            deselected: false,
            ready: false,
            timed_out: false,
            cleaning: false,
            desktop_restarts: 0,
            fallback: false,
            supervisor: None,
            binding: None,
            signals: None,
            attachment_ready: false,
            desktop_announced: false,
            deadline: 0,
            poll: 0,
            login,
            shell: None,
            lock_screen: None,
            draining: false,
            managed,
            greeter: None,
            requests,
            greeter_failures: 0,
            installed,
            boot_pending: managed || job.is_some(),
            maintenance: None,
            services,
            login_jobs: Storage::new(),
        }
    }

    pub(super) fn services_ready(&self) {
        if self.boot_pending {
            stage(p::STARTUP_SERVICES_READY, "System services ready");
        } else {
            stage(p::STARTUP_COMPLETE, "Startup complete");
        }
    }

    fn complete_boot(&mut self, message: &str) {
        if core::mem::take(&mut self.boot_pending) {
            stage(p::STARTUP_COMPLETE, message);
        }
    }

    fn deselect(&mut self, boot: &Boot) -> super::Result<()> {
        if !self.deselected {
            status(abi::console(21, boot.console.0, 0, 0))?;
            self.deselected = true;
        }
        Ok(())
    }

    pub(super) fn text_available(&self) -> bool {
        !self.deselected
            && (!self.managed || (!self.installed && self.greeter_failures >= GREETER_ATTEMPTS))
    }

    pub(super) fn maintenance_completions(&self) -> impl Iterator<Item = u64> + '_ {
        self.maintenance
            .iter()
            .filter(|maintenance| !maintenance.closing)
            .flat_map(|maintenance| maintenance.jobs.iter())
            .filter_map(|(_, instance)| instance.completion())
    }

    pub(super) fn broker_completion(&self) -> Option<u64> {
        (!self.draining).then_some(())?;
        self.login.as_ref()?.runasd.as_ref()?.completion()
    }

    fn sign_in(
        &mut self,
        job: Option<&mut Job>,
        boot: &Boot,
        devices: &Devices,
        now: u64,
    ) -> Option<u64> {
        if self.greeter.is_none() {
            if self.boot_pending {
                stage(p::STARTUP_STAGE, "Starting graphical sign-in...");
            }
            match self.deselect(boot).and_then(|()| {
                let program = self.requests.ok_or(-2)?;
                Greeter::start(
                    program,
                    boot,
                    devices,
                    self.installed,
                    self.greeter_failures == 0,
                )
            }) {
                Ok(greeter) => self.greeter = Some(greeter),
                Err(error) => {
                    diagnostic("greeter launch failed", error);
                    self.greeter_failures = self.greeter_failures.saturating_add(1);
                    return Some(
                        self.requests
                            .and_then(|programs| supervisor::restart_delay(programs.program, now))
                            .unwrap_or(now + TEXT_RETRY),
                    );
                }
            }
        }
        let greeter = self.greeter.as_mut().unwrap();
        match greeter.tick(now) {
            Ok(Progress::Waiting(deadline)) => Some(deadline),
            Err(error) => {
                diagnostic("greeter supervision failed", error);
                greeter.retire(None);
                Some(now + TEXT_RETRY)
            }
            Ok(Progress::Finished { account, restart }) => {
                self.greeter = None;
                if let Some(account) = account {
                    self.greeter_failures = 0;
                    let Some(job) = job else {
                        diagnostic("compositor service unavailable", -2);
                        return Some(now + TEXT_RETRY);
                    };
                    self.services.select_graphical_startup(true);
                    match super::login::Store::load().and_then(|store| {
                        store.admit(
                            account,
                            self.installed,
                            self.services.broker().map(|(_, job)| job),
                        )
                    }) {
                        Ok(login) => {
                            diag(format_args!(
                                "init: manual login admitted account={account}"
                            ));
                            self.login = Some(login);
                            self.fallback = false;
                            self.cleaning = false;
                            self.timed_out = false;
                            self.ready = false;
                            job.state = State::Pending;
                            return None;
                        }
                        Err(error) => diagnostic("manual login unavailable", error),
                    }
                } else {
                    self.greeter_failures = self.greeter_failures.saturating_add(1);
                    diagnostic("greeter retired", -125);
                }
                Some(restart.unwrap_or(now + TEXT_RETRY))
            }
        }
    }

    fn select_text(&mut self, boot: &Boot) -> bool {
        if !self.deselected {
            return true;
        }
        let mut result = abi::console(22, boot.console.0, 0, 0);
        if result < 0 {
            diagnostic("text selection failed", result);
            result = abi::console(8, boot.console.0, 0, 0);
        }
        if result < 0 {
            return false;
        }
        self.deselected = false;
        diag(format_args!("init: desktop text routing restored"));
        true
    }

    fn maintain(&mut self, boot: &Boot, now: u64) -> Option<u64> {
        if !self.select_text(boot) {
            return Some(now + TEXT_RETRY);
        }
        if self.maintenance.is_none() {
            match Maintenance::start(self.services) {
                Ok(maintenance) => self.maintenance = Some(maintenance),
                Err(error) => {
                    diagnostic("maintenance service unavailable", error);
                    return (error != -2).then_some(now + TEXT_RETRY);
                }
            }
        }
        let maintenance = self.maintenance.as_mut().unwrap();
        if !maintenance.closing {
            let deadline = maintenance.tick(boot, now);
            if !maintenance.closing {
                return deadline;
            }
        }
        if super::login::control(p::LOGIN_CLOSE, maintenance.session.0) == 2 {
            self.maintenance = None;
        }
        Some(now + TEXT_RETRY)
    }

    fn close_login(&mut self) {
        if let Some(login) = &self.login {
            self.fallback = true;
            self.draining = true;
            let result = super::login::control(p::LOGIN_CLOSE, login.session.0);
            if result < 0 {
                diagnostic("login retirement failed", result);
            }
        }
        self.shell = None;
        self.login_jobs.clear();
    }

    fn retire_binding(&mut self, directory: u64) -> bool {
        if self.binding.is_none() {
            match desktop::open_binding(directory, p::OPEN_UNLINK, 0) {
                Ok(handle) => self.binding = Some(handle),
                Err(-2) => return true,
                Err(_) => return false,
            }
        }
        let handle = self.binding.as_ref().unwrap();
        // SAFETY: the owned local binding handle came from OPEN_UNLINK.
        if matches!(unsafe { p::object_unlink(handle.0) }, 0 | -2) {
            self.binding = None;
            true
        } else {
            false
        }
    }

    fn launch(&mut self, job: &mut Job, boot: &'a Boot, devices: &'a Devices) {
        if devices.graphics_path.is_empty() {
            self.fallback = true;
            self.close_login();
            return;
        }
        if self.boot_pending {
            stage(p::STARTUP_STAGE, "Starting graphical desktop...");
        }
        if let Err(error) = self.start(job, boot, devices) {
            diagnostic("launch failed", error);
            self.fallback = true;
            self.close_login();
        }
    }

    fn start(&mut self, job: &mut Job, boot: &'a Boot, devices: &'a Devices) -> super::Result<()> {
        #[cfg(m17_test)]
        let inherited = self.desktop_restarts == 0 && abi::argument_is(job, 1, b"inherited-lease");
        #[cfg(not(m17_test))]
        let inherited = false;
        let display = abi::open(
            &devices.graphics_path,
            0,
            desktop::DISPLAY_RIGHTS,
            inherited.then_some(boot.manager.0),
        )?;
        #[cfg(m17_test)]
        if inherited {
            status(p::graphics_acquire(display.0))?;
            diag(format_args!("M17 init acquired version-2 graphics lease"));
        }
        let start = desktop::endpoint(1, desktop::HEADER, u64::from(!cfg!(m17_test)))?;
        let signals = (!cfg!(m17_test))
            .then(|| desktop::endpoint(2, desktop::HEADER, 0))
            .transpose()?;
        let signal_grant = signals.as_ref().map(|handle| p::Attachment {
            handle: handle.0,
            rights: p::SEND,
        });
        let seat = devices::subscribe(&devices.seat, desktop::DESKTOP_SEAT_RIGHTS)?;
        self.deselect(boot)?;
        let lock_screen = self
            .login
            .as_ref()
            .zip(self.requests)
            .map(|(login, greeter)| {
                super::lock_screen::Service::start(boot, devices, login, greeter)
            })
            .transpose()?;
        let shell = (!cfg!(m17_test) && self.services.shell().is_some())
            .then(super::desktop_shell::Service::new)
            .transpose()?;
        let mut grants = [
            p::Attachment {
                handle: self
                    .login
                    .as_ref()
                    .map_or(boot.session.0, |login| login.directory.0),
                rights: p::LOOKUP | p::PUBLISH,
            },
            p::Attachment {
                handle: display.0,
                rights: desktop::DISPLAY_RIGHTS,
            },
            p::Attachment {
                handle: seat.0,
                rights: desktop::DESKTOP_SEAT_RIGHTS,
            },
            p::Attachment {
                handle: start.0,
                rights: p::RECEIVE,
            },
            p::Attachment {
                handle: 0,
                rights: 0,
            },
            p::Attachment {
                handle: 0,
                rights: 0,
            },
            p::Attachment {
                handle: 0,
                rights: 0,
            },
            p::Attachment {
                handle: 0,
                rights: 0,
            },
        ];
        let mut grant_count = if let Some(lock) = &lock_screen {
            [grants[4], grants[5], grants[6]] = lock.grants();
            7
        } else {
            4
        };
        if let Some(service) = &shell {
            grants[grant_count] = service.grant();
            grant_count += 1;
        }
        #[cfg(m17_test)]
        let fault = option_env!("GULTALL_M17_INIT_FAULT");
        #[cfg(m17_test)]
        let replacement = self.desktop_restarts != 0;
        #[cfg(not(m17_test))]
        let replacement = false;
        let argument_count = if replacement {
            job.config.args.len().min(1)
        } else {
            job.config.args.len()
        };
        #[cfg(m17_test)]
        if fault == Some("1") {
            abi::desktop_test(10, 0);
        }
        let child = abi::spawn(
            self.login
                .as_ref()
                .map_or(&boot.environment, |login| &login.environment),
            job,
            argument_count,
            &grants[..grant_count],
            false,
            Some((boot.manager.0, 0)),
            self.login.as_ref().map(|login| login.session.0),
        );
        #[cfg(m17_test)]
        if fault == Some("1") {
            abi::desktop_test(11, 0);
        }
        let child = child?;
        self.signals = signals;
        self.attachment_ready = false;
        self.desktop_announced = cfg!(m17_test);
        self.lock_screen = lock_screen;
        self.shell = shell;
        let child_id = child.0;
        job.state = State::Running(child);
        self.deadline = p::monotonic_time() + desktop::START_DEADLINE;
        self.timed_out = false;
        #[cfg(m17_test)]
        if fault == Some("2") {
            abi::desktop_test(10, 0);
        }
        let control = Handle::new(abi::console(17, child_id, boot.manager.0, 0));
        #[cfg(m17_test)]
        if fault == Some("2") {
            abi::desktop_test(11, 0);
        }
        let handshake = control.and_then(|control| {
            if let Some(lock) = &mut self.lock_screen {
                lock.bind_input_domain(control);
            } else {
                self.supervisor = Some(control);
            }
            if inherited {
                drop(display);
            }
            desktop::send(
                start.0,
                &desktop::header(desktop::START, 0, 0),
                signal_grant.as_ref(),
            )
        });
        if let Err(error) = handshake {
            diagnostic("start handshake failed", error);
            desktop::shutdown(start.0);
        }
        Ok(())
    }

    fn retire_supervisor(&mut self) {
        if let Some(handle) = self.supervisor.take() {
            let rc = abi::console(16, handle.0, 0, 0);
            if rc < 0 {
                diagnostic("domain retirement failed", rc);
            }
            #[cfg(m17_test)]
            if rc == 0 && abi::desktop_test(34, handle.0) == 4 {
                diag(format_args!("M17 previous compositor domain revoked"));
            }
        }
    }

    fn supervise_login_jobs(&mut self, boot: &Boot, now: u64) -> Option<u64> {
        let login = self.login.as_ref()?;
        if self.draining {
            return None;
        }
        let mut budget = Budget::default();
        let mut deadline = None;
        for (index, job) in self.services.login_jobs() {
            let active = self.services.selected(index, job.config.scope);
            let bindings_ready =
                self.services
                    .bindings_ready(index, self.attachment_ready, self.ready);
            let event = match job.config.activation {
                Activation::Login => true,
                Activation::DesktopAttachment => self.attachment_ready,
                Activation::DesktopReady => self.ready,
                _ => false,
            };
            let can_start = event
                && self
                    .services
                    .ready(index, self.attachment_ready, self.ready);
            let slot = match self.login_jobs.iter().position(|slot| slot.index == index) {
                Some(slot) => slot,
                None if can_start => {
                    let slot = self.login_jobs.len();
                    if let Err(error) = self.login_jobs.push(
                        LoginJob {
                            index,
                            instance: ScopedInstance::new(),
                        },
                        &mut budget,
                    ) {
                        job_log(
                            &job.filename,
                            format_args!("cannot fund completion errno={error}"),
                        );
                        continue;
                    }
                    slot
                }
                None => continue,
            };
            let next = self.login_jobs[slot].instance.tick(
                job,
                now,
                active && bindings_ready,
                can_start,
                || {
                    let grants = supervisor::scoped_grants(job, boot.system.0, login.directory.0)?;
                    abi::spawn(
                        &login.environment,
                        job,
                        job.config.args.len(),
                        &grants,
                        false,
                        None,
                        Some(login.session.0),
                    )
                },
            );
            deadline = deadline.into_iter().chain(next).min();
        }
        deadline
    }

    pub(super) fn login_job_completions(&self) -> impl Iterator<Item = u64> + '_ {
        self.login_jobs
            .iter()
            .filter_map(|slot| slot.instance.completion())
    }

    pub(super) fn exited(&mut self, index: usize, job: &mut Job, result: &p::WaitResult) {
        #[cfg(m38c_lifecycle_test)]
        if let Some(old) = self.signals.take() {
            let transfer = desktop::endpoint(1, 1, 1).unwrap();
            let send = p::Attachment {
                handle: old.0,
                rights: p::SEND,
            };
            desktop::send(transfer.0, &[0], Some(&send)).unwrap();
            let (_, stale_sender) = desktop::receive(transfer.0, &mut [0], true).unwrap();
            // Retire the sole receive owner while keeping a former provider's
            // send rights alive to exercise the old endpoint after retirement.
            drop(old);
            assert_eq!(
                desktop::send(
                    stale_sender.unwrap().0,
                    &desktop::header(desktop::PUBLIC_DESKTOP_READY, 0, 0),
                    None,
                ),
                Err(-32),
            );
            diag(format_args!("M38C retired compositor readiness rejected"));
        }
        self.signals = None;
        self.attachment_ready = false;
        self.desktop_announced = false;
        let cancelled = self.draining || result.kind == p::PROCESS_TERMINATED;
        let signed_in = self.login.is_some();
        if signed_in {
            // Losing the provider closes this kernel login generation.
            self.close_login();
        }
        self.fallback = true;
        job.state = State::Finished;
        self.shell = None;
        self.lock_screen = None;
        self.retire_supervisor();
        if !cancelled
            && let Some(deadline) = supervisor::completion_policy(job, result, p::monotonic_time())
            && !signed_in
            && self.ready
            && self.services.ready(index, false, false)
            && job
                .config
                .restart_limit
                .is_none_or(|limit| self.desktop_restarts < limit)
        {
            self.desktop_restarts = self.desktop_restarts.saturating_add(1);
            job.state = State::Restart(deadline);
            self.fallback = false;
        }
        self.ready = false;
        self.deadline = 0;
        self.cleaning = true;
        self.poll = 0;
    }

    pub(super) fn tick(
        &mut self,
        jobs: &mut [Job],
        boot: &'a Boot,
        devices: &'a Devices,
    ) -> Option<u64> {
        let now = p::monotonic_time();
        if self.poll > now {
            return Some(self.poll);
        }
        self.poll = 0;
        let broker_tick = self
            .login
            .as_mut()
            .filter(|_| !self.draining)
            .and_then(|login| {
                let (program, can_start) =
                    self.services
                        .broker()
                        .map_or((None, false), |(index, job)| {
                            let bound = self.services.bindings_ready(
                                index,
                                self.attachment_ready,
                                self.ready,
                            );
                            (
                                bound.then_some(job),
                                self.services
                                    .ready(index, self.attachment_ready, self.ready),
                            )
                        });
                login.runasd.as_mut()?.supervise(
                    program,
                    can_start,
                    login.session.0,
                    login.directory.0,
                    now,
                )
            });
        if self.draining {
            // A reaper releases session membership immediately before posting
            // completion. Let the supervisor observe that completion before
            // reusing the desktop job for another generation.
            if self
                .job
                .is_some_and(|i| matches!(jobs[i].state, State::Running(_)))
            {
                self.poll = now + desktop::TICK;
                return Some(self.poll);
            }
            let login = self.login.as_ref().unwrap();
            if super::login::control(p::LOGIN_CLOSE, login.session.0) != 2 {
                self.poll = now + desktop::TICK;
                return Some(self.poll);
            }
            let directory = login.directory.0;
            self.retire_supervisor();
            if !self.retire_binding(directory) {
                self.poll = now + desktop::TICK;
                return Some(self.poll);
            }
            self.login = None;
            self.draining = false;
        }
        if self.managed && self.login.is_none() {
            if self.greeter_failures >= GREETER_ATTEMPTS {
                if self.boot_pending {
                    super::recovery_prompt("Graphical sign-in failed");
                }
                self.complete_boot("Graphical sign-in failed; using text");
                if self.installed {
                    return self.maintain(boot, now);
                }
                self.fallback = true;
                if let Some(index) = self.job {
                    jobs[index].state = State::Finished;
                }
                return (!self.select_text(boot)).then_some(now + TEXT_RETRY);
            }
            if let Some(deadline) = self.sign_in(self.job.map(|i| &mut jobs[i]), boot, devices, now)
            {
                self.poll = deadline;
                return Some(deadline);
            }
        }
        let login_tick = self.supervise_login_jobs(boot, now);
        let Some(index) = self.job else {
            return login_tick;
        };
        let job = &mut jobs[index];
        if matches!(job.state, State::Restart(when) if now >= when) {
            job.state = State::Pending;
        }
        if !self.fallback
            && matches!(job.state, State::Pending)
            && !self.services.ready(index, false, false)
        {
            if self.deadline == 0 {
                self.deadline = now.saturating_add(desktop::START_DEADLINE);
            }
            if now < self.deadline {
                return login_tick
                    .into_iter()
                    .chain(broker_tick)
                    .chain(core::iter::once(self.deadline))
                    .min();
            }
            diagnostic("dependencies not ready", -110);
            job.state = State::Finished;
            self.fallback = true;
            self.deadline = 0;
            self.close_login();
            if self.draining {
                return Some(now + desktop::TICK);
            }
        }
        if self.cleaning || (!self.fallback && matches!(job.state, State::Pending)) {
            let directory = self
                .login
                .as_ref()
                .map_or(boot.session.0, |login| login.directory.0);
            if !self.retire_binding(directory) {
                self.poll = now + desktop::TICK;
                return Some(self.poll);
            }
            self.cleaning = false;
            if !self.fallback && matches!(job.state, State::Pending) {
                self.launch(job, boot, devices);
            }
        }
        if let State::Restart(when) = job.state {
            return Some(when);
        }
        if self.fallback {
            if self.boot_pending {
                super::recovery_prompt("Desktop unavailable");
            }
            self.complete_boot("Desktop unavailable; using text");
            if !self.select_text(boot) {
                self.poll = now + TEXT_RETRY;
                return Some(self.poll);
            }
        }
        if let Some(signals) = &self.signals {
            let mut packet = [0; desktop::HEADER];
            while let Ok((desktop::HEADER, _)) = desktop::try_receive(signals.0, &mut packet, false)
            {
                match desktop::decode(&packet) {
                    Some((desktop::PRIVATE_ATTACHMENT_READY, 0, 0)) => {
                        self.attachment_ready = true;
                    }
                    Some((desktop::PUBLIC_DESKTOP_READY, 0, 0)) if self.attachment_ready => {
                        self.desktop_announced = true;
                    }
                    _ => diagnostic("invalid compositor readiness", -22),
                }
            }
        }
        let shell_tick = if !self.timed_out
            && !self.draining
            && matches!(job.state, State::Running(_))
            && let Some(shell) = &mut self.shell
        {
            let (program, can_start) =
                self.services
                    .shell()
                    .map_or((None, false), |(index, program)| {
                        let bound =
                            self.services
                                .bindings_ready(index, self.attachment_ready, self.ready);
                        let event = match program.config.activation {
                            Activation::Login => true,
                            Activation::DesktopAttachment => self.attachment_ready,
                            Activation::DesktopReady => self.ready,
                            _ => false,
                        };
                        (
                            bound.then_some(program),
                            event
                                && self
                                    .services
                                    .ready(index, self.attachment_ready, self.ready),
                        )
                    });
            if let Err(error) = shell.tick(program, can_start, boot, self.login.as_ref(), now) {
                diagnostic("shell supervision failed", error);
            }
            Some(now + TEXT_RETRY)
        } else {
            None
        };
        if matches!(job.state, State::Running(_)) && !self.ready && !self.timed_out {
            let directory = self
                .login
                .as_ref()
                .map_or(boot.session.0, |login| login.directory.0);
            if self.desktop_announced
                && let Ok(handle) = desktop::open_binding(directory, p::OPEN_UNLINK, 0)
            {
                self.binding = Some(handle);
                self.ready = true;
                self.complete_boot("Graphical desktop ready");
                diag(format_args!("init: desktop ready"));
                self.services.select_graphical_startup(false);
                if !self.services.selected(index, job.config.scope)
                    || !self
                        .services
                        .bindings_ready(index, self.attachment_ready, self.ready)
                {
                    if self.login.is_some() {
                        self.close_login();
                    } else if let State::Running(completion) = &job.state {
                        let result = p::service_terminate(completion.0);
                        if !matches!(result, 0 | -116) {
                            diagnostic("compositor retirement failed", result);
                        }
                    }
                    return Some(now.saturating_add(desktop::TICK));
                }
            } else if now >= self.deadline {
                self.timed_out = true;
                diagnostic("readiness timeout", -110);
                self.close_login();
                if self.draining {
                    return Some(now + desktop::TICK);
                }
            } else {
                self.poll = now + desktop::TICK;
                return Some(self.poll);
            }
        }
        shell_tick
            .into_iter()
            .chain(broker_tick)
            .chain(login_tick)
            .chain(self.supervise_login_jobs(boot, now))
            .min()
    }
}
