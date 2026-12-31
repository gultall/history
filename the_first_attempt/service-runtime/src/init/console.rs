//! Serial presentation owned by init; every ordinary command runs in a fresh
//! confined user job. The authenticated profile uses the retained human session;
//! engineering profiles retain their provisioned identity. Only the explicit nonshipping control image enables
//! configuration/lifecycle commands. No text can manufacture a control grant.
use super::policy;
use super::{
    State, capture,
    io::{self, Result},
};
use crate::shell::Unit;
use pingu_native_api::{catalog as base, mutable as fs, services, streams};
#[cfg(feature = "authenticated-console")]
mod admission;
#[cfg(feature = "authenticated-console")]
pub(super) use admission::Prepared;
#[cfg(feature = "authenticated-console")]
pub(super) use admission::development_source::Selected as DevelopmentSource;
#[cfg(feature = "authenticated-console")]
pub(super) use admission::{BoundHandles, BoundStage};
struct Job {
    #[cfg(feature = "authenticated-console")]
    administrative_scope: io::Owned,
    process: u64,
    reservation: u64,
    detached: bool,
    master: u64,
    stop: u64,
    foreground: u64,
    exited: bool,
    output_eof: bool,
    deadline: u64,
    forced: bool,
    status: u64,
}
impl Job {
    /// Role161's successful finite runner has published a separately executing
    /// child in this same job. Reap the runner without closing that live domain.
    /// Explicit cancellation/force and failed bootstraps still stop the job.
    fn preserves_published_child(&self, status: u64) -> bool {
        self.detached && status == 0 && self.deadline == 0 && !self.forced
    }
}
pub(super) struct Console {
    pub input: u64,
    pub(super) root: u64,
    pub(super) cwd: u64,
    memory_maximum: u64,
    line: [u8; 4096],
    length: usize,
    overflow: bool,
    job: Option<Job>,
    pub(super) prompted: bool,
    ready_wait: Option<(u64, u64)>,
}
impl Console {
    pub const fn new() -> Self {
        Self {
            input: 0,
            root: 0,
            cwd: 0,
            memory_maximum: 0,
            line: [0; 4096],
            length: 0,
            overflow: false,
            job: None,
            prompted: false,
            ready_wait: None,
        }
    }
    #[cfg(feature = "authenticated-console")]
    pub fn clear_command(&mut self) {
        for byte in &mut self.line {
            unsafe { core::ptr::write_volatile(byte, 0) };
        }
        self.length = 0;
        self.overflow = false;
        self.prompted = false;
    }
    #[cfg(feature = "authenticated-console")]
    pub fn close_scope(&mut self) -> Result<()> {
        if self.job.is_some() {
            return Err(7);
        }
        for handle in [&mut self.cwd, &mut self.root] {
            if *handle != 0 {
                io::close(*handle)?;
                *handle = 0;
            }
        }
        self.clear_command();
        self.memory_maximum = 0;
        Ok(())
    }
    #[cfg(feature = "authenticated-console")]
    pub fn administrative_job(&self) -> bool {
        self.job
            .as_ref()
            .is_some_and(|j| j.administrative_scope.raw() != 0)
    }
    pub fn prompt_pending(&self) -> bool {
        self.input != 0 && self.job.is_none() && self.ready_wait.is_none() && !self.prompted
    }
    pub fn idle(&self) -> bool {
        self.job.is_none()
    }
    pub fn watches(&self, out: &mut [u8], count: &mut usize, drain_output: bool) {
        for (handle, condition) in [
            (self.input, 1),
            (
                self.job
                    .as_ref()
                    .filter(|j| !j.exited)
                    .map_or(0, |j| j.process),
                8,
            ),
            (
                if drain_output {
                    self.job.as_ref().map_or(0, |j| j.master)
                } else {
                    0
                },
                1 | 4,
            ),
            (
                self.job
                    .as_ref()
                    .filter(|j| j.exited && drain_output)
                    .map_or(0, |j| j.reservation),
                8,
            ),
        ] {
            if handle != 0 {
                out[*count * 16..*count * 16 + 8].copy_from_slice(&handle.to_le_bytes());
                out[*count * 16 + 8..*count * 16 + 16]
                    .copy_from_slice(&(condition as u64).to_le_bytes());
                *count += 1;
            }
        }
    }
    pub fn deadline(&self) -> u64 {
        self.job
            .as_ref()
            .filter(|j| j.deadline != 0 && !j.forced && !j.exited)
            .map_or(u64::MAX, |j| j.deadline)
            .min(self.ready_wait.map_or(u64::MAX, |(_, deadline)| deadline))
    }
    pub fn close(&mut self) -> Result<()> {
        if self.job.is_some() {
            return Err(7);
        }
        for handle in [&mut self.input, &mut self.cwd, &mut self.root] {
            if *handle != 0 {
                io::close(*handle)?;
                *handle = 0;
            }
        }
        Ok(())
    }
}
impl State {
    pub(super) fn close_console(&mut self) -> Result<()> {
        if self.console.input != 0 {
            self.io.invoke(
                services::CONSOLE_INPUT,
                [super::control(), 1, 0, 0, 0, 0, 0],
                &[],
            )?;
        }
        self.console.close()
    }
    pub(super) fn open_console(&mut self) -> Result<()> {
        io::basic(base::AFFINITY, [1, 0, 0, 0, 0, 0, 0])?;
        io::yield_cpu()?;
        self.io.invoke(
            services::CONSOLE_INPUT,
            [super::control(), 0, 0, 0, 0, 0, 0],
            &[],
        )?;
        self.console.input = self.io.value(0);
        #[cfg(feature = "authenticated-console")]
        return self.auth_start();
        #[cfg(not(feature = "authenticated-console"))]
        self.open_engineering_scope()
    }
    #[cfg(not(feature = "authenticated-console"))]
    fn open_engineering_scope(&mut self) -> Result<()> {
        let work = capture::child_directory(&mut self.io, self.root, self.root, "work")?;
        // A private provisioned application scope. Root's exclusive tag keeps
        // inspection possible; no default-user/world or service grants are added.
        self.io.rpc(fs::COMMAND_ACL, [work, 0, 104, 0, 0, 0], &[])?;
        let revision = u64::from_le_bytes(self.io.output[96..104].try_into().unwrap());
        let mut acl = [0u8; 168];
        acl[..4].copy_from_slice(b"PACL");
        acl[4..6].copy_from_slice(&1u16.to_le_bytes());
        acl[6..8].copy_from_slice(&1u16.to_le_bytes());
        acl[8..12].copy_from_slice(&168u32.to_le_bytes());
        acl[14..16].copy_from_slice(&1u16.to_le_bytes());
        acl[12..14].copy_from_slice(&1u16.to_le_bytes());
        acl[16..32].copy_from_slice(&3u128.to_le_bytes());
        acl[32..40].copy_from_slice(&(revision + 1).to_le_bytes());
        acl[40..48].copy_from_slice(&504u64.to_le_bytes());
        acl[72..88].copy_from_slice(&4u128.to_le_bytes());
        acl[88..96].copy_from_slice(&504u64.to_le_bytes());
        acl[104..112].copy_from_slice(&511u64.to_le_bytes());
        acl[136..152].copy_from_slice(&4u128.to_le_bytes());
        acl[152..160].copy_from_slice(&511u64.to_le_bytes());
        self.io
            .rpc(fs::COMMAND_SET_ACL, [work, revision, 168, 0, 0, 0], &acl)?;
        self.console.root = work;
        self.console.cwd = io::basic(base::DUPLICATE, [work, 27, 0, 0, 0, 0, 0])?.args[0];
        if cfg!(feature = "security-crypto-probe") {
            self.io.console("Pingu crypto qualification console. Ordinary jobs use provisioned user 3; cryptotest uses a prepaid non-login service reservation. No authenticated account admission is claimed.")?;
        } else {
            self.io.console("Pingu M05 native command console. Jobs use provisioned user 3 and /work only. Type help.")?;
        }
        #[cfg(feature="admin-console")]
        self.io.console("EXPLICIT ENGINEERING CONTROL IMAGE: service edit/reload/restart/shutdown enabled; not a shipping administrator shell.")?;
        self.io.console("pingu> ")?;
        self.io.rpc(fs::COMMAND_CONSOLE_PROMPT, [0; 6], &[])?;
        self.console.prompted = true;
        // Startup configuration work may migrate normally after the UART route
        // has been programmed by the BSP; all bytes still pass the BSP adapter.
        Ok(())
    }
    #[cfg(not(feature = "authenticated-console"))]
    fn command_job(&mut self, unit: &Unit) -> Result<()> {
        let crypto_probe =
            cfg!(feature = "security-crypto-probe") && unit.word(0) == "/system/bin/cryptotest";
        if crypto_probe
            && (unit.split != 0
                || unit.input.is_some()
                || unit.output.is_some()
                || !(unit.len() == 1 || (unit.len() == 2 && unit.word(1) == "--unready")))
        {
            return Err(1);
        }
        #[cfg(feature = "authenticated-console")]
        let reservation = self.auth_reserve_job(self.console.memory_maximum)?;
        #[cfg(feature = "authenticated-console")]
        let recipient = Some(reservation.raw());
        #[cfg(not(feature = "authenticated-console"))]
        let recipient = None;
        #[cfg(feature = "authenticated-console")]
        let image = io::Owned::new(capture::executable_for_job(
            &mut self.io,
            self.console.root,
            super::control(),
            reservation.raw(),
            "/system/bin/job",
        )?);
        #[cfg(not(feature = "authenticated-console"))]
        let image = io::Owned::new(capture::executable(
            &mut self.io,
            self.root,
            "/system/bin/job",
        )?);
        let mut captured = super::command_plan::CommandPlan::new();
        captured.capture(
            &unit.view(),
            &mut self.io,
            if recipient.is_some() {
                self.console.root
            } else {
                self.root
            },
            self.console.cwd,
            super::control(),
            recipient,
        )?;
        self.io
            .invoke(streams::CREATE, [1, 0, 0, 0, 0, 0, 0], &[])?;
        let master = io::Owned::new(self.io.value(0));
        let slave = io::Owned::new(self.io.value(1));
        let stop = io::Owned::new(io::basic(base::OBJECT_CREATE, [4, 0, 0, 0, 0, 0, 0])?.args[0]);
        #[cfg(not(feature = "authenticated-console"))]
        let (reservation, job_id) = {
            let mut tail = [0u8; 40];
            tail[8..24].copy_from_slice(&3u128.to_le_bytes());
            if crypto_probe {
                tail[..8].copy_from_slice(&1u64.to_le_bytes());
                tail[8..24].copy_from_slice(&2u128.to_le_bytes());
            }
            let handle_quota = unit.word(0) == "handletest" && unit.word(1) == "quota";
            let object_workload = unit.word(0) == "objecttest";
            let task_workload = unit.word(0) == "tasktest";
            let tls_workload = matches!(
                unit.word(0),
                "/system/bin/tlstest" | "/system/bin/tlstest-near"
            );
            let raised_threads = task_workload && unit.word(1) == "threads";
            let object_quota = object_workload && unit.word(1) == "quota";
            tail[32..40].copy_from_slice(&if object_quota { 32u64 } else { 0u64 }.to_le_bytes());
            tail[24..32].copy_from_slice(
                &if handle_quota {
                    128u64
                } else if object_workload && !object_quota {
                    0u64
                } else {
                    65536u64
                }
                .to_le_bytes(),
            );
            // Discover the ordinary-job operation. Legacy RESERVE keeps its
            // guaranteed-byte meaning on kernels without the resource profile.
            let resources = match io::basic(
                base::QUERY,
                [services::FAMILY_ID, 0, 0, 0, services::REVISION, 0, 0],
            ) {
                Ok(query) => query.args[2],
                Err(5 | 15) => 0,
                Err(error) => return Err(error),
            };
            if crypto_probe && resources & (1 << (services::RESERVE_EXT - services::WIRE_BASE)) == 0
            {
                return Err(5);
            }
            let object_policy = !crypto_probe
                && resources & (1 << (services::JOB_CREATE_POLICY - services::WIRE_BASE)) != 0;
            let extended = !crypto_probe
                && resources & (1 << (services::JOB_CREATE_EXT - services::WIRE_BASE)) != 0;
            let resources = !crypto_probe
                && resources & (1 << (services::JOB_CREATE - services::WIRE_BASE)) != 0;
            self.io.invoke(
                if crypto_probe {
                    services::RESERVE_EXT
                } else if object_policy {
                    services::JOB_CREATE_POLICY
                } else if extended {
                    services::JOB_CREATE_EXT
                } else if resources {
                    services::JOB_CREATE
                } else {
                    services::RESERVE
                },
                [
                    super::control(),
                    if crypto_probe {
                        // Qualification of the larger admitted KDF profile plus
                        // measured-library/VM/response headroom; backing is prepaid.
                        160 * 1024 * 1024 / 4096
                    } else if resources {
                        if unit.word(0) == "memtest" && unit.word(1) == "quota" {
                            128
                        } else {
                            self.console.memory_maximum
                        }
                    } else {
                        256
                    },
                    if extended {
                        if handle_quota { 256 } else { 0 }
                    } else {
                        32
                    },
                    if object_policy {
                        if raised_threads {
                            16384
                        } else if task_workload {
                            0
                        } else {
                            2048
                        }
                    } else {
                        4
                    },
                    if object_policy {
                        if task_workload && !raised_threads {
                            0
                        } else {
                            256
                        }
                    } else {
                        4
                    },
                    if task_workload && object_policy {
                        16384
                    } else if tls_workload && object_policy {
                        64
                    } else {
                        8
                    },
                    if task_workload && object_policy {
                        128 * 1024 * 1024
                    } else if tls_workload && object_policy {
                        1024 * 1024
                    } else {
                        65536
                    },
                ],
                if object_policy {
                    &tail
                } else if extended {
                    &tail[..32]
                } else {
                    &tail[..24]
                },
            )?;
            let reservation = io::Owned::new(self.io.value(0));
            let job_id = self.io.value(1);
            (reservation, job_id)
        };
        #[cfg(feature = "authenticated-console")]
        let job_id = {
            self.io.invoke(
                services::INFO,
                [super::control(), reservation.raw(), 0, 0, 0, 0, 0],
                &[],
            )?;
            self.io.value(2)
        };
        #[cfg(feature = "authenticated-console")]
        let recipient_root =
            self.auth_open_for_job(reservation.raw(), self.console.root, 504, b".")?;
        #[cfg(feature = "authenticated-console")]
        let recipient_cwd =
            self.auth_open_for_job(reservation.raw(), self.console.cwd, 504, b".")?;
        #[cfg(feature = "authenticated-console")]
        let (scope_root, scope_cwd) = (recipient_root.raw(), recipient_cwd.raw());
        #[cfg(not(feature = "authenticated-console"))]
        let (scope_root, scope_cwd) = (self.console.root, self.console.cwd);

        let mut input = [0u8; 1216];
        input[..1024].copy_from_slice(&captured.arguments);
        let selected_image = |stage: usize| {
            if captured.plans[stage].image != 0 {
                captured.plans[stage].image
            } else {
                image.raw()
            }
        };
        let selected_script = |stage: usize| {
            if captured.plans[stage].script != 0 {
                captured.plans[stage].script
            } else {
                image.raw()
            }
        };
        for (index, (handle, rights)) in [
            (slave.raw(), 75),
            (slave.raw(), 75),
            (slave.raw(), 75),
            (scope_root, 27),
            (scope_cwd, 27),
            (stop.raw(), 73),
            (image.raw(), 13),
            (selected_image(0), 13),
            (selected_script(0), 9),
            (selected_image(1), 13),
            (selected_script(1), 9),
        ]
        .into_iter()
        .enumerate()
        {
            input[1024 + 16 * index..1032 + 16 * index].copy_from_slice(&handle.to_le_bytes());
            input[1032 + 16 * index..1040 + 16 * index]
                .copy_from_slice(&(rights as u64).to_le_bytes());
        }
        let discovery = if unit.word(0) == "discover" {
            if unit.len() != 2 || unit.split != 0 || unit.input.is_some() || unit.output.is_some() {
                return Err(1);
            }
            let bank = policy().borrow().controller.desired_slot();
            let index = self.effective[bank]
                .iter()
                .take(policy().borrow().counts[bank])
                .position(|t| {
                    core::str::from_utf8(&t.name[..t.name_len])
                        .ok()
                        .and_then(|name| name.strip_suffix(".jsonc"))
                        == Some(unit.word(1))
                })
                .ok_or(15u64)?;
            let instance = policy().borrow().controller.discover(index).ok_or(9u64)?;
            let active = policy()
                .borrow()
                .active
                .iter()
                .flatten()
                .find(|a| a.admission.instance == instance)
                .copied()
                .ok_or(2u64)?;
            if active.public == 0 {
                return Err(15);
            }
            input[1200..1208].copy_from_slice(&active.public.to_le_bytes());
            input[1208..1216].copy_from_slice(&67u64.to_le_bytes());
            true
        } else {
            false
        };
        self.io.invoke(
            services::START,
            [
                super::control(),
                reservation.raw(),
                image.raw(),
                0,
                if discovery { 142 } else { 140 },
                captured.metadata,
                if discovery { 12 } else { 11 },
            ],
            &input[..if discovery { 1216 } else { 1200 }],
        )?;
        let process = self.io.value(0);
        self.console.job = Some(Job {
            process,
            reservation: reservation.take(),
            detached: false,
            master: master.take(),
            stop: stop.take(),
            foreground: 0,
            exited: false,
            output_eof: false,
            deadline: 0,
            forced: false,
            status: 0,
        });
        let master = self.console.job.as_ref().ok_or(2u64)?.master;
        // Foreground control binds the original kernel job and returns a private
        // read-only interrupt observation. Failure kills that admitted job.
        match self
            .io
            .invoke(streams::CONTROL, [master, 3, process, 0, 0, 0, 0], &[])
        {
            Ok(()) => self.console.job.as_mut().ok_or(2u64)?.foreground = self.io.value(0),
            Err(error) => {
                match io::basic(base::JOB_STOP, [process, error, 0, 0, 0, 0, 0]) {
                    Ok(_) | Err(2) => {}
                    Err(status) => return Err(status),
                }
                self.io.diagnostic(
                    "foreground bind failed; admitted job terminated",
                    error,
                    0,
                    policy().borrow().controller.revision(),
                )?;
            }
        }
        let job = self.console.job.as_ref().ok_or(2u64)?;
        policy().borrow_mut().foreground = Some(super::foreground::Foreground::new(
            self.console.input,
            job.process,
            job.master,
            job.stop,
        ));
        self.io.log(format_args!(
            "job: admitted; foreground monitored process={process} job={job_id}\n"
        ))
    }
    pub(super) fn stop_console_job(&mut self) -> Result<()> {
        if let Some(job) = self.console.job.as_mut()
            && !job.exited
            && job.deadline == 0
        {
            self.io.invoke(
                services::CLOSE_JOB,
                [super::control(), job.process, 0, 0, 0, 0, 0],
                &[],
            )?;
            io::basic(base::EVENT_SET, [job.stop, 1, 0, 0, 0, 0, 0])?;
            job.deadline = io::now()?.checked_add(1000).ok_or(1u64)?;
            if let Some(foreground) = &mut policy().borrow_mut().foreground {
                foreground.deadline = job.deadline;
            }
        }
        Ok(())
    }
    fn console_line(&mut self) -> Result<()> {
        let unit = match Unit::parse(&self.console.line[..self.console.length]) {
            Ok(unit) => unit,
            Err(error) => {
                self.io.log(format_args!(
                    "shell: rejected complete command unit: {error:?}"
                ))?;
                return Ok(());
            }
        };
        let command = unit.word(0);
        #[cfg(feature = "authenticated-console")]
        if command == "session" {
            if unit.len() != 1 || unit.split != 0 || unit.input.is_some() || unit.output.is_some() {
                return Err(1);
            }
            return self.auth_status();
        }
        #[cfg(feature = "authenticated-console")]
        if matches!(command, "lock" | "logout" | "exit") {
            if unit.len() != 1 || unit.split != 0 || unit.input.is_some() || unit.output.is_some() {
                return Err(1);
            }
            return if command == "lock" {
                self.auth_lock()
            } else {
                self.auth_logout()
            };
        }

        #[cfg(feature = "security-crypto-probe")]
        if command == "securitytest" {
            if unit.split != 0
                || unit.input.is_some()
                || unit.output.is_some()
                || !(unit.len() == 1
                    || (unit.len() == 2 && matches!(unit.word(1), "--unready" | "--callback")))
            {
                return Err(1);
            }
            return if unit.word(1) == "--callback" {
                self.security_callback_probe()
            } else {
                self.security_probe(unit.len() == 2)
            };
        }
        let builtin = [
            "help",
            "jobs",
            "services",
            "pwd",
            "cd",
            "limit",
            "ready",
            "exit",
            "diagnostic",
            "text",
            "validate",
            "reload",
            "apply",
            "restart",
            "edit",
            "shutdown",
        ]
        .contains(&command);
        if builtin && (unit.split != 0 || unit.input.is_some() || unit.output.is_some()) {
            return Err(5);
        }
        if ["help", "jobs", "services", "pwd", "exit", "diagnostic"].contains(&command)
            && unit.len() != 1
        {
            return Err(1);
        }

        if command == "exit" {
            if unit.len() != 1 {
                return Err(1);
            }
            self.close_console()?;
            return self
                .io
                .console("console closed; supervised services continue");
        }
        if command == "ready" {
            if unit.len() != 2 || unit.split != 0 || unit.input.is_some() || unit.output.is_some() {
                return Err(1);
            }
            let revision = unit.word(1).parse::<u64>().map_err(|_| 1u64)?;
            if revision != policy().borrow().controller.revision() {
                return Err(2);
            }
            self.console.ready_wait = Some((revision, io::now()?.checked_add(5000).ok_or(1u64)?));
            return Ok(());
        }
        #[cfg(feature = "authenticated-console")]
        if command == "help" {
            return self.io.console("Protected text session. Programs: bc, pingsay, echo cat upper wc true false wait write cp mv rm ls mkdir env, chmod u+x/u-x PATH; one pipe and < or >. Builtins: cd pwd limit jobs services diagnostic session lock logout; account, tag, passwd, admin begin/end, audit, runas USER COMMAND; vault status [next|cancel], vault new [session], vault recover ID REVISION, vault use ID (RAM or current/recovered persistent). Application install/update/rebuild/restore/helper/consent also accept -profile with exact native-mask/private0|1/credentials0|1 before the captured command. Status visits at most32 records per page; next resumes only an unchanged session/history. Protected prompts collect passwords separately. Ctrl-] locks even during a foreground job; owner authentication resumes that session.");
        }
        if command == "help" {
            return self.io.console("Literal words, single/double quotes, backslash, one pipe, trailing < and >. Jobs: echo cat upper wc true false wait write cp mv rm ls mkdir env, chmod u+x/u-x PATH, discover SERVICE, or explicit /system/bin and /work executable paths. Builtins: cd pwd jobs services diagnostic text, limit PAGES (next jobs; 0 inherits the domain maximum). Compound commands, expansion and background jobs are rejected before execution. Engineering control: validate reload apply restart edit shutdown (explicit image only).");
        }
        if command == "jobs" {
            return self.io.console("jobs: no foreground job; completed jobs are reaped, with retained resources charged until reclaimed");
        }
        if command == "services" {
            return self.console_services();
        }
        #[cfg(feature = "authenticated-console")]
        if command == "pwd" {
            return self.io.console(
                "cwd: scoped to the authenticated user files; cd / returns to that scope root",
            );
        }
        if command == "pwd" {
            return self
                .io
                .console("cwd: scoped native directory under /work (cd / returns to scope root)");
        }
        if command == "limit" {
            if unit.len() != 2 {
                return Err(1);
            }
            let pages = unit.word(1).parse::<u64>().map_err(|_| 1u64)?;
            if !unit.word(1).bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(1);
            }
            let query = io::basic(
                base::QUERY,
                [services::FAMILY_ID, 0, 0, 0, services::REVISION, 0, 0],
            )?;
            if query.args[2] & (1 << (services::JOB_CREATE - services::WIRE_BASE)) == 0 {
                return Err(5);
            }
            self.console.memory_maximum = pages;
            return self
                .io
                .log(format_args!("job memory maximum={pages} pages\n"));
        }
        if command == "cd" {
            if unit.len() != 2 || unit.split != 0 || unit.input.is_some() || unit.output.is_some() {
                return Err(1);
            }
            #[cfg(feature = "authenticated-console")]
            let next = {
                let job = self.auth.context();
                self.io.invoke(
                    services::REFRESH_USER_JOB,
                    [super::control(), job, self.auth.revision()?, 0, 0, 0, 0],
                    &[],
                )?;
                let path = unit.word(1).as_bytes();
                let mut payload = [0; 4096];
                if path.len() > payload.len() - 8 {
                    return Err(8);
                }
                payload[..8].copy_from_slice(&1u64.to_le_bytes());
                payload[8..8 + path.len()].copy_from_slice(path);
                self.io.rpc(
                    fs::COMMAND_OPEN_CONTEXT_FOR_JOB,
                    [
                        super::control(),
                        job,
                        self.console.root,
                        self.console.cwd,
                        504,
                        path.len() as u64,
                    ],
                    &payload[..8 + path.len()],
                )?;
                io::Owned::new(self.io.value(1))
            };
            #[cfg(not(feature = "authenticated-console"))]
            let next = {
                self.io.rpc(
                    fs::COMMAND_RESOLVE,
                    [
                        self.console.root,
                        self.console.cwd,
                        unit.word(1).len() as u64,
                        504,
                        1,
                        0,
                    ],
                    unit.word(1).as_bytes(),
                )?;
                io::Owned::new(self.io.value(1))
            };
            self.io
                .rpc(fs::COMMAND_INFO, [next.raw(), 0, 0, 0, 0, 0], &[])?;
            if self.io.value(5) != 1 {
                return Err(5);
            }
            io::close(self.console.cwd)?;
            self.console.cwd = next.take();
            return Ok(());
        }
        #[cfg(feature = "authenticated-console")]
        if command == "app" && matches!(unit.word(1), "run" | "run-helper") {
            // Enter capture without reserving the administrative dialog frame.
            return self.application_run(&unit);
        }
        #[cfg(feature = "authenticated-console")]
        match self.auth_management_command(&unit) {
            Ok(true) => return Ok(()),
            Ok(false) => {}
            Err(error) => {
                if self.auth.managing() {
                    self.auth_management_abort(error)?;
                    return Ok(());
                }
                return Err(error);
            }
        }
        if self.console_control(&unit)? {
            return Ok(());
        }
        // Reject builtins in pipelines/redirection and unknown utilities before
        // capture, truncation, process publication or other external effects.
        self.command_job(&unit)
    }
    fn console_services(&mut self) -> Result<()> {
        let bank = policy().borrow().controller.desired_slot();
        for index in 0..policy().borrow().counts[bank] {
            let text = &self.effective[bank][index];
            let name = core::str::from_utf8(&text.name[..text.name_len]).map_err(|_| 1u64)?;
            let instance = policy().borrow().controller.active_instance(index);
            let current = policy()
                .borrow()
                .active
                .iter()
                .flatten()
                .find(|active| Some(active.admission.instance) == instance && !active.exited)
                .copied();
            if let Some(active) = current {
                let (state, revision, _) = policy()
                    .borrow()
                    .controller
                    .status(active.admission.instance)
                    .map_err(|_| 2u64)?;
                self.io.log(format_args!("service {name} state={state:?} desired={} active={revision} instance={} process={} job={}",policy().borrow().controller.revision(),active.admission.instance.raw(),active.identity,active.job))?;
            } else {
                self.io.log(format_args!(
                    "service {name} stopped desired={} error={}",
                    policy().borrow().controller.revision(),
                    self.errors[bank][index]
                ))?;
            }
        }
        Ok(())
    }
    fn console_shell_active(&self) -> bool {
        #[cfg(feature = "authenticated-console")]
        {
            self.auth.active()
        }
        #[cfg(not(feature = "authenticated-console"))]
        {
            true
        }
    }
    pub(super) fn console_turn(&mut self) -> Result<()> {
        if self.console.input == 0 {
            return Ok(());
        }
        if let Some(job) = self.console.job.as_mut() {
            if let Some(foreground) = &policy().borrow().foreground {
                job.deadline = job.deadline.max(foreground.deadline);
                job.forced |= foreground.forced;
            }
            if !job.exited {
                let observation = io::basic(base::INSPECT, [job.process, 0, 0, 0, 0, 0, 0])?;
                if observation.args[0] != 0 {
                    if !job.preserves_published_child(observation.args[1]) {
                        match io::basic(
                            base::JOB_STOP,
                            [job.process, observation.args[1], 0, 0, 0, 0, 0],
                        ) {
                            Ok(_) | Err(2) => {}
                            Err(error) => return Err(error),
                        }
                    }
                    policy().borrow_mut().foreground = None;
                    io::close(job.process)?;
                    job.exited = true;
                    job.status = observation.args[1];
                    job.process = 0;
                    self.io
                        .invoke(streams::CONTROL, [job.master, 4, 0, 0, 0, 0, 0], &[])?;
                    if job.foreground != 0 {
                        io::close(job.foreground)?;
                        job.foreground = 0;
                    }
                }
            }
            for _ in 0..8 {
                #[cfg(feature = "authenticated-console")]
                if (!self.auth.active()
                    || policy()
                        .borrow()
                        .foreground
                        .as_ref()
                        .is_some_and(|f| f.is_protected()))
                    && !self.auth.ending()
                {
                    break;
                }
                match self
                    .io
                    .invoke(streams::READ, [job.master, 512, 0, 0, 0, 0, 0], &[])
                {
                    Ok(()) => {
                        let length = self.io.value(0) as usize;
                        job.output_eof |= self.io.value(1) != 0;
                        if length == 0 {
                            break;
                        }
                        let mut bytes = [0u8; 512];
                        bytes[..length].copy_from_slice(&self.io.output[64..64 + length]);
                        #[cfg(feature = "authenticated-console")]
                        if self.auth.ending() {
                            continue;
                        }
                        self.io.rpc(
                            fs::COMMAND_CONSOLE_WRITE,
                            [length as u64, 0, 0, 0, 0, 0],
                            &bytes[..length],
                        )?;
                    }
                    Err(9 | 14) => break,
                    Err(error) => return Err(error),
                }
            }
            if job.deadline != 0 && !job.exited && !job.forced && io::now()? >= job.deadline {
                io::basic(base::JOB_STOP, [job.process, 6, 0, 0, 0, 0, 0])?;
                job.forced = true;
            }
            if job.exited {
                // No terminal capability or foreground retention may prevent
                // the original application domain from physically retiring.
                let reclaimed = if job.detached {
                    false
                } else {
                    self.io.invoke(
                        services::INFO,
                        [super::control(), job.reservation, 0, 0, 0, 0, 0],
                        &[],
                    )?;
                    self.io.value(1) != 0
                };
                // A detached child owns its ordinary domain membership. Root
                // retires this finite runner's terminal/observation without
                // retaining a controller until the enduring child exits.
                if (reclaimed || job.detached) && job.output_eof {
                    #[cfg(feature = "authenticated-console")]
                    if job.administrative_scope.raw() != 0 {
                        // Keep the original job observer through a deferred
                        // close. Reclamation makes further admissions impossible.
                        match self.io.invoke(
                            services::CLOSE_ADMINISTRATION,
                            [
                                super::control(),
                                job.administrative_scope.raw(),
                                0,
                                0,
                                0,
                                0,
                                0,
                            ],
                            &[],
                        ) {
                            Ok(()) => {}
                            Err(7) => return Ok(()),
                            Err(error) => return Err(error),
                        }
                    }
                    let job = self.console.job.take().ok_or(2u64)?;
                    io::close(job.master)?;
                    io::close(job.stop)?;
                    io::close(job.reservation)?;
                    if job.preserves_published_child(job.status) {
                        self.io.log(format_args!("development runner: exit={} bootstrap=reaped; controller retains original job charges", job.status))?;
                    } else if job.detached {
                        self.io.log(format_args!(
                            "development runner: exit={} bootstrap=reaped; original job stopped",
                            job.status
                        ))?;
                    } else {
                        self.io
                            .log(format_args!("job: exit={} resources=reclaimed", job.status))?;
                    }
                    self.console.prompted = false;
                    #[cfg(feature = "authenticated-console")]
                    if job.administrative_scope.raw() != 0 && self.auth.active() {
                        self.auth_prompt(if self.auth.administrative_scope().is_some() {
                            8
                        } else {
                            9
                        })?;
                    }
                }
            }
        }
        if policy().borrow().controller.shutdown() != crate::supervisor::Shutdown::Running {
            return self.stop_console_job();
        }
        if let Some((revision, deadline)) = self.console.ready_wait {
            let ready = (0..policy().borrow().counts[policy().borrow().controller.desired_slot()])
                .all(|index| {
                    !policy().borrow().controller.service_required(index)
                        || policy()
                            .borrow()
                            .controller
                            .discover(index)
                            .and_then(|instance| policy().borrow().controller.status(instance).ok())
                            .is_some_and(|(_, active, _)| active == revision)
                });
            if ready || io::now()? >= deadline {
                self.console.ready_wait = None;
                self.io.console(if ready {
                    "required revision ready"
                } else {
                    "readiness wait timed out; service state remains available"
                })?;
            }
        }
        if self.console.job.is_none()
            && self.console.ready_wait.is_none()
            && !self.console.prompted
            && self.console_shell_active()
        {
            self.io.console("pingu> ")?;
            self.io.rpc(fs::COMMAND_CONSOLE_PROMPT, [0; 6], &[])?;
            self.console.prompted = true;
        }
        if self.console.job.is_some()
            && policy().borrow().foreground.is_some()
            && self.console_shell_active()
        {
            return Ok(());
        }
        // IRQ readiness is cleared/rearmed only by the empty UART read. Bounded
        // byte work prevents a busy terminal starving service supervision.
        for _ in 0..64 {
            #[cfg(feature = "authenticated-console")]
            if policy()
                .borrow_mut()
                .foreground
                .as_mut()
                .is_some_and(|f| f.take_attention())
            {
                self.auth_lock()?;
            }
            if self.console.input == 0 {
                break;
            }
            self.io.rpc(fs::COMMAND_CONSOLE_READ, [0; 6], &[])?;
            #[cfg(feature = "authenticated-console")]
            if !self.auth.active() {
                let value = self.io.value(2);
                let lost = self.io.value(3) != 0;
                if value == 0 && !lost {
                    break;
                }
                if let Err(error) = self.auth_byte(value.saturating_sub(1) as u8, lost) {
                    self.auth_failed(error)?;
                }
                continue;
            }

            if self.io.value(3) != 0 {
                self.console.overflow = true;
                self.console.length = 0;
                self.io
                    .console("serial input loss/error: command discarded until newline")?;
                self.stop_console_job()?;
            }
            let value = self.io.value(2);
            if value == 0 {
                break;
            }
            let byte = (value - 1) as u8;
            #[cfg(feature = "authenticated-console")]
            {
                if byte == 29 {
                    self.auth_lock()?;
                    break;
                }
            }

            if let Some(job) = self.console.job.as_ref() {
                let master = job.master;
                if !job.exited {
                    match self
                        .io
                        .invoke(streams::WRITE, [master, 1, 0, 0, 0, 0, 0], &[byte])
                    {
                        Ok(()) => {
                            if self.io.value(1) != 0 {
                                self.stop_console_job()?;
                            }
                        }
                        Err(9) => self
                            .io
                            .console("terminal input backpressure; byte rejected")?,
                        Err(14) => self.stop_console_job()?,
                        Err(error) => return Err(error),
                    }
                }
                continue;
            }
            if byte == b'\r' || byte == b'\n' {
                if self.console.length != 0 || self.console.overflow {
                    let result = if self.console.overflow {
                        Err(8)
                    } else {
                        self.console_line()
                    };
                    if let Err(status) = result {
                        self.io.log(format_args!(
                            "shell: command rejected/failed status={status}"
                        ))?;
                    }
                    self.console.length = 0;
                    self.console.overflow = false;
                    self.console.prompted = false;
                    break;
                }
            } else if byte == 8 || byte == 127 {
                self.console.length = self.console.length.saturating_sub(1);
            } else if byte == 3 {
                self.console.length = 0;
                self.console.overflow = false;
                self.console.prompted = false;
                break;
            } else if self.console.length < self.console.line.len() {
                self.console.line[self.console.length] = byte;
                self.console.length += 1;
            } else {
                self.console.overflow = true;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::init::tests::{LOCK, install, values};
    use std::{cell::RefCell, rc::Rc, vec::Vec};
    #[test]
    fn locked_presentation_does_not_wake_for_queued_output_or_a_retired_producer() {
        let mut c = Console::new();
        c.input = 50;
        c.job = Some(Job {
            process: 0,
            reservation: 12,
            detached: false,
            #[cfg(feature = "authenticated-console")]
            administrative_scope: io::Owned::empty(),
            master: 11,
            stop: 13,
            foreground: 0,
            exited: true,
            output_eof: false,
            deadline: 0,
            forced: false,
            status: 0,
        });
        let mut entries = [0u8; 64];
        let mut count = 0;
        c.watches(&mut entries, &mut count, false);
        assert_eq!(count, 1);
        assert_eq!(u64::from_le_bytes(entries[..8].try_into().unwrap()), 50);
        count = 0;
        c.watches(&mut entries, &mut count, true);
        assert_eq!(count, 3);
    }
    #[test]
    fn reclaimed_producer_keeps_master_until_all_backlog_and_eof_precede_prompt() {
        let _guard = LOCK.lock().unwrap();
        for (detached, status, deadline, forced, stop) in [
            (false, 0, 0, false, true),
            (true, 0, 0, false, false),
            (true, 7, 0, false, true),
            (true, 0, 10, false, true),
            (true, 0, 0, true, true),
        ] {
            let expected: Vec<u8> = (0..57620).map(|i| b'A' + (i % 26) as u8).collect();
            let backlog = expected.clone();
            let written = Rc::new(RefCell::new(Vec::new()));
            let output = written.clone();
            let master_closed = Rc::new(RefCell::new(false));
            let closed = master_closed.clone();
            let mut position = 0;
            let mut request_code = 0;
            let stopped = Rc::new(RefCell::new(0));
            let observed_stop = stopped.clone();
            install(move |op, args, bytes, out| {
                match op {
                    base::STATS => values(out, &[0]),
                    base::INSPECT => values(out, &[1, status]),
                    base::JOB_STOP => {
                        assert!(
                            stop,
                            "successful detached runner stopped its live child domain"
                        );
                        assert_eq!(&args[..2], &[10, status]);
                        *observed_stop.borrow_mut() += 1;
                    }
                    streams::CONTROL => {}
                    services::INFO => {
                        assert!(
                            !detached,
                            "detached bootstrap waited for its live child domain"
                        );
                        values(out, &[0, 1]);
                    }
                    streams::READ => {
                        assert!(!*closed.borrow());
                        let length = (backlog.len() - position).min(args[1] as usize);
                        values(out, &[length as u64, u64::from(length == 0)]);
                        out[64..64 + length].copy_from_slice(&backlog[position..position + length]);
                        position += length;
                    }
                    fs::SUBMIT => {
                        request_code = args[0];
                        if request_code == fs::COMMAND_CONSOLE_WRITE {
                            output.borrow_mut().extend_from_slice(bytes);
                        }
                        if request_code == fs::COMMAND_CONSOLE_PROMPT {
                            assert_eq!(position, backlog.len(), "prompt overtook unread output");
                            assert!(*closed.borrow(), "prompt overtook terminal retirement");
                        }
                        values(out, &[700]);
                    }
                    fs::POLL => {
                        values(out, &[0]);
                    }
                    base::CLOSE => {
                        if args[0] == 11 {
                            assert_eq!(
                                position,
                                backlog.len(),
                                "master closed with accepted output queued"
                            );
                            *closed.borrow_mut() = true;
                        }
                    }
                    _ => panic!("unexpected console syscall {op}, request {request_code}"),
                }
                Ok(())
            });
            let mut state = State::new();
            #[cfg(feature = "authenticated-console")]
            state.auth.test_active();
            state.console.input = 50;
            state.console.prompted = true;
            state.console.job = Some(Job {
                process: 10,
                reservation: 12,
                detached,
                #[cfg(feature = "authenticated-console")]
                administrative_scope: io::Owned::empty(),
                master: 11,
                stop: 13,
                foreground: 14,
                exited: false,
                output_eof: false,
                deadline,
                forced,
                status: 0,
            });
            let mut turns = 0;
            while state.console.job.is_some() {
                let before = written.borrow().len();
                state.console_turn().unwrap();
                let after = written.borrow().len();
                // No turn becomes an unbounded drain to mask the retirement defect.
                assert!(after - before <= 4096 + 256);
                turns += 1;
                assert!(turns < 20);
            }
            state.io.flush_logs().unwrap();
            let delivered = written.borrow();
            assert!(delivered.starts_with(&expected));
            let expected_tail = if detached && !stop {
                std::format!(
                    "development runner: exit={status} bootstrap=reaped; controller retains original job chargespingu> "
                )
            } else if detached {
                std::format!(
                    "development runner: exit={status} bootstrap=reaped; original job stoppedpingu> "
                )
            } else {
                std::format!("job: exit={status} resources=reclaimedpingu> ")
            };
            assert_eq!(&delivered[expected.len()..], expected_tail.as_bytes());
            assert_eq!(*stopped.borrow(), u64::from(stop));
            assert!(*master_closed.borrow());
            assert!(turns >= 15);
        }
    }
}

#[cfg(all(test, feature = "authenticated-console"))]
mod scope_retirement_tests {
    use super::*;
    use crate::init::tests::{LOCK, install, values};
    use std::{cell::RefCell, rc::Rc, vec::Vec};
    #[test]
    fn deferred_scope_close_keeps_the_original_job_and_every_control_handle() {
        let _guard = LOCK.lock().unwrap();
        let observed = Rc::new(RefCell::new((0usize, Vec::new())));
        let events = observed.clone();
        install(move |op, args, _, out| {
            let mut s = events.borrow_mut();
            match op {
                services::INFO => values(out, &[1, 1]),
                services::CLOSE_ADMINISTRATION => {
                    assert_eq!(args[1], 88);
                    s.0 += 1;
                    if s.0 == 1 {
                        return Err(7);
                    }
                }
                base::STATS => values(out, &[0]),
                fs::SUBMIT => {
                    assert!(matches!(
                        args[0],
                        fs::COMMAND_CONSOLE_READ | fs::COMMAND_CONSOLE_WRITE
                    ));
                    values(out, &[700]);
                }
                fs::POLL => values(out, &[0]),
                base::CLOSE => s.1.push(args[0]),
                _ => panic!("unexpected op {op}"),
            }
            Ok(())
        });
        let mut state = State::new();
        state.console.input = 50;
        state.console.job = Some(Job {
            process: 0,
            reservation: 12,
            detached: false,
            master: 11,
            stop: 13,
            foreground: 0,
            exited: true,
            output_eof: true,
            deadline: 0,
            forced: false,
            status: 0,
            administrative_scope: io::Owned::new(88),
        });
        state.console_turn().unwrap();
        assert!(state.console.job.is_some());
        assert!(observed.borrow().1.is_empty());
        state.console_turn().unwrap();
        assert!(state.console.job.is_none());
        for handle in [11, 12, 13, 88] {
            assert_eq!(
                observed.borrow().1.iter().filter(|h| **h == handle).count(),
                1
            );
        }
    }
}
