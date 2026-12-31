//! Managed input aggregation. Lock order: management -> source -> core -> queue
//! -> task park. The management lock is never acquired by report producers.
//! Subscription objects retain owners; core fanout retains only queue backing.
use crate::{
    arch, clock,
    fs_ref::{Pending, Retire, Strong},
    heap::{Allocation, Owned, Segmented},
    input::{self, CAPACITY, Event, KEY_BYTES, RECORD},
    ipc::Condition,
    task::{self, Task, WakeBatch},
    threads::{self, HandleStorage},
    vfs::Sleeping,
};
#[path = "seat_paste.rs"]
mod paste;
use core::sync::atomic::{AtomicU64, Ordering};
pub(crate) use paste::CHUNK_BYTES as PASTE_CHUNK_BYTES;
use paste::Paste;
static IDS: AtomicU64 = AtomicU64::new(1);
#[cfg(not(feature = "qualification"))]
static OVERFLOW_LOGS: AtomicU64 = AtomicU64::new(0);
#[derive(Clone)]
pub enum Object {
    Manager,
    Control(Strong<Owner>),
    Subscription(Strong<Reader>),
}
pub struct Owner {
    core: Option<Strong<Core>>,
    bindings: Sleeping<Option<Owned<Binding>>>,
}
struct Binding {
    authority: Option<Strong<crate::authority::Token>>,
    source: Option<Strong<input::Source>>,
    next: Option<Owned<Binding>>,
}
pub struct Core {
    pub id: u64,
    state: Sleeping<State>,
}
struct State {
    sequence: u64,
    generation: u64,
    routing: u64,
    console_route: u64,
    #[cfg(feature = "m37a-broker-tests")]
    handoff_tally: Option<HandoffTally>,
    terminal: bool,
    sources: Option<Owned<Entry>>,
    queues: Option<Owned<Link>>,
    next: u64,
}
#[cfg(feature = "m37a-broker-tests")]
struct HandoffTally {
    domain: u64,
    keys: usize,
    desktop: usize,
    text: usize,
}
struct Entry {
    id: u64,
    membership: u64,
    flags: u64,
    sequence: u64,
    keys: [u8; KEY_BYTES],
    next: Option<Owned<Entry>>,
}
struct Link {
    id: u64,
    queue: Option<Strong<Queue>>,
    next: Option<Owned<Link>>,
}
pub struct Reader {
    registration: Option<crate::authority::Registration>,
    owner_registration: Option<crate::authority::Registration>,
    owner: Option<Strong<Owner>>,
    queue: Option<Strong<Queue>>,
    id: u64,
}
pub(crate) struct Queue {
    state: Condition<Fifo>,
}
pub(crate) struct JobRoute {
    pub token: Strong<crate::authority::Token>,
    pub job: Strong<crate::console_job::Job>,
}
struct Fifo {
    authority: Option<Strong<crate::authority::Token>>,
    storage: Allocation,
    // Private pre-event held bit, used to reconstruct a snapshot before replay.
    previous: [bool; CAPACITY],
    console: bool,
    route: Option<u64>,
    job: Option<JobRoute>,
    accepting: bool,
    suspended: bool,
    partial: bool,
    needs_snapshot: bool,
    head: usize,
    len: usize,
    generation: u64,
    routing_generation: u64,
    // Last loss epoch, retained across reader changes and successful SYNCs.
    loss_generation: u64,
    synchronized: bool,
    terminal: bool,
    active: bool,
    wait: threads::WaitQueue,
    paste: Option<Paste>,
}
impl Fifo {
    fn lose_input(&mut self) -> bool {
        self.synchronized = false;
        self.paste = None;
        self.active = false;
        let exhausted = next(&mut self.generation).is_err();
        self.loss_generation = self.generation;
        self.terminal |= exhausted;
        exhausted
    }

    fn authorizes(&self, token: Option<&crate::authority::Token>) -> bool {
        if self.suspended {
            false
        } else if self.console {
            token.is_some_and(|t| self.route == Some(t.id) && t.active())
        } else {
            self.authority.as_ref().is_none_or(|a| a.active())
        }
    }

    fn paste_mut(
        &mut self,
        token: &crate::authority::Token,
        sequence: u64,
    ) -> Result<&mut Paste, i64> {
        if !self.accepting || !self.authorizes(Some(token)) {
            return Err(-116);
        }
        self.paste
            .as_mut()
            .filter(|paste| paste.sequence == sequence)
            .ok_or(-116)
    }

    fn record(&self, index: usize) -> &[u8] {
        let at = index * RECORD;
        &self.storage.as_slice()[at..at + RECORD]
    }

    fn push(&mut self, bytes: &[u8; RECORD], previous: bool) {
        debug_assert!(self.len < CAPACITY);
        let index = (self.head + self.len) % CAPACITY;
        let offset = index * RECORD;
        self.storage.as_mut_slice()[offset..offset + RECORD].copy_from_slice(bytes);
        self.previous[index] = previous;
        self.len += 1;
    }

    fn first_paste(&self) -> bool {
        self.len != 0 && self.record(self.head)[24..26] == paste::KIND.to_le_bytes()
    }

    fn active_paste_at_head(&self) -> Option<&Paste> {
        self.paste
            .as_ref()
            .filter(|paste| self.first_paste() && self.sequence_at(0) == paste.sequence)
    }

    fn ready_count(&self) -> usize {
        // One synthesized record at a time when the paste is at the head.
        // Later physical reports wait for the logical paste to end.
        self.active_paste_at_head()
            .map_or(self.len, |paste| usize::from(paste.front().is_some()))
    }

    fn front(&self) -> Option<[u8; RECORD]> {
        if self.len == 0 {
            return None;
        }
        let mut bytes: [u8; RECORD] = self.record(self.head).try_into().unwrap();
        if let Some(paste) = self.active_paste_at_head() {
            let (code, value) = paste.front()?;
            bytes[26..28].copy_from_slice(&code.to_le_bytes());
            bytes[28..32].copy_from_slice(&value.to_le_bytes());
        }
        Some(bytes)
    }

    fn commit_record(&mut self, bytes: &[u8; RECORD]) {
        if self.first_paste() {
            match u16::from_le_bytes(bytes[26..28].try_into().unwrap()) {
                code @ (paste::BEGIN | paste::SCALAR) => {
                    self.paste.as_mut().unwrap().pop(code);
                    return;
                }
                paste::END => self.paste = None,
                _ => {}
            }
        }
        self.pop();
    }

    fn sequence_at(&self, offset: usize) -> u64 {
        let record = self.record((self.head + offset) % CAPACITY);
        u64::from_le_bytes(record[16..24].try_into().unwrap())
    }

    fn first_complete_report(&self) -> usize {
        if !self.partial || self.len == 0 {
            return 0;
        }
        // All records of the partially consumed report share its sequence.
        let partial_sequence = self.sequence_at(0);
        (1..self.len)
            .find(|&offset| self.sequence_at(offset) != partial_sequence)
            .unwrap_or(self.len)
    }

    fn pop(&mut self) {
        let record = self.record(self.head);
        self.partial = !self.first_paste() && record[24..28] != [0; 4];
        self.head = (self.head + 1) % CAPACITY;
        self.len -= 1;
    }

    fn rewind_keys(&self, start: usize, source: u64, keys: &mut [u8; KEY_BYTES]) {
        for i in (start..self.len).rev() {
            let index = (self.head + i) % CAPACITY;
            let record = self.record(index);
            if record[24..26] == [1, 0] && record[8..16] == source.to_le_bytes() {
                let code = u16::from_le_bytes(record[26..28].try_into().unwrap()) as usize;
                let mask = 1 << (code % 8);
                if self.previous[index] {
                    keys[code / 8] |= mask;
                } else {
                    keys[code / 8] &= !mask;
                }
            }
        }
    }
}
fn alloc(_: gultall_core::Error) -> i64 {
    -12
}
fn next(value: &mut u64) -> Result<u64, i64> {
    *value = value.checked_add(1).ok_or(-75)?;
    Ok(*value)
}
impl Link {
    fn queue(&self) -> &Strong<Queue> {
        self.queue.as_ref().unwrap()
    }
}
impl Retire for Queue {
    fn retire(&mut self, _: &mut Pending) {}
}
impl Retire for Core {
    fn retire(&mut self, pending: &mut Pending) {
        let s = self.state.get_mut();
        while let Some(mut e) = s.sources.take() {
            s.sources = e.next.take();
        }
        while let Some(mut l) = s.queues.take() {
            s.queues = l.next.take();
            pending.release(l.queue.take());
        }
    }
}
impl Retire for Owner {
    fn retire(&mut self, pending: &mut Pending) {
        #[cfg(feature = "qualification")]
        crate::keyboard_tests::checkpoint(24);
        while let Some(mut b) = self.bindings.get_mut().take() {
            *self.bindings.get_mut() = b.next.take();
            let mut source = b.source.as_ref().unwrap().state.cleanup();
            if source.seat.as_ref().is_some_and(|c| c.id == self.core().id) {
                source.seat = None;
            }
            drop(source);
            pending.release(b.source.take());
            drop(b);
        }
        pending.release(self.core.take());
        // No live Reader can remain: every Reader pins this owner.
    }
}
impl Retire for Reader {
    fn retire(&mut self, pending: &mut Pending) {
        drop(self.owner_registration.take());
        drop(self.registration.take());
        let owner = self.owner.as_ref().unwrap();
        let mut s = owner.core().state.cleanup();
        let mut at = &mut s.queues;
        while at.as_ref().is_some_and(|l| l.id != self.id) {
            at = &mut at.as_mut().unwrap().next;
        }
        if let Some(mut l) = at.take() {
            *at = l.next.take();
            pending.release(l.queue.take());
        }
        drop(s);
        pending.release(self.queue.take());
        pending.release(self.owner.take());
    }
}
impl State {
    fn modifiers(&self) -> u32 {
        let mut m = 0;
        let mut at = self.sources.as_deref();
        while let Some(e) = at {
            m |= input::modifiers(&e.keys);
            at = e.next.as_deref();
        }
        m
    }
    fn invalidate(&mut self) {
        if next(&mut self.generation).is_err() {
            self.terminal = true;
            crate::log!("INPUT seat terminal: inventory generation exhausted\n");
        }
        let mut at = self.queues.as_deref();
        while let Some(l) = at {
            let mut q = l.queue().state.lock();
            let exhausted = q.lose_input();
            q.terminal |= self.terminal;
            drop(q);
            if exhausted {
                crate::log!("INPUT seat subscription terminal: generation exhausted\n");
            }
            at = l.next.as_deref();
        }
    }
    fn publish(
        &mut self,
        seat_id: u64,
        source_id: u64,
        records: &[[u8; RECORD]],
        previous: &[bool],
        interrupt: bool,
        suspend: bool,
    ) -> bool {
        #[cfg(feature = "m37a-broker-tests")]
        let keys = records
            .iter()
            .filter(|event| event[24..26] == [1, 0])
            .count();
        #[cfg(feature = "m37a-broker-tests")]
        if let Some(tally) = &mut self.handoff_tally {
            tally.keys += keys;
        }
        let mut overflowed = false;
        let mut at = self.queues.as_deref();
        while let Some(l) = at {
            let mut q = l.queue().state.lock();
            if q.suspended
                || (q.console && !q.accepting)
                || q.authority.as_ref().is_some_and(|a| !a.active())
            {
                at = l.next.as_deref();
                continue;
            }
            if (interrupt || suspend)
                && let Some(route) = &q.job
                && route.token.active()
            {
                // The core still serializes routing. Cancellation takes the
                // job lock and queues the closed membership for the I/O worker.
                let job = route.job.clone();
                drop(q);
                if interrupt {
                    job.interrupt();
                } else {
                    job.request_stop();
                }
                q = l.queue().state.lock();
            }
            let mut exhausted = false;
            let mut lost_info = None;
            if self.terminal {
                q.terminal = true;
            } else if records.len() > CAPACITY - q.len {
                let q_len = q.len;
                exhausted = q.lose_input();
                overflowed = true;
                lost_info = Some((q_len, q.loss_generation));
            } else {
                #[cfg(feature = "m37a-broker-tests")]
                if let Some(tally) = &mut self.handoff_tally {
                    if q.console {
                        tally.text += keys;
                    }
                    if q.authority.as_ref().is_some_and(|a| a.id == tally.domain) {
                        tally.desktop += keys;
                    }
                }
                for (b, prior) in records.iter().zip(previous) {
                    q.push(b, *prior);
                }
            }
            drop(q);
            #[cfg(not(feature = "qualification"))]
            if let Some((q_len, loss_gen)) = lost_info
                && OVERFLOW_LOGS.fetch_add(1, Ordering::Relaxed) < 8
            {
                crate::klog::public!(
                    "INPUT seat overflow: seat={} source={} q_len={} need={} loss_gen={}",
                    seat_id,
                    source_id,
                    q_len,
                    records.len(),
                    loss_gen,
                );
            }
            #[cfg(feature = "qualification")]
            let _ = (seat_id, source_id, lost_info);
            if exhausted {
                crate::log!("INPUT seat subscription terminal: generation exhausted\n");
            }
            at = l.next.as_deref();
        }
        overflowed
    }

    /// Serialized with source publication and SYNC capture by the core lock.
    /// Change only queues installed under the selected child input domain.
    fn route_domain(
        &mut self,
        domain: &crate::authority::Token,
        suspended: bool,
    ) -> Result<u64, i64> {
        let mut count = 0;
        let mut exhausted = false;
        let mut changed = false;
        let mut at = self.queues.as_deref();
        while let Some(link) = at {
            let mut q = link.queue().state.lock();
            if q.authority
                .as_deref()
                .is_some_and(|a| core::ptr::eq(a, domain))
            {
                count += 1;
                if q.suspended != suspended {
                    if !changed {
                        // A partially captured pointer frame may cross this boundary.
                        next(&mut self.routing)?;
                        changed = true;
                    }
                    q.head = 0;
                    q.len = 0;
                    q.partial = false;
                    q.synchronized = false;
                    q.active = false;
                    if next(&mut q.generation).is_err() || next(&mut q.routing_generation).is_err()
                    {
                        q.terminal = true;
                        exhausted = true;
                    }
                    q.suspended = suspended || q.terminal;
                }
            }
            at = link.next.as_deref();
        }
        if exhausted { Err(-75) } else { Ok(count) }
    }
    fn boundary(&mut self) -> Option<(u64, u64)> {
        match (next(&mut self.sequence), clock::monotonic_ns()) {
            (Ok(sequence), Ok(time)) => Some((sequence, time)),
            _ => {
                self.terminal = true;
                crate::log!("INPUT seat terminal: sequence or clock exhausted\n");
                self.invalidate();
                None
            }
        }
    }
    fn membership(&mut self, seat_id: u64, id: u64, code: u16) {
        self.invalidate();
        if let Some((sequence, time)) = self.boundary() {
            let e = Event {
                time,
                source: id,
                sequence,
                kind: 0x100,
                code,
                value: 0,
                flags: 0,
                modifiers: self.modifiers(),
            };
            let end = Event {
                kind: 0,
                code: 0,
                ..e
            };
            let _ = self.publish(
                seat_id,
                id,
                &[e.bytes(), end.bytes()],
                &[false; 2],
                false,
                false,
            );
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ReportBoundary {
    Unbound,
    Bound {
        core: u64,
        membership: u64,
        routing: u64,
    },
}
impl Core {
    fn boundary_for(&self, s: &State, id: u64) -> ReportBoundary {
        let mut at = s.sources.as_deref();
        while let Some(entry) = at {
            if entry.id == id {
                return ReportBoundary::Bound {
                    core: self.id,
                    membership: entry.membership,
                    routing: s.routing,
                };
            }
            at = entry.next.as_deref();
        }
        ReportBoundary::Unbound
    }

    /// Source serialization excludes unbind while sampling this seat.
    pub fn report_boundary(&self, id: u64) -> ReportBoundary {
        self.boundary_for(&self.state.cleanup(), id)
    }
    /// Called with source serialization held, before its observed state commits.
    /// Returns true if any active seat subscriber FIFO overflowed on this report.
    pub fn report(
        &self,
        id: u64,
        source_sequence: u64,
        events: &[(u16, u16, i32)],
        boundary: Option<ReportBoundary>,
        flags: u32,
    ) -> bool {
        let mut s = self.state.cleanup();
        if s.terminal {
            return false;
        }
        let crossed = boundary.is_some_and(|start| start != self.boundary_for(&s, id));
        let Some((sequence, time)) = s.boundary() else {
            return false;
        };
        let mut records = [[0u8; RECORD]; CAPACITY];
        let mut previous = [false; CAPACITY];
        let mut interrupt = false;
        let mut suspend = false;
        for (i, &(kind, code, value)) in events.iter().enumerate() {
            let mut keyboard = false;
            let mut at = s.sources.as_deref_mut();
            while let Some(e) = at {
                if e.id == id {
                    e.sequence = source_sequence;
                    keyboard = e.flags & input::SEAT_KEYBOARD != 0;
                    if kind == 1 {
                        let k = usize::from(code);
                        previous[i] = e.keys[k / 8] & (1 << (k % 8)) != 0;
                        if value == 0 {
                            e.keys[k / 8] &= !(1 << (k % 8));
                        } else {
                            e.keys[k / 8] |= 1 << (k % 8);
                        }
                    }
                    break;
                }
                at = e.next.as_deref_mut();
            }
            let modifiers = s.modifiers();
            let fresh_control = keyboard
                && (kind, value) == (1, 1)
                && !previous[i]
                && modifiers & 12 != 0
                && modifiers & 240 == 0;
            interrupt |= fresh_control && code == 46;
            suspend |= fresh_control && code == 44;
            records[i] = Event {
                time,
                source: id,
                sequence,
                kind,
                code,
                value,
                flags,
                modifiers,
            }
            .bytes();
        }
        if crossed {
            // The newly synchronized reader must see the committed held state.
            // Invalidate under the same core lock that applies button changes.
            s.invalidate();
            false
        } else {
            s.publish(
                self.id,
                id,
                &records[..events.len()],
                &previous[..events.len()],
                interrupt,
                suspend,
            )
        }
    }
    /// A pointer report was lost while this source remained bound. Clear
    /// its held state and require a fresh snapshot without delivering a
    /// fabricated button edge to the current target. Source lock precedes core.
    pub fn source_loss(&self, id: u64, source_sequence: u64) {
        let mut state = self.state.cleanup();
        let mut at = state.sources.as_deref_mut();
        while let Some(entry) = at {
            if entry.id == id {
                entry.keys.fill(0);
                entry.sequence = source_sequence;
                state.invalidate();
                state.boundary();
                return;
            }
            at = entry.next.as_deref_mut();
        }
    }

    /// Source lock precedes core; no owner reference is retained by a source.
    pub fn detach(&self, id: u64) {
        let mut s = self.state.cleanup();
        let mut at = &mut s.sources;
        while at.as_ref().is_some_and(|e| e.id != id) {
            at = &mut at.as_mut().unwrap().next;
        }
        if let Some(mut e) = at.take() {
            *at = e.next.take();
            s.membership(self.id, id, 2);
        }
    }
    pub fn notify(&self) {
        // Pin one backing at a time. Registration IDs never repeat, so unlink
        // and concurrent registration cannot make this traversal dereference stale links.
        let end = self.state.cleanup().next;
        let mut after = 0;
        loop {
            let q = {
                let s = self.state.cleanup();
                let mut at = s.queues.as_deref();
                let mut found = None;
                while let Some(l) = at {
                    if l.id > after && l.id < end {
                        found = Some((l.id, l.queue().clone()));
                        break;
                    }
                    at = l.next.as_deref();
                }
                found
            };
            let Some((id, q)) = q else {
                break;
            };
            after = id;
            q.notify();
        }
    }
}
impl Owner {
    fn core(&self) -> &Strong<Core> {
        self.core.as_ref().unwrap()
    }
    fn new() -> Result<Strong<Self>, i64> {
        let id = IDS
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_add(1))
            .map_err(|_| -75)?;
        Strong::new(Self {
            core: Some(
                Strong::new(Core {
                    id,
                    state: Sleeping::new(State {
                        sequence: 0,
                        generation: 0,
                        routing: 0,
                        console_route: 0,
                        #[cfg(feature = "m37a-broker-tests")]
                        handoff_tally: None,
                        terminal: false,
                        sources: None,
                        queues: None,
                        next: 1,
                    }),
                })
                .map_err(alloc)?,
            ),
            bindings: Sleeping::new(None),
        })
        .map_err(alloc)
    }
    /// Private seat with one synthetic keyboard. Neither object is registered
    /// as a device or exposed as a seat-management capability.
    pub(crate) fn virtual_keyboard() -> Result<(Strong<Self>, Strong<input::Source>), i64> {
        let owner = Self::new()?;
        let keyboard = input::Source::new([255; KEY_BYTES]).map_err(alloc)?;
        owner.bind_authorized(&keyboard, None)?;
        Ok((owner, keyboard))
    }

    #[cfg(feature = "qualification")]
    fn bind(&self, source: &Strong<input::Source>) -> Result<u64, i64> {
        self.bind_authorized(source, None)
    }
    fn bind_authorized(
        &self,
        source: &Strong<input::Source>,
        authority: Option<&Strong<crate::authority::Token>>,
    ) -> Result<u64, i64> {
        let mut entry = Owned::new(Entry {
            id: source.id,
            membership: 0,
            flags: source.seat_flags(),
            sequence: 0,
            keys: [0; KEY_BYTES],
            next: None,
        })
        .map_err(alloc)?;
        let mut binding = Owned::new(Binding {
            authority: authority.cloned(),
            source: Some(source.clone()),
            next: None,
        })
        .map_err(alloc)?;
        #[cfg(feature = "qualification")]
        crate::keyboard_tests::checkpoint(20);
        let _effect = authority
            .map(|a| a.gate.0.lock())
            .transpose()
            .map_err(crate::filesystem::errno)?;
        if authority.is_some_and(|a| !a.active()) {
            return Err(-13);
        }
        let mut bindings = self.bindings.lock().map_err(crate::filesystem::errno)?;
        let mut src = source.state.lock().map_err(crate::filesystem::errno)?;
        if !src.connected {
            return Err(-19);
        }
        if src.seat.is_some() {
            return Err(-16);
        }
        let mut s = self.core().state.lock().map_err(crate::filesystem::errno)?;
        if s.terminal {
            return Err(-19);
        }
        if s.sequence == u64::MAX || s.generation == u64::MAX {
            s.terminal = true;
            s.invalidate();
            crate::log!("INPUT seat terminal: membership counter exhausted\n");
            drop(s);
            drop(src);
            drop(bindings);
            self.core().notify();
            return Err(-75);
        }
        entry.membership = s.generation + 1;
        entry.keys = src.keys;
        entry.sequence = src.sequence;
        let mut at = &mut s.sources;
        while at.as_ref().is_some_and(|e| e.id < source.id) {
            at = &mut at.as_mut().unwrap().next;
        }
        entry.next = at.take();
        *at = Some(entry);
        src.seat = Some(self.core().clone());
        binding.next = bindings.take();
        *bindings = Some(binding);
        s.membership(self.core().id, source.id, 1);
        drop(s);
        drop(src);
        drop(bindings);
        self.core().notify();
        #[cfg(not(feature = "qualification"))]
        crate::klog::public!(
            "INPUT seat: attached source {} seat {} flags={:#x}",
            source.id,
            self.core().id,
            source.seat_flags(),
        );
        #[cfg(feature = "qualification")]
        crate::keyboard_tests::checkpoint(21);
        Ok(0)
    }
    /// Revocation callback, outside short locks. Keep other domains' bindings.
    pub(crate) fn retire_bindings(&self, domain: u64) {
        loop {
            let mut bindings = self.bindings.cleanup();
            let mut at = &mut *bindings;
            while at
                .as_ref()
                .is_some_and(|b| b.authority.as_ref().is_none_or(|a| a.id != domain))
            {
                at = &mut at.as_mut().unwrap().next;
            }
            let Some(mut old) = at.take() else { break };
            *at = old.next.take();
            let source = old.source.as_ref().unwrap();
            let mut state = source.state.cleanup();
            if state.seat.as_ref().is_some_and(|c| c.id == self.core().id) {
                self.core().detach(source.id);
                state.seat = None;
            }
            drop(state);
            drop(bindings);
            drop(old);
            self.core().notify();
        }
    }
    fn unbind(&self, id: u64) -> Result<u64, i64> {
        #[cfg(feature = "qualification")]
        crate::keyboard_tests::checkpoint(22);
        let mut bindings = self.bindings.lock().map_err(crate::filesystem::errno)?;
        let mut at = &mut *bindings;
        while at
            .as_ref()
            .is_some_and(|b| b.source.as_ref().unwrap().id != id)
        {
            at = &mut at.as_mut().unwrap().next;
        }
        let b = at.as_ref().ok_or(-2)?;
        let mut src = b
            .source
            .as_ref()
            .unwrap()
            .state
            .lock()
            .map_err(crate::filesystem::errno)?;
        if src.seat.as_ref().is_some_and(|c| c.id == self.core().id) {
            self.core().detach(id);
            src.seat = None;
        }
        drop(src);
        let mut old = at.take().unwrap();
        *at = old.next.take();
        drop(bindings);
        drop(old);
        self.core().notify();
        #[cfg(feature = "qualification")]
        crate::keyboard_tests::checkpoint(23);
        Ok(0)
    }
    #[cfg(feature = "qualification")]
    fn subscribe(owner: &Strong<Self>) -> Result<Strong<Reader>, i64> {
        Self::subscribe_authorized(owner, None)
    }
    pub(crate) fn subscribe_authorized(
        owner: &Strong<Self>,
        authority: Option<Strong<crate::authority::Token>>,
    ) -> Result<Strong<Reader>, i64> {
        Self::subscribe_inner(owner, authority, false)
    }
    pub(crate) fn subscribe_console(owner: &Strong<Self>) -> Result<Strong<Reader>, i64> {
        Self::subscribe_inner(owner, None, true)
    }
    fn subscribe_inner(
        owner: &Strong<Self>,
        authority: Option<Strong<crate::authority::Token>>,
        console: bool,
    ) -> Result<Strong<Reader>, i64> {
        let queue = Strong::new(Queue {
            state: Condition::new(
                Fifo {
                    authority: authority.clone(),
                    storage: Allocation::new(CAPACITY * RECORD, 8).map_err(alloc)?,
                    previous: [false; CAPACITY],
                    console,
                    route: None,
                    job: None,
                    accepting: false,
                    suspended: false,
                    partial: false,
                    needs_snapshot: false,
                    head: 0,
                    len: 0,
                    generation: 0,
                    routing_generation: 0,
                    loss_generation: 0,
                    synchronized: false,
                    terminal: false,
                    active: false,
                    wait: threads::WaitQueue::new(),
                    paste: None,
                },
                true,
            ),
        })
        .map_err(alloc)?;
        let mut link = Owned::new(Link {
            id: 0,
            queue: Some(queue.clone()),
            next: None,
        })
        .map_err(alloc)?;
        let mut s = owner
            .core()
            .state
            .lock()
            .map_err(crate::filesystem::errno)?;
        if s.terminal {
            return Err(-19);
        }
        let id = s.next;
        s.next = id.checked_add(1).ok_or(-75)?;
        // Reader remains private; use a separate immutable ID chosen before allocation.
        drop(s);
        let registration = authority
            .as_ref()
            .map(|a| crate::authority::Token::register(a, crate::authority::Queue::Seat(queue)))
            .transpose()?;
        let owner_registration = authority
            .as_ref()
            .map(|a| {
                crate::authority::Token::register(
                    a,
                    crate::authority::Queue::SeatOwner(owner.clone(), a.clone()),
                )
            })
            .transpose()?;
        let reader = Strong::new(Reader {
            owner_registration,
            registration,
            owner: Some(owner.clone()),
            queue: Some(link.queue().clone()),
            id,
        })
        .map_err(alloc)?;
        let mut s = owner
            .core()
            .state
            .lock()
            .map_err(crate::filesystem::errno)?;
        if s.terminal {
            return Err(-19);
        }
        link.id = id; // Keep links ordered for allocation-free notification.
        let mut at = &mut s.queues;
        while at.as_ref().is_some_and(|l| l.id < id) {
            at = &mut at.as_mut().unwrap().next;
        }
        link.next = at.take();
        *at = Some(link);
        Ok(reader)
    }
}
impl Queue {
    #[cfg(feature = "console-tests")]
    pub(crate) fn test_blocked(&self) -> bool {
        let q = self.state.lock();
        let p = q.wait.front();
        // SAFETY: the queue condition pins its registered continuation.
        !p.is_null() && unsafe { crate::task::test_park_state(&*p) == 2 }
    }

    pub(crate) fn notify(&self) {
        let n = self.state.lock().wait.len();
        for _ in 0..n {
            let flags = arch::disable();
            let mut wakes = WakeBatch::new();
            let mut q = self.state.lock();
            let p = q.wait.pop();
            if !p.is_null() {
                wakes.wake(p);
            }
            drop(q);
            wakes.publish();
            arch::restore(flags);
            if p.is_null() {
                break;
            }
        }
    }
    fn reserve(
        &self,
        t: &Task,
        sync: bool,
        token: Option<&crate::authority::Token>,
    ) -> Result<Reservation<'_>, i64> {
        #[cfg(feature = "qualification")]
        tests::window(t, 1);
        loop {
            let flags = arch::disable();
            let mut q = self.state.lock();
            let error = if t.space.terminating.load(Ordering::Acquire)
                || !task::grant(task::current(), || {})
            {
                Some(-125)
            } else if !q.authorizes(token) {
                Some(-13)
            } else if q.terminal {
                Some(-19)
            } else if !sync && (!q.synchronized || q.needs_snapshot) {
                Some(-75)
            } else {
                None
            };
            if let Some(e) = error {
                drop(q);
                arch::restore(flags);
                return Err(e);
            }
            let count = q.ready_count();
            if !q.active && (sync || count != 0) {
                let generation = q.generation;
                let routing_generation = q.routing_generation;
                let granted = task::grant(task::current(), || q.active = true);
                drop(q);
                arch::restore(flags);
                return if granted {
                    Ok(Reservation {
                        queue: self,
                        generation,
                        routing_generation,
                        count,
                    })
                } else {
                    Err(-125)
                };
            }
            let p = task::current();
            #[cfg(feature = "qualification")]
            tests::window(t, 2);
            task::prepare_park(p);
            q.wait.push(p);
            #[cfg(feature = "qualification")]
            tests::waiting();
            drop(q);
            #[cfg(feature = "qualification")]
            tests::window(t, 3);
            task::park_job_boundary(flags);
            self.state.lock().wait.remove(p);
        }
    }
}
struct Reservation<'a> {
    queue: &'a Queue,
    generation: u64,
    routing_generation: u64,
    count: usize,
}
impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        let mut q = self.queue.state.lock();
        if q.generation == self.generation {
            q.active = false;
        }
        drop(q);
        self.queue.notify();
    }
}
impl Reader {
    pub(crate) fn derived(
        &self,
        authority: Strong<crate::authority::Token>,
    ) -> Result<Strong<Reader>, i64> {
        Owner::subscribe_authorized(self.owner.as_ref().unwrap(), Some(authority))
    }
    fn authorized(&self, token: Option<&crate::authority::Token>) -> Result<(), i64> {
        if self.queue().state.lock().authorizes(token) {
            Ok(())
        } else {
            Err(-13)
        }
    }
    pub(crate) fn watch_console(
        &self,
        token: &Strong<crate::authority::Token>,
    ) -> Result<crate::authority::Registration, i64> {
        crate::authority::Token::register(
            token,
            crate::authority::Queue::Seat(self.queue.as_ref().unwrap().clone()),
        )
    }
    /// Session transition lock required. Core then FIFO serialization makes
    /// the routing change atomic with publication and consumption.
    pub(crate) fn route_console(
        &self,
        route: Option<u64>,
        accepting: bool,
        discard: bool,
        job: Option<JobRoute>,
    ) -> Result<(), i64> {
        let mut core = self.core().state.cleanup();
        let mut q = self.queue().state.lock();
        let generation = q.generation.checked_add(1).ok_or(-75)?;
        let routing = next(&mut core.console_route)?;
        // The queued placeholder already represents cancellation. Dropping
        // progress leaves its sequence in the same position between key reports.
        q.paste = None;
        if discard {
            next(&mut core.routing)?;
            q.head = 0;
            q.len = 0;
            q.partial = false;
            q.synchronized = false;
        } else {
            // A successor cannot assemble the suffix of a report whose prefix
            // was already committed to the outgoing reader.
            while q.partial && q.len != 0 {
                q.pop();
            }
        }
        q.route = route;
        let previous = core::mem::replace(&mut q.job, job);
        q.needs_snapshot = route.is_some();
        q.accepting = accepting;
        q.active = false;
        q.generation = generation;
        q.routing_generation = routing;
        drop(q);
        drop(core);
        drop(previous);
        self.queue().notify();
        Ok(())
    }
    pub(crate) fn paste_route(&self, token: &crate::authority::Token) -> Result<u64, i64> {
        let q = self.queue().state.lock();
        if !q.accepting || !q.authorizes(Some(token)) {
            return Err(-13);
        }
        if q.routing_generation > i64::MAX as u64 {
            return Err(-75);
        }
        Ok(q.routing_generation)
    }

    /// Caller holds the session transition lock and supplies its private
    /// virtual keyboard's source ID. Reserve at a physical report boundary.
    pub(crate) fn paste_begin(
        &self,
        token: &crate::authority::Token,
        source: u64,
        route: u64,
        total: u64,
        allow_breaks: bool,
    ) -> Result<u64, i64> {
        let mut core = self.core().state.lock().map_err(crate::filesystem::errno)?;
        {
            let q = self.queue().state.lock();
            if q.routing_generation != route {
                return Err(-116);
            }
            if !q.accepting || !q.authorizes(Some(token)) {
                return Err(-13);
            }
            if core.terminal || q.terminal {
                return Err(-19);
            }
            if !q.synchronized {
                return Err(-75);
            }
            if q.paste.is_some() || q.len == CAPACITY {
                return Err(-16);
            }
        }
        if core.sequence >= i64::MAX as u64 {
            return Err(-75);
        }
        let Some((sequence, time)) = core.boundary() else {
            drop(core);
            self.core().notify();
            return Err(-75);
        };
        let marker = Event {
            time,
            source,
            sequence,
            kind: paste::KIND,
            code: paste::CANCEL,
            value: 0,
            flags: 0,
            modifiers: core.modifiers(),
        };
        let mut q = self.queue().state.lock();
        q.push(&marker.bytes(), false);
        q.paste = Some(Paste::new(sequence, total, allow_breaks));
        drop(q);
        drop(core);
        self.queue().notify();
        Ok(sequence)
    }

    pub(crate) fn paste_append(
        &self,
        token: &crate::authority::Token,
        sequence: u64,
        offset: u64,
        text: &str,
    ) -> Result<u64, i64> {
        loop {
            let flags = arch::disable();
            let mut q = self.queue().state.lock();
            let current = task::current();
            let mut result = Err(-125);
            let granted = task::grant(current, || {
                result = q.paste_mut(token, sequence).and_then(|paste| {
                    if paste.accepted != offset {
                        return Err(-22);
                    }
                    paste.append(text)
                });
            });
            if result == Ok(false) {
                task::prepare_park(current);
                q.wait.push(current);
                drop(q);
                task::park_job_boundary(flags);
                self.queue().state.lock().wait.remove(current);
                continue;
            }
            if !granted
                && q.paste
                    .as_ref()
                    .is_some_and(|paste| paste.sequence == sequence)
            {
                q.paste = None;
            }
            drop(q);
            arch::restore(flags);
            self.queue().notify();
            return result.map(|_| text.len() as u64);
        }
    }

    pub(crate) fn paste_end(
        &self,
        token: &crate::authority::Token,
        sequence: u64,
        cancel: bool,
    ) -> Result<u64, i64> {
        let mut q = self.queue().state.lock();
        let paste = q.paste_mut(token, sequence)?;
        if cancel {
            q.paste = None;
        } else {
            paste.finish()?;
        }
        drop(q);
        self.queue().notify();
        Ok(0)
    }

    fn core(&self) -> &Core {
        self.owner.as_ref().unwrap().core()
    }
    fn queue(&self) -> &Queue {
        self.queue.as_ref().unwrap()
    }
    pub fn read(&self, t: &Task, address: u64, len: usize) -> Result<u64, i64> {
        self.read_for(t, address, len, None)
    }
    pub(crate) fn read_for(
        &self,
        t: &Task,
        address: u64,
        len: usize,
        token: Option<&crate::authority::Token>,
    ) -> Result<u64, i64> {
        self.authorized(token)?;
        if !len.is_multiple_of(RECORD) {
            return Err(-22);
        }
        if len == 0 {
            return Ok(0);
        }
        let reservation = self.queue().reserve(t, false, token)?;
        let mut done = 0;
        let result = (|| {
            for _ in 0..reservation.count.min(len / RECORD) {
                let bytes = {
                    let q = self.queue().state.lock();
                    if !q.authorizes(token)
                        || q.routing_generation != reservation.routing_generation
                    {
                        return Err(-13);
                    }
                    if q.terminal {
                        return Err(-19);
                    }
                    if q.generation != reservation.generation || !q.synchronized {
                        return Err(-75);
                    }
                    let Some(bytes) = q.front() else { break };
                    bytes
                };
                let vm = t.space.resident().map_err(|_| -125)?;
                vm.writable(address + done, RECORD as u64)
                    .map_err(|_| -14)?;
                vm.write(address + done, &bytes)
                    .expect("validated seat record");
                #[cfg(feature = "qualification")]
                crate::keyboard_tests::checkpoint(4);
                #[cfg(feature = "console-tests")]
                crate::console_tests::checkpoint(4);
                #[cfg(feature = "qualification")]
                tests::window(t, 4);
                let mut q = self.queue().state.lock();
                if !q.authorizes(token) || q.routing_generation != reservation.routing_generation {
                    return Err(-13);
                }
                if q.terminal {
                    return Err(-19);
                }
                if !q.synchronized || q.generation != reservation.generation {
                    return Err(-75);
                }
                if q.first_paste() && q.front() != Some(bytes) {
                    return Err(-11);
                }
                if !task::grant(task::current(), || {
                    q.commit_record(&bytes);
                }) {
                    return Err(-125);
                }
                done += RECORD as u64;
                drop(q);
                drop(vm);
                #[cfg(feature = "qualification")]
                crate::keyboard_tests::checkpoint(5);
                #[cfg(feature = "console-tests")]
                crate::console_tests::checkpoint(5);
                #[cfg(feature = "qualification")]
                tests::window(t, 5);
            }
            Ok(done)
        })();
        drop(reservation);
        if done != 0 { Ok(done) } else { result }
    }
    fn set_leds(&self, address: u64) -> Result<u64, i64> {
        if address & !3 != 0 {
            return Err(-22);
        }
        let owner = self.owner.as_ref().unwrap();
        // Serialize membership, then submit to one source at a time. Never
        // acquire source serialization while holding the core lock.
        let bindings = owner.bindings.lock().map_err(crate::filesystem::errno)?;
        if self
            .core()
            .state
            .lock()
            .map_err(crate::filesystem::errno)?
            .terminal
        {
            return Err(-19);
        }
        let mut count = 0u64;
        let mut at = bindings.as_deref();
        while let Some(binding) = at {
            match binding.source.as_ref().unwrap().set_leds(address) {
                Ok(n) => count = count.checked_add(n).ok_or(-75)?,
                Err(-19) => {} // disconnected binding pending management cleanup
                Err(e) => return if count != 0 { Ok(count) } else { Err(e) },
            }
            at = binding.next.as_deref();
        }
        Ok(count)
    }
    pub fn ioctl(&self, t: &Task, op: u64, address: u64) -> Result<u64, i64> {
        self.ioctl_for(t, op, address, None)
    }
    pub(crate) fn ioctl_for(
        &self,
        t: &Task,
        op: u64,
        address: u64,
        token: Option<&crate::authority::Token>,
    ) -> Result<u64, i64> {
        self.authorized(token)?;
        if op == input::SET_LEDS {
            let static_token = self.queue().state.lock().authority.clone();
            #[cfg(feature = "console-tests")]
            crate::console_tests::checkpoint(40);
            let effect = token
                .or(static_token.as_deref())
                .map(|a| a.gate.0.lock())
                .transpose()
                .map_err(crate::filesystem::errno)?;
            self.authorized(token)?;
            let result = self.set_leds(address);
            drop(effect);
            #[cfg(feature = "console-tests")]
            crate::console_tests::checkpoint(41);
            return result;
        }
        let size = match op {
            0x200 => 64,
            0x201 => 80,
            _ => return Err(-25),
        };
        let d = descriptor(t, address, size)?;
        let report_loss = op == 0x201 && d[1] == 2;
        if d[1] != 1 && !report_loss {
            return Err(-95);
        }
        if op == 0x200 {
            let routing_generation = self.queue().state.lock().routing_generation;
            let s = self.core().state.lock().map_err(crate::filesystem::errno)?;
            let words = [
                64,
                1,
                self.core().id,
                RECORD as u64,
                CAPACITY as u64,
                s.generation,
                s.sequence,
                2,
            ];
            drop(s);
            self.authorized(token)?;
            if self.queue().state.lock().routing_generation != routing_generation {
                return Err(-13);
            }
            write_words(t, address, &words)?;
            self.authorized(token)?;
            if self.queue().state.lock().routing_generation != routing_generation {
                return Err(-13);
            }
            return Ok(0);
        }
        if !report_loss && d[9] != 0 {
            return Err(-22);
        }
        d[2].checked_add(d[3].checked_mul(128).ok_or(-22)?)
            .ok_or(-22)?;
        let reservation = self.queue().reserve(t, true, token)?;
        // Grow outside core serialization. Each source is one fixed-size snapshot
        // record; no bound on source population is imposed by the ABI.
        let mut storage = Segmented::new(0).map_err(alloc)?;
        let (boundary, inventory_generation, queue_generation, loss_generation, count, mods) = loop {
            let s = self.core().state.lock().map_err(crate::filesystem::errno)?;
            if s.terminal {
                return Err(-19);
            }
            {
                let q = self.queue().state.lock();
                if !q.authorizes(token) || q.routing_generation != reservation.routing_generation {
                    return Err(-13);
                }
                if q.generation != reservation.generation {
                    return Err(-11);
                }
            }
            let mut count = 0usize;
            let mut at = s.sources.as_deref();
            while let Some(e) = at {
                count = count.checked_add(1).ok_or(-75)?;
                at = e.next.as_deref();
            }
            if count as u64 > d[3] {
                drop(s);
                write_words(t, address + 32, &[count as u64])?;
                return Err(-34);
            }
            let need = count.checked_mul(128).ok_or(-75)?;
            if need > storage.len() {
                drop(s);
                storage = Segmented::new(need).map_err(alloc)?;
                continue;
            }
            // The core lock excludes publication and route changes. The SYNC
            // reservation excludes consumption while we capture the boundary.
            let (replay_start, boundary) = {
                let q = self.queue().state.lock();
                let start = if q.console && q.synchronized {
                    q.first_complete_report()
                } else {
                    q.len
                };
                if start < q.len {
                    (Some(start), q.sequence_at(start) - 1)
                } else {
                    (None, s.sequence)
                }
            };
            let mut mods = 0;
            // Inventory sorted by ID at binding time.
            let mut at = s.sources.as_deref();
            let mut chunks = storage.segments_mut();
            let mut chunk = chunks.next().unwrap_or(&mut []);
            let mut used = 0;
            while let Some(e) = at {
                let mut bytes = [0u8; 128];
                for (i, w) in [e.id, e.sequence, e.flags].iter().enumerate() {
                    bytes[i * 8..i * 8 + 8].copy_from_slice(&w.to_le_bytes());
                }
                let mut keys = e.keys;
                if let Some(start) = replay_start {
                    self.queue()
                        .state
                        .lock()
                        .rewind_keys(start, e.id, &mut keys);
                }
                let modifiers = input::modifiers(&keys);
                mods |= modifiers;
                bytes[24..28].copy_from_slice(&modifiers.to_le_bytes());
                bytes[32..].copy_from_slice(&keys);
                let mut copied = 0;
                while copied < 128 {
                    if used == chunk.len() {
                        chunk = chunks.next().expect("funded inventory");
                        used = 0;
                    }
                    let n = (128 - copied).min(chunk.len() - used);
                    chunk[used..used + n].copy_from_slice(&bytes[copied..copied + n]);
                    copied += n;
                    used += n;
                }
                at = e.next.as_deref();
            }
            let q = self.queue().state.lock();
            if q.terminal {
                return Err(-19);
            }
            break (
                boundary,
                s.generation,
                q.generation,
                q.loss_generation,
                count,
                mods,
            );
        };
        #[cfg(feature = "qualification")]
        crate::keyboard_tests::checkpoint(3);
        #[cfg(feature = "console-tests")]
        crate::console_tests::checkpoint(3);
        #[cfg(feature = "qualification")]
        tests::window(t, 6);
        if count != 0 {
            let end = d[2].checked_add(count as u64 * 128).ok_or(-22)?;
            let descriptor_end = address.checked_add(80).ok_or(-22)?;
            if d[2] < descriptor_end && address < end {
                return Err(-22);
            }
        }
        let words = [
            80,
            d[1],
            d[2],
            d[3],
            count as u64,
            inventory_generation,
            boundary,
            u64::from(mods),
            2,
            if report_loss { loss_generation } else { 0 },
        ];
        // No serializer is held over VM acquisition or user output. On error all
        // output is tentative, and the reservation guard preserves the FIFO.
        let vm = t.space.resident().map_err(|_| -125)?;
        vm.writable(address, 80).map_err(|_| -14)?;
        if count != 0 {
            vm.writable(d[2], count as u64 * 128).map_err(|_| -14)?;
            let mut copied = 0;
            for chunk in storage.segments() {
                let n = chunk.len().min(count * 128 - copied);
                vm.write(d[2] + copied as u64, &chunk[..n])
                    .expect("validated seat inventory");
                copied += n;
                if copied == count * 128 {
                    break;
                }
            }
        }
        let mut bytes = [0u8; 80];
        for (i, w) in words.iter().enumerate() {
            bytes[i * 8..i * 8 + 8].copy_from_slice(&w.to_le_bytes());
        }
        vm.write(address, &bytes).expect("validated seat snapshot");
        #[cfg(feature = "console-tests")]
        crate::console_tests::checkpoint(13);
        let s = self.core().state.lock().map_err(crate::filesystem::errno)?;
        let mut q = self.queue().state.lock();
        if !q.authorizes(token) || q.routing_generation != reservation.routing_generation {
            return Err(-13);
        }
        if q.generation != reservation.generation {
            return Err(-11);
        }
        if s.terminal || q.terminal {
            return Err(-19);
        }
        if s.generation != inventory_generation || q.generation != queue_generation {
            return Err(-11);
        }
        if !task::grant(task::current(), || {
            if q.paste
                .as_ref()
                .is_some_and(|paste| paste.sequence <= boundary || paste.started)
            {
                q.paste = None;
            }
            while q.len != 0 && q.sequence_at(0) <= boundary {
                q.pop();
            }
            q.synchronized = true;
            q.needs_snapshot = false;
        }) {
            return Err(-125);
        }
        drop(q);
        drop(s);
        drop(vm);
        #[cfg(feature = "qualification")]
        crate::keyboard_tests::checkpoint(12);
        #[cfg(feature = "console-tests")]
        crate::console_tests::checkpoint(12);
        #[cfg(feature = "qualification")]
        tests::window(t, 7);
        Ok(0)
    }
}
fn descriptor(t: &Task, address: u64, size: usize) -> Result<[u64; 10], i64> {
    let mut bytes = [0u8; 80];
    // SAFETY: current caller pinned; destination is a private bounded buffer.
    unsafe {
        t.space
            .copy_user(address, &mut bytes[..size])
            .map_err(|e| {
                if e == gultall_core::Error::Exhausted {
                    -12
                } else {
                    -14
                }
            })?;
    }
    let mut d = [0u64; 10];
    for (i, w) in d[..size / 8].iter_mut().enumerate() {
        *w = u64::from_le_bytes(bytes[i * 8..i * 8 + 8].try_into().unwrap());
    }
    if d[0] != size as u64 {
        return Err(-22);
    }
    Ok(d)
}
fn write_words(t: &Task, address: u64, words: &[u64]) -> Result<u64, i64> {
    let mut bytes = [0u8; 80];
    for (i, w) in words.iter().enumerate() {
        bytes[i * 8..i * 8 + 8].copy_from_slice(&w.to_le_bytes());
    }
    let vm = t.space.resident().map_err(|_| -125)?;
    vm.writable(address, words.len() as u64 * 8)
        .map_err(|_| -14)?;
    vm.write(address, &bytes[..words.len() * 8])
        .expect("validated seat metadata");
    Ok(0)
}
#[cfg(feature = "console-tests")]
pub(crate) fn test_control(t: &Task, handle: u64) -> Result<u64, i64> {
    let source = threads::lookup(&t.space, handle, 10, 4)?;
    let Some(Object::Subscription(reader)) = &source.seat else {
        unreachable!()
    };
    let mut o = threads::Object::new(9, 0).map_err(alloc)?;
    o.seat = Some(Object::Control(reader.owner.as_ref().unwrap().clone()));
    o.authority = source.authority.clone();
    threads::install_exact(&t.space, o, 27)
}
pub fn bootstrap(process: &threads::Process) -> Result<u64, gultall_core::Error> {
    let mut object = threads::Object::new(8, 0)?;
    object.seat = Some(Object::Manager);
    object.authority = process.input_domain.clone();
    threads::install(process, object, 25)
}
pub fn control(t: &Task, address: u64) -> Result<u64, i64> {
    let d = descriptor(t, address, 64)?;
    if d[1] != 1 {
        return Err(-95);
    }
    if d[6] != 0 || d[7] != 0 {
        return Err(-22);
    }
    match d[2] {
        1 | 7 => {
            if d[4] != 0 {
                return Err(-22);
            }
            let (mask, kind, required) = if d[2] == 1 { (27, 8, 1) } else { (28, 9, 2) };
            if d[5] & !mask != 0 {
                return Err(-22);
            }
            let object = threads::lookup(
                &t.space,
                d[3],
                kind,
                required | (d[5] & if kind == 8 { 8 } else { 24 }),
            )?;
            if object.authority.as_ref().is_some_and(|a| !a.active()) {
                return Err(-13);
            }
            let storage = HandleStorage::new(&t.space)?;
            let mut new = threads::Object::new(if kind == 8 { 9 } else { 10 }, 0).map_err(alloc)?;
            new.seat = Some(if kind == 8 {
                Object::Control(Owner::new()?)
            } else {
                if object.authority.as_ref().is_some_and(|a| !a.active()) {
                    return Err(-13);
                }
                let Some(Object::Control(owner)) = &object.seat else {
                    unreachable!()
                };
                Object::Subscription(Owner::subscribe_authorized(
                    owner,
                    object.authority.clone(),
                )?)
            });
            if let (Some(Object::Control(owner)), Some(token)) = (&new.seat, &object.authority) {
                new.authority_watch = Some(crate::authority::Token::register(
                    token,
                    crate::authority::Queue::SeatOwner(owner.clone(), token.clone()),
                )?);
            }
            let _effect = object
                .authority
                .as_ref()
                .map(|a| a.gate.0.lock())
                .transpose()
                .map_err(crate::filesystem::errno)?;
            if object.authority.as_ref().is_some_and(|a| !a.active()) {
                return Err(-13);
            }
            new.authority = object.authority.clone();
            storage.install(&t.space, new, d[5])
        }
        4 | 5 => {
            if d[5] != 0 {
                return Err(-22);
            }
            let object = threads::lookup(&t.space, d[3], 9, 1)?;
            if object.authority.as_ref().is_some_and(|a| !a.active()) {
                return Err(-13);
            }
            let Some(Object::Control(owner)) = &object.seat else {
                unreachable!()
            };
            if d[2] == 5 {
                let _effect = object
                    .authority
                    .as_ref()
                    .map(|a| a.gate.0.lock())
                    .transpose()
                    .map_err(crate::filesystem::errno)?;
                if object.authority.as_ref().is_some_and(|a| !a.active()) {
                    return Err(-13);
                }
                return owner.unbind(d[4]);
            }
            let raw = threads::lookup(
                &t.space,
                d[4],
                6,
                crate::filesystem::READ | crate::filesystem::CONTROL,
            )?;
            let stream = raw.fs.as_ref().unwrap().stream.as_ref().ok_or(-95)?;
            let crate::device::Stream::Input { source, .. } = &**stream else {
                return Err(-95);
            };
            if raw.authority.as_ref().is_some_and(|a| !a.active()) {
                return Err(-13);
            }
            owner.bind_authorized(source.as_ref().unwrap(), object.authority.as_ref())
        }
        8 => {
            if d[5] > 1 {
                return Err(-22);
            }
            if !t.space.critical.load(Ordering::Acquire) {
                return Err(-13);
            }
            let object = threads::lookup(&t.space, d[3], 9, 1)?;
            let controller = threads::lookup(&t.space, d[4], 14, 1)?;
            let domain = controller.authority.as_ref().ok_or(-13)?;
            let Some(Object::Control(owner)) = &object.seat else {
                unreachable!()
            };
            if !domain.parent.as_ref().is_some_and(|parent| {
                object
                    .authority
                    .as_ref()
                    .is_some_and(|a| core::ptr::eq(&**a, &**parent))
            }) {
                return Err(-13);
            }
            let core = owner.core();
            let result = {
                let mut state = core.state.lock().map_err(crate::filesystem::errno)?;
                if !domain.active() {
                    return Err(-13);
                }
                let result = state.route_domain(domain, d[5] == 1);
                #[cfg(feature = "m37a-broker-tests")]
                let tally = if result == Ok(1) {
                    if d[5] == 1 {
                        state.handoff_tally = Some(HandoffTally {
                            domain: domain.id,
                            keys: 0,
                            desktop: 0,
                            text: 0,
                        });
                        None
                    } else {
                        state.handoff_tally.take()
                    }
                } else {
                    None
                };
                drop(state);
                #[cfg(feature = "m37a-broker-tests")]
                if let Some(tally) = tally {
                    crate::klog::public!(
                        "M37a input handoff observed keys={} desktop={} text={}",
                        tally.keys,
                        tally.desktop,
                        tally.text
                    );
                }
                result
            };
            core.notify();
            result
        }
        _ => Err(-22),
    }
}

#[cfg(feature = "qualification")]
pub mod tests {
    use super::*;
    static PASSED: AtomicU64 = AtomicU64::new(0);
    static WAITS: AtomicU64 = AtomicU64::new(0);
    static WINDOW_TARGET: AtomicU64 = AtomicU64::new(0);
    static WINDOW_STAGE: AtomicU64 = AtomicU64::new(0);
    static WINDOW_ACTION: AtomicU64 = AtomicU64::new(0);
    static WINDOW_HANDLE: AtomicU64 = AtomicU64::new(0);
    static PUBLICATIONS: AtomicU64 = AtomicU64::new(0);
    // A fixture-owned real reservation can be released in the otherwise atomic
    // linked-before-park window. Keeping the Reader pin makes its borrowed queue
    // stable; no production operation concurrently owns this reservation.
    struct HeldReservation {
        reader: Strong<Reader>,
        generation: u64,
        routing_generation: u64,
        count: usize,
    }
    impl Drop for HeldReservation {
        fn drop(&mut self) {
            drop(Reservation {
                queue: self.reader.queue(),
                generation: self.generation,
                routing_generation: self.routing_generation,
                count: self.count,
            });
        }
    }
    static HELD: crate::sync::Lock<Option<HeldReservation>> = crate::sync::Lock::new(None);
    static PHYSICAL_FIXTURE: crate::sync::Lock<Option<input::Registration>> =
        crate::sync::Lock::new(None);
    fn release_held() {
        let held = HELD.lock().take().expect("fixture reservation");
        drop(held);
    }
    static CHILD_READY: AtomicU64 = AtomicU64::new(0);
    static CHILD_RELEASE: AtomicU64 = AtomicU64::new(0);
    pub fn publication(t: &Task) {
        if t.id == WINDOW_TARGET.load(Ordering::Acquire) {
            PUBLICATIONS.fetch_add(1, Ordering::Release);
        }
    }
    /// Immediate fixture action, never a waiting barrier. Stage 2 holds the
    /// queue condition and permits only cancellation. Stage 3 has dropped it,
    /// but retains IF clear: the fixture exclusively owns its source/core, so
    /// report serialization cannot contend or park. Any accidental contention
    /// would fail the existing nested-PARKING assertion rather than be hidden.
    pub fn window(t: &Task, stage: u64) {
        if t.id != WINDOW_TARGET.load(Ordering::Acquire)
            || WINDOW_STAGE
                .compare_exchange(stage, 0, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
        {
            return;
        }
        let action = WINDOW_ACTION.load(Ordering::Acquire);
        if action == 2 {
            let flags = arch::disable();
            task::cancel(task::current());
            if stage != 2 {
                let mut wakes = WakeBatch::new();
                wakes.wake(task::current());
                wakes.publish();
            }
            arch::restore(flags);
            return;
        }
        assert_ne!(stage, 2);
        if action == 4 {
            release_held();
            return;
        }
        let o = threads::lookup(&t.space, WINDOW_HANDLE.load(Ordering::Acquire), 6, 1).unwrap();
        let crate::device::Stream::Input { source, .. } =
            &**o.fs.as_ref().unwrap().stream.as_ref().unwrap()
        else {
            panic!("window input fixture");
        };
        let source = source.as_ref().unwrap();
        if action == 3 {
            let state = source.state.cleanup();
            state.seat.as_ref().unwrap().state.cleanup().sequence = u64::MAX;
        } else {
            assert_eq!(action, 1);
        }
        source.report(&[(1, 30, 1), (0, 0, 0)]).unwrap();
    }
    pub fn waiting() {
        WAITS.fetch_add(1, Ordering::Release);
    }
    pub fn hook(t: &Task, trap: &mut task::Trap) {
        trap.rax = match trap.rdi {
            29 => {
                let mut caps = [0; KEY_BYTES];
                caps[0x110 / 8] = 1;
                let source = input::Source::touchpad(caps, gultall_core::input::REL_AXES).unwrap();
                let registration =
                    input::Registration::prepare(b"relmouse-recovery-test", source).unwrap();
                registration.publish().unwrap();
                *PHYSICAL_FIXTURE.lock() = Some(registration);
                0
            }
            30 => {
                let source = PHYSICAL_FIXTURE.lock().as_ref().unwrap().source.clone();
                source.capture_loss().unwrap();
                0
            }
            31 => {
                let registration = PHYSICAL_FIXTURE.lock().take().unwrap();
                crate::filesystem_tests::fail_after(t.id, 0);
                // This is the allocating first step of the old worker cleanup.
                assert!(matches!(
                    crate::filesystem::context(),
                    Err(gultall_core::Error::Exhausted)
                ));
                registration.retire();
                crate::filesystem_tests::clear_failures();
                0
            }
            0 => {
                PASSED.fetch_add(1, Ordering::Release);
                0
            }
            1 => {
                let o = threads::lookup(&t.space, trap.rsi, 6, 1).unwrap();
                let crate::device::Stream::Input { source, .. } =
                    &**o.fs.as_ref().unwrap().stream.as_ref().unwrap()
                else {
                    panic!("input fixture")
                };
                let source = source.as_ref().unwrap();
                let count = (trap.rdx >> 32) as usize;
                assert!((2..=CAPACITY).contains(&count));
                let mut events = [(1, 30, 1); CAPACITY];
                events[count - 1] = (0, 0, 0);
                let code = trap.rdx as u16;
                let value = ((trap.rdx >> 16) & 3) as i32;
                for e in &mut events[..count - 1] {
                    *e = (1, code, value);
                }
                source.report(&events[..count]).unwrap();
                0
            }
            2 => {
                let o = threads::lookup(&t.space, trap.rsi, 10, 4).unwrap();
                let Some(Object::Subscription(r)) = &o.seat else {
                    unreachable!()
                };
                let n = r.queue().state.lock().len;
                n as u64
            }
            3 => {
                let o = threads::lookup(&t.space, trap.rsi, 6, 1).unwrap();
                o.fs.as_ref()
                    .unwrap()
                    .location
                    .device()
                    .unwrap()
                    .unwrap()
                    .disconnect();
                0
            }
            6 => {
                let o = threads::lookup(&t.space, trap.rsi, 9, 1).unwrap();
                let Some(Object::Control(owner)) = &o.seat else {
                    unreachable!()
                };
                owner.unbind(trap.rdx).unwrap()
            }
            7 => {
                let o = threads::lookup(&t.space, trap.rsi, 10, 4).unwrap();
                let Some(Object::Subscription(r)) = &o.seat else {
                    unreachable!()
                };
                r.core().state.cleanup().sequence = u64::MAX;
                0
            }
            8 | 9 => {
                let o = threads::lookup(&t.space, trap.rsi, 10, 4).unwrap();
                let Some(Object::Subscription(r)) = &o.seat else {
                    unreachable!()
                };
                if trap.rdi == 8 {
                    r.queue().state.lock().generation = u64::MAX;
                } else {
                    r.core().state.cleanup().generation = u64::MAX;
                }
                0
            }
            10 => {
                let o = threads::lookup(&t.space, trap.rsi, 9, 1).unwrap();
                let Some(Object::Control(owner)) = &o.seat else {
                    unreachable!()
                };
                for _ in 0..trap.rdx {
                    let source = input::Source::new([255; KEY_BYTES]).unwrap();
                    owner.bind(&source).unwrap();
                }
                0
            }
            11 => {
                PUBLICATIONS.store(0, Ordering::Relaxed);
                WINDOW_HANDLE.store(trap.rdx, Ordering::Relaxed);
                WINDOW_ACTION.store(trap.rsi >> 32, Ordering::Relaxed);
                WINDOW_TARGET.store(t.id, Ordering::Relaxed);
                WINDOW_STAGE.store(trap.rsi & 0xffff_ffff, Ordering::Release);
                0
            }
            12 => PUBLICATIONS.load(Ordering::Acquire),
            13 => {
                let o = threads::lookup(&t.space, trap.rsi, 10, 4).unwrap();
                let Some(Object::Subscription(r)) = &o.seat else {
                    unreachable!()
                };
                let end = crate::arch::by_index(0).ticks.load(Ordering::Relaxed) + 3000;
                loop {
                    let q = r.queue().state.lock();
                    let p = q.wait.front();
                    // SAFETY: queue condition and blocked execution pin its waiter.
                    let blocked = !p.is_null() && unsafe { task::test_park_state(&*p) == 2 };
                    drop(q);
                    if blocked {
                        break;
                    }
                    assert!(crate::arch::by_index(0).ticks.load(Ordering::Relaxed) < end);
                    core::hint::spin_loop();
                }
                0
            }
            28 => {
                let o = threads::lookup(&t.space, trap.rsi, 10, 4).unwrap();
                let Some(Object::Subscription(r)) = &o.seat else {
                    unreachable!()
                };
                let q = r.queue().state.lock();
                let mut hash = 0u64;
                for i in 0..q.len {
                    let at = (q.head + i) % CAPACITY * RECORD;
                    for byte in &q.storage.as_slice()[at..at + RECORD] {
                        hash = hash.wrapping_mul(31).wrapping_add(u64::from(*byte));
                    }
                }
                hash
            }
            27 => {
                let o = threads::lookup(&t.space, trap.rsi, 10, 4).unwrap();
                let Some(Object::Subscription(r)) = &o.seat else {
                    unreachable!()
                };
                r.queue().state.lock().generation
            }
            24 => {
                let o = threads::lookup(&t.space, trap.rsi, 9, 1).unwrap();
                let Some(Object::Control(owner)) = &o.seat else {
                    unreachable!()
                };
                let source = input::Source::new([255; KEY_BYTES]).unwrap();
                owner.bind(&source).unwrap();
                source.id
            }
            25 | 26 => {
                let o = threads::lookup(&t.space, trap.rsi, 9, 1).unwrap();
                let Some(Object::Control(owner)) = &o.seat else {
                    unreachable!()
                };
                let bindings = owner.bindings.cleanup();
                let mut at = bindings.as_deref();
                let source = loop {
                    let b = at.expect("fixture source binding");
                    let source = b.source.as_ref().unwrap();
                    if source.id == trap.rdx {
                        break source.clone();
                    }
                    at = b.next.as_deref();
                };
                drop(bindings);
                if trap.rdi == 25 {
                    source.disconnect();
                } else {
                    source.report(&[(1, 42, 1), (0, 0, 0)]).unwrap();
                }
                0
            }
            22 => {
                let o = threads::lookup(&t.space, trap.rsi, 10, 4).unwrap();
                let Some(Object::Subscription(r)) = &o.seat else {
                    unreachable!()
                };
                let reservation = r.queue().reserve(t, true, None).unwrap();
                let held = HeldReservation {
                    reader: r.clone(),
                    generation: reservation.generation,
                    routing_generation: reservation.routing_generation,
                    count: reservation.count,
                };
                core::mem::forget(reservation);
                let mut slot = HELD.lock();
                assert!(slot.is_none());
                *slot = Some(held);
                0
            }
            23 => {
                release_held();
                0
            }
            17 => {
                CHILD_READY.store(0, Ordering::Relaxed);
                CHILD_RELEASE.store(0, Ordering::Release);
                0
            }
            18 | 20 => {
                if trap.rdi == 18 {
                    CHILD_READY.store(1, Ordering::Release);
                }
                let gate = if trap.rdi == 18 {
                    &CHILD_RELEASE
                } else {
                    &CHILD_READY
                };
                let end = crate::arch::by_index(0).ticks.load(Ordering::Relaxed) + 3000;
                while gate.load(Ordering::Acquire) == 0 {
                    assert!(crate::arch::by_index(0).ticks.load(Ordering::Relaxed) < end);
                    core::hint::spin_loop();
                }
                0
            }
            19 => {
                CHILD_RELEASE.store(1, Ordering::Release);
                0
            }
            21 => {
                let o = threads::lookup(&t.space, trap.rsi, 6, 1).unwrap();
                let crate::device::Stream::Input { source, .. } =
                    &**o.fs.as_ref().unwrap().stream.as_ref().unwrap()
                else {
                    unreachable!()
                };
                source.as_ref().unwrap().observed_sequence()
            }
            16 => {
                crate::log!(
                    "M12D schedule action={} phase={} result={}\n",
                    trap.rsi >> 32,
                    trap.rsi & 0xffff_ffff,
                    trap.rdx as i64
                );
                0
            }
            15 => {
                let o = threads::lookup(&t.space, trap.rsi, 10, 4).unwrap();
                let Some(Object::Subscription(r)) = &o.seat else {
                    unreachable!()
                };
                let flags = arch::disable();
                let mut wakes = WakeBatch::new();
                let q = r.queue().state.lock();
                let p = q.wait.front();
                assert!(!p.is_null());
                task::cancel(p);
                wakes.wake(p);
                drop(q);
                wakes.publish();
                arch::restore(flags);
                0
            }
            14 => {
                let o = threads::lookup(&t.space, trap.rsi, 10, 4).unwrap();
                let Some(Object::Subscription(r)) = &o.seat else {
                    unreachable!()
                };
                let q = r.queue().state.lock();
                assert_eq!(q.wait.len(), 0);
                assert!(!q.active);
                0
            }
            4 => WAITS.load(Ordering::Acquire),
            5 => {
                let end = crate::arch::by_index(0).ticks.load(Ordering::Relaxed) + 3000;
                while WAITS.load(Ordering::Acquire) < trap.rsi {
                    assert!(crate::arch::by_index(0).ticks.load(Ordering::Relaxed) < end);
                    core::hint::spin_loop();
                }
                0
            }
            _ => panic!("seat fixture op"),
        };
    }
    static LED_MASK: AtomicU64 = AtomicU64::new(99);
    fn led_submission() {
        let frames = crate::memory::free_count();
        let counts = crate::heap::counts();
        {
            let owner = Owner::new().unwrap();
            let unsupported = input::Source::new([0; KEY_BYTES]).unwrap();
            let failed = input::Source::with_leds([0; KEY_BYTES], Some(|_| Err(-5))).unwrap();
            let supported = input::Source::with_leds(
                [0; KEY_BYTES],
                Some(|mask| {
                    LED_MASK.store(u64::from(mask), Ordering::Relaxed);
                    Ok(())
                }),
            )
            .unwrap();
            owner.bind(&unsupported).unwrap();
            owner.bind(&failed).unwrap();
            owner.bind(&supported).unwrap();
            let reader = Owner::subscribe(&owner).unwrap();
            assert_eq!(reader.set_leds(4), Err(-22));
            assert_eq!(LED_MASK.load(Ordering::Relaxed), 99);
            assert_eq!(reader.set_leds(3), Ok(1)); // accepted prefix, later EIO
            assert_eq!(LED_MASK.load(Ordering::Relaxed), 3);
            supported.disconnect();
            assert_eq!(supported.set_leds(0), Err(-19));
            assert_eq!(reader.set_leds(0), Err(-5)); // no accepted prefix
            owner.unbind(failed.id).unwrap();
            assert_eq!(reader.set_leds(0), Ok(0)); // disconnected and unsupported skipped
            owner.core().state.cleanup().terminal = true;
            assert_eq!(reader.set_leds(0), Err(-19));
        }
        assert_eq!(crate::memory::free_count(), frames);
        assert_eq!(crate::heap::counts(), counts);
        crate::log!("M14 LED source/partial/disconnect/terminal/reclamation PASS\n");
    }
    pub fn lock_routing(task: &Task) {
        use crate::authority::{ACTIVE, Life, Token};
        use core::sync::atomic::AtomicBool;

        let owner = Owner::new().unwrap();
        let mut keys = [0; KEY_BYTES];
        keys[30 / 8] = 1 << (30 % 8);
        let source = input::Source::new(keys).unwrap();
        owner.bind(&source).unwrap();
        let life = Strong::new(Life(AtomicBool::new(true), Sleeping::new(None))).unwrap();
        let desktop = Token::new(life.clone(), None, ACTIVE).unwrap();
        let greeter = Token::new(life, None, ACTIVE).unwrap();
        let reader = Owner::subscribe_authorized(&owner, Some(desktop.clone())).unwrap();
        reader.queue().state.lock().synchronized = true;
        source.report(&[(1, 30, 1), (0, 0, 0)]).unwrap();
        assert_eq!(reader.queue().state.lock().len, 2);

        let core = owner.core();
        assert_eq!(core.state.cleanup().route_domain(&desktop, true), Ok(1));
        assert_eq!(reader.read(task, 0, RECORD), Err(-13));
        assert_eq!(reader.ioctl(task, 0x201, 0), Err(-13));
        let helper = Owner::subscribe_authorized(&owner, Some(greeter)).unwrap();
        source.report(&[(1, 30, 0), (0, 0, 0)]).unwrap();
        source.report(&[(1, 30, 1), (0, 0, 0)]).unwrap();
        assert_eq!(reader.queue().state.lock().len, 0);
        assert_eq!(helper.queue().state.lock().len, 4);
        assert_eq!(helper.authorized(None), Ok(()));
        drop(helper);

        let mut state = core.state.cleanup();
        assert_eq!(state.route_domain(&desktop, false), Ok(1));
        assert_ne!(state.sources.as_ref().unwrap().keys[30 / 8], 0);
        drop(state);
        assert_eq!(reader.authorized(None), Ok(()));
        let fifo = reader.queue().state.lock();
        assert_eq!(fifo.len, 0);
        assert!(!fifo.synchronized);
        assert_eq!(fifo.routing_generation, 2);
        assert_eq!(fifo.loss_generation, 0);
        drop(fifo);
        source.report(&[(1, 30, 0), (0, 0, 0)]).unwrap();
        assert_eq!(reader.queue().state.lock().len, 2);
        crate::log!("M34d seat suspension, exclusive publication and fresh resume PASS\n");
    }

    pub fn integration() {
        led_submission();
        let frames = crate::memory::free_count();
        let counts = crate::heap::counts();
        let p = task::construct(b"/tests/seat_probe", 0).unwrap();
        // SAFETY: private unpublished process, then sole transfer to scheduler.
        unsafe {
            // Legacy object-grant cases use an unscoped manager. The
            // keyboard opens separately exercise today's scoped input ABI.
            let mut legacy = threads::Object::new(8, 0).unwrap();
            legacy.seat = Some(Object::Manager);
            let manager = threads::install(&(*p).space, legacy, 9).unwrap();
            let raw = task::diagnostic_input(p, 0);
            (*p).startup_record(manager, raw, 0);
            task::publish(p, 0);
        }
        let end = crate::arch::by_index(0).ticks.load(Ordering::Relaxed) + 10000;
        while PASSED.load(Ordering::Acquire) != 1
            || task::LIVE.load(Ordering::Acquire) != 1
            || task::REAP_PENDING.load(Ordering::Acquire) != 0
        {
            assert!(
                crate::arch::by_index(0).ticks.load(Ordering::Relaxed) < end,
                "seat deadline"
            );
            core::hint::spin_loop();
        }
        assert_eq!(crate::memory::free_count(), frames);
        assert_eq!(crate::heap::counts(), counts);
        let p = task::construct(b"/tests/seat_rust", 0).unwrap();
        // SAFETY: private process receives manager before runnable publication.
        unsafe {
            task::diagnostic_input(p, 0);
            task::publish(p, 0);
        }
        while PASSED.load(Ordering::Acquire) != 2
            || task::LIVE.load(Ordering::Acquire) != 1
            || task::REAP_PENDING.load(Ordering::Acquire) != 0
        {
            assert!(crate::arch::by_index(0).ticks.load(Ordering::Relaxed) < end);
            core::hint::spin_loop();
        }
        assert_eq!(crate::memory::free_count(), frames);
        assert_eq!(crate::heap::counts(), counts);
        cancellation();
        crate::log!("M12D_TEST complete PASS exact-reclamation=1\n");
    }
    pub fn physical_recovery() {
        let frames = crate::memory::free_count();
        let counts = crate::heap::counts();
        let p = task::construct(b"/tests/seat_probe", 0).unwrap();
        // SAFETY: the unpublished process owns its startup page.
        unsafe {
            task::diagnostic_input(p, 7);
            task::publish(p, 0);
        }
        let end = crate::arch::by_index(0).ticks.load(Ordering::Relaxed) + 10000;
        while PASSED.load(Ordering::Acquire) != 1
            || task::LIVE.load(Ordering::Acquire) != 1
            || task::REAP_PENDING.load(Ordering::Acquire) != 0
        {
            assert!(
                crate::arch::by_index(0).ticks.load(Ordering::Relaxed) < end,
                "physical input recovery deadline"
            );
            core::hint::spin_loop();
        }
        assert_eq!(crate::memory::free_count(), frames);
        assert_eq!(crate::heap::counts(), counts);
        crate::log!("M20 input recovery exact reclamation PASS\n");
    }
    fn cancellation() {
        for readers in [1, 16, 64] {
            let frames = crate::memory::free_count();
            let counts = crate::heap::counts();
            let owner = Owner::new().unwrap();
            let source = input::Source::new([255; KEY_BYTES]).unwrap();
            owner.bind(&source).unwrap();
            let reader = Owner::subscribe(&owner).unwrap();
            let mut object = threads::Object::new(10, 0).unwrap();
            object.seat = Some(Object::Subscription(reader));
            let p = task::construct(b"/tests/seat_probe", 0).unwrap();
            let process;
            // SAFETY: private child startup; execution pins its independent owner after publication.
            unsafe {
                let h = threads::install_exact(&(*p).space, object.clone(), 4).unwrap();
                (*p).startup_record(h, 0, 100 + readers);
                process = (*p).space.clone();
            }
            drop(object);
            drop(owner);
            drop(source);
            let waits = WAITS.load(Ordering::Acquire);
            // SAFETY: sole private owner transfers execution to scheduler.
            unsafe {
                task::publish(p, 0);
            }
            let end = crate::arch::by_index(0).ticks.load(Ordering::Relaxed) + 5000;
            while WAITS.load(Ordering::Acquire) < waits + readers {
                assert!(crate::arch::by_index(0).ticks.load(Ordering::Relaxed) < end);
                core::hint::spin_loop();
            }
            crate::memory::fail_after(0);
            process.terminate();
            while task::LIVE.load(Ordering::Acquire) != 1
                || task::REAP_PENDING.load(Ordering::Acquire) != 0
            {
                assert!(crate::arch::by_index(0).ticks.load(Ordering::Relaxed) < end);
                core::hint::spin_loop();
            }
            drop(process);
            crate::task::drain_retirement();
            crate::memory::fail_after(u64::MAX);
            assert_eq!(crate::memory::free_count(), frames);
            assert_eq!(crate::heap::counts(), counts);
            crate::log!(
                "M12D cancellation PASS readers={} exact=1 allocation-disabled=1\n",
                readers
            );
        }
    }
}
