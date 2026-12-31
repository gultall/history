//! Modern virtio-blk, one split queue per function. The permanent disk and IRQ
//! routes outlive callers. Only the submitting thread touches its borrowed slice.
use crate::{
    arch,
    block::{
        WriteError,
        boot_disk::{self, BootError},
    },
    clock,
    fs_ref::{Pending, Retire, Strong},
    heap::Owned,
    memory::dma_page::DmaPage,
    pci::Function,
    process::TaskDeadline,
    sync::Lock,
    task::{self, Task, WakeBatch},
    threads::WaitQueue,
    virtio_pci::{self, Pci},
};
use core::{
    ptr,
    sync::atomic::{AtomicI8, AtomicPtr, Ordering, fence},
};
use gultall_core::{
    Error,
    block::{BlockError, Geometry},
};

const PAGE: usize = 4096;
const DEPTH: usize = PAGE / 16; // One descriptor-table page.
const CONFIG_TIMEOUT: u64 = 500_000_000;
const LATE_IO: u64 = 500_000_000;
const TRANSFER_TIMEOUT: u64 = 2_000_000_000;
const FLUSH_TIMEOUT: u64 = 5_000_000_000;
const FEATURE_READ_ONLY: u32 = 1 << 5;
const FEATURE_FLUSH: u32 = 1 << 9;
const FEATURE_INDIRECT: u32 = 1 << 28;
pub(crate) const READ_BATCH_PAGES: usize = 8;
#[derive(Clone, Copy)]
enum Direction {
    DeviceRead,
    DeviceWrite,
    SharedRing,
}
struct Context {
    function: Function,
}
struct Mapping {
    #[cfg(feature = "block-tests")]
    scenario: Scenario,
    frame: DmaPage,
    address: u64,
    direction: Direction,
    bytes: usize,
}
impl Context {
    fn map(&self, direction: Direction, bytes: usize, alignment: usize) -> Result<Mapping, Error> {
        if bytes == 0 || bytes > PAGE || !alignment.is_power_of_two() || alignment > PAGE {
            return Err(Error::Invalid);
        }
        let frame = DmaPage::alloc()?;
        let address = frame.physical().value();
        debug_assert!(address.is_multiple_of(alignment as u64));
        #[cfg(feature = "block-tests")]
        let scenario = Scenario::for_function(self.function);
        #[cfg(feature = "block-tests")]
        qualification::mapped(scenario);
        Ok(Mapping {
            #[cfg(feature = "block-tests")]
            scenario,
            frame,
            address,
            direction,
            bytes,
        })
    }
}
impl Mapping {
    // The identity backend uses coherent pages. Explicit transfer barriers also
    // order the header, data and status against avail/used ring publication.
    fn to_device(&self) {
        fence(Ordering::Release);
    }
    fn sync_cpu(&self) {
        debug_assert!(!matches!(self.direction, Direction::DeviceRead));
        fence(Ordering::Acquire);
    }
    fn write<T: Copy>(&self, offset: usize, value: T) {
        assert!(offset + size_of::<T>() <= self.bytes && offset.is_multiple_of(align_of::<T>()));
        // SAFETY: private mapped page, aligned bounded field. The caller owns
        // this field at this point in the split-ring protocol.
        unsafe {
            self.frame
                .ptr::<u8>()
                .add(offset)
                .cast::<T>()
                .write_volatile(value);
        }
    }
    fn read<T: Copy>(&self, offset: usize) -> T {
        assert!(offset + size_of::<T>() <= self.bytes && offset.is_multiple_of(align_of::<T>()));
        // SAFETY: bounded aligned field of a pinned coherent device mapping.
        unsafe {
            self.frame
                .ptr::<u8>()
                .add(offset)
                .cast::<T>()
                .read_volatile()
        }
    }
}

struct Rings {
    desc: Mapping,
    avail: Mapping,
    used: Mapping,
}
impl Rings {
    fn configure(&self, common: crate::pci::Region) {
        virtio_pci::enable_mapped_split_queue(
            common,
            [self.desc.address, self.avail.address, self.used.address],
        );
    }
    fn chain(&self, head: usize, r: &Request) {
        if let Some(table) = &r.indirect {
            self.descriptor(head, table.address, table.bytes as u32, 4, 0);
            return;
        }
        self.descriptor(head, r.header.address, 16, 1, (head + 1) as u16);
        let status_index = if let Some(data) = &r.data[0] {
            let flags = match data.direction {
                Direction::DeviceWrite => 3,
                _ => 1,
            };
            self.descriptor(
                head + 1,
                data.address,
                data.bytes as u32,
                flags,
                (head + 2) as u16,
            );
            head + 2
        } else {
            head + 1
        };
        self.descriptor(status_index, r.status.address, 1, 2, 0);
    }

    fn descriptor(&self, i: usize, address: u64, len: u32, flags: u16, next: u16) {
        descriptor(&self.desc, i, address, len, flags, next);
    }
}

fn descriptor(table: &Mapping, i: usize, address: u64, len: u32, flags: u16, next: u16) {
    table.write(i * 16, address);
    table.write(i * 16 + 8, len);
    table.write(i * 16 + 12, flags);
    table.write(i * 16 + 14, next);
}

fn indirect_data_chain(
    table: &Mapping,
    header: &Mapping,
    data: &[Option<Mapping>],
    status: &Mapping,
) {
    descriptor(table, 0, header.address, 16, 1, 1);
    for (i, page) in data.iter().flatten().enumerate() {
        descriptor(
            table,
            i + 1,
            page.address,
            page.bytes as u32,
            1 | (u16::from(matches!(page.direction, Direction::DeviceWrite)) << 1),
            (i + 2) as u16,
        );
    }
    descriptor(table, table.bytes / 16 - 1, status.address, 1, 2, 0);
}

struct Request {
    operation: Operation,
    header: Mapping,
    data: [Option<Mapping>; READ_BATCH_PAGES],
    indirect: Option<Mapping>,
    status: Mapping,
    result: AtomicI8,        // 0 pending, 1 successful, -1 I/O error
    waiter: AtomicPtr<Task>, // Registered and cleared under the disk lock.
}
impl Request {
    fn writable_bytes(&self) -> usize {
        1 + self
            .data
            .iter()
            .flatten()
            .filter_map(|data| {
                matches!(data.direction, Direction::DeviceWrite).then_some(data.bytes)
            })
            .sum::<usize>()
    }
}

#[derive(Clone, Copy, Debug)]
#[repr(u32)]
enum Operation {
    Read = 0,
    Write = 1,
    Flush = 4,
    GetId = 8,
}
impl Operation {
    fn timeout(self) -> u64 {
        match self {
            Self::Read | Self::Write => TRANSFER_TIMEOUT,
            Self::Flush => FLUSH_TIMEOUT,
            Self::GetId => CONFIG_TIMEOUT,
        }
    }
}
impl Retire for Request {
    fn retire(&mut self, _: &mut Pending) {}
}
struct Active {
    request: Strong<Request>,
    started: u64,
    expires: u64,
}
struct State {
    rings: Option<Rings>,
    active: [Option<Active>; DEPTH / 3],
    outstanding: usize,
    avail: u16,
    used: u16,
    config: Config,
    #[cfg(feature = "block-tests")]
    scenario: Scenario,
    #[cfg(feature = "block-tests")]
    last_head: usize,
    online: bool,
    recovering: bool,
    checking: bool,
    dirty: bool,
    worker_waiting: bool,
    worker: *mut Task,
    readers: WaitQueue,
}
// SAFETY: disk lock serializes worker registration and owns the rings and
// in-flight chains. The published worker is permanent.
unsafe impl Send for State {}
impl State {
    /// Called under the disk lock. The returned owner drops outside that lock.
    fn admit_waiters(&mut self, depth: u16, wakes: &mut WakeBatch) {
        if self.online && !self.recovering && !self.checking && !self.dirty {
            for _ in self.outstanding..usize::from(depth) / 3 {
                let task = self.readers.pop();
                if task.is_null() {
                    break;
                }
                wakes.wake(task);
            }
        }
    }
    fn submit(&mut self, depth: u16, slot: usize, request: &Strong<Request>, started: u64) {
        let head = slot * 3;
        let rings = self.rings.as_ref().unwrap();
        rings.chain(head, request);
        rings
            .avail
            .write(4 + usize::from(self.avail % depth) * 2, head as u16);
        request.header.to_device();
        for data in request.data.iter().flatten() {
            data.to_device();
        }
        if let Some(table) = &request.indirect {
            table.to_device();
        }
        request.status.to_device();
        self.avail = self.avail.wrapping_add(1);
        self.active[slot] = Some(Active {
            request: request.clone(),
            started,
            expires: started.saturating_add(request.operation.timeout()),
        });
        self.outstanding += 1;
        rings.avail.write(2, self.avail);
        fence(Ordering::SeqCst);
    }
    fn next_deadline(&self) -> Option<u64> {
        self.active
            .iter()
            .flatten()
            .map(|active| active.expires)
            .min()
    }

    fn complete_or_timeout(
        &mut self,
        depth: u16,
        now: impl FnOnce() -> Result<u64, Error>,
    ) -> Result<Option<Active>, Error> {
        // A delayed worker may find a completed request after its deadline.
        // Validate the used ring before treating the device as unresponsive.
        let done = self.complete(depth)?;
        if done.is_none()
            && let Some(end) = self.next_deadline()
            && now()? >= end
        {
            return Err(Error::Timeout);
        }
        Ok(done)
    }

    fn advance(&self) -> u16 {
        let advance = self
            .rings
            .as_ref()
            .unwrap()
            .used
            .read::<u16>(2)
            .wrapping_sub(self.used);
        #[cfg(feature = "block-tests")]
        let advance = qualification::observed_advance(self, advance);
        advance
    }
    fn complete(&mut self, depth: u16) -> Result<Option<Active>, Error> {
        let rings = self.rings.as_ref().unwrap();
        let advance = self.advance();
        if usize::from(advance) > self.outstanding {
            return Err(Error::Invalid);
        }
        if advance > 0 {
            rings.used.sync_cpu();
            let at = 4 + usize::from(self.used % depth) * 8;
            let head = rings.used.read::<u32>(at) as usize;
            let len = rings.used.read::<u32>(at + 4) as usize;
            #[cfg(feature = "block-tests")]
            let (head, len) = qualification::observed_entry(self, depth, head, len);
            if !head.is_multiple_of(3) || head + 2 >= usize::from(depth) {
                return Err(Error::Invalid);
            }
            let req = &self.active[head / 3]
                .as_ref()
                .ok_or(Error::Invalid)?
                .request;
            #[cfg(feature = "m23-tests")]
            let completion = {
                use crate::m23_tests::{self, Completion};
                let waiter = req.waiter.load(Ordering::Relaxed);
                // SAFETY: the disk lock pins the registered waiter until its
                // continuation can clear the request's waiter pointer.
                let action = unsafe { waiter.as_ref() }
                    .map_or(Completion::Normal, |thread| m23_tests::complete(thread.id));
                if matches!(action, Completion::Hold) {
                    return Ok(None);
                }
                action
            };
            req.status.sync_cpu();
            let expected = req.writable_bytes();
            if len == 0 || len > expected {
                return Err(Error::Invalid);
            }
            let ok = match req.status.read::<u8>(0) {
                0 => len == expected,
                1 | 2 => false,
                _ => return Err(Error::Invalid),
            };
            #[cfg(feature = "m23-tests")]
            let ok = ok && !matches!(completion, crate::m23_tests::Completion::Fail);
            req.result.store(if ok { 1 } else { -1 }, Ordering::Release);
            let done = self.active[head / 3]
                .take()
                .expect("validated active chain");
            self.used = self.used.wrapping_add(1);
            self.outstanding -= 1;
            #[cfg(feature = "block-tests")]
            {
                self.last_head = head;
            }
            return Ok(Some(done));
        }
        Ok(None)
    }
}

pub struct Disk {
    statistics: crate::block::Statistics,
    dma: Context,
    pci: Pci,
    depth: u16,
    notify: u64,
    features: u32,
    expires: u64,
    vector: usize,
    config_vector: Option<usize>,
    state: Lock<State>,
}
static ROUTES: [AtomicPtr<Disk>; 256] = [const { AtomicPtr::new(ptr::null_mut()) }; 256];
static PREPARED: Lock<Option<Owned<Prepared>>> = Lock::new(None);
struct Prepared {
    function: Function,
    pci: Pci,
    next: Option<Owned<Prepared>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Config {
    geometry: Geometry,
    chunk: usize,
    segments: usize,
}

fn config_deadline() -> Result<u64, Error> {
    Ok(clock::monotonic_ns()?.saturating_add(CONFIG_TIMEOUT))
}

fn negotiate(function: Function, pci: &Pci) -> Result<(Context, u32), Error> {
    let c = pci.common;
    c.w8(20, 3);
    let features = virtio_pci::negotiate_direct_dma(function, c, |offered| {
        let features =
            offered & ((1 << 6) | FEATURE_READ_ONLY | FEATURE_FLUSH | FEATURE_INDIRECT | 6);
        if (features & (1 << 6) != 0 && pci.config.len < 24)
            || (features & 4 != 0 && pci.config.len < 16)
            || (features & 2 != 0 && pci.config.len < 12)
        {
            return Err(Error::Invalid);
        }
        Ok(features)
    })?;
    Ok((Context { function }, features))
}

fn configuration(pci: &Pci, features: u32, until: u64) -> Result<Config, Error> {
    loop {
        if clock::monotonic_ns()? >= until {
            return Err(Error::Timeout);
        }
        let gen_before = pci.common.r8(21);
        let capacity = u64::from(pci.config.r32(0)) | u64::from(pci.config.r32(4)) << 32;
        let block = if features & (1 << 6) != 0 {
            pci.config.r32(20)
        } else {
            512
        };
        let max_size = if features & 2 != 0 {
            pci.config.r32(8) as usize
        } else {
            PAGE
        };
        let segments = if features & 4 != 0 {
            pci.config.r32(12)
        } else {
            1
        };
        let stable = gen_before == pci.common.r8(21);
        #[cfg(feature = "block-tests")]
        let stable = stable && !qualification::unstable(pci);
        if stable {
            let g = Geometry::from_sectors(capacity, block).map_err(|_| Error::Invalid)?;
            // Each data descriptor owns one contiguous page.
            if block as usize > PAGE || segments == 0 || max_size < block as usize {
                return Err(Error::Unsupported);
            }
            return Ok(Config {
                geometry: g,
                chunk: PAGE.min(max_size) / block as usize * block as usize,
                segments: if features & FEATURE_INDIRECT != 0 {
                    (segments as usize).min(READ_BATCH_PAGES)
                } else {
                    1
                },
            });
        }
    }
}

pub fn probe(function: Function) -> Result<(), Error> {
    let result = prepare(function);
    match result {
        Ok(()) => boot_disk::prepared(function),
        Err(error) => boot_disk::complete(function, Err(BootError::Device(error))),
    }
    result
}

fn prepare(function: Function) -> Result<(), Error> {
    function.write_word(4, (function.word(4) & !4) | 2);
    let pci = virtio_pci::discover(function, 8)?;
    let mut entry = Owned::new(Prepared {
        function,
        pci,
        next: None,
    })?;
    let mut list = PREPARED.lock();
    entry.next = list.take();
    *list = Some(entry);
    Ok(())
}

fn attach(function: Function, pci: Pci) -> Result<(Owned<Disk>, TaskDeadline), Error> {
    let c = pci.common;
    if !pci.config.base.is_multiple_of(4) {
        return Err(Error::Invalid);
    }
    let expires = config_deadline()?;
    c.w8(20, 0);
    while c.r8(20) != 0 {
        if clock::monotonic_ns()? >= expires {
            return Err(Error::Timeout);
        }
    }
    let (dma, features) = negotiate(function, &pci)?;
    #[cfg(feature = "block-tests")]
    qualification::register_config(function, &pci);
    let config = configuration(&pci, features, expires)?;
    c.w16(22, 0);
    let depth = c.r16(24).min(DEPTH as u16);
    let notify = u64::from(c.r16(30)) * u64::from(pci.notify_multiplier);
    if depth < 4
        || !depth.is_power_of_two()
        || notify + 2 > pci.notify.len
        || !(pci.notify.base + notify).is_multiple_of(2)
    {
        return Err(Error::Unsupported);
    }
    let rings = Rings {
        desc: dma.map(Direction::DeviceRead, usize::from(depth) * 16, 16)?,
        avail: dma.map(Direction::SharedRing, 6 + usize::from(depth) * 2, 2)?,
        used: dma.map(Direction::DeviceWrite, 6 + usize::from(depth) * 8, 4)?,
    };
    let vector = virtio_pci::Vector::reserve()?;
    // A shared MSI-X entry cannot distinguish a queue interrupt from a
    // configuration change. Prefer entry 1 for configuration when the
    // function accepts the mapping and a second vector is available.
    let config_vector = if pci.msix.len >= 32
        && let Ok(v) = virtio_pci::Vector::reserve()
    {
        c.w16(16, 1);
        (c.r16(16) == 1).then_some(v)
    } else {
        None
    };
    let disk = Owned::new(Disk {
        statistics: crate::block::Statistics::new(),
        dma,
        pci,
        depth,
        notify,
        features,
        expires,
        vector: vector.number(),
        config_vector: config_vector.as_ref().map(virtio_pci::Vector::number),
        state: Lock::new(State {
            config,
            #[cfg(feature = "block-tests")]
            scenario: Scenario::for_function(function),
            #[cfg(feature = "block-tests")]
            last_head: 0,
            rings: Some(rings),
            active: core::array::from_fn(|_| None),
            outstanding: 0,
            avail: 0,
            used: 0,
            online: false,
            recovering: false,
            checking: false,
            dirty: true,
            worker_waiting: false,
            worker: ptr::null_mut(),
            readers: WaitQueue::new(),
        }),
    })?;
    let timer = TaskDeadline::new()?;
    disk.start(expires, vector, config_vector)?;
    Ok((disk, timer))
}

#[cfg(not(feature = "qualification"))]
static INITIALIZING: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

#[cfg(not(feature = "qualification"))]
pub(crate) fn wait_initial() -> Result<(), Error> {
    if INITIALIZING.load(Ordering::Acquire) != 0 {
        let timer = TaskDeadline::new()?;
        while INITIALIZING.load(Ordering::Acquire) != 0 {
            timer.park_until(crate::process::now().saturating_add(1_000_000));
        }
    }
    Ok(())
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn disks() -> impl Iterator<Item = (Function, &'static dyn crate::block::Device)> {
    ROUTES.iter().enumerate().filter_map(|(vector, slot)| {
        let ptr = slot.load(Ordering::Acquire);
        // SAFETY: the published route pins its disk until reboot.
        let disk = unsafe { ptr.as_ref() }?;
        if vector != disk.vector {
            return None; // Only the queue route enumerates the disk.
        }
        disk.state
            .lock()
            .online
            .then_some((disk.dma.function, disk as &dyn crate::block::Device))
    })
}

/// Global allocation sweeps wait for the fixture's completion worker to
/// release its request buffers before comparing allocator counters.
#[cfg(feature = "qualification")]
pub(crate) fn qualification_idle() -> bool {
    ROUTES.iter().all(|slot| {
        let disk = slot.load(Ordering::Acquire);
        // SAFETY: a published route pins the disk until reboot.
        unsafe { disk.as_ref() }.is_none_or(|disk| {
            let state = disk.state.lock();
            state.worker_waiting && !state.dirty && state.active.iter().all(Option::is_none)
        })
    })
}

pub fn activate() {
    // Publication here follows filesystem/timer bootstrap. The shared list is
    // used only for startup. Each worker negotiates its own device deadline.
    let mut pending = PREPARED.lock().take();
    while let Some(mut item) = pending {
        pending = item.next.take();
        let worker = || task::construct_worker(worker_entry as *const () as u64);
        #[cfg(feature = "m23-tests")]
        let worker = || crate::m23_tests::worker_allocation(item.function).and_then(|()| worker());
        let worker = match worker() {
            Ok(worker) => worker,
            Err(e) => {
                boot_disk::complete(item.function, Err(BootError::Device(e)));
                crate::klog::event(format_args!("virtio-blk: worker allocation failed {:?}", e));
                continue;
            }
        };
        {
            let mut list = PREPARED.lock();
            item.next = list.take();
            *list = Some(item);
        }
        #[cfg(not(feature = "qualification"))]
        INITIALIZING.fetch_add(1, Ordering::Relaxed);
        // SAFETY: a private Ready worker and one fully prepared PCI function.
        unsafe { task::publish_worker(worker) };
    }
}
impl Disk {
    fn configure_queue(&self) -> Result<(), Error> {
        let c = self.pci.common;
        let config_entry = u16::from(self.config_vector.is_some());
        c.w16(22, 0);
        c.w16(24, self.depth);
        c.w16(26, 0);
        c.w16(16, config_entry);
        if c.r16(26) != 0 || c.r16(16) != config_entry {
            return Err(Error::Unsupported);
        }
        Ok(())
    }

    fn mask_interrupts(&self, masked: bool) {
        if let Some(vector) = self.config_vector {
            crate::system_reports::platform::program_msix_mask(vector, masked, || {
                self.pci.msix.w32(16 + 12, u32::from(masked));
            });
        }
        virtio_pci::queue_interrupt_mask(self.pci.msix, self.vector, masked);
    }

    fn start(
        &self,
        expires: u64,
        vector: virtio_pci::Vector,
        config_vector: Option<virtio_pci::Vector>,
    ) -> Result<(), Error> {
        self.configure_queue()?;
        let c = self.pci.common;
        let msix = self.pci.msix;
        for i in 0..msix.len / 16 {
            msix.w32(i * 16 + 12, 1)
        }
        let config = configuration(&self.pci, self.features, expires)?;
        self.state.lock().config = config;
        #[cfg(feature = "block-tests")]
        qualification::mapped_queue(&self.dma, config);
        let p = ptr::from_ref(self).cast_mut();
        self.state.lock().worker = task::current();
        let f = self.dma.function;
        let apic = arch::by_index(0).apic;
        for (entry, route) in [(0, Some(vector)), (16, config_vector)] {
            let Some(route) = route else { continue };
            let vector = route.publish();
            msix.w32(entry, 0xfee00000 | (apic << 12));
            msix.w32(entry + 4, 0);
            msix.w32(entry + 8, vector as u32);
            crate::system_reports::platform::msix(vector, apic, f.0, "virtio-block");
        }
        let cap = self.pci.msix_cap + 2;
        f.write_word(cap, (f.word(cap) | 0x8000) & !0x4000);
        let state = self.state.lock();
        let rings = state.rings.as_ref().unwrap();
        rings.configure(c);
        drop(state);
        ROUTES[self.vector].store(p, Ordering::Release);
        if let Some(vector) = self.config_vector {
            ROUTES[vector].store(p, Ordering::Release);
        }
        f.write_word(4, f.word(4) | 0x406);
        fence(Ordering::SeqCst);
        c.w8(20, 15);
        #[cfg(feature = "block-tests")]
        let unmask = !self.state.lock().scenario.silent();
        #[cfg(not(feature = "block-tests"))]
        let unmask = true;
        if unmask {
            self.mask_interrupts(false);
        }
        Ok(())
    }

    fn interrupt(&self, vector: usize) {
        let mut wakes = WakeBatch::new();
        let mut s = self.state.lock();
        // Queue progress is rechecked under this same lock before parking.
        // Only a configuration or shared IRQ needs to suspend admission.
        if self.config_vector.is_none_or(|config| vector == config) {
            s.dirty = true;
        }
        if s.worker_waiting {
            wakes.wake(s.worker)
        }
        drop(s);
        wakes.publish();
    }

    /// Called only by sleepable kernel threads without a spinlock or VM guard.
    /// On error discard the entire destination. No worker borrows this slice.
    fn read_blocks(&self, first: u64, dest: &mut [u8]) -> Result<(), BlockError> {
        let (mut sector, chunk_size) = self.transfer_range(first, dest.len())?;
        for chunk in dest.chunks_mut(chunk_size) {
            let r = self.request(Operation::Read, sector, chunk.len())?;
            self.transfer(&r).map_err(WriteError::cause)?;
            let data = r.data[0].as_ref().unwrap();
            data.sync_cpu();
            // SAFETY: successful completion releases the device write and the
            // request reference pins the private page through the caller copy.
            unsafe {
                ptr::copy_nonoverlapping(data.frame.ptr::<u8>(), chunk.as_mut_ptr(), chunk.len())
            };
            sector += chunk.len() as u64 / 512;
        }
        Ok(())
    }

    fn write_blocks(&self, first: u64, src: &[u8]) -> Result<(), WriteError> {
        let (mut sector, chunk_size) = self
            .transfer_range(first, src.len())
            .map_err(WriteError::NotSubmitted)?;
        self.require_writable().map_err(WriteError::NotSubmitted)?;
        for (index, chunk) in src.chunks(chunk_size).enumerate() {
            let prefix = |error: WriteError| {
                if index == 0 {
                    error
                } else {
                    WriteError::MayHaveWritten(error.cause())
                }
            };
            let r = self
                .request(Operation::Write, sector, chunk.len())
                .map_err(|error| prefix(WriteError::NotSubmitted(error)))?;
            let data = r.data[0].as_ref().unwrap();
            // SAFETY: the uniquely prepared DMA page belongs to this request,
            // has room for the entire chunk and has not been published.
            unsafe {
                ptr::copy_nonoverlapping(chunk.as_ptr(), data.frame.ptr::<u8>(), chunk.len())
            };
            self.transfer(&r).map_err(prefix)?;
            sector += chunk.len() as u64 / 512;
        }
        Ok(())
    }

    fn transfer_range(&self, first: u64, bytes: usize) -> Result<(u64, usize), BlockError> {
        let state = self.state.lock();
        if !state.online {
            return Err(BlockError::DeviceLost);
        }
        let config = state.config;
        Ok((config.geometry.sector(first, bytes)?, config.chunk))
    }

    fn require_writable(&self) -> Result<(), BlockError> {
        if self.features & FEATURE_READ_ONLY != 0 {
            return Err(BlockError::ReadOnly);
        }
        if self.features & FEATURE_FLUSH == 0 {
            return Err(BlockError::Unsupported);
        }
        Ok(())
    }

    fn request(
        &self,
        op: Operation,
        sector: u64,
        len: usize,
    ) -> Result<Strong<Request>, BlockError> {
        let lengths = if matches!(op, Operation::Flush) {
            &[][..]
        } else {
            core::slice::from_ref(&len)
        };
        self.request_segments(op, sector, lengths)
    }

    fn request_segments(
        &self,
        op: Operation,
        sector: u64,
        lengths: &[usize],
    ) -> Result<Strong<Request>, BlockError> {
        if !self.state.lock().online {
            return Err(BlockError::DeviceLost);
        }
        let funding_error = || {
            if self.state.lock().online {
                BlockError::Exhausted
            } else {
                BlockError::DeviceLost
            }
        };
        let map = |direction, n, align| {
            #[cfg(feature = "block-tests")]
            if self.state.lock().scenario == Scenario::MapFailure && n == 1 {
                return Err(BlockError::Exhausted);
            }
            #[cfg(feature = "m23-tests")]
            if n == 1 && matches!(op, Operation::Write) && crate::m23_tests::fail_write_allocation()
            {
                return Err(funding_error());
            }
            self.dma
                .map(direction, n, align)
                .map_err(|_| funding_error())
        };
        let header = map(Direction::DeviceRead, 16, 8)?;
        header.write(0, op as u32);
        header.write(4, 0u32);
        header.write(8, sector);
        let mut data = [const { None }; READ_BATCH_PAGES];
        let direction = if matches!(op, Operation::Read | Operation::GetId) {
            Direction::DeviceWrite
        } else {
            Direction::DeviceRead
        };
        for (slot, &len) in data.iter_mut().zip(lengths) {
            *slot = Some(map(direction, len, 1)?);
        }
        let status = map(Direction::DeviceWrite, 1, 1)?;
        status.write(0, 255u8);
        let indirect = if lengths.len() > 1 {
            let table = map(Direction::DeviceRead, (lengths.len() + 2) * 16, 16)?;
            indirect_data_chain(&table, &header, &data[..lengths.len()], &status);
            Some(table)
        } else {
            None
        };
        Strong::new(Request {
            operation: op,
            header,
            data,
            indirect,
            status,
            result: AtomicI8::new(0),
            waiter: AtomicPtr::new(ptr::null_mut()),
        })
        .map_err(|_| funding_error())
    }

    fn transfer(&self, r: &Strong<Request>) -> Result<(), WriteError> {
        let me =
            core::ptr::NonNull::new(task::current()).expect("block I/O requires a running thread");
        // SAFETY: current execution pins the task across parking and migration.
        let caller = unsafe { me.as_ref() };
        let finishing_commit = caller.storage_commit_active();
        let me = me.as_ptr();
        let mut submitted = false;
        loop {
            let flags = arch::disable();
            let mut wakes = WakeBatch::new();
            let mut s = self.state.lock();
            let result = match r.result.load(Ordering::Acquire) {
                1 => Some(Ok(())),
                -1 => Some(Err(BlockError::Io)),
                _ if !s.online => Some(Err(BlockError::DeviceLost)),
                _ if !finishing_commit && caller.cancellation_requested() => {
                    Some(Err(BlockError::Cancelled))
                }
                _ => None,
            };
            if let Some(result) = result {
                s.admit_waiters(self.depth, &mut wakes);
                drop(s);
                wakes.publish();
                arch::restore(flags);
                #[cfg(feature = "m23-tests")]
                if result == Err(BlockError::Cancelled) {
                    crate::m23_tests::cancelled(caller.id);
                }
                return result.map_err(|error| {
                    if submitted {
                        WriteError::MayHaveWritten(error)
                    } else {
                        WriteError::NotSubmitted(error)
                    }
                });
            }
            if !submitted
                && !s.recovering
                && !s.checking
                && !s.dirty
                && let Some(slot) = s.active[..usize::from(self.depth) / 3]
                    .iter()
                    .position(Option::is_none)
            {
                let Ok(now) = clock::monotonic_ns() else {
                    s.admit_waiters(self.depth, &mut wakes);
                    drop(s);
                    wakes.publish();
                    arch::restore(flags);
                    return Err(WriteError::NotSubmitted(BlockError::Io));
                };
                // While the worker drains expired completions, keep the
                // outstanding set bounded by withholding new submissions.
                if s.next_deadline().is_none_or(|end| end > now) {
                    s.submit(self.depth, slot, r, now);
                    #[cfg(feature = "block-tests")]
                    let notify = !s.scenario.silent();
                    #[cfg(not(feature = "block-tests"))]
                    let notify = true;
                    if notify {
                        self.pci.notify.w16(self.notify, 0);
                    }
                    #[cfg(feature = "block-tests")]
                    if s.scenario == Scenario::Resize && s.avail == 2 {
                        crate::serial::print(format_args!("M22 resize outstanding\n"));
                    }
                    if s.worker_waiting {
                        wakes.wake(s.worker)
                    }
                    submitted = true;
                }
            }
            if finishing_commit {
                task::prepare_io_park(me);
            } else {
                task::prepare_park(me);
            }
            if submitted {
                r.waiter.store(me, Ordering::Relaxed);
            } else {
                s.readers.push(me);
                #[cfg(feature = "block-tests")]
                if s.scenario.silent()
                    && s.readers.len() == 1
                    && let Some(active) = &s.active[0]
                {
                    let owner = active.request.waiter.load(Ordering::Relaxed);
                    if !owner.is_null() {
                        task::cancel(owner);
                        wakes.wake(owner);
                    }
                }
            }
            drop(s);
            wakes.publish();
            #[cfg(feature = "m42b-profile")]
            let park_start = crate::performance::block_start();
            task::park(flags);
            #[cfg(feature = "m42b-profile")]
            crate::performance::block_park(caller, park_start);
            let mut s = self.state.lock();
            if submitted {
                r.waiter.store(ptr::null_mut(), Ordering::Relaxed);
            } else {
                s.readers.remove(me);
            }
        }
    }

    fn step(
        &self,
        timer: &TaskDeadline,
        activation: &mut bool,
        until: &mut u64,
    ) -> Result<(), Error> {
        let (check, start_check) = {
            let mut s = self.state.lock();
            let check = core::mem::take(&mut s.dirty);
            let start_check = check && !s.checking;
            s.checking |= check;
            (check, start_check)
        };
        if check {
            // Keep one deadline across retries. Ordinary queue work needs
            // neither a new configuration deadline nor a geometry sample.
            if start_check && !*activation {
                *until = config_deadline()?;
            }
            let sampled = configuration(&self.pci, self.features, *until)?;
            let flags = arch::disable();
            let mut wakes = WakeBatch::new();
            let mut s = self.state.lock();
            if s.dirty {
                drop(s);
                arch::restore(flags);
                return Ok(());
            }
            if self.pci.common.r8(20) & 0xcf != 15 {
                s.online = false;
                drop(s);
                arch::restore(flags);
                return Err(Error::Invalid);
            }
            if *activation {
                s.config = sampled;
                s.online = true;
                *activation = false;
                drop(s);
                arch::restore(flags);
                return Ok(());
            }
            s.checking = false;
            if s.config != sampled {
                s.online = false;
                drop(s);
                arch::restore(flags);
                return Err(Error::Invalid);
            }
            s.admit_waiters(self.depth, &mut wakes);
            drop(s);
            wakes.publish();
            arch::restore(flags);
            return Ok(());
        }
        let mut wakes = WakeBatch::new();
        let flags = arch::disable();
        let mut s = self.state.lock();
        let result = (|| {
            if self.pci.common.r8(20) & 0xcf != 15 {
                return Err(Error::Invalid);
            }
            if s.dirty {
                return Ok(None);
            }
            let done = s.complete_or_timeout(self.depth, clock::monotonic_ns)?;
            if let Some(active) = &done {
                let waiter = active.request.waiter.load(Ordering::Relaxed);
                if !waiter.is_null() {
                    wakes.wake(waiter);
                }
                s.admit_waiters(self.depth, &mut wakes);
            }
            Ok(done)
        })();
        match result {
            Err(Error::Timeout) => s.recovering = true,
            Err(_) => s.online = false,
            Ok(_) => (),
        }
        let idle = result.as_ref().is_ok_and(Option::is_none) && !s.dirty;
        let end = s.next_deadline();
        if idle {
            // Arm outside the disk lock, then recheck device progress, deadlines
            // and submission before registering the park under that lock.
            let avail = s.avail;
            drop(s);
            wakes.publish();
            arch::restore(flags);
            let park = || {
                let flags = arch::disable();
                let mut s = self.state.lock();
                if s.avail != avail
                    || s.dirty
                    || s.advance() != 0
                    || end.is_some_and(|e| !clock::monotonic_ns().is_ok_and(|now| now < e))
                {
                    drop(s);
                    arch::restore(flags);
                    return;
                }
                task::prepare_park(task::current());
                s.worker_waiting = true;
                // Timer wakes do not take the queue lock. An expiry that saw
                // Running must be claimed again after we transition to Parking.
                let mut wakes = WakeBatch::new();
                if end.is_some_and(|e| !clock::monotonic_ns().is_ok_and(|now| now < e)) {
                    wakes.wake(task::current());
                }
                drop(s);
                wakes.publish();
                task::park(flags);
                self.state.lock().worker_waiting = false;
            };
            if let Some(end) = end {
                timer.wait(end, park)
            } else {
                park()
            }
        } else {
            drop(s);
            wakes.publish();
            arch::restore(flags)
        }
        if let Ok(Some(done)) = &result {
            let elapsed = clock::monotonic_ns()?.saturating_sub(done.started);
            if elapsed >= LATE_IO {
                crate::klog::public!(
                    "BLOCK PCI {:06x} late {:?} completion elapsed_ms={}",
                    self.dma.function.0,
                    done.request.operation,
                    elapsed / 1_000_000
                );
            }
            if done.request.result.load(Ordering::Acquire) < 0 {
                crate::klog::event(format_args!(
                    "virtio-blk: {:?} failed",
                    done.request.operation
                ));
            }
        }
        result.map(drop)
    }

    /// Only this worker resets the queue. An absent acknowledgement keeps
    /// every DMA mapping pinned, even after PCI bus mastering is disabled.
    fn reset(&self, timer: &TaskDeadline) -> bool {
        self.mask_interrupts(true);
        self.pci.common.w8(20, 0);
        let acknowledged = || {
            #[cfg(feature = "block-tests")]
            if self.state.lock().scenario == Scenario::Quarantine {
                return false;
            }
            self.pci.common.r8(20) == 0
        };
        let end = config_deadline();
        while !acknowledged() {
            let (Ok(end), Ok(now)) = (end, clock::monotonic_ns()) else {
                break;
            };
            if now >= end {
                break;
            }
            let poll = end.min(now.saturating_add(1_000_000));
            timer.park_until(poll);
        }
        let ack = acknowledged();
        let f = self.dma.function;
        f.write_word(4, f.word(4) & !4);
        ack
    }

    fn retire(&self, timer: &TaskDeadline) {
        let flags = arch::disable();
        let mut wakes = WakeBatch::new();
        let mut s = self.state.lock();
        s.online = false;
        s.worker = ptr::null_mut();
        s.worker_waiting = false;
        for active in s.active.iter().flatten() {
            let waiter = active.request.waiter.load(Ordering::Relaxed);
            if !waiter.is_null() {
                wakes.wake(waiter);
            }
        }
        drop(s);
        wakes.publish();
        arch::restore(flags);
        // Admission is closed. Detach descriptor waiters in bounded IRQ-off
        // intervals even when many unrelated threads were queued.
        loop {
            let flags = arch::disable();
            let mut wakes = WakeBatch::new();
            let mut state = self.state.lock();
            for _ in 0..usize::from(self.depth) {
                let p = state.readers.pop();
                if p.is_null() {
                    break;
                }
                wakes.wake(p);
            }
            let empty = state.readers.len() == 0;
            drop(state);
            wakes.publish();
            arch::restore(flags);
            if empty {
                break;
            }
        }
        let ack = self.reset(timer);
        if ack {
            let rings = self.state.lock().rings.take();
            drop(rings);
            for i in 0..usize::from(self.depth) / 3 {
                let active = self.state.lock().active[i].take();
                drop(active);
            }
            self.state.lock().outstanding = 0;
        }
        #[cfg(feature = "block-tests")]
        qualification::after_reset(self, ack);
        crate::klog::event(format_args!(
            "virtio-blk: disk retired, reset acknowledged {}",
            ack
        ));
    }
}

pub fn interrupt(vector: usize) -> bool {
    let disk = ROUTES[vector].load(Ordering::Acquire);
    if disk.is_null() {
        return false;
    }
    // SAFETY: every installed route pins its disk for the boot.
    unsafe { &*disk }.interrupt(vector);
    true
}

/// Obtain a boot-lifetime disk reference. An acquired reference reports
/// DeviceLost after retirement. Published vector reservations are permanent.
pub fn find(function: Function) -> Option<&'static Disk> {
    for slot in &ROUTES {
        let ptr = slot.load(Ordering::Acquire);
        if !ptr.is_null() {
            // SAFETY: published disk has permanent backing.
            let disk = unsafe { &*ptr };
            if disk.dma.function.0 == function.0 && disk.state.lock().online {
                return Some(disk);
            }
        }
    }
    None
}
extern "C" fn worker_entry() -> ! {
    let prepared = {
        let mut list = PREPARED.lock();
        let mut item = list.take().expect("one prepared disk per worker");
        *list = item.next.take();
        item
    };
    let (function, pci) = (prepared.function, prepared.pci);
    drop(prepared);
    let prepared = || attach(function, pci);
    #[cfg(feature = "m23-tests")]
    let prepared = || crate::m23_tests::before_attach(function).and_then(|()| prepared());
    match prepared() {
        Ok((disk, timer)) => {
            run(&disk, &timer);
            core::mem::forget(disk);
        }
        Err(err) => {
            // All fallible setup precedes queue enable. No DMA address has
            // escaped on this path. Leave the unclaimed function in reset.
            pci.common.w8(20, 0);
            boot_disk::complete(function, Err(BootError::Device(err)));
            #[cfg(not(feature = "qualification"))]
            INITIALIZING.fetch_sub(1, Ordering::Release);
            #[cfg(feature = "block-tests")]
            qualification::omitted(function, &pci);
            crate::log!("BLOCK PCI {:06x} omitted: {:?}\n", function.0, err);
            crate::klog::event(format_args!("virtio-blk: attachment failed {:?}", err));
        }
    }
    task::finish_worker()
}

fn run(disk: &Disk, timer: &TaskDeadline) {
    let mut activation = true;
    let mut identity = None;
    let mut until = disk.expires;
    #[cfg(feature = "block-tests")]
    qualification::activation_window(disk);
    loop {
        let was_starting = activation;
        if let Err(error) = disk.step(timer, &mut activation, &mut until) {
            if error == Error::Timeout && !was_starting && disk.state.lock().recovering {
                match disk.recover(timer, identity) {
                    Ok(()) => {
                        crate::klog::public!(
                            "BLOCK PCI {:06x} recovery resumed",
                            disk.dma.function.0
                        );
                        continue;
                    }
                    Err(error) => crate::klog::public!(
                        "BLOCK PCI {:06x} recovery failed: {:?}",
                        disk.dma.function.0,
                        error
                    ),
                }
            }
            crate::log!(
                "BLOCK PCI {:06x} worker stopped: {:?}\n",
                disk.dma.function.0,
                error
            );
            if was_starting {
                #[cfg(not(feature = "qualification"))]
                INITIALIZING.fetch_sub(1, Ordering::Release);
                boot_disk::complete(disk.dma.function, Err(BootError::Device(error)));
            }
            break;
        }
        if was_starting && !activation {
            // Legacy fault harnesses inject faults at specific I/O counts.
            if !cfg!(any(feature = "block-tests", feature = "m23-tests")) {
                match disk.identify(timer) {
                    Ok(found) => identity = found,
                    Err(error) => {
                        #[cfg(not(feature = "qualification"))]
                        INITIALIZING.fetch_sub(1, Ordering::Release);
                        boot_disk::complete(disk.dma.function, Err(BootError::Device(error)));
                        crate::klog::public!(
                            "BLOCK PCI {:06x} identity probe failed: {:?}",
                            disk.dma.function.0,
                            error
                        );
                        break;
                    }
                }
            }
            {
                let flags = arch::disable();
                let mut wakes = WakeBatch::new();
                let mut s = disk.state.lock();
                s.checking = false;
                s.admit_waiters(disk.depth, &mut wakes);
                drop(s);
                wakes.publish();
                arch::restore(flags);
            }
            #[cfg(not(feature = "qualification"))]
            INITIALIZING.fetch_sub(1, Ordering::Release);
            let function = disk.dma.function;
            if boot_disk::selects(function) {
                let online = find(function)
                    .map(|disk| disk as &dyn crate::block::Device)
                    .ok_or(BootError::Device(Error::Invalid));
                boot_disk::complete(function, online);
            }
            let g = disk.state.lock().config.geometry;
            #[cfg(feature = "block-tests")]
            {
                #[cfg(feature = "disk-fixtures")]
                let run_probe = !boot_disk::is_fixture(function);
                #[cfg(not(feature = "disk-fixtures"))]
                let run_probe = true;
                if run_probe {
                    crate::block_tests::launch(function);
                }
            }
            crate::klog::event(format_args!(
                "virtio-blk: {} blocks of {} bytes",
                g.blocks, g.logical_size
            ));
            crate::log!(
                "BLOCK PCI {:06x} blocks={} bytes={}\n",
                disk.dma.function.0,
                g.blocks,
                g.logical_size
            );
        }
    }
    disk.retire(timer);
}

impl crate::block::Device for Disk {
    #[cfg(not(feature = "qualification"))]
    fn media(&self) -> crate::block::Media {
        crate::block::Media::Fixed
    }

    #[cfg(not(feature = "qualification"))]
    fn statistics(&self) -> Option<[u64; 4]> {
        self.statistics.sample()
    }
    fn geometry(&self) -> Geometry {
        self.state.lock().config.geometry
    }
    fn read(&self, first: u64, dest: &mut [u8]) -> Result<(), BlockError> {
        #[cfg(feature = "m42b-profile")]
        let begin = crate::performance::block_start();
        self.read_blocks(first, dest)?;
        #[cfg(feature = "m42b-profile")]
        crate::performance::block_complete(0, begin);
        self.statistics.complete(false, dest.len());
        #[cfg(feature = "m44c-io-trace")]
        crate::idle_io_trace::completed("virtio", first, dest.len());
        Ok(())
    }
    fn read_batch(&self, mut first: u64, dest: &mut [&mut [u8]]) -> Result<(), BlockError> {
        let config = self.state.lock().config;
        for buffers in dest.chunks_mut(config.segments) {
            if buffers.len() == 1 || buffers.iter().any(|buffer| buffer.len() > config.chunk) {
                for buffer in buffers {
                    self.read(first, buffer)?;
                    first += buffer.len() as u64 / u64::from(config.geometry.logical_size);
                }
                continue;
            }
            let mut lengths = [0; READ_BATCH_PAGES];
            for (length, buffer) in lengths.iter_mut().zip(buffers.iter()) {
                config.geometry.sector(0, buffer.len())?;
                *length = buffer.len();
            }
            let lengths = &lengths[..buffers.len()];
            let bytes = lengths.iter().sum();
            let sector = config.geometry.sector(first, bytes)?;
            #[cfg(feature = "m42b-profile")]
            let begin = crate::performance::block_start();
            let request = self.request_segments(Operation::Read, sector, lengths)?;
            self.transfer(&request).map_err(WriteError::cause)?;
            for (buffer, page) in buffers.iter_mut().zip(request.data.iter().flatten()) {
                page.sync_cpu();
                // SAFETY: completion releases all DMA destinations and the request
                // pins each mapped page until its bytes are copied to the caller.
                unsafe {
                    ptr::copy_nonoverlapping(
                        page.frame.ptr::<u8>(),
                        buffer.as_mut_ptr(),
                        buffer.len(),
                    )
                };
            }
            #[cfg(feature = "m42b-profile")]
            crate::performance::block_complete(0, begin);
            self.statistics.complete(false, bytes);
            #[cfg(feature = "m44c-io-trace")]
            crate::idle_io_trace::completed("virtio", first, bytes);
            first += bytes as u64 / u64::from(config.geometry.logical_size);
        }
        Ok(())
    }
    fn write(&self, first: u64, src: &[u8]) -> Result<(), WriteError> {
        #[cfg(feature = "m42b-profile")]
        let begin = crate::performance::block_start();
        self.write_blocks(first, src)?;
        #[cfg(feature = "m42b-profile")]
        crate::performance::block_complete(1, begin);
        self.statistics.complete(true, src.len());
        Ok(())
    }
    fn write_batch(&self, mut first: u64, src: &[&mut [u8]]) -> Result<(), WriteError> {
        let config = self.state.lock().config;
        self.require_writable().map_err(WriteError::NotSubmitted)?;
        let mut submitted = false;
        for buffers in src.chunks(config.segments) {
            let prefix_error = |error: WriteError| {
                if submitted {
                    WriteError::MayHaveWritten(error.cause())
                } else {
                    error
                }
            };
            if buffers.len() == 1 || buffers.iter().any(|buffer| buffer.len() > config.chunk) {
                for buffer in buffers {
                    self.write(first, buffer).map_err(|error| {
                        if submitted {
                            WriteError::MayHaveWritten(error.cause())
                        } else {
                            error
                        }
                    })?;
                    first += buffer.len() as u64 / u64::from(config.geometry.logical_size);
                    submitted = true;
                }
                continue;
            }
            let mut lengths = [0; READ_BATCH_PAGES];
            for (len, buffer) in lengths.iter_mut().zip(buffers) {
                config
                    .geometry
                    .sector(0, buffer.len())
                    .map_err(|error| prefix_error(WriteError::NotSubmitted(error)))?;
                *len = buffer.len();
            }
            let lengths = &lengths[..buffers.len()];
            let bytes = lengths.iter().sum();
            let sector = config
                .geometry
                .sector(first, bytes)
                .map_err(|error| prefix_error(WriteError::NotSubmitted(error)))?;
            let request = self
                .request_segments(Operation::Write, sector, lengths)
                .map_err(|error| prefix_error(WriteError::NotSubmitted(error)))?;
            for (buffer, page) in buffers.iter().zip(request.data.iter().flatten()) {
                // SAFETY: the unpublished request owns all DMA pages, and each
                // page was funded for exactly the length copied here.
                unsafe {
                    ptr::copy_nonoverlapping(buffer.as_ptr(), page.frame.ptr::<u8>(), buffer.len());
                }
            }
            #[cfg(feature = "m42b-profile")]
            let begin = crate::performance::block_start();
            self.transfer(&request).map_err(prefix_error)?;
            #[cfg(feature = "m42b-profile")]
            crate::performance::block_complete(1, begin);
            self.statistics.complete(true, bytes);
            first += bytes as u64 / u64::from(config.geometry.logical_size);
            submitted = true;
        }
        Ok(())
    }

    fn flush(&self) -> Result<(), BlockError> {
        #[cfg(feature = "m23-tests")]
        crate::m23_tests::visit(crate::m23_tests::Work::Flush);
        #[cfg(feature = "m42b-profile")]
        let begin = crate::performance::block_start();
        self.require_writable()?;
        let request = self.request(Operation::Flush, 0, 0)?;
        self.transfer(&request).map_err(WriteError::cause)?;
        #[cfg(feature = "m42b-profile")]
        crate::performance::block_complete(2, begin);
        Ok(())
    }
}

mod recovery;

#[cfg(feature = "block-tests")]
pub(crate) mod qualification;
#[cfg(feature = "block-tests")]
use qualification::Scenario;
