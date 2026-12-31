//! Native input reports. Source serialization is sleeping/preemptible; each
//! subscription's short condition owns its funded FIFO and read reservation.
//! Observed state can be stale after silent virtio transport loss. No ioctl
//! claims to query physical hardware state that the transport cannot provide.
use crate::{
    arch, clock,
    fs_ref::{Pending, Retire, Strong},
    heap::{Allocation, Owned},
    ipc::Condition,
    task::{self, Task, WakeBatch},
    threads::WaitQueue,
    vfs::{AccessContext, FsError, Location, Namespace, Sleeping},
};
use core::sync::atomic::{AtomicU64, Ordering};
use gultall_core::Error;
pub const INFO: u64 = 0x100;
pub const CAPS: u64 = 0x101;
pub const SYNC: u64 = 0x102;
pub const SET_LEDS: u64 = 0x103;
pub const POINTER_CAPS: u64 = 0x104;
pub use gultall_core::input::{KEY_BYTES, REL};
pub const SEAT_KEYBOARD: u64 = 1;
pub const SEAT_OBSERVED: u64 = 2;
pub const SEAT_POINTER: u64 = 4;
const SEAT_TOUCHPAD: u64 = 8;
pub const RECORD: usize = 40;
pub const CAPACITY: usize = 64;
// Count registered physical keyboards, excluding virtual terminals, power
// buttons and pointing devices. A disconnect can precede final source release.
static KEYBOARDS: AtomicU64 = AtomicU64::new(0);
pub(crate) fn has_keyboard() -> bool {
    KEYBOARDS.load(Ordering::Acquire) != 0
}

static IDS: AtomicU64 = AtomicU64::new(1);

/// A physical input worker's exclusive registration in boot devfs. Resolve
/// and retain the parent before publication. The driver calls `retire` once
/// after stopping delivery, from worker context or during boot rollback.
pub(crate) struct Registration {
    pub source: Strong<Source>,
    namespace: &'static Namespace,
    parent: Location,
    name: RegistrationName,
}

enum RegistrationName {
    Static(&'static [u8]),
    #[cfg(not(feature = "qualification"))]
    Usb([u8; 34], usize),
}

impl RegistrationName {
    fn bytes(&self) -> &[u8] {
        match self {
            Self::Static(name) => name,
            #[cfg(not(feature = "qualification"))]
            Self::Usb(name, len) => &name[..*len],
        }
    }
}

impl Registration {
    pub fn prepare(name: &'static [u8], source: Strong<Source>) -> Result<Self, Error> {
        Self::prepare_named(RegistrationName::Static(name), source)
    }

    #[cfg(not(feature = "qualification"))]
    pub fn prepare_usb(
        path: crate::usb::xhci::Path,
        endpoint: u8,
        source: Strong<Source>,
    ) -> Result<Self, Error> {
        let mut name = [0; 34];
        name[..8].copy_from_slice(b"hid-usb-");
        let mut len = 8;
        for port in core::iter::once(path.root).chain(path.ports()) {
            if len != 8 {
                name[len] = b'.';
                len += 1;
            }
            for (digit, divisor) in name[len..len + 3].iter_mut().zip([100, 10, 1]) {
                *digit = b'0' + port / divisor % 10;
            }
            len += 3;
        }
        if endpoint != 0 {
            name[len..len + 3].copy_from_slice(&[b'-', b'0' + endpoint / 10, b'0' + endpoint % 10]);
            len += 3;
        }
        Self::prepare_named(RegistrationName::Usb(name, len), source)
    }

    fn prepare_named(name: RegistrationName, source: Strong<Source>) -> Result<Self, Error> {
        let ctx = crate::filesystem::context()?;
        let parent = ctx
            .namespace
            .resolve(&AccessContext::Kernel, &ctx.snapshot(), b"/dev")
            .map_err(Self::fs_error)?;
        Ok(Self {
            source,
            namespace: ctx.namespace,
            parent,
            name,
        })
    }

    fn fs_error(error: FsError) -> Error {
        if error == FsError::NoMemory {
            Error::Exhausted
        } else {
            Error::Invalid
        }
    }

    pub fn publish(&self) -> Result<(), Error> {
        let device =
            crate::device::Device::keyboard(self.source.clone()).map_err(Self::fs_error)?;
        self.namespace
            .register(&self.parent, self.name.bytes(), device)
            .map_err(Self::fs_error)?;
        self.source.register_keyboard();
        Ok(())
    }

    /// Unlinking also disconnects the device, invalidating raw and seat readers.
    /// The retained parent and local name make this path allocation-free.
    pub fn retire(&self) {
        if let Err(e) = self.namespace.unregister(&self.parent, self.name.bytes()) {
            self.source.disconnect();
            crate::log!(
                "INPUT unregister failed source={} reason={:?}\n",
                self.source.id,
                e
            );
        }
    }
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct Event {
    pub time: u64,
    pub source: u64,
    pub sequence: u64,
    pub kind: u16,
    pub code: u16,
    pub value: i32,
    pub flags: u32,
    pub modifiers: u32,
}

/// Virtual console hosts may attach an explicit lock state. Low bits match
/// SET_LEDS, with bit two distinguishing an explicit off state from legacy raw input.
pub(crate) const LOCK_STATE: u32 = 4;
const _: () = assert!(core::mem::size_of::<Event>() == RECORD);
impl Event {
    pub(crate) fn bytes(self) -> [u8; RECORD] {
        let mut b = [0; RECORD];
        b[0..8].copy_from_slice(&self.time.to_le_bytes());
        b[8..16].copy_from_slice(&self.source.to_le_bytes());
        b[16..24].copy_from_slice(&self.sequence.to_le_bytes());
        b[24..26].copy_from_slice(&self.kind.to_le_bytes());
        b[26..28].copy_from_slice(&self.code.to_le_bytes());
        b[28..32].copy_from_slice(&self.value.to_le_bytes());
        b[32..36].copy_from_slice(&self.flags.to_le_bytes());
        b[36..40].copy_from_slice(&self.modifiers.to_le_bytes());
        b
    }
}
pub struct Source {
    pub id: u64,
    caps: [u8; KEY_BYTES],
    axes: u64,
    seat_flags: u64,
    // Boot-lifetime nonblocking backend; serialized with connected state.
    leds: Option<fn(u8) -> Result<(), i64>>,
    pub(crate) state: Sleeping<State>,
}
pub(crate) struct State {
    physical_keyboard: bool,
    pub(crate) connected: bool,
    pub(crate) sequence: u64,
    pub(crate) keys: [u8; KEY_BYTES],
    pub(crate) seat: Option<Strong<crate::seat::Core>>,
    subscribers: Option<Owned<Link>>,
    next: u64,
}
struct Link {
    id: u64,
    queue: Strong<Subscription>,
    next: Option<Owned<Link>>,
}
pub struct Subscription {
    state: Condition<Queue>,
}
struct Queue {
    authority: Option<Strong<crate::authority::Token>>,
    storage: Allocation,
    head: usize,
    len: usize,
    active: bool,
    lost: u64,
    synchronized: bool,
    connected: bool,
    wait: WaitQueue,
}
impl Retire for Subscription {
    fn retire(&mut self, _: &mut Pending) {}
}
impl Retire for Source {
    fn retire(&mut self, _: &mut Pending) {
        self.state.get_mut().forget_keyboard();
        let mut links = self.state.get_mut().subscribers.take();
        while let Some(mut link) = links {
            links = link.next.take();
        }
    }
}
pub(crate) fn modifiers(keys: &[u8; KEY_BYTES]) -> u32 {
    [42usize, 54, 29, 97, 56, 100, 125, 126]
        .iter()
        .enumerate()
        .fold(0, |v, (i, k)| {
            v | (u32::from(keys[k / 8] & (1 << (k % 8)) != 0) << i)
        })
}
impl State {
    fn forget_keyboard(&mut self) {
        if core::mem::take(&mut self.physical_keyboard) {
            KEYBOARDS.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

impl Source {
    pub(crate) fn register_keyboard(&self) {
        if self.seat_flags & SEAT_KEYBOARD == 0
            || ![1usize, 19, 45]
                .iter()
                .all(|&k| self.caps[k / 8] & (1 << (k % 8)) != 0)
        {
            return;
        }
        let mut state = self.state.cleanup();
        if state.connected && !state.physical_keyboard {
            state.physical_keyboard = true;
            KEYBOARDS.fetch_add(1, Ordering::AcqRel);
        }
    }

    #[cfg(feature = "qualification")]
    pub fn observed_sequence(&self) -> u64 {
        self.state.cleanup().sequence
    }
    #[cfg(feature = "qualification")]
    pub fn connected(&self) -> bool {
        self.state.cleanup().connected
    }
    pub fn new(caps: [u8; KEY_BYTES]) -> Result<Strong<Self>, Error> {
        Self::with_leds(caps, None)
    }
    /// Optional boot-lifetime backend accepts a native Num/Caps mask without
    /// allocating, sleeping or retaining caller state. Invoked under source
    /// connection serialization; it must not acquire seat/source locks. Err means
    /// not accepted; successful completion may remain asynchronous/best effort.
    pub fn with_leds(
        caps: [u8; KEY_BYTES],
        leds: Option<fn(u8) -> Result<(), i64>>,
    ) -> Result<Strong<Self>, Error> {
        Self::with_capabilities(caps, 0, SEAT_KEYBOARD, leds)
    }
    pub fn pointer(caps: [u8; KEY_BYTES], axes: u64) -> Result<Strong<Self>, Error> {
        Self::with_capabilities(caps, axes, SEAT_POINTER, None)
    }
    pub fn touchpad(caps: [u8; KEY_BYTES], axes: u64) -> Result<Strong<Self>, Error> {
        Self::with_capabilities(caps, axes, SEAT_POINTER | SEAT_TOUCHPAD, None)
    }
    pub fn seat_flags(&self) -> u64 {
        self.seat_flags
    }
    fn with_capabilities(
        caps: [u8; KEY_BYTES],
        axes: u64,
        seat_flags: u64,
        leds: Option<fn(u8) -> Result<(), i64>>,
    ) -> Result<Strong<Self>, Error> {
        let id = IDS
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_add(1))
            .map_err(|_| Error::Exhausted)?;
        Strong::new(Self {
            id,
            caps,
            axes,
            seat_flags: seat_flags | SEAT_OBSERVED,
            leds,
            state: Sleeping::new(State {
                physical_keyboard: false,
                connected: true,
                sequence: 0,
                keys: [0; KEY_BYTES],
                seat: None,
                subscribers: None,
                next: 1,
            }),
        })
    }
    pub(crate) fn open_authorized(
        &self,
        authority: Option<Strong<crate::authority::Token>>,
    ) -> Result<(u64, Strong<Subscription>), i64> {
        let queue = Strong::new(Subscription {
            state: Condition::new(
                Queue {
                    authority,
                    storage: Allocation::new(CAPACITY * RECORD, 8).map_err(|_| -12)?,
                    head: 0,
                    len: 0,
                    active: false,
                    lost: 0,
                    synchronized: false,
                    connected: true,
                    wait: WaitQueue::new(),
                },
                true,
            ),
        })
        .map_err(|_| -12)?;
        let mut link = Owned::new(Link {
            id: 0,
            queue: queue.clone(),
            next: None,
        })
        .map_err(|_| -12)?;
        let mut state = self.state.lock().map_err(crate::filesystem::errno)?;
        if !state.connected {
            return Err(-19);
        }
        let id = state.next;
        state.next = id.checked_add(1).ok_or(-75)?;
        link.id = id;
        link.next = state.subscribers.take();
        state.subscribers = Some(link);
        Ok((id, queue))
    }
    pub fn close(&self, id: u64) {
        let mut state = self.state.cleanup();
        let mut at = &mut state.subscribers;
        while at.as_ref().is_some_and(|link| link.id != id) {
            at = &mut at.as_mut().unwrap().next;
        }
        let old = at.take();
        if let Some(mut link) = old {
            *at = link.next.take();
        }
    }
    pub fn disconnect(&self) {
        let mut state = self.state.cleanup();
        state.forget_keyboard();
        state.connected = false;
        let seat = state.seat.take();
        if let Some(core) = &seat {
            core.detach(self.id);
        }
        let mut at = state.subscribers.as_deref();
        while let Some(link) = at {
            link.queue.state.lock().connected = false;
            link.queue.notify();
            at = link.next.as_deref();
        }
        drop(state);
        if let Some(core) = seat {
            core.notify();
        }
    }
    /// Worker context. A gap in this source's reports invalidates snapshots,
    /// discards its observed held keys/buttons and wakes consumers to resync.
    pub fn capture_loss(&self) -> Result<(), Error> {
        let mut state = self.state.cleanup();
        if !state.connected {
            return Err(Error::Invalid);
        }
        let sequence = state.sequence.checked_add(1).ok_or(Error::Unsupported)?;
        state.sequence = sequence;
        state.keys.fill(0);
        let seat = state.seat.clone();
        if let Some(core) = &seat {
            core.source_loss(self.id, sequence);
        }
        let mut at = state.subscribers.as_deref();
        while let Some(link) = at {
            link.queue.state.lock().lost = sequence;
            link.queue.notify();
            at = link.next.as_deref();
        }
        drop(state);
        if let Some(core) = seat {
            core.notify();
        }
        Ok(())
    }

    /// Worker context only. Complete reports are bounded by funded transport
    /// staging. Subscriber traversal is preemptible; each atomic FIFO step has
    /// at most CAPACITY records, independent of subscriber/waiter population.
    pub fn report(&self, events: &[(u16, u16, i32)]) -> Result<(), Error> {
        self.report_at(events, None)
    }

    /// Capture even an unbound pointer's first event; None is reserved for
    /// keyboard reports, which retain their existing routing semantics.
    pub fn report_boundary(&self) -> Option<crate::seat::ReportBoundary> {
        if self.axes == 0 {
            return None;
        }
        let state = self.state.cleanup();
        Some(
            state
                .seat
                .as_ref()
                .map_or(crate::seat::ReportBoundary::Unbound, |core| {
                    core.report_boundary(self.id)
                }),
        )
    }

    pub fn report_at(
        &self,
        events: &[(u16, u16, i32)],
        boundary: Option<crate::seat::ReportBoundary>,
    ) -> Result<(), Error> {
        self.report_with_flags(events, boundary, 0)
    }

    /// Like `report_at`, returning `Ok(true)` if any bound seat subscriber
    /// FIFO overflowed while publishing this report.
    #[cfg(not(feature = "qualification"))]
    pub fn report_at_checked(
        &self,
        events: &[(u16, u16, i32)],
        boundary: Option<crate::seat::ReportBoundary>,
    ) -> Result<bool, Error> {
        self.report_with_flags_checked(events, boundary, 0)
    }

    /// Only the private virtual keyboard backend calls this with nonzero flags.
    pub(crate) fn report_with_flags(
        &self,
        events: &[(u16, u16, i32)],
        boundary: Option<crate::seat::ReportBoundary>,
        flags: u32,
    ) -> Result<(), Error> {
        self.report_with_flags_checked(events, boundary, flags)
            .map(drop)
    }

    fn report_with_flags_checked(
        &self,
        events: &[(u16, u16, i32)],
        boundary: Option<crate::seat::ReportBoundary>,
        flags: u32,
    ) -> Result<bool, Error> {
        if events.is_empty() || events.len() > CAPACITY || events.last().unwrap().0 != 0 {
            return Err(Error::Invalid);
        }
        let mut state = self.state.cleanup();
        if !state.connected {
            return Err(Error::Invalid);
        }
        let sequence = state.sequence.checked_add(1).ok_or(Error::Unsupported)?;
        let time = clock::monotonic_ns()?;
        let mut records = [[0u8; RECORD]; CAPACITY];
        let mut keys = state.keys;
        for (i, &(kind, code, value)) in events.iter().enumerate() {
            if !gultall_core::input::valid_event(
                &self.caps,
                self.axes,
                (kind, code, value),
                i + 1 == events.len(),
            ) {
                return Err(Error::Invalid);
            }
            if kind == 1 {
                let k = usize::from(code);
                if value == 0 {
                    keys[k / 8] &= !(1 << (k % 8));
                } else {
                    keys[k / 8] |= 1 << (k % 8);
                }
            }
            records[i] = Event {
                time,
                source: self.id,
                sequence,
                kind,
                code,
                value,
                flags,
                modifiers: modifiers(&keys),
            }
            .bytes();
        }
        if state.physical_keyboard {
            crate::startup::choose(events, &state.keys);
        }
        let seat = state.seat.clone();
        let seat_overflow = seat
            .as_ref()
            .is_some_and(|core| core.report(self.id, sequence, events, boundary, flags));
        state.keys = keys;
        state.sequence = sequence;
        let mut at = state.subscribers.as_deref();
        while let Some(link) = at {
            {
                let mut q = link.queue.state.lock();
                if q.authority.as_ref().is_some_and(|a| !a.active()) {
                    at = link.next.as_deref();
                    continue;
                }
                if q.lost == 0 {
                    if q.len + events.len() > CAPACITY {
                        q.lost = sequence;
                    } else {
                        for b in &records[..events.len()] {
                            let tail = (q.head + q.len) % CAPACITY * RECORD;
                            q.storage.as_mut_slice()[tail..tail + RECORD].copy_from_slice(b);
                            q.len += 1;
                        }
                    }
                } else {
                    q.lost = sequence;
                }
            }
            link.queue.notify();
            at = link.next.as_deref();
        }
        drop(state);
        if let Some(core) = seat {
            core.notify();
        }
        // A new Escape press from any validated keyboard can reveal boot
        // details. Replay may take time, so do it outside input/seat locks.
        const ESCAPE_PRESS: (u16, u16, i32) = (1, 1, 1); // EV_KEY, KEY_ESC, down
        if events.contains(&ESCAPE_PRESS) && crate::framebuffer::escape() {
            crate::klog::public!("SPLASH details: Escape pressed");
        }
        Ok(seat_overflow)
    }
    /// Accept a desired native LED mask, never authoritative lock state. No
    /// caller memory is retained. Backend completion is asynchronous/best effort.
    /// Disconnection is serialized with submission; unsupported sources return 0.
    pub fn set_leds(&self, mask: u64) -> Result<u64, i64> {
        if mask & !3 != 0 {
            return Err(-22);
        }
        let state = self.state.lock().map_err(crate::filesystem::errno)?;
        if !state.connected {
            return Err(-19);
        }
        let Some(output) = self.leds else {
            return Ok(0);
        };
        output(mask as u8)?;
        Ok(1)
    }
    pub fn ioctl(&self, queue: &Subscription, t: &Task, op: u64, address: u64) -> Result<u64, i64> {
        queue.authorized()?;
        if op == SET_LEDS {
            let token = queue.state.lock().authority.clone();
            #[cfg(feature = "console-tests")]
            crate::console_tests::checkpoint(40);
            let effect = token
                .as_ref()
                .map(|a| a.gate.0.lock())
                .transpose()
                .map_err(crate::filesystem::errno)?;
            queue.authorized()?;
            let result = self.set_leds(address);
            drop(effect);
            #[cfg(feature = "console-tests")]
            crate::console_tests::checkpoint(41);
            return result;
        }
        let size = match op {
            INFO => 64,
            CAPS | SYNC => 144,
            POINTER_CAPS => 32,
            _ => return Err(-25),
        };
        let mut header = [0u8; 16];
        // SAFETY: pinned caller, fixed private descriptor header.
        unsafe {
            t.space
                .copy_user(address, &mut header)
                .map_err(|e| if e == Error::Exhausted { -12 } else { -14 })?;
        }
        if u64::from_le_bytes(header[..8].try_into().unwrap()) != size {
            return Err(-22);
        }
        if u64::from_le_bytes(header[8..].try_into().unwrap()) != 1 {
            return Err(-95);
        }
        // Exclusive consumer is acquired before VM/source locks, so a read on
        // this open can finish without waiting on a guard held by its successor.
        let reservation = if op == SYNC {
            Some(queue.reserve(t, true)?)
        } else {
            None
        };
        let state = self.state.lock().map_err(crate::filesystem::errno)?;
        if !state.connected {
            return Err(-19);
        }
        queue.authorized()?;
        if op == POINTER_CAPS && self.axes == 0 {
            return Err(-95);
        }
        let mut bytes = [0u8; 144];
        let words = if op == INFO {
            [
                64,
                1,
                self.id,
                RECORD as u64,
                CAPACITY as u64,
                KEY_BYTES as u64,
                3,
                state.sequence,
            ]
        } else if op == CAPS {
            let types = if self.axes == 0 { 3 } else { 7 };
            [144, 1, self.id, types, 2, 0, 0, 0]
        } else if op == POINTER_CAPS {
            [32, 1, self.id, self.axes, 0, 0, 0, 0]
        } else {
            [
                144,
                1,
                self.id,
                state.sequence,
                modifiers(&state.keys) as u64,
                2,
                0,
                0,
            ]
        };
        for (i, w) in words
            .iter()
            .enumerate()
            .take(if op == INFO { 8 } else { 6 })
        {
            bytes[i * 8..i * 8 + 8].copy_from_slice(&w.to_le_bytes());
        }
        if op == CAPS {
            bytes[48..].copy_from_slice(&self.caps);
        }
        if op == SYNC {
            bytes[48..].copy_from_slice(&state.keys);
        }
        let boundary = state.sequence;
        let loss = queue.state.lock().lost;
        drop(state);
        #[cfg(feature = "qualification")]
        if op == SYNC {
            crate::keyboard_tests::checkpoint(1);
        }
        #[cfg(feature = "console-tests")]
        if op == SYNC {
            crate::console_tests::checkpoint(1);
        }
        let vm = t.space.resident().map_err(|_| -125)?;
        vm.writable(address, size).map_err(|_| -14)?;
        vm.write(address, &bytes[..size as usize])
            .expect("validated input output");
        #[cfg(feature = "qualification")]
        if op == SYNC {
            crate::keyboard_tests::checkpoint(2);
        }
        #[cfg(feature = "console-tests")]
        if op == SYNC {
            crate::console_tests::checkpoint(2);
        }
        if op == SYNC {
            let state = self.state.lock().map_err(crate::filesystem::errno)?;
            if !state.connected {
                return Err(-19);
            }
            let mut q = queue.state.lock();
            if q.authority.as_ref().is_some_and(|a| !a.active()) {
                return Err(-13);
            }
            if q.lost != loss {
                return Err(-11);
            }
            if !live(t) {
                return Err(-125);
            }
            if !task::grant(task::current(), || {
                while q.len != 0 {
                    let at = q.head * RECORD + 16;
                    let sequence =
                        u64::from_le_bytes(q.storage.as_slice()[at..at + 8].try_into().unwrap());
                    if sequence > boundary {
                        break;
                    }
                    q.head = (q.head + 1) % CAPACITY;
                    q.len -= 1;
                }
                q.lost = 0;
                q.synchronized = true;
            }) {
                return Err(-125);
            }
        }
        queue.authorized()?;
        drop(vm);
        drop(reservation);
        Ok(0)
    }
}
fn live(t: &Task) -> bool {
    !t.space.terminating.load(Ordering::Acquire)
}
impl Subscription {
    #[cfg(feature = "console-tests")]
    pub(crate) fn test_blocked(&self) -> bool {
        let q = self.state.lock();
        let p = q.wait.front();
        // SAFETY: the queue condition pins its registered continuation.
        !p.is_null() && unsafe { crate::task::test_park_state(&*p) == 2 }
    }

    pub(crate) fn authorized(&self) -> Result<(), i64> {
        let q = self.state.lock();
        if q.authority.as_ref().is_some_and(|a| !a.active()) {
            Err(-13)
        } else {
            Ok(())
        }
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
    fn reserve(&self, t: &Task, sync: bool) -> Result<Reservation<'_>, i64> {
        loop {
            let flags = arch::disable();
            let mut q = self.state.lock();
            let error = if !live(t) {
                Some(-125)
            } else if q.authority.as_ref().is_some_and(|a| !a.active()) {
                Some(-13)
            } else if !q.connected {
                Some(-19)
            } else if !q.active && !sync && (!q.synchronized || q.lost != 0) {
                Some(-75)
            } else {
                None
            };
            if let Some(e) = error {
                drop(q);
                arch::restore(flags);
                return Err(e);
            }
            if !q.active && (sync || q.len != 0) {
                q.active = true;
                let count = q.len;
                drop(q);
                arch::restore(flags);
                return Ok(Reservation { queue: self, count });
            }
            let p = task::current();
            task::prepare_park(p);
            q.wait.push(p);
            #[cfg(feature = "qualification")]
            crate::keyboard_tests::waiting();
            drop(q);
            task::park_job_boundary(flags);
            self.state.lock().wait.remove(p);
        }
    }
    pub fn read(&self, t: &Task, address: u64, len: usize) -> Result<u64, i64> {
        self.authorized()?;
        if len == 0 {
            return Ok(0);
        }
        if !len.is_multiple_of(RECORD) {
            return Err(-22);
        }
        let reservation = self.reserve(t, false)?;
        let mut done = 0;
        let result = (|| {
            for _ in 0..reservation.count.min(len / RECORD) {
                let mut b = [0u8; RECORD];
                {
                    let q = self.state.lock();
                    let at = q.head * RECORD;
                    b.copy_from_slice(&q.storage.as_slice()[at..at + RECORD]);
                }
                let vm = t.space.resident().map_err(|_| -125)?;
                vm.writable(address + done, RECORD as u64)
                    .map_err(|_| -14)?;
                if !live(t) {
                    return Err(-125);
                }
                vm.write(address + done, &b)
                    .expect("validated input record");
                #[cfg(feature = "console-tests")]
                crate::console_tests::checkpoint(6);
                let mut q = self.state.lock();
                if q.authority.as_ref().is_some_and(|a| !a.active()) {
                    return Err(-13);
                }
                if !task::grant(task::current(), || {
                    q.head = (q.head + 1) % CAPACITY;
                    q.len -= 1;
                }) {
                    return Err(-125);
                }
                done += RECORD as u64;
                drop(q);
                drop(vm);
                #[cfg(feature = "console-tests")]
                crate::console_tests::checkpoint(7);
            }
            Ok(done)
        })();
        drop(reservation);
        if done != 0 { Ok(done) } else { result }
    }
}
struct Reservation<'a> {
    queue: &'a Subscription,
    count: usize,
}
impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        {
            let mut q = self.queue.state.lock();
            q.active = false;
            if !q.connected {
                q.len = 0;
            }
        }
        self.queue.notify();
    }
}
