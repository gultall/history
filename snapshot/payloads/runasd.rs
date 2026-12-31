#![no_std]

//! Session broker. Its only startup authority is the authenticated request
//! endpoint, owned and shut down by init.

#[path = "lib/buffer.rs"]
mod buffer;
#[path = "runasd/command.rs"]
mod command;
#[path = "../core/src/crc32c.rs"]
mod crc32c;
#[path = "runasd/denials.rs"]
mod denials;
mod desktop;
#[path = "runasd/journal.rs"]
mod journal;
#[path = "../core/src/jsonc.rs"]
#[allow(dead_code)] // Shared tokenizer supports the other JSONC consumers.
mod jsonc;
#[cfg(m37a_runas_native_test)]
#[path = "runasd/native_test.rs"]
mod native_test;
#[path = "../core/src/runas_audit.rs"]
mod runas_audit;
#[path = "../core/src/runas.rs"]
#[allow(dead_code)] // Shared parser provides host-side APIs beyond broker use.
mod runas_format;
#[path = "lib/runas_prompt.rs"]
#[allow(dead_code)] // The broker sends requests and consumes verifier results.
mod runas_prompt;

use buffer::Buffer;
use core::mem::size_of;
use desktop::{Handle, Result, status};
#[cfg(m38c_lifecycle_test)]
#[path = "qualification/boot_reporting.rs"]
mod boot_reporting;
use gultall_syscall as p;

struct Request {
    operation: u8,
    reply: Option<Handle>,
    payload: Option<Handle>,
    sender: p::MessageSender,
}

fn receive(endpoint: u64) -> Result<Request> {
    let mut operation = 0;
    let mut handles = [0; 2];
    let mut result = p::AuthenticatedMessageResult::default();
    let descriptor = p::ReceiveExDesc {
        size: size_of::<p::ReceiveExDesc>() as u64,
        version: 1,
        flags: p::RECEIVE_INCLUDE_SENDER | p::RECEIVE_NONBLOCK,
        endpoint,
        buffer: (&mut operation as *mut u8) as u64,
        bytes: 1,
        handles: handles.as_mut_ptr() as u64,
        count: handles.len() as u64,
        result: (&mut result as *mut p::AuthenticatedMessageResult) as u64,
    };
    // SAFETY: the descriptor and three disjoint outputs are resident.
    let bytes = status(unsafe { p::message_receive_ex((&descriptor as *const _) as u64) })?;
    Ok(Request {
        operation: if bytes == 1 { operation } else { 0 },
        reply: (handles[0] != 0).then(|| Handle(handles[0])),
        payload: (handles[1] != 0).then(|| Handle(handles[1])),
        sender: result.sender,
    })
}

fn forget(endpoint: u64, sender: &p::MessageSender) -> i64 {
    let mut partition = [0; 16];
    partition[..8].copy_from_slice(&sender.terminal.to_le_bytes());
    let descriptor = p::LoginDesc {
        size: size_of::<p::LoginDesc>() as u64,
        version: 1,
        operation: p::LOGIN_RUNAS_FORGET,
        handle: endpoint,
        account: sender.process,
        partition,
        home_generation: sender.session,
        ..p::LoginDesc::default()
    };
    // SAFETY: the descriptor is resident and uses immediate selectors only.
    unsafe { p::login_control(&descriptor) }
}

fn serve(endpoint: u64, channels: [u64; 2]) -> Result<()> {
    let mut commands = command::Commands::new(endpoint, channels);
    loop {
        commands.tick();
        let Request {
            operation,
            reply,
            payload,
            sender,
        } = match receive(endpoint) {
            Err(-32 | -13 | -125) => return Ok(()),
            Err(-11 | -12) => {
                desktop::sleep(20_000_000)?;
                continue;
            }
            other => other?,
        };
        let Some(reply) = reply else { continue };
        if operation == command::ISSUE {
            let response = if payload.is_none() {
                commands.allocate(sender)
            } else {
                let mut response = [0; 40];
                response[..8].copy_from_slice(&(-22i64).to_le_bytes());
                response
            };
            if desktop::send(reply.0, &response, None).is_err() {
                desktop::shutdown(reply.0);
            }
            continue;
        }
        if matches!(operation, command::SUBMIT | command::QUERY | command::ACK) {
            let response = payload.map_or_else(
                || command::Reply::from(-22),
                |payload| commands.dispatch(operation, sender, payload.0),
            );
            if desktop::send(reply.0, &response.encode(), None).is_err() {
                desktop::shutdown(reply.0);
            }
            continue;
        }
        #[cfg(m37a_runas_native_test)]
        if matches!(operation, 13 | 14 | 16)
            && let Some(payload) = payload.as_ref()
        {
            let response = commands
                .dispatch(command::SUBMIT, sender, payload.0)
                .encode();
            if operation == 13 && response[..8] == [0; 8] {
                desktop::shutdown(reply.0);
                return Ok(());
            }
            if matches!(operation, 14 | 16) && response[..8] == (-115i64).to_le_bytes() {
                commands.inject_pending_failure(sender, operation == 16);
            }
            if desktop::send(reply.0, &response, None).is_err() {
                desktop::shutdown(reply.0);
            }
            continue;
        }
        #[cfg(m37a_runas_native_test)]
        if matches!(operation, 2..=8) {
            let mut response = [0; 24];
            let launch = match (operation, payload) {
                (2..=8, None) => native_test::dispatch(endpoint, &sender, operation),
                _ => Err(-22),
            };
            match launch {
                Ok((completion, process)) => {
                    response[8..16].copy_from_slice(&completion.to_le_bytes());
                    response[16..].copy_from_slice(&process.to_le_bytes());
                }
                Err(error) => response[..8].copy_from_slice(&error.to_le_bytes()),
            }
            if desktop::send(reply.0, &response, None).is_err() {
                desktop::shutdown(reply.0);
            }
            continue;
        }
        let result = match (operation, payload) {
            #[cfg(m37a_runas_native_test)]
            (15, None) => commands.release_comparison(&sender),
            #[cfg(not(m37a_runas_audit_test))]
            (1, None) => forget(endpoint, &sender),
            #[cfg(m37a_runas_audit_test)]
            (1, None) => qualify_forget(endpoint, &sender).map_or_else(|error| error, |()| 0),
            _ => -22,
        };
        if operation == 1 && result == 0 {
            commands.forget(&sender);
        }
        if desktop::send(reply.0, &result.to_le_bytes(), None).is_err() {
            desktop::shutdown(reply.0);
        }
    }
}

#[cfg(m37a_runas_audit_test)]
fn qualify_forget(endpoint: u64, sender: &p::MessageSender) -> Result<()> {
    status(p::runas_check_sender(endpoint, sender))?;
    let stale = p::MessageSender {
        session: sender.session ^ (1 << 63),
        ..*sender
    };
    if p::runas_check_sender(endpoint, &stale) != -116 {
        return Err(-5);
    }
    let before = p::runas_launch_context(endpoint, sender)?;
    status(forget(endpoint, sender))?;
    let after = p::runas_launch_context(endpoint, sender)?;
    if after.verification != before.verification
        || after.job_generation != before.job_generation
        || after.terminal_verification <= before.terminal_verification
    {
        return Err(-5);
    }
    qualify_reservation(endpoint, sender)?;
    let mut short = [0x7f];
    let mut binding = [0; 3];
    if p::runas_policy_read(endpoint, &mut short, &mut binding) != -34
        || short != [0x7f]
        || binding != [0; 3]
    {
        return Err(-5);
    }
    let (mut policy, binding) = policy_snapshot(endpoint)?;
    runas_format::validate(&mut policy)?;
    let mut outside = [0xff; p::RUNAS_AUDIT_SLOT_BYTES];
    if p::runas_denial_read(endpoint, p::RUNAS_DENIAL_SLOT_COUNT, &mut outside) != -28
        || p::runas_denial_write(endpoint, p::RUNAS_DENIAL_SLOT_COUNT, &outside) != -28
        || outside != [0xff; p::RUNAS_AUDIT_SLOT_BYTES]
    {
        return Err(-5);
    }
    let mut first = [0; p::RUNAS_AUDIT_SLOT_BYTES];
    if status(p::runas_audit_read(endpoint, 0, &mut first))? == 0
        && p::runas_denial_write(endpoint, 0, &first) != -11
    {
        return Err(-5);
    }
    status(p::runas_audit_reserve(endpoint))?;
    qualify_audit(endpoint, binding)?;
    qualify_denial(endpoint)
}

#[cfg(m37a_runas_audit_test)]
fn qualify_reservation(endpoint: u64, sender: &p::MessageSender) -> Result<()> {
    let mut admin = [0; 16];
    let mut ordinary = [0; 16];
    let admin_reservation = Handle::new(p::runas_reserve_target(
        endpoint,
        b"Administrator",
        &mut admin,
    ))?;
    let ordinary_reservation =
        Handle::new(p::runas_reserve_target(endpoint, b"alice", &mut ordinary))?;
    if admin == [0; 16] || ordinary == [0; 16] || admin == ordinary {
        return Err(-74);
    }
    let mut missing = [0; 16];
    if p::runas_reserve_target(endpoint, b"runasd-unknown-account", &mut missing) != -2
        || p::runas_reserve_target(endpoint, b"Administrator/..", &mut missing) != -22
        || missing != [0; 16]
    {
        return Err(-5);
    }
    for target in [admin_reservation.0, ordinary_reservation.0] {
        let witness = Handle::new(p::runas_capture_executable(
            endpoint,
            target,
            sender,
            b"/bin/write",
            true,
        ))?;
        status(p::runas_revalidate_executable(witness.0))?;
    }
    let tagged = p::runas_capture_executable(
        endpoint,
        ordinary_reservation.0,
        sender,
        b"/data/shared/m37-tagged-runas",
        false,
    );
    // The first request runs before the fixture installs the tagged executable.
    if tagged != -2 {
        let witness = Handle::new(tagged)?;
        status(p::runas_revalidate_executable(witness.0))?;
    }
    Ok(())
}

fn policy_snapshot(endpoint: u64) -> Result<(buffer::Buffer<u8>, [u64; 3])> {
    let size = usize::try_from(status(p::runas_policy_size(endpoint))?).map_err(|_| -75)?;
    if size <= 1 {
        return Err(-74);
    }
    let mut binding = [0; 3];
    let mut bytes = buffer::Buffer::new();
    bytes.reserve(size)?;
    for _ in 0..size {
        bytes.push(0);
    }
    let read = usize::try_from(status(p::runas_policy_read(
        endpoint,
        &mut bytes,
        &mut binding,
    ))?)
    .map_err(|_| -75)?;
    if read != size || binding.contains(&0) {
        return Err(-74);
    }
    Ok((bytes, binding))
}

#[cfg(m37a_runas_audit_test)]
fn qualify_audit(endpoint: u64, binding: [u64; 3]) -> Result<()> {
    const MAGIC: &[u8; 16] = b"M37A-AUDIT-TEST\0";
    let mut slot = [0; p::RUNAS_AUDIT_SLOT_BYTES];
    if p::runas_audit_write(endpoint, p::RUNAS_AUDIT_SLOT_COUNT, &slot) != -28 {
        return Err(-5);
    }
    let counter = match status(p::runas_audit_read(endpoint, 0, &mut slot))? {
        0 | 512 if slot == [0; p::RUNAS_AUDIT_SLOT_BYTES] => {
            slot[..16].copy_from_slice(MAGIC);
            0
        }
        512 if &slot[..16] == MAGIC => u64::from_le_bytes(slot[16..24].try_into().unwrap()),
        _ => return Err(-74),
    };
    slot[16..24].copy_from_slice(&counter.checked_add(1).ok_or(-75)?.to_le_bytes());
    for (field, value) in slot[24..48].as_chunks_mut::<8>().0.iter_mut().zip(binding) {
        *field = value.to_le_bytes();
    }
    match status(p::runas_audit_write(endpoint, 0, &slot))? {
        512 => Ok(()),
        _ => Err(-5),
    }
}

#[cfg(m37a_runas_audit_test)]
fn qualify_denial(endpoint: u64) -> Result<()> {
    const MAGIC: &[u8; 16] = b"M37A-DENIAL-TEST";
    let mut slot = [0; p::RUNAS_AUDIT_SLOT_BYTES];
    let count = match status(p::runas_denial_read(endpoint, 0, &mut slot))? {
        0 => {
            slot[..16].copy_from_slice(MAGIC);
            0
        }
        512 if &slot[..16] == MAGIC => u64::from_le_bytes(slot[16..24].try_into().unwrap()),
        _ => return Err(-74),
    };
    slot[16..24].copy_from_slice(&count.checked_add(1).ok_or(-75)?.to_le_bytes());
    match status(p::runas_denial_write(endpoint, 0, &slot))? {
        512 => Ok(()),
        _ => Err(-5),
    }
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    #[cfg(m38c_lifecycle_test)]
    boot_reporting::assert_denied(b"M38C runasd boot report denied\n");
    if startup.grant_count != 3 {
        return 1;
    }
    // SAFETY: native entry provides the kernel's resident startup record.
    let grants = [0, 1, 2].map(|index| unsafe { startup.grant(index) });
    if grants.contains(&0) {
        return 1;
    }
    // Reserve a managed stack for journal cells and nested codec calls.
    const BROKER_STACK: u64 = 32 * 1024;
    let result = desktop::thread_with_stack(serve_entry, grants.as_ptr() as u64, BROKER_STACK)
        .and_then(|worker| {
            // SAFETY: the worker receives an immediate handle in this process.
            status(unsafe { p::thread_join(worker.0) })
        });
    i32::from(result != Ok(0))
}

desktop::entry!(serve_entry, serve_worker);

extern "C" fn serve_worker(grants: u64) -> ! {
    // SAFETY: payload_main retains the resident grant array through join.
    let [endpoint, requests, replies] = unsafe { *(grants as *const [u64; 3]) };
    let status = u64::from(serve(endpoint, [requests, replies]).is_err());
    // SAFETY: the server has released its request handles before exit.
    unsafe { p::thread_exit(status) }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    desktop::panic_log("runasd", info)
}
