//! Installed qualification lane for a fixed ELF under a live "never" rule.
//! The production daemon does not accept this operation.

use super::{
    Handle, Result,
    buffer::Buffer,
    desktop,
    journal::Journal,
    p,
    runas_audit::{Admission, Outcome, RequestId, Verification, checksum},
    runas_format, status,
};
use core::mem::size_of;
use runas_format::{Authentication, Request};

const PATH: &[u8] = b"/bin/write";
const SCRIPT: &[u8] = b"/data/etc/m37-runasd-script";
const SLOT: u64 = 1;

fn argument(bytes: &[u8]) -> p::Arg {
    p::Arg {
        address: bytes.as_ptr() as u64,
        bytes: bytes.len() as u64,
    }
}

pub(super) fn dispatch(
    endpoint: u64,
    sender: &p::MessageSender,
    operation: u8,
) -> Result<(u64, u64)> {
    status(p::runas_check_sender(endpoint, sender))?;
    if sender.transition != 0 || sender.origin != sender.effective {
        return Err(-13);
    }
    let journal = Journal::new(endpoint, SLOT, true);
    if operation == 6 {
        let (admission, outcome) = journal.recover()?;
        if admission.origin != sender.origin || admission.caller != sender.effective {
            return Err(-13);
        }
        return Ok(match outcome {
            None => (1, 0),
            Some(Outcome::Launched(pid)) => (2, pid),
            Some(Outcome::NotLaunched(error)) => (3, error as u64),
        });
    }
    let path = if operation == 8 { SCRIPT } else { PATH };
    let write_arguments = [
        argument(b"write"),
        argument(b"m37-runasd-proof"),
        argument(b"brokered"),
    ];
    let script_arguments = [argument(path)];
    let arguments = if operation == 8 {
        &script_arguments[..]
    } else {
        &write_arguments[..]
    };
    launch(
        endpoint,
        sender,
        operation,
        Invocation {
            target: b"Administrator",
            path,
            arguments,
        },
    )
}

fn pause(endpoint: u64, sender: &p::MessageSender) -> Result<(u64, u64)> {
    while p::runas_check_sender(endpoint, sender) == 0 {
        desktop::sleep(20_000_000)?;
    }
    Err(-125)
}

struct Invocation<'a> {
    target: &'a [u8],
    path: &'a [u8],
    arguments: &'a [p::Arg],
}

fn assignment(prefix: &[u8], value: &[u8]) -> Result<Buffer<u8>> {
    let mut bytes = Buffer::new();
    bytes.reserve(prefix.len().checked_add(value.len()).ok_or(-75)?)?;
    for &byte in prefix.iter().chain(value) {
        bytes.push(byte);
    }
    Ok(bytes)
}

fn launch(
    endpoint: u64,
    sender: &p::MessageSender,
    operation: u8,
    Invocation {
        target: name,
        path,
        arguments,
    }: Invocation<'_>,
) -> Result<(u64, u64)> {
    let deadline = p::monotonic_time().saturating_add(120_000_000_000);
    let context = p::runas_launch_context(endpoint, sender)?;
    let mut target = [0; 16];
    let reservation = Handle::new(p::runas_reserve_target(endpoint, name, &mut target))?;
    let witness = Handle::new(p::runas_capture_executable(
        endpoint,
        reservation.0,
        sender,
        path,
        true,
    ))?;
    let (mut policy, binding) = super::policy_snapshot(endpoint)?;
    let request = Request {
        caller: sender.effective,
        target,
        direct: sender.effective == sender.origin && sender.transition == 0,
        protected_path: Some(path),
    };
    if runas_format::authorization(&mut policy, &request)? != Some(Authentication::Never) {
        return Err(-13);
    }
    let home = assignment(b"HOME=/home/", name)?;
    let user = assignment(b"USER=", name)?;
    let logname = assignment(b"LOGNAME=", name)?;
    let environment = [
        argument(&home),
        argument(&user),
        argument(&logname),
        argument(b"PATH=/bin:/usr/local/bin"),
    ];
    let descriptor = p::LoginBrokerTestDesc {
        size: size_of::<p::LoginBrokerTestDesc>() as u64,
        version: 3,
        flags: 0,
        operation: p::LOGIN_BROKER_TEST_SPAWN,
        witness: witness.0,
        terminal: sender.terminal,
        session_epoch: context.verification,
        terminal_epoch: context.terminal_verification,
        job_epoch: context.job_generation,
        deadline: if operation == 7 { 0 } else { deadline },
        arguments: arguments.as_ptr() as u64,
        argument_count: arguments.len() as u64,
        environment: environment.as_ptr() as u64,
        environment_count: environment.len() as u64,
        policy_generation: binding[2],
    };

    let mut identity = [0; 24];
    status(p::runas_audit_identity(endpoint, &mut identity))?;
    // SAFETY: this is the native daemon process and the call takes no pointers.
    let utc_seconds = status(unsafe { p::wall_time() })
        .ok()
        .map(|seconds| seconds as i64);
    let record = Admission {
        id: RequestId {
            boot: identity[..16].try_into().unwrap(),
            broker: u64::from_le_bytes(identity[16..].try_into().unwrap()),
            sequence: 1,
        },
        parent: None,
        session: sender.session,
        terminal: sender.terminal,
        client: sender.process,
        event_ns: p::monotonic_time(),
        utc_seconds,
        policy: binding[2],
        verification: Verification::Waived,
        origin: sender.origin,
        caller: sender.effective,
        target,
        path_bytes: path.len() as u64,
        path_checksum: checksum(path),
    };
    let journal = Journal::new(endpoint, SLOT, true);
    let header = journal.admit(&record, path)?;
    if operation == 3 {
        return pause(endpoint, sender);
    }
    // SAFETY: the descriptor and counted argv and env slices remain resident.
    let completion = unsafe { p::login_broker_test_spawn(&descriptor) };
    let child = p::login_broker_test_published(witness.0);
    match (completion, child) {
        (wait, pid) if wait > 0 && pid > 0 => {
            if operation == 4 {
                return pause(endpoint, sender);
            }
            journal.finish(&header, Outcome::Launched(pid as u64))?;
            if operation == 5 {
                return pause(endpoint, sender);
            }
            Ok((wait as u64, pid as u64))
        }
        (error, -2) if error < 0 => {
            journal.finish(&header, Outcome::NotLaunched(error))?;
            Err(error)
        }
        _ => Err(-5),
    }
}
