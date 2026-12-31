//! Copied-frame graphics leases. The open owns a lease identity, the adapter
//! worker owns controlq and DMA, and the mailbox admits one operation at a time.
//! Admission may sleep across user copy and completion; the IRQ lock never
//! spans allocation, VM access, transport work or a park.
use crate::{
    arch, clock, device, filesystem, framebuffer,
    fs_ref::{Pending, Retire, Strong},
    heap::Segmented,
    pci::{Function, Region},
    process,
    sync::Lock,
    task::{self, Task, WakeBatch},
    vfs::{AccessContext, Sleeping},
    virtio_gpu::{Image, Port},
};
use core::{
    ptr,
    sync::atomic::{AtomicPtr, AtomicU64, Ordering},
};
use gultall_core::Error;

pub const INFO: u64 = 0x300;
pub const ACQUIRE: u64 = 0x301;
pub const PRESENT: u64 = 0x302;
pub const RELEASE: u64 = 0x303;
pub const PRESENT_REGION: u64 = 0x304;
pub const PANEL_BRIGHTNESS: u64 = 0x305;
pub const PANEL_LID_LOCK: u64 = 0x306;
#[cfg(feature = "m44b-panel-tests")]
pub const TEST_PANEL_LID: u64 = 0x3f0;

#[derive(Clone, Copy, Debug)]
pub struct Mode {
    pub scanout: u32,
    pub width: u32,
    pub height: u32,
    pub stride: u64,
    pub bytes: usize,
}
impl Mode {
    pub fn new(scanout: u32, width: u32, height: u32) -> Option<Self> {
        let stride = u64::from(width) * 4;
        let bytes = usize::try_from(stride.checked_mul(u64::from(height))?).ok()?;
        (bytes != 0 && bytes <= isize::MAX as usize).then_some(Self {
            scanout,
            width,
            height,
            stride,
            bytes,
        })
    }
    pub fn rect(self) -> [u32; 4] {
        [0, 0, self.width, self.height]
    }
}

/// An in-bounds subrectangle of a tightly packed BGRX mode.
#[derive(Clone, Copy)]
pub struct Damage {
    pub rect: [u32; 4],
    stride: usize,
}

impl Damage {
    pub fn new(mode: Mode, rect: [u32; 4]) -> Option<Self> {
        let [x, y, w, h] = rect;
        (w != 0 && h != 0 && x.checked_add(w)? <= mode.width && y.checked_add(h)? <= mode.height)
            .then_some(Self {
                rect,
                stride: mode.stride as usize,
            })
    }

    pub fn offset(self) -> usize {
        self.rect[1] as usize * self.stride + self.rect[0] as usize * 4
    }

    pub fn end(self) -> usize {
        self.offset() + (self.rect[3] as usize - 1) * self.stride + self.rect[2] as usize * 4
    }

    /// Intersect a segment of the backing chain with the selected pixel rows.
    pub fn spans(self, offset: usize, len: usize) -> impl Iterator<Item = core::ops::Range<usize>> {
        let first = self.offset();
        let start = offset.saturating_sub(first) / self.stride;
        (start..self.rect[3] as usize)
            .map(move |row| first + row * self.stride)
            .take_while(move |&left| left < offset + len)
            .filter_map(move |left| {
                let from = left.saturating_sub(offset);
                let to = (left + self.rect[2] as usize * 4)
                    .saturating_sub(offset)
                    .min(len);
                (from < to).then_some(from..to)
            })
    }
}

static ROUTES: [AtomicPtr<Adapter>; 256] = [const { AtomicPtr::new(ptr::null_mut()) }; 256];

struct Virtio {
    function: Function,
    config: Region,
    msix: Region,
    queue_size: u16,
    deadline: process::TaskDeadline,
}

pub struct Adapter {
    virtio: Option<Virtio>,
    startup: Sleeping<Option<Port>>,
    admission: Sleeping<()>,
    state: Lock<State>,
}
struct State {
    worker: *mut Task,
    worker_waiting: bool,
    vector: usize,
    caller: *mut Task,
    owner: *mut Task,
    pending: Option<Job>,
    working: bool,
    abandoned: bool,
    result: Option<Result<(), i64>>,
    online: bool,
    dirty: bool,
    mode: Option<Mode>,
    generation: u64,
    next_id: u64,
    slot: Slot,
}
// SAFETY: task pointers are pinned by the permanent worker or a continuation
// registered in the mailbox. Every access is under the adapter's state lock.
unsafe impl Send for State {}

enum Slot {
    Free,
    Active(u64, Strong<Staging>),
    Retiring(u64),
}
impl Slot {
    fn id(&self) -> Option<u64> {
        match self {
            Self::Free => None,
            Self::Active(id, _) | Self::Retiring(id) => Some(*id),
        }
    }
}
struct Staging(Sleeping<Segmented>);
impl Retire for Staging {
    fn retire(&mut self, _: &mut Pending) {}
}
struct Lease {
    id: u64,
    mode: Mode,
    generation: u64,
    stage: Strong<Staging>,
    image: Option<Image>,
}
#[derive(Clone, Copy)]
pub enum Submission {
    Acquire(u64),
    Present { id: u64, generation: u64 },
}

enum Job {
    Acquire(Lease),
    Present(u64, u64, Option<Damage>),
    Release(u64),
}
impl Retire for Adapter {
    fn retire(&mut self, _: &mut Pending) {}
}
pub struct Open {
    adapter: Option<Strong<Adapter>>,
    id: AtomicU64,
}
impl Open {
    pub fn new(adapter: Strong<Adapter>) -> Self {
        Self {
            adapter: Some(adapter),
            id: AtomicU64::new(0),
        }
    }
    fn adapter(&self) -> &Adapter {
        self.adapter.as_ref().unwrap()
    }
}
impl Retire for Open {
    fn retire(&mut self, pending: &mut Pending) {
        let id = *self.id.get_mut();
        self.adapter().retire_id(id);
        pending.release(self.adapter.take());
    }
}

fn fs_error(error: crate::vfs::FsError) -> Error {
    if error == crate::vfs::FsError::NoMemory {
        Error::Exhausted
    } else {
        Error::Invalid
    }
}

pub fn activate_firmware() {
    let result = framebuffer::desktop_mode()
        .ok_or(Error::Unsupported)
        .and_then(|mode| register(b"graphics-firmware", None, None, Some(mode)));
    if let Err(error) = result {
        crate::klog::public!("GRAPHICS firmware omitted: {:?}", error);
    }
}

pub fn activate(function: Function, port: Port) -> Result<(), Error> {
    #[cfg(feature = "graphics-tests")]
    crate::graphics_tests::bootstrap_failure(6)?;
    let deadline = process::TaskDeadline::new()?;
    #[cfg(feature = "graphics-tests")]
    crate::graphics_tests::bootstrap_failure(7)?;
    let virtio = Virtio {
        function,
        config: port.pci.config,
        msix: port.pci.msix,
        queue_size: port.queue_size(),
        deadline,
    };
    let mut name = *b"graphics-000000";
    for (i, digit) in name[9..].iter_mut().rev().enumerate() {
        *digit = b"0123456789abcdef"[((function.0 >> (i * 4)) & 15) as usize];
    }
    register(&name, Some(virtio), Some(port), None)
}

fn register(
    name: &[u8],
    virtio: Option<Virtio>,
    port: Option<Port>,
    mode: Option<Mode>,
) -> Result<(), Error> {
    let adapter = Strong::new(Adapter {
        virtio,
        startup: Sleeping::new(port),
        admission: Sleeping::new(()),
        state: Lock::new(State {
            worker: ptr::null_mut(),
            worker_waiting: false,
            caller: ptr::null_mut(),
            owner: ptr::null_mut(),
            pending: None,
            working: false,
            vector: 0,
            abandoned: false,
            result: None,
            online: true,
            dirty: mode.is_none(),
            mode,
            generation: 1,
            next_id: 1,
            slot: Slot::Free,
        }),
    })?;
    let ctx = filesystem::context()?;
    let parent = ctx
        .namespace
        .resolve(&AccessContext::Kernel, &ctx.snapshot(), b"/dev")
        .map_err(fs_error)?;
    #[cfg(feature = "graphics-tests")]
    crate::graphics_tests::bootstrap_failure(8)?;
    let node = device::Device::graphics(adapter.clone()).map_err(fs_error)?;
    let pointer = (&*adapter as *const Adapter).cast_mut();
    #[cfg(feature = "graphics-tests")]
    crate::graphics_tests::bootstrap_failure(9)?;
    let worker =
        task::construct_worker_with_argument(worker_entry as *const () as u64, pointer as u64)?;
    let registration = (|| {
        #[cfg(feature = "graphics-tests")]
        crate::graphics_tests::bootstrap_failure(10)?;
        ctx.namespace
            .register(&parent, name, node)
            .map_err(fs_error)?;
        adapter.state.lock().worker = worker;
        let Some(virtio) = &adapter.virtio else {
            return Ok(());
        };
        let prep = (|| {
            #[cfg(feature = "graphics-tests")]
            crate::graphics_tests::bootstrap_failure(11)?;
            adapter.startup.cleanup().as_ref().unwrap().configure()?;
            #[cfg(feature = "graphics-tests")]
            crate::graphics_tests::bootstrap_failure(12)?;
            crate::virtio_pci::Vector::reserve()
        })();
        let vector = match prep {
            Ok(vector) => vector,
            Err(error) => {
                ctx.namespace.unregister(&parent, name).map_err(fs_error)?;
                return Err(error);
            }
        };
        let vector = vector.publish();
        adapter.state.lock().vector = vector;
        ROUTES[vector].store(pointer, Ordering::Release);
        adapter
            .startup
            .cleanup()
            .as_ref()
            .unwrap()
            .enable(virtio.function, vector);
        Ok(())
    })();
    if let Err(error) = registration {
        // SAFETY: the private worker has never run or been published.
        unsafe { task::discard(worker) };
        return Err(error);
    }
    // The route and worker each refer to boot-owned backing.
    core::mem::forget(adapter);
    // SAFETY: fully initialized permanent worker, now owned by the scheduler.
    unsafe { task::publish_worker(worker) };
    crate::klog::public!(
        "GRAPHICS registered /dev/{}",
        core::str::from_utf8(name).unwrap()
    );
    Ok(())
}

pub fn interrupt(vector: usize) -> bool {
    let adapter = ROUTES[vector].load(Ordering::Acquire);
    if adapter.is_null() {
        return false;
    }
    // SAFETY: route was release-published and its adapter remains boot-owned.
    let adapter = unsafe { &*adapter };
    let mut wakes = WakeBatch::new();
    let s = adapter.state.lock();
    crate::virtio_pci::queue_interrupt_mask(adapter.virtio.as_ref().unwrap().msix, vector, true);
    s.wake_worker(&mut wakes);
    drop(s);
    wakes.publish();
    true
}

impl State {
    fn wake_worker(&self, wakes: &mut WakeBatch) {
        if self.worker_waiting {
            wakes.wake(self.worker);
        }
    }
    fn wake_caller(&self, wakes: &mut WakeBatch) {
        if !self.caller.is_null() {
            wakes.wake(self.caller);
        }
    }
    fn owner_live(&self) -> bool {
        // SAFETY: the request owner clears this pointer under the same short
        // lock before leaving its syscall. It is never retained by the worker.
        !self.owner.is_null() && live(unsafe { &*self.owner })
    }
    fn retire(&mut self, id: u64) -> bool {
        if matches!(self.slot, Slot::Active(current, _) if current == id) {
            // The worker owns a second staging reference until cleanup.
            self.slot = Slot::Retiring(id);
            true
        } else {
            false
        }
    }
}

impl Adapter {
    fn retire_id(&self, id: u64) {
        let flags = arch::disable();
        let mut wakes = WakeBatch::new();
        let mut s = self.state.lock();
        if s.retire(id) {
            s.wake_worker(&mut wakes);
        }
        drop(s);
        wakes.publish();
        arch::restore(flags);
    }

    fn display_changed(&self) -> bool {
        let Some(virtio) = &self.virtio else {
            return false;
        };
        #[cfg(feature = "graphics-tests")]
        if crate::graphics_tests::display_changed(virtio.function.0) {
            return true;
        }
        Port::changed(virtio.config)
    }

    #[cfg(feature = "graphics-tests")]
    pub fn fixture_fault(&self) -> u64 {
        crate::graphics_tests::fault(self.virtio.as_ref().unwrap().function.0)
    }

    #[cfg(feature = "graphics-tests")]
    pub fn fixture_present_submitted(&self) {
        crate::graphics_tests::present_submitted(self.virtio.as_ref().unwrap().function.0);
    }

    fn changed(&self, s: &mut State) {
        if s.online && !s.dirty && self.display_changed() {
            s.dirty = true;
            if let Some(generation) = s.generation.checked_add(1) {
                s.generation = generation;
            } else {
                s.online = false;
            }
            s.mode = None;
            if let Some(id) = s.slot.id() {
                s.retire(id);
            }
        }
    }

    /// A single worker waits for device progress. Deadline registration uses
    /// boot-funded storage. Interrupt and deadline wakes can race harmlessly.
    pub fn wait_device(&self, ns: u64, ready: impl Fn() -> bool) -> Result<(), i64> {
        let deadline = clock::monotonic_ns()
            .map_err(|_| -5)?
            .checked_add(ns)
            .ok_or(-5)?;
        let virtio = self.virtio.as_ref().unwrap();
        virtio.deadline.wait(deadline, || {
            loop {
                let flags = arch::disable();
                let mut s = self.state.lock();
                self.changed(&mut s);
                if s.online {
                    crate::virtio_pci::queue_interrupt_mask(virtio.msix, s.vector, false);
                }
                if ready() {
                    drop(s);
                    arch::restore(flags);
                    return Ok(());
                }
                let mut wakes = WakeBatch::new();
                let me = task::current();
                task::prepare_park(me);
                s.worker_waiting = true;
                if clock::monotonic_ns().is_ok_and(|now| now < deadline) {
                    drop(s);
                    task::park(flags);
                    self.state.lock().worker_waiting = false;
                } else {
                    s.worker_waiting = false;
                    wakes.wake(me);
                    drop(s);
                    wakes.publish();
                    task::park(flags);
                    return if ready() { Ok(()) } else { Err(-110) };
                }
            }
        })
    }

    fn finish(&self, result: Result<(), i64>) {
        let flags = arch::disable();
        let mut wakes = WakeBatch::new();
        let mut s = self.state.lock();
        if s.working && !s.abandoned {
            s.result = Some(result);
        }
        s.working = false;
        s.wake_caller(&mut wakes);
        drop(s);
        wakes.publish();
        arch::restore(flags);
    }

    fn wait_idle(&self, t: &Task) -> Result<(), i64> {
        loop {
            let flags = arch::disable();
            let mut s = self.state.lock();
            if !s.working || !live(t) {
                let result = if live(t) { Ok(()) } else { Err(-125) };
                drop(s);
                arch::restore(flags);
                return result;
            }
            let me = task::current();
            task::prepare_park(me);
            s.caller = me;
            drop(s);
            task::park(flags);
            self.state.lock().caller = ptr::null_mut();
        }
    }

    /// Caller owns admission; after cancellation the worker retains the job
    /// and every DMA reference. A subsequent caller waits for the slot to drain.
    fn submit(&self, t: &Task, job: Job, acquire_id: Option<u64>) -> Result<(), i64> {
        let flags = arch::disable();
        let mut s = self.state.lock();
        let mut wakes = WakeBatch::new();
        if !live(t) {
            drop(s);
            arch::restore(flags);
            return Err(-125);
        }
        if !s.online {
            drop(s);
            arch::restore(flags);
            return Err(-19);
        }
        assert!(!s.working && s.result.is_none());
        s.working = true;
        s.owner = task::current();
        s.abandoned = false;
        s.pending = Some(job);
        s.wake_worker(&mut wakes);
        drop(s);
        wakes.publish();
        arch::restore(flags);

        loop {
            let flags = arch::disable();
            let mut s = self.state.lock();
            if !live(t) {
                s.abandoned = true;
                s.owner = ptr::null_mut();
                s.result = None;
                let mut wakes = WakeBatch::new();
                if let Some(id) = acquire_id
                    && s.retire(id)
                {
                    s.wake_worker(&mut wakes);
                }
                drop(s);
                wakes.publish();
                arch::restore(flags);
                return Err(-125);
            }
            if let Some(result) = s.result.take() {
                s.owner = ptr::null_mut();
                drop(s);
                arch::restore(flags);
                return result;
            }
            let me = task::current();
            task::prepare_park(me);
            s.caller = me;
            drop(s);
            task::park(flags);
            self.state.lock().caller = ptr::null_mut();
        }
    }

    fn mode(&self, s: &mut State) -> Result<(Mode, u64), i64> {
        self.changed(s);
        if !s.online {
            return Err(-19);
        }
        Ok((s.mode.ok_or(if s.dirty { -11 } else { -19 })?, s.generation))
    }
}

fn live(t: &Task) -> bool {
    !t.space.terminating.load(Ordering::Acquire) && task::grant(ptr::from_ref(t).cast_mut(), || {})
}

impl Open {
    pub fn ioctl(&self, t: &Task, op: u64, arg: u64) -> Result<u64, i64> {
        let a = self.adapter();
        #[cfg(feature = "m44b-panel-tests")]
        if op == TEST_PANEL_LID {
            if a.virtio.is_some() {
                return Err(-19);
            }
            if arg > 1 {
                return Err(-22);
            }
            return crate::panel_backlight::test_lid(arg == 1);
        }
        if matches!(op, PANEL_BRIGHTNESS | PANEL_LID_LOCK) {
            if a.virtio.is_some() {
                return Err(-19);
            }
            if !live(t) {
                return Err(-125);
            }
            // Keep the lease active through the short PWM operation. The
            // ACPI worker takes only the panel lock and cannot invert this order.
            let s = a.state.lock();
            let id = self.id.load(Ordering::Relaxed);
            if !matches!(s.slot, Slot::Active(current, _) if current == id) {
                return Err(-13);
            }
            return match op {
                PANEL_BRIGHTNESS => crate::panel_backlight::select(arg),
                PANEL_LID_LOCK if arg <= 1 => crate::panel_backlight::arm(arg == 1),
                _ => Err(-22),
            };
        }
        if op == INFO {
            header::<2>(t, arg, 72)?;
            let words = {
                let mut s = a.state.lock();
                a.changed(&mut s);
                let mode = s.mode;
                [
                    72,
                    1,
                    s.generation,
                    u64::from(s.online && mode.is_some()),
                    mode.map_or(0, |m| u64::from(m.width)),
                    mode.map_or(0, |m| u64::from(m.height)),
                    mode.map_or(0, |m| m.stride),
                    mode.map_or(0, |m| m.bytes as u64),
                    1, // native format code for little-endian B,G,R,X
                ]
            };
            let vm = t.space.resident().map_err(|_| -125)?;
            vm.writable(arg, 72).map_err(|_| -14)?;
            if !live(t) {
                return Err(-125);
            }
            // SAFETY: initialized u64 words, no padding, native little endian.
            let bytes = unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), 72) };
            vm.write(arg, bytes).expect("validated graphics output");
            return Ok(0);
        }

        let present = match op {
            PRESENT => Some((header::<6>(t, arg, 48)?, None)),
            PRESENT_REGION => {
                let d = header::<8>(t, arg, 64)?;
                Some((
                    d[..6].try_into().unwrap(),
                    Some([
                        d[6] as u32,
                        (d[6] >> 32) as u32,
                        d[7] as u32,
                        (d[7] >> 32) as u32,
                    ]),
                ))
            }
            ACQUIRE | RELEASE if arg != 0 => return Err(-22),
            ACQUIRE | RELEASE => None,
            _ => return Err(-25),
        };
        if let Some((d, _)) = present
            && d[5] != 0
        {
            return Err(-22);
        }
        if op == ACQUIRE {
            let s = a.state.lock();
            if !s.online {
                return Err(-19);
            }
            if s.slot.id().is_some() {
                return Err(-16);
            }
        }
        let _admission = a.admission.lock().map_err(|_| -125)?;
        a.wait_idle(t)?;
        let id = self.id.load(Ordering::Relaxed);
        match op {
            ACQUIRE => {
                let (mode, generation, id) = {
                    let mut s = a.state.lock();
                    if !s.online {
                        return Err(-19);
                    }
                    if s.slot.id().is_some() {
                        return Err(-16);
                    }
                    let (mode, generation) = a.mode(&mut s)?;
                    let id = s.next_id;
                    s.next_id = id.checked_add(1).ok_or(-75)?;
                    (mode, generation, id)
                };
                let staging = Segmented::new(mode.bytes).map_err(|_| -12)?;
                let stage = Strong::new(Staging(Sleeping::new(staging))).map_err(|_| -12)?;
                let image = a
                    .virtio
                    .as_ref()
                    .map(|v| Image::new(mode, v.queue_size))
                    .transpose()?;
                a.submit(
                    t,
                    Job::Acquire(Lease {
                        id,
                        mode,
                        generation,
                        stage,
                        image,
                    }),
                    Some(id),
                )?;
                self.id.store(id, Ordering::Relaxed);
            }
            PRESENT | PRESENT_REGION => {
                let (d, rect) = present.unwrap();
                let (stage, damage) = {
                    let mut s = a.state.lock();
                    a.changed(&mut s);
                    if !s.online {
                        return Err(-19);
                    }
                    if d[2] != s.generation {
                        return Err(-11);
                    }
                    let (mode, _) = a.mode(&mut s)?;
                    if d[4] != mode.bytes as u64 {
                        return Err(-22);
                    }
                    let Slot::Active(current, stage) = &s.slot else {
                        return Err(-13);
                    };
                    if id != *current {
                        return Err(-13);
                    }
                    let damage = rect
                        .map(|rect| Damage::new(mode, rect).ok_or(-22))
                        .transpose()?;
                    (stage.clone(), damage)
                };
                // The user's address is the descriptor's pixel pointer, separate
                // from its exact byte count. No VM guard reaches the worker.
                {
                    let mut staging = stage.0.lock().map_err(|_| -125)?;
                    gultall_core::user_range(d[3], d[4]).map_err(|_| -14)?;
                    let vm = t.space.resident().map_err(|_| -125)?;
                    #[cfg(feature = "graphics-tests")]
                    crate::graphics_tests::pause(crate::graphics_tests::COPY);
                    let mut offset = 0;
                    for segment in staging.segments_mut() {
                        if let Some(damage) = damage {
                            if offset >= damage.end() {
                                break;
                            }
                            for span in damage.spans(offset, segment.len()) {
                                vm.read(d[3] + (offset + span.start) as u64, &mut segment[span])
                                    .map_err(|_| -14)?;
                            }
                        } else {
                            vm.read(d[3] + offset as u64, segment).map_err(|_| -14)?;
                        }
                        offset += segment.len();
                    }
                }
                a.submit(t, Job::Present(id, d[2], damage), None)?;
            }
            RELEASE => {
                let owns_slot = {
                    let s = a.state.lock();
                    s.online && s.slot.id() == Some(id)
                };
                if owns_slot {
                    a.submit(t, Job::Release(id), None)?;
                }
                self.id.store(0, Ordering::Relaxed);
            }
            _ => unreachable!(),
        }
        Ok(0)
    }
}

fn header<const N: usize>(t: &Task, arg: u64, size: u64) -> Result<[u64; N], i64> {
    let mut d = [0u64; N];
    // SAFETY: integer descriptor storage accepts all bit patterns. The active
    // syscall pins the caller and the existing user-copy path bounds the range.
    unsafe {
        let bytes = core::slice::from_raw_parts_mut(d.as_mut_ptr().cast(), N * 8);
        t.space
            .copy_user(arg, bytes)
            .map_err(|e| if e == Error::Exhausted { -12 } else { -14 })?;
    }
    if d[0] != size {
        return Err(-22);
    }
    if d[1] != 1 {
        return Err(-95);
    }
    Ok(d)
}

extern "C" fn worker_entry(adapter: *const Adapter) -> ! {
    // SAFETY: startup argument identifies the published boot-owned adapter.
    let adapter = unsafe { &*adapter };
    let mut port = adapter.startup.cleanup().take();
    let mut lease = None;
    let mut first_separate_present = port.is_some();
    let failure = loop {
        match adapter.next(port.as_ref()) {
            Work::Job(job) => {
                let first_present = first_separate_present && matches!(job, Job::Present(..));
                let result = adapter.execute(port.as_mut(), &mut lease, job);
                if let Err(error @ (-5 | -19 | -110)) = result {
                    break error;
                }
                adapter.finish(result);
                if first_present && result.is_ok() {
                    first_separate_present = false;
                    framebuffer::separate_graphics_presented();
                }
            }
            Work::Retire => {
                if let Err(error) = adapter.release(port.as_mut(), &mut lease) {
                    break error;
                }
            }
            Work::Query => {
                #[cfg(feature = "graphics-tests")]
                crate::graphics_tests::ack_display(adapter.virtio.as_ref().unwrap().function.0);
                match port.as_mut().unwrap().query(adapter) {
                    Ok(mode) => {
                        let mut s = adapter.state.lock();
                        if !adapter.display_changed() {
                            s.mode = mode;
                            s.dirty = false;
                        }
                    }
                    Err(error) => break error,
                }
            }
            Work::Failed => break -19,
        }
    };
    if let Some(port) = port {
        adapter.fail(failure, port, lease);
    } else {
        {
            let mut s = adapter.state.lock();
            s.online = false;
            s.mode = None;
            s.slot = Slot::Free;
        }
        framebuffer::desktop_end();
        crate::panel_backlight::retire_display();
        adapter.finish(Err(failure));
    }
    loop {
        let flags = arch::disable();
        let _state = adapter.state.lock();
        task::prepare_park(task::current());
        drop(_state);
        task::park(flags);
    }
}

enum Work {
    Job(Job),
    Query,
    Retire,
    Failed,
}

impl Adapter {
    fn next(&self, port: Option<&Port>) -> Work {
        loop {
            let flags = arch::disable();
            let mut s = self.state.lock();
            if let Some(virtio) = &self.virtio
                && s.online
            {
                crate::virtio_pci::queue_interrupt_mask(virtio.msix, s.vector, false);
            }
            self.changed(&mut s);
            let work = if !s.online || port.is_some_and(|p| !p.healthy()) {
                Some(Work::Failed)
            } else if let Some(job) = s.pending.take() {
                Some(Work::Job(job))
            } else if matches!(s.slot, Slot::Retiring(_)) {
                Some(Work::Retire)
            } else if s.dirty {
                Some(Work::Query)
            } else {
                None
            };
            if let Some(work) = work {
                drop(s);
                arch::restore(flags);
                return work;
            }
            task::prepare_park(task::current());
            s.worker_waiting = true;
            drop(s);
            task::park(flags);
            self.state.lock().worker_waiting = false;
        }
    }

    fn check(&self, s: &mut State, check: Submission) -> Result<(), i64> {
        self.changed(s);
        if !s.online {
            return Err(-19);
        }
        let generation = match check {
            Submission::Acquire(generation) | Submission::Present { generation, .. } => generation,
        };
        if s.dirty || s.generation != generation {
            return Err(-11);
        }
        if s.abandoned || s.owner.is_null() {
            return Err(-125);
        }
        match (check, &s.slot) {
            (Submission::Acquire(_), Slot::Free) => Ok(()),
            (Submission::Present { id, .. }, Slot::Active(current, _)) if id == *current => Ok(()),
            (Submission::Acquire(_), _) => Err(-16),
            (Submission::Present { .. }, _) => Err(-13),
        }
    }

    /// Atomically order first device-visible publication against retirement and
    /// cancellation. The closure only advances avail.idx and rings the doorbell.
    pub fn publish(&self, check: Option<Submission>, ring: impl FnOnce()) -> Result<(), i64> {
        if let Some(check) = check {
            let mut s = self.state.lock();
            self.check(&mut s, check)?;
            // SAFETY: check() excludes a missing owner; it remains pinned by
            // the submitting syscall until the owner clears it under this lock.
            if unsafe { &*s.owner }
                .space
                .terminating
                .load(Ordering::Acquire)
                || !task::grant(s.owner, ring)
            {
                return Err(-125);
            }
        } else {
            ring();
        }
        Ok(())
    }

    fn execute(
        &self,
        mut port: Option<&mut Port>,
        lease: &mut Option<Lease>,
        job: Job,
    ) -> Result<(), i64> {
        match job {
            Job::Acquire(prepared) => {
                framebuffer::wait_for_boot_input();
                let l = lease.insert(prepared);
                let result = if let Some(port) = port.as_deref_mut() {
                    port.create(self, l.mode, l.image.as_ref().unwrap(), l.generation)
                } else {
                    self.publish(Some(Submission::Acquire(l.generation)), || {})
                        .and_then(|()| framebuffer::desktop_begin(l.mode))
                };
                if let Err(error) = result {
                    if matches!(error, -11 | -16 | -125) {
                        // Only the CREATE publication gate can return these
                        // errors, so no command touched the prepared backing.
                        drop(lease.take());
                    }
                    return Err(error);
                }
                let result = {
                    let mut s = self.state.lock();
                    self.changed(&mut s);
                    if !s.online {
                        Err(-19)
                    } else if s.dirty || l.generation != s.generation {
                        Err(-11)
                    } else if !s.owner_live() {
                        Err(-125)
                    } else {
                        s.slot = Slot::Active(l.id, l.stage.clone());
                        return Ok(());
                    }
                };
                self.state.lock().slot = Slot::Retiring(l.id);
                self.release(port, lease)?;
                result
            }
            Job::Present(id, generation, damage) => {
                let check = Submission::Present { id, generation };
                self.check(&mut self.state.lock(), check)?;
                let l = lease.as_mut().expect("active lease has backing");
                if let Some(port) = port {
                    {
                        let stage = l.stage.0.cleanup();
                        l.image.as_mut().unwrap().copy(&stage, damage);
                    }
                    port.upload(self, l.mode, Some(check), damage)?;
                    port.flush(self, l.mode, check, damage)?;
                } else {
                    self.publish(Some(check), || {})?;
                    let stage = l.stage.0.cleanup();
                    let mut offset = 0;
                    for segment in stage.segments() {
                        if let Some(damage) = damage {
                            if offset >= damage.end() {
                                break;
                            }
                            for span in damage.spans(offset, segment.len()) {
                                framebuffer::desktop_write(
                                    l.mode,
                                    offset + span.start,
                                    &segment[span],
                                );
                            }
                        } else {
                            framebuffer::desktop_write(l.mode, offset, segment);
                        }
                        offset += segment.len();
                    }
                }
                self.check(&mut self.state.lock(), check)
            }
            Job::Release(id) => {
                let mut s = self.state.lock();
                if s.slot.id() != Some(id) {
                    return Ok(());
                }
                s.retire(id);
                drop(s);
                self.release(port, lease)
            }
        }
    }

    fn release(&self, port: Option<&mut Port>, lease: &mut Option<Lease>) -> Result<(), i64> {
        #[cfg(feature = "graphics-tests")]
        crate::graphics_tests::pause(crate::graphics_tests::RETIRE);
        let l = lease.as_ref().expect("retiring lease has backing");
        if let Some(port) = port {
            port.release(self, l.mode)?;
        } else {
            framebuffer::desktop_end();
            crate::panel_backlight::retire_display();
        }
        drop(lease.take());
        self.state.lock().slot = Slot::Free;
        Ok(())
    }

    fn fail(&self, failure: i64, port: Port, lease: Option<Lease>) {
        let (pending, vector) = {
            let mut s = self.state.lock();
            s.online = false;
            s.mode = None;
            if let Some(id) = s.slot.id() {
                s.retire(id);
            }
            (s.pending.take(), s.vector)
        };
        self.finish(Err(failure));
        // Pending acquisition allocations were never submitted to hardware.
        drop(pending);
        let function = self.virtio.as_ref().unwrap().function;
        let quiesced = port.reset(function, self, vector);
        let image = lease.and_then(|lease| lease.image);
        let retained = if quiesced {
            0
        } else {
            let bytes = 4 * 4096 + image.as_ref().map_or(0, Image::retained_bytes);
            core::mem::forget(image);
            core::mem::forget(port);
            bytes
        };
        self.state.lock().slot = Slot::Free;
        crate::klog::public!(
            "GRAPHICS PCI={:06x} offline reason={} quiesced={} DMA-retained-bytes={}",
            function.0,
            failure,
            quiesced,
            retained
        );
    }
}
