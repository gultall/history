//! Opt-in guest probes for process-bound installer review authority.

use crate::{Text, desktop};
use core::{fmt::Write, mem::size_of};
use gultall_syscall as p;

pub(super) fn request(startup: &p::Startup) -> Option<i32> {
    // SAFETY: caller keeps the immutable kernel startup record alive.
    let mode = unsafe { desktop::argument(startup, 1) }?;
    let expected = match mode {
        b"--check-foreign-review" => -13,
        b"--check-retired-review" => -116,
        _ => return None,
    };
    // SAFETY: the same startup record owns the optional ID argument.
    let id = unsafe { desktop::argument(startup, 2) }
        .and_then(|bytes| core::str::from_utf8(bytes).ok())
        .and_then(|text| text.parse::<u64>().ok());
    Some(match id {
        Some(id) if p::install_review_confirm(id) == expected => {
            if expected == -116
                && super::execute::write_proof(b"m38c-review-retired-proof", b"stale").is_err()
            {
                return Some(1);
            }
            0
        }
        _ => 1,
    })
}

pub(super) fn check_unrelated(id: u64) -> desktop::Result<()> {
    let path = b"/bin/bitblast";
    let mut argument = Text::<24>::new();
    write!(argument, "{id}").map_err(|_| -75)?;
    let args = [
        b"bitblast".as_slice(),
        b"--check-foreign-review",
        argument.bytes(),
    ]
    .map(|bytes| p::Arg {
        address: bytes.as_ptr() as u64,
        bytes: bytes.len() as u64,
    });
    let spawn = p::SpawnEnvironmentDesc {
        size: size_of::<p::SpawnEnvironmentDesc>() as u64,
        version: 2,
        flags: 0,
        path: path.as_ptr() as u64,
        path_bytes: path.len() as u64,
        arguments: args.as_ptr() as u64,
        argument_count: args.len() as u64,
        grants: 0,
        grant_count: 0,
        environment: 0,
        environment_count: 0,
    };
    // SAFETY: immutable descriptor, path and argument records remain readable.
    let child = desktop::Handle::new(unsafe { p::process_spawn(&spawn as *const _ as u64) })?;
    let mut result = p::WaitResult::default();
    let wait = p::WaitDesc {
        size: size_of::<p::WaitDesc>() as u64,
        version: 1,
        flags: p::WAIT_FINITE_DEADLINE,
        handles: &child.0 as *const _ as u64,
        count: 1,
        deadline_ns: p::monotonic_time().saturating_add(5_000_000_000),
        result: &mut result as *mut _ as u64,
        reserved: 0,
    };
    // SAFETY: descriptor and owned completion remain live with a disjoint output.
    desktop::status(unsafe { p::process_wait(&wait as *const _ as u64) })?;
    if result.kind != p::PROCESS_EXITED || result.status != 0 {
        return Err(-5);
    }
    Ok(())
}
