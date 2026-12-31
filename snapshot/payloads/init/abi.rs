//! Init's syscall boundary. All descriptor calls are synchronous and borrow
//! resident buffers until return. Owned handles close on drop.
use super::{Budget, Handle, Job, Result, Storage, p, status};
use core::mem::size_of;

pub(super) fn report(operation: u64, message: &str) -> i64 {
    // SAFETY: immutable, resident message is borrowed until return.
    unsafe { p::startup_report(operation, message.as_ptr() as u64, message.len() as u64) }
}

pub(super) use super::fs::{enumerate, open, read, stat};

/// Receive an init-owned account or settings request with its identity.
pub(super) fn receive_authenticated(
    endpoint: u64,
    buffer: &mut [u8],
) -> Result<(usize, [Option<Handle>; 2], p::MessageSender)> {
    let mut handles = [0u64; 2];
    let mut result = p::AuthenticatedMessageResult::default();
    let descriptor = p::ReceiveExDesc {
        size: size_of::<p::ReceiveExDesc>() as u64,
        version: 1,
        flags: p::RECEIVE_INCLUDE_SENDER,
        endpoint,
        buffer: buffer.as_mut_ptr() as u64,
        bytes: buffer.len() as u64,
        handles: handles.as_mut_ptr() as u64,
        count: handles.len() as u64,
        result: &mut result as *mut _ as u64,
    };
    // SAFETY: the descriptor and all three disjoint outputs stay resident.
    let bytes = status(unsafe { p::message_receive_ex(&descriptor as *const _ as u64) })?;
    Ok((
        bytes as usize,
        handles.map(|value| {
            if value == 0 {
                None
            } else {
                Some(Handle(value))
            }
        }),
        result.sender,
    ))
}

pub(super) fn change_path(path: &[u8], flags: u64, mkdir: bool) -> i64 {
    let d = p::FsPathDesc {
        size: size_of::<p::FsPathDesc>() as u64,
        version: 1,
        flags,
        path: path.as_ptr() as u64,
        path_bytes: path.len() as u64,
    };
    // SAFETY: the descriptor and immutable path remain resident.
    unsafe {
        if mkdir {
            p::fs_mkdir(&d as *const _ as u64)
        } else {
            p::fs_remove(&d as *const _ as u64)
        }
    }
}

pub(super) fn console(operation: u64, handle: u64, argument: u64, rights: u64) -> i64 {
    let d = p::ConsoleDesc {
        size: size_of::<p::ConsoleDesc>() as u64,
        version: 1,
        operation,
        handle,
        argument,
        rights,
        reserved: [0; 2],
    };
    // SAFETY: init uses only immediate-argument console operations with a
    // resident descriptor. In particular this is never HOST_DRAIN.
    unsafe { p::console_session(&d) }
}

pub(super) fn seat(operation: u64, handle: u64, argument: u64, rights: u64) -> i64 {
    let d = p::SeatDesc {
        size: size_of::<p::SeatDesc>() as u64,
        version: 1,
        operation,
        handle,
        argument,
        rights,
        output: 0,
        output_bytes: 0,
    };
    // SAFETY: create, bind and subscribe use only immediate arguments.
    unsafe { p::seat_control(&d) }
}

pub(super) fn wait(handles: &[u64], deadline: Option<u64>) -> Result<Option<p::WaitResult>> {
    let mut output = p::WaitResult::default();
    let d = p::WaitDesc {
        size: size_of::<p::WaitDesc>() as u64,
        version: 1,
        flags: if deadline.is_some() {
            p::WAIT_FINITE_DEADLINE
        } else {
            0
        },
        handles: if handles.is_empty() {
            0
        } else {
            handles.as_ptr() as u64
        },
        count: handles.len() as u64,
        deadline_ns: deadline.unwrap_or(0),
        result: &mut output as *mut _ as u64,
        reserved: 0,
    };
    // SAFETY: descriptor and pinned handles are borrowed with disjoint output.
    match unsafe { p::process_wait(&d as *const _ as u64) } {
        0 => Ok(Some(output)),
        -110 => Ok(None),
        error => Err(error),
    }
}

/// Translate validated argument offsets in place. Job owns the private file
/// mapping, which is immutable and never resized once the offsets are sealed.
pub(super) fn seal_args(file: &[u8], args: &mut [p::Arg]) {
    for arg in args {
        arg.address = file[arg.address as usize..].as_ptr() as u64;
    }
}

#[cfg(m17_test)]
pub(super) fn argument_is(job: &Job, index: usize, expected: &[u8]) -> bool {
    job.config.args.get(index).is_some_and(|arg| {
        let offset = (arg.address - job.file.as_ptr() as u64) as usize;
        job.file[offset..offset + arg.bytes as usize] == *expected
    })
}

/// Init chooses whether to lend the active console or append its output grant.
/// The kernel snapshots all borrowed arguments/environment before publication.
pub(super) fn spawn(
    environment: &p::Environment,
    job: &Job,
    argument_count: usize,
    grants: &[p::Attachment],
    foreground: bool,
    input: Option<(u64, u64)>,
    login: Option<u64>,
) -> Result<Handle> {
    let role = service_role(job);
    spawn_program_as(
        environment,
        job.path(),
        &job.config.args[..argument_count],
        grants,
        foreground,
        input,
        (login, role),
    )
}

/// A malformed service directory must not prevent launching the fixed shell.
/// Installed systems use the same maintenance identity as sign-in fallback.
pub(super) fn emergency_shell(installed: bool) -> Result<()> {
    let mut environment = p::Environment::new();
    environment.set(b"PATH", b"/bin")?;
    let session = if installed {
        Some(Handle::new(super::login::control(
            p::LOGIN_CREATE_MAINTENANCE,
            0,
        ))?)
    } else {
        None
    };
    let shell = spawn_program_as(
        &environment,
        super::SHELL,
        &[p::Arg {
            address: b"shell".as_ptr() as u64,
            bytes: 5,
        }],
        &[],
        true,
        None,
        (
            session.as_ref().map(|s| s.0),
            (!installed).then_some(p::SERVICE_PROTECTED),
        ),
    )?;
    super::diag(format_args!("init: emergency shell active"));
    wait(&[shell.0], None)?;
    if let Some(session) = session {
        super::login::control(p::LOGIN_CLOSE, session.0);
    }
    Ok(())
}

pub(super) fn spawn_recovery_shell(environment: &p::Environment, job: &Job) -> Result<Handle> {
    spawn_program_as(
        environment,
        job.path(),
        &job.config.args,
        &[],
        true,
        None,
        (None, Some(p::SERVICE_PROTECTED)),
    )
}

pub(super) fn service_role(job: &Job) -> Option<u64> {
    if job.config.desktop_role == super::config::DesktopRole::Compositor {
        Some(p::SERVICE_COMPOSITOR)
    } else {
        use super::config::Grant;
        job.config
            .grants
            .iter()
            .find_map(|grant| match grant {
                Grant::CrashConsumer => Some(p::SERVICE_CRASH_CONSUMER),
                Grant::StorageFixture => Some(p::SERVICE_STORAGE_FIXTURE),
                Grant::Greeter => Some(p::SERVICE_GREETER),
                Grant::RunasBroker => Some(p::SERVICE_RUNAS_BROKER),
                _ => None,
            })
            .or_else(|| {
                let protected =
                    job.config.scope != super::config::Scope::Boot && !job.config.grants.is_empty();
                protected.then_some(p::SERVICE_PROTECTED)
            })
    }
}

fn spawn_program_as(
    environment: &p::Environment,
    path: &[u8],
    args: &[p::Arg],
    grants: &[p::Attachment],
    foreground: bool,
    input: Option<(u64, u64)>,
    (login, role): (Option<u64>, Option<u64>),
) -> Result<Handle> {
    let mut budget = Budget::default();
    environment.with_spawn_args(|env| {
        let default = status(console(14, 0, 0, 0))?;
        let mut output = Storage::new();
        let grants = if foreground {
            grants
        } else {
            output.reserve(grants.len().checked_add(1).ok_or(-12)?, &mut budget)?;
            for grant in grants {
                output.push(
                    p::Attachment {
                        handle: grant.handle,
                        rights: grant.rights,
                    },
                    &mut budget,
                )?;
            }
            output.push(
                p::Attachment {
                    handle: default,
                    rights: p::CONSOLE_WRITE | p::CONSOLE_QUERY | p::CONSOLE_PRESENT,
                },
                &mut budget,
            )?;
            &output
        };
        let (input_authority, input_profile) = input.unwrap_or_default();
        let mut d = p::SpawnConsoleDesc {
            base: p::SpawnEnvironmentDesc {
                size: size_of::<p::SpawnConsoleDesc>() as u64,
                version: 3,
                flags: 0,
                path: path.as_ptr() as u64,
                path_bytes: path.len() as u64,
                arguments: args.as_ptr() as u64,
                argument_count: args.len() as u64,
                grants: grants.as_ptr() as u64,
                grant_count: grants.len() as u64,
                environment: env.as_ptr() as u64,
                environment_count: env.len() as u64,
            },
            foreground: if foreground { default } else { 0 },
            console_rights: if foreground { 63 } else { 0 },
            output_grant: if foreground {
                u64::MAX
            } else {
                grants.len() as u64
            },
            input_authority,
            input_profile,
        };
        if let Some(role) = role {
            // SAFETY: the launch arrays remain pinned by this closure.
            return unsafe { spawn_service(streams(d), login.unwrap_or(0), role) };
        }
        // SAFETY: all counted arrays and their backing bytes are resident and
        // immutable until the loader returns. Callers keep grant owners live.
        Handle::new(unsafe {
            if let Some(session) = login {
                d.base.size = size_of::<p::SpawnLoginDesc>() as u64;
                d.base.version = 5;
                let login = p::SpawnLoginDesc {
                    base: streams(d),
                    session,
                };
                p::process_spawn(&login as *const _ as u64)
            } else {
                p::process_spawn(&d as *const _ as u64)
            }
        })
    })
}

/// Start only the packaged Open helper with the authenticated login's
/// ordinary principal. The caller supplied neither an executable for init
/// to resolve nor any grant except the request carrier and reply endpoints.
pub(super) fn spawn_desktop_open(
    environment: &p::Environment,
    session: u64,
    directory: u64,
    carrier: u64,
    reply: u64,
) -> Result<()> {
    let path = b"/bin/open";
    let arguments = [p::Arg {
        address: path.as_ptr() as u64,
        bytes: path.len() as u64,
    }];
    let grants = [
        p::Attachment {
            handle: directory,
            rights: p::LOOKUP,
        },
        p::Attachment {
            handle: carrier,
            rights: p::RECEIVE,
        },
        p::Attachment {
            handle: reply,
            rights: p::SEND,
        },
    ];
    environment.with_spawn_args(|env| {
        let descriptor = streams(p::SpawnConsoleDesc {
            base: p::SpawnEnvironmentDesc {
                size: size_of::<p::SpawnServiceDesc>() as u64,
                version: 6,
                flags: 0,
                path: path.as_ptr() as u64,
                path_bytes: path.len() as u64,
                arguments: arguments.as_ptr() as u64,
                argument_count: arguments.len() as u64,
                grants: grants.as_ptr() as u64,
                grant_count: grants.len() as u64,
                environment: env.as_ptr() as u64,
                environment_count: env.len() as u64,
            },
            foreground: 0,
            console_rights: 0,
            output_grant: 0,
            input_authority: 0,
            input_profile: 0,
        });
        // SAFETY: the descriptor and its arrays remain resident and immutable.
        drop(unsafe { spawn_service(descriptor, session, p::SERVICE_PROTECTED) }?);
        Ok(())
    })
}

pub(super) fn streams(base: p::SpawnConsoleDesc) -> p::SpawnStreamsDesc {
    p::SpawnStreamsDesc {
        base,
        stdin_handle: 0,
        stdout_handle: 0,
        stderr_handle: 0,
    }
}

/// # Safety
/// The descriptor and every borrowed input remain resident until spawn returns.
pub(super) unsafe fn spawn_service(
    mut base: p::SpawnStreamsDesc,
    session: u64,
    role: u64,
) -> Result<Handle> {
    base.base.base.size = size_of::<p::SpawnServiceDesc>() as u64;
    base.base.base.version = 6;
    let desc = p::SpawnServiceDesc {
        base: p::SpawnLoginDesc { base, session },
        role,
    };
    #[cfg(m38c_protected_oom_test)]
    if role == p::SERVICE_RUNAS_BROKER {
        // SAFETY: fixture calls take immediate words and allocation faults
        // affect this task only. Spawn borrows the same valid descriptor.
        unsafe {
            let fixture = |op, value| p::raw(0x15e, op, value, 0);
            let before = fixture(35, 0);
            assert!(before > 0);
            for frames in [0, 2, 8] {
                assert_eq!(fixture(10, frames), 0);
                let result = p::process_spawn((&raw const desc) as u64);
                assert_eq!(fixture(11, 0), 0);
                assert_eq!(result, -12);
                assert_eq!(fixture(35, 0), before);
            }
        }
        super::diag(format_args!(
            "M38C protected broker spawn rollback: handles stable"
        ));
    }
    // SAFETY: the caller guarantees all borrowed input is valid for the call.
    Handle::new(unsafe { p::process_spawn((&raw const desc) as u64) })
}

#[cfg(any(
    init_observe_wait,
    init_storage_test,
    init_race_before,
    init_race_after,
    init_race_construct,
    init_race_publish,
    init_unreadable,
    init_unreadable_directory
))]
pub(super) fn test_call(operation: u64, handle: u64, stage: u64) -> i64 {
    // SAFETY: opt-in init fixture ABI takes immediate words only.
    unsafe { p::raw(0x151, operation, handle, stage) }
}

#[cfg(m17_test)]
pub(super) fn desktop_test(operation: u64, handle: u64) -> i64 {
    // SAFETY: opt-in desktop fixture ABI takes immediate words only.
    unsafe { p::raw(0x15e, operation, handle, 0) }
}
