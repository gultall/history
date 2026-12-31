//! Clipboard history owned by the compositor's authenticated login session.
//! State mutations use the clipboard lock, separate from the scene. Only an
//! exchange which reserved the staging slot can append or publish its bytes.
use crate::{
    clipboard_wire as wire,
    desktop::{self, Handle, Result},
    p,
    storage::Buffer,
};
use core::{
    cell::UnsafeCell,
    mem::size_of,
    sync::atomic::{AtomicU64, Ordering},
};
use gultall_settings::{Personal, Settings};

const NAME: &[u8] = b"clipboard.jsonc";
const KEYS: &[&str] = &[
    "version",
    "history_budget_mib",
    "history_entries",
    "allow_command_like_pastes",
];
const MIB: usize = 1024 * 1024;
const DEFAULTS: Preferences = Preferences {
    count: 4,
    budget: 64 * MIB,
    line_breaks: false,
};

#[derive(Clone, Copy)]
struct Preferences {
    count: usize,
    budget: usize,
    line_breaks: bool,
}

fn preferences(home: &[u8]) -> Result<Preferences> {
    let settings = Settings::load(NAME, Some(Personal { home, keys: KEYS }))?;
    if settings.unsigned("version")? != Some(1) {
        return Err(-95);
    }
    let integer = |key| -> Result<usize> {
        usize::try_from(settings.unsigned(key)?.ok_or(-22)?)
            .ok()
            .filter(|&n| n != 0)
            .ok_or(-22)
    };
    let budget = integer("history_budget_mib")?
        .checked_mul(MIB)
        .filter(|&n| n <= isize::MAX as usize / 2)
        .ok_or(-75)?;
    Ok(Preferences {
        count: integer("history_entries")?,
        budget,
        line_breaks: settings.boolean("allow_command_like_pastes")?.ok_or(-22)?,
    })
}

// Each encoded item contains per-representation descriptors and names.
// Charge the stable entry identity in addition to those encoded bytes.
const ITEM_HEADER: usize = size_of::<u64>();

struct Item {
    id: u64,
    data: Buffer<u8>,
}

impl Item {
    fn charge(&self) -> usize {
        self.data.len() + ITEM_HEADER
    }
}

struct History {
    ring: Buffer<Option<Item>>,
    head: usize,
    len: usize,
    used: usize,
}

impl History {
    const fn new() -> Self {
        Self {
            ring: Buffer::new(),
            head: 0,
            len: 0,
            used: 0,
        }
    }

    fn at(&self, oldest_first: usize) -> usize {
        (self.head + oldest_first) % self.ring.len()
    }

    fn reserve_one(&mut self) -> Result<()> {
        if self.len == self.ring.len() {
            self.ring.reserve_additional(1)?;
            // Move the old head to zero before changing the modulus.
            self.ring.rotate_left(self.head);
            self.head = 0;
            let capacity = self.ring.capacity();
            while self.ring.len() < capacity {
                self.ring.push(None);
            }
        }
        Ok(())
    }

    fn get(&self, newest_first: usize) -> Option<&Item> {
        let index = self.len.checked_sub(newest_first.checked_add(1)?)?;
        self.ring[self.at(index)].as_ref()
    }

    fn find(&self, id: u64) -> Option<&Item> {
        (0..self.len)
            .filter_map(|i| self.get(i))
            .find(|item| item.id == id)
    }

    fn remove(&mut self, oldest_first: usize) {
        let index = self.at(oldest_first);
        self.used -= self.ring[index]
            .take()
            .expect("occupied history slot")
            .charge();
        self.len -= 1;
        if oldest_first == 0 {
            self.head = self.at(1);
            return;
        }
        for i in oldest_first..self.len {
            let at = self.at(i);
            let next = self.at(i + 1);
            self.ring.swap(at, next);
        }
    }

    fn push(&mut self, item: Item) {
        let at = self.at(self.len);
        self.used += item.charge();
        self.ring[at] = Some(item);
        self.len += 1;
    }
}

struct Stage {
    owner: u64,
    deadline: u64,
    expected: usize,
    in_flight: bool,
    canceled: bool,
    data: Buffer<u8>,
}

struct State {
    settings: Preferences,
    home: Buffer<u8>,
    history: History,
    revision: u64,
    next_id: u64,
    suspended: bool,
    stage: Option<Stage>,
}

impl State {
    const fn new() -> Self {
        Self {
            settings: DEFAULTS,
            home: Buffer::new(),
            history: History::new(),
            revision: 1,
            next_id: 1,
            suspended: false,
            stage: None,
        }
    }

    fn publish(&mut self, data: Buffer<u8>) -> Result<u64> {
        let revision = self.next_revision()?;
        let id = self.next_id;
        let next_id = id.checked_add(1).ok_or(-75)?;
        let charge = data.len() + ITEM_HEADER;
        if charge > self.settings.budget {
            return Err(-90);
        }
        let history = &mut self.history;
        if history.len < self.settings.count && charge <= self.settings.budget - history.used {
            history.reserve_one()?;
        }
        while history.len >= self.settings.count || charge > self.settings.budget - history.used {
            history.remove(0);
        }
        history.push(Item { id, data });
        self.revision = revision;
        self.next_id = next_id;
        Ok(id)
    }

    fn next_revision(&self) -> Result<u64> {
        self.revision.checked_add(1).ok_or(-75)
    }

    fn cancel_stage(&mut self) {
        if let Some(stage) = &mut self.stage {
            if stage.in_flight {
                // In-flight funding or validation still owns the staging
                // allowance, even after its transaction is canceled.
                stage.canceled = true;
            } else {
                self.stage = None;
            }
        }
    }

    fn expire_stage(&mut self, now: u64) {
        if self
            .stage
            .as_ref()
            .is_some_and(|stage| now >= stage.deadline)
        {
            self.cancel_stage();
        }
    }

    fn uploaded(&mut self, owner: u64) -> Result<&mut Stage> {
        self.stage
            .as_mut()
            .filter(|s| s.owner == owner && !s.in_flight && !s.canceled)
            .ok_or(-116)
    }

    fn clear(&mut self) -> Result<()> {
        self.revision = self.next_revision()?;
        self.cancel_stage();
        self.history = History::new();
        Ok(())
    }

    fn mutation(&mut self, count: usize, line_breaks: bool) -> Result<()> {
        let revision = self.next_revision()?;
        // Check the current layers before replacing anything. In particular,
        // an unsupported version remains on disk for a newer implementation.
        let mut effective = preferences(&self.home)?;
        let mut digits = [0u8; 20];
        let mut cursor = digits.len();
        let mut rest = count;
        while rest > 0 {
            cursor -= 1;
            digits[cursor] = b'0' + (rest % 10) as u8;
            rest /= 10;
        }
        let personal = Personal {
            home: &self.home,
            keys: KEYS,
        };
        if count == 0 {
            let value: &[u8] = if line_breaks { b"true" } else { b"false" };
            gultall_settings::save_override(
                NAME,
                personal,
                "allow_command_like_pastes",
                Some(value),
            )?;
            effective.line_breaks = line_breaks;
        } else {
            gultall_settings::save_override(
                NAME,
                personal,
                "history_entries",
                Some(&digits[cursor..]),
            )?;
            effective.count = count;
        }
        // Budget changes are applied at the next login.
        self.settings.count = effective.count;
        self.settings.line_breaks = effective.line_breaks;
        while self.history.len > effective.count {
            self.history.remove(0);
        }
        self.revision = revision;
        Ok(())
    }

    fn execute(&mut self, owner: u64, input: &[u8], output: &mut [u8]) -> Result<usize> {
        use wire::*;
        let (op, _, a, data) = request(input).ok_or(-22)?;
        let now = p::monotonic_time();
        self.expire_stage(now);
        if self.suspended {
            return Err(-13);
        }
        if op == APPEND && !data.is_empty() {
            let stage = self.uploaded(owner)?;
            if a != stage.data.len() as u64 || data.len() > stage.expected - stage.data.len() {
                self.stage = None;
                return Err(-22);
            }
            stage.data.append(data)?;
            return Ok(0);
        }
        match op {
            QUERY if a == 0 && !data.is_empty() => {
                // A list of one or more NUL-delimited MIME names in client
                // preference order. MIME parameters cannot contain NUL.
                let names = data.strip_suffix(&[0]).ok_or(-22)?;
                let item = self.history.get(0).ok_or(-61)?;
                let (name, size) = names
                    .split(|&b| b == 0)
                    .find_map(|name| {
                        representations(&item.data)
                            .find(|rep| rep.mime == name)
                            .map(|rep| (name, rep.bytes.len()))
                    })
                    .ok_or(-95)?;
                if output.len() < 24 + name.len() {
                    return Err(-90);
                }
                put(output, 0, item.id);
                put(output, 1, self.revision);
                put(output, 2, size as u64);
                output[24..24 + name.len()].copy_from_slice(name);
                Ok(24 + name.len())
            }
            READ if data.len() > 16 => {
                let revision = word(data, 0).unwrap();
                let offset = usize::try_from(word(data, 1).unwrap()).map_err(|_| -22)?;
                if self.revision != revision {
                    return Err(-116);
                }
                let item = self.history.find(a).ok_or(-116)?;
                let name = &data[16..];
                let bytes = representations(&item.data)
                    .find(|rep| rep.mime == name)
                    .ok_or(-95)?
                    .bytes;
                let tail = bytes.get(offset..).ok_or(-22)?;
                let n = tail.len().min(output.len() - 24);
                put(output, 0, revision);
                put(output, 1, offset as u64);
                put(output, 2, n as u64);
                output[24..24 + n].copy_from_slice(&tail[..n]);
                Ok(24 + n)
            }
            LIST if data.len() == 16 => {
                let expected = word(data, 0).unwrap();
                if expected != 0 && self.revision != expected {
                    return Err(-116);
                }
                put(output, 0, self.revision);
                put(output, 1, self.history.len as u64);
                put(output, 2, self.settings.count as u64);
                put(output, 3, u64::from(self.settings.line_breaks));
                let item = usize::try_from(a)
                    .ok()
                    .and_then(|index| self.history.get(index));
                let Some(item) = item else { return Ok(32) };
                put(output, 4, item.id);
                let start = usize::try_from(word(data, 1).unwrap()).map_err(|_| -22)?;
                let mut used = 48usize;
                for (next, rep) in representations(&item.data).enumerate().skip(start) {
                    let end = used.checked_add(16usize + rep.mime.len()).ok_or(-75)?;
                    if end > output.len() {
                        if next == start {
                            return Err(-90);
                        }
                        put(output, 5, next as u64);
                        return Ok(used);
                    }
                    put(&mut output[used..], 0, rep.mime.len() as u64);
                    put(&mut output[used..], 1, rep.bytes.len() as u64);
                    output[used + 16..end].copy_from_slice(rep.mime);
                    used = end;
                }
                put(output, 5, 0);
                Ok(used)
            }
            DROP if data.is_empty() => {
                let index = (0..self.history.len)
                    .find(|&i| self.history.get(i).is_some_and(|item| item.id == a))
                    .ok_or(-2)?;
                self.revision = self.next_revision()?;
                self.history.remove(self.history.len - 1 - index);
                Ok(0)
            }
            CLEAR if a == 0 && data.is_empty() => {
                self.clear()?;
                Ok(0)
            }
            CLAIM_MOVE if data.len() == 8 => {
                if word(data, 0) != Some(self.revision)
                    || self.history.get(0).is_none_or(|item| item.id != a)
                {
                    return Err(-116);
                }
                self.revision = self.next_revision()?;
                self.history.remove(self.history.len - 1);
                Ok(0)
            }
            SETTINGS if a == 0 && data.is_empty() => {
                put(output, 0, self.settings.count as u64);
                put(output, 1, self.settings.budget as u64);
                put(output, 2, u64::from(self.settings.line_breaks));
                Ok(24)
            }
            RESIZE if a != 0 && data.is_empty() => {
                self.mutation(usize::try_from(a).map_err(|_| -22)?, false)?;
                Ok(0)
            }
            SET_BREAKS if a <= 1 && data.is_empty() => {
                self.mutation(0, a != 0)?;
                Ok(0)
            }
            _ => Err(-22),
        }
    }
}

struct Clipboard {
    lock: AtomicU64,
    state: UnsafeCell<State>,
}

// SAFETY: installation precedes all workers. The installed native mutex
// serializes all shared accesses to the state and its owned mappings.
unsafe impl Sync for Clipboard {}

static CLIPBOARD: Clipboard = Clipboard {
    lock: AtomicU64::new(0),
    state: UnsafeCell::new(State::new()),
};

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let handle = CLIPBOARD.lock.load(Ordering::Acquire);
    // SAFETY: the compositor retains the installed mutex for its lifetime.
    assert_eq!(unsafe { p::mutex_lock(handle) }, 0);
    // SAFETY: the native mutex grants exclusive access for this invocation.
    let result = f(unsafe { &mut *CLIPBOARD.state.get() });
    // SAFETY: the mutable borrow ended and the current continuation owns the mutex.
    assert_eq!(unsafe { p::mutex_unlock(handle) }, 0);
    result
}

pub(super) fn install(startup: &p::Startup) -> Result<Handle> {
    let desc = p::MutexDesc {
        size: size_of::<p::MutexDesc>() as u64,
        version: 1,
        flags: 0,
        reserved: 0,
    };
    // SAFETY: descriptor is private and stable during the synchronous call.
    let mutex = Handle::new(unsafe { p::mutex_create(&desc as *const _ as u64) })?;
    CLIPBOARD.lock.store(mutex.0, Ordering::Release);
    let mut env = p::Environment::new();
    // SAFETY: init's startup environment remains resident during startup.
    unsafe { env.from_startup(startup)? };
    if let Some(home) = env.get(b"HOME")? {
        with(|state| state.home.append(home))?;
        match preferences(home) {
            Ok(settings) => with(|state| state.settings = settings),
            Err(code) => crate::log_error(b"compositor: clipboard.jsonc, using defaults ", code),
        }
    }
    Ok(mutex)
}

pub(super) fn expire() {
    with(|state| state.expire_stage(p::monotonic_time()));
}

pub(super) fn retire(owner: u64) {
    with(|state| {
        if state
            .stage
            .as_ref()
            .is_some_and(|stage| stage.owner == owner)
        {
            state.cancel_stage();
        }
    });
}

pub(super) fn suspend() -> Result<()> {
    with(|state| {
        if !state.suspended {
            state.revision = state.next_revision()?;
            state.suspended = true;
            state.cancel_stage();
        }
        Ok(())
    })
}

pub(super) fn resume() {
    with(|state| state.suspended = false);
}

fn begin(owner: u64, length: u64) -> Result<usize> {
    let expected = usize::try_from(length)
        .ok()
        .filter(|&n| n != 0)
        .ok_or(-22)?;
    with(|state| {
        let now = p::monotonic_time();
        state.expire_stage(now);
        if state.suspended {
            return Err(-13);
        }
        if expected
            .checked_add(ITEM_HEADER)
            .is_none_or(|n| n > state.settings.budget)
        {
            return Err(-27);
        }
        if state.stage.is_some() {
            return Err(-16);
        }
        state.stage = Some(Stage {
            owner,
            deadline: now.saturating_add(desktop::IDLE_DEADLINE),
            expected,
            in_flight: true,
            canceled: false,
            data: Buffer::new(),
        });
        Ok(())
    })?;
    let mut data = Buffer::new();
    let funding = data.reserve(expected);
    with(move |state| {
        state.expire_stage(p::monotonic_time());
        let stage = state.stage.as_mut().expect("checkout retains staging slot");
        if stage.canceled || funding.is_err() {
            drop(data);
            state.stage = None;
            return funding.and(Err(-116));
        }
        stage.data = data;
        stage.in_flight = false;
        Ok(0)
    })
}

fn commit(owner: u64, output: &mut [u8]) -> Result<usize> {
    let data = with(|state| -> Result<Buffer<u8>> {
        state.expire_stage(p::monotonic_time());
        if state.suspended {
            return Err(-13);
        }
        let stage = state.uploaded(owner)?;
        if stage.data.len() != stage.expected {
            state.stage = None;
            return Err(-22);
        }
        stage.in_flight = true;
        Ok(core::mem::replace(&mut stage.data, Buffer::new()))
    })?;
    let valid = wire::valid_item(&data);
    with(move |state| {
        state.expire_stage(p::monotonic_time());
        let stage = state.stage.take().expect("checkout retains staging slot");
        if stage.canceled {
            drop(data);
            return Err(-116);
        }
        if !valid {
            drop(data);
            return Err(-22);
        }
        let id = state.publish(data)?;
        wire::put(output, 0, id);
        Ok(8)
    })
}

pub(super) fn service(owner: u64, input: &[u8], output: &mut [u8]) -> Result<usize> {
    let (op, id, a, data) = wire::request(input).ok_or(-22)?;
    let body = &mut output[desktop::HEADER..];
    let result = match op {
        wire::BEGIN if data.is_empty() => begin(owner, a),
        wire::COMMIT if a == 0 && data.is_empty() => commit(owner, body),
        _ => with(|state| state.execute(owner, input, body)),
    };
    let (code, size) = match result {
        Ok(size) => (0, size),
        Err(code) => (code, 0),
    };
    wire::reply(id, code, output);
    Ok(desktop::HEADER + size)
}

/// Only for the attached launcher. Never expose history or non-text formats.
pub(super) fn search_text(write: Option<&[u8]>, output: &mut [u8]) -> Result<usize> {
    let mut data = Buffer::new();
    if let Some(text) = write {
        if text.is_empty() || text.len() > crate::shell_protocol::SEARCH_LIMIT {
            return Err(-22);
        }
        data.append(&(wire::TEXT.len() as u64).to_le_bytes())?;
        data.append(&(text.len() as u64).to_le_bytes())?;
        data.append(wire::TEXT)?;
        data.append(text)?;
        if !wire::valid_item(&data) {
            return Err(-22);
        }
    }
    with(move |state| {
        if state.suspended {
            return Err(-13);
        }
        if write.is_some() {
            state.publish(data)?;
            return Ok(0);
        }
        let item = state.history.get(0).ok_or(-61)?;
        let text = wire::representations(&item.data)
            .find(|rep| rep.mime == wire::TEXT)
            .ok_or(-95)?
            .bytes;
        output
            .get_mut(..text.len())
            .ok_or(-90)?
            .copy_from_slice(text);
        Ok(text.len())
    })
}
