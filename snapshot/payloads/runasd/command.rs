//! The client owns its waiting handle. This ledger preserves the handle
//! number and decision for that exact client until acknowledgment or exit.

use super::{
    Buffer, Handle, Result, desktop,
    journal::Ring,
    p, policy_snapshot,
    runas_audit::{Admission, Outcome, Refusal, RequestId, Verification, checksum},
    runas_format::{self, Authentication, Request},
    runas_prompt, status,
};
use core::mem::size_of;

pub(super) const SUBMIT: u8 = 9;
pub(super) const ISSUE: u8 = 10;
pub(super) const QUERY: u8 = 11;
pub(super) const ACK: u8 = 12;
const DEADLINE: u64 = 120_000_000_000;

#[derive(Clone, Copy)]
pub(super) struct Reply {
    status: i64,
    completion: u64,
    child: u64,
}

impl Reply {
    pub(super) fn encode(self) -> [u8; 24] {
        let mut output = [0; 24];
        output[..8].copy_from_slice(&self.status.to_le_bytes());
        output[8..16].copy_from_slice(&self.completion.to_le_bytes());
        output[16..].copy_from_slice(&self.child.to_le_bytes());
        output
    }
}

impl From<i64> for Reply {
    fn from(status: i64) -> Self {
        Self {
            status,
            completion: 0,
            child: 0,
        }
    }
}

enum State {
    Issued,
    Pending(Prepared),
    Done(Reply),
    Uncertain,
    Outcome {
        extent: super::journal::Journal,
        seal: [u8; 4],
        outcome: Outcome,
        reply: Reply,
    },
}

struct Entry {
    id: RequestId,
    owner: p::MessageSender,
    deadline: u64,
    submission: Option<Buffer<u8>>,
    state: State,
}

fn record_refusal(
    endpoint: u64,
    entry: &Entry,
    prepared: Option<&Prepared>,
    kind: u32,
    error: i64,
) {
    let write = || -> Result<()> {
        let mut request = &entry.submission.as_ref().ok_or(-22)?[32..];
        let name = operand(&mut request)?;
        let supplied = operand(&mut request)?;
        let path = prepared.map_or(supplied, |prepared| &prepared.path);
        let data = concatenate(name, path)?;
        let origin = &entry.owner;
        let mut bytes = [0; 32];
        let parent = if origin.transition != 0 {
            status(p::runas_parent(endpoint, origin, &mut bytes)).ok();
            RequestId::from_bytes(&bytes)
        } else {
            None
        };
        // SAFETY: clock query has no user pointers.
        let utc_seconds = status(unsafe { p::wall_time() })
            .ok()
            .map(|seconds| seconds as i64);
        let (policy, persistent) = if let Some(prepared) = prepared {
            (prepared.policy, prepared.require_persistent_audit)
        } else if let Ok((mut bytes, binding)) = policy_snapshot(endpoint) {
            (
                binding[2],
                runas_format::requires_persistent_audit(&mut bytes).unwrap_or(true),
            )
        } else {
            (
                status(p::runas_policy_generation(endpoint)).unwrap_or(0),
                true,
            )
        };
        super::denials::record(
            endpoint,
            &Refusal {
                id: entry.id,
                parent,
                session: origin.session,
                terminal: origin.terminal,
                client: origin.process,
                origin: origin.origin,
                caller: origin.effective,
                event_ns: p::monotonic_time(),
                utc_seconds,
                policy,
                name_bytes: name.len() as u64,
                path_bytes: path.len() as u64,
                checksum: checksum(&data),
                kind,
                error,
            },
            &data,
            persistent,
        )
    };
    if write().is_err() {
        desktop::log(b"runasd: refusal audit unavailable\n");
    }
}

impl Entry {
    fn answer(&mut self) -> Reply {
        match &self.state {
            State::Issued => (-114).into(),
            State::Pending(_) => (-115).into(),
            State::Done(reply) => *reply,
            State::Uncertain => (-117).into(),
            State::Outcome {
                extent,
                seal,
                outcome,
                reply,
            } => {
                if extent.finish_id(self.id, *seal, *outcome).is_err() {
                    return (-117).into();
                }
                let reply = *reply;
                self.state = State::Done(reply);
                reply
            }
        }
    }
}

pub(super) struct Commands {
    endpoint: u64,
    channels: [u64; 2],
    prompting: Option<(RequestId, u64)>,
    sequence: u64,
    identity: Option<([u8; 16], u64)>,
    entries: Buffer<Entry>,
    cache: Buffer<Cached>,
    next_reap: u64,
    #[cfg(m37a_runas_native_test)]
    comparison: Option<[u8; runas_prompt::REPLY_BYTES]>,
    #[cfg(m37a_runas_native_test)]
    comparison_used: bool,
}

impl Commands {
    pub(super) const fn new(endpoint: u64, channels: [u64; 2]) -> Self {
        Self {
            endpoint,
            channels,
            prompting: None,
            sequence: 0,
            identity: None,
            entries: Buffer::new(),
            cache: Buffer::new(),
            next_reap: 0,
            #[cfg(m37a_runas_native_test)]
            comparison: None,
            #[cfg(m37a_runas_native_test)]
            comparison_used: false,
        }
    }

    #[cfg(m37a_runas_native_test)]
    pub(super) fn inject_pending_failure(&mut self, sender: p::MessageSender, indeterminate: bool) {
        let Some(index) = self
            .entries
            .iter()
            .position(|entry| entry.owner == sender && matches!(entry.state, State::Pending(_)))
        else {
            return;
        };
        let entry = &mut self.entries[index];
        if let State::Pending(prepared) = &entry.state {
            let error = if indeterminate { -117 } else { -61 };
            record_refusal(self.endpoint, entry, Some(prepared), 2, error);
        }
        if indeterminate {
            entry.state = State::Uncertain;
        } else {
            self.entries.swap_remove(index);
        }
    }

    #[cfg(m37a_runas_native_test)]
    pub(super) fn release_comparison(&mut self, sender: &p::MessageSender) -> i64 {
        if let Err(error) = status(p::runas_check_sender(self.endpoint, sender)) {
            return error;
        }
        let Some(result) = self.comparison.take() else {
            return -2;
        };
        self.apply_comparison(&result);
        0
    }

    fn identity(&mut self) -> Result<([u8; 16], u64)> {
        Ok(match self.identity {
            Some(identity) => identity,
            None => {
                let mut bytes = [0; 24];
                status(p::runas_audit_identity(self.endpoint, &mut bytes))?;
                let identity = (
                    bytes[..16].try_into().unwrap(),
                    u64::from_le_bytes(bytes[16..].try_into().unwrap()),
                );
                self.identity = Some(identity);
                identity
            }
        })
    }

    fn issue(&mut self, owner: p::MessageSender) -> Result<RequestId> {
        status(p::runas_check_sender(self.endpoint, &owner))?;
        self.reap();
        if let Some(entry) = self
            .entries
            .iter()
            .find(|entry| entry.owner == owner && matches!(entry.state, State::Issued))
        {
            return Ok(entry.id);
        }
        let (boot, broker) = self.identity()?;
        let sequence = self.sequence.checked_add(1).ok_or(-75)?;
        self.entries.reserve_additional(1)?;
        self.sequence = sequence;
        let id = RequestId {
            boot,
            broker,
            sequence,
        };
        self.entries.push(Entry {
            id,
            owner,
            deadline: p::monotonic_time().saturating_add(DEADLINE),
            submission: None,
            state: State::Issued,
        });
        Ok(id)
    }

    fn reap(&mut self) {
        let now = p::monotonic_time();
        let mut index = 0;
        while let Some(entry) = self.entries.get_mut(index) {
            if status(p::runas_check_sender(self.endpoint, &entry.owner)).is_err()
                || (matches!(entry.state, State::Issued) && now >= entry.deadline)
            {
                if let State::Pending(prepared) = &entry.state {
                    record_refusal(self.endpoint, entry, Some(prepared), 2, -125);
                }
                let _ = entry.answer();
                if matches!(entry.state, State::Outcome { .. } | State::Uncertain) {
                    index += 1;
                } else {
                    self.entries.swap_remove(index);
                }
            } else {
                index += 1;
            }
        }
        let mut index = 0;
        while let Some(entry) = self.cache.get(index) {
            if entry.expires <= now {
                self.cache.swap_remove(index);
            } else {
                index += 1;
            }
        }
    }

    /// Preserve a single unresolved current admission at the end of the ring.
    /// Settle the predecessor's outcome before admitting another launch.
    fn close_previous_admission(&mut self) -> bool {
        self.entries.iter_mut().all(|entry| {
            if matches!(entry.state, State::Outcome { .. } | State::Uncertain) {
                let _ = entry.answer();
            }
            !matches!(entry.state, State::Outcome { .. } | State::Uncertain)
        })
    }

    pub(super) fn tick(&mut self) {
        let now = p::monotonic_time();
        if self.prompting.is_some_and(|(_, deadline)| now >= deadline) {
            self.prompting = None;
        }
        if now >= self.next_reap {
            self.reap();
            self.next_reap = now.saturating_add(200_000_000);
        }
        let mut result = [0; runas_prompt::REPLY_BYTES];
        if matches!(desktop::try_receive(self.channels[1], &mut result, false), Ok((n, None)) if n == result.len())
        {
            #[cfg(m37a_runas_native_test)]
            let held = self.hold_comparison(result);
            #[cfg(not(m37a_runas_native_test))]
            let held = false;
            if !held {
                self.apply_comparison(&result);
            }
        }
        for entry in self.entries.iter_mut() {
            let State::Pending(prepared) = &entry.state else {
                continue;
            };
            let current = prepared.current(self.endpoint, entry);
            if let Err(error) = current {
                record_refusal(self.endpoint, entry, Some(prepared), 2, error);
                entry.state = State::Done(error.into());
                continue;
            }
            if self.prompting.is_some() {
                continue;
            }
            match prepared.prompt(self.channels[0], entry) {
                Ok(()) => self.prompting = Some((entry.id, entry.deadline)),
                Err(error) => {
                    record_refusal(self.endpoint, entry, Some(prepared), 2, error);
                    entry.state = State::Done(error.into());
                }
            }
        }
    }

    #[cfg(m37a_runas_native_test)]
    fn hold_comparison(&mut self, bytes: [u8; runas_prompt::REPLY_BYTES]) -> bool {
        let (id, result, _) = runas_prompt::result(&bytes);
        if self.comparison_used
            || result.is_err()
            || !self.entries.iter().any(|entry| {
                entry.id.to_bytes() == id
                    && matches!(&entry.state, State::Pending(prepared)
                        if &prepared.path[..] == b"/data/etc/m37-held-comparison")
            })
        {
            return false;
        }
        self.comparison = Some(bytes);
        self.comparison_used = true;
        true
    }

    fn apply_comparison(&mut self, bytes: &[u8; runas_prompt::REPLY_BYTES]) {
        let (id, result, rejected) = runas_prompt::result(bytes);
        let Some(id) = RequestId::from_bytes(&id) else {
            return;
        };
        if self.prompting.is_none_or(|(active, _)| id != active) {
            return;
        }
        self.prompting = None;
        let storage_ready = self.close_previous_admission();
        let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) else {
            return;
        };
        let State::Pending(prepared) = &entry.state else {
            return;
        };
        for _ in 0..rejected {
            record_refusal(self.endpoint, entry, Some(prepared), 2, -13);
        }
        if let Err(error) = result {
            record_refusal(self.endpoint, entry, Some(prepared), 2, error);
        }
        let state = result.and_then(|compared| {
            if !storage_ready {
                return Err(-5);
            }
            let fresh = prepared.verified_at(&entry.owner, compared)?;
            if fresh.is_some() {
                self.cache.reserve_additional(1)?;
            }
            let state = publish(
                self.endpoint,
                entry,
                prepared,
                Verification::Fresh,
                entry.deadline,
            )?;
            if state.launched()
                && let Some(fresh) = fresh
            {
                self.cache.push(fresh);
            }
            Ok(state)
        });
        entry.state = state.unwrap_or_else(|error| State::Done(error.into()));
        let _ = entry.answer();
    }

    pub(super) fn forget(&mut self, sender: &p::MessageSender) {
        let mut index = 0;
        while let Some(entry) = self.cache.get(index) {
            if entry.terminal == sender.terminal && entry.session == sender.session {
                self.cache.swap_remove(index);
            } else {
                index += 1;
            }
        }
    }

    pub(super) fn allocate(&mut self, sender: p::MessageSender) -> [u8; 40] {
        let mut response = [0; 40];
        match self.issue(sender) {
            Ok(id) => response[8..].copy_from_slice(&id.to_bytes()),
            Err(error) => response[..8].copy_from_slice(&error.to_le_bytes()),
        }
        response
    }

    pub(super) fn dispatch(
        &mut self,
        operation: u8,
        sender: p::MessageSender,
        carrier: u64,
    ) -> Reply {
        match self.request(operation, sender, carrier) {
            Ok(reply) => reply,
            Err(error) => error.into(),
        }
    }

    fn request(&mut self, operation: u8, sender: p::MessageSender, carrier: u64) -> Result<Reply> {
        status(p::runas_check_sender(self.endpoint, &sender))?;
        let packet = packet(carrier)?;
        let (id, request) = packet.split_first_chunk::<32>().ok_or(-22)?;
        let id = RequestId::from_bytes(id).ok_or(-22)?;
        if operation != SUBMIT && !request.is_empty() {
            return Err(-22);
        }
        let Some(index) = self.entries.iter().position(|entry| entry.id == id) else {
            if operation != QUERY {
                return Err(-2);
            }
            if id.boot != self.identity()?.0 {
                return Err(-61);
            }
            let (record, outcome) = Ring::open(self.endpoint, false)?
                .find(id)
                .map_err(|error| if error == -2 { -61 } else { error })?;
            if record.session != sender.session
                || record.client != sender.process
                || record.origin != sender.origin
                || record.caller != sender.effective
            {
                return Err(-13);
            }
            return Ok(match outcome {
                Some(Outcome::Launched(child)) => Reply {
                    status: 0,
                    completion: status(p::runas_recover_completion(self.endpoint, &sender, child))
                        .unwrap_or(0),
                    child,
                },
                Some(Outcome::NotLaunched(error)) => error.into(),
                None => (-117).into(),
            });
        };
        if sender != self.entries[index].owner {
            return Err(-13);
        }
        let storage_ready = operation != SUBMIT
            || self.entries[index].submission.is_some()
            || self.close_previous_admission();
        let entry = &mut self.entries[index];
        match operation {
            ACK if matches!(entry.state, State::Done(_)) => {
                self.entries.swap_remove(index);
                Ok(0.into())
            }
            QUERY => Ok(entry.answer()),
            SUBMIT => {
                if let Some(previous) = &entry.submission {
                    if previous[..] != packet[..] {
                        return Err(-22);
                    }
                    return Ok(entry.answer());
                }
                entry.submission = Some(packet);
                if !storage_ready {
                    entry.state = State::Done((-5).into());
                    return Ok(entry.answer());
                }
                // The immutable submission is installed before any decision.
                entry.state = match prepare(self.endpoint, entry).and_then(|prepared| {
                    let (verification, deadline) = if prepared.mode == Authentication::Never {
                        (Verification::Waived, entry.deadline)
                    } else if let Some(cached) = self
                        .cache
                        .iter()
                        .find(|cached| cached.matches(&sender, &prepared))
                    {
                        (Verification::Cached, cached.expires.min(entry.deadline))
                    } else {
                        return Ok(State::Pending(prepared));
                    };
                    publish(self.endpoint, entry, &prepared, verification, deadline)
                }) {
                    Ok(state) => state,
                    Err(error) => {
                        if matches!(error, -2 | -13 | -8 | -20) {
                            record_refusal(self.endpoint, entry, None, 1, error);
                        }
                        State::Done(error.into())
                    }
                };
                Ok(entry.answer())
            }
            _ => Err(-114),
        }
    }
}

fn packet(carrier: u64) -> Result<Buffer<u8>> {
    let length = usize::try_from(status(p::runas_request_size(carrier))?).map_err(|_| -75)?;
    let mut storage = Buffer::new();
    storage.reserve(length)?;
    for _ in 0..length {
        storage.push(0);
    }
    let mut metadata = p::MessageResult {
        bytes: 0,
        handles: 0,
    };
    let descriptor = p::ReceiveExDesc {
        size: size_of::<p::ReceiveExDesc>() as u64,
        version: 1,
        flags: p::RECEIVE_NONBLOCK,
        endpoint: carrier,
        buffer: storage.as_mut_ptr() as u64,
        bytes: length as u64,
        handles: 0,
        count: 0,
        result: (&mut metadata as *mut p::MessageResult) as u64,
    };
    // SAFETY: the private output bytes and metadata are resident and disjoint.
    let received = status(unsafe { p::message_receive_ex((&descriptor as *const _) as u64) })?;
    if received != length as u64 || metadata.handles != 0 {
        return Err(-22);
    }
    Ok(storage)
}

fn operand<'a>(packet: &mut &'a [u8]) -> Result<&'a [u8]> {
    let (length, remaining) = packet.split_first_chunk::<8>().ok_or(-22)?;
    let length = usize::try_from(u64::from_le_bytes(*length)).map_err(|_| -75)?;
    let (operand, tail) = remaining.split_at_checked(length).ok_or(-22)?;
    if operand.contains(&0) {
        return Err(-22);
    }
    *packet = tail;
    Ok(operand)
}

fn argument(bytes: &[u8]) -> p::Arg {
    p::Arg {
        address: bytes.as_ptr() as u64,
        bytes: bytes.len() as u64,
    }
}

fn concatenate(prefix: &[u8], value: &[u8]) -> Result<Buffer<u8>> {
    let mut bytes = Buffer::new();
    bytes.reserve(prefix.len().checked_add(value.len()).ok_or(-75)?)?;
    for &byte in prefix.iter().chain(value) {
        bytes.push(byte);
    }
    Ok(bytes)
}

fn capture(
    endpoint: u64,
    target: u64,
    sender: &p::MessageSender,
    path: &[u8],
) -> Result<(Handle, bool)> {
    if path.starts_with(b"/") {
        match Handle::new(p::runas_capture_executable(
            endpoint, target, sender, path, true,
        )) {
            Ok(handle) => return Ok((handle, true)),
            Err(-13) => {}
            Err(error) => return Err(error),
        }
    }
    Ok((
        Handle::new(p::runas_capture_executable(
            endpoint, target, sender, path, false,
        ))?,
        false,
    ))
}

fn prepare(endpoint: u64, entry: &Entry) -> Result<Prepared> {
    let sender = &entry.owner;
    let context = p::runas_launch_context(endpoint, sender)?;
    let mut request = &entry.submission.as_ref().ok_or(-22)?[32..];
    let name = operand(&mut request)?;
    let program = operand(&mut request)?;
    if name.is_empty() || program.is_empty() {
        return Err(-22);
    }
    let mut target = [0; 16];
    let reservation = Handle::new(p::runas_reserve_target(endpoint, name, &mut target))?;
    let mut searched;
    let (witness, protected, path) = if program.contains(&b'/') {
        let (witness, protected) = capture(endpoint, reservation.0, sender, program)?;
        (witness, protected, program)
    } else {
        searched = concatenate(b"/bin/", program)?;
        let (witness, protected) = match capture(endpoint, reservation.0, sender, &searched) {
            Err(-2 | -20) => {
                searched = concatenate(b"/usr/local/bin/", program)?;
                capture(endpoint, reservation.0, sender, &searched)?
            }
            result => result?,
        };
        (witness, protected, &searched[..])
    };
    let remount = path == b"/bin/remount-root";
    let administrator_remount = remount && sender.effective == target;
    let mut machine_owner = [0; 16];
    if remount {
        if !request.is_empty() {
            return Err(-22);
        }
        let owner = administrator_remount.then_some(&mut machine_owner);
        status(p::runas_check_remount(witness.0, owner))?;
    }
    let (mut policy, binding) = policy_snapshot(endpoint)?;
    let subject = Request {
        caller: sender.effective,
        target,
        direct: sender.transition == 0 && sender.effective == sender.origin,
        protected_path: protected.then_some(path),
    };
    // Policy evaluation decodes string escapes in place. Admission as
    // Administrator can also use the equivalent machine-owner rule.
    let fallback = administrator_remount
        .then(|| concatenate(b"", &policy))
        .transpose()?;
    let policy = runas_format::evaluate(&mut policy, &subject)?;
    let mut selected = policy.decision;
    if selected.is_none()
        && let Some(mut fallback) = fallback
    {
        selected = runas_format::authorization_decision(
            &mut fallback,
            &Request {
                caller: machine_owner,
                direct: true,
                ..subject
            },
        )?;
    }
    let decision = selected.ok_or(-13)?;
    while !request.is_empty() {
        operand(&mut request)?;
    }
    let witness = if !decision.exact && !remount && protected {
        Handle::new(p::runas_capture_executable(
            endpoint,
            reservation.0,
            sender,
            path,
            false,
        ))?
    } else {
        witness
    };
    Ok(Prepared {
        witness,
        context,
        target,
        path: concatenate(b"", path)?,
        policy: binding[2],
        require_persistent_audit: policy.require_persistent_audit,
        mode: if remount {
            Authentication::Always
        } else {
            decision.mode
        },
        exact: decision.exact,
        remount,
    })
}

struct Prepared {
    witness: Handle,
    context: p::LoginLaunchContext,
    target: [u8; 16],
    path: Buffer<u8>,
    policy: u64,
    require_persistent_audit: bool,
    mode: Authentication,
    exact: bool,
    remount: bool,
}

impl Prepared {
    fn current(&self, endpoint: u64, entry: &Entry) -> Result<()> {
        if p::monotonic_time() >= entry.deadline {
            return Err(-110);
        }
        if p::runas_launch_context(endpoint, &entry.owner)? != self.context
            || p::runas_policy_generation(endpoint) != self.policy as i64
        {
            return Err(-125);
        }
        Ok(())
    }

    fn prompt(&self, endpoint: u64, entry: &Entry) -> Result<()> {
        let length = status(p::runas_executable_location(self.witness.0, &mut []))?;
        let length = usize::try_from(length).map_err(|_| -75)?;
        let storage = desktop::Mapping::new(length)?;
        // SAFETY: the private zero-filled mapping owns at least length writable bytes.
        let location = unsafe { core::slice::from_raw_parts_mut(storage.ptr.as_ptr(), length) };
        if status(p::runas_executable_location(self.witness.0, location))? != length as u64 {
            return Err(-74);
        }
        let request = runas_prompt::Request {
            id: entry.id.to_bytes(),
            sender: p::MessageSender {
                effective: if self.remount && entry.owner.transition != 0 {
                    entry.owner.origin
                } else {
                    entry.owner.effective
                },
                ..entry.owner
            },
            context: self.context,
            deadline: entry.deadline,
            target: self.target,
            path_bytes: length as u64,
            policy: self.policy,
        };
        let carrier = desktop::endpoint(1, length, 0)?;
        desktop::send(carrier.0, location, None)?;
        let grant = p::Attachment {
            handle: carrier.0,
            rights: p::RECEIVE,
        };
        desktop::send(endpoint, &request.encode(), Some(&grant))
    }

    fn verified_at(&self, sender: &p::MessageSender, compared: u64) -> Result<Option<Cached>> {
        let Authentication::Timeout(seconds) = self.mode else {
            return Ok(None);
        };
        if sender.terminal == 0 {
            return Ok(None);
        }
        let expires = compared.saturating_add(u64::from(seconds.get()) * 1_000_000_000);
        let exact = if self.exact {
            Some(concatenate(b"", &self.path)?)
        } else {
            None
        };
        Ok(Some(Cached {
            terminal: sender.terminal,
            session: sender.session,
            terminal_epoch: self.context.terminal_verification,
            session_epoch: self.context.verification,
            caller: sender.effective,
            origin: sender.origin,
            transition: sender.transition,
            target: self.target,
            policy: self.policy,
            exact,
            expires,
        }))
    }
}

struct Cached {
    terminal: u64,
    session: u64,
    terminal_epoch: u64,
    session_epoch: u64,
    caller: [u8; 16],
    origin: [u8; 16],
    transition: u64,
    target: [u8; 16],
    policy: u64,
    exact: Option<Buffer<u8>>,
    expires: u64,
}

impl Cached {
    fn matches(&self, sender: &p::MessageSender, prepared: &Prepared) -> bool {
        matches!(prepared.mode, Authentication::Timeout(_))
            && sender.terminal == self.terminal
            && sender.session == self.session
            && sender.effective == self.caller
            && sender.origin == self.origin
            && sender.transition == self.transition
            && prepared.target == self.target
            && prepared.policy == self.policy
            && prepared.context.verification == self.session_epoch
            && prepared.context.terminal_verification == self.terminal_epoch
            && (if prepared.exact {
                Some(&prepared.path[..])
            } else {
                None
            }) == self.exact.as_deref()
            && p::monotonic_time() < self.expires
    }
}

impl State {
    fn launched(&self) -> bool {
        matches!(
            self,
            State::Outcome {
                outcome: Outcome::Launched(_),
                ..
            }
        )
    }
}

fn publish(
    endpoint: u64,
    entry: &Entry,
    prepared: &Prepared,
    verification: Verification,
    deadline: u64,
) -> Result<State> {
    prepared.current(endpoint, entry)?;
    let Prepared {
        witness,
        context,
        target,
        path,
        policy,
        remount,
        ..
    } = prepared;
    let sender = &entry.owner;
    let mut request = &entry.submission.as_ref().ok_or(-22)?[32..];
    let name = operand(&mut request)?;
    let program = operand(&mut request)?;
    let mut arguments = Buffer::new();
    arguments.reserve(1)?;
    arguments.push(argument(program));
    while !request.is_empty() {
        arguments.reserve_additional(1)?;
        arguments.push(argument(operand(&mut request)?));
    }
    let home = concatenate(b"HOME=/home/", name)?;
    let user = concatenate(b"USER=", name)?;
    let logname = concatenate(b"LOGNAME=", name)?;
    let environment = [
        argument(&home),
        argument(&user),
        argument(&logname),
        argument(b"PATH=/bin:/usr/local/bin"),
    ];
    let descriptor = p::LoginRunasSpawnDesc {
        base: p::LoginBrokerTestDesc {
            size: size_of::<p::LoginRunasSpawnDesc>() as u64,
            version: 4,
            flags: if *remount {
                if verification != Verification::Fresh {
                    return Err(-13);
                }
                p::RUNAS_VERIFIED_REMOUNT
            } else {
                0
            },
            operation: p::LOGIN_RUNAS_SPAWN,
            witness: witness.0,
            terminal: sender.terminal,
            session_epoch: context.verification,
            terminal_epoch: context.terminal_verification,
            job_epoch: context.job_generation,
            deadline,
            arguments: arguments.as_ptr() as u64,
            argument_count: arguments.len() as u64,
            environment: environment.as_ptr() as u64,
            environment_count: environment.len() as u64,
            policy_generation: *policy,
        },
        sequence: entry.id.sequence,
    };
    // SAFETY: this call takes no pointers.
    let utc_seconds = status(unsafe { p::wall_time() })
        .ok()
        .map(|seconds| seconds as i64);
    let mut ring = Ring::open(endpoint, prepared.require_persistent_audit)?;
    let parent = if sender.transition != 0 {
        let mut bytes = [0; 32];
        status(p::runas_parent(endpoint, sender, &mut bytes))?;
        Some(RequestId::from_bytes(&bytes).ok_or(-116)?)
    } else {
        None
    };
    let record = Admission {
        id: entry.id,
        parent,
        session: sender.session,
        terminal: sender.terminal,
        client: sender.process,
        event_ns: p::monotonic_time(),
        utc_seconds,
        policy: *policy,
        verification,
        origin: sender.origin,
        caller: sender.effective,
        target: *target,
        path_bytes: path.len() as u64,
        path_checksum: checksum(path),
    };
    let (extent, header) = ring.admit(&record, path)?;
    // SAFETY: the descriptor and all counted arrays remain resident.
    let completion = unsafe { p::runas_spawn(&descriptor) };
    let child = p::runas_published(witness.0);
    let (outcome, reply) = match (completion, child) {
        (wait, pid) if wait > 0 && pid > 0 => (
            Outcome::Launched(pid as u64),
            Reply {
                status: 0,
                completion: wait as u64,
                child: pid as u64,
            },
        ),
        (error, -2) if error < 0 => (Outcome::NotLaunched(error), error.into()),
        _ => return Ok(State::Uncertain),
    };
    Ok(State::Outcome {
        extent,
        seal: header[header.len() - 4..].try_into().unwrap(),
        outcome,
        reply,
    })
}
