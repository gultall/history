//! Owns one greeter generation and its verifier worker. Retirement closes
//! credential admission before allowing another local principal to start.

use super::supervisor::{RequestServices, ScopedInstance};
use super::{
    Boot, Budget, Handle, Job, Result, Storage, abi, desktop,
    devices::{self, Devices},
    login::{self, Store},
    p, password, sign_in, status,
};
use core::{
    mem::size_of,
    sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
};

const FAILURE_DELAY: u64 = 450_000_000;
const POLL: u64 = 30_000_000;

struct Work {
    incoming: u64,
    outgoing: u64,
    owner: Option<[u8; 16]>,
    prompt: bool,
    active: AtomicBool,
    ready: AtomicBool,
    failed: AtomicBool,
    finished: AtomicBool,
    cancelled: AtomicBool,
    account: AtomicU32,
    comparison: AtomicU64,
    rejected: AtomicU64,
    #[cfg(m32a_recovery_test)]
    verification_fault: bool,
}

impl Work {
    fn run(&self) -> Result<()> {
        let load = || {
            Store::load()
                .ok()
                .filter(|store| super::tags::Store::load(store).is_ok())
        };
        let mut store = self.owner.is_none().then(load).flatten();
        let mut pending = None;
        loop {
            let mut packet = sign_in::Packet::new();
            let count = match sign_in::receive(self.incoming, packet.bytes()) {
                Err(-32) if !self.active.load(Ordering::Acquire) => return Ok(()),
                result => result?,
            };
            if !self.active.load(Ordering::Acquire) {
                return Ok(());
            }
            if count == 1 {
                match packet.bytes()[0] {
                    sign_in::READY => {}
                    sign_in::CANCEL if self.prompt => {
                        self.cancelled.store(true, Ordering::Release);
                        return Ok(());
                    }
                    sign_in::CANCEL if self.owner.is_none() => pending = None,
                    sign_in::UNLOCK_CONFINEMENT_PROBED if self.owner.is_some() => {
                        super::diag(format_args!(
                            "init: unlock confinement probe passed (call 54 op 1 denied)"
                        ));
                    }
                    _ => return Err(-74),
                }
                self.ready.store(true, Ordering::Release);
                continue;
            }
            if !self.ready.load(Ordering::Acquire) || count != sign_in::PACKET_BYTES {
                return Err(-74);
            }
            if let Some((id, deadline)) = pending {
                if p::monotonic_time() >= deadline {
                    pending = None;
                    sign_in::send(self.outgoing, &[sign_in::REJECTED])?;
                    continue;
                }
                let secret = packet.replacement().ok_or(-74)?;
                let result = super::account_admin::complete_password_change(
                    store.as_mut().ok_or(-74)?,
                    id,
                    secret,
                    || self.active.load(Ordering::Acquire),
                );
                drop(packet);
                if !self.active.load(Ordering::Acquire) {
                    return Ok(());
                }
                if result.is_ok() {
                    self.comparison
                        .store(p::monotonic_time(), Ordering::Release);
                    self.account.store(id, Ordering::Release);
                    return Ok(());
                }
                if result == Err(-17) {
                    sign_in::send(self.outgoing, &[sign_in::CHANGE_REJECTED])?;
                } else {
                    // An uncertain write may have taken effect. Never reuse
                    // the in-memory verifier after a failed replacement.
                    pending = None;
                    store = load();
                    sign_in::send(self.outgoing, &[sign_in::REJECTED])?;
                }
                continue;
            }
            // A late submission after cancellation has no verified challenge.
            if packet.replacement().is_some() {
                sign_in::send(self.outgoing, &[sign_in::REJECTED])?;
                continue;
            }
            let delay = p::monotonic_time().saturating_add(FAILURE_DELAY);
            let (name, secret) = packet.attempt().ok_or(-74)?;
            #[cfg(m32a_recovery_test)]
            if self.verification_fault {
                super::diag(format_args!("M32a greeter verification in flight"));
                desktop::sleep(400_000_000)?;
            }
            let result = match (self.owner, &store) {
                (Some(owner), _) => match load() {
                    Some(store) => store
                        .authenticate_uuid(owner, secret)
                        .map(|entry| entry.map(|entry| (entry.id, entry.must_change_password))),
                    None => password::verify(secret, b"gultall-dummy-v1", &[0; 32]).map(|_| None),
                },
                (None, Some(store)) => store
                    .authenticate(name, secret)
                    .map(|entry| entry.map(|entry| (entry.id, entry.must_change_password))),
                (None, None) => {
                    password::verify(secret, b"gultall-dummy-v1", &[0; 32]).map(|_| None)
                }
            };
            drop(packet);
            if !self.active.load(Ordering::Acquire) {
                #[cfg(m32a_recovery_test)]
                if self.verification_fault {
                    super::diag(format_args!("M32a retired greeter verification discarded"));
                }
                return Ok(());
            }
            if let Err(error) = result {
                super::diag(format_args!("init: verifier unavailable errno={error}"));
            }
            if let Ok(Some((account, true))) = result {
                pending = Some((account, p::monotonic_time().saturating_add(120_000_000_000)));
                sign_in::send(self.outgoing, &[sign_in::CHANGE_REQUIRED])?;
                continue;
            }
            if let Ok(Some((account, false))) = result {
                self.comparison
                    .store(p::monotonic_time(), Ordering::Release);
                self.account.store(account, Ordering::Release);
                return Ok(());
            }
            if matches!(result, Ok(None)) {
                self.rejected.fetch_add(1, Ordering::Relaxed);
            }
            let now = p::monotonic_time();
            if delay > now {
                desktop::sleep_until(delay)?;
            }
            if self.active.load(Ordering::Acquire) {
                sign_in::send(self.outgoing, &[sign_in::REJECTED])?;
            }
        }
    }
}

desktop::entry!(verify_entry, verify_worker);
extern "C" fn verify_worker(work: u64) -> ! {
    // SAFETY: a pinned Work lives through join. Only this continuation
    // performs verification and all fields shared after publication are atomic.
    let work = unsafe { &*(work as *const Work) };
    if work.run().is_err() {
        work.failed.store(true, Ordering::Release);
    }
    work.finished.store(true, Ordering::Release);
    // SAFETY: no resources reside on this worker's stack after run returns.
    unsafe { p::thread_exit(0) }
}

struct Auth {
    mapping: desktop::Mapping,
    worker: Handle,
    incoming: Handle,
    outgoing: Handle,
}

impl Auth {
    fn start(owner: Option<[u8; 16]>, prompt: bool, _verification_fault: bool) -> Result<Self> {
        let incoming = Handle::new({
            let endpoint = p::EndpointDesc {
                size: 40,
                version: 1,
                flags: p::ENDPOINT_SENSITIVE,
                slots: 1,
                maximum: sign_in::PACKET_BYTES as u64,
            };
            // SAFETY: resident descriptor contains only immediate fields.
            unsafe { p::endpoint_create(&endpoint as *const _ as u64) }
        })?;
        let outgoing = desktop::endpoint(1, 1, 0)?;
        let mapping = desktop::Mapping::new(size_of::<Work>())?;
        let ptr = mapping.ptr.as_ptr().cast::<Work>();
        // SAFETY: mapping is aligned, resident and uniquely owned until worker publication.
        unsafe {
            ptr.write(Work {
                incoming: incoming.0,
                outgoing: outgoing.0,
                owner,
                prompt,
                active: AtomicBool::new(true),
                ready: AtomicBool::new(false),
                failed: AtomicBool::new(false),
                finished: AtomicBool::new(false),
                cancelled: AtomicBool::new(false),
                account: AtomicU32::new(0),
                comparison: AtomicU64::new(0),
                rejected: AtomicU64::new(0),
                #[cfg(m32a_recovery_test)]
                verification_fault: _verification_fault,
            });
        }
        let worker = desktop::thread_with_stack(verify_entry, ptr as u64, 64 * 1024)?;
        Ok(Self {
            mapping,
            worker,
            incoming,
            outgoing,
        })
    }

    fn status(&self) -> &Work {
        // SAFETY: start initialized Work before publication and the mapping
        // is pinned until the verifier joins.
        unsafe { self.mapping.ptr.cast::<Work>().as_ref() }
    }

    fn stop(&self) {
        self.status().active.store(false, Ordering::Release);
        desktop::shutdown(self.incoming.0);
    }
}

impl Drop for Auth {
    fn drop(&mut self) {
        self.stop();
        // SAFETY: join handle is owned and mapping/store remain pinned while the
        // continuation leaves the blocking receive or finishes an admitted KDF.
        let joined = unsafe { p::thread_join(self.worker.0) };
        if joined != 0 {
            super::fatal("greeter verifier join failed");
        }
    }
}

pub(super) enum Progress {
    Waiting(u64),
    Finished {
        account: Option<u32>,
        restart: Option<u64>,
    },
}

enum Phase {
    Running,
    Retiring(Option<u32>),
}

pub(super) struct Greeter<'a> {
    auth: Auth,
    session: Handle,
    process: Handle,
    deadline: u64,
    announced: bool,
    phase: Phase,
    restart: Option<u64>,
    jobs: RequestJobs<'a>,
    program: &'a Job,
}

struct RequestJobs<'a> {
    jobs: &'a [&'a Job],
    instances: Storage<ScopedInstance>,
}

impl<'a> RequestJobs<'a> {
    fn new(jobs: &'a [&'a Job]) -> Result<Self> {
        let mut instances = Storage::new();
        let mut budget = Budget::default();
        instances.reserve(jobs.len(), &mut budget)?;
        for _ in jobs {
            instances.push(ScopedInstance::new(), &mut budget)?;
        }
        Ok(Self { jobs, instances })
    }

    fn tick(&mut self, session: u64, now: u64) -> Option<u64> {
        let environment = p::Environment::new();
        self.jobs
            .iter()
            .zip(self.instances.iter_mut())
            .filter_map(|(job, instance)| {
                instance.tick(job, now, true, true, || {
                    abi::spawn(
                        &environment,
                        job,
                        job.config.args.len(),
                        &[],
                        false,
                        None,
                        Some(session),
                    )
                })
            })
            .min()
    }
}

#[derive(Clone, Copy)]
pub(super) struct Prompt<'a> {
    pub caller: [u8; 16],
    pub caller_name: &'a [u8],
    pub target_name: &'a [u8],
    pub program: &'a [u8],
    pub action: bool,
}

impl<'a> Greeter<'a> {
    pub(super) fn start(
        programs: RequestServices<'a>,
        boot: &Boot,
        devices: &Devices,
        installed: bool,
        first: bool,
    ) -> Result<Self> {
        let mut config = [0; 128];
        let path = if installed {
            display_override(&mut config)?.unwrap_or(&devices.graphics_path)
        } else {
            &devices.graphics_path
        };
        let display = abi::open(path, 0, desktop::DISPLAY_RIGHTS, None)?;
        let seat = devices::subscribe(&devices.seat, desktop::GREETER_SEAT_RIGHTS)?;
        let verification_fault = cfg!(m32a_recovery_test)
            && first
            && installed
            && abi::open(b"/data/etc/m32a-verification-test", 0, p::FS_METADATA, None).is_ok();
        Self::launch(
            programs,
            display,
            seat,
            boot.manager.0,
            None,
            None,
            verification_fault,
        )
    }

    pub(super) fn unlock(
        programs: RequestServices<'a>,
        display: Handle,
        seat: Handle,
        manager: u64,
        session: u64,
        owner: [u8; 16],
        request: u8,
    ) -> Result<Self> {
        Self::launch(
            programs,
            display,
            seat,
            manager,
            Some((session, owner, request)),
            None,
            false,
        )
    }

    pub(super) fn prompt(
        programs: RequestServices<'a>,
        display: Handle,
        seat: Handle,
        manager: u64,
        session: u64,
        prompt: Prompt<'_>,
    ) -> Result<Self> {
        Self::launch(
            programs,
            display,
            seat,
            manager,
            Some((session, prompt.caller, desktop::AUTHORIZE_SESSION_REQUEST)),
            Some(prompt),
            false,
        )
    }

    pub(super) fn comparison(&self) -> u64 {
        self.auth.status().comparison.load(Ordering::Acquire)
    }

    pub(super) fn rejected(&self) -> u64 {
        self.auth.status().rejected.load(Ordering::Relaxed)
    }

    fn launch(
        programs: RequestServices<'a>,
        display: Handle,
        seat: Handle,
        manager: u64,
        unlock: Option<(u64, [u8; 16], u8)>,
        prompt: Option<Prompt<'_>>,
        verification_fault: bool,
    ) -> Result<Self> {
        let jobs = RequestJobs::new(programs.auxiliary)?;
        let auth = Auth::start(
            unlock.map(|(_, owner, _)| owner),
            prompt.is_some(),
            verification_fault,
        )?;
        let session = Handle::new(match unlock {
            Some((owner, _, _)) => login::control(p::LOGIN_CREATE_UNLOCK_GREETER, owner),
            None => login::control(p::LOGIN_CREATE_GREETER, 0),
        })?;
        let grants = [
            p::Attachment {
                handle: display.0,
                rights: desktop::DISPLAY_RIGHTS,
            },
            p::Attachment {
                handle: seat.0,
                rights: desktop::GREETER_SEAT_RIGHTS,
            },
            p::Attachment {
                handle: auth.incoming.0,
                rights: p::SEND,
            },
            p::Attachment {
                handle: auth.outgoing.0,
                rights: p::RECEIVE,
            },
        ];
        let mode = if prompt.is_some_and(|prompt| prompt.action) {
            b"authorize-action".as_slice()
        } else if prompt.is_some() {
            b"authorize".as_slice()
        } else if let Some((_, _, request)) = unlock {
            match request {
                desktop::LOCK_CLOCK_REQUEST => b"unlock-clock".as_slice(),
                desktop::LOCK_FLURRY_REQUEST => b"unlock-flurry".as_slice(),
                _ => b"unlock".as_slice(),
            }
        } else if verification_fault {
            b"test".as_slice()
        } else {
            b"".as_slice()
        };
        let process = match launch(
            programs.program,
            session.0,
            manager,
            &grants,
            mode,
            prompt.as_ref(),
        ) {
            Ok(process) => process,
            Err(error) => {
                login::control(p::LOGIN_CLOSE, session.0);
                return Err(error);
            }
        };
        drop(display);
        drop(seat);
        // The helper can start reading only after init drops its staging
        // subscription. A lost start signal retires the new kernel session.
        let phase = if unlock.is_some()
            && let Err(error) = sign_in::send(auth.outgoing.0, &[sign_in::START_UNLOCK])
        {
            super::diag(format_args!("init: unlock greeter start errno={error}"));
            Phase::Retiring(None)
        } else {
            Phase::Running
        };
        Ok(Self {
            auth,
            session,
            process,
            deadline: p::monotonic_time().saturating_add(desktop::START_DEADLINE),
            announced: false,
            restart: matches!(phase, Phase::Retiring(_))
                .then(|| super::supervisor::restart_delay(programs.program, p::monotonic_time()))
                .flatten(),
            phase,
            jobs,
            program: programs.program,
        })
    }

    pub(super) fn tick(&mut self, now: u64) -> Result<Progress> {
        let mut auxiliary_deadline = None;
        if matches!(self.phase, Phase::Running) {
            let work = self.auth.status();
            let ready = work.ready.load(Ordering::Acquire);
            let exited = abi::wait(&[self.process.0], Some(now))?;
            if let Some(exit) = &exited {
                super::diag(format_args!(
                    "init: greeter exited kind={} status={}",
                    exit.kind, exit.status
                ));
            }
            let cancelled = work.cancelled.load(Ordering::Acquire)
                || (work.prompt && exited.as_ref().is_some_and(prompt_cancelled));
            let failed = work.failed.load(Ordering::Acquire) || (!ready && now >= self.deadline);
            if cancelled || exited.is_some() || failed {
                self.phase = Phase::Retiring(None);
                self.restart = if cancelled {
                    None
                } else if let Some(exit) = &exited {
                    super::supervisor::completion_policy(self.program, exit, now)
                } else {
                    super::supervisor::restart_delay(self.program, now)
                };
            } else {
                if ready && !self.announced {
                    if work.prompt {
                        super::diag(format_args!("init: trusted runas prompt ready"));
                    } else if work.owner.is_some() {
                        super::diag(format_args!("init: session lock screen ready"));
                    } else {
                        super::stage(p::STARTUP_STAGE, "Graphical sign-in ready");
                        super::diag(format_args!("init: graphical sign-in ready"));
                    }
                    self.announced = true;
                }
                let account = work.account.load(Ordering::Acquire);
                if account != 0 {
                    self.retire(Some(account));
                } else {
                    auxiliary_deadline = self.jobs.tick(self.session.0, now);
                }
            }
        }
        if let Phase::Retiring(account) = self.phase {
            let retired = match login::control(p::LOGIN_CLOSE, self.session.0) {
                -16 => false,
                result => {
                    self.auth.stop();
                    status(result)? == 2
                }
            };
            if retired && self.auth.status().finished.load(Ordering::Acquire) {
                let restart = self
                    .restart
                    .filter(|_| !self.auth.status().cancelled.load(Ordering::Acquire));
                return Ok(Progress::Finished { account, restart });
            }
        }
        Ok(Progress::Waiting(
            auxiliary_deadline
                .unwrap_or(u64::MAX)
                .min(now.saturating_add(POLL)),
        ))
    }

    pub(super) fn retire(&mut self, account: Option<u32>) {
        self.phase = Phase::Retiring(account);
        self.restart = None;
    }
}

pub(super) fn prompt_cancelled(exit: &p::WaitResult) -> bool {
    exit.kind == p::PROCESS_EXITED && exit.status == sign_in::PROMPT_CANCELLED_STATUS
}

impl Drop for Greeter<'_> {
    fn drop(&mut self) {
        login::control(p::LOGIN_CLOSE, self.session.0);
    }
}

fn display_override(config: &mut [u8]) -> Result<Option<&[u8]>> {
    let (file, stat) = match login::private_file(super::sign_in_settings::GREETER_PATH) {
        Ok(file) => file,
        Err(-2) => return Ok(None),
        Err(error) => return Err(error),
    };
    let size = usize::try_from(stat.bytes).map_err(|_| -22)?;
    let bytes = config.get_mut(..size).ok_or(-22)?;
    login::read_exact(&file, 0, bytes)?;
    super::config::greeter_device(bytes).map(Some)
}

fn launch(
    program: &Job,
    session: u64,
    manager: u64,
    grants: &[p::Attachment],
    mode: &[u8],
    prompt: Option<&Prompt<'_>>,
) -> Result<Handle> {
    let path = program.path();
    let mut budget = Budget::default();
    let mut args = Storage::new();
    for arg in program.config.args.iter() {
        args.push(
            p::Arg {
                address: arg.address,
                bytes: arg.bytes,
            },
            &mut budget,
        )?;
    }
    let mut append = |value: &[u8]| {
        args.push(
            p::Arg {
                address: value.as_ptr() as u64,
                bytes: value.len() as u64,
            },
            &mut budget,
        )
    };
    if !mode.is_empty() {
        append(mode)?;
    }
    if let Some(prompt) = prompt {
        for value in [prompt.caller_name, prompt.target_name, prompt.program] {
            append(value)?;
        }
    }
    let console = p::SpawnConsoleDesc {
        base: p::SpawnEnvironmentDesc {
            size: size_of::<p::SpawnLoginDesc>() as u64,
            version: 5,
            flags: 0,
            path: path.as_ptr() as u64,
            path_bytes: path.len() as u64,
            arguments: args.as_ptr() as u64,
            argument_count: args.len() as u64,
            grants: grants.as_ptr() as u64,
            grant_count: grants.len() as u64,
            environment: 0,
            environment_count: 0,
        },
        foreground: 0,
        console_rights: 0,
        output_grant: 0,
        input_authority: manager,
        input_profile: 0,
    };
    let role = abi::service_role(program).ok_or(-13)?;
    if role != p::SERVICE_GREETER {
        return Err(-13);
    }
    // SAFETY: immutable path and rights arrays remain resident through spawn.
    unsafe { abi::spawn_service(abi::streams(console), session, role) }
}
