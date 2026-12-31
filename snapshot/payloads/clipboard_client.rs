//! Asynchronous clipboard actions on a managed desktop connection. Exchanges
//! have independent bounded queues, deadlines and request identities.
#![allow(dead_code)]
use crate::{clipboard_wire as wire, desktop::*, storage::Buffer};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use gultall_syscall as p;

pub(crate) const COMPLETED: u64 = u64::MAX - 8;
const POLL: u64 = 1_000_000;
const WATCH_POLL: u64 = 2_000_000;
pub(crate) const UNCERTAIN: i64 = -115;

pub(crate) struct Selection {
    pub(crate) entry: u64,
    pub(crate) revision: u64,
    pub(crate) mime: &'static [u8],
    pub(crate) data: Buffer<u8>,
}

pub(crate) enum Action {
    Publish(Buffer<u8>),
    Encode {
        width: u32,
        height: u32,
        pixels: Buffer<u8>,
        encode: fn(u32, u32, &[u8]) -> Result<Buffer<u8>>,
    },
    Fetch(&'static [&'static [u8]]),
    FetchText(usize),
    HasText(usize),
    TerminalFetch {
        allow_once: bool,
    },
    Deliver {
        host: u64,
        transfer: u64,
        text: Buffer<u8>,
    },
    Clear,
    History {
        previous: u64,
    },
    Preview {
        entry: u64,
        revision: u64,
        mime: &'static [u8],
        bytes: usize,
        decode: fn(Buffer<u8>) -> Result<Preview>,
    },
    DropEntry(u64),
    Resize(u64),
    GetCount,
    GetBreaks,
    SetBreaks(bool),
    Claim {
        entry: u64,
        revision: u64,
    },
}

pub(crate) struct Metadata {
    pub(crate) mime: Buffer<u8>,
    pub(crate) bytes: usize,
}

pub(crate) struct Entry {
    pub(crate) id: u64,
    pub(crate) parts: Buffer<Metadata>,
}

pub(crate) struct History {
    pub(crate) revision: u64,
    pub(crate) count: u64,
    pub(crate) entries: Buffer<Entry>,
}

pub(crate) enum Response {
    Committed,
    Selected(Selection),
    TerminalText(Buffer<u8>, bool),
    History(History),
    HasText(bool),
    Breaks(bool),
    Count(u64),
    Preview(Preview),
    Unchanged,
}

pub(crate) enum Preview {
    Text(Buffer<u8>),
    Image {
        size: (usize, usize),
        pixels: Buffer<u32>,
    },
}

pub(crate) fn append_representation(item: &mut Buffer<u8>, mime: &[u8], data: &[u8]) -> Result<()> {
    item.append(&(mime.len() as u64).to_le_bytes())?;
    item.append(&(data.len() as u64).to_le_bytes())?;
    item.append(mime)?;
    item.append(data)
}

struct Watch {
    replies: AtomicU64,
    done: AtomicBool,
    expired: AtomicBool,
    failed: AtomicBool,
}

impl Watch {
    const fn new() -> Self {
        Self {
            replies: AtomicU64::new(0),
            done: AtomicBool::new(false),
            expired: AtomicBool::new(false),
            failed: AtomicBool::new(false),
        }
    }
}

struct WatchGuard<'a> {
    replies: Handle,
    watchdog: Handle,
    watch: &'a Watch,
}

impl<'a> WatchGuard<'a> {
    fn start(work: *const Work, watch: &'a Watch, replies: Handle) -> Result<Self> {
        watch.replies.store(replies.0, Ordering::Release);
        watch.done.store(false, Ordering::Release);
        watch.expired.store(false, Ordering::Release);
        watch.failed.store(false, Ordering::Release);
        match thread_with_stack(clipboard_watch_entry, work as u64, 16 * 1024) {
            Ok(watchdog) => Ok(Self {
                replies,
                watchdog,
                watch,
            }),
            Err(error) => {
                shutdown(replies.0);
                Err(error)
            }
        }
    }
}

impl Drop for WatchGuard<'_> {
    fn drop(&mut self) {
        self.watch.done.store(true, Ordering::Release);
        if join(&self.watchdog).is_err() {
            p::exit_status(1);
        }
        shutdown(self.replies.0);
    }
}

struct Exchange<'a> {
    requests: Handle,
    guard: WatchGuard<'a>,
    data: Mapping,
    id: u64,
    deadline: u64,
    canceled: &'a AtomicBool,
}

impl Drop for Exchange<'_> {
    fn drop(&mut self) {
        shutdown(self.requests.0);
        shutdown(self.guard.replies.0);
    }
}

fn check(deadline: u64, canceled: &AtomicBool) -> Result<()> {
    if canceled.load(Ordering::Acquire) {
        Err(-125)
    } else if p::monotonic_time() >= deadline {
        Err(-110)
    } else {
        Ok(())
    }
}

fn transmit(
    endpoint: u64,
    message: &[u8],
    attachment: Option<&p::Attachment>,
    deadline: u64,
    canceled: &AtomicBool,
) -> Result<()> {
    loop {
        check(deadline, canceled)?;
        match send(endpoint, message, attachment) {
            Err(-11) => sleep(POLL)?,
            result => return result,
        }
    }
}

fn next(
    guard: &WatchGuard<'_>,
    message: &mut [u8],
    attachment: bool,
    deadline: u64,
    canceled: &AtomicBool,
) -> Result<(usize, Option<Handle>)> {
    check(deadline, canceled)?;
    if guard.watch.failed.load(Ordering::Acquire) {
        return Err(-5);
    }
    match receive(guard.replies.0, message, attachment) {
        Ok(result) => {
            check(deadline, canceled)?;
            Ok(result)
        }
        Err(error) => {
            if canceled.load(Ordering::Acquire) {
                Err(-125)
            } else if guard.watch.expired.load(Ordering::Acquire) || p::monotonic_time() >= deadline
            {
                Err(-110)
            } else if guard.watch.failed.load(Ordering::Acquire) {
                Err(-5)
            } else {
                Err(error)
            }
        }
    }
}

impl<'a> Exchange<'a> {
    fn connect(
        work: *const Work,
        watch: &'a Watch,
        managed: u64,
        deadline: u64,
        canceled: &'a AtomicBool,
    ) -> Result<Self> {
        let replies = endpoint(1, wire::PACKET, 1)?;
        let guard = WatchGuard::start(work, watch, replies)?;
        let attach = p::Attachment {
            handle: guard.replies.0,
            rights: p::SEND | p::SHUTDOWN,
        };
        transmit(
            managed,
            &header(wire::CONNECT, wire::PACKET as u64, 0),
            Some(&attach),
            deadline,
            canceled,
        )?;
        let mut packet = [0; HEADER];
        let (len, requests) = next(&guard, &mut packet, true, deadline, canceled)?;
        let Some((REPLY, result, wire::CONNECT)) = decode(&packet[..len]) else {
            if let Some(requests) = requests {
                shutdown(requests.0);
            }
            return Err(-74);
        };
        status(result as i64)?;
        let requests = requests.ok_or(-74)?;
        let data = match Mapping::new(wire::PACKET) {
            Ok(mapping) => mapping,
            Err(error) => {
                shutdown(requests.0);
                return Err(error);
            }
        };
        Ok(Self {
            requests,
            guard,
            data,
            id: 0,
            deadline,
            canceled,
        })
    }

    fn call(&mut self, op: u64, argument: u64, data: &[u8], may_publish: bool) -> Result<&[u8]> {
        let len = HEADER
            .checked_add(data.len())
            .filter(|&sz| sz <= wire::PACKET)
            .ok_or(-90)?;
        self.id = self.id.checked_add(1).ok_or(-75)?;
        // SAFETY: this exchange exclusively owns a packet-sized resident buffer.
        let packet =
            unsafe { core::slice::from_raw_parts_mut(self.data.ptr.as_ptr(), wire::PACKET) };
        packet[..HEADER].copy_from_slice(&header(op, self.id, argument));
        packet[HEADER..len].copy_from_slice(data);
        transmit(
            self.requests.0,
            &packet[..len],
            None,
            self.deadline,
            self.canceled,
        )?;
        let receive_error = |error| if may_publish { UNCERTAIN } else { error };
        let (len, attachment) =
            next(&self.guard, packet, true, self.deadline, self.canceled).map_err(receive_error)?;
        let (id, code, reserved) = decode(&packet[..len]).ok_or_else(|| receive_error(-74))?;
        if attachment.is_some() || id != self.id || reserved != 0 {
            return Err(receive_error(-74));
        }
        status(code as i64)?;
        Ok(&packet[HEADER..len])
    }

    fn publish(&mut self, item: &[u8]) -> Result<Response> {
        if !wire::valid_item(item) {
            return Err(-22);
        }
        self.call(wire::BEGIN, item.len() as u64, &[], false)?;
        let mut offset = 0;
        for chunk in item.chunks(wire::PACKET - HEADER) {
            self.call(wire::APPEND, offset, chunk, false)?;
            offset += chunk.len() as u64;
        }
        let reply = self.call(wire::COMMIT, 0, &[], true)?;
        if reply.len() != 8 || wire::word(reply, 0) == Some(0) {
            return Err(UNCERTAIN);
        }
        Ok(Response::Committed)
    }

    fn terminal_text(&mut self, allow_once: bool) -> Result<Response> {
        let allow_breaks = self.line_breaks()? || allow_once;
        let Response::Selected(selection) = self.fetch(&[wire::TEXT])? else {
            return Err(-74);
        };
        let text = core::str::from_utf8(&selection.data).map_err(|_| -84)?;
        for scalar in text.chars() {
            match scalar {
                '\r' | '\n' | '\u{85}' | '\u{2028}' | '\u{2029}' => {
                    if !allow_breaks {
                        return Err(-1);
                    }
                }
                other if other.is_control() => return Err(-84),
                _ => {}
            }
        }
        check(self.deadline, self.canceled)?;
        Ok(Response::TerminalText(selection.data, allow_breaks))
    }

    fn line_breaks(&mut self) -> Result<bool> {
        let settings = self.call(wire::SETTINGS, 0, &[], false)?;
        match wire::word(settings, 2) {
            Some(0) => Ok(false),
            Some(1) => Ok(true),
            _ => Err(-74),
        }
    }

    fn history(&mut self, previous: u64) -> Result<Response> {
        let overview = self.call(wire::LIST, u64::MAX, &[0; 16], false)?;
        let revision = wire::word(overview, 0).ok_or(-74)?;
        if revision == previous {
            return Ok(Response::Unchanged);
        }
        let len = usize::try_from(wire::word(overview, 1).ok_or(-74)?).map_err(|_| -75)?;
        let count = wire::word(overview, 2).ok_or(-74)?;
        let mut entries = Buffer::new();
        entries.reserve(len)?;
        for index in 0..len {
            let mut parts = Buffer::new();
            let mut id = None;
            let mut at = 0u64;
            loop {
                let mut request = [0; 16];
                wire::put(&mut request, 0, revision);
                wire::put(&mut request, 1, at);
                let page = self.call(wire::LIST, index as u64, &request, false)?;
                let next_at = wire::word(page, 5).ok_or(-74)?;
                let entry = wire::word(page, 4).filter(|&n| n != 0).ok_or(-74)?;
                if wire::word(page, 0) != Some(revision) || id.is_some_and(|id| id != entry) {
                    return Err(-74);
                }
                id = Some(entry);
                let mut rest = &page[48..];
                while !rest.is_empty() {
                    let size = usize::try_from(wire::word(rest, 0).ok_or(-74)?).map_err(|_| -75)?;
                    let bytes =
                        usize::try_from(wire::word(rest, 1).ok_or(-74)?).map_err(|_| -75)?;
                    let (mime, after) = rest[16..].split_at_checked(size).ok_or(-74)?;
                    rest = after;
                    let mut raw = Buffer::new();
                    raw.append(mime)?;
                    parts.reserve_additional(1)?;
                    parts.push(Metadata { mime: raw, bytes });
                }
                if next_at == 0 {
                    entries.push(Entry { id: entry, parts });
                    break;
                }
                if next_at <= at || next_at != parts.len() as u64 {
                    return Err(-74);
                }
                at = next_at;
            }
        }
        Ok(Response::History(History {
            revision,
            count,
            entries,
        }))
    }

    fn fetch(&mut self, accepted: &'static [&'static [u8]]) -> Result<Response> {
        self.fetch_limited(accepted, usize::MAX)
    }

    fn fetch_limited(
        &mut self,
        accepted: &'static [&'static [u8]],
        limit: usize,
    ) -> Result<Response> {
        let mut names = Buffer::new();
        for name in accepted {
            names.append(name)?;
            names.append(&[0])?;
        }
        let query = self.call(wire::QUERY, 0, &names, false)?;
        let entry = wire::word(query, 0)
            .filter(|&value| value != 0)
            .ok_or(-74)?;
        let revision = wire::word(query, 1)
            .filter(|&value| value != 0)
            .ok_or(-74)?;
        let len = usize::try_from(wire::word(query, 2).ok_or(-74)?).map_err(|_| -75)?;
        if len > limit {
            return Err(-36);
        }
        let mime = accepted
            .iter()
            .copied()
            .find(|mime| *mime == &query[24..])
            .ok_or(-74)?;
        let data = self.read(entry, revision, mime, len)?;
        Ok(Response::Selected(Selection {
            entry,
            revision,
            mime,
            data,
        }))
    }

    fn read(&mut self, entry: u64, revision: u64, mime: &[u8], len: usize) -> Result<Buffer<u8>> {
        let mut request = Buffer::new();
        request.append(&revision.to_le_bytes())?;
        request.append(&[0; 8])?;
        request.append(mime)?;
        let mut data = Buffer::new();
        data.reserve(len)?;
        while data.len() < len {
            let offset = data.len() as u64;
            wire::put(&mut request, 1, offset);
            let reply = self.call(wire::READ, entry, &request, false)?;
            let count = wire::word(reply, 2).ok_or(-74)?;
            if wire::word(reply, 0) != Some(revision)
                || wire::word(reply, 1) != Some(offset)
                || count != (reply.len() - 24) as u64
                || count == 0
                || count > (len - data.len()) as u64
            {
                return Err(-74);
            }
            data.append(&reply[24..])?;
        }
        Ok(data)
    }
}

struct Work {
    canceled: AtomicBool,
    done: AtomicBool,
    watch: Watch,
    request_endpoint: u64,
    local_events: u64,
    deadline: u64,
    // Only the worker accesses these fields until it publishes done. The
    // window waits for thread completion before taking the result.
    action: Option<Action>,
    result: Option<Result<Response>>,
}

pub(crate) struct Job {
    mapping: Mapping,
    worker: Option<Handle>,
    delivery: Option<(u64, u64)>,
}

impl Job {
    pub(crate) fn start(managed: u64, local_events: u64, action: Action) -> Result<Self> {
        let delivery = match &action {
            Action::Deliver { host, transfer, .. } => Some((*host, *transfer)),
            _ => None,
        };
        let mapping = Mapping::new(size_of::<Work>())?;
        let ptr = mapping.ptr.cast::<Work>().as_ptr();
        // SAFETY: the private mapping is aligned and sized for one Work.
        unsafe {
            ptr.write(Work {
                canceled: AtomicBool::new(false),
                done: AtomicBool::new(false),
                watch: Watch::new(),
                request_endpoint: managed,
                local_events,
                deadline: p::monotonic_time().saturating_add(START_DEADLINE),
                action: Some(action),
                result: None,
            });
        }
        match thread_with_stack(clipboard_entry, ptr as u64, 32 * 1024) {
            Ok(worker) => Ok(Self {
                mapping,
                worker: Some(worker),
                delivery,
            }),
            Err(error) => {
                // SAFETY: thread creation failed and Work remains exclusive.
                unsafe { ptr.drop_in_place() };
                Err(error)
            }
        }
    }

    pub(crate) fn ready(&self) -> bool {
        // SAFETY: Work remains live while this Job owns the worker and
        // mapping. Only this atomic field is borrowed pre-join.
        unsafe { &*core::ptr::addr_of!((*self.mapping.ptr.cast::<Work>().as_ptr()).done) }
            .load(Ordering::Acquire)
    }

    pub(crate) fn cancel(&self) {
        // SAFETY: This atomic exists until after both owners quiesce.
        unsafe { &*core::ptr::addr_of!((*self.mapping.ptr.cast::<Work>().as_ptr()).canceled) }
            .store(true, Ordering::Release);
    }

    pub(crate) fn finish(mut self) -> Result<Response> {
        if join(self.worker.as_ref().unwrap()).is_err() {
            p::exit_status(1);
        }
        self.worker = None;
        self.delivery = None;
        // SAFETY: the worker is joined and this Job now owns the result.
        unsafe { (*self.mapping.ptr.cast::<Work>().as_ptr()).result.take() }.ok_or(-5)?
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
        if let Some((host, transfer)) = self.delivery {
            let _ = p::console_host_paste_abort(host, transfer);
        }
        if let Some(worker) = &self.worker
            && join(worker).is_err()
        {
            p::exit_status(1);
        }
        // SAFETY: the worker no longer uses the mapping, and Job owns Work.
        unsafe { self.mapping.ptr.cast::<Work>().as_ptr().drop_in_place() };
    }
}

entry!(clipboard_watch_entry, clipboard_watch);
extern "C" fn clipboard_watch(argument: u64) -> ! {
    let work = argument as *const Work;
    // SAFETY: WatchGuard keeps Work and the reply handle live until this
    // thread is joined, and only reads shared fields through atomics.
    let (deadline, canceled, watch) = unsafe {
        (
            (*work).deadline,
            &*core::ptr::addr_of!((*work).canceled),
            &*core::ptr::addr_of!((*work).watch),
        )
    };
    let replies = watch.replies.load(Ordering::Acquire);
    loop {
        if watch.done.load(Ordering::Acquire) {
            thread_exit();
        }
        if canceled.load(Ordering::Acquire) {
            shutdown(replies);
            thread_exit();
        }
        let now = p::monotonic_time();
        if now >= deadline {
            watch.expired.store(true, Ordering::Release);
            shutdown(replies);
            thread_exit();
        }
        let until = deadline.min(now.saturating_add(WATCH_POLL));
        if sleep_until(until).is_err() {
            watch.failed.store(true, Ordering::Release);
            shutdown(replies);
            thread_exit();
        }
    }
}

entry!(clipboard_entry, clipboard_worker);
extern "C" fn clipboard_worker(argument: u64) -> ! {
    let work = argument as *mut Work;
    // SAFETY: Job keeps Work alive until join. The worker exclusively owns
    // action and result and reads shared flags through atomic references.
    let (managed, local, deadline, canceled, watch, action) = unsafe {
        (
            (*work).request_endpoint,
            (*work).local_events,
            (*work).deadline,
            &*core::ptr::addr_of!((*work).canceled),
            &*core::ptr::addr_of!((*work).watch),
            (*work).action.take().unwrap(),
        )
    };
    let outcome = if let Action::Deliver {
        host,
        transfer,
        text,
    } = action
    {
        let result = deliver(host, transfer, &text);
        if result.is_err() {
            let _ = p::console_host_paste_abort(host, transfer);
        }
        result.map(|()| Response::Committed)
    } else {
        Exchange::connect(work, watch, managed, deadline, canceled).and_then(|mut exchange| {
            match action {
                Action::Publish(item) => exchange.publish(&item),
                Action::Encode {
                    width,
                    height,
                    pixels,
                    encode,
                } => exchange.publish(&encode(width, height, &pixels)?),
                Action::Fetch(types) => exchange.fetch(types),
                Action::FetchText(limit) => exchange.fetch_limited(&[wire::TEXT], limit),
                Action::HasText(limit) => {
                    let query = exchange.call(wire::QUERY, 0, b"text/plain;charset=utf-8\0", false);
                    match query {
                        Ok(bytes) => {
                            let len = wire::word(bytes, 2).ok_or(-74)?;
                            Ok(Response::HasText(len != 0 && len <= limit as u64))
                        }
                        Err(-61 | -95) => Ok(Response::HasText(false)),
                        Err(error) => Err(error),
                    }
                }
                Action::TerminalFetch { allow_once } => exchange.terminal_text(allow_once),
                Action::History { previous } => exchange.history(previous),
                Action::Preview {
                    entry,
                    revision,
                    mime,
                    bytes,
                    decode,
                } => exchange
                    .read(entry, revision, mime, bytes)
                    .and_then(decode)
                    .map(Response::Preview),
                Action::DropEntry(id) => exchange
                    .call(wire::DROP, id, &[], false)
                    .map(|_| Response::Committed),
                Action::Resize(count) => exchange
                    .call(wire::RESIZE, count, &[], false)
                    .map(|_| Response::Committed),
                Action::GetCount => exchange
                    .call(wire::SETTINGS, 0, &[], false)
                    .and_then(|settings| {
                        wire::word(settings, 0)
                            .filter(|&count| count > 0)
                            .ok_or(-74)
                    })
                    .map(Response::Count),
                Action::GetBreaks => exchange.line_breaks().map(Response::Breaks),
                Action::SetBreaks(allow) => exchange
                    .call(wire::SET_BREAKS, u64::from(allow), &[], true)
                    .map(|_| Response::Committed),
                Action::Clear => exchange
                    .call(wire::CLEAR, 0, &[], false)
                    .map(|_| Response::Committed),
                Action::Claim { entry, revision } => exchange
                    .call(wire::CLAIM_MOVE, entry, &revision.to_le_bytes(), true)
                    .map(|_| Response::Committed),
                Action::Deliver { .. } => unreachable!(),
            }
        })
    };
    // SAFETY: this continuation owns the result until publishing completion.
    unsafe {
        (*work).result = Some(outcome);
        (*work).done.store(true, Ordering::Release);
    }
    // A full reply queue already wakes the window loop, which always polls
    // ready before blocking. Waiting here would deadlock an owned dialog.
    let _ = send(local, &header(COMPLETED, 0, 0), None);
    thread_exit()
}

fn deliver(host: u64, transfer: u64, bytes: &[u8]) -> Result<()> {
    let text = core::str::from_utf8(bytes).map_err(|_| -84)?;
    let mut start = 0usize;
    while start < text.len() {
        let mut end = (start + p::CONSOLE_HOST_PASTE_CHUNK_BYTES).min(text.len());
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let chunk = &text[start..end];
        if status(p::console_host_paste_append(
            host,
            transfer,
            start as u64,
            chunk,
        ))? != chunk.len() as u64
        {
            return Err(-5);
        }
        start = end;
    }
    status(p::console_host_paste_finish(host, transfer))?;
    Ok(())
}
