//! Shared managed-surface transport. One client connection per process uses
//! the process's reply watchdog; applications own their window event policy.
#[path = "desktop_client/revocation_probe.rs"]
mod revocation_probe;

use crate::desktop::*;
#[cfg(m17_test)]
use crate::fixture;
use core::{
    cell::{Cell, RefCell, UnsafeCell},
    sync::atomic::{AtomicU64, Ordering},
};
use gultall_syscall as p;

pub(crate) trait WindowEvents {
    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()>;
    fn file_destination(&mut self, _serial: u64, _flags: u64, _body: &[u8]) -> Result<()> {
        Err(-22)
    }
    fn closed(&self) -> bool;
}

impl<E: WindowEvents> WindowEvents for &mut E {
    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        (**self).event(op, a, b)
    }

    fn closed(&self) -> bool {
        (**self).closed()
    }
}

/// Outcome of a copied upload. Only a matching, timely reply acknowledges
/// publication. Transport loss during staging also requires a fresh endpoint
/// pair, because a delayed staging reply can alias a later request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UploadError {
    Local(i64),
    Rejected(i64),
    StagingLost(i64),
    Uncertain(i64),
}

impl UploadError {
    pub(crate) fn errno(self) -> i64 {
        match self {
            Self::Local(error)
            | Self::Rejected(error)
            | Self::StagingLost(error)
            | Self::Uncertain(error) => error,
        }
    }
}

type UploadResult = core::result::Result<(), UploadError>;

#[derive(Clone, Copy)]
enum ReplyError {
    Rejected(i64),
    Lost(i64),
}

impl ReplyError {
    fn errno(self) -> i64 {
        match self {
            Self::Rejected(error) | Self::Lost(error) => error,
        }
    }
}

#[derive(Default)]
struct Attempt {
    reply: u64,
    deadline: u64,
    expired: bool,
    timer_failed: bool,
    stopping: bool,
}

struct Timer {
    lock: AtomicU64,
    state: UnsafeCell<Attempt>,
}

// SAFETY: all state accesses use the native mutex installed before the timer
// thread starts. Only the main continuation creates and owns endpoints.
unsafe impl Sync for Timer {}

static TIMER: Timer = Timer {
    lock: AtomicU64::new(0),
    state: UnsafeCell::new(Attempt {
        reply: 0,
        deadline: 0,
        expired: false,
        timer_failed: false,
        stopping: false,
    }),
};

impl Timer {
    fn with<T>(&self, f: impl FnOnce(&mut Attempt) -> T) -> T {
        let lock = self.lock.load(Ordering::Acquire);
        // SAFETY: lock is a live native mutex owned by the process.
        assert_eq!(unsafe { p::mutex_lock(lock) }, 0);
        // SAFETY: the holder has exclusive access until unlocking.
        let result = f(unsafe { &mut *self.state.get() });
        // SAFETY: mutable borrow ended and current continuation owns lock.
        assert_eq!(unsafe { p::mutex_unlock(lock) }, 0);
        result
    }

    fn arm(&self, endpoint: u64) -> Result<u64> {
        self.with(|a| {
            if a.timer_failed {
                return Err(-5);
            }
            if a.expired {
                return Err(-110);
            }
            a.reply = endpoint;
            a.deadline = p::monotonic_time().saturating_add(REPLY_DEADLINE);
            Ok(a.deadline)
        })
    }

    fn accept(&self) -> Result<()> {
        self.with(|a| {
            if a.expired || p::monotonic_time() >= a.deadline {
                a.expire();
                return Err(-110);
            }
            a.deadline = 0;
            Ok(())
        })
    }

    fn retire(&self) {
        self.with(|a| {
            a.reply = 0;
            a.deadline = 0;
            a.expired = false;
        });
    }
}

impl Attempt {
    fn expire(&mut self) {
        self.expired = true;
        self.deadline = 0;
        if self.reply != 0 {
            // Main cannot close its handle until this shutdown finishes.
            shutdown(self.reply);
        }
    }
}

entry!(watchdog_entry, watchdog);
extern "C" fn watchdog(_: u64) -> ! {
    loop {
        let until = TIMER.with(|a| {
            if a.stopping {
                return None;
            }
            let now = p::monotonic_time();
            if a.deadline != 0 && now >= a.deadline {
                a.expire();
            }
            Some(if a.deadline == 0 {
                now.saturating_add(TICK)
            } else {
                a.deadline
            })
        });
        let Some(until) = until else { thread_exit() };
        if sleep_until(until).is_err() {
            TIMER.with(|a| {
                a.timer_failed = true;
                a.expire();
            });
            thread_exit();
        }
    }
}

pub(crate) struct Watchdog {
    worker: Handle,
    _lock: Handle,
}

impl Watchdog {
    pub(crate) fn start() -> Result<Self> {
        let descriptor = p::MutexDesc {
            size: 32,
            version: 1,
            flags: 0,
            reserved: 0,
        };
        // SAFETY: private, initialized descriptor is read synchronously.
        let timer_lock = Handle::new(unsafe { p::mutex_create(&descriptor as *const _ as u64) })?;
        TIMER.lock.store(timer_lock.0, Ordering::Release);
        TIMER.with(|state| *state = Attempt::default());
        let worker = thread(watchdog_entry, 0)?;
        Ok(Self {
            worker,
            _lock: timer_lock,
        })
    }

    pub(crate) fn check(&self) -> Result<()> {
        if TIMER.with(|a| a.timer_failed) {
            Err(-5)
        } else {
            Ok(())
        }
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        // All connections have retired. The worker can still be returning
        // from its timed wait. Keep its mutex owned until it quiesces.
        TIMER.with(|a| a.stopping = true);
        let _ = join(&self.worker);
    }
}

const MEASURE_PIXEL_COPIES: bool = option_env!("GULTALL_M36J_COMPARE").is_some();

pub(crate) struct Client<E: WindowEvents> {
    reply: Handle,
    pub(crate) updates: Option<Handle>,
    file_packets: Option<RefCell<Mapping>>,
    bulk: Option<RefCell<Mapping>>,
    shared: bool,
    configure: Cell<Option<Configure>>,
    spares: RefCell<[Option<Spare>; SURFACE_SPARES]>,
    action_revision: Cell<u64>,
    next_shared_revision: Cell<u64>,
    packet_pixel_bytes: Cell<u64>,
    pub(crate) state: RefCell<E>,
}

struct Spare {
    producer: Handle,
    configure: Configure,
    published_revision: Option<u64>,
    length: usize,
}

pub(crate) fn send_until(
    h: u64,
    bytes: &[u8],
    a: Option<&p::Attachment>,
    deadline: u64,
) -> Result<()> {
    loop {
        if p::monotonic_time() >= deadline {
            return Err(-110);
        }
        match send(h, bytes, a) {
            Err(-11) => sleep(1_000_000)?,
            rc => return rc,
        }
    }
}

impl<E: WindowEvents> Client<E> {
    #[allow(dead_code)] // Paint qualification samples pixel transport storage.
    pub(crate) fn transport_metrics(&self) -> (u64, usize, usize) {
        let shared = self
            .spares
            .borrow()
            .iter()
            .flatten()
            .map(|spare| spare.length)
            .sum();
        let packet = self.bulk.as_ref().map_or(0, |buffer| buffer.borrow().size);
        (self.packet_pixel_bytes.get(), shared, packet)
    }

    fn copied_to_packet(&self, bytes: usize) {
        if MEASURE_PIXEL_COPIES {
            self.packet_pixel_bytes
                .set(self.packet_pixel_bytes.get() + bytes as u64);
        }
    }

    #[allow(dead_code)] // Paint qualification records the negotiated transport.
    pub(crate) fn uses_bulk(&self) -> bool {
        self.bulk.is_some()
    }

    #[allow(dead_code)] // Paint chooses its presentation path after CONNECT.
    pub(crate) fn uses_shared(&self) -> bool {
        self.shared
    }

    /// The caller may queue an application-local event alongside server events
    /// while this client owns the reply endpoint.
    #[allow(dead_code)]
    pub(crate) fn event_sender(&self) -> u64 {
        self.reply.0
    }

    #[allow(dead_code)] // Applications that interpret text use connect_with_locks.
    pub(crate) fn connect(directory: u64, state: E) -> Result<Self> {
        let mode = if cfg!(m17_test) {
            0
        } else {
            MANAGED_CONNECTION
        };
        Self::connect_mode(directory, state, mode)
    }

    #[allow(dead_code)] // Used by diagnostic surface clients.
    pub(crate) fn connect_mode(directory: u64, state: E, mode: u64) -> Result<Self> {
        Self::connect_options(directory, state, mode, 0)
    }

    #[allow(dead_code)] // Native text clients opt in to seat-owned lock state.
    pub(crate) fn connect_with_locks(directory: u64, state: E) -> Result<Self> {
        Self::connect_options(
            directory,
            state,
            MANAGED_CONNECTION,
            CONNECTION_LOCK_STATE | CONNECTION_CLICK_TIMING,
        )
    }

    /// Request Tab repeats on the document window. Owned dialogs use their own
    /// connections and retain ordinary single-press Tab navigation.
    #[allow(dead_code)] // Editor opts in for literal tab insertion.
    pub(crate) fn connect_with_tab_repeat(directory: u64, state: E) -> Result<Self> {
        Self::connect_options(
            directory,
            state,
            MANAGED_CONNECTION,
            CONNECTION_LOCK_STATE | CONNECTION_REPEAT_TAB | CONNECTION_CLICK_TIMING,
        )
    }

    /// Opt in to bounded bulk uploads. Fall back to the ordinary connection
    /// when the larger buffers cannot be funded or an older server rejects it.
    #[allow(dead_code)] // Only Scopa opts in.
    pub(crate) fn connect_with_bulk(directory: u64, state: E) -> Result<Self> {
        Self::connect_bulk_options(directory, state, 0)
    }

    #[allow(dead_code)] // Image Viewer also interprets text.
    pub(crate) fn connect_with_bulk_locks(directory: u64, state: E) -> Result<Self> {
        Self::connect_bulk_options(directory, state, CONNECTION_LOCK_STATE)
    }

    /// Negotiate configure checks independently of bulk packet admission.
    #[allow(dead_code)] // Paint opts in; other consumers keep their existing wire contract.
    pub(crate) fn connect_configured(directory: u64, state: E) -> Result<Self> {
        Self::connect_bulk_options(
            directory,
            state,
            CONNECTION_LOCK_STATE | CONNECTION_SERIAL | CONNECTION_CLICK_TIMING,
        )
    }

    #[allow(dead_code)] // Date and Time Settings keeps its footer reachable at launch.
    pub(crate) fn connect_fitted(directory: u64, state: E) -> Result<Self> {
        Self::connect_bulk_options(
            directory,
            state,
            CONNECTION_LOCK_STATE
                | CONNECTION_SERIAL
                | CONNECTION_FIT_INITIAL_WINDOW
                | CONNECTION_CLICK_TIMING,
        )
    }

    #[allow(dead_code)] // File Manager is the opted-in desktop drag source.
    pub(crate) fn connect_desktop_drop(directory: u64, state: E) -> Result<Self> {
        Self::connect_bulk_options(
            directory,
            state,
            CONNECTION_LOCK_STATE
                | CONNECTION_SERIAL
                | CONNECTION_DESKTOP_DROP
                | CONNECTION_FILE_DRAG
                | CONNECTION_CLICK_TIMING,
        )
    }

    #[allow(dead_code)] // Used by the opted-in Paint transport.
    pub(crate) fn connect_shared(directory: u64, state: E) -> Result<Self> {
        Self::connect_bulk_options(
            directory,
            state,
            CONNECTION_LOCK_STATE
                | CONNECTION_SERIAL
                | CONNECTION_SURFACE
                | CONNECTION_CLICK_TIMING,
        )
    }

    #[allow(dead_code)] // Used by multi-button clients opting into per-button cancellation.
    pub(crate) fn connect_bulk_options(directory: u64, state: E, mut options: u64) -> Result<Self> {
        let bulk = Mapping::new(BULK_PACKET).ok().map(RefCell::new);
        let service = lookup(directory)?;
        let mut client = Self::unconnected(state, bulk, options & CONNECTION_FILE_DRAG != 0)?;
        loop {
            let shared = options & CONNECTION_SURFACE != 0;
            let offered = options
                | if client.bulk.is_some() {
                    CONNECTION_BULK
                } else {
                    0
                };
            match client.establish(service.0, &header(CONNECT, MANAGED_CONNECTION, offered)) {
                Ok(()) => {
                    client.shared = shared;
                    return Ok(client);
                }
                // A rejected CONNECT leaves the reply FIFO live and grants
                // no updates handle. Drop bulk funding before the next offer.
                Err(ReplyError::Rejected(-22 | -12 | -95)) if client.bulk.is_some() => {
                    client.bulk = None;
                }
                Err(ReplyError::Rejected(-22 | -12 | -95)) if shared => {
                    // Configure serials are independent of shared admission.
                    options &= !CONNECTION_SURFACE;
                }
                Err(error) => return Err(error.errno()),
            }
        }
    }

    #[allow(dead_code)] // Used by multi-button clients opting into per-button cancellation.
    pub(crate) fn connect_options(
        directory: u64,
        state: E,
        mode: u64,
        options: u64,
    ) -> Result<Self> {
        let service = lookup(directory)?;
        Self::connect_at(service.0, &header(CONNECT, mode, options), state)
    }

    /// Delegates the existing managed window's authority to open an owned
    /// modal. The optional OWNED_PLAIN_CHROME flag removes pointer frame
    /// controls. OWNED_CLOSE_CHROME retains only Close. CONNECTION_SERIAL enables configured publication and
    /// CONNECTION_LOCK_STATE opts into seat lock events. Requests on both
    /// clients must remain serialized by the caller.
    #[allow(dead_code)] // Apps with only root windows use connect.
    pub(crate) fn connect_owned(
        parent: &Client<impl WindowEvents>,
        state: E,
        options: u64,
    ) -> Result<Self> {
        let endpoint = parent.updates.as_ref().ok_or(-5)?.0;
        Self::connect_at(endpoint, &header(OWNED_CONNECT, 0, options), state)
    }

    fn connect_at(endpoint_id: u64, request: &[u8; HEADER], state: E) -> Result<Self> {
        let mut client = Self::unconnected(state, None, false)?;
        client
            .establish(endpoint_id, request)
            .map_err(ReplyError::errno)?;
        Ok(client)
    }

    fn unconnected(state: E, bulk: Option<RefCell<Mapping>>, file_drag: bool) -> Result<Self> {
        Ok(Self {
            reply: endpoint(4, if file_drag { FILE_DRAG_PACKET } else { HEADER }, 1)?,
            updates: None,
            file_packets: file_drag
                .then(|| Mapping::new(FILE_DRAG_PACKET).map(RefCell::new))
                .transpose()?,
            bulk,
            shared: false,
            configure: Cell::new(None),
            spares: RefCell::new([const { None }; SURFACE_SPARES]),
            action_revision: Cell::new(0),
            next_shared_revision: Cell::new(1),
            packet_pixel_bytes: Cell::new(0),
            state: RefCell::new(state),
        })
    }

    fn establish(
        &mut self,
        endpoint_id: u64,
        request: &[u8; HEADER],
    ) -> core::result::Result<(), ReplyError> {
        let deadline = TIMER.arm(self.reply.0).map_err(ReplyError::Lost)?;
        let reply = p::Attachment {
            handle: self.reply.0,
            rights: p::SEND,
        };
        send_until(endpoint_id, request, Some(&reply), deadline).map_err(ReplyError::Lost)?;
        #[cfg(m17_test)]
        fixture::before_connect_receive(deadline);
        let reply = self.wait_reply(CONNECT);
        #[cfg(m17_test)]
        if matches!(reply, Err(ReplyError::Lost(-110))) {
            fixture::verify_deadline(deadline);
        }
        self.updates = Some(reply?.ok_or(ReplyError::Lost(-5))?);
        Ok(())
    }

    fn wait_reply(&self, expected: u64) -> core::result::Result<Option<Handle>, ReplyError> {
        self.with_event_packet(|message| {
            loop {
                let (n, attachment) = receive(self.reply.0, message, true).map_err(|error| {
                    ReplyError::Lost(if TIMER.with(|attempt| attempt.expired) {
                        -110
                    } else {
                        error
                    })
                })?;
                match decode(&message[..n]) {
                    Some((HEARTBEAT, 0, 0)) if attachment.is_none() => continue,
                    Some((REPLY, code, op)) if op == expected => {
                        if let Err(error) = TIMER.accept() {
                            if expected == CONNECT
                                && code == 0
                                && let Some(handle) = attachment
                            {
                                shutdown(handle.0);
                                #[cfg(m17_test)]
                                fixture::late_attachment();
                            }
                            return Err(ReplyError::Lost(error));
                        }
                        if (expected != CONNECT || code != 0) && attachment.is_some() {
                            return Err(ReplyError::Lost(-5));
                        }
                        status(code as i64).map_err(ReplyError::Rejected)?;
                        return Ok(attachment);
                    }
                    Some((op, a, b))
                        if op != REPLY && expected != CONNECT && attachment.is_none() =>
                    {
                        self.dispatch_event(op, a, b, &message[HEADER..n])
                            .map_err(ReplyError::Lost)?;
                        if self.state.borrow().closed() {
                            return Err(ReplyError::Lost(-125));
                        }
                    }
                    _ => return Err(ReplyError::Lost(-5)),
                }
            }
        })
    }

    fn with_event_packet<T>(&self, use_packet: impl FnOnce(&mut [u8]) -> T) -> T {
        if let Some(packet) = &self.file_packets {
            let mut packet = packet.borrow_mut();
            // SAFETY: this borrow exclusively owns the funded resident packet.
            let bytes =
                unsafe { core::slice::from_raw_parts_mut(packet.ptr.as_mut(), FILE_DRAG_PACKET) };
            use_packet(bytes)
        } else {
            use_packet(&mut [0; HEADER])
        }
    }

    fn dispatch_event(&self, op: u64, a: u64, b: u64, body: &[u8]) -> Result<()> {
        if op == WINDOW_INVOKE_ACTION && (b == 0 || b != self.action_revision.get()) {
            // Already queued when a replacement or clear retired this revision.
            return Ok(());
        }
        if op == WINDOW_FILE_DESTINATION && b <= 3 && body.len() > 16 {
            return self.state.borrow_mut().file_destination(a, b, body);
        }
        if !body.is_empty() {
            return Err(-22);
        }
        self.handle_event(op, a, b)
    }

    fn handle_event(&self, op: u64, a: u64, b: u64) -> Result<()> {
        if op == WINDOW_CONFIGURE_SERIAL {
            let next = Configure::new(a, b).ok_or(-22)?;
            // A resize may be delivered by the event worker while the open
            // reply is in flight. Retain the newest compositor configuration.
            if self
                .configure
                .get()
                .is_none_or(|current| current.serial < next.serial)
            {
                self.state.borrow_mut().event(
                    WINDOW_CONFIGURE,
                    u64::from(next.width),
                    u64::from(next.height),
                )?;
                self.configure.set(Some(next));
            }
            return Ok(());
        }
        if op == SURFACE_RELEASE {
            if a >= SURFACE_SPARES as u64 || b == 0 || b >= self.next_shared_revision.get() {
                return Err(-22);
            }
            // Availability wakes the client. Only kernel writer acquisition
            // can grant access; a delayed event confers no ownership.
            return Ok(());
        }
        let mut state = self.state.borrow_mut();
        if op == WINDOW_BUTTON && b >> 33 != 0 {
            state.event(WINDOW_CLICK_INTERVAL, (b >> 33) * 1_000_000, 0)?;
            return state.event(op, a, b & ((1 << 33) - 1));
        }
        state.event(op, a, b)
    }

    pub(crate) fn request(&self, operation: u64, a: u64, b: u64) -> Result<()> {
        self.request_bytes(operation, &header(operation, a, b))
    }

    pub(crate) fn request_bytes(&self, operation: u64, bytes: &[u8]) -> Result<()> {
        self.upload_request(operation, bytes)
            .map_err(UploadError::errno)
    }

    fn upload_request(&self, operation: u64, bytes: &[u8]) -> UploadResult {
        self.upload_attached(operation, bytes, None)
    }

    fn upload_attached(
        &self,
        operation: u64,
        bytes: &[u8],
        attachment: Option<&p::Attachment>,
    ) -> UploadResult {
        let deadline = TIMER.arm(self.reply.0).map_err(UploadError::StagingLost)?;
        let updates = self.updates.as_ref().ok_or(UploadError::Local(-5))?.0;
        send_until(updates, bytes, attachment, deadline).map_err(UploadError::StagingLost)?;
        self.wait_reply(operation).map_err(|error| match error {
            ReplyError::Rejected(code) => UploadError::Rejected(code),
            ReplyError::Lost(code)
                if matches!(
                    operation,
                    COMMIT | PATCH_COMMIT | PATCH_COMMIT_SERIAL | SURFACE_COMMIT
                ) =>
            {
                UploadError::Uncertain(code)
            }
            ReplyError::Lost(code) => UploadError::StagingLost(code),
        })?;
        Ok(())
    }

    /// Draw into a spare whose starting revision is known only if its prior
    /// submission was acknowledged. A missing hint requires a full rebuild.
    /// Returned damage is relative to the last acknowledged publication.
    /// Success returns the new revision label with its acknowledged damage.
    #[allow(dead_code)] // Used by the opted-in Paint transport.
    pub(crate) fn publish_shared(
        &self,
        direct: bool,
        draw: impl FnOnce(&mut [u32], Option<u64>) -> Result<Option<PixelRect>>,
    ) -> core::result::Result<(u64, Option<PixelRect>), UploadError> {
        self.submit_shared(direct, false, draw)
    }

    /// Qualification sends an invalid rectangle with a real sealed grant.
    #[allow(dead_code)]
    pub(crate) fn probe_rejected_shared(
        &self,
        direct: bool,
        draw: impl FnOnce(&mut [u32], Option<u64>),
    ) -> core::result::Result<(u64, Option<PixelRect>), UploadError> {
        self.submit_shared(direct, true, |pixels, starting| {
            draw(pixels, starting);
            Ok(None)
        })
    }

    fn submit_shared(
        &self,
        direct: bool,
        malformed: bool,
        draw: impl FnOnce(&mut [u32], Option<u64>) -> Result<Option<PixelRect>>,
    ) -> core::result::Result<(u64, Option<PixelRect>), UploadError> {
        if !self.shared {
            return Err(UploadError::Local(-95));
        }
        let configure = self.configure.get().ok_or(UploadError::Local(-22))?;
        let (width, height) = (configure.width as usize, configure.height as usize);
        let count = width.checked_mul(height).ok_or(UploadError::Local(-22))?;
        let length = count
            .checked_mul(4)
            .and_then(|n| n.checked_next_multiple_of(4096))
            .ok_or(UploadError::Local(-22))?;
        let mut spares = self
            .spares
            .try_borrow_mut()
            .map_err(|_| UploadError::Local(-16))?;
        for spare in &mut *spares {
            if spare.as_ref().is_some_and(|s| s.configure != configure) {
                *spare = None;
            }
        }
        let revision = self.next_shared_revision.get();
        self.next_shared_revision
            .set(revision.checked_add(1).ok_or(UploadError::Local(-75))?);
        let mut chosen = None;
        for (slot, spare) in spares.iter_mut().enumerate() {
            if spare.is_none() {
                let producer =
                    Handle::new(p::surface_create(length as u64)).map_err(UploadError::Local)?;
                *spare = Some(Spare {
                    producer,
                    configure,
                    published_revision: None,
                    length,
                });
            }
            let spare = spare.as_mut().unwrap();
            let producer = spare.producer.0;
            // SAFETY: the kernel grants one writable mapping; the local spare
            // remains borrowed through draw, seal and publication.
            match status(unsafe { p::surface_write(producer) }) {
                Ok(address) => {
                    // A new writer invalidates the old label, even if the
                    // request is subsequently cancelled or rejected.
                    chosen = Some((slot, producer, address, spare.published_revision.take()));
                    break;
                }
                Err(-16) => {}
                Err(error) => return Err(UploadError::Local(error)),
            }
        }
        let (slot, producer, address, starting_revision) = chosen.ok_or(UploadError::Local(-16))?;
        let writable = Mapping {
            ptr: core::ptr::NonNull::new(address as *mut u8).ok_or(UploadError::Local(-5))?,
            size: length,
        };
        let mut acquire = [0; HEADER + 8];
        acquire[..HEADER].copy_from_slice(&header(SURFACE_ACQUIRE, configure.serial, slot as u64));
        acquire[HEADER..].copy_from_slice(&revision.to_le_bytes());
        self.upload_request(SURFACE_ACQUIRE, &acquire)?;
        let result = if self.configure.get() != Some(configure) {
            Err(UploadError::Rejected(STALE_CONFIGURE))
        } else {
            // SAFETY: this mapping is exclusively writable and lives until draw returns.
            let pixels =
                unsafe { core::slice::from_raw_parts_mut(writable.ptr.as_ptr().cast(), count) };
            draw(pixels, starting_revision)
                .map_err(UploadError::Local)
                .and_then(|damage| {
                    if damage.is_some_and(|r| !r.fits(width, height)) {
                        return Err(UploadError::Local(-22));
                    }
                    // Only the installed diagnostic selects its blue test dot.
                    let test_stroke = revocation_probe::ENABLED
                        && width > 158
                        && pixels.get(226 * width + 158) == Some(&0x001765c2);
                    let probe = revocation_probe::start(address, test_stroke);
                    // SAFETY: draw and its mutable slice have ended. Seal transfers
                    // the mapping to the kernel, which waits for writer retirement.
                    let grant = Handle::new(unsafe { p::surface_seal(producer, address) })
                        .map_err(UploadError::Local)?;
                    revocation_probe::finish(address, probe);
                    Ok((grant, damage))
                })
        };
        let (grant, damage) = match result {
            Ok(publication) => {
                // Kernel seal already retired the writable mapping.
                core::mem::forget(writable);
                publication
            }
            Err(error) => {
                drop(writable);
                self.upload_request(SURFACE_CANCEL, &header(SURFACE_CANCEL, 0, 0))?;
                return Err(error);
            }
        };
        let (position, extent) = damage.map_or((0, 0), |r| {
            (
                Configure::extent(r.x as u32, r.y as u32),
                Configure::extent(r.width as u32, r.height as u32),
            )
        });
        let (position, extent) = if malformed {
            (u32::MAX as u64, Configure::extent(1, 1))
        } else {
            (position, extent)
        };
        let mut packet = [0; HEADER + 32];
        packet[..HEADER].copy_from_slice(&header(SURFACE_COMMIT, position, extent));
        for (word, value) in packet[HEADER..].as_chunks_mut::<8>().0.iter_mut().zip([
            configure.serial,
            slot as u64,
            revision,
            u64::from(direct),
        ]) {
            *word = value.to_le_bytes();
        }
        self.upload_attached(
            SURFACE_COMMIT,
            &packet,
            Some(&p::Attachment {
                handle: grant.0,
                rights: p::SURFACE_READ,
            }),
        )?;
        spares[slot].as_mut().unwrap().published_revision = Some(revision);
        Ok((revision, damage))
    }

    #[allow(dead_code)] // Paint consumes the detailed publication outcome.
    pub(crate) fn present(
        &self,
        width: usize,
        height: usize,
        pixel: impl FnMut(usize) -> u32,
    ) -> Result<()> {
        self.publish_image(width, height, pixel)
            .map_err(UploadError::errno)
    }

    pub(crate) fn publish_image(
        &self,
        width: usize,
        height: usize,
        pixel: impl FnMut(usize) -> u32,
    ) -> UploadResult {
        let count = width.checked_mul(height).ok_or(UploadError::Local(-22))?;
        self.upload(BEGIN, width as u64, height as u64, count, pixel)
    }

    #[allow(dead_code)]
    pub(crate) fn patch(&self, rect: PixelRect, pixel: impl FnMut(usize) -> u32) -> Result<()> {
        self.publish_patch(rect, pixel).map_err(UploadError::errno)
    }

    /// Publish tightly packed BGRX pixels for a rectangle of the current base.
    /// After transport loss the caller must retire the connection before
    /// attempting a full publication on a replacement.
    #[allow(dead_code)]
    pub(crate) fn publish_patch(
        &self,
        rect: PixelRect,
        pixel: impl FnMut(usize) -> u32,
    ) -> UploadResult {
        let bound = u32::MAX as usize;
        if !rect.fits(bound, bound) {
            return Err(UploadError::Local(-22));
        }
        let count = rect
            .width
            .checked_mul(rect.height)
            .ok_or(UploadError::Local(-22))?;
        self.upload(
            BEGIN_PATCH,
            rect.x as u64 | ((rect.y as u64) << 32),
            rect.width as u64 | ((rect.height as u64) << 32),
            count,
            pixel,
        )
    }

    #[allow(dead_code)] // Only the Paint qualification explicitly sends invalid geometry.
    pub(crate) fn probe_malformed_patch(&self) -> UploadResult {
        let op = if self.configure.get().is_some() {
            PATCH_COMMIT_SERIAL
        } else {
            PATCH_COMMIT
        };
        let mut packet = [0; HEADER + 8];
        let start = self.upload_header(&mut packet, op, 0, 1 << 32 | 1, self.configure.get());
        self.upload_request(op, &packet[..start])
    }

    #[allow(dead_code)] // Installed negotiated copied rejection control.
    pub(crate) fn probe_invalid_configured_rect(&self) -> UploadResult {
        let op = BEGIN_PATCH_SERIAL;
        let mut packet = [0; HEADER + 8];
        let start = self.upload_header(
            &mut packet,
            op,
            u32::MAX as u64,
            Configure::extent(1, 1),
            self.configure.get(),
        );
        self.upload_request(op, &packet[..start])
    }

    fn upload_header(
        &self,
        message: &mut [u8],
        operation: u64,
        a: u64,
        b: u64,
        configure: Option<Configure>,
    ) -> usize {
        message[..HEADER].copy_from_slice(&header(operation, a, b));
        if let Some(configure) = configure {
            message[HEADER..HEADER + 8].copy_from_slice(&configure.serial.to_le_bytes());
            HEADER + 8
        } else {
            HEADER
        }
    }

    fn upload(
        &self,
        begin: u64,
        a: u64,
        b: u64,
        pixels: usize,
        mut pixel: impl FnMut(usize) -> u32,
    ) -> UploadResult {
        let updates = self.updates.as_ref().ok_or(UploadError::Local(-5))?.0;
        let end = pixels.checked_mul(4).ok_or(UploadError::Local(-22))?;
        let mut regular = [0; PACKET];
        let bulk = self
            .bulk
            .as_ref()
            .map(RefCell::try_borrow_mut)
            .transpose()
            .map_err(|_| UploadError::Local(-16))?;
        let message = if let Some(ref storage) = bulk {
            // SAFETY: the mutable borrow exclusively owns the packet for the upload.
            unsafe { core::slice::from_raw_parts_mut(storage.ptr.as_ptr(), BULK_PACKET) }
        } else {
            &mut regular[..]
        };
        let limit = message.len() - HEADER;
        fn fill(bytes: &mut [u8], offset: usize, pixel: &mut impl FnMut(usize) -> u32) {
            for (i, word) in bytes.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                word.copy_from_slice(&pixel(offset / 4 + i).to_le_bytes());
            }
        }
        let configure = self.configure.get();
        let serial_bytes = if configure.is_some() { 8 } else { 0 };
        let ready_by = p::monotonic_time().saturating_add(START_DEADLINE);
        if bulk.is_some() && begin == BEGIN_PATCH && end <= limit - serial_bytes {
            let op = if configure.is_some() {
                PATCH_COMMIT_SERIAL
            } else {
                PATCH_COMMIT
            };
            let start = self.upload_header(message, op, a, b, configure);
            fill(&mut message[start..start + end], 0, &mut pixel);
            self.copied_to_packet(end);
            loop {
                match self.upload_request(op, &message[..start + end]) {
                    Err(UploadError::Rejected(-11)) if p::monotonic_time() < ready_by => {
                        sleep(TICK).map_err(UploadError::Local)?
                    }
                    result => return result,
                }
            }
        }
        let begin = match (begin, configure) {
            (BEGIN, Some(_)) => BEGIN_SERIAL,
            (BEGIN_PATCH, Some(_)) => BEGIN_PATCH_SERIAL,
            _ => begin,
        };
        let begin_bytes = self.upload_header(message, begin, a, b, configure);
        loop {
            match self.upload_request(begin, &message[..begin_bytes]) {
                Err(UploadError::Rejected(-11)) if p::monotonic_time() < ready_by => {
                    sleep(TICK).map_err(UploadError::Local)?
                }
                result => {
                    result?;
                    break;
                }
            }
        }
        for (packet, offset) in (0..end).step_by(limit).enumerate() {
            let count = (end - offset).min(limit);
            let ack = bulk.is_some()
                && ((packet + 1).is_multiple_of(UPDATE_SLOTS as usize) || offset + count == end);
            let op = if ack { DATA_ACK } else { DATA };
            message[..HEADER].copy_from_slice(&header(op, offset as u64, 0));
            fill(&mut message[HEADER..HEADER + count], offset, &mut pixel);
            self.copied_to_packet(count);
            if ack {
                self.upload_request(op, &message[..HEADER + count])?;
            } else {
                let deadline = p::monotonic_time().saturating_add(REPLY_DEADLINE);
                send_until(updates, &message[..HEADER + count], None, deadline)
                    .map_err(UploadError::StagingLost)?;
            }
        }
        self.upload_request(COMMIT, &header(COMMIT, 0, 0))
    }
    #[allow(dead_code)] // Callers without application artwork can omit it.
    pub(crate) fn open(&self, title: &[u8]) -> Result<()> {
        self.open_with_icon(title, &[])
    }

    pub(crate) fn open_with_icon(&self, title: &[u8], png: &[u8]) -> Result<()> {
        self.open_at_extent(title, png, 0)
    }

    #[allow(dead_code)] // Paint opts in to serial-aware presentation.
    pub(crate) fn open_configured(
        &self,
        title: &[u8],
        png: &[u8],
        size: (usize, usize),
    ) -> Result<()> {
        let width = u32::try_from(size.0).map_err(|_| -22)?;
        let height = u32::try_from(size.1).map_err(|_| -22)?;
        self.open_at_extent(title, png, Configure::extent(width, height))?;
        self.configure.get().ok_or(-5)?;
        Ok(())
    }

    #[allow(dead_code)] // The application binds its authoritative pixels to this serial.
    pub(crate) fn configure_serial(&self) -> Option<u64> {
        self.configure.get().map(|configure| configure.serial)
    }

    fn open_at_extent(&self, title: &[u8], png: &[u8], extent: u64) -> Result<()> {
        if title.is_empty()
            || title.len() > WINDOW_TITLE_MAX
            || png.len() > PACKET - HEADER - title.len()
        {
            return Err(-22);
        }
        let mut packet = [0; PACKET];
        let title_length = if png.is_empty() {
            0
        } else {
            title.len() as u64
        };
        packet[..HEADER].copy_from_slice(&header(WINDOW_OPEN, title_length, extent));
        let end_title = HEADER + title.len();
        let end = end_title + png.len();
        packet[HEADER..end_title].copy_from_slice(title);
        packet[end_title..end].copy_from_slice(png);
        self.request_bytes(WINDOW_OPEN, &packet[..end])
    }

    /// Replace this window’s taskbar actions, or clear with an empty slice.
    /// During the round trip accept only events for the new revision. Local
    /// validation and explicit server rejections leave the old binding intact.
    #[allow(dead_code)]
    pub(crate) fn set_task_actions(&self, items: &[(u64, &str)]) -> Result<()> {
        let mut actions = task_actions::Actions::default();
        for &(id, label) in items {
            actions.add(id, label.as_bytes())?;
        }
        let previous = self.action_revision.get();
        let revision = previous.checked_add(1).ok_or(-75)?;
        let mut packet = [0; HEADER + task_actions::MAX_BYTES];
        packet[..HEADER].copy_from_slice(&header(WINDOW_SET_ACTIONS, revision, 0));
        let end = HEADER + actions.encode(&mut packet[HEADER..]);
        self.action_revision.set(revision);
        if let Err(error) = self.request_bytes(WINDOW_SET_ACTIONS, &packet[..end]) {
            self.action_revision.set(previous);
            return Err(error);
        }
        Ok(())
    }

    #[allow(dead_code)] // Only clients with dynamic titles need this request.
    pub(crate) fn set_title(&self, title: &[u8]) -> Result<()> {
        let mut packet = [0; HEADER + WINDOW_TITLE_MAX];
        packet[..HEADER].copy_from_slice(&header(WINDOW_SET_TITLE, 0, 0));
        packet
            .get_mut(HEADER..HEADER + title.len())
            .ok_or(-22)?
            .copy_from_slice(title);
        self.request_bytes(WINDOW_SET_TITLE, &packet[..HEADER + title.len()])
    }

    /// Register a visible in-client menu for outside-click dismissal.
    #[allow(dead_code)] // Used by clients with a shared application menu.
    pub(crate) fn set_menu_state(&self, open: bool) -> Result<()> {
        self.request(WINDOW_MENU_STATE, u64::from(open), 0)
    }

    #[cfg(not(m17_test))]
    pub(crate) fn keepalive(&self, now: u64) -> Result<()> {
        let updates = self.updates.as_ref().ok_or(-5)?.0;
        send_until(
            updates,
            &header(HEARTBEAT, 0, 0),
            None,
            now.saturating_add(REPLY_DEADLINE),
        )
    }

    #[cfg(not(m17_test))]
    #[allow(dead_code)] // Live-clock windows also poll their own deadline.
    pub(crate) fn wait_event(&self) -> Result<()> {
        self.with_event_packet(|message| {
            TIMER.arm(self.reply.0)?;
            let (n, _) = receive(self.reply.0, message, false)?;
            TIMER.accept()?;
            self.accept_event(&message[..n])
        })
    }

    #[allow(dead_code)] // Terminal services a parent and owned dialog together.
    #[cfg(not(m17_test))]
    pub(crate) fn poll_event(&self) -> Result<bool> {
        self.with_event_packet(|message| match try_receive(self.reply.0, message, true) {
            Ok((n, _)) => self.accept_event(&message[..n]).map(|()| true),
            Err(-11) => Ok(false),
            Err(error) => Err(error),
        })
    }

    #[cfg(not(m17_test))]
    fn accept_event(&self, message: &[u8]) -> Result<()> {
        match decode(message) {
            Some((HEARTBEAT, 0, 0)) => Ok(()),
            Some((op, a, b)) => self.dispatch_event(op, a, b, &message[HEADER..]),
            None => Err(-5),
        }
    }
}

impl<E: WindowEvents> Drop for Client<E> {
    fn drop(&mut self) {
        // The lock synchronizes with any outstanding watchdog shutdown before
        // these owned handles close. The closed reply FIFO can still hold grants.
        TIMER.retire();
        shutdown(self.reply.0);
        if let Some(updates) = &self.updates {
            shutdown(updates.0);
        }
        self.with_event_packet(|message| {
            while let Ok((n, handle)) = receive(self.reply.0, message, true) {
                if let Some(handle) = handle
                    && matches!(decode(&message[..n]), Some((REPLY, 0, CONNECT)))
                {
                    shutdown(handle.0);
                }
            }
        });
    }
}
