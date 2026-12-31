//! AMD-Vi host translation, using the legacy (v1) I/O page-table format.
//! Unit setup, command completion and release follow AMD publication 48882.
use super::{
    Access, Page, next_key,
    vtd::{Backing, get, set, wait},
};
use crate::{
    boot,
    heap::Owned,
    memory::{self, BootFrameRange, dma_page::DmaPage},
    pci::{Function, Region},
    sync::Lock,
};
use core::sync::atomic::{AtomicBool, Ordering, fence};
use gultall_core::{
    Error, PAGE,
    ivrs::{Entry, Ivrs, MemoryRule, Unit, UnitId},
};

const DEVICE_TABLE: u64 = 0x0000;
const COMMAND_BASE: u64 = 0x0008;
const EVENT_BASE: u64 = 0x0010;
const CONTROL: u64 = 0x0018;
const EXCLUSION_BASE: u64 = 0x0020;
const EFR: u64 = 0x0030;
const COMMAND_HEAD: u64 = 0x2000;
const COMMAND_TAIL: u64 = 0x2008;
const EVENT_HEAD: u64 = 0x2010;
const EVENT_TAIL: u64 = 0x2018;
const STATUS: u64 = 0x2020;
const MMIO_BYTES: u64 = 0x4000;
const IOMMU_EN: u64 = 1;
const EVENT_EN: u64 = 1 << 2;
const COHERENT: u64 = 1 << 10;
const COMMAND_EN: u64 = 1 << 12;
const RUN_BITS: u64 = (1 << 3) | (1 << 4);
const OTHER_LOG_ENABLE: u64 = (1 << 13) | (1 << 28); // PPR and guest APIC.
const OTHER_LOG_RUNNING: u64 = (1 << 7) | (1 << 8);
const EVENT_OVERFLOW: u64 = 1;
const PHYSICAL_LIMIT: u64 = 1 << 46;
const PAGE_MASK: u64 = 0x000f_ffff_ffff_f000;
const RW: u64 = 3 << 61;
const VALID: u64 = 1;
const DTE_TRANSLATION_VALID: u64 = 2;
const BLOCKED: u64 = VALID | DTE_TRANSLATION_VALID;
const TABLE_LEVELS: u64 = 3;
const QUEUE_BYTES: u64 = PAGE;
const QUEUE_SIZE: u64 = 8 << 56; // 256 sixteen-byte records.
const EFR_INVALIDATE_ALL: u64 = 1 << 6;

pub(crate) struct Platform<'a> {
    ivrs: Ivrs<'a>,
    units: Option<Owned<Remapper>>,
}

pub(crate) struct Domain {
    unit: UnitId,
    function: Function,
    requester: u16,
    key: u64,
    root: u64,
    next_iova: u64,
    backing: Backing,
}

impl Domain {
    fn leaf(&mut self, iova: u64) -> Result<(u64, usize), Error> {
        let mut table = self.root;
        for (shift, next_level) in [(30, 2), (21, 1)] {
            let slot = ((iova >> shift) & 511) as usize;
            let child = get(table, slot);
            table = if child == 0 {
                let frame = self.backing.fund()?;
                set(table, slot, frame | (next_level << 9) | RW | VALID);
                frame
            } else {
                child & PAGE_MASK
            };
        }
        Ok((table, ((iova >> 12) & 511) as usize))
    }

    fn map_reserved(&mut self, rule: &MemoryRule) -> Result<(), Error> {
        let end = rule.base.checked_add(rule.length).ok_or(Error::Invalid)?;
        // Keep firmware ranges outside the page allocator. An exclusion is
        // represented by identity PTEs for this requester alone.
        if end > 1 << 39 || !firmware_reserved(rule.base, end) {
            return Err(Error::Unsupported);
        }
        let access = match rule.flags {
            8 => RW,
            3 | 5 | 7 => u64::from((rule.flags >> 1) & 3) << 61,
            _ => return Err(Error::Unsupported),
        };
        for address in (rule.base..end).step_by(PAGE as usize) {
            let (table, slot) = self.leaf(address)?;
            let mapping = address | access | VALID;
            let existing = get(table, slot);
            if existing != 0 && existing != mapping {
                return Err(Error::Unsupported);
            }
            set(table, slot, mapping);
        }
        Ok(())
    }

    pub(super) fn page(&mut self, access: Access) -> Result<Page, Error> {
        while self.next_iova < 1 << 32 {
            let iova = self.next_iova;
            let (table, slot) = self.leaf(iova)?;
            self.next_iova += PAGE;
            if get(table, slot) == 0 {
                let (physical, cpu) = self.backing.fund_page()?;
                set(table, slot, physical | (access.bits() << 61) | VALID);
                return Ok(Page {
                    domain_id: self.key,
                    iova,
                    cpu,
                });
            }
        }
        Err(Error::Exhausted)
    }
}

fn firmware_reserved(base: u64, end: u64) -> bool {
    let mut covered = base;
    for entry in boot::inventory() {
        let Some(limit) = entry.base.checked_add(entry.len) else {
            return false;
        };
        if limit <= covered {
            continue;
        }
        if entry.base > covered || !matches!(entry.kind, 1 | 3) {
            return false;
        }
        covered = limit;
        if covered >= end {
            return true;
        }
    }
    false
}

struct Config {
    function: Function,
    capability: u16,
    physical_base: u64,
    fixed_decode: bool,
}

impl Config {
    fn registers(&self) -> Result<Region, Error> {
        Ok(Region {
            base: memory::device_map(self.physical_base, MMIO_BYTES)?,
            len: MMIO_BYTES,
        })
    }

    fn decode_enabled(&self) -> bool {
        self.fixed_decode || self.function.read(self.capability + 4) & 1 != 0
    }

    fn enable_decode(&self) -> Result<(), Error> {
        if !self.decode_enabled() {
            self.function
                .write(self.capability + 8, (self.physical_base >> 32) as u32);
            self.function
                .write(self.capability + 4, (self.physical_base as u32) | 1);
        }
        let lo = self.function.read(self.capability + 4);
        let hi = self.function.read(self.capability + 8);
        let base = (u64::from(hi) << 32) | u64::from(lo & !0x3fff);
        if (lo & 1 == 0 && !self.fixed_decode) || base != self.physical_base {
            return Err(Error::Unsupported);
        }
        Ok(())
    }
}

fn config(unit: Unit<'_>) -> Result<Config, Error> {
    let id = unit.id();
    if id.segment != 0 || unit.capability() > 0xf4 {
        return Err(Error::Unsupported);
    }
    let function = Function(u32::from(id.requester) << 8);
    if function.word(0) == 0xffff || function.read(8) >> 8 != 0x08_06_00 {
        return Err(Error::Unsupported);
    }
    let capability = unit.capability();
    if function.read(capability) & 0x7_00ff != 0x3_000f {
        return Err(Error::Unsupported);
    }
    let low = function.read(capability + 4);
    let base = (u64::from(function.read(capability + 8)) << 32) | u64::from(low & !0x3fff);
    // QEMU's synthetic 1022:1419 device leaves Enable clear and read-only
    // while decoding the matching fixed MMIO base. See amdvi_pci_realize.
    let fixed_decode = function.read(0) == 0x1419_1022
        && function.read(0x2c) == 0x1100_1af4
        && core::arch::x86_64::__cpuid(1).ecx & (1 << 31) != 0;
    if !unit.mmio().is_multiple_of(MMIO_BYTES)
        || ((low & 1 != 0 || fixed_decode) && base != unit.mmio())
    {
        return Err(Error::Unsupported);
    }
    Ok(Config {
        function,
        capability,
        physical_base: unit.mmio(),
        fixed_decode,
    })
}

fn inactive(regs: Region) -> bool {
    regs.r64(CONTROL) & (IOMMU_EN | COMMAND_EN | EVENT_EN | OTHER_LOG_ENABLE) == 0
        && regs.r64(STATUS) & (RUN_BITS | OTHER_LOG_RUNNING) == 0
}

/// Validate the IVRS control functions and verify that firmware left their
/// DMA engines idle. The PCI handoff can then leave these functions to AMD-Vi.
pub(super) fn handoff(table: &[u8]) -> Result<Ivrs<'_>, Error> {
    let ivrs = Ivrs::parse(table)?;
    for unit in ivrs.units() {
        let config = config(unit)?;
        let function = config.function;
        if config.decode_enabled() {
            let regs = config.registers()?;
            if !inactive(regs) {
                crate::klog::public!(
                    "AMD-Vi: firmware engines active at {:06x} control={:#x} status={:#x}",
                    function.0,
                    regs.r64(CONTROL),
                    regs.r64(STATUS),
                );
                return Err(Error::Unsupported);
            }
        }
        crate::klog::public!(
            "AMD-Vi: IVRS control function {:06x} idle, PCI command={:#06x}",
            function.0,
            function.word(4),
        );
    }
    Ok(ivrs)
}

pub(super) fn unusable_inactive(table: &[u8]) -> Result<bool, Error> {
    let ivrs = Ivrs::parse(table)?;
    for unit in ivrs.units() {
        let config = config(unit)?;
        // The PCI decode-enable bit is set once until hardware reset. While
        // clear, the OS cannot access the control register through this unit.
        let regs = if config.decode_enabled() {
            let regs = config.registers()?;
            if !inactive(regs) {
                return Ok(false);
            }
            Some(regs)
        } else {
            None
        };
        let efr = unit
            .feature_registers()
            .map(|(efr, _)| efr)
            .or_else(|| regs.map(|regs| regs.r64(EFR)));
        if !unit.host_translation_disabled()
            && !efr.is_some_and(|efr| efr & EFR_INVALIDATE_ALL == 0)
        {
            return Ok(false);
        }
    }
    Ok(true)
}

impl<'a> Platform<'a> {
    pub(super) fn new(table: &'a [u8]) -> Result<Self, Error> {
        Ok(Self {
            ivrs: Ivrs::parse(table)?,
            units: None,
        })
    }

    fn independent_unit(&self, requester: u16) -> Result<Unit<'a>, Error> {
        let mut matched = None;
        for unit in self.ivrs.units().filter(|unit| unit.id().segment == 0) {
            if let Some(route) = unit.pci_route(requester)?
                && matched.replace((unit, route)).is_some()
            {
                return Err(Error::Invalid);
            }
        }
        let (unit, route) = matched.ok_or(Error::Unsupported)?;
        // A per-function domain cannot own a source shared by other requesters.
        // Reject named, special or aliased owners of either identity.
        if route.requester != requester
            || route.settings != 0
            || route.extended != 0
            || unit.entries().any(|entry| match entry {
                Entry::Scope { alias, .. } => alias == Some(requester),
                Entry::Special {
                    requester: other, ..
                }
                | Entry::Acpi {
                    requester: other, ..
                } => other == requester,
                Entry::Padding => false,
            })
        {
            return Err(Error::Unsupported);
        }
        Ok(unit)
    }

    pub(super) fn domain(&self, function: Function) -> Result<Domain, Error> {
        let requester = (function.0 >> 8) as u16;
        let unit = self.independent_unit(requester)?;
        let mut backing = Backing::new(PHYSICAL_LIMIT);
        let root = backing.fund()?;
        let mut domain = Domain {
            unit: unit.id(),
            function,
            requester,
            key: next_key()?,
            root,
            next_iova: PAGE,
            backing,
        };
        for rule in self
            .ivrs
            .memory_rules()
            .filter(|rule| rule.applies(unit.id(), requester, requester))
        {
            domain.map_reserved(&rule)?;
        }
        Ok(domain)
    }

    pub(super) fn block_firmware_requesters(&mut self, group: [Function; 2]) -> Result<(), Error> {
        let requesters = group.map(|function| (function.0 >> 8) as u16);
        let (unit, management) = self.ivrs.firmware_deny_policy(requesters)?;
        let remapper = self.remapper(unit)?;
        if remapper.firmware_requesters.is_some() || remapper.domains.is_some() {
            return Err(Error::Invalid);
        }
        remapper.firmware_requesters = Some(requesters);
        for (requester, mode) in requesters.into_iter().zip(management) {
            // DTE SysMgt[105:104] authorizes fabric management messages only.
            // IV stays clear for the shared IOAPIC/HPET interrupt path.
            remapper.dte(
                requester,
                Remapper::deny_dte(&remapper.deny),
                u64::from(mode) << 40,
            );
        }
        Ok(())
    }

    fn remapper(&mut self, id: UnitId) -> Result<&mut Remapper, Error> {
        let mut units = &mut self.units;
        loop {
            match units {
                Some(unit) => {
                    if unit.id == id {
                        return Ok(unit);
                    }
                    units = &mut unit.next;
                }
                None => {
                    let unit = self
                        .ivrs
                        .units()
                        .find(|unit| unit.id() == id)
                        .ok_or(Error::Invalid)?;
                    return Ok(units.insert(Owned::new(Remapper::new(unit)?)?));
                }
            }
        }
    }

    pub(super) fn attach(&mut self, domain: Domain) -> Result<(), Error> {
        self.remapper(domain.unit)?.attach(domain)
    }

    /// The caller has stopped and drained ordinary requesters. Any integrated
    /// firmware group enrolled above has no active DMA consumer and retains
    /// the deny entries from the moment the remapper is enabled.
    pub(super) unsafe fn activate(mut self) -> Result<ActivePlatform, Error> {
        let mut current = self.units.as_deref();
        while let Some(unit) = current {
            unit.check_quiescent()?;
            current = unit.next.as_deref();
        }
        fence(Ordering::SeqCst);
        let owned = self.units.take();
        current = owned.as_deref();
        while let Some(unit) = current {
            if let Err(error) = unit.enable() {
                // Once registers were written, every possibly published owner stays pinned.
                core::mem::forget(owned);
                return Err(error);
            }
            current = unit.next.as_deref();
        }
        let root = owned.as_deref().map(core::ptr::from_ref);
        core::mem::forget(owned);
        // SAFETY: hardware-published tables and their Rust owners stay pinned.
        Ok(ActivePlatform(root.map(|root| unsafe { &*root })))
    }
}

struct Remapper {
    id: UnitId,
    config: Config,
    regs: Region,
    efr: Option<u64>,
    table: BootFrameRange,
    deny: DmaPage,
    command: DmaPage,
    event: DmaPage,
    completion: DmaPage,
    operator: Lock<Operator>,
    firmware_requesters: Option<[u16; 2]>,
    domains: Option<Owned<Attached>>,
    next: Option<Owned<Self>>,
}

struct Operator {
    command_tail: u64,
    event_head: u64,
    failed: bool,
}

struct Attached {
    function: Function,
    requester: u16,
    key: u64,
    retired: AtomicBool,
    faulted: AtomicBool,
    backing: Lock<Option<Backing>>,
    next: Option<Owned<Self>>,
}

fn domains(head: Option<&Attached>) -> impl Iterator<Item = &Attached> {
    core::iter::successors(head, |entry| entry.next.as_deref())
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

impl Remapper {
    fn new(unit: Unit<'_>) -> Result<Self, Error> {
        let config = config(unit)?;
        let regs = config.registers()?;
        let efr = unit.feature_registers().map(|(efr, _)| efr);
        if unit.host_translation_disabled() || efr.is_some_and(|efr| efr & EFR_INVALIDATE_ALL == 0)
        {
            return Err(Error::Unsupported);
        }
        // The unsegmented table covers all 16-bit requester IDs. This includes
        // IDs with no published owner, whose entries deny DMA.
        let table = BootFrameRange::allocate(Self::TABLE_PAGES, PHYSICAL_LIMIT)?;
        let deny = Self::control_page()?;
        let deny_dte = Self::deny_dte(&deny);
        for index in 0..Self::TABLE_PAGES {
            // SAFETY: the range owns all frames and hardware has not seen its base.
            unsafe {
                memory::access_frame(table.base() + index * PAGE, true, |page| {
                    for slot in (0..PAGE as usize / 8).step_by(4) {
                        page.cast::<u64>().add(slot).write(deny_dte);
                    }
                })
            };
        }
        Ok(Self {
            id: unit.id(),
            config,
            regs,
            efr,
            table,
            deny,
            command: Self::control_page()?,
            event: Self::control_page()?,
            completion: Self::control_page()?,
            operator: Lock::new(Operator {
                command_tail: 0,
                event_head: 0,
                failed: false,
            }),
            firmware_requesters: None,
            domains: None,
            next: None,
        })
    }

    const TABLE_PAGES: u64 = (1 << 16) * 32 / PAGE;

    fn control_page() -> Result<DmaPage, Error> {
        let frame = memory::Frame::alloc()?;
        if frame.physical().value() >= PHYSICAL_LIMIT {
            return Err(Error::Unsupported);
        }
        DmaPage::map(frame)
    }

    fn deny_dte(deny: &DmaPage) -> u64 {
        // Keep translation selected while denying both access directions.
        // An empty owned table also leaves no valid translation to cache.
        deny.physical().value() | (1 << 9) | BLOCKED
    }

    fn dte(&self, requester: u16, first: u64, second: u64) {
        let offset = u64::from(requester) * 32;
        // SAFETY: offset is within the unit's pinned table. Before activation
        // the table is private. Retirement is serialized and blocks each DTE
        // with an aligned write of its first qword before invalidation.
        unsafe {
            memory::access_frame(self.table.base() + (offset & !(PAGE - 1)), true, |page| {
                let words = page.add((offset & (PAGE - 1)) as usize).cast::<u64>();
                words.add(1).write_volatile(second);
                words.write_volatile(first);
            })
        };
    }

    fn attach(&mut self, domain: Domain) -> Result<(), Error> {
        if self
            .firmware_requesters
            .is_some_and(|group| group.contains(&domain.requester))
            || domains(self.domains.as_deref()).any(|entry| entry.requester == domain.requester)
        {
            return Err(Error::Invalid);
        }
        let mut entry = Owned::new(Attached {
            function: domain.function,
            requester: domain.requester,
            key: domain.key,
            retired: AtomicBool::new(false),
            faulted: AtomicBool::new(false),
            backing: Lock::new(Some(domain.backing)),
            next: None,
        })?;
        self.dte(
            domain.requester,
            domain.root | (TABLE_LEVELS << 9) | RW | BLOCKED,
            u64::from(domain.requester),
        );
        entry.next = self.domains.take();
        self.domains = Some(entry);
        Ok(())
    }

    fn check_quiescent(&self) -> Result<(), Error> {
        if (self.config.decode_enabled() && !inactive(self.regs))
            || domains(self.domains.as_deref()).any(|entry| entry.function.word(4) & 4 != 0)
        {
            return Err(Error::Unsupported);
        }
        Ok(())
    }

    fn enable(&self) -> Result<(), Error> {
        let regs = self.regs;
        self.config.enable_decode()?;
        if self.config.fixed_decode {
            crate::klog::public!("AMD-Vi: using read-only fixed MMIO decode on QEMU");
        }
        if !inactive(regs) || self.efr.unwrap_or_else(|| regs.r64(EFR)) & EFR_INVALIDATE_ALL == 0 {
            return Err(Error::Unsupported);
        }
        regs.w64(STATUS, EVENT_OVERFLOW | 2);
        regs.w64(DEVICE_TABLE, self.table.base() | (Self::TABLE_PAGES - 1));
        regs.w64(COMMAND_BASE, self.command.physical().value() | QUEUE_SIZE);
        regs.w64(EVENT_BASE, self.event.physical().value() | QUEUE_SIZE);
        regs.w64(COMMAND_HEAD, 0);
        regs.w64(COMMAND_TAIL, 0);
        regs.w64(EVENT_HEAD, 0);
        regs.w64(EVENT_TAIL, 0);
        regs.w64(EXCLUSION_BASE, 0);
        let control = IOMMU_EN | COMMAND_EN | EVENT_EN | COHERENT;
        regs.w64(CONTROL, control);
        wait(|| regs.r64(CONTROL) & control == control && regs.r64(STATUS) & RUN_BITS == RUN_BITS)?;
        if regs.r64(DEVICE_TABLE) != self.table.base() | (Self::TABLE_PAGES - 1)
            || regs.r64(EXCLUSION_BASE) & 1 != 0
        {
            return Err(Error::Unsupported);
        }
        let mut operator = self.operator.lock();
        self.submit(&mut operator, &[[0, 8 << 28, 0, 0]])?;
        if let Some([smbus, lpc]) = self.firmware_requesters {
            self.submit(
                &mut operator,
                &[
                    [u32::from(smbus), 2 << 28, 0, 0],
                    [u32::from(lpc), 2 << 28, 0, 0],
                ],
            )?;
            crate::klog::public!(
                "AMD-Vi: FCH LPC/SMBus DMA blocked for requesters {lpc:04x} and {smbus:04x}"
            );
        }
        // Publish each attached DTE explicitly. QEMU updates the emulated
        // requester's translated address space on its DTE invalidation.
        for entry in domains(self.domains.as_deref()) {
            self.submit(
                &mut operator,
                &[[u32::from(entry.requester), 2 << 28, 0, 0]],
            )?;
        }
        Ok(())
    }

    fn submit(&self, operator: &mut Operator, commands: &[[u32; 4]]) -> Result<(), Error> {
        if operator.failed {
            return Err(Error::Unsupported);
        }
        let done = self.completion.ptr::<u64>();
        let completion = self.completion.physical().value();
        let completion_wait = [
            completion as u32 | 1,
            (completion >> 32) as u32 | (1 << 28),
            1,
            0,
        ];
        // SAFETY: the operator lock owns this queue, prior submission completed,
        // and each batch contains at most three records of its 256 slots.
        unsafe {
            done.write_volatile(0);
            for command in commands.iter().chain(core::iter::once(&completion_wait)) {
                self.command
                    .ptr::<[u32; 4]>()
                    .add((operator.command_tail / 16) as usize)
                    .write_volatile(*command);
                operator.command_tail = (operator.command_tail + 16) % QUEUE_BYTES;
            }
        }
        fence(Ordering::SeqCst);
        self.regs.w64(COMMAND_TAIL, operator.command_tail);
        // SAFETY: the unit writes only this dedicated completion word.
        let result = wait(|| unsafe { done.read_volatile() == 1 });
        if result.is_err() {
            operator.failed = true;
        }
        result?;
        self.poll_events(operator);
        if operator.failed {
            Err(Error::Invalid)
        } else {
            Ok(())
        }
    }

    fn poll_events(&self, operator: &mut Operator) {
        let tail = self.regs.r64(EVENT_TAIL);
        if self.regs.r64(STATUS) & EVENT_OVERFLOW != 0
            || tail >= QUEUE_BYTES
            || !tail.is_multiple_of(16)
        {
            operator.failed = true;
            return;
        }
        fence(Ordering::Acquire);
        while operator.event_head != tail {
            // SAFETY: the tail indicates hardware published this record, and
            // the operator lock owns the consumer pointer.
            let entry = unsafe {
                self.event
                    .ptr::<[u32; 4]>()
                    .add((operator.event_head / 16) as usize)
                    .read_volatile()
            };
            match entry[1] >> 28 {
                1..=4 | 7..=9 => {
                    if let Some(domain) = domains(self.domains.as_deref())
                        .find(|domain| domain.requester == entry[0] as u16)
                    {
                        domain.faulted.store(true, Ordering::Release);
                    }
                }
                _ => operator.failed = true,
            }
            operator.event_head = (operator.event_head + 16) % QUEUE_BYTES;
        }
        self.regs.w64(EVENT_HEAD, operator.event_head);
    }
}

pub(crate) struct ActivePlatform(Option<&'static Remapper>);

impl ActivePlatform {
    pub(super) fn domain(&self, function: Function) -> Option<ActiveDomain> {
        let mut current = self.0;
        while let Some(unit) = current {
            if let Some(entry) = domains(unit.domains.as_deref()).find(|entry| {
                entry.function.0 == function.0 && !entry.retired.load(Ordering::Acquire)
            }) {
                return Some(ActiveDomain { unit, entry });
            }
            current = unit.next.as_deref();
        }
        None
    }
}

pub(crate) struct ActiveDomain {
    unit: &'static Remapper,
    entry: &'static Attached,
}

impl ActiveDomain {
    pub(super) fn owns(&self, function: Function, page: &Page) -> bool {
        self.entry.function.0 == function.0
            && self.entry.key == page.domain_id
            && !self.entry.retired.load(Ordering::Acquire)
    }

    pub(super) fn fault_status(&self) -> u32 {
        let mut operator = self.unit.operator.lock();
        self.unit.poll_events(&mut operator);
        u32::from(operator.failed) | (u32::from(self.entry.faulted.load(Ordering::Acquire)) << 1)
    }

    pub(super) fn retire(&self, quiesced: bool) -> Result<(), Error> {
        let mut operator = self.unit.operator.lock();
        if self.entry.retired.swap(true, Ordering::AcqRel) {
            return if operator.failed {
                Err(Error::Unsupported)
            } else {
                Ok(())
            };
        }
        let id = u32::from(self.entry.requester);
        self.unit.dte(
            self.entry.requester,
            Remapper::deny_dte(&self.unit.deny),
            u64::from(id),
        );
        fence(Ordering::SeqCst);
        let invalidate_dte = [id, 2 << 28, 0, 0];
        let invalidate_pages = [0, (3 << 28) | id, 0xffff_f003, 0x7fff_ffff];
        self.unit
            .submit(&mut operator, &[invalidate_dte, invalidate_pages])?;
        drop(operator);
        if quiesced && self.entry.function.word(4) & 4 == 0 {
            drop(self.entry.backing.lock().take());
        }
        Ok(())
    }
}
