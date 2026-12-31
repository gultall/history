#![cfg_attr(not(test), no_std)]

//! Bootstrap authority and service supervision live in this userspace process.
//! The main continuation owns all jobs, device handles and desktop state. Only
//! the power worker shares process state, through atomics and a semaphore.

#[cfg(not(test))]
#[path = "init/abi.rs"]
mod abi;
#[cfg(not(test))]
#[path = "../core/src/account.rs"]
#[allow(dead_code)] // Init only decodes; the installer uses the same encoder.
mod account;
#[cfg(not(test))]
#[path = "init/account_admin.rs"]
mod account_admin;
#[path = "lib/buffer.rs"]
mod buffer;
#[path = "init/config.rs"]
mod config;
#[cfg(not(test))]
#[path = "../core/src/crc32c.rs"]
mod crc32c;
mod desktop;
mod desktop_geometry;
#[cfg(not(test))]
#[path = "init/desktop_shell.rs"]
mod desktop_shell;
#[cfg(not(test))]
#[path = "init/devices.rs"]
mod devices;
#[cfg(not(test))]
#[path = "lib/fs.rs"]
mod fs;
#[cfg(not(test))]
#[path = "init/greeter.rs"]
mod greeter;
#[cfg(not(test))]
#[path = "init/lock_screen.rs"]
mod lock_screen;
#[cfg(not(test))]
#[path = "init/login.rs"]
mod login;
#[cfg(not(test))]
#[path = "lib/password.rs"]
#[allow(dead_code)] // Salt creation belongs to enrollment.
mod password;
#[cfg(not(test))]
#[path = "init/power.rs"]
mod power;
#[cfg(not(test))]
#[path = "../core/src/runas_audit.rs"]
#[allow(dead_code)] // Shared on-disk codec includes broker-only writing operations.
mod runas_audit;
#[cfg(not(test))]
#[path = "../core/src/runas.rs"]
#[allow(dead_code)] // Shared schema and launch matcher.
mod runas_format;
#[path = "lib/runas_prompt.rs"]
#[allow(dead_code)] // Init consumes requests and sends comparison results.
mod runas_prompt;
#[cfg(not(test))]
#[path = "init/runas_provision.rs"]
mod runas_provision;
#[cfg(not(test))]
#[path = "init/runas_report.rs"]
mod runas_report;
#[cfg(not(test))]
#[path = "init/runasd.rs"]
mod runasd;
#[cfg(not(test))]
use gultall_settings::jsonc;
#[cfg(not(test))]
#[path = "init/runas_state_audit.rs"]
mod runas_state_audit;
#[cfg(not(test))]
#[path = "lib/secret.rs"]
mod secret;
#[cfg(not(test))]
#[path = "init/session.rs"]
mod session;
mod shell_protocol;
#[cfg(not(test))]
#[path = "lib/sign_in.rs"]
#[allow(dead_code)]
mod sign_in;
#[cfg(not(test))]
#[path = "init/sign_in_settings.rs"]
mod sign_in_settings;
#[path = "init/storage.rs"]
mod storage;
#[cfg(not(test))]
#[path = "init/supervisor.rs"]
mod supervisor;
#[cfg(not(test))]
#[path = "../core/src/tags.rs"]
mod tag_format;
#[cfg(not(test))]
#[path = "init/tags.rs"]
mod tags;
#[path = "init/targets.rs"]
mod targets;

use buffer::Buffer;
use desktop::Result;
use storage::{Budget, Storage};

#[cfg(not(test))]
use runtime::*;
#[cfg(not(test))]
mod runtime {
    use super::{
        Budget, Result, Storage, abi, config, desktop, devices, power, supervisor, targets,
    };
    use core::{
        fmt::{self, Write},
        slice,
    };
    pub(super) use desktop::{Handle, status};
    pub(super) use gultall_syscall as p;

    #[panic_handler]
    fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
        diag(format_args!("init: {info}"));
        p::exit_status(1)
    }

    pub(super) fn diag(args: fmt::Arguments<'_>) {
        // One writer per message, including in the power listener. Short
        // records are issued in one write; long names stream without allocation.
        struct Log {
            bytes: [u8; 256],
            used: usize,
        }
        impl Log {
            fn flush(&mut self) -> fmt::Result {
                let mut sent = 0;
                while sent < self.used {
                    let remaining = &self.bytes[sent..self.used];
                    // SAFETY: this writer owns resident bytes through return.
                    let n = unsafe {
                        p::console_write(remaining.as_ptr() as u64, remaining.len() as u64)
                    };
                    if n <= 0 || n as usize > remaining.len() {
                        return Err(fmt::Error);
                    }
                    sent += n as usize;
                }
                self.used = 0;
                Ok(())
            }
        }
        impl Write for Log {
            fn write_str(&mut self, text: &str) -> fmt::Result {
                for byte in text.bytes() {
                    self.bytes[self.used] = byte;
                    self.used += 1;
                    if self.used == self.bytes.len() || byte == b'\n' {
                        self.flush()?;
                    }
                }
                Ok(())
            }
        }
        let mut log = Log {
            bytes: [0; 256],
            used: 0,
        };
        if writeln!(log, "{args}").is_err() {
            p::exit_status(125);
        }
    }

    pub(super) fn stage(operation: u64, message: &str) {
        let rc = abi::report(operation, message);
        if rc < 0 && rc != -114 {
            diag(format_args!("init: startup reporting failed"));
            p::exit_status(1);
        }
    }

    // Published only after the main thread has the foreground console lease.
    static CONSOLE: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

    pub(super) fn recovery_prompt(reason: &str) -> bool {
        let message = reason.get(..40).unwrap_or(reason);
        match abi::report(p::STARTUP_STOP, message) {
            0 => true,
            -19 | -114 => false,
            error => {
                diag(format_args!("init: startup recovery failed ({error})"));
                false
            }
        }
    }

    pub(super) fn fatal(reason: &str) -> ! {
        diag(format_args!("init: startup error: {reason}"));
        let console = CONSOLE.load(core::sync::atomic::Ordering::Acquire);
        if console != 0 && recovery_prompt(reason) {
            loop {
                if let Err(error) = abi::emergency_shell(console == 2) {
                    diag(format_args!("init: recovery shell failed ({error})"));
                    break;
                }
                if !recovery_prompt("Recovery shell exited") {
                    break;
                }
            }
        }
        diag(format_args!("init: FATAL {reason}"));
        p::exit_status(1)
    }

    pub(super) struct Boot {
        pub(super) recovery: bool,
        pub(super) system: Handle,
        pub(super) session: Handle,
        pub(super) manager: Handle,
        pub(super) console: Handle,
        pub(super) environment: p::Environment,
    }

    const SERVICE_DIR: &[u8] = b"/etc/init/services";
    const MACHINE_DIR: &[u8] = b"/data/etc/init/services";
    const LEGACY_MACHINE_DIR: &[u8] = b"/data/etc/init";
    const LEGACY_MACHINE_PREFIX: &[u8] = b"/data/etc/init/";
    const MACHINE_PREFIX: &[u8] = b"/data/etc/init/services/";
    const SERVICE_SUFFIX: &[u8] = b".jsonc";
    const PREFIX: &[u8] = b"/etc/init/services/";
    const TARGET_DIR: &[u8] = b"/etc/init/targets";
    const TARGET_PREFIX: &[u8] = b"/etc/init/targets/";
    const MACHINE_TARGET_DIR: &[u8] = b"/data/etc/init/targets";
    const MACHINE_TARGET_PREFIX: &[u8] = b"/data/etc/init/targets/";
    pub(super) const SHELL: &[u8] = b"/bin/shell";

    pub(super) struct Job {
        pub(super) filename: Storage<u8>,
        pub(super) shipped: bool,
        pub(super) file: ServiceFile,
        pub(super) config: config::Config,
        pub(super) state: supervisor::State,
        #[cfg(init_equal_deadlines)]
        pub(super) restarted: bool,
    }

    impl Job {
        pub(super) fn name(&self) -> &[u8] {
            let start = self
                .filename
                .iter()
                .rposition(|&byte| byte == b'/')
                .unwrap()
                + 1;
            &self.filename[start..self.filename.len() - SERVICE_SUFFIX.len()]
        }

        pub(super) fn path(&self) -> &[u8] {
            &self.file[self.config.path.clone()]
        }
    }

    pub(super) enum ServiceFile {
        Raw(Storage<u8>),
        Merged(gultall_settings::Json),
    }

    impl core::ops::Deref for ServiceFile {
        type Target = [u8];

        fn deref(&self) -> &[u8] {
            match self {
                Self::Raw(bytes) => bytes,
                Self::Merged(json) => json.as_bytes(),
            }
        }
    }

    impl core::ops::DerefMut for ServiceFile {
        fn deref_mut(&mut self) -> &mut [u8] {
            match self {
                Self::Raw(bytes) => bytes,
                Self::Merged(json) => json.as_mut_bytes(),
            }
        }
    }

    enum LoadError {
        Read(i64),
        Merge(i64),
        MissingBase,
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Origin {
        System,
        Machine,
        LegacyMachine,
    }

    struct Name {
        // Sort both sources by the same path prefix and unsigned basename.
        path: Storage<u8>,
        origin: Origin,
    }

    struct Escaped<'a>(&'a [u8]);

    impl fmt::Display for Escaped<'_> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            for &c in self.0 {
                if (32..127).contains(&c) && c != b'\\' {
                    f.write_char(char::from(c))?;
                } else {
                    write!(f, "\\x{c:02x}")?;
                }
            }
            Ok(())
        }
    }

    pub(super) fn job_log(filename: &[u8], message: fmt::Arguments<'_>) {
        let start = filename.iter().rposition(|&byte| byte == b'/').unwrap() + 1;
        let name = &filename[start..filename.len() - SERVICE_SUFFIX.len()];
        diag(format_args!(
            "init service={} file={}: {message}",
            Escaped(name),
            Escaped(filename)
        ));
    }

    pub(super) fn required<T>(result: Result<T>, reason: &str) -> T {
        result.unwrap_or_else(|_| fatal(reason))
    }

    fn read_service(path: &[u8], budget: &mut Budget) -> Result<Storage<u8>> {
        let input = abi::open(
            path,
            p::FS_PROTECTED_SERVICE,
            p::FS_READ | p::FS_METADATA,
            None,
        )?;
        if abi::stat(&input)?.kind != p::FS_FILE_KIND {
            return Err(-22);
        }
        let mut file = Storage::new();
        loop {
            let start = file.len();
            let end = start.checked_add(4096).ok_or(-12)?;
            file.reserve(end.checked_add(1).ok_or(-12)?, budget)?;
            file.resize(end, budget)?;
            let count = abi::read(&input, start, &mut file[start..end])?;
            file.truncate(start + count);
            if count == 0 {
                return Ok(file);
            }
        }
    }

    fn scan_names(
        path: &[u8],
        prefix: &[u8],
        origin: Origin,
        recovery: bool,
        entries: &mut Storage<Name>,
        budget: &mut Budget,
    ) {
        let system = origin == Origin::System;
        let directory = match abi::open(path, p::FS_DIRECTORY, p::FS_ENUMERATE, None) {
            Ok(directory) => directory,
            Err(-2) if !system || path == TARGET_DIR => return,
            Err(error) => {
                diag(format_args!(
                    "init: cannot open {} errno={error}",
                    Escaped(path)
                ));
                fatal("cannot open init configuration directory");
            }
        };
        let mut scratch = Storage::new();
        let mut cookie = 0;
        required(scratch.resize(4096, budget), "directory name allocation");
        loop {
            let entry = match abi::enumerate(&directory, cookie, &mut scratch) {
                Ok(Some(entry)) => entry,
                Ok(None) => break,
                Err(-34) => {
                    let size = required(
                        scratch.len().checked_mul(2).ok_or(-12),
                        "directory name growth",
                    );
                    required(scratch.resize(size, budget), "directory name growth");
                    continue;
                }
                Err(-22) => fatal("invalid directory record"),
                Err(_) => fatal("directory enumeration failed"),
            };
            cookie = entry.next_cookie;
            let name = &scratch[..entry.name_bytes as usize];
            if entry.kind != p::FS_FILE_KIND
                || name.len() <= SERVICE_SUFFIX.len()
                || !name.ends_with(SERVICE_SUFFIX)
                || (recovery && name != b"shell.jsonc")
            {
                continue;
            }
            let mut path = Storage::new();
            required(path.extend(prefix, budget), "job-list allocation");
            required(path.extend(name, budget), "job-list allocation");
            required(
                entries.push(Name { path, origin }, budget),
                "job-list allocation",
            );
        }
    }

    // Heapsort keeps stack usage constant on the boot thread's single-page
    // stack, regardless of how many service files the filesystem supplies.
    fn sort_names(entries: &mut [Name]) {
        fn sift(entries: &mut [Name], mut parent: usize) {
            while parent < entries.len() / 2 {
                let left = 2 * parent + 1;
                let right = left + 1;
                let child = if right < entries.len() && *entries[right].path > *entries[left].path {
                    right
                } else {
                    left
                };
                if *entries[parent].path >= *entries[child].path {
                    break;
                }
                entries.swap(parent, child);
                parent = child;
            }
        }
        for parent in (0..entries.len() / 2).rev() {
            sift(entries, parent);
        }
        for end in (1..entries.len()).rev() {
            entries.swap(0, end);
            sift(&mut entries[..end], 0);
        }
    }

    fn scan(recovery: bool) -> (Storage<Job>, Storage<Job>) {
        let mut budget = Budget::default();
        let mut names = Storage::new();
        scan_names(
            SERVICE_DIR,
            PREFIX,
            Origin::System,
            recovery,
            &mut names,
            &mut budget,
        );
        if !recovery {
            scan_names(
                MACHINE_DIR,
                PREFIX,
                Origin::Machine,
                false,
                &mut names,
                &mut budget,
            );
            scan_names(
                LEGACY_MACHINE_DIR,
                PREFIX,
                Origin::LegacyMachine,
                false,
                &mut names,
                &mut budget,
            );
        }
        sort_names(&mut names);
        #[cfg(init_disappeared)]
        if let Some(name) = names.first()
            && abi::change_path(&name.path, 0, false) != 0
        {
            fatal("test removal failed");
        }
        let mut jobs = Storage::new();
        let mut scoped = Storage::new();
        let mut names = names.iter_mut().peekable();
        #[cfg(any(init_unreadable, init_file_allocation))]
        let mut first = true;
        while let Some(entry) = names.next() {
            let mut system = entry.origin == Origin::System;
            let mut machine = entry.origin == Origin::Machine;
            let mut legacy = entry.origin == Origin::LegacyMachine;
            let mut filename = core::mem::replace(&mut entry.path, Storage::new());
            while let Some(duplicate) = names.next_if(|next| *next.path == *filename) {
                system |= duplicate.origin == Origin::System;
                machine |= duplicate.origin == Origin::Machine;
                legacy |= duplicate.origin == Origin::LegacyMachine;
            }
            #[cfg(init_unreadable)]
            if first {
                abi::test_call(4, 0, 0);
            }
            #[cfg(init_file_allocation)]
            let before = first.then(|| {
                abi::test_call(5, 0, 0);
                budget.remaining = Some(2);
                super::storage::mapped_bytes()
            });
            let loaded = (|| {
                use gultall_settings::MachineService;
                let lower = system
                    .then(|| read_service(&filename, &mut budget))
                    .transpose()
                    .map_err(LoadError::Read)?;
                if !machine && !legacy {
                    return Ok(ServiceFile::Raw(lower.expect("shipped service")));
                }
                let mut machine_path = Storage::new();
                machine_path
                    .extend(
                        if machine {
                            MACHINE_PREFIX
                        } else {
                            LEGACY_MACHINE_PREFIX
                        },
                        &mut budget,
                    )
                    .map_err(LoadError::Read)?;
                machine_path
                    .extend(&filename[PREFIX.len()..], &mut budget)
                    .map_err(LoadError::Read)?;
                if legacy {
                    job_log(
                        &machine_path,
                        if machine {
                            format_args!("supersedes legacy flat machine service")
                        } else {
                            format_args!(
                                "using legacy flat machine service; move to /data/etc/init/services"
                            )
                        },
                    );
                }
                let upper = read_service(&machine_path, &mut budget);
                let selection = upper.map_err(LoadError::Read).and_then(|upper| {
                    gultall_settings::Settings::machine_service(lower.as_deref(), &upper)
                        .map_err(LoadError::Merge)
                });
                match selection {
                    Ok(MachineService::UseSystem) => {
                        job_log(
                            &machine_path,
                            format_args!("collision requires \"override\": true; using OS service"),
                        );
                        Ok(ServiceFile::Raw(
                            lower.expect("collision has a shipped base"),
                        ))
                    }
                    result => {
                        filename = machine_path;
                        match result? {
                            MachineService::Effective(file) => Ok(ServiceFile::Merged(file)),
                            MachineService::MissingBase => Err(LoadError::MissingBase),
                            MachineService::UseSystem => unreachable!(),
                        }
                    }
                }
            })();
            #[cfg(any(init_unreadable, init_file_allocation))]
            {
                first = false;
            }
            let parsed = match loaded {
                Err(LoadError::Read(error)) => {
                    job_log(&filename, format_args!("ERROR read errno={error}; skipped"));
                    None
                }
                Err(LoadError::Merge(error)) => {
                    job_log(
                        &filename,
                        format_args!("ERROR merge errno={error}; skipped"),
                    );
                    None
                }
                Err(LoadError::MissingBase) => {
                    job_log(
                        &filename,
                        format_args!("override has no matching OS service; skipped"),
                    );
                    None
                }
                Ok(mut file) => {
                    match config::parse_service(&mut file, &mut budget, legacy && !machine) {
                        Ok(config) => Some((file, config)),
                        Err(_) => {
                            job_log(
                                &filename,
                                format_args!(
                                    "ERROR invalid JSONC/schema/grant authority or storage exhausted; skipped"
                                ),
                            );
                            None
                        }
                    }
                }
            };
            #[cfg(init_file_allocation)]
            if let Some(bytes) = before {
                budget.remaining = None;
                if parsed.is_some() || super::storage::mapped_bytes() != bytes {
                    fatal("test per-file storage leak");
                }
                abi::test_call(6, 0, 0);
                diag(format_args!(
                    "INIT_TEST per-file rollback exact mapped-bytes"
                ));
            }
            let Some((file, mut config)) = parsed else {
                continue;
            };
            if !config.enabled {
                job_log(&filename, format_args!("disabled"));
            } else {
                job_log(&filename, format_args!("configured"));
            }
            abi::seal_args(&file, &mut config.args);
            let state = if !config.enabled || config.policy == config::Policy::Ignore {
                supervisor::State::Ignored
            } else {
                supervisor::State::Pending
            };
            #[cfg(init_job_allocation)]
            {
                budget.remaining = Some(0);
            }
            let destination = if config.activation == config::Activation::Boot {
                &mut jobs
            } else {
                &mut scoped
            };
            required(
                destination.push(
                    Job {
                        filename,
                        shipped: system,
                        file,
                        config,
                        state,
                        #[cfg(init_equal_deadlines)]
                        restarted: false,
                    },
                    &mut budget,
                ),
                "job-list allocation",
            );
        }
        (jobs, scoped)
    }

    fn scan_targets() -> Result<Storage<targets::Record>> {
        let mut budget = Budget::default();
        let mut paths = Storage::new();
        scan_names(
            TARGET_DIR,
            TARGET_PREFIX,
            Origin::System,
            false,
            &mut paths,
            &mut budget,
        );
        scan_names(
            MACHINE_TARGET_DIR,
            MACHINE_TARGET_PREFIX,
            Origin::Machine,
            false,
            &mut paths,
            &mut budget,
        );
        sort_names(&mut paths);
        let mut records = Storage::new();
        for entry in paths.iter() {
            let (file, target) = (|| {
                let mut file = read_service(&entry.path, &mut budget)?;
                let target = config::parse_target(&mut file, &mut budget)?;
                Ok((file, target))
            })()
            .inspect_err(|error: &i64| {
                diag(format_args!(
                    "init: invalid target file={} errno={error}",
                    Escaped(&entry.path)
                ));
            })?;
            let mut name = Storage::new();
            name.extend(
                &entry.path[entry.path.iter().rposition(|&byte| byte == b'/').unwrap() + 1
                    ..entry.path.len() - SERVICE_SUFFIX.len()],
                &mut budget,
            )?;
            if records
                .iter()
                .any(|record: &targets::Record| *record.name == *name)
            {
                diag(format_args!(
                    "init: duplicate target file={}",
                    Escaped(&entry.path)
                ));
                return Err(-17);
            }
            records.push(targets::Record { name, file, target }, &mut budget)?;
        }
        Ok(records)
    }

    desktop::entry!(supervisor_entry, supervisor_main);

    #[unsafe(no_mangle)]
    extern "C" fn payload_main(startup: &p::Startup) -> ! {
        // The ELF entry stack is one page. Configuration and session
        // preparation can nest filesystem calls with multiple descriptors.
        let worker = required(
            desktop::thread_with_stack(supervisor_entry, startup as *const _ as u64, 64 * 1024),
            "supervisor stack allocation failed",
        );
        // SAFETY: the entry thread retains the startup record and join handle
        // for the entire supervisor lifetime.
        unsafe { p::thread_join(worker.0) };
        fatal("supervisor stopped")
    }

    extern "C" fn supervisor_main(startup: u64) -> ! {
        // SAFETY: the entry thread retains the immutable kernel startup
        // mapping and its counted arrays until this worker exits.
        let startup = unsafe { &*(startup as *const p::Startup) };
        #[cfg(m16_test)]
        {
            // SAFETY: M16 fixture command has only immediate arguments.
            if unsafe { p::raw(0x160, 8, 0, 0) } != 0 {
                fatal("graphics bootstrap sample failed");
            }
        }
        let mut environment = p::Environment::new();
        // SAFETY: startup mappings are supplied by the entry contract above.
        required(
            unsafe { environment.from_startup(startup) },
            "environment import failed",
        );
        if startup.grant_count != 4 {
            fatal("invalid bootstrap grant contract");
        }
        let mode = if startup.argc >= 2 {
            // SAFETY: validated kernel header pins argv and the checked second argument.
            unsafe {
                let argument = *((startup.argv as *const u64).add(1));
                core::ffi::CStr::from_ptr(argument as *const _).to_bytes()
            }
        } else {
            &[]
        };
        let usb_input = startup.argc == 3 && {
            // SAFETY: validated startup pins the three argument pointers and strings.
            unsafe {
                let argument = *((startup.argv as *const u64).add(2));
                core::ffi::CStr::from_ptr(argument as *const _).to_bytes() == b"--usb-input"
            }
        };
        let recovery = mode == b"--recovery";
        required(
            environment.set(
                b"PATH",
                if recovery {
                    b"/bin"
                } else {
                    b"/bin:/usr/local/bin"
                },
            ),
            "initial environment allocation failed",
        );
        if !recovery {
            required(
                environment.set(b"HOME", b"/home/root"),
                "initial environment allocation failed",
            );
        }
        // SAFETY: same bootstrap contract. Exactly four validated records.
        let grants = unsafe { slice::from_raw_parts(startup.grants as *const p::StartupGrant, 4) };
        if grants[0].kind != p::DIRECTORY
            || grants[0].rights != 3
            || grants[1].kind != p::DIRECTORY
            || grants[1].rights != 3
            || grants[2].kind != p::INPUT_MANAGER
            || grants[2].rights != 25
        {
            fatal("invalid bootstrap authority");
        }
        #[cfg(init_seat_held)]
        {
            diag(format_args!("init: held-before-bind qualification gate"));
            required(desktop::sleep(3_000_000_000), "held input gate");
        }
        stage(p::STARTUP_STAGE, "Init configuring default seat");
        let devices = devices::setup(grants[2].handle, usb_input);
        if grants[3].kind != p::CONSOLE_CONTROL {
            fatal("invalid console control");
        }
        let boot = Boot {
            recovery,
            system: Handle(grants[0].handle),
            session: Handle(grants[1].handle),
            manager: Handle(grants[2].handle),
            console: Handle(grants[3].handle),
            environment,
        };
        required(
            status(abi::console(1, boot.console.0, devices.seat.0, 0)),
            "console seat attachment",
        );
        let root = required(
            Handle::new(abi::console(2, boot.console.0, 0, 127)),
            "console root lease",
        );
        required(status(abi::console(3, root.0, 0, 0)), "console root lease");
        CONSOLE.store(
            if mode == b"--installed" { 2 } else { 1 },
            core::sync::atomic::Ordering::Release,
        );
        if recovery {
            recovery_prompt("Could not mount the data volume");
        }
        #[cfg(init_missing_directory)]
        if abi::change_path(SERVICE_DIR, p::FS_REMOVE_DIRECTORY, false) != 0 {
            fatal("test configuration removal failed");
        }
        #[cfg(init_unreadable_directory)]
        abi::test_call(8, 0, 0);
        #[cfg(all(init_observe_wait, not(init_missing_directory)))]
        if abi::change_path(b"/etc/init/services/ignored.jsonc", 0, true) != 0 {
            fatal("test subdirectory creation");
        }
        stage(p::STARTUP_STAGE, "Init reading service configuration");
        diag(format_args!("init: scanning /etc/init/services"));
        let (mut jobs, scoped) = scan(recovery);
        let target_records = if recovery {
            Storage::new()
        } else {
            required(scan_targets(), "invalid init target record")
        };
        let service_definitions = jobs
            .iter()
            .chain(scoped.iter())
            .map(|job| targets::Service {
                name: job.name(),
                file: &job.file,
                config: &job.config,
            });
        let plan = match targets::Plan::resolve(service_definitions, &target_records) {
            Ok(plan) => plan,
            Err(error) => {
                diag(format_args!("init: target resolution failed errno={error}"));
                fatal("invalid init target dependencies");
            }
        };
        let services = supervisor::ScopedServices::new(&scoped, &plan, jobs.len());
        if recovery {
            if jobs.len() != 1
                || jobs[0].config.desktop_role != config::DesktopRole::Generic
                || jobs[0].path() != SHELL
            {
                fatal("invalid recovery shell definition");
            }
            diag(format_args!("init: starting console recovery shell"));
        }
        let power = power::Power::setup();
        // Keep the root lease and bootstrap/device owners live for supervision.
        let desktop_available = jobs.iter().enumerate().any(|(index, job)| {
            job.config.enabled
                && job.config.policy != config::Policy::Ignore
                && job.config.desktop_role == config::DesktopRole::Compositor
                && services.selected(index, job.config.scope)
        });
        let login = if recovery
            || (mode == b"--live" && devices.graphics_path.is_empty())
            || (mode != b"--installed" && !desktop_available)
        {
            super::login::Policy::legacy()
        } else {
            super::login::Policy::boot(
                mode,
                desktop_available,
                services.broker().map(|(_, job)| job),
            )
        };
        supervisor::run(
            &mut jobs,
            &boot,
            &devices,
            &power,
            login,
            services,
            matches!(mode, b"--live" | b"--installed"),
        )
    }
}
