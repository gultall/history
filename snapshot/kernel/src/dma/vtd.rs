//! Boot-time legacy VT-d setup. Each PCI requester has a private second-stage
//! translation. Unit tables are installed once, before any attached device
//! starts. Fault records are attributed to their requester domains, while
//! unit-wide overflow or register-invalidation errors latch the unit failed
//! and keep the retiring requester's backing pinned. Backing is recycled only
//! after acknowledged retirement.
use super::{Access, Page};
use crate::{
    clock,
    heap::Owned,
    memory::{self, Frame, dma_page::DmaPage},
    pci::{Function, Region},
    sync::Lock,
};
use core::sync::atomic::{AtomicBool, Ordering, fence};
use gultall_core::{
    Error, PAGE,
    dmar::{Dmar, FAULT_STATUS_UNIT_FAILURE, Unit, fault_records, fault_source},
};

const CAP: u64 = 0x08;
const ECAP: u64 = 0x10;
const GCMD: u64 = 0x18;
const GSTS: u64 = 0x1c;
const RTADDR: u64 = 0x20;
const CCMD: u64 = 0x28;
const FSTS: u64 = 0x34;
const FECTL: u64 = 0x38;
const TE: u32 = 1 << 31;
const SRTP: u32 = 1 << 30;
const QIE: u32 = 1 << 26;
const IRE: u32 = 1 << 25;
const PAGE_MASK: u64 = 0x000f_ffff_ffff_f000;
const INJECT_TIMEOUT: u8 = 1;
const INJECT_REJECTED: u8 = 2;

#[cfg(feature = "m27-vtd-tests")]
#[derive(Clone, Copy)]
pub(crate) enum InjectedInvalidation {
    Timeout = 1,
    Rejected = 2,
}

struct PageNode {
    page: DmaPage,
    next: Option<Owned<Self>>,
}

pub(super) struct Backing {
    limit: u64,
    head: Option<Owned<PageNode>>,
}

impl Backing {
    pub(super) fn new(limit: u64) -> Self {
        Self { limit, head: None }
    }

    pub(super) fn fund(&mut self) -> Result<u64, Error> {
        self.fund_page().map(|(physical, _)| physical)
    }

    pub(super) fn fund_page(&mut self) -> Result<(u64, u64), Error> {
        let frame = Frame::alloc()?;
        let physical = frame.physical().value();
        if physical >= self.limit {
            return Err(Error::Unsupported);
        }
        let page = DmaPage::map(frame)?;
        let cpu = page.ptr::<u8>() as u64;
        let mut node = Owned::new(PageNode { page, next: None })?;
        node.next = self.head.take();
        self.head = Some(node);
        Ok((physical, cpu))
    }

    fn flush(&self, line_bytes: usize) {
        let mut node = self.head.as_deref();
        while let Some(page) = node {
            for offset in (0..PAGE as usize).step_by(line_bytes) {
                // SAFETY: CPU feature and line size checked at construction.
                // All addresses belong to a live frame of this allocation.
                unsafe { core::arch::x86_64::_mm_clflush(page.page.ptr::<u8>().add(offset)) };
            }
            node = page.next.as_deref();
        }
    }
}

impl Drop for Backing {
    fn drop(&mut self) {
        while let Some(mut node) = self.head.take() {
            self.head = node.next.take();
        }
    }
}

pub(super) fn get(table: u64, slot: usize) -> u64 {
    debug_assert!(slot < 512);
    // SAFETY: callers only use their privately owned tables before activation.
    unsafe { memory::access_frame(table, false, |page| page.cast::<u64>().add(slot).read()) }
}

pub(super) fn set(table: u64, slot: usize, value: u64) {
    debug_assert!(slot < 512);
    // SAFETY: callers exclusively own this table until unit activation.
    unsafe {
        memory::access_frame(table, true, |page| {
            page.cast::<u64>().add(slot).write(value)
        });
    }
}

/// A private, unpublished collection of mappings for one function.
pub(crate) struct Domain {
    key: u64,
    function: Function,
    unit: Unit,
    next_iova: u64,
    pml4: u64,
    backing: Backing,
}

/// Proof that the matching requester context was installed by an active
/// platform. Queue backing is reachable until the requester is retired.
pub(crate) struct ActiveDomain {
    unit: &'static Remapper,
    entry: &'static Attached,
}

impl ActiveDomain {
    pub(crate) fn owns(&self, function: Function, page: &Page) -> bool {
        self.entry.function.0 == function.0
            && self.entry.key == page.domain_id
            && !self.entry.retired.load(Ordering::Acquire)
    }

    pub(crate) fn fault_status(&self) -> u32 {
        let mut failed = self.unit.faults.lock();
        self.unit.poll_faults(&mut failed);
        let unit_failed = *failed || self.unit.invalidation_failed.load(Ordering::Acquire);
        u32::from(unit_failed) | (u32::from(self.entry.faulted.load(Ordering::Acquire)) << 1)
    }

    #[cfg(feature = "m27-vtd-tests")]
    pub(crate) fn clear_faults(&self) {
        let mut failed = self.unit.faults.lock();
        self.unit.clear_fault_log();
        *failed = false;
        self.entry.faulted.store(false, Ordering::Release);
    }

    /// Diagnostic only: fail the next register invalidation on this unit.
    #[cfg(feature = "m27-vtd-tests")]
    pub(crate) fn inject_invalidation_failure(&self, failure: InjectedInvalidation) {
        self.unit.injected.store(failure as u8, Ordering::Release);
    }

    /// Revoke the requester context and invalidate hardware caches. Reclaim
    /// the DMA backing only after both controller quiescence and VT-d drains.
    ///
    /// # Errors
    /// Returns `Error::Timeout` or `Error::Unsupported` if register
    /// invalidation fails, or `Error::Unsupported` if the unit already latched
    /// an invalidation failure. A failed invalidation latches on this unit so
    /// sibling domains report a unit fault, keeps this requester's DMA backing
    /// pinned, and keeps repeated retirement of this requester failing; domains
    /// whose retirement already completed earlier continue returning `Ok(())`.
    ///
    /// # Safety
    /// The caller exclusively owns the device and its pages. No CPU may use
    /// any page from this domain after the call. For quiesced=true the caller
    /// has observed the controller stop or reset and disabled bus mastering.
    pub(crate) unsafe fn retire(&self, quiesced: bool) -> Result<(), Error> {
        let invalidation = self.unit.invalidation.lock();
        if self.entry.retired.swap(true, Ordering::AcqRel) {
            return if self.entry.uncertain.load(Ordering::Acquire) {
                Err(Error::Unsupported)
            } else {
                Ok(())
            };
        }
        let entry = self.entry.context;
        // SAFETY: this context slot is unique to the requester. The unit
        // lock serializes writes and context/IOTLB invalidation commands.
        unsafe {
            memory::access_frame(entry & PAGE_MASK, true, |page| {
                let ptr = page.add((entry & (PAGE - 1)) as usize).cast::<u64>();
                ptr.write_volatile(0);
                core::arch::x86_64::_mm_clflush(ptr.cast());
            });
        }
        fence(Ordering::SeqCst);
        let result = self.unit.invalidate();
        if result.is_err() {
            self.unit.invalidation_failed.store(true, Ordering::Release);
        }
        if self.unit.invalidation_failed.load(Ordering::Acquire) {
            // Stale translations may still reach this domain's pages.
            self.entry.uncertain.store(true, Ordering::Release);
            return Err(result.err().unwrap_or(Error::Unsupported));
        }
        drop(invalidation);
        if quiesced && self.unit.drains == 3 << 48 {
            let frames = self.entry.backing.lock().take();
            drop(frames);
        }
        Ok(())
    }
}

struct Remapper {
    unit: Unit,
    regs: Region,
    iotlb: u64,
    fault_records: (u64, u64),
    drains: u64,
    /// Serializes context writes and register invalidation on this unit.
    invalidation: Lock<()>,
    /// Sticky: a register invalidation timed out or reported rejection, so this
    /// unit's translation caches can no longer be proven current. Set while
    /// holding `invalidation`.
    invalidation_failed: AtomicBool,
    #[cfg(feature = "m27-vtd-tests")]
    injected: core::sync::atomic::AtomicU8,
    faults: Lock<bool>,
    next_id: u32,
    ids: u32,
    root: u64,
    tables: Backing,
    domains: Option<Owned<Attached>>,
    next: Option<Owned<Self>>,
}

struct Attached {
    key: u64,
    function: Function,
    context: u64,
    retired: AtomicBool,
    /// Retirement did not complete and DMA backing stays pinned.
    uncertain: AtomicBool,
    faulted: AtomicBool,
    backing: Lock<Option<Backing>>,
    next: Option<Owned<Self>>,
}

impl Drop for Remapper {
    fn drop(&mut self) {
        while let Some(mut domain) = self.domains.take() {
            self.domains = domain.next.take();
        }
        while let Some(mut unit) = self.next.take() {
            self.next = unit.next.take();
        }
    }
}

pub(crate) struct Platform<'a> {
    dmar: Dmar<'a>,
    line_bytes: usize,
    remappers: Option<Owned<Remapper>>,
}

pub(crate) struct ActivePlatform {
    remappers: Option<&'static Remapper>,
}

pub(super) fn wait(mut ready: impl FnMut() -> bool) -> Result<(), Error> {
    let deadline = clock::monotonic_ns()?
        .checked_add(100_000_000)
        .ok_or(Error::Invalid)?;
    loop {
        if ready() {
            return Ok(());
        }
        if clock::monotonic_ns()? >= deadline {
            return Err(Error::Timeout);
        }
        core::hint::spin_loop();
    }
}

impl<'a> Platform<'a> {
    pub(crate) fn new(table: &'a [u8]) -> Result<Self, Error> {
        let dmar = Dmar::parse(table)?;
        let line_bytes = flush_line_size(dmar.host_width)?;
        Ok(Self {
            dmar,
            line_bytes,
            remappers: None,
        })
    }

    fn requester_unit(&self, function: Function) -> Result<Unit, Error> {
        self.dmar.unit_for(0, (function.0 >> 8) as u16, |rid| {
            let bridge = Function(u32::from(rid) << 8);
            if bridge.word(0) == 0xffff || bridge.byte(14) & 0x7f != 1 {
                return None;
            }
            Some((bridge.byte(0x19), bridge.byte(0x1a)))
        })
    }

    pub(crate) fn domain(&self, function: Function) -> Result<Domain, Error> {
        #[cfg(not(feature = "qualification"))]
        if function.read(8) >> 8 == gultall_core::pci::XHCI_CLASS
            && function.transactions_pending().is_none()
            && crate::pci::has_conventional_upstream(function)
        {
            // A PCI bridge may replace a conventional endpoint's requester
            // ID. This backend currently publishes only its own BDF context.
            return Err(Error::Unsupported);
        }
        let unit = self.requester_unit(function)?;
        let key = super::next_key()?;
        let mut backing = Backing::new(1 << self.dmar.host_width);
        let pml4 = backing.fund()?;
        Ok(Domain {
            key,
            function,
            unit,
            next_iova: PAGE,
            pml4,
            backing,
        })
    }

    /// Transfer a funded domain to its unit. Failure releases its unpublished
    /// DMA memory. An unpopulated context never admits device DMA.
    pub(crate) fn attach(&mut self, domain: Domain) -> Result<(), Error> {
        self.remapper(domain.unit)?.attach(domain)
    }

    fn remapper(&mut self, target: Unit) -> Result<&mut Remapper, Error> {
        let mut units = &mut self.remappers;
        loop {
            match units {
                Some(unit) => {
                    if unit.unit.base == target.base {
                        return Ok(unit);
                    }
                    units = &mut unit.next;
                }
                slot @ None => {
                    return Ok(slot.insert(Owned::new(Remapper::new(
                        target,
                        1 << self.dmar.host_width,
                    )?)?));
                }
            }
        }
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn require_handoff_drain(&mut self, function: Function) -> Result<(), Error> {
        let unit = self.requester_unit(function)?;
        // Reserve the covering unit even if the requester gets no context.
        // Activation drains it before publishing any new DMA permissions.
        if !unit.include_all {
            return Err(Error::Unsupported);
        }
        let remapper = self.remapper(unit)?;
        if remapper.drains != 3 << 48 {
            return Err(Error::Unsupported);
        }
        remapper.check_quiescent()
    }

    /// # Safety
    /// The BSP must own all affected PCI functions, with firmware I/O ended
    /// and bus masters stopped and drained. No driver may start until success.
    pub(crate) unsafe fn activate(mut self) -> Result<ActivePlatform, Error> {
        let mut current = self.remappers.as_deref();
        while let Some(unit) = current {
            unit.check_quiescent()?;
            unit.tables.flush(self.line_bytes);
            let mut domains = unit.domains.as_deref();
            while let Some(entry) = domains {
                entry
                    .backing
                    .lock()
                    .as_ref()
                    .unwrap()
                    .flush(self.line_bytes);
                domains = entry.next.as_deref();
            }
            current = unit.next.as_deref();
        }
        fence(Ordering::SeqCst);
        let remappers = self.remappers.take();
        let mut current = remappers.as_deref();
        while let Some(unit) = current {
            if let Err(error) = unit.enable() {
                // Hardware may still reference tables after a failed command.
                core::mem::forget(remappers);
                return Err(error);
            }
            current = unit.next.as_deref();
        }
        let root = remappers.as_deref().map(core::ptr::from_ref);
        core::mem::forget(remappers);
        // SAFETY: once installed, the unit list and root/context tables
        // remain mapped and permanently owned by the platform.
        let remappers = root.map(|root| unsafe { &*root });
        Ok(ActivePlatform { remappers })
    }
}

fn flush_line_size(width: u16) -> Result<usize, Error> {
    let leaf = core::arch::x86_64::__cpuid(1);
    let line_bytes = ((leaf.ebx >> 8) & 0xff) as usize * 8;
    if leaf.edx & (1 << 19) == 0
        || !line_bytes.is_power_of_two()
        || line_bytes > PAGE as usize
        || !(32..=52).contains(&width)
    {
        return Err(Error::Unsupported);
    }
    Ok(line_bytes)
}

impl ActivePlatform {
    pub(crate) fn domain(&self, function: Function) -> Option<ActiveDomain> {
        let mut current = self.remappers;
        while let Some(unit) = current {
            let mut domains = unit.domains.as_deref();
            while let Some(entry) = domains {
                if entry.function.0 == function.0 && !entry.retired.load(Ordering::Acquire) {
                    return Some(ActiveDomain { unit, entry });
                }
                domains = entry.next.as_deref();
            }
            current = unit.next.as_deref();
        }
        None
    }
}

impl Remapper {
    fn new(unit: Unit, limit: u64) -> Result<Self, Error> {
        let regs = registers(unit)?;
        let (cap, iotlb) = capabilities(regs)?;
        let fault_records = fault_records(cap);
        if fault_records.0 < 0x40
            || fault_records
                .0
                .checked_add(fault_records.1 * 16)
                .is_none_or(|end| end > regs.len)
        {
            return Err(Error::Invalid);
        }
        let mut tables = Backing::new(limit);
        let root = tables.fund()?;
        Ok(Self {
            unit,
            regs,
            iotlb,
            fault_records,
            drains: ((cap >> 54) & 3) << 48,
            invalidation: Lock::new(()),
            invalidation_failed: AtomicBool::new(false),
            #[cfg(feature = "m27-vtd-tests")]
            injected: core::sync::atomic::AtomicU8::new(0),
            faults: Lock::new(false),
            next_id: 1,
            ids: (1u32 << (4 + 2 * (cap & 7))).min(1 << 16),
            root,
            tables,
            domains: None,
            next: None,
        })
    }

    fn clear_fault_log(&self) {
        let (first, count) = self.fault_records;
        for index in 0..count {
            self.regs.w64(first + index * 16 + 8, 1 << 63);
        }
        self.regs.w32(FSTS, FAULT_STATUS_UNIT_FAILURE);
    }

    fn poll_faults(&self, failed: &mut bool) {
        if self.regs.r32(FSTS) & FAULT_STATUS_UNIT_FAILURE != 0 {
            *failed = true;
        }
        let (first, count) = self.fault_records;
        for index in 0..count {
            let upper = first + index * 16 + 8;
            let Some(source) = fault_source(self.regs.r64(upper)) else {
                continue;
            };
            // Attribute matching records to their requester domain, including
            // retired entries. Records from requesters without an attached
            // domain are cleared and ignored, matching the AMD-Vi backend.
            let mut domains = self.domains.as_deref();
            while let Some(entry) = domains {
                if (entry.function.0 >> 8) as u16 == source {
                    entry.faulted.store(true, Ordering::Release);
                    break;
                }
                domains = entry.next.as_deref();
            }
            self.regs.w64(upper, 1 << 63);
        }
    }

    fn attach(&mut self, domain: Domain) -> Result<(), Error> {
        if self.next_id >= self.ids {
            return Err(Error::Exhausted);
        }
        let bus = ((domain.function.0 >> 16) & 0xff) as usize;
        let devfn = ((domain.function.0 >> 8) & 0xff) as usize;
        let mut context = get(self.root, 2 * bus) & PAGE_MASK;
        if context == 0 {
            context = self.tables.fund()?;
            set(self.root, 2 * bus, context | 1);
        }
        if get(context, 2 * devfn) != 0 {
            return Err(Error::Invalid);
        }
        let mut entry = Owned::new(Attached {
            key: domain.key,
            function: domain.function,
            context: context + (16 * devfn) as u64,
            retired: AtomicBool::new(false),
            uncertain: AtomicBool::new(false),
            faulted: AtomicBool::new(false),
            backing: Lock::new(Some(domain.backing)),
            next: None,
        })?;
        set(context, 2 * devfn + 1, (u64::from(self.next_id) << 8) | 2);
        set(context, 2 * devfn, domain.pml4 | 1);
        self.next_id += 1;
        entry.next = self.domains.take();
        self.domains = Some(entry);
        Ok(())
    }

    fn check_quiescent(&self) -> Result<(), Error> {
        if self.regs.r32(GSTS) & (TE | QIE | IRE) != 0 {
            return Err(Error::Unsupported);
        }
        let mut domains = self.domains.as_deref();
        while let Some(entry) = domains {
            if entry.function.word(4) & 4 != 0 {
                return Err(Error::Unsupported);
            }
            domains = entry.next.as_deref();
        }
        Ok(())
    }

    fn enable(&self) -> Result<(), Error> {
        let regs = self.regs;
        regs.w32(FECTL, 1 << 31);
        // Records that predate translation cannot belong to the domains being published.
        self.clear_fault_log();
        regs.w64(RTADDR, self.root);
        regs.w32(GCMD, SRTP);
        wait(|| regs.r32(GSTS) & SRTP != 0)?;
        self.invalidate()?;
        regs.w32(GCMD, TE);
        wait(|| regs.r32(GSTS) & TE != 0)
    }

    #[cfg(feature = "m27-vtd-tests")]
    fn take_injected(&self) -> u8 {
        self.injected.swap(0, Ordering::AcqRel)
    }

    #[cfg(not(feature = "m27-vtd-tests"))]
    fn take_injected(&self) -> u8 {
        0
    }

    fn invalidate(&self) -> Result<(), Error> {
        let injected = self.take_injected();
        let regs = self.regs;
        wait(|| regs.r64(CCMD) & (1 << 63) == 0 && regs.r64(self.iotlb) & (1 << 63) == 0)?;
        regs.w64(CCMD, (1 << 63) | (1 << 61));
        wait(|| injected != INJECT_TIMEOUT && regs.r64(CCMD) & (1 << 63) == 0)?;
        if (regs.r64(CCMD) >> 59) & 3 != 1 || injected == INJECT_REJECTED {
            return Err(Error::Unsupported);
        }
        regs.w64(self.iotlb, (1 << 63) | (1 << 60) | self.drains);
        wait(|| regs.r64(self.iotlb) & (1 << 63) == 0)?;
        if (regs.r64(self.iotlb) >> 57) & 7 != 1 {
            return Err(Error::Unsupported);
        }
        Ok(())
    }
}

impl Domain {
    /// Allocate one coherent page while the mappings remain unpublished.
    pub(crate) fn page(&mut self, access: Access) -> Result<Page, Error> {
        let iova = self.next_iova;
        if iova >= 1 << 32 {
            return Err(Error::Exhausted);
        }
        let mut table = self.pml4;
        for shift in [39, 30, 21] {
            let slot = ((iova >> shift) & 511) as usize;
            let child = get(table, slot);
            table = if child == 0 {
                let frame = self.backing.fund()?;
                set(table, slot, frame | 3);
                frame
            } else {
                child & PAGE_MASK
            };
        }
        let (data, cpu) = self.backing.fund_page()?;
        set(table, ((iova >> 12) & 511) as usize, data | access.bits());
        self.next_iova += PAGE;
        Ok(Page {
            domain_id: self.key,
            iova,
            cpu,
        })
    }
}

fn registers(unit: Unit) -> Result<Region, Error> {
    Ok(Region {
        base: memory::device_map(unit.base, unit.register_bytes)?,
        len: unit.register_bytes,
    })
}

fn capabilities(regs: Region) -> Result<(u64, u64), Error> {
    let major = (regs.r32(0) >> 4) & 15;
    let cap = regs.r64(CAP);
    let ecap = regs.r64(ECAP);
    let iotlb = ((ecap >> 8) & 0x3ff) * 16 + 8;
    if !(1..=5).contains(&major) || iotlb < 0x48 || iotlb + 8 > regs.len {
        return Err(Error::Invalid);
    }
    if cap & (1 << 10) == 0 || ((cap >> 16) & 63) + 1 < 32 {
        return Err(Error::Unsupported);
    }
    Ok((cap, iotlb))
}

#[cfg(not(feature = "qualification"))]
pub(super) fn unusable_inactive(table: &[u8]) -> Result<bool, Error> {
    let dmar = Dmar::parse(table)?;
    let usable_cpu = flush_line_size(dmar.host_width).is_ok();
    let mut units = dmar.units().peekable();
    if units.peek().is_none() {
        return Err(Error::Invalid);
    }
    for unit in units {
        let regs = registers(unit)?;
        if regs.r32(GSTS) & (TE | QIE | IRE) != 0 {
            return Ok(false);
        }
        match capabilities(regs) {
            Ok(_) if usable_cpu => return Ok(false),
            Ok(_) | Err(Error::Unsupported) => (),
            Err(error) => return Err(error),
        }
    }
    Ok(true)
}
