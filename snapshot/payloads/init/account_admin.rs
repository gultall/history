//! One init-owned worker serves the exclusive active login. The greeter's
//! verifier has joined before this worker can run. The scope fences new
//! requests at logout and the supervisor joins the worker before sign-in.
use super::{
    Budget, Handle, Result, Storage, abi, account, desktop, login, p, password, runas_prompt,
    status,
};
use core::{
    mem::size_of,
    sync::atomic::{AtomicBool, Ordering},
};

const STATE: &[u8] = b"/data/state";
const DATABASE: &[u8] = b"accounts";
const INTENT: &[u8] = b"account-intent";
const INTENT_STAGING: &[u8] = b".account-intent-staging";
pub(super) const PENDING: &[u8] = b"/data/state/account-intent";
#[path = "../lib/identity_wire.rs"]
mod identity_wire;
use identity_wire::{ACCOUNT_NAME, ACCOUNT_UUID, NAME_REPLY, TAG_NAME};
#[path = "../lib/clock_wire.rs"]
mod clock_wire;
#[path = "../lib/document_open_wire.rs"]
#[allow(dead_code)] // The signed-in helper owns the carrier payload schema.
mod document_open_wire;

const SERVICE: &[u8] = b"account-management";
const PACKET_BYTES: usize = clock_wire::PACKET_BYTES;
const SECRET_BYTES: usize = clock_wire::PASSWORD_BYTES;
const ENABLE_ADMIN: u8 = 9;
const DISABLE_ADMIN: u8 = 10;
const ADMIN_STATUS: u8 = 11;
const REPLACE_POLICY: u8 = 12;
const AUDIT_LAUNCH: u8 = 13;
const AUDIT_DENIAL: u8 = 14;
const AUDIT_FUND: u8 = 15;
const AUDIT_REPORT: u8 = 16;
const POLICY_EXPORT: u8 = 17;
const RUNAS_STATUS: u8 = 18;
const SIGN_IN_STATUS: u8 = 19;
#[path = "../lib/user_manager_wire.rs"]
pub(super) mod manager;
use manager::{
    ADD_MEMBERSHIP, REMOVE_MEMBERSHIP, REQUIRE_PASSWORD_CHANGE, RESET_PASSWORD, SET_FULL_NAME,
    SNAPSHOT,
};
// The original administrative operations occupy 1 through 19. Check the
// shared wire modules together because IPC dispatch uses one opcode space.
const _: () = {
    let operations = [
        ACCOUNT_NAME,
        TAG_NAME,
        clock_wire::SET_CLOCK,
        clock_wire::SET_ZONE,
        document_open_wire::OPERATION,
        RESET_PASSWORD,
        REQUIRE_PASSWORD_CHANGE,
        SNAPSHOT,
        SET_FULL_NAME,
        ADD_MEMBERSHIP,
        REMOVE_MEMBERSHIP,
        ACCOUNT_UUID,
    ];
    let mut i = 0;
    while i < operations.len() {
        assert!(operations[i] > SIGN_IN_STATUS);
        let mut prior = 0;
        while prior < i {
            assert!(operations[prior] != operations[i]);
            prior += 1;
        }
        i += 1;
    }
};
// The intent uses the account record codec, with this impossible provisioned
// binding. The placeholder is replaced before publishing an account record.
const UNBOUND: account::Home = account::Home {
    inode: u32::MAX,
    generation: u32::MAX,
};

struct Packet([u8; PACKET_BYTES]);

impl Drop for Packet {
    fn drop(&mut self) {
        password::erase(&mut self.0);
    }
}

struct Work {
    endpoint: u64,
    session: u64,
    directory: u64,
    environment: p::Environment,
    installed: bool,
    paired_live_data: bool,
    prompts: Option<u64>,
    closing: AtomicBool,
}

pub(super) struct Service {
    endpoint: Handle,
    worker: Handle,
    data: desktop::Mapping,
    prompts: Option<Handle>,
}

pub(super) const PROMPT_BYTES: usize = runas_prompt::REQUEST_BYTES + 1;

pub(super) fn prompt_action(operation: u8) -> Option<&'static [u8]> {
    Some(match operation {
        ENABLE_ADMIN => b"Enable Administrator sign-in",
        DISABLE_ADMIN => b"Disable Administrator sign-in",
        REPLACE_POLICY => b"Replace the Run As policy",
        AUDIT_FUND => b"Restore Run As audit storage",
        clock_wire::SET_CLOCK => b"Set the system clock",
        RESET_PASSWORD | REQUIRE_PASSWORD_CHANGE => b"Reset a local user's password",
        _ => return None,
    })
}

impl Service {
    pub(super) fn start(
        session: u64,
        directory: u64,
        installed: bool,
        paired_live_data: bool,
        environment: &p::Environment,
    ) -> Result<Self> {
        let environment = environment.try_clone()?;
        let endpoint = Handle::new(login::control(p::LOGIN_ACCOUNT_ENDPOINT, session))?;
        let prompts = installed
            .then(|| desktop::endpoint(1, PROMPT_BYTES, 1))
            .transpose()?;
        let data = desktop::Mapping::new(size_of::<Work>())?;
        let descriptor = p::PublishDesc {
            size: 64,
            version: 1,
            flags: 0,
            directory,
            name: SERVICE.as_ptr() as u64,
            name_bytes: SERVICE.len() as u64,
            object: endpoint.0,
            rights: p::SEND,
        };
        // SAFETY: publication copies the resident descriptor and counted name.
        let binding = Handle::new(unsafe { p::object_publish(&descriptor as *const _ as u64) })?;
        let ptr = data.ptr.as_ptr().cast::<Work>();
        // SAFETY: the private mapping has space and alignment for this value.
        unsafe {
            ptr.write(Work {
                endpoint: endpoint.0,
                session,
                directory,
                environment,
                installed,
                paired_live_data,
                prompts: prompts.as_ref().map(|handle| handle.0),
                closing: AtomicBool::new(false),
            })
        };
        match desktop::thread_with_stack(entry, ptr as u64, 64 * 1024) {
            Ok(worker) => Ok(Self {
                endpoint,
                worker,
                data,
                prompts,
            }),
            Err(error) => {
                // SAFETY: the private binding handle identifies this publication.
                unsafe {
                    p::object_unlink(binding.0);
                    // No worker was published. Drop the owned environment.
                    ptr.drop_in_place();
                }
                Err(error)
            }
        }
    }

    pub(super) fn prompt_channel(&self) -> Option<u64> {
        self.prompts.as_ref().map(|handle| handle.0)
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        // SAFETY: start initialized the aligned mapping and the worker has no
        // mutable reference to Work. The release pairs with worker admission.
        unsafe { self.data.ptr.cast::<Work>().as_ref() }
            .closing
            .store(true, Ordering::Release);
        desktop::shutdown(self.endpoint.0);
        // SAFETY: endpoint, control handle and Work remain owned through join.
        if unsafe { p::thread_join(self.worker.0) } != 0 {
            super::fatal("account worker join failed");
        }
        // SAFETY: initialization completed and the reader has joined.
        unsafe { self.data.ptr.cast::<Work>().as_ptr().drop_in_place() };
    }
}

desktop::entry!(entry, worker);

extern "C" fn worker(pointer: u64) -> ! {
    // SAFETY: the owner retains the initialized Work through worker join.
    let work = unsafe { &*(pointer as *const Work) };
    while !work.closing.load(Ordering::Acquire) {
        let mut request = Packet([0; PACKET_BYTES]);
        let (len, [reply, policy], sender) =
            match abi::receive_authenticated(work.endpoint, &mut request.0) {
                Ok(record) => record,
                Err(-12) => {
                    if desktop::sleep(20_000_000).is_err() {
                        break;
                    }
                    continue;
                }
                Err(_) => break,
            };
        let Some(reply) = reply else { continue };
        let operation = request.0[0];
        if operation == document_open_wire::OPERATION {
            let result = if len == 1
                && sender.transition == 0
                && sender.effective != [0; 16]
                && sender.effective == sender.origin
                && live(work, &sender)
            {
                policy.as_ref().ok_or(-22).and_then(|carrier| {
                    abi::spawn_desktop_open(
                        &work.environment,
                        work.session,
                        work.directory,
                        carrier.0,
                        reply.0,
                    )
                    .map_err(|error| match error {
                        -2 | -8 | -13 | -20 | -125 => -107,
                        error => error,
                    })
                })
            } else {
                Err(-107)
            };
            // The signed-in helper owns the reply once spawn succeeds.
            if let Err(error) = result {
                let _ = desktop::send(reply.0, &error.to_le_bytes(), None);
            }
            continue;
        }
        if matches!(operation, ACCOUNT_NAME | TAG_NAME) {
            let mut output = [0; NAME_REPLY];
            let result = if len != PACKET_BYTES || policy.is_some() {
                Err(-22)
            } else if !live(work, &sender) {
                Err(-13)
            } else {
                identity_name(&sender, &request, &mut output)
            };
            output[..8].copy_from_slice(&result.unwrap_or_else(|error| error).to_le_bytes());
            if desktop::send(reply.0, &output, None).is_err() {
                desktop::shutdown(reply.0);
            }
            continue;
        }
        if operation == SNAPSHOT {
            let result = if len == PACKET_BYTES
                && policy.is_none()
                && request.0[1..].iter().all(|&byte| byte == 0)
                && live(work, &sender)
            {
                snapshot(work, &sender)
            } else {
                Err(-13)
            };
            if send_report(reply.0, result).is_err() {
                desktop::shutdown(reply.0);
            }
            continue;
        }
        if matches!(operation, AUDIT_REPORT | POLICY_EXPORT) {
            let result = if len == PACKET_BYTES
                && policy.is_none()
                && request.0[1..].iter().all(|&byte| byte == 0)
            {
                owner_report(work, &sender, operation)
            } else {
                Err(-22)
            };
            drop(request);
            if send_report(reply.0, result).is_err() {
                desktop::shutdown(reply.0);
            }
            continue;
        }
        if matches!(operation, AUDIT_LAUNCH | AUDIT_DENIAL | AUDIT_FUND) {
            let mut output = [0; 8 + p::RUNAS_AUDIT_SLOT_BYTES];
            let (header, cell) = output.split_first_chunk_mut::<8>().unwrap();
            let result = if len == PACKET_BYTES && policy.is_none() && live(work, &sender) {
                audit(work, &sender, &mut request, cell.try_into().unwrap())
            } else {
                Err(-13)
            };
            *header = result
                .map_or_else(|error| error, |bytes| bytes as i64)
                .to_le_bytes();
            drop(request);
            let bytes = if operation == AUDIT_FUND {
                &output[..8]
            } else {
                &output[..]
            };
            if desktop::send(reply.0, bytes, None).is_err() {
                desktop::shutdown(reply.0);
            }
            continue;
        }
        let result = if len == PACKET_BYTES && live(work, &sender) && operation == ACCOUNT_UUID {
            if policy.is_some() {
                Err(-22)
            } else {
                account_uuid(&sender, &request)
            }
        } else if len == PACKET_BYTES && live(work, &sender) {
            apply(work, &sender, &mut request, policy.as_ref())
        } else {
            Err(-13)
        };
        drop(request);
        let mut bytes = [0u8; 24];
        match result {
            Ok(uuid) => bytes[8..].copy_from_slice(&uuid),
            Err(error) => bytes[..8].copy_from_slice(&error.to_le_bytes()),
        }
        let descriptor = p::MessageDesc {
            size: 48,
            version: 1,
            flags: 0,
            endpoint: reply.0,
            buffer: bytes.as_ptr() as u64,
            bytes: if (4..=8).contains(&operation)
                || matches!(
                    operation,
                    ADMIN_STATUS | RUNAS_STATUS | SIGN_IN_STATUS | ACCOUNT_UUID
                ) {
                24
            } else {
                8
            },
        };
        // SAFETY: the result and descriptor remain resident through the send.
        if unsafe { p::message_send(&descriptor as *const _ as u64) } < 0 {
            desktop::shutdown(reply.0);
        }
    }
    desktop::thread_exit()
}

fn snapshot(work: &Work, sender: &p::MessageSender) -> Result<Storage<u8>> {
    use manager::*;

    let store = login::Store::load()?;
    let caller = store.sender(sender)?;
    let administer = work.installed && store.administrative_credential(sender).is_ok();
    let automatic = store.configured_automatic_id()?;
    let mut bytes = Storage::new();
    let mut budget = Budget::default();
    let mut users = 0u32;
    bytes.extend(&[0; HEADER_BYTES], &mut budget)?;
    for record in &store.records[..] {
        let entry = account::Account::decode(record).map_err(login::invalid)?;
        if !administer && entry.uuid != caller.uuid {
            continue;
        }
        let mut row = [0; USER_BYTES];
        row[..16].copy_from_slice(&entry.uuid);
        row[16..20].copy_from_slice(&entry.id.to_le_bytes());
        for (present, bit) in [
            (entry.enabled, ENABLED),
            (entry.id == store.header.owner, OWNER),
            (entry.id == account::ADMIN_ID, ADMIN),
            (entry.must_change_password, NEEDS_PASSWORD),
            (Some(entry.id) == automatic, AUTOMATIC),
            (entry.home.is_some(), HOME),
        ] {
            if present {
                row[20] |= bit;
            }
        }
        row[21] = entry.name.len() as u8;
        row[24..24 + entry.name.len()].copy_from_slice(entry.name);
        if work.installed {
            row[22] = read_full_name(entry.uuid, &mut row[56..])? as u8;
        }
        bytes.extend(&row, &mut budget)?;
        users = users.checked_add(1).ok_or(-75)?;
    }
    let (tags, members) = super::tags::Store::load(&store)?.manager_snapshot(
        (!administer).then_some(caller.uuid),
        &mut bytes,
        &mut budget,
    )?;
    bytes[..4].copy_from_slice(&users.to_le_bytes());
    bytes[4..8].copy_from_slice(&tags.to_le_bytes());
    bytes[8..12].copy_from_slice(&members.to_le_bytes());
    bytes[12] = u8::from(administer);
    Ok(bytes)
}

fn name_leaf(uuid: [u8; 16]) -> [u8; 42] {
    let mut leaf = *b"full-name-00000000000000000000000000000000";
    let digits = b"0123456789abcdef";
    for (i, byte) in uuid.iter().enumerate() {
        leaf[10 + 2 * i] = digits[(byte >> 4) as usize];
        leaf[11 + 2 * i] = digits[(byte & 15) as usize];
    }
    leaf
}

fn read_full_name(uuid: [u8; 16], output: &mut [u8]) -> Result<usize> {
    let mut path = *b"/data/state/full-name-00000000000000000000000000000000";
    path[12..].copy_from_slice(&name_leaf(uuid));
    let (file, stat) = match login::private_file(&path) {
        Ok(value) => value,
        Err(-2) => return Ok(0),
        Err(error) => return Err(error),
    };
    let count = usize::try_from(stat.bytes).map_err(|_| -74)?;
    let value = output.get_mut(..count).ok_or(-74)?;
    login::read_exact(&file, 0, value)?;
    if !full_name(value) {
        return Err(-74);
    }
    Ok(count)
}

fn full_name(name: &[u8]) -> bool {
    name.len() <= manager::FULL_NAME_BYTES
        && core::str::from_utf8(name).is_ok_and(|text| text.chars().all(|ch| !ch.is_control()))
}

fn set_full_name(
    work: &Work,
    store: &login::Store,
    sender: &p::MessageSender,
    uuid: [u8; 16],
    name: &[u8],
) -> Result<()> {
    if !full_name(name) {
        return Err(-22);
    }
    if !store
        .find(|entry| entry.uuid == uuid)
        .is_some_and(|entry| entry.enabled && entry.id != account::ADMIN_ID)
    {
        return Err(-2);
    }
    login::check_sender(work.session, sender)?;
    gultall_settings::replace_machine_file(STATE, &name_leaf(uuid), name)
}

fn owner_report(work: &Work, sender: &p::MessageSender, operation: u8) -> Result<Storage<u8>> {
    use super::runas_state_audit::{Attempt, Event};
    if !work.installed || !live(work, sender) {
        return Err(-13);
    }
    let store = login::Store::load()?;
    store.administrative_credential(sender)?;
    let event = if operation == AUDIT_REPORT {
        Event::InspectJournal
    } else {
        Event::ExportPolicy
    };
    let attempt = Attempt::record(event, sender, [0; 16])?;
    let result = if operation == AUDIT_REPORT {
        super::runas_report::audit(work.session)
    } else {
        super::runas_provision::policy_bytes()
    }
    .and_then(|bytes| {
        if live(work, sender) {
            Ok(bytes)
        } else {
            Err(-125)
        }
    });
    attempt.finish(result.as_ref().map(|_| ()).map_err(|error| *error))?;
    result
}

fn send_report(reply: u64, result: Result<Storage<u8>>) -> Result<()> {
    let staged = result.and_then(|bytes| {
        if bytes.is_empty() {
            return Ok((0, None));
        }
        let carrier = desktop::endpoint(1, bytes.len(), 0)?;
        desktop::send(carrier.0, &bytes, None)?;
        Ok((bytes.len() as i64, Some(carrier)))
    });
    match staged {
        Ok((length, carrier)) => desktop::send(
            reply,
            &length.to_le_bytes(),
            carrier
                .as_ref()
                .map(|carrier| p::Attachment {
                    handle: carrier.0,
                    rights: p::RECEIVE,
                })
                .as_ref(),
        ),
        Err(error) => desktop::send(reply, &error.to_le_bytes(), None),
    }
}

fn audit(
    work: &Work,
    sender: &p::MessageSender,
    request: &mut Packet,
    cell: &mut [u8; p::RUNAS_AUDIT_SLOT_BYTES],
) -> Result<u64> {
    use super::runas_state_audit::{Attempt, Event};
    if !work.installed {
        return Err(-13);
    }
    let store = login::Store::load()?;
    store.administrative_credential(sender)?;
    let operation = request.0[0];
    if operation == AUDIT_FUND {
        let length = usize::from(request.0[34]);
        let secret = request.0[36..]
            .get_mut(..length)
            .filter(|secret| secret.len() <= SECRET_BYTES)
            .ok_or(-22)?;
        let proof = reauthenticate(work, &store, sender, operation, secret)?;
        let attempt = Attempt::record(Event::FundJournal, sender, [0; 16])?;
        let result = admit_request(work, sender, proof)
            .and_then(|()| status(p::runas_audit_reserve(work.session)).map(|_| ()));
        attempt.finish(result)?;
        return Ok(0);
    }
    if request.0[1] != 8 || request.0[10..].iter().any(|&byte| byte != 0) {
        return Err(-22);
    }
    let slot = u64::from_le_bytes(request.0[2..10].try_into().unwrap());
    let attempt = Attempt::record(Event::InspectJournal, sender, [0; 16])?;
    let result = if !live(work, sender) {
        Err(-125)
    } else if operation == AUDIT_LAUNCH {
        status(p::runas_audit_read(work.session, slot, cell))
    } else {
        status(p::runas_denial_read(work.session, slot, cell))
    };
    attempt.finish(result.map(|_| ()))?;
    result
}

fn account_uuid(sender: &p::MessageSender, request: &Packet) -> Result<[u8; 16]> {
    let length = usize::from(request.0[1]);
    let (name, trailing) = request.0[2..].split_at_checked(length).ok_or(-22)?;
    if (name != account::ADMIN_NAME && !account::ordinary_name(name))
        || trailing.iter().any(|&byte| byte != 0)
    {
        return Err(-22);
    }
    let store = login::Store::load()?;
    store.sender(sender)?;
    // Tombstones retain a unique name and UUID, so callers can remove their rules.
    store
        .find(|entry| entry.name == name)
        .map(|entry| entry.uuid)
        .ok_or(-2)
}

fn identity_name(
    sender: &p::MessageSender,
    request: &Packet,
    reply: &mut [u8; NAME_REPLY],
) -> Result<i64> {
    let bytes = &request.0;
    if bytes[1] != 16 || bytes[18..].iter().any(|&byte| byte != 0) {
        return Err(-22);
    }
    let id = bytes[2..18].try_into().unwrap();
    let accounts = login::Store::load()?;
    accounts.sender(sender)?;
    if bytes[0] == ACCOUNT_NAME {
        let account = accounts.find(|account| account.uuid == id).ok_or(-2)?;
        let name = account.name;
        reply[8..8 + name.len()].copy_from_slice(name);
        Ok(name.len() as i64)
    } else {
        let store = super::tags::Store::load(&accounts)?;
        store.write_name(id, &mut reply[8..]).map(|len| len as i64)
    }
}

fn apply(
    work: &Work,
    sender: &p::MessageSender,
    request: &mut Packet,
    policy: Option<&Handle>,
) -> Result<[u8; 16]> {
    let (header, secrets) = request.0.split_at_mut(clock_wire::PASSWORD_OFFSET);
    let operation = header[0];
    if !matches!(
        operation,
        1..=REPLACE_POLICY
            | RUNAS_STATUS
            | SIGN_IN_STATUS
            | clock_wire::SET_CLOCK
            | clock_wire::SET_ZONE
            | RESET_PASSWORD
            | REQUIRE_PASSWORD_CHANGE
            | SET_FULL_NAME
            | ADD_MEMBERSHIP
            | REMOVE_MEMBERSHIP
    ) {
        return Err(-13);
    }
    let (name, padding) = header[2..34]
        .split_at_checked(header[1] as usize)
        .ok_or(-22)?;
    if padding.iter().any(|&byte| byte != 0) {
        return Err(-22);
    }
    let (current, new) = secrets.split_at_mut(SECRET_BYTES);
    let (current, current_pad) = current
        .split_at_mut_checked(header[34] as usize)
        .ok_or(-22)?;
    let (new, new_pad) = new.split_at_mut_checked(header[35] as usize).ok_or(-22)?;
    if current_pad
        .iter()
        .chain(new_pad.iter())
        .any(|&byte| byte != 0)
    {
        return Err(-22);
    }
    let mut store = login::Store::load()?;
    store.sender(sender)?;
    #[cfg(m37a_account_test)]
    if operation == ADMIN_STATUS
        && name == b"retire-direct"
        && current.is_empty()
        && new.is_empty()
        && work.installed
        && sender.effective == sender.origin
        && sender.transition == 0
        && live(work, sender)
    {
        let mut administrator = store.sender(sender)?;
        if administrator.id != account::ADMIN_ID {
            return Err(-13);
        }
        administrator.enabled = false;
        administrator.verifier = None;
        let disabled = administrator.encode().map_err(login::invalid)?;
        // The single login slot prevents an owner login from coexisting with
        // this installed direct Administrator session. Exercise the actual
        // disable commit and retirement path once the test desktop is active.
        commit_administrator(work, &mut store, disabled, false)?;
        super::diag(format_args!(
            "M37a active direct Administrator retirement committed"
        ));
        return Ok([0; 16]);
    }
    let live_timezone =
        !work.installed && work.paired_live_data && operation == clock_wire::SET_ZONE;
    if !matches!(operation, 1 | 6) {
        if !work.installed && !live_timezone {
            return Err(-13);
        }
        store.administrative_credential(sender)?;
    }
    if operation == REPLACE_POLICY {
        if name.len() != 8 || !new.is_empty() {
            return Err(-22);
        }
        let size = u64::from_le_bytes(name.try_into().unwrap());
        update_policy(work, &store, sender, current, policy.ok_or(-22)?, size)?;
        return Ok([0; 16]);
    }
    if policy.is_some() {
        return Err(-22);
    }
    if operation == clock_wire::SET_ZONE {
        // The second counted field carries the zone ID. The database path is
        // read from machine configuration and cannot be supplied over IPC.
        if !name.is_empty()
            || sender.transition != 0
            || sender.account != u64::from(store.header.owner)
        {
            return Err(-13);
        }
        let id = gultall_settings::timezone::Id::parse(new)?;
        let delay = p::monotonic_time().saturating_add(450_000_000);
        let proof = match reauthenticate(work, &store, sender, operation, current) {
            Ok(proof) => proof,
            Err(error) => {
                desktop::sleep_until(delay)?;
                return Err(error);
            }
        };
        admit_request(work, sender, proof)?;
        gultall_settings::timezone::save(id)?;
        return Ok([0; 16]);
    }
    if operation == clock_wire::SET_CLOCK {
        if name.len() != 8 || !new.is_empty() {
            return Err(-22);
        }
        let delay = p::monotonic_time().saturating_add(450_000_000);
        let proof = match reauthenticate(work, &store, sender, operation, current) {
            Ok(proof) => proof,
            Err(error) => {
                desktop::sleep_until(delay)?;
                return Err(error);
            }
        };
        admit_request(work, sender, proof)?;
        let mut descriptor = p::LoginDesc {
            size: size_of::<p::LoginDesc>() as u64,
            version: 1,
            operation: p::LOGIN_SET_CLOCK,
            handle: work.session,
            account: sender.process,
            home_generation: sender.session,
            ..p::LoginDesc::default()
        };
        descriptor.partition[..8].copy_from_slice(name);
        // SAFETY: init uses a resident descriptor and its private login control
        // handle after checks tied to this request and its authenticated sender.
        status(unsafe { p::login_control(&descriptor) })?;
        return Ok([0; 16]);
    }
    if operation == SIGN_IN_STATUS {
        if !name.is_empty() || !current.is_empty() || !new.is_empty() {
            return Err(-22);
        }
        let administrator = store
            .find(|entry| entry.id == account::ADMIN_ID)
            .ok_or(-74)?;
        let mut reply = [0; 16];
        reply[0] = u8::from(administrator.enabled);
        return Ok(reply);
    }
    if operation == RUNAS_STATUS {
        if !name.is_empty() || !current.is_empty() || !new.is_empty() {
            return Err(-22);
        }
        let mut reply = [0; 16];
        let generation = p::runas_policy_update(p::RUNAS_POLICY_GENERATION, 0);
        if generation < 0 && generation != -11 {
            return Err(generation);
        }
        reply[0] =
            if store.header.provisioning != account::Provisioning::ReadyV1 || generation == -11 {
                0
            } else {
                match super::runas_provision::policy_bytes() {
                    Err(-2) => 1,
                    Err(-13 | -74) => 2,
                    Err(error) => return Err(error),
                    Ok(mut bytes) => match super::runas_format::rule_count(&mut bytes) {
                        Err(_) => 2,
                        Ok(0) => 3,
                        Ok(_) => 4,
                    },
                }
            };
        return Ok(reply);
    }
    if (4..=8).contains(&operation) {
        if !new.is_empty() {
            return Err(-22);
        }
        return super::tags::Store::load(&store)?.update(
            &store,
            sender,
            work.session,
            operation,
            name,
            current,
        );
    }
    if matches!(operation, ADD_MEMBERSHIP | REMOVE_MEMBERSHIP) {
        if name.len() != 16 || current.len() != 16 || !new.is_empty() {
            return Err(-22);
        }
        return super::tags::Store::load(&store)?
            .membership(
                &store,
                sender,
                work.session,
                operation == ADD_MEMBERSHIP,
                name.try_into().unwrap(),
                (*current).try_into().unwrap(),
            )
            .map(|()| [0; 16]);
    }
    if matches!(operation, ENABLE_ADMIN | DISABLE_ADMIN | ADMIN_STATUS) {
        if !(name.is_empty()
            || cfg!(m37a_broker_test) && operation == ADMIN_STATUS && name == b"editor")
        {
            return Err(-22);
        }
        if operation == ADMIN_STATUS {
            if !current.is_empty() || !new.is_empty() {
                return Err(-22);
            }
            #[cfg(m37a_account_test)]
            login::qualify_launch_context(work.session, sender)?;
            #[cfg(m37a_executable_test)]
            login::qualify_executable(&store, work.session, sender)?;
            #[cfg(m37a_broker_test)]
            return login::qualify_broker(&store, work.session, sender, name == b"editor");
            #[cfg(not(m37a_broker_test))]
            {
                let administrator = store
                    .find(|entry| entry.id == account::ADMIN_ID)
                    .ok_or(-74)?;
                let mut state = [0; 16];
                state[0] = u8::from(administrator.enabled);
                // A ready witness and protected policy establish configuration
                // presence. The launch service must separately validate policy.
                state[1] = u8::from(
                    store.header.provisioning == account::Provisioning::ReadyV1
                        && super::runas_provision::read_policy().is_ok(),
                );
                return Ok(state);
            }
        }
        if (operation == ENABLE_ADMIN) == new.is_empty() {
            return Err(-22);
        }
        update_administrator(
            work,
            &mut store,
            sender,
            current,
            new,
            operation == ENABLE_ADMIN,
        )?;
        return Ok([0; 16]);
    }
    match operation {
        1 if name.is_empty() && !current.is_empty() && !new.is_empty() => {
            change_password(work, &mut store, sender, current, new)
        }
        2 if account::ordinary_name(name) && current.is_empty() && !new.is_empty() => {
            enroll(work, &store, sender, name, new)
        }
        SET_FULL_NAME if name.len() == 16 && current.is_empty() => {
            set_full_name(work, &store, sender, name.try_into().unwrap(), new)
        }
        RESET_PASSWORD | REQUIRE_PASSWORD_CHANGE
            if account::ordinary_name(name) && !new.is_empty() =>
        {
            reset_password(work, &mut store, sender, name, current, new, operation)
        }
        3 if account::ordinary_name(name) && current.is_empty() && new.is_empty() => {
            retire(&mut store, work, sender, name)
        }
        _ => Err(-22),
    }
    .map(|()| [0; 16])
}

fn update_policy(
    work: &Work,
    store: &login::Store,
    sender: &p::MessageSender,
    password: &mut [u8],
    source: &Handle,
    size: u64,
) -> Result<()> {
    use super::runas_state_audit::{Attempt, Event};
    if store.header.provisioning != account::Provisioning::ReadyV1 {
        return Err(-16);
    }
    let size = usize::try_from(size).map_err(|_| -75)?;
    if size == 0 {
        return Err(-22);
    }
    let mut bytes = Storage::new();
    let mut budget = Budget::default();
    bytes.resize(size, &mut budget)?;
    let mut result = p::MessageResult {
        bytes: 0,
        handles: 0,
    };
    let descriptor = p::ReceiveExDesc {
        size: size_of::<p::ReceiveExDesc>() as u64,
        version: 1,
        flags: p::RECEIVE_NONBLOCK,
        endpoint: source.0,
        buffer: bytes.as_mut_ptr() as u64,
        bytes: size as u64,
        handles: 0,
        count: 0,
        result: &mut result as *mut _ as u64,
    };
    // SAFETY: the privately owned descriptor and disjoint outputs are resident.
    if status(unsafe { p::message_receive_ex(&descriptor as *const _ as u64) })? != size as u64 {
        return Err(-74);
    }
    let mut decoded = Storage::new();
    decoded.extend(&bytes, &mut budget)?;
    super::runas_format::validate(&mut decoded)?;
    drop(decoded);

    let proof = reauthenticate(work, store, sender, REPLACE_POLICY, password)?;
    let attempt = Attempt::record(Event::ReplacePolicy, sender, [0; 16])?;
    if let Err(error) = admit_request(work, sender, proof) {
        return attempt.finish(Err(error));
    }
    super::runas_provision::replace_policy(&bytes)?;
    attempt.finish(Ok(()))
}

fn live(work: &Work, sender: &p::MessageSender) -> bool {
    !work.closing.load(Ordering::Acquire) && login::check_sender(work.session, sender).is_ok()
}

fn admit_request(
    work: &Work,
    sender: &p::MessageSender,
    proof: Option<p::LoginLaunchContext>,
) -> Result<()> {
    if !live(work, sender) {
        return Err(-125);
    }
    if let Some(context) = proof
        && p::runas_launch_context(work.session, sender)? != context
    {
        return Err(-125);
    }
    Ok(())
}

fn reauthenticate(
    work: &Work,
    store: &login::Store,
    sender: &p::MessageSender,
    operation: u8,
    password: &mut [u8],
) -> Result<Option<p::LoginLaunchContext>> {
    let credential = store.administrative_credential(sender)?;
    if sender.account != u64::from(account::ADMIN_ID) {
        if password.is_empty() {
            return Err(-22);
        }
        return store
            .authenticate_uuid(credential, password)?
            .map(|_| None)
            .ok_or(-13);
    }
    if !password.is_empty() || prompt_action(operation).is_none() {
        return Err(-22);
    }
    let endpoint = work.prompts.ok_or(-13)?;
    let reply = desktop::endpoint(1, runas_prompt::REPLY_BYTES, 0)?;
    let context = p::runas_launch_context(work.session, sender)?;
    let deadline = p::monotonic_time().saturating_add(60_000_000_000);
    let request = runas_prompt::Request {
        id: [0; 32],
        sender: p::MessageSender {
            effective: credential,
            ..*sender
        },
        context,
        deadline,
        target: sender.effective,
        path_bytes: 0,
        policy: 0,
    };
    let mut packet = [0; PROMPT_BYTES];
    packet[0] = operation;
    packet[1..].copy_from_slice(&request.encode());
    let attachment = p::Attachment {
        handle: reply.0,
        rights: p::SEND,
    };
    desktop::send(endpoint, &packet, Some(&attachment))?;
    let mut bytes = [0; runas_prompt::REPLY_BYTES];
    loop {
        admit_request(work, sender, Some(context))?;
        if p::monotonic_time() >= deadline {
            return Err(-110);
        }
        match desktop::try_receive(reply.0, &mut bytes, false) {
            Ok((count, _)) if count == bytes.len() => {
                return runas_prompt::result(&bytes).1.map(|_| Some(context));
            }
            Ok(_) => return Err(-74),
            Err(-11) => desktop::sleep(desktop::TICK)?,
            Err(error) => return Err(error),
        }
    }
}

fn update_administrator(
    work: &Work,
    store: &mut login::Store,
    sender: &p::MessageSender,
    current: &mut [u8],
    new: &mut [u8],
    enable: bool,
) -> Result<()> {
    use super::runas_state_audit::{Attempt, Event};
    if store.header.provisioning != account::Provisioning::ReadyV1 {
        return Err(-16);
    }
    let mut administrator = store
        .find(|entry| entry.id == account::ADMIN_ID)
        .ok_or(-74)?;
    store.validate_home(&administrator)?;
    let operation = if enable { ENABLE_ADMIN } else { DISABLE_ADMIN };
    let proof = reauthenticate(work, store, sender, operation, current)?;
    if administrator.enabled == enable {
        return if enable { Err(-16) } else { Ok(()) };
    }
    let (salt, hash);
    administrator.enabled = enable;
    administrator.verifier = if enable {
        salt = password::salt()?;
        hash = password::derive(new, &salt)?;
        Some(account::Verifier {
            salt: &salt,
            hash: &hash,
        })
    } else {
        None
    };
    let encoded = administrator.encode().map_err(login::invalid)?;
    let event = if enable {
        Event::EnableAdministrator
    } else {
        Event::DisableAdministrator
    };
    let attempt = Attempt::record(event, sender, administrator.uuid)?;
    // Recheck the session after both expensive hashing and audit I/O.
    let result = admit_request(work, sender, proof)
        .and_then(|()| commit_administrator(work, store, encoded, enable));
    attempt.finish(result)
}

fn commit_administrator(
    work: &Work,
    store: &mut login::Store,
    encoded: [u8; account::RECORD_BYTES],
    enable: bool,
) -> Result<()> {
    // The validated store orders the reserved record before ordinary names.
    store.records[0] = encoded;
    publish_credentials(work, store)?;
    if !enable {
        status(login::control(p::LOGIN_CLOSE_DIRECT_ADMIN, 0))?;
    }
    Ok(())
}

fn change_password(
    work: &Work,
    store: &mut login::Store,
    sender: &p::MessageSender,
    current: &mut [u8],
    new: &mut [u8],
) -> Result<()> {
    let record = store
        .records
        .iter_mut()
        .find(|bytes| {
            account::Account::decode(bytes).is_ok_and(|entry| {
                entry.uuid == sender.effective && entry.enabled && !entry.must_change_password
            })
        })
        .ok_or(-13)?;
    let mut entry = account::Account::decode(record).map_err(login::invalid)?;
    let verifier = entry.verifier.as_ref().ok_or(-13)?;
    if !password::verify(current, verifier.salt, verifier.hash)? {
        return Err(-13);
    }
    let salt = password::salt()?;
    let hash = password::derive(new, &salt)?;
    entry.verifier = Some(account::Verifier {
        salt: &salt,
        hash: &hash,
    });
    *record = entry.encode().map_err(login::invalid)?;
    if !live(work, sender) {
        return Err(-125);
    }
    publish_credentials(work, store)
}

fn reset_password(
    work: &Work,
    store: &mut login::Store,
    sender: &p::MessageSender,
    name: &[u8],
    current: &mut [u8],
    new: &mut [u8],
    operation: u8,
) -> Result<()> {
    let (index, mut entry) = store
        .records
        .iter()
        .enumerate()
        .filter_map(|(i, bytes)| account::Account::decode(bytes).ok().map(|entry| (i, entry)))
        .find(|(_, entry)| entry.name == name && entry.enabled)
        .ok_or(-2)?;
    if entry.id == store.header.owner
        || entry.id == account::ADMIN_ID
        || entry.uuid == sender.effective
    {
        return Err(-13);
    }
    let proof = reauthenticate(work, store, sender, operation, current)?;
    let salt = password::salt()?;
    let hash = password::derive(new, &salt)?;
    entry.verifier = Some(account::Verifier {
        salt: &salt,
        hash: &hash,
    });
    entry.must_change_password = operation == REQUIRE_PASSWORD_CHANGE;
    let updated = entry.encode().map_err(login::invalid)?;
    admit_request(work, sender, proof)?;
    store.records[index] = updated;
    publish_credentials(work, store)
}

/// The exclusive greeter already verified the temporary password. The
/// caller admits this replacement only while its greeter generation is live.
pub(super) fn complete_password_change(
    store: &mut login::Store,
    id: u32,
    new: &mut [u8],
    active: impl Fn() -> bool,
) -> Result<()> {
    let record = store
        .records
        .iter_mut()
        .find(|bytes| {
            account::Account::decode(bytes)
                .is_ok_and(|entry| entry.id == id && entry.must_change_password)
        })
        .ok_or(-13)?;
    let mut entry = account::Account::decode(record).map_err(login::invalid)?;
    let verifier = entry.verifier.as_ref().ok_or(-74)?;
    let mut comparison = [0; SECRET_BYTES];
    let candidate = comparison
        .get_mut(..new.len())
        .filter(|candidate| !candidate.is_empty())
        .ok_or(-22)?;
    candidate.copy_from_slice(new);
    if password::verify(candidate, verifier.salt, verifier.hash)? {
        return Err(-17);
    }
    let salt = password::salt()?;
    let hash = password::derive(new, &salt)?;
    entry.verifier = Some(account::Verifier {
        salt: &salt,
        hash: &hash,
    });
    entry.must_change_password = false;
    let updated = entry.encode().map_err(login::invalid)?;
    if !active() {
        return Err(-125);
    }
    *record = updated;
    publish(store)
}

fn publish_credentials(work: &Work, store: &login::Store) -> Result<()> {
    status(login::control(
        p::LOGIN_RUNAS_CREDENTIALS_BEGIN,
        work.session,
    ))?;
    let result = publish(store);
    // Each verifier opens the current native store. Reopening after a failed
    // or uncertain write therefore still requires a fresh comparison.
    let resumed = status(login::control(p::LOGIN_RUNAS_CREDENTIALS_END, work.session));
    result.and(resumed.map(|_| ()))
}

fn retire(
    store: &mut login::Store,
    work: &Work,
    sender: &p::MessageSender,
    name: &[u8],
) -> Result<()> {
    let record = store
        .records
        .iter_mut()
        .find(|bytes| {
            account::Account::decode(bytes).is_ok_and(|entry| entry.name == name && entry.enabled)
        })
        .ok_or(-2)?;
    let mut entry = account::Account::decode(record).map_err(login::invalid)?;
    if entry.id == account::ADMIN_ID || entry.id == store.header.owner {
        return Err(-13);
    }
    let uuid = entry.uuid;
    entry.enabled = false;
    entry.must_change_password = false;
    entry.verifier = None;
    let tombstone = entry.encode().map_err(login::invalid)?;
    login::check_sender(work.session, sender)?;
    login::uuid_operation(work.session, uuid, p::LOGIN_BEGIN_ACCOUNT_RETIREMENT)?;
    *record = tombstone;
    let result = publish(store);
    if let Err(error) = result {
        // Native I/O may have committed the replacement. Close delegation
        // with the login until init can read the recovered durable store.
        if error == -5
            || login::uuid_operation(work.session, uuid, p::LOGIN_ABORT_ACCOUNT_RETIREMENT).is_err()
        {
            login::control(p::LOGIN_CLOSE, work.session);
        }
    }
    result
}

fn enroll(
    work: &Work,
    store: &login::Store,
    sender: &p::MessageSender,
    name: &[u8],
    new: &mut [u8],
) -> Result<()> {
    if store.find(|entry| entry.name == name).is_some() {
        return Err(-17);
    }
    let uuid = password::uuid()?;
    if store.find(|entry| entry.uuid == uuid).is_some()
        || super::tags::Store::load(store)?.has_uuid(uuid)
    {
        return Err(-5);
    }
    let highest = store
        .records
        .iter()
        .map(|bytes| u32::from_le_bytes(bytes[..4].try_into().unwrap()))
        .max()
        .unwrap_or(account::FIRST_ORDINARY_ID - 1);
    let id = highest.checked_add(1).ok_or(-75)?;
    let salt = password::salt()?;
    let hash = password::derive(new, &salt)?;
    let staged = account::Account {
        name,
        id,
        uuid,
        enabled: true,
        must_change_password: false,
        home: Some(UNBOUND),
        verifier: Some(account::Verifier {
            salt: &salt,
            hash: &hash,
        }),
    };
    let bytes = staged.encode().map_err(login::invalid)?;
    gultall_settings::replace_reserved_machine_file_with(
        STATE,
        INTENT,
        INTENT_STAGING,
        &bytes,
        |descriptor| {
            #[cfg(m37a_account_test)]
            if name == b"m37-cancel-enrollment" {
                wait_for_enrollment_cancel(work, sender, "before admission")?;
            }
            // Admit the fully staged operation against the original sender
            // and session. After admission, durable intent is recoverable.
            if !live(work, sender) {
                return Err(-125);
            }
            // SAFETY: both counted paths and the descriptor stay live through rename.
            status(unsafe { p::fs_rename((descriptor as *const _) as u64) }).map(|_| ())
        },
    )?;
    #[cfg(m37a_account_test)]
    if name == b"m37-admitted-enrollment" {
        wait_for_enrollment_cancel(work, sender, "after intent commit")?;
    }
    recover()
}

#[cfg(m37a_account_test)]
fn wait_for_enrollment_cancel(
    work: &Work,
    sender: &p::MessageSender,
    boundary: &str,
) -> Result<()> {
    super::diag(format_args!("M37a enrollment paused {boundary}"));
    let deadline = p::monotonic_time() + 15_000_000_000;
    while live(work, sender) {
        if p::monotonic_time() >= deadline {
            return Err(-110);
        }
        desktop::sleep(20_000_000)?;
    }
    super::diag(format_args!("M37a enrollment canceled {boundary}"));
    Ok(())
}

pub(super) fn recover() -> Result<()> {
    let (file, metadata) = match login::private_file(PENDING) {
        Ok(file) => file,
        Err(-2) => return Ok(()),
        Err(error) => return Err(error),
    };
    let mut bytes = [0; account::RECORD_BYTES];
    if metadata.bytes != bytes.len() as u64 {
        return Err(-74);
    }
    login::read_exact(&file, 0, &mut bytes)?;
    let mut entry = account::Account::decode(&bytes).map_err(login::invalid)?;
    if entry.home != Some(UNBOUND) || !entry.enabled || !account::ordinary_name(entry.name) {
        return Err(-74);
    }
    let mut store = login::Store::load_records()?;
    if store.header.provisioning == account::Provisioning::PendingV1 {
        return Err(-16);
    }
    let found = store
        .find(|found| found.name == entry.name || found.id == entry.id || found.uuid == entry.uuid);
    if let Some(found) = &found {
        let binding = found.home.as_ref().ok_or(-74)?;
        entry.home = Some(account::Home {
            inode: binding.inode,
            generation: binding.generation,
        });
        if found.encode().map_err(login::invalid)? != entry.encode().map_err(login::invalid)? {
            return Err(-74);
        }
    }
    let binding = provision(&entry, None)?;
    if let Some(found) = found {
        if found.home != Some(binding) {
            return Err(-116);
        }
    } else {
        entry.home = Some(binding);
        let encoded = entry.encode().map_err(login::invalid)?;
        let idx = store.records.partition_point(|record| {
            account::Account::decode(record)
                .expect("verified record")
                .name
                < entry.name
        });
        let mut budget = Budget::default();
        store.records.push(encoded, &mut budget)?;
        store.records[idx..].rotate_right(1);
        store.header.count = u32::try_from(store.records.len()).map_err(|_| -75)?;
        publish(&store)?;
    }
    status(abi::change_path(PENDING, 0, false)).map(|_| ())
}

/// Recover an ordinary enrollment intent, or the reserved Administrator
/// intent identified by the active data partition GUID.
pub(super) fn provision(
    entry: &account::Account<'_>,
    administrator_partition: Option<[u8; 16]>,
) -> Result<account::Home> {
    let mut binding = [0u64; 2];
    let request = p::LoginCreateDesc {
        base: p::LoginDesc {
            size: 112,
            version: 2,
            operation: if administrator_partition.is_some() {
                p::LOGIN_PROVISION_ADMIN_HOME
            } else {
                p::LOGIN_PROVISION_HOME
            },
            partition: administrator_partition.unwrap_or([0; 16]),
            handle: binding.as_mut_ptr() as u64,
            account: u64::from(entry.id),
            name: entry.name.as_ptr() as u64,
            name_bytes: entry.name.len() as u64,
            ..p::LoginDesc::default()
        },
        uuid: entry.uuid,
    };
    // SAFETY: the counted name and output pair are resident through the call.
    status(unsafe { p::login_provision_home(&request) })?;
    Ok(account::Home {
        inode: u32::try_from(binding[0]).map_err(|_| -75)?,
        generation: u32::try_from(binding[1]).map_err(|_| -75)?,
    })
}

pub(super) fn publish(store: &login::Store) -> Result<()> {
    publish_with_staging(store, None)
}

/// Detached provisioning owns this reserved name across reboots, including
/// recovery after a failed or interrupted atomic replacement.
pub(super) fn publish_provisioning(store: &login::Store) -> Result<()> {
    publish_with_staging(store, Some(b".m37a-accounts-staging"))
}

fn publish_with_staging(store: &login::Store, staging: Option<&[u8]>) -> Result<()> {
    let mut bytes = Storage::new();
    let mut budget = Budget::default();
    let mut header = [0; account::HEADER_BYTES];
    let header = store.header.encode(&mut header).map_err(login::invalid)?;
    bytes.extend(header, &mut budget)?;
    bytes.extend(store.records.as_flattened(), &mut budget)?;
    if let Some(staging) = staging {
        gultall_settings::replace_reserved_machine_file(STATE, DATABASE, staging, &bytes)
    } else {
        gultall_settings::replace_machine_file(STATE, DATABASE, &bytes)
    }
}
