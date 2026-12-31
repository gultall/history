//! Native NVMe over the device-scoped DMA platform. The controller gate
//! protects queue state, command ownership and retirement. Callers wait
//! outside the gate and access DMA pages only while holding it.
use crate::{
    block::{Device, WriteError, lock_controller},
    clock,
    dma::{Access, ActiveDomain, Domain, Page},
    heap::Owned,
    pci::{self, Function, Region},
    process::StoragePoll,
    sync::Lock,
    vfs::{FsError, Sleeping},
};
use core::sync::atomic::{Ordering, fence};
use gultall_core::{
    Error, PAGE,
    block::{BlockError, Geometry},
    nvme::{IDENTIFY_PREFIX_BYTES, apst_policy, namespace_geometry},
};

const CC: u64 = 0x14;
const CSTS: u64 = 0x1c;
const RDY: u32 = 1;
const CFS: u32 = 2;
const EN: u32 = 1;
const SHN_NORMAL: u32 = 1 << 14;
const SHST_COMPLETE: u32 = 2 << 2;
const QUEUE_ENTRIES_PER_PAGE: u16 = PAGE as u16 / 64;
const COMMAND_TIMEOUT: u64 = 5_000_000_000;
const POLL_SPIN_NS: u64 = 50_000;
const POLL_SLEEP_NS: u64 = 100_000;
// Reserve at most 64 KiB of direction-restricted payload DMA per queue and
// 1 MiB of ring and payload DMA per controller during boot.
const REQUESTS_PER_QUEUE: usize = 8;
const QUEUE_DMA_PAGES: usize = 2 + 2 * REQUESTS_PER_QUEUE;
const CONTROLLER_IO_DMA_PAGES: usize = 1024 * 1024 / PAGE as usize;

pub(crate) struct Prepared {
    function: Function,
    regs: Region,
    stride: u64,
    depth: u16,
    ready_timeout: u64,
}

struct Queue {
    sq: Page,
    cq: Page,
    tail: u16,
    head: u16,
    phase: bool,
    id: u16,
    depth: u16,
}

pub(crate) struct Controller {
    hardware: Prepared,
    admin: Queue,
    io: Option<Owned<IoQueue>>,
    io_count: u16,
    next_queue: u16,
    flush_pending: bool,
    #[cfg(feature = "m45f-nvme-tests")]
    reported_overlap: bool,
    ident: Page,
    admin_data: Page,
    active: Option<ActiveDomain>,
}

pub(crate) struct Disk {
    pub(crate) function: Function,
    pub(crate) namespace: u32,
    pub(crate) model: [u8; 40],
    pub(crate) serial: [u8; 20],
    statistics: crate::block::Statistics,
    geometry: Geometry,
    controller: Sleeping<Controller>,
    flush_gate: Sleeping<()>,
    next: Option<&'static Self>,
}

static DISKS: Lock<Option<&'static Disk>> = Lock::new(None);

pub(crate) fn disks() -> impl Iterator<Item = &'static Disk> {
    core::iter::successors(*DISKS.lock(), |disk| disk.next)
}

pub(crate) fn prepare(
    dma: &mut crate::dma::Platform<'_>,
    cpu_count: u64,
) -> Option<Owned<Pending>> {
    let mut head = None;
    for function in pci::functions().filter(|f| f.read(8) >> 8 == 0x01_08_02) {
        let mut add = || -> Result<_, Error> {
            let mut domain = dma.domain(function)?;
            let controller = Prepared::new(function)?.fund(&mut domain, cpu_count)?;
            let node = Owned::new(Pending {
                controller: Some(controller),
                next: None,
            })?;
            dma.attach(domain)?;
            Ok(node)
        };
        match add() {
            Ok(mut node) => {
                node.next = head.take();
                head = Some(node);
            }
            Err(error) => {
                crate::klog::public!("NVMe {:06x}: preparation failed {error:?}", function.0)
            }
        }
    }
    head
}

pub(crate) struct Pending {
    controller: Option<Controller>,
    next: Option<Owned<Self>>,
}

pub(crate) fn pending_functions(pending: Option<&Pending>) -> impl Iterator<Item = Function> {
    core::iter::successors(pending, |node| node.next.as_deref())
        .map(|node| node.controller.as_ref().unwrap().hardware.function)
}

impl Drop for Pending {
    fn drop(&mut self) {
        while let Some(mut node) = self.next.take() {
            self.next = node.next.take();
        }
    }
}

pub(crate) fn activate(mut pending: Option<Owned<Pending>>, dma: &crate::dma::ActivePlatform) {
    while let Some(mut node) = pending {
        pending = node.next.take();
        let function = node.controller.as_ref().unwrap().hardware.function;
        match dma
            .domain(function)
            .ok_or(Error::Invalid)
            .and_then(|active| {
                node.controller.as_mut().unwrap().start(active)?;
                Controller::publish(&mut node.controller)
            }) {
            Ok(disk) => {
                let model = core::str::from_utf8(&disk.model)
                    .unwrap_or("?")
                    .trim_ascii();
                let serial = core::str::from_utf8(&disk.serial)
                    .unwrap_or("?")
                    .trim_ascii();
                crate::klog::public!(
                    "NVMe {:06x}: namespace {} ready, {} blocks, {model:?} serial={serial:?}",
                    function.0,
                    disk.namespace,
                    disk.geometry.blocks
                );
            }
            Err(error) => {
                let _ = node.controller.as_mut().unwrap().stop(false);
                crate::klog::public!("NVMe {:06x}: start failed {error:?}", function.0);
            }
        }
    }
}

/// The platform calls this once userspace and mounted-volume writers are
/// quiescent. Complete the NVMe shutdown notification before disabling DMA.
pub(crate) fn shutdown() -> Result<(), Error> {
    let mut outcome = Ok(());
    for disk in disks() {
        let mut controller = disk.controller.cleanup();
        if controller.active.is_some() {
            match controller.stop(true) {
                Ok(()) => {
                    crate::klog::public!("NVMe {:06x}: orderly shutdown complete", disk.function.0)
                }
                Err(error) => outcome = Err(error),
            }
        }
    }
    outcome
}

fn await_ready(mut ready: impl FnMut() -> bool, delay: u64) -> Result<(), Error> {
    let start = clock::monotonic_ns()?;
    while !ready() {
        if clock::monotonic_ns()?.saturating_sub(start) >= delay {
            return Err(Error::Timeout);
        }
        core::hint::spin_loop();
    }
    Ok(())
}

impl Prepared {
    fn new(function: Function) -> Result<Self, Error> {
        let bar = function.bars()?[0];
        let regs = bar.region(0, bar.len)?;
        if regs.len < 0x1000 {
            return Err(Error::Unsupported);
        }
        // Disable legacy interrupts. MSI and MSI-X remain disabled while
        // this driver owns the function and polls its completion queue.
        function.write_word(4, (function.word(4) & !4) | 2 | (1 << 10));
        if let Some(msi) = function.capability(5) {
            function.write_word(msi + 2, function.word(msi + 2) & !1);
        }
        if let Some(msix) = function.capability(0x11) {
            function.write_word(msix + 2, function.word(msix + 2) & !(1 << 15));
        }
        let cap = regs.r64(0);
        let stride = 4 << ((cap >> 32) & 15);
        let max_entries = (cap & 0xffff) + 1;
        let depth = max_entries.min(u64::from(QUEUE_ENTRIES_PER_PAGE)) as u16;
        let min_page = (cap >> 48) & 15;
        let ready_timeout = ((cap >> 24) & 0xff).max(1) * 500_000_000;
        crate::klog::public!(
            "NVMe {:06x}: CAP={cap:#018x}, queue limit={max_entries}, min page={}",
            function.0,
            4096u64 << min_page
        );
        if depth < 2 || min_page != 0 || cap & (1 << 37) == 0 || 0x1000 + 3 * stride + 4 > regs.len
        {
            return Err(Error::Unsupported);
        }
        regs.w32(CC, 0);
        await_ready(|| regs.r32(CSTS) & RDY == 0, ready_timeout)?;
        Ok(Self {
            function,
            regs,
            stride,
            depth,
            ready_timeout,
        })
    }

    fn fund(self, domain: &mut Domain, cpu_count: u64) -> Result<Controller, Error> {
        let admin = Queue::new(domain, 0, self.depth)?;
        let ident = domain.page(Access::Write)?;
        let admin_data = domain.page(Access::Read)?;
        let budget = CONTROLLER_IO_DMA_PAGES / QUEUE_DMA_PAGES;
        let desired = cpu_count.max(1).min(budget as u64) as u16;
        let mut io = None;
        let mut funded = 0;
        for id in 1..=desired {
            if self.doorbell(id, true) + 4 > self.regs.len {
                break;
            }
            match Owned::try_init(|| IoQueue::new(domain, id, self.depth)) {
                Ok(mut queue) => {
                    let full = queue.ring.depth == self.depth.min(REQUESTS_PER_QUEUE as u16 + 1);
                    queue.next = io.take();
                    io = Some(queue);
                    funded = id;
                    if !full {
                        break;
                    }
                }
                Err(error) if funded != 0 => {
                    crate::klog::public!(
                        "NVMe {:06x}: I/O queue funding reduced to {funded} ({error:?})",
                        self.function.0
                    );
                    break;
                }
                Err(error) => return Err(error),
            }
        }
        Ok(Controller {
            admin,
            io,
            io_count: funded,
            next_queue: 1,
            flush_pending: false,
            #[cfg(feature = "m45f-nvme-tests")]
            reported_overlap: false,
            ident,
            admin_data,
            hardware: self,
            active: None,
        })
    }

    fn doorbell(&self, id: u16, completion: bool) -> u64 {
        0x1000 + (2 * u64::from(id) + u64::from(completion)) * self.stride
    }
}

struct Command {
    words: [u32; 16],
}

impl Command {
    fn new(opcode: u8, namespace: u32) -> Self {
        let mut words = [0; 16];
        words[0] = u32::from(opcode);
        words[1] = namespace;
        Self { words }
    }

    fn prp(mut self, page: &Page) -> Self {
        let address = page.device_addr();
        self.words[6] = address as u32;
        self.words[7] = (address >> 32) as u32;
        self
    }
}

impl Queue {
    fn new(domain: &mut Domain, id: u16, depth: u16) -> Result<Self, Error> {
        Ok(Self {
            sq: domain.page(Access::Read)?,
            cq: domain.page(Access::Write)?,
            tail: 0,
            head: 0,
            phase: true,
            id,
            depth,
        })
    }

    fn push(&mut self, hw: &Prepared, cid: u16, mut command: Command) {
        command.words[0] |= u32::from(cid) << 16;
        // SAFETY: the caller limits outstanding commands to depth minus one.
        // Commands without consumed SQ entries are a subset of that count.
        unsafe {
            self.sq
                .cpu_ptr::<[u32; 16]>()
                .add(usize::from(self.tail))
                .write(command.words);
        }
        self.tail = (self.tail + 1) % self.depth;
        fence(Ordering::Release);
        hw.regs
            .w32(hw.doorbell(self.id, false), u32::from(self.tail));
    }

    fn completion(&mut self, hw: &Prepared) -> Result<Option<Completion>, Error> {
        // SAFETY: head indexes this queue's DMA page. The controller owns
        // the entry until it publishes the phase bit.
        let cq = unsafe {
            self.cq
                .cpu_ptr::<[u32; 4]>()
                .add(usize::from(self.head))
                .cast::<u32>()
        };
        // SAFETY: the controller can update status asynchronously.
        let status = unsafe { cq.add(3).read_volatile() };
        if (status & (1 << 16) != 0) != self.phase {
            return Ok(None);
        }
        fence(Ordering::Acquire);
        // SAFETY: a matching phase transfers the entry to the host until
        // the completion doorbell advances.
        let (result, sq) = unsafe { (cq.read_volatile(), cq.add(2).read_volatile()) };
        let sq_head = sq as u16;
        if (sq >> 16) as u16 != self.id || sq_head >= self.depth {
            crate::klog::public!(
                "NVMe {:06x}: invalid completion queue={} index={} sq={sq:#010x} status={status:#010x}",
                hw.function.0,
                self.id,
                self.head
            );
            return Err(Error::Invalid);
        }
        self.head = (self.head + 1) % self.depth;
        if self.head == 0 {
            self.phase = !self.phase;
        }
        fence(Ordering::Release);
        hw.regs
            .w32(hw.doorbell(self.id, true), u32::from(self.head));
        Ok(Some(Completion {
            cid: status as u16,
            result,
            success: status & 0x0ffe_0000 == 0,
        }))
    }
}

struct Completion {
    cid: u16,
    result: u32,
    success: bool,
}

struct IoQueue {
    ring: Queue,
    slots: [Option<Slot>; REQUESTS_PER_QUEUE],
    next: Option<Owned<Self>>,
    online: bool,
}

#[derive(Clone, Copy)]
enum RequestState {
    Free,
    Pending { write: bool },
    Done { success: bool },
}

struct Slot {
    read: Page,
    write: Page,
    state: RequestState,
}

impl IoQueue {
    fn new(domain: &mut Domain, id: u16, depth: u16) -> Result<Self, Error> {
        let mut ring = Queue::new(domain, id, depth)?;
        let mut slots = [const { None }; REQUESTS_PER_QUEUE];
        let mut count = 0;
        for slot in slots.iter_mut().take(usize::from(depth - 1)) {
            let funding = domain.page(Access::Write).and_then(|read| {
                Ok(Slot {
                    read,
                    write: domain.page(Access::Read)?,
                    state: RequestState::Free,
                })
            });
            match funding {
                Ok(funded) => {
                    *slot = Some(funded);
                    count += 1;
                }
                Err(error) if count == 0 => return Err(error),
                Err(_) => break,
            }
        }
        ring.depth = count + 1;
        Ok(Self {
            ring,
            slots,
            next: None,
            online: false,
        })
    }

    fn free_slot(&self) -> Option<usize> {
        self.slots.iter().position(|slot| {
            slot.as_ref()
                .is_some_and(|slot| matches!(slot.state, RequestState::Free))
        })
    }

    fn poll(&mut self, hw: &Prepared) -> Result<(), Error> {
        while let Some(completion) = self.ring.completion(hw)? {
            let slot = self
                .slots
                .get_mut(usize::from(completion.cid))
                .and_then(Option::as_mut)
                .filter(|slot| matches!(slot.state, RequestState::Pending { .. }))
                .ok_or(Error::Invalid)?;
            slot.state = RequestState::Done {
                success: completion.success,
            };
        }
        Ok(())
    }
}

fn queues(mut head: Option<&IoQueue>) -> impl Iterator<Item = &IoQueue> {
    core::iter::from_fn(move || {
        let queue = head?;
        head = queue.next.as_deref();
        Some(queue)
    })
}

fn queue_at(mut head: Option<&mut IoQueue>, id: u16) -> &mut IoQueue {
    loop {
        let queue = head.expect("owned NVMe queue");
        if queue.ring.id == id {
            return queue;
        }
        head = queue.next.as_deref_mut();
    }
}

impl Controller {
    fn start(&mut self, dma: ActiveDomain) -> Result<(), Error> {
        let hw = &self.hardware;
        if !dma.owns(hw.function, &self.admin.sq) {
            crate::klog::public!(
                "NVMe {:06x}: admin queue DMA ownership mismatch",
                hw.function.0
            );
            return Err(Error::Invalid);
        }
        let qsize = u32::from(hw.depth - 1);
        hw.regs.w32(0x24, qsize | (qsize << 16));
        hw.regs.w64(0x28, self.admin.sq.device_addr());
        hw.regs.w64(0x30, self.admin.cq.device_addr());
        hw.regs.w32(0x0c, u32::MAX);
        fence(Ordering::Release);
        hw.function.write_word(4, hw.function.word(4) | 4);
        hw.regs.w32(CC, (4 << 20) | (6 << 16) | EN);
        self.active = Some(dma);
        await_ready(|| hw.regs.r32(CSTS) & (RDY | CFS) != 0, hw.ready_timeout)?;
        if hw.regs.r32(CSTS) & (RDY | CFS) != RDY {
            crate::klog::public!(
                "NVMe {:06x}: controller enable failed CSTS={:#010x}",
                hw.function.0,
                hw.regs.r32(CSTS)
            );
            return Err(Error::Invalid);
        }
        let funded = self.io_count;
        let requested = u32::from(funded - 1);
        let mut number = Command::new(9, 0);
        number.words[10] = 7; // Number of Queues, zero-based SQ and CQ counts.
        number.words[11] = requested | (requested << 16);
        let grant = self.admin(number)?;
        let submission = (grant & 0xffff) + 1;
        let completion = (grant >> 16) + 1;
        let pairs = submission.min(completion).min(u32::from(funded)) as u16;
        self.io_count = 0;
        for id in 1..=pairs {
            let queue = queue_at(self.io.as_deref_mut(), id);
            let id = u32::from(id);
            let qsize = u32::from(queue.ring.depth - 1);
            let mut cq = Command::new(5, 0).prp(&queue.ring.cq);
            cq.words[10] = (qsize << 16) | id;
            cq.words[11] = 1; // Physically contiguous, interrupts disabled.
            let mut sq = Command::new(1, 0).prp(&queue.ring.sq);
            sq.words[10] = (qsize << 16) | id;
            sq.words[11] = (id << 16) | 1;
            match self.admin(cq) {
                Err(Error::Unsupported) if self.io_count != 0 => break,
                result => {
                    result?;
                }
            }
            match self.admin(sq) {
                Err(Error::Unsupported) if self.io_count != 0 => {
                    let mut delete = Command::new(4, 0);
                    delete.words[10] = id;
                    self.admin(delete)?;
                    break;
                }
                result => {
                    result?;
                }
            }
            let queue = queue_at(self.io.as_deref_mut(), id as u16);
            queue.online = true;
            self.io_count += 1;
        }
        crate::klog::public!(
            "NVMe {:06x}: I/O queue pairs requested={funded}, granted SQ={submission} CQ={completion}, active={}",
            self.hardware.function.0,
            self.io_count
        );
        for queue in queues(self.io.as_deref()).filter(|queue| queue.online) {
            crate::klog::public!(
                "NVMe {:06x}: I/O queue {} depth={}",
                self.hardware.function.0,
                queue.ring.id,
                queue.ring.depth
            );
        }
        Ok(())
    }

    fn admin(&mut self, command: Command) -> Result<u32, Error> {
        let start = clock::monotonic_ns()?;
        let cid = self.admin.tail;
        self.admin.push(&self.hardware, cid, command);
        loop {
            if let Some(completion) = self.admin.completion(&self.hardware)? {
                // Only one admin command is outstanding. Its completion
                // establishes that its submission slot can be reused.
                if completion.cid != cid {
                    crate::klog::public!(
                        "NVMe {:06x}: admin completion cid={} expected={cid}",
                        self.hardware.function.0,
                        completion.cid,
                    );
                    return Err(Error::Invalid);
                }
                return if completion.success {
                    Ok(completion.result)
                } else {
                    Err(Error::Unsupported)
                };
            }
            if self.hardware.regs.r32(CSTS) & CFS != 0
                || clock::monotonic_ns()?.saturating_sub(start) >= COMMAND_TIMEOUT
            {
                return Err(Error::Timeout);
            }
            core::hint::spin_loop();
        }
    }

    fn identify_page(&mut self, namespace: u32, cns: u32) -> Result<(), Error> {
        let mut command = Command::new(6, namespace).prp(&self.ident);
        command.words[10] = cns;
        self.admin(command).map(|_| ())
    }

    fn identify<const N: usize>(&mut self, namespace: u32, cns: u32) -> Result<[u8; N], Error> {
        assert!(N <= PAGE as usize);
        self.identify_page(namespace, cns)?;
        // SAFETY: identify completed and no command can still write the page.
        Ok(unsafe { self.ident.cpu_ptr::<[u8; N]>().read() })
    }

    /// Configure autonomous idle before publishing the I/O queue to callers.
    fn configure_apst(&mut self) -> Result<(), Error> {
        let function = self.hardware.function.0;
        // SAFETY: Identify Controller has completed. This controller owns
        // the complete page and no other command will reuse it here.
        let identify = unsafe { &*self.ident.cpu_ptr::<[u8; PAGE as usize]>() };
        let Some((target, table)) = apst_policy(identify) else {
            crate::klog::public!("NVMe {function:06x}: no supported APST target within 25 ms");
            return Ok(());
        };
        // SAFETY: both queues are idle and the write page is mapped for
        // device reads. Only the 256-byte APST table is transferred.
        unsafe {
            self.admin_data
                .cpu_ptr::<[u64; 32]>()
                .write(table.map(u64::to_le));
        }
        let mut command = Command::new(9, 0).prp(&self.admin_data);
        command.words[10] = 0x0c; // Autonomous Power State Transition.
        command.words[11] = 1; // APSTE, volatile policy (save bit clear).
        match self.admin(command) {
            Ok(_) => {
                crate::klog::public!("NVMe {function:06x}: APST enabled, PS{target} after 1000 ms");
                Ok(())
            }
            Err(Error::Unsupported) => {
                crate::klog::public!("NVMe {function:06x}: controller rejected APST");
                Ok(())
            }
            // A lost completion means the admin queue's ownership is
            // uncertain. Take the normal controller isolation path.
            Err(error) => Err(error),
        }
    }

    fn publish(slot: &mut Option<Self>) -> Result<&'static Disk, Error> {
        let this = slot.as_mut().unwrap();
        let controller = this.identify::<64>(0, 1)?;
        if crate::power_profile::nvme_apst() {
            this.configure_apst()?;
        }
        if crate::power_profile::pcie_aspm() {
            pci::report_aspm(this.hardware.function);
        }
        // Both target SSDs expose one active namespace. Refuse ambiguous
        // multi-namespace controllers until the block key includes NSID.
        let active = this.identify::<8>(0, 2)?;
        let namespace = u32::from_le_bytes(active[..4].try_into().unwrap());
        if namespace == 0 || active[4..] != [0; 4] {
            return Err(Error::Unsupported);
        }
        let ns = this.identify::<IDENTIFY_PREFIX_BYTES>(namespace, 0)?;
        let geometry = namespace_geometry(&ns).inspect_err(|_| {
            crate::klog::public!(
                "NVMe {:06x}: namespace {namespace} has unsupported geometry (FLBAS={:#04x}, DPS={:#04x})",
                this.hardware.function.0,
                ns[26],
                ns[29]
            );
        })?;
        let mut owner = Owned::try_init(|| {
            let controller_for_disk = slot.take().unwrap();
            Ok(Disk {
                statistics: crate::block::Statistics::new(),
                function: controller_for_disk.hardware.function,
                namespace,
                model: controller[24..64].try_into().unwrap(),
                serial: controller[4..24].try_into().unwrap(),
                geometry,
                controller: Sleeping::new(controller_for_disk),
                flush_gate: Sleeping::new(()),
                next: None,
            })
        })?;
        let mut list = DISKS.lock();
        owner.next = *list;
        let ptr = core::ptr::from_ref(&*owner);
        core::mem::forget(owner);
        // SAFETY: immutable link and sleeping controller are pinned by the
        // boot storage registry. There is no hot removal in this milestone.
        let disk = unsafe { &*ptr };
        *list = Some(disk);
        Ok(disk)
    }

    fn isolate(&mut self) -> Result<(), Error> {
        let active = self.active.take().ok_or(Error::Invalid)?;
        let disabled = self.disable_bus_master();
        // SAFETY: the controller gate excludes CPU access to all queue and
        // bounce pages. There may be late DMA, so keep backing pinned.
        let retirement = unsafe { active.retire(false) };
        disabled.and(retirement)
    }

    fn disable_bus_master(&self) -> Result<(), Error> {
        let function = self.hardware.function;
        function.write_word(4, function.word(4) & !4);
        if function.word(4) & 4 == 0 {
            Ok(())
        } else {
            Err(Error::Unsupported)
        }
    }

    fn stop(&mut self, normal: bool) -> Result<(), Error> {
        let Some(active) = self.active.take() else {
            return Ok(());
        };
        let hw = &self.hardware;
        let result = if normal {
            hw.regs.w32(CC, hw.regs.r32(CC) | SHN_NORMAL);
            await_ready(
                || hw.regs.r32(CSTS) & (3 << 2) == SHST_COMPLETE,
                COMMAND_TIMEOUT,
            )
        } else {
            Ok(())
        };
        hw.regs.w32(CC, 0);
        let reset = await_ready(|| hw.regs.r32(CSTS) & RDY == 0, hw.ready_timeout);
        let disabled = self.disable_bus_master();
        let reset = reset.and(disabled);
        // SAFETY: the controller gate excludes DMA-page users. No further
        // commands can be submitted after taking the activation token.
        let retirement = unsafe { active.retire(reset.is_ok()) };
        result.and(reset).and(retirement)
    }
}

enum Transfer<'a> {
    Read(&'a mut [u8]),
    Write(&'a [u8]),
    Flush,
}

impl Transfer<'_> {
    fn command(&self, namespace: u32, first: u64, slot: &Slot) -> Command {
        let (mut command, bytes) = match self {
            Self::Flush => return Command::new(0, namespace),
            Self::Read(dest) => (Command::new(2, namespace).prp(&slot.read), dest.len()),
            Self::Write(src) => {
                // SAFETY: the free slot belongs exclusively to this submission.
                unsafe {
                    core::ptr::copy_nonoverlapping(src.as_ptr(), slot.write.cpu_ptr(), src.len())
                };
                (Command::new(1, namespace).prp(&slot.write), src.len())
            }
        };
        command.words[10] = first as u32;
        command.words[11] = (first >> 32) as u32;
        command.words[12] = (bytes / 512 - 1) as u32;
        command
    }

    fn finish(self, slot: &Slot) {
        if let Self::Read(dest) = self {
            // SAFETY: successful completion transferred the private page back.
            unsafe {
                core::ptr::copy_nonoverlapping(slot.read.cpu_ptr(), dest.as_mut_ptr(), dest.len())
            };
        }
    }
}

impl Disk {
    fn lose_controller(&self, controller: &mut Controller) -> BlockError {
        #[cfg(feature = "m45f-nvme-tests")]
        if self.serial.trim_ascii_end() == b"M45F-TIMEOUT" {
            let (commands, pairs) =
                queues(controller.io.as_deref()).fold((0, 0), |(commands, pairs), queue| {
                    let pending = queue
                        .slots
                        .iter()
                        .flatten()
                        .filter(|slot| matches!(slot.state, RequestState::Pending { .. }))
                        .count();
                    (commands + pending, pairs + usize::from(pending != 0))
                });
            crate::klog::public!("M45f timeout with {commands} pending commands on {pairs} queues");
        }
        let isolated = controller.isolate();
        crate::klog::public!(
            "NVMe {:06x}: lost completion, DMA isolation {isolated:?}",
            self.function.0
        );
        BlockError::DeviceLost
    }

    fn execute(&self, first: u64, transfer: Transfer<'_>) -> Result<(), WriteError> {
        let flush = matches!(transfer, Transfer::Flush);
        let write = matches!(transfer, Transfer::Write(_));
        #[cfg(feature = "m45f-nvme-tests")]
        let mut reported_drain = false;
        let (id, cid, start) = loop {
            let mut controller = if flush {
                self.controller.cleanup()
            } else {
                lock_controller(&self.controller)
                    .map_err(|e| WriteError::NotSubmitted(lock_error(e)))?
            };
            if controller.active.is_none() {
                return Err(WriteError::NotSubmitted(BlockError::DeviceLost));
            }
            let now =
                clock::monotonic_ns().map_err(|_| WriteError::NotSubmitted(BlockError::Io))?;
            let can_submit =
                if flush {
                    !queues(controller.io.as_deref())
                        .filter(|q| q.online)
                        .any(|queue| {
                            queue.slots.iter().flatten().any(|slot| {
                                matches!(slot.state, RequestState::Pending { write: true })
                            })
                        })
                } else {
                    !controller.flush_pending
                };
            #[cfg(feature = "m45f-nvme-tests")]
            if !can_submit
                && flush
                && !reported_drain
                && self.serial.trim_ascii_end() == b"M45F-FLUSH"
            {
                reported_drain = true;
                crate::klog::public!("M45f flush waiting for outstanding write");
            }
            if can_submit {
                let preferred = controller.next_queue;
                let free = queues(controller.io.as_deref())
                    .filter(|queue| queue.online)
                    .filter_map(|queue| Some((queue.ring.id, queue.free_slot()?)))
                    .min_by_key(|(id, _)| id.wrapping_sub(preferred));
                if let Some((id, cid)) = free {
                    controller.next_queue = id % controller.io_count + 1;
                    let controller = &mut *controller;
                    let queue = queue_at(controller.io.as_deref_mut(), id);
                    let slot = queue.slots[cid].as_mut().unwrap();
                    let command = transfer.command(self.namespace, first, slot);
                    slot.state = RequestState::Pending { write };
                    queue.ring.push(&controller.hardware, cid as u16, command);
                    #[cfg(feature = "m45f-nvme-tests")]
                    if !controller.reported_overlap
                        && self.serial.starts_with(b"M45F-")
                        && queue
                            .slots
                            .iter()
                            .flatten()
                            .filter(|slot| matches!(slot.state, RequestState::Pending { .. }))
                            .count()
                            >= 2
                    {
                        controller.reported_overlap = true;
                        crate::klog::public!("M45f overlapping commands on queue {id}");
                    }
                    break (id, cid, now);
                }
            }
            drop(controller);
            StoragePoll::park(now.saturating_add(POLL_SLEEP_NS), flush);
        };
        loop {
            // Once published, even a cancelled caller must consume or retire
            // the command before returning its CID or leaving the block call.
            let mut guard = self.controller.cleanup();
            let controller = &mut *guard;
            let Some(active) = &controller.active else {
                return Err(WriteError::MayHaveWritten(BlockError::DeviceLost));
            };
            let queue = queue_at(controller.io.as_deref_mut(), id);
            let polled = queue.poll(&controller.hardware);
            if polled.is_ok() {
                let slot = queue.slots[cid].as_mut().unwrap();
                if let RequestState::Done { success } = slot.state {
                    slot.state = RequestState::Free;
                    if success {
                        transfer.finish(slot);
                        return Ok(());
                    }
                    return Err(WriteError::MayHaveWritten(BlockError::Io));
                }
            }
            let Ok(now) = clock::monotonic_ns() else {
                return Err(WriteError::MayHaveWritten(self.lose_controller(controller)));
            };
            let elapsed = now.saturating_sub(start);
            if polled.is_err()
                || controller.hardware.regs.r32(CSTS) & CFS != 0
                || elapsed >= COMMAND_TIMEOUT
                || elapsed >= POLL_SPIN_NS && active.faulted()
            {
                return Err(WriteError::MayHaveWritten(self.lose_controller(controller)));
            }
            drop(guard);
            if elapsed >= POLL_SPIN_NS {
                StoragePoll::park(now.saturating_add(POLL_SLEEP_NS), true);
            } else {
                core::hint::spin_loop();
            }
        }
    }
}

fn lock_error(error: FsError) -> BlockError {
    match error {
        FsError::Cancelled => BlockError::Cancelled,
        _ => BlockError::Io,
    }
}

impl Device for Disk {
    #[cfg(not(feature = "qualification"))]
    fn media(&self) -> crate::block::Media {
        crate::block::Media::Fixed
    }

    fn statistics(&self) -> Option<[u64; 4]> {
        self.statistics.sample()
    }

    fn geometry(&self) -> Geometry {
        self.geometry
    }

    fn read(&self, mut first: u64, dest: &mut [u8]) -> Result<(), BlockError> {
        self.geometry.sector(first, dest.len())?;
        for chunk in dest.chunks_mut(PAGE as usize) {
            let len = chunk.len();
            self.execute(first, Transfer::Read(chunk))
                .map_err(WriteError::cause)?;
            first += len as u64 / 512;
        }
        self.statistics.complete(false, dest.len());
        Ok(())
    }

    fn write(&self, mut first: u64, src: &[u8]) -> Result<(), WriteError> {
        self.geometry
            .sector(first, src.len())
            .map_err(WriteError::NotSubmitted)?;
        let initial = first;
        for chunk in src.chunks(PAGE as usize) {
            self.execute(first, Transfer::Write(chunk))
                .map_err(|error| {
                    if first == initial {
                        error
                    } else {
                        WriteError::MayHaveWritten(error.cause())
                    }
                })?;
            first += chunk.len() as u64 / 512;
        }
        self.statistics.complete(true, src.len());
        Ok(())
    }

    fn flush(&self) -> Result<(), BlockError> {
        let _flush = lock_controller(&self.flush_gate).map_err(lock_error)?;
        self.controller.cleanup().flush_pending = true;
        let result = self.execute(0, Transfer::Flush).map_err(WriteError::cause);
        self.controller.cleanup().flush_pending = false;
        result
    }
}
