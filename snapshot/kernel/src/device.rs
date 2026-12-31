//! Nonseekable open instances. The device condition orders disconnect, admission,
//! queue mutation and consumption commits. It never spans VM acquisition/copy or
//! parking. VM -> device condition -> task park is the only nested order.
#![allow(dead_code)] // Registration is exercised by qualification until M11b drivers.
use crate::{
    arch,
    fs_ref::{Pending, Retire, Strong},
    heap::Allocation,
    ipc::Condition,
    task::{self, Task, WakeBatch},
    threads::WaitQueue,
    vfs::Location,
};
use core::{cell::UnsafeCell, sync::atomic::Ordering};

pub const MOCK_POST: u64 = 1;
pub const MOCK_GET_INFO: u64 = 2;
/// Qualification loopback buffering policy: 64 complete 16-byte records per open.
/// This bounds latency/storage per stream, not device/handle/process populations.
pub const CAPACITY: usize = 64;
pub const RECORD_BYTES: usize = 16;
pub struct Device {
    klog_follow: Option<bool>,
    report: Option<crate::system_reports::Report>,
    #[cfg(not(feature = "qualification"))]
    pub(crate) block: Option<crate::block::admin::Node>,
    state: Condition<State>,
    pub input: Option<Strong<crate::input::Source>>,
    graphics: Option<Strong<crate::graphics::Adapter>>,
}
struct State {
    connected: bool,
    wait: WaitQueue,
}
impl Device {
    #[cfg(feature = "qualification")]
    pub fn mock() -> Result<Strong<Self>, crate::vfs::FsError> {
        Ok(Strong::new(Self {
            report: None,
            klog_follow: None,
            #[cfg(not(feature = "qualification"))]
            block: None,
            input: None,
            graphics: None,
            state: Condition::new(
                State {
                    connected: true,
                    wait: WaitQueue::new(),
                },
                true,
            ),
        })?)
    }
    pub fn klog(follow: bool) -> Result<Strong<Self>, crate::vfs::FsError> {
        Ok(Strong::new(Self {
            report: None,
            klog_follow: Some(follow),
            #[cfg(not(feature = "qualification"))]
            block: None,
            input: None,
            graphics: None,
            state: Condition::new(
                State {
                    connected: true,
                    wait: WaitQueue::new(),
                },
                true,
            ),
        })?)
    }
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn block(node: crate::block::admin::Node) -> crate::vfs::FsResult<Strong<Self>> {
        Ok(Strong::new(Self {
            report: None,
            klog_follow: None,
            block: Some(node),
            input: None,
            graphics: None,
            state: Condition::new(
                State {
                    connected: true,
                    wait: WaitQueue::new(),
                },
                true,
            ),
        })?)
    }
    pub(crate) fn report(
        report: crate::system_reports::Report,
    ) -> crate::vfs::FsResult<Strong<Self>> {
        Ok(Strong::new(Self {
            report: Some(report),
            klog_follow: None,
            #[cfg(not(feature = "qualification"))]
            block: None,
            input: None,
            graphics: None,
            state: Condition::new(
                State {
                    connected: true,
                    wait: WaitQueue::new(),
                },
                true,
            ),
        })?)
    }

    /// Terminal transition. Wake one continuation per short critical section;
    /// no wait for copying, VM locks, allocation or subscriber finalization.
    /// Unreserved records become logically discarded at the transition; their
    /// backing is retained by opens and reclaimed at finalization/last close.
    pub fn disconnect(&self) {
        self.state.lock().connected = false;
        if let Some(source) = &self.input {
            source.disconnect();
        }
        #[cfg(feature = "qualification")]
        crate::device_tests::checkpoint(5);
        self.notify();
    }
    /// Snapshot the population, then detach one waiter per short atomic step.
    /// New registrations join the tail and cannot postpone an existing waiter.
    fn notify(&self) {
        let count = self.state.lock().wait.len();
        for _ in 0..count {
            let flags = arch::disable();
            let mut wakes = WakeBatch::new();
            let mut state = self.state.lock();
            let p = state.wait.pop();
            if !p.is_null() {
                wakes.wake(p);
            }
            drop(state);
            wakes.publish();
            arch::restore(flags);
            if p.is_null() {
                break;
            }
        }
    }
}
impl Retire for Device {
    fn retire(&mut self, pending: &mut Pending) {
        pending.release(self.input.take());
        pending.release(self.graphics.take());
    }
}

/// Each Object owns this open description. In-flight Object pins outlive close;
/// grants of that Object share this exact queue. Independent opens allocate anew.
pub struct OpenFile {
    // Drop the enumerator before the retained location's final FORGET.
    pub(crate) directory: crate::vfs::Sleeping<Option<crate::fuse::DirectoryStream>>,
    pub location: Location,
    pub stream: Option<Strong<Stream>>,
    pub(crate) append: bool,
    pub(crate) synchronous: bool,
    pub(crate) hosted_cursor: Option<crate::vfs::Sleeping<u64>>,
    pub(crate) directory_observer: crate::node::DirectoryObserver,
    #[cfg(not(feature = "qualification"))]
    pub(crate) install: Option<crate::block::admin::InstallOpen>,
}
impl core::ops::Deref for OpenFile {
    type Target = Location;
    fn deref(&self) -> &Location {
        &self.location
    }
}
impl OpenFile {
    pub(crate) fn plain(location: Location) -> Self {
        Self {
            directory: crate::vfs::Sleeping::new(None),
            location,
            stream: None,
            append: false,
            synchronous: true,
            hosted_cursor: None,
            directory_observer: crate::node::DirectoryObserver::new(),
            #[cfg(not(feature = "qualification"))]
            install: None,
        }
    }

    pub(crate) fn is_graphics(&self) -> bool {
        matches!(self.stream.as_deref(), Some(Stream::Graphics(_)))
    }

    /// Only raw input opens carry a filesystem object's input domain.
    pub(crate) fn is_raw_input(&self) -> bool {
        matches!(self.stream.as_deref(), Some(Stream::Input { .. }))
    }

    pub(crate) fn authorize_report(&self, task: &Task) -> Result<(), i64> {
        if let Some(Stream::Report(reader)) = self.stream.as_deref() {
            reader.authorize_open(task)?;
        }
        Ok(())
    }

    pub fn new(location: Location, rights: u64) -> Result<Self, i64> {
        Self::new_authorized(location, rights, None)
    }
    pub fn new_authorized(
        location: Location,
        rights: u64,
        authority: Option<Strong<crate::authority::Token>>,
    ) -> Result<Self, i64> {
        let device = location.device().map_err(crate::filesystem::errno)?;
        let stream = if let Some(device) = device {
            let allowed = crate::filesystem::READ
                | crate::filesystem::WRITE
                | crate::filesystem::METADATA
                | crate::filesystem::CONTROL;
            if rights & !allowed != 0 {
                return Err(-22);
            }
            #[cfg(not(feature = "qualification"))]
            if let Some(node) = &device.block {
                if rights & !(crate::filesystem::METADATA | crate::filesystem::CONTROL) != 0 {
                    return Err(-13);
                }
                let mut open = Self::plain(location);
                if rights & crate::filesystem::CONTROL != 0 {
                    open.install = node.install_open();
                }
                return Ok(open);
            }
            if let Some(report) = &device.report {
                if rights & !(crate::filesystem::READ | crate::filesystem::METADATA) != 0 {
                    return Err(-13);
                }
                if rights & crate::filesystem::READ == 0 {
                    return Ok(Self::plain(location));
                }
                let reader = crate::system_reports::Reader::open(report.clone())?;
                return Ok(Self {
                    stream: Some(Strong::new(Stream::Report(reader)).map_err(|_| -12)?),
                    ..Self::plain(location)
                });
            }
            if let Some(follow) = device.klog_follow {
                if rights & (crate::filesystem::WRITE | crate::filesystem::CONTROL) != 0 {
                    return Err(-13);
                }
                let reader =
                    crate::heap::Owned::new(crate::klog::Reader::open(follow)).map_err(|_| -12)?;
                return Ok(Self {
                    stream: Some(Strong::new(Stream::Klog(reader)).map_err(|_| -12)?),
                    ..Self::plain(location)
                });
            }
            if let Some(source) = &device.input {
                if rights & crate::filesystem::WRITE != 0 {
                    return Err(-13);
                }
                let (id, queue) = source.open_authorized(authority.clone())?;
                let registration = match authority
                    .as_ref()
                    .map(|a| {
                        crate::authority::Token::register(
                            a,
                            crate::authority::Queue::Raw(queue.clone()),
                        )
                    })
                    .transpose()
                {
                    Ok(r) => r,
                    Err(e) => {
                        source.close(id);
                        return Err(e);
                    }
                };
                let stream = Strong::new(Stream::Input {
                    registration,
                    source: Some(source.clone()),
                    queue: Some(queue),
                    id,
                });
                let stream = match stream {
                    Ok(s) => s,
                    Err(_) => {
                        source.close(id);
                        return Err(-12);
                    }
                };
                return Ok(Self {
                    stream: Some(stream),
                    ..Self::plain(location)
                });
            }
            if let Some(graphics) = &device.graphics {
                return Ok(Self {
                    stream: Some(
                        Strong::new(Stream::Graphics(crate::graphics::Open::new(
                            graphics.clone(),
                        )))
                        .map_err(|_| -12)?,
                    ),
                    ..Self::plain(location)
                });
            }
            let storage = Allocation::new(CAPACITY * RECORD_BYTES, 8).map_err(|_| -12)?;
            // Keep the generic Object compact: driver-owned state has separately
            // funded stable backing, rather than inflating every object variant.
            let stream = Strong::new(Stream::Mock(MockStream {
                device: Some(device.clone()),
                queue: UnsafeCell::new(Queue {
                    storage,
                    head: 0,
                    len: 0,
                    sequence: 0,
                    active: false,
                }),
            }))
            .map_err(|_| -12)?;
            #[cfg(feature = "qualification")]
            crate::device_tests::checkpoint(6);
            if !device.state.lock().connected {
                return Err(-19);
            }
            Some(stream)
        } else {
            if rights & crate::filesystem::CONTROL != 0 {
                return Err(-22);
            }
            None
        };
        Ok(Self {
            stream,
            ..Self::plain(location)
        })
    }
}
pub enum Stream {
    Report(crate::heap::Owned<crate::system_reports::Reader>),
    Klog(crate::heap::Owned<crate::klog::Reader>),
    Mock(MockStream),
    Graphics(crate::graphics::Open),
    Input {
        registration: Option<crate::authority::Registration>,
        source: Option<Strong<crate::input::Source>>,
        queue: Option<Strong<crate::input::Subscription>>,
        id: u64,
    },
}
impl Stream {
    pub fn read(&self, t: &Task, address: u64, len: usize) -> Result<u64, i64> {
        match self {
            Self::Report(reader) => reader.read(t, address, len),
            Self::Klog(reader) => reader.read(t, address, len),
            Self::Mock(s) => s.read(t, address, len),
            Self::Graphics(_) => Err(-95),
            Self::Input { queue, .. } => queue.as_ref().unwrap().read(t, address, len),
        }
    }
}
impl Retire for Stream {
    fn retire(&mut self, pending: &mut Pending) {
        match self {
            Self::Klog(_) | Self::Report(_) => {}
            Self::Mock(s) => s.retire(pending),
            Self::Graphics(s) => s.retire(pending),
            Self::Input {
                source,
                queue,
                id,
                registration,
            } => {
                drop(registration.take());
                source.as_ref().unwrap().close(*id);
                pending.release(queue.take());
                pending.release(source.take());
            }
        }
    }
}
impl Device {
    pub(crate) fn is_graphics(&self) -> bool {
        self.graphics.is_some()
    }

    pub fn graphics(
        adapter: Strong<crate::graphics::Adapter>,
    ) -> Result<Strong<Self>, crate::vfs::FsError> {
        Ok(Strong::new(Self {
            report: None,
            klog_follow: None,
            #[cfg(not(feature = "qualification"))]
            block: None,
            input: None,
            graphics: Some(adapter),
            state: Condition::new(
                State {
                    connected: true,
                    wait: WaitQueue::new(),
                },
                true,
            ),
        })?)
    }
    pub fn keyboard(
        source: Strong<crate::input::Source>,
    ) -> Result<Strong<Self>, crate::vfs::FsError> {
        Ok(Strong::new(Self {
            report: None,
            klog_follow: None,
            #[cfg(not(feature = "qualification"))]
            block: None,
            input: Some(source),
            graphics: None,
            state: Condition::new(
                State {
                    connected: true,
                    wait: WaitQueue::new(),
                },
                true,
            ),
        })?)
    }
}
pub struct MockStream {
    device: Option<Strong<Device>>,
    queue: UnsafeCell<Queue>,
}
// SAFETY: all queue access is under this stream's device condition. Open lifetime
// and transaction borrows pin storage. No raw backing pointer escapes the lock.
unsafe impl Send for MockStream {}
// SAFETY: shared queue access is serialized by the retained device condition.
unsafe impl Sync for MockStream {}
impl Retire for MockStream {
    fn retire(&mut self, pending: &mut Pending) {
        pending.release(self.device.take());
    }
}
struct Queue {
    storage: Allocation,
    head: usize,
    len: usize,
    sequence: u64,
    active: bool,
}
impl Queue {
    fn record(&self) -> [u8; RECORD_BYTES] {
        self.storage.as_slice()[self.head * RECORD_BYTES..(self.head + 1) * RECORD_BYTES]
            .try_into()
            .unwrap()
    }
}
fn live(t: &Task) -> Result<(), i64> {
    if t.space.terminating.load(Ordering::Acquire) {
        Err(-125)
    } else {
        Ok(())
    }
}
impl MockStream {
    fn device(&self) -> &Strong<Device> {
        self.device.as_ref().unwrap()
    }
    pub fn post(&self, t: &Task, value: u64) -> Result<u64, i64> {
        let flags = arch::disable();
        let result = (|| {
            let state = self.device().state.lock();
            live(t)?;
            if !state.connected {
                return Err(-19);
            }
            // SAFETY: device condition exclusively owns all queue access.
            let q = unsafe { &mut *self.queue.get() };
            if q.len == CAPACITY {
                return Err(-11);
            }
            let sequence = q.sequence.checked_add(1).ok_or(-75)?;
            let tail = (q.head + q.len) % CAPACITY * RECORD_BYTES;
            q.storage.as_mut_slice()[tail..tail + 8].copy_from_slice(&sequence.to_le_bytes());
            q.storage.as_mut_slice()[tail + 8..tail + 16].copy_from_slice(&value.to_le_bytes());
            q.sequence = sequence;
            q.len += 1;
            Ok(0)
        })();
        arch::restore(flags);
        if result.is_ok() {
            self.device().notify();
        }
        result
    }
    pub fn info(&self, t: &Task, address: u64) -> Result<u64, i64> {
        let mut header = [0u8; 16];
        // SAFETY: pinned current process and private fixed-size descriptor copy.
        unsafe {
            t.space.copy_user(address, &mut header).map_err(|e| {
                if e == gultall_core::Error::Exhausted {
                    -12
                } else {
                    -14
                }
            })?;
        }
        let size = u64::from_le_bytes(header[..8].try_into().unwrap());
        let version = u64::from_le_bytes(header[8..].try_into().unwrap());
        if size != 40 {
            return Err(-22);
        }
        if version != 1 {
            return Err(-95);
        }
        let vm = t.space.resident().map_err(|_| -125)?;
        vm.writable(address, 40).map_err(|_| -14)?;
        let connected = self.device().state.lock().connected;
        let words = [
            40,
            1,
            RECORD_BYTES as u64,
            CAPACITY as u64,
            u64::from(connected),
        ];
        for (i, word) in words.iter().enumerate() {
            vm.write(address + (i * 8) as u64, &word.to_le_bytes())
                .expect("pinned info output");
        }
        Ok(0)
    }
    pub fn read(&self, t: &Task, address: u64, len: usize) -> Result<u64, i64> {
        if len == 0 {
            return Ok(0);
        }
        if !len.is_multiple_of(RECORD_BYTES) {
            return Err(-22);
        }
        let count = loop {
            let flags = arch::disable();
            let mut state = self.device().state.lock();
            if let Err(e) = live(t) {
                drop(state);
                arch::restore(flags);
                return Err(e);
            }
            if !state.connected {
                drop(state);
                arch::restore(flags);
                return Err(-19);
            }
            // SAFETY: device condition exclusively owns queue state.
            let q = unsafe { &mut *self.queue.get() };
            if !q.active && q.len != 0 {
                q.active = true;
                let count = q.len.min(len / RECORD_BYTES);
                drop(state);
                arch::restore(flags);
                break count;
            }
            let p = task::current();
            task::prepare_park(p);
            state.wait.push(p);
            #[cfg(feature = "qualification")]
            crate::device_tests::waiting();
            drop(state);
            task::park_job_boundary(flags);
            self.device().state.lock().wait.remove(p);
        };
        let reservation = Reservation { stream: self };
        #[cfg(feature = "qualification")]
        crate::device_tests::checkpoint(1);
        let mut done = 0;
        let result = (|| {
            for _ in 0..count {
                live(t)?;
                let record = {
                    let _state = self.device().state.lock();
                    // SAFETY: active transaction pins this immutable queue head.
                    unsafe { (&*self.queue.get()).record() }
                };
                let vm = t.space.resident().map_err(|_| -125)?;
                vm.writable(address + done, RECORD_BYTES as u64)
                    .map_err(|_| -14)?;
                #[cfg(feature = "qualification")]
                crate::device_tests::checkpoint(2);
                live(t)?;
                vm.write(address + done, &record)
                    .expect("pinned complete record");
                #[cfg(feature = "qualification")]
                crate::device_tests::checkpoint(3);
                let _state = self.device().state.lock();
                live(t)?;
                if !task::grant(task::current(), || {
                    // SAFETY: condition + exclusive transaction own this prefix.
                    let q = unsafe { &mut *self.queue.get() };
                    q.head = (q.head + 1) % CAPACITY;
                    q.len -= 1;
                }) {
                    return Err(-125);
                }
                done += RECORD_BYTES as u64;
                drop(_state);
                drop(vm);
                #[cfg(feature = "qualification")]
                crate::device_tests::checkpoint(4);
            }
            Ok(done)
        })();
        #[cfg(feature = "qualification")]
        crate::device_tests::checkpoint(7);
        drop(reservation);
        if done != 0 { Ok(done) } else { result }
    }
}
struct Reservation<'a> {
    stream: &'a MockStream,
}
impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        let flags = arch::disable();
        let state = self.stream.device().state.lock();
        // SAFETY: transaction retains Stream and condition owns queue state.
        let q = unsafe { &mut *self.stream.queue.get() };
        assert!(q.active);
        if !state.connected {
            q.len = 0;
        }
        q.active = false;
        drop(state);
        arch::restore(flags);
        self.stream.device().notify();
    }
}

#[cfg(not(feature = "qualification"))]
pub(crate) const RAMFS_MOUNT: u64 = 0x500;
#[cfg(not(feature = "qualification"))]
const RAMFS_UNMOUNT: u64 = 0x501;

pub fn ioctl(t: &Task, handle: u64, op: u64, arg: u64) -> Result<u64, i64> {
    #[cfg(not(feature = "qualification"))]
    if matches!(op, crate::userfs::RECEIVE..=crate::userfs::FLUSH) {
        return crate::userfs::ioctl(t, handle, op, arg);
    }
    #[cfg(not(feature = "qualification"))]
    if matches!(op, RAMFS_MOUNT | RAMFS_UNMOUNT) {
        return crate::filesystem::ramfs_ioctl(t, handle, op, arg);
    }
    #[cfg(not(feature = "qualification"))]
    if crate::block::admin::is_ioctl(op) {
        return crate::block::admin::ioctl(t, handle, op, arg);
    }
    if crate::threads::describe(&t.space, handle)?.kind
        == u64::from(crate::console_session::ENDPOINT)
    {
        return crate::console_session::ioctl(t, handle, op, arg);
    }
    if crate::threads::describe(&t.space, handle)?.kind == 10 {
        let rights = if op == crate::input::SET_LEDS { 16 } else { 4 };
        let object = crate::threads::lookup(&t.space, handle, 10, rights)?;
        let Some(crate::seat::Object::Subscription(reader)) = &object.seat else {
            unreachable!()
        };
        return reader.ioctl(t, op, arg);
    }
    let rights = match op {
        MOCK_POST
        | crate::graphics::ACQUIRE
        | crate::graphics::PRESENT
        | crate::graphics::PRESENT_REGION
        | crate::graphics::PANEL_BRIGHTNESS
        | crate::graphics::PANEL_LID_LOCK
        | crate::graphics::RELEASE => crate::filesystem::WRITE | crate::filesystem::CONTROL,
        #[cfg(feature = "m44b-panel-tests")]
        crate::graphics::TEST_PANEL_LID => crate::filesystem::WRITE | crate::filesystem::CONTROL,
        MOCK_GET_INFO
        | crate::graphics::INFO
        | crate::input::INFO
        | crate::input::CAPS
        | crate::input::POINTER_CAPS => crate::filesystem::METADATA,
        crate::input::SYNC => crate::filesystem::READ,
        crate::input::SET_LEDS => crate::filesystem::CONTROL,
        _ => 0,
    };
    let object = crate::threads::lookup(&t.space, handle, 6, rights)?;
    let open = object.fs.as_ref().unwrap();
    let stream = open.stream.as_ref().ok_or(-25)?;
    match &**stream {
        Stream::Klog(_) | Stream::Report(_) => Err(-25),
        Stream::Graphics(s) => s.ioctl(t, op, arg),
        Stream::Mock(stream) => match op {
            MOCK_POST => stream.post(t, arg),
            MOCK_GET_INFO => stream.info(t, arg),
            _ => Err(-25),
        },
        Stream::Input { source, queue, .. } => {
            source
                .as_ref()
                .unwrap()
                .ioctl(queue.as_ref().unwrap(), t, op, arg)
        }
    }
}
