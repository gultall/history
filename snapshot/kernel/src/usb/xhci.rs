//! xHCI command and event rings. The BSP owns initialization. No interrupt
//! is enabled during the boot-only command qualification.
mod streams;
pub(super) use streams::Request as UasRequest;

use super::bot::Bulk;
use crate::{
    clock,
    dma::{Access, Domain, Page},
    heap::Owned,
    pci::{Function, Region},
};
use core::sync::atomic::{AtomicBool, Ordering, fence};
use gultall_core::{Error, PAGE};

const TRB_BYTES: usize = 16;
const ENTRIES: usize = PAGE as usize / TRB_BYTES;
const PORTS: u64 = 0x400;
const RUN: u32 = 1;
const RESET: u32 = 2;
const HALTED: u32 = 1;
const NOT_READY: u32 = 1 << 11;
const TRANSFER_COMPLETE: u32 = 32;
const COMMAND_COMPLETE: u32 = 33;
const PORT_CHANGE: u32 = 34;
const STOP_ENDPOINT: u32 = 15;
#[cfg(not(feature = "qualification"))]
const CONTEXT_STATE_ERROR: u32 = 19;
const PORT_CONNECTED: u32 = 1;
const PORT_ENABLED: u32 = 1 << 1;
const PORT_RESET: u32 = 1 << 4;
#[cfg(not(feature = "qualification"))]
const PORT_LINK: u32 = 15 << 5;
const PORT_POWER: u32 = 1 << 9;
#[cfg(not(feature = "qualification"))]
const PORT_LINK_STROBE: u32 = 1 << 16;
const PORT_CONNECTION_CHANGE: u32 = 1 << 17;
const PORT_WARM_RESET_CHANGE: u32 = 1 << 19;
const PORT_RESET_CHANGE: u32 = 1 << 21;
const PORT_LINK_CHANGE: u32 = 1 << 22;
const PORT_WARM_RESET: u32 = 1 << 31;
// PORTSC read/write-sticky fields. Write zero to RW1C and reset bits unless
// acknowledging the indicated event. Writing a one to PED disables the port.
const PORT_KEEP: u32 = (1 << 9) | (3 << 14) | (7 << 25);
#[cfg(not(feature = "qualification"))]
const U0: u32 = 0 << 5;
#[cfg(not(feature = "qualification"))]
const U3: u32 = 3 << 5;
#[cfg(not(feature = "qualification"))]
const RESUME: u32 = 15 << 5;

// MaxPorts and Compatible Port Offset are eight-bit xHCI fields. Index
// zero is unused because the hardware numbers ports from one.
const PORT_IDS: usize = 256;
#[cfg(not(feature = "qualification"))]
pub(super) const HID_PACKET: usize = 64;
#[cfg(not(feature = "qualification"))]
pub(super) const HID_DEPTH: usize = 16;
#[cfg(not(feature = "qualification"))]
const _: () = assert!(2 * HID_DEPTH * HID_PACKET <= PAGE as usize);

#[cfg(not(feature = "qualification"))]
#[derive(Clone, Copy)]
struct HidSlot {
    trb: u64,
    completion: Option<Trb>,
}

#[cfg(not(feature = "qualification"))]
impl HidSlot {
    const fn pending(trb: u64) -> Self {
        Self {
            trb,
            completion: None,
        }
    }

    fn complete(&mut self, event: Trb) {
        self.completion = Some(event);
    }
}

#[cfg(not(feature = "qualification"))]
struct HidTransfer {
    dci: u8,
    depth: usize,
    head: usize,
    pending: [HidSlot; HID_DEPTH],
}
static REPORTED_STOP_EVENT: AtomicBool = AtomicBool::new(false);

#[cfg(all(feature = "m45c-interrupt-tests", not(feature = "qualification")))]
fn fail_first_interrupt_allocation(port: Port, channel: usize) -> bool {
    use super::class::Binding;
    use core::sync::atomic::AtomicU8;

    static ATTEMPTED: AtomicU8 = AtomicU8::new(0);
    let mask = match port.binding() {
        Binding::Hub(_) => 1,
        Binding::Hid(interfaces) if interfaces.entries.iter().all(Option::is_some) => 2 << channel,
        _ => return false,
    };
    if ATTEMPTED.fetch_or(mask, Ordering::Relaxed) & mask != 0 {
        return false;
    }
    crate::klog::public!(
        "M45C interrupt allocation: injected exhaustion path={} channel={channel}",
        port.path
    );
    true
}

#[derive(Clone, Copy)]
struct Protocol {
    superspeed: bool,
    slot_type: u8,
    storage_speeds: u16,
    #[cfg(not(feature = "qualification"))]
    super_speeds: u16,
    full_speeds: u16,
    low_speeds: u16,
}

fn record_protocol(
    regs: Region,
    ext: u64,
    major: u8,
    ports: &mut [Option<Protocol>],
) -> Result<(), Error> {
    if ext + 16 > regs.len {
        return Err(Error::Invalid);
    }
    if regs.r32(ext + 4) != u32::from_le_bytes(*b"USB ") {
        return Ok(());
    }
    let range = regs.r32(ext + 8);
    let first = (range & 0xff) as usize;
    let count = ((range >> 8) & 0xff) as usize;
    let speeds = u64::from(range >> 28);
    if first == 0 || count == 0 || ext + 16 + speeds * 4 > regs.len {
        return Err(Error::Invalid);
    }
    let supported = ports.get_mut(first..first + count).ok_or(Error::Invalid)?;
    let superspeed = major == 3;
    let mut storage_speeds = 0;
    #[cfg(not(feature = "qualification"))]
    let mut super_speeds = 0;
    let mut full_speeds = 0;
    let mut low_speeds = 0;
    if speeds == 0 {
        // Default speed IDs when the protocol provides no PSI entries.
        storage_speeds = if superspeed {
            #[cfg(not(feature = "qualification"))]
            {
                super_speeds = 1 << 4;
            }
            (1 << 4) | (1 << 5)
        } else {
            full_speeds = 1 << 1;
            low_speeds = 1 << 2;
            1 << 3
        };
    } else {
        for index in 0..speeds {
            let psi = regs.r32(ext + 16 + index * 4);
            let id = psi & 0xf;
            let rate = u64::from(psi >> 16) * 1000_u64.pow((psi >> 4) & 3);
            if id != 0
                && (if superspeed {
                    rate >= 5_000_000_000
                } else {
                    rate == 480_000_000
                })
            {
                storage_speeds |= 1 << id;
                #[cfg(not(feature = "qualification"))]
                if superspeed && rate == 5_000_000_000 {
                    super_speeds |= 1 << id;
                }
            }
            if !superspeed && id != 0 {
                match rate {
                    12_000_000 => full_speeds |= 1 << id,
                    1_500_000 => low_speeds |= 1 << id,
                    _ => {}
                }
            }
        }
    }
    let protocol = Protocol {
        superspeed,
        slot_type: (regs.r32(ext + 12) & 31) as u8,
        storage_speeds,
        #[cfg(not(feature = "qualification"))]
        super_speeds,
        full_speeds,
        low_speeds,
    };
    for port in supported {
        if port.replace(protocol).is_some() {
            return Err(Error::Invalid);
        }
    }
    Ok(())
}

/// Root port and the xHCI route string, with one low-first nibble per hub tier.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Path {
    pub root: u8,
    pub route: u32,
}

impl Path {
    #[cfg(not(feature = "qualification"))]
    fn depth(self) -> u32 {
        (u32::BITS - self.route.leading_zeros()).div_ceil(4)
    }

    pub(crate) fn ports(self) -> impl Iterator<Item = u8> {
        (0..5)
            .map(move |tier| (self.route >> (tier * 4)) as u8 & 15)
            .take_while(|&port| port != 0)
    }

    #[cfg(not(feature = "qualification"))]
    pub(super) fn downstream(self, port: u8) -> Option<Self> {
        let depth = self.depth();
        (depth < 5 && (1..=15).contains(&port)).then(|| Self {
            route: self.route | (u32::from(port) << (depth * 4)),
            ..self
        })
    }

    #[cfg(not(feature = "qualification"))]
    pub(super) fn contains(self, other: Self) -> bool {
        let mask = (1 << (self.depth() * 4)) - 1;
        self.root == other.root && other.route & mask == self.route
    }
}

impl core::fmt::Display for Path {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(out, "{}", self.root)?;
        for port in self.ports() {
            write!(out, ".{port}")?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(super) struct Link {
    pub path: Path,
    speed: u8,
    tt: u16,
}

impl Link {
    // Write only the software-owned slot fields. Address Device initializes
    // the route, and endpoint configuration carries the same route forward.
    unsafe fn write_context(self, input: *mut u32, entries: u8, hub: Option<(u8, u8)>) {
        let (flags, ports, think_time) =
            hub.map_or((0, 0, 0), |(ports, think)| (1 << 26, ports, think));
        // SAFETY: the caller owns a complete input slot context.
        unsafe {
            input.write_volatile(
                self.path.route
                    | (u32::from(self.speed) << 20)
                    | flags
                    | (u32::from(entries) << 27),
            );
            input
                .add(1)
                .write_volatile((u32::from(self.path.root) << 16) | (u32::from(ports) << 24));
            input
                .add(2)
                .write_volatile(u32::from(self.tt) | (u32::from(think_time) << 16));
        }
    }
}

#[derive(Clone, Copy)]
struct Trb {
    parameter: u64,
    status: u32,
    control: u32,
}

#[derive(Clone, Copy)]
enum WaitTarget {
    Command {
        opcode: u8,
        slot: u8,
        trb: u64,
    },
    Transfer {
        slot: u8,
        endpoint: u8,
        trb: u64,
        setup: Option<[u8; 4]>,
    },
}

fn until(ready: impl FnMut() -> bool) -> Result<(), Error> {
    wait_until(None, ready)
}

fn boot_delay(ns: u64) -> Result<(), Error> {
    let deadline = clock::monotonic_ns()?
        .checked_add(ns)
        .ok_or(Error::Invalid)?;
    while clock::monotonic_ns()? < deadline {
        core::hint::spin_loop();
    }
    Ok(())
}

#[cfg(not(feature = "qualification"))]
fn park_for(timer: &crate::process::TaskDeadline, ns: u64) -> Result<(), Error> {
    let deadline = clock::monotonic_ns()?
        .checked_add(ns)
        .ok_or(Error::Invalid)?;
    while clock::monotonic_ns()? < deadline {
        timer.park_storage_until(deadline);
    }
    Ok(())
}

fn port_present(status: u32) -> bool {
    const REQUIRED: u32 = PORT_CONNECTED | PORT_ENABLED | PORT_POWER;
    status & (REQUIRED | PORT_RESET) == REQUIRED
}

fn wait_until(
    timer: Option<&crate::process::TaskDeadline>,
    mut ready: impl FnMut() -> bool,
) -> Result<(), Error> {
    let deadline = clock::monotonic_ns()?
        .checked_add(1_000_000_000)
        .ok_or(Error::Invalid)?;
    let spin_until = deadline - 1_000_000_000 + 50_000;
    while !ready() {
        let now = clock::monotonic_ns()?;
        if now >= deadline {
            return Err(Error::Timeout);
        }
        if let Some(timer) = timer
            && now >= spin_until
        {
            timer.park_storage_until(deadline.min(now.saturating_add(100_000)));
        } else {
            core::hint::spin_loop();
        }
    }
    Ok(())
}

fn extended_capabilities(
    regs: Region,
    hcc: u32,
    mut visit: impl FnMut(u64, u32) -> Result<(), Error>,
) -> Result<(), Error> {
    let mut ext = u64::from(hcc >> 16) * 4;
    while ext != 0 {
        if ext < 0x20 || ext + 4 > regs.len {
            return Err(Error::Invalid);
        }
        let capability = regs.r32(ext);
        if capability == u32::MAX {
            return Err(Error::Unsupported);
        }
        visit(ext, capability)?;
        let next = u64::from((capability >> 8) & 0xff) * 4;
        if next == 0 {
            break;
        }
        ext += next;
    }
    Ok(())
}

fn claim_legacy(regs: Region, ext: u64) -> Result<(), Error> {
    if ext + 8 > regs.len {
        return Err(Error::Invalid);
    }
    regs.w8(ext + 3, 1); // Request OS ownership only.
    until(|| regs.r8(ext + 2) & 1 == 0)?;
    if regs.r8(ext + 3) & 1 == 0 {
        return Err(Error::Unsupported);
    }
    // Disable SMI enables without acknowledging write-one-to-clear status.
    regs.w32(ext + 4, 0);
    Ok(())
}

fn halt(regs: Region, op: u64) -> Result<(), Error> {
    until(|| regs.r32(op + 4) & NOT_READY == 0)?;
    regs.w32(op, 0);
    until(|| regs.r32(op + 4) & (HALTED | NOT_READY) == HALTED)
}

/// Stop a firmware-active controller while its existing MMIO and DMA setup
/// are still intact. PCI can revoke bus mastering only after this succeeds.
#[cfg(not(feature = "qualification"))]
pub(crate) fn halt_firmware(regs: Region) -> Result<(), Error> {
    if regs.len < 0x20 {
        return Err(Error::Invalid);
    }
    let capability = regs.r32(0);
    let op = u64::from(capability as u8);
    let version = (capability >> 16) as u16;
    if op < 0x20
        || !op.is_multiple_of(4)
        || op + 8 > regs.len
        || version < 0x0090
        || version == u16::MAX
    {
        return Err(Error::Unsupported);
    }
    extended_capabilities(regs, regs.r32(0x10), |ext, capability| {
        if capability & 0xff == 1 {
            claim_legacy(regs, ext)?;
        }
        Ok(())
    })?;
    halt(regs, op)
}

/// Immutable layout established with MMIO decode on and bus mastering off.
pub(crate) struct Prepared {
    function: Function,
    regs: Region,
    op: u64,
    interrupter: u64,
    doorbell: u64,
    protocols: [Option<Protocol>; PORT_IDS],
    slots: u8,
    scratchpads: usize,
    context_words: usize,
    streams: bool,
}

impl Prepared {
    pub(crate) fn new(function: Function) -> Result<Self, Error> {
        if function.read(8) >> 8 != gultall_core::pci::XHCI_CLASS {
            return Err(Error::Unsupported);
        }
        let bar = function.bars()?[0];
        let regs = bar.region(0, bar.len)?;
        function.write_word(4, (function.word(4) & !4) | 2 | (1 << 10));
        if regs.len < 0x20 {
            return Err(Error::Invalid);
        }
        let op = u64::from(regs.r8(0));
        let limits = regs.r32(4);
        let params = regs.r32(8);
        let hcc = regs.r32(0x10);
        let doorbell = u64::from(regs.r32(0x14) & !3);
        let interrupter = u64::from(regs.r32(0x18) & !31) + 0x20;
        let ports = (limits >> 24) as u8;
        let slots = limits as u8;
        if op < 0x20
            || !op.is_multiple_of(8)
            || ports == 0
            || slots == 0
            || hcc & 1 == 0
            || doorbell < 0x20
            || op + PORTS + u64::from(ports) * 16 > regs.len
            || doorbell + 4 * (u64::from(slots) + 1) > regs.len
            || interrupter + 0x20 > regs.len
        {
            return Err(Error::Unsupported);
        }
        let mut protocols = [None; PORT_IDS];
        extended_capabilities(regs, hcc, |ext, capability| {
            if capability & 0xff == 1 {
                claim_legacy(regs, ext)?;
            }
            let major = (capability >> 24) as u8;
            if capability & 0xff == 2 && matches!(major, 2 | 3) {
                record_protocol(regs, ext, major, &mut protocols[..=usize::from(ports)])?;
            }
            Ok(())
        })?;
        halt(regs, op)?;
        regs.w32(op, RESET);
        until(|| regs.r32(op) & RESET == 0 && regs.r32(op + 4) & NOT_READY == 0)?;
        if regs.r32(op + 8) & 1 == 0 {
            return Err(Error::Unsupported);
        }
        let scratchpads = (((params >> 21) & 31) * 32 + (params >> 27)) as usize;
        Ok(Self {
            function,
            regs,
            op,
            interrupter,
            doorbell,
            protocols,
            slots,
            scratchpads,
            context_words: if hcc & 4 == 0 { 8 } else { 16 },
            streams: (hcc >> 12) & 15 != 0,
        })
    }

    /// Fund the xHC-visible structures completely before VT-d publication.
    pub(crate) fn fund(self, domain: &mut Domain) -> Result<Controller, Error> {
        let dcbaa = domain.page(Access::Read)?;
        if self.scratchpads != 0 {
            let first = domain.page(Access::Read)?;
            let second = if self.scratchpads > PAGE as usize / 8 {
                let next = domain.page(Access::Read)?;
                if first.device_addr().checked_add(PAGE) != Some(next.device_addr()) {
                    return Err(Error::Unsupported);
                }
                Some(next)
            } else {
                None
            };
            for index in 0..self.scratchpads {
                let scratch = domain.page(Access::ReadWrite)?;
                let (array, entry) = if index < PAGE as usize / 8 {
                    (&first, index)
                } else {
                    (
                        second.as_ref().expect("second scratchpad array page"),
                        index - PAGE as usize / 8,
                    )
                };
                // SAFETY: entry is in the privately owned scratchpad array.
                unsafe {
                    array
                        .cpu_ptr::<u64>()
                        .add(entry)
                        .write(scratch.device_addr())
                };
            }
            // SAFETY: entry zero exists in the private one-page DCBAA.
            unsafe { dcbaa.cpu_ptr::<u64>().write(first.device_addr()) };
        }
        let command = domain.page(Access::Read)?;
        let events = domain.page(Access::Write)?;
        let erst = domain.page(Access::Read)?;
        // SAFETY: one segment descriptor fits in its private page.
        unsafe {
            erst.cpu_ptr::<u64>().write(events.device_addr());
            erst.cpu_ptr::<u32>().add(2).write(ENTRIES as u32);
        }

        // VT-d accepts mappings before activation. Reserve context and ring
        // pages against the controller's advertised slot capacity.
        let mut slots: Slots = Owned::array_init(|| None)?;
        for index in 1..=usize::from(self.slots) {
            let group = &mut slots[index / SLOTS_PER_GROUP];
            if group.is_none() {
                *group = Some(Owned::array_init(|| None)?);
            }
            group.as_deref_mut().unwrap()[index % SLOTS_PER_GROUP] =
                Some(Slot::fund(domain, self.streams)?);
        }
        Ok(Controller {
            layout: self,
            active: None,
            dcbaa,
            command,
            events,
            erst,
            input: domain.page(Access::Read)?,
            data: domain.page(Access::Write)?,
            tx: domain.page(Access::Read)?,
            slots,
            submit: 0,
            dequeue: 0,
            producer: true,
            consumer: true,
        })
    }
}

struct Slot {
    uas: Option<Owned<streams::Resources>>,
    #[cfg(not(feature = "qualification"))]
    interrupts: [Option<Owned<HidTransfer>>; 2],
    #[cfg(not(feature = "qualification"))]
    hid_reports: Page,
    output: Page,
    ep0: Producer,
    bulk_out: Producer,
    bulk_in: Producer,
}

const SLOTS_PER_GROUP: usize = PAGE as usize / size_of::<Option<Slot>>();
const SLOT_GROUPS: usize = PORT_IDS.div_ceil(SLOTS_PER_GROUP);
type SlotGroup = [Option<Slot>; SLOTS_PER_GROUP];
type Slots = Owned<[Option<Owned<SlotGroup>>; SLOT_GROUPS]>;
const _: () = assert!(size_of::<[Option<Owned<SlotGroup>>; SLOT_GROUPS]>() <= PAGE as usize);

impl Slot {
    fn fund(domain: &mut Domain, streams: bool) -> Result<Self, Error> {
        Ok(Self {
            uas: if streams {
                Some(Owned::new(streams::Resources::fund(domain)?)?)
            } else {
                None
            },
            #[cfg(not(feature = "qualification"))]
            interrupts: [None, None],
            #[cfg(not(feature = "qualification"))]
            hid_reports: domain.page(Access::Write)?,
            output: domain.page(Access::ReadWrite)?,
            ep0: Producer::new(domain.page(Access::Read)?),
            bulk_out: Producer::new(domain.page(Access::Read)?),
            bulk_in: Producer::new(domain.page(Access::Read)?),
        })
    }

    /// Call only after the matching Disable Slot completion.
    fn reset(&mut self) {
        if let Some(resources) = self.uas.as_deref_mut() {
            resources.reset();
        }
        #[cfg(not(feature = "qualification"))]
        {
            self.interrupts = [None, None];
            // SAFETY: Disable Slot settled all device access to the slot pages.
            unsafe {
                self.hid_reports
                    .cpu_ptr::<u8>()
                    .write_bytes(0, PAGE as usize)
            };
        }
        // SAFETY: Disable Slot settled all device access to the slot pages.
        unsafe { self.output.cpu_ptr::<u8>().write_bytes(0, PAGE as usize) };
        for ring in [&mut self.ep0, &mut self.bulk_out, &mut self.bulk_in] {
            // SAFETY: these rings belong exclusively to the retired slot.
            unsafe { ring.page.cpu_ptr::<u8>().write_bytes(0, PAGE as usize) };
            ring.cursor = 0;
            ring.cycle = true;
        }
    }
}

pub(crate) struct Controller {
    active: Option<crate::dma::ActiveDomain>,
    layout: Prepared,
    dcbaa: Page,
    command: Page,
    events: Page,
    erst: Page,
    input: Page,
    // Synchronous commands and transfers share their staging pages. Each
    // resident slot retains its own controller-visible context and rings.
    data: Page,
    tx: Page,
    slots: Slots,
    submit: usize,
    dequeue: usize,
    producer: bool,
    consumer: bool,
}

impl Controller {
    fn slot(&self, slot: u8) -> &Slot {
        let index = usize::from(slot);
        self.slots[index / SLOTS_PER_GROUP].as_deref().unwrap()[index % SLOTS_PER_GROUP]
            .as_ref()
            .unwrap()
    }

    fn slot_mut(&mut self, slot: u8) -> &mut Slot {
        let index = usize::from(slot);
        self.slots[index / SLOTS_PER_GROUP].as_deref_mut().unwrap()[index % SLOTS_PER_GROUP]
            .as_mut()
            .unwrap()
    }

    /// Start only after VT-d enables the domain used by fund().
    pub(crate) fn start(&mut self, active: crate::dma::ActiveDomain) -> Result<(), Error> {
        let layout = &self.layout;
        if !active.owns(layout.function, &self.dcbaa) {
            return Err(Error::Invalid);
        }
        self.active = Some(active);
        let io = layout.regs;
        io.w64(layout.op + 0x30, self.dcbaa.device_addr());
        io.w64(layout.op + 0x18, self.command.device_addr() | 1);
        io.w32(layout.op + 0x38, u32::from(layout.slots));
        io.w32(layout.interrupter, 1); // Acknowledge pending status, keep IE clear.
        io.w32(layout.interrupter + 8, 1);
        io.w64(layout.interrupter + 0x18, self.events.device_addr());
        fence(Ordering::Release);
        layout.function.write_word(4, layout.function.word(4) | 4);
        // The controller may fetch the segment table as soon as ERSTBA
        // is programmed, even with Run/Stop clear.
        io.w64(layout.interrupter + 0x10, self.erst.device_addr());
        io.w32(layout.op, RUN);
        until(|| io.r32(layout.op + 4) & HALTED == 0)
    }

    fn write_command(&self, index: usize, trb: Trb) {
        write_trb(&self.command, index, self.producer, trb);
    }

    fn next_event(&mut self) -> Option<Trb> {
        let words = self.events.cpu_ptr::<u32>();
        // SAFETY: segment fits its mapped page. xHCI writes the cycle bit
        // last, and the host advances ERDP only after copying the event.
        let event = unsafe {
            let slot = words.add(self.dequeue * 4);
            let control = slot.add(3).read_volatile();
            if ((control & 1) != 0) != self.consumer {
                return None;
            }
            fence(Ordering::Acquire);
            Trb {
                parameter: u64::from(slot.read_volatile())
                    | (u64::from(slot.add(1).read_volatile()) << 32),
                status: slot.add(2).read_volatile(),
                control,
            }
        };
        self.dequeue += 1;
        if self.dequeue == ENTRIES {
            self.dequeue = 0;
            self.consumer = !self.consumer;
        }
        fence(Ordering::Release);
        self.layout.regs.w64(
            self.layout.interrupter + 0x18,
            self.events.device_addr() + (self.dequeue * TRB_BYTES) as u64 + 8,
        );
        Some(event)
    }

    /// Single outstanding command. A caller must retire the controller on
    /// any error before issuing another command.
    fn command(&mut self, trb: Trb) -> Result<Trb, Error> {
        self.command_timed(trb, None)
    }

    fn command_timed(
        &mut self,
        trb: Trb,
        timer: Option<&crate::process::TaskDeadline>,
    ) -> Result<Trb, Error> {
        let event = self.command_completion(trb, timer)?;
        if event.status >> 24 != 1 {
            return Err(Error::Invalid);
        }
        Ok(event)
    }

    fn command_completion(
        &mut self,
        trb: Trb,
        timer: Option<&crate::process::TaskDeadline>,
    ) -> Result<Trb, Error> {
        let index = self.submit;
        let expected = self.command.device_addr() + (index * TRB_BYTES) as u64;
        // Publish the Link first if the command can cause the controller
        // to advance immediately to the last slot.
        if index + 2 == ENTRIES {
            self.write_command(index + 1, link(&self.command, false));
        }
        self.write_command(index, trb);
        self.submit += 1;
        if self.submit + 1 == ENTRIES {
            self.submit = 0;
            self.producer = !self.producer;
        }
        fence(Ordering::Release);
        self.layout.regs.w32(self.layout.doorbell, 0);
        let retiring = ((trb.control >> 10) & 63 == 10).then_some((trb.control >> 24) as u8);
        let stopping =
            ((trb.control >> 10) & 63 == STOP_ENDPOINT).then_some(trb.control & 0xff1f0000);
        let target = WaitTarget::Command {
            opcode: ((trb.control >> 10) & 63) as u8,
            slot: (trb.control >> 24) as u8,
            trb: expected,
        };
        let event = self.wait_completion(timer, retiring, stopping, None, target)?;
        if (event.control >> 10) & 63 != COMMAND_COMPLETE || event.parameter != expected {
            crate::klog::public!(
                "xHCI command completion mismatch: command={:#x} expected={expected:#x} event={:#x}/{:#x}/{:#x}",
                trb.control,
                event.control,
                event.status,
                event.parameter
            );
            return Err(Error::Invalid);
        }
        Ok(event)
    }

    fn wait_completion(
        &mut self,
        timer: Option<&crate::process::TaskDeadline>,
        retiring: Option<u8>,
        stopping: Option<u32>,
        watch: Option<u8>,
        target: WaitTarget,
    ) -> Result<Trb, Error> {
        let mut completion = None;
        let mut disconnected = false;
        let waiting = wait_until(timer, || {
            if !self.port_unchanged(watch) {
                disconnected = true;
                return true;
            }
            for _ in 0..ENTRIES {
                let Some(event) = self.next_event() else {
                    break;
                };
                #[cfg(not(feature = "qualification"))]
                if self.capture_hid(event) {
                    continue;
                }
                let kind = (event.control >> 10) & 63;
                // A failed synchronous TD can complete during teardown,
                // including a hub's EP0 while disabling its children.
                let retired_transfer = retiring.is_some() && kind == TRANSFER_COMPLETE;
                // Stop Endpoint may emit a stopped Transfer Event before its
                // command completion, even at a Link TRB with no live BOT TD.
                let stopped_transfer = kind == TRANSFER_COMPLETE
                    && stopping == Some(event.control & 0xff1f0000)
                    && matches!(event.status >> 24, 26..=28);
                if stopped_transfer && !REPORTED_STOP_EVENT.swap(true, Ordering::Relaxed) {
                    crate::klog::public!(
                        "xHCI Stop Endpoint: observed stopped transfer event before command completion (code {})",
                        event.status >> 24
                    );
                }
                if kind != PORT_CHANGE && !retired_transfer && !stopped_transfer {
                    completion = Some(event);
                    return true;
                }
            }
            self.layout.regs.r32(self.layout.op + 4) & ((1 << 12) | (1 << 2)) != 0
        });
        if disconnected {
            return Err(Error::Invalid);
        }
        completion.ok_or_else(|| {
            let usbsts = self.layout.regs.r32(self.layout.op + 4);
            let erdp = self.layout.regs.r64(self.layout.interrupter + 0x18);
            match target {
                WaitTarget::Command { opcode, slot, trb } => {
                    crate::log!(
                        "M27 xHCI completion missing op=cmd:{opcode} slot={slot} trb={trb:#x} wait={waiting:?} USBSTS={usbsts:#x} ERDP={erdp:#x}\n"
                    );
                }
                WaitTarget::Transfer {
                    slot,
                    endpoint,
                    trb,
                    setup,
                } => {
                    let ep_state = self.slot_endpoint_state(slot, endpoint);
                    let port_info =
                        watch.map(|port| (port, self.layout.regs.r32(self.port_register(port))));
                    match (setup, port_info) {
                        (Some([rt, req, val, idx]), Some((port, portsc))) => crate::log!(
                            "M27 xHCI completion missing op=ctrl slot={slot} ep={endpoint} ep_state={ep_state} req={rt:02x}/{req:02x}/{val:02x}/{idx:02x} trb={trb:#x} wait={waiting:?} port={port} PORTSC={portsc:#010x} USBSTS={usbsts:#x} ERDP={erdp:#x}\n"
                        ),
                        (Some([rt, req, val, idx]), None) => crate::log!(
                            "M27 xHCI completion missing op=ctrl slot={slot} ep={endpoint} ep_state={ep_state} req={rt:02x}/{req:02x}/{val:02x}/{idx:02x} trb={trb:#x} wait={waiting:?} USBSTS={usbsts:#x} ERDP={erdp:#x}\n"
                        ),
                        (None, Some((port, portsc))) => crate::log!(
                            "M27 xHCI completion missing op=xfer slot={slot} ep={endpoint} ep_state={ep_state} trb={trb:#x} wait={waiting:?} port={port} PORTSC={portsc:#010x} USBSTS={usbsts:#x} ERDP={erdp:#x}\n"
                        ),
                        (None, None) => crate::log!(
                            "M27 xHCI completion missing op=xfer slot={slot} ep={endpoint} ep_state={ep_state} trb={trb:#x} wait={waiting:?} USBSTS={usbsts:#x} ERDP={erdp:#x}\n"
                        ),
                    }
                }
            }
            waiting.err().unwrap_or(Error::Invalid)
        })
    }

    fn port_register(&self, port: u8) -> u64 {
        self.layout.op + PORTS + u64::from(port - 1) * 16
    }

    #[cfg(not(feature = "qualification"))]
    pub(super) fn selective_port_present(&self, port: Port) -> bool {
        Self::same_port(self.layout.regs.r32(self.port_register(port.number)))
    }

    #[cfg(not(feature = "qualification"))]
    pub(super) fn log_boot_hub_failure(
        &self,
        parent: Port,
        child: u8,
        operation: &str,
        reason: &str,
        detail: Option<Result<super::hub::Status, Error>>,
    ) {
        let portsc = self.layout.regs.r32(self.port_register(parent.number));
        let usbsts = self.layout.regs.r32(self.layout.op + 4);
        let ep0 = self.slot_endpoint_state(parent.slot, 1);
        match detail {
            Some(Ok(status)) => crate::klog::public!(
                "USB boot hub check ({operation}): {reason}, path={}.{child} parent_slot={} ep0_state={ep0} flags={:#06x} changes={:#06x} PORTSC={portsc:#010x} USBSTS={usbsts:#x}",
                parent.path.root,
                parent.slot,
                status.flags,
                status.changes,
            ),
            Some(Err(error)) => crate::klog::public!(
                "USB boot hub check ({operation}): {reason} ({error:?}), path={}.{child} parent_slot={} ep0_state={ep0} PORTSC={portsc:#010x} USBSTS={usbsts:#x}",
                parent.path.root,
                parent.slot,
            ),
            None => crate::klog::public!(
                "USB boot hub check ({operation}): {reason}, path={}.{child} parent_slot={} ep0_state={ep0} PORTSC={portsc:#010x} USBSTS={usbsts:#x}",
                parent.path.root,
                parent.slot,
            ),
        }
    }

    #[cfg(not(feature = "qualification"))]
    pub(super) fn log_boot_transport_failure(&self, port: Port, operation: &str, cause: Error) {
        let portsc = self.layout.regs.r32(self.port_register(port.number));
        let usbsts = self.layout.regs.r32(self.layout.op + 4);
        crate::klog::public!(
            "USB boot BOT ({operation}) transport failed ({cause:?}), path={} slot={} endpoints={:?} PORTSC={portsc:#010x} USBSTS={usbsts:#x}",
            port.path,
            port.slot,
            port.endpoints().map(|ep| self.endpoint_state(port, ep)),
        );
    }

    #[cfg(not(feature = "qualification"))]
    pub(super) fn log_port_power(&self, port: Port, phase: &str) {
        let status = self.layout.regs.r32(self.port_register(port.number));
        let controller = self.layout.regs.r32(self.layout.op + 4);
        let speed = if port.superspeed {
            "SuperSpeed"
        } else {
            "USB 2"
        };
        crate::klog::public!(
            "USB selective suspend: {phase}, port={} slot={} {speed} PORTSC={status:#010x} USBSTS={controller:#010x} endpoints={:?}",
            port.number,
            port.slot,
            port.endpoints().map(|ep| self.endpoint_state(port, ep))
        );
    }

    #[cfg(not(feature = "qualification"))]
    fn endpoint_state(&self, port: Port, endpoint: u8) -> u32 {
        self.slot_endpoint_state(port.slot, endpoint)
    }

    fn slot_endpoint_state(&self, slot: u8, endpoint: u8) -> u32 {
        // SAFETY: the configured endpoint context is within the output page.
        // Event-ring completion orders the controller's earlier context edits.
        let state = unsafe {
            self.slot(slot)
                .output
                .cpu_ptr::<u32>()
                .add(usize::from(endpoint) * self.layout.context_words)
                .read_volatile()
        };
        state & 7
    }

    #[cfg(not(feature = "qualification"))]
    fn ring_stopped_endpoints(&self, port: Port) {
        for endpoint in port.endpoints() {
            if self.endpoint_state(port, endpoint) == 3 {
                self.layout.regs.w32(
                    self.layout.doorbell + u64::from(port.slot) * 4,
                    u32::from(endpoint),
                );
            }
        }
    }

    fn same_port(status: u32) -> bool {
        port_present(status) && status & PORT_CONNECTION_CHANGE == 0
    }

    fn port_unchanged(&self, watch: Option<u8>) -> bool {
        watch.is_none_or(|port| Self::same_port(self.layout.regs.r32(self.port_register(port))))
    }

    #[cfg(not(feature = "qualification"))]
    fn set_link(&self, reg: u64, status: u32, link: u32) {
        self.layout
            .regs
            .w32(reg, (status & PORT_KEEP) | PORT_LINK_STROBE | link);
    }

    #[cfg(not(feature = "qualification"))]
    fn wait_link(
        &self,
        reg: u64,
        link: u32,
        timer: &crate::process::TaskDeadline,
    ) -> Result<(), Error> {
        wait_until(Some(timer), || {
            let status = self.layout.regs.r32(reg);
            !Self::same_port(status) || status & PORT_LINK == link
        })?;
        let status = self.layout.regs.r32(reg);
        if !Self::same_port(status) || status & PORT_LINK != link {
            return Err(Error::Invalid);
        }
        self.layout
            .regs
            .w32(reg, (status & PORT_KEEP) | (status & PORT_LINK_CHANGE));
        Ok(())
    }

    /// Only the serialized storage owner can request U3. Its BOT exchange
    /// is finished, leaving no live TDs on any configured endpoint.
    #[cfg(not(feature = "qualification"))]
    pub(super) fn suspend_port(
        &mut self,
        port: Port,
        timer: &crate::process::TaskDeadline,
    ) -> Result<bool, Error> {
        let reg = self.port_register(port.number);
        let status = self.layout.regs.r32(reg);
        if !Self::same_port(status) {
            self.log_port_power(port, "port identity lost before stopping endpoints");
            return Err(Error::Invalid);
        }
        if status & PORT_LINK != U0 {
            if !(port.superspeed && matches!((status & PORT_LINK) >> 5, 1 | 2)) {
                return Ok(false);
            }
            self.set_link(reg, status, U0);
            match self.wait_link(reg, U0, timer) {
                // Existing automatic link management may keep returning to
                // U1/U2. No endpoints have been stopped yet.
                Err(Error::Timeout) if Self::same_port(self.layout.regs.r32(reg)) => {
                    self.log_port_power(port, "port did not settle in U0 before suspend");
                    return Ok(false);
                }
                other => other?,
            }
        }
        let states = port.endpoints().map(|ep| self.endpoint_state(port, ep));
        if states.iter().any(|state| !matches!(state, 1 | 3)) {
            self.log_port_power(port, "endpoint state precludes suspend");
            return Ok(false);
        }
        // xHCI Stop Endpoint with Suspend=1 preserves the slot and ring
        // dequeue pointers. Follow the bulk endpoints with default control.
        for (endpoint, state) in port.endpoints().into_iter().zip(states) {
            if state == 3 {
                continue; // Already Stopped.
            }
            let event = self.command_completion(
                Trb {
                    parameter: 0,
                    status: 0,
                    control: (u32::from(port.slot) << 24)
                        | (1 << 23)
                        | (u32::from(endpoint) << 16)
                        | (STOP_ENDPOINT << 10),
                },
                Some(timer),
            )?;
            let code = event.status >> 24;
            if code != 1 {
                crate::klog::public!(
                    "USB selective suspend: Stop Endpoint {endpoint} completion code {code}"
                );
                if code == CONTEXT_STATE_ERROR
                    && Self::same_port(self.layout.regs.r32(reg))
                    && self.layout.regs.r32(reg) & PORT_LINK == U0
                    && self.layout.regs.r32(self.layout.op + 4) & 0x1004 == 0
                    && port
                        .endpoints()
                        .into_iter()
                        .all(|ep| matches!(self.endpoint_state(port, ep), 1 | 3))
                {
                    // The command completed and the original slot is
                    // intact. Restart any rings already stopped to suspend.
                    self.ring_stopped_endpoints(port);
                    return Ok(false);
                }
                return Err(Error::Invalid);
            }
        }
        let status = self.layout.regs.r32(reg);
        if !Self::same_port(status) {
            self.log_port_power(port, "port identity lost after stopping endpoints");
            return Err(Error::Invalid);
        }
        self.set_link(reg, status, U3);
        match self.wait_link(reg, U3, timer) {
            Ok(()) => Ok(true),
            // A controller can decline U3. Recover the stopped rings
            // before falling back to ordinary transport for this boot.
            Err(Error::Timeout) => {
                self.log_port_power(port, "U3 acknowledgement timed out");
                self.resume_port(port, timer).map(|()| false)
            }
            Err(error) => {
                self.log_port_power(port, "port identity lost while entering U3");
                Err(error)
            }
        }
    }

    #[cfg(not(feature = "qualification"))]
    pub(super) fn resume_port(
        &mut self,
        port: Port,
        timer: &crate::process::TaskDeadline,
    ) -> Result<(), Error> {
        let reg = self.port_register(port.number);
        let mut status = self.layout.regs.r32(reg);
        if !Self::same_port(status) {
            return Err(Error::Invalid);
        }
        if !port.superspeed && matches!(status & PORT_LINK, U3 | RESUME) {
            if status & PORT_LINK == U3 {
                self.set_link(reg, status, RESUME);
            }
            // USB 2 host resume signaling lasts at least 20 ms. Use the
            // same 40 ms guard as Linux before requesting U0.
            park_for(timer, 40_000_000)?;
            status = self.layout.regs.r32(reg);
            if !Self::same_port(status) {
                return Err(Error::Invalid);
            }
        }
        if status & PORT_LINK != U0 {
            self.set_link(reg, status, U0);
        }
        self.wait_link(reg, U0, timer)?;
        park_for(timer, 10_000_000)?;
        if !Self::same_port(self.layout.regs.r32(reg)) {
            return Err(Error::Invalid);
        }
        self.ring_stopped_endpoints(port);
        Ok(())
    }

    fn connected(&self, port: u8) -> bool {
        self.layout.protocols[usize::from(port)].is_some_and(|protocol| {
            let status = self.layout.regs.r32(self.port_register(port));
            status & PORT_CONNECTED != 0
                && (!protocol.superspeed
                    || status & PORT_ENABLED == 0
                    || protocol.storage_speeds & (1 << ((status >> 10) & 15)) != 0)
        })
    }

    #[cfg(not(feature = "qualification"))]
    pub(super) fn idle_port_events(&mut self) {
        // The controller gate excludes every command and transfer while its
        // owner is idle. PORTSC retains change bits until explicitly cleared.
        for _ in 0..ENTRIES {
            let Some(event) = self.next_event() else {
                break;
            };
            self.capture_hid(event);
        }
    }

    #[cfg(not(feature = "qualification"))]
    pub(super) fn port_connection(&self, port: u8) -> (bool, bool) {
        if self.layout.protocols[usize::from(port)].is_none() {
            return (false, false);
        }
        let status = self.layout.regs.r32(self.port_register(port));
        (
            status & PORT_CONNECTED != 0,
            status & PORT_CONNECTION_CHANGE != 0,
        )
    }

    #[cfg(not(feature = "qualification"))]
    pub(super) fn runtime_ports(&self) -> [bool; PORT_IDS] {
        self.layout.protocols.map(|protocol| protocol.is_some())
    }

    #[cfg(not(feature = "qualification"))]
    pub(super) fn acknowledge_connection(&self, port: u8) {
        let register = self.port_register(port);
        let status = self.layout.regs.r32(register);
        self.layout
            .regs
            .w32(register, (status & PORT_KEEP) | PORT_CONNECTION_CHANGE);
    }

    /// Snapshot root ports after allowing initial links to come up. The
    /// boot scanner traverses hubs reachable from these ports.
    pub(super) fn connected_ports(&self) -> Result<impl Iterator<Item = u8> + use<>, Error> {
        match until(|| (1..=u8::MAX).any(|port| self.connected(port))) {
            Ok(()) => boot_delay(100_000_000)?,
            // An empty controller can still serve hot-plug after boot.
            Err(Error::Timeout) => (),
            Err(error) => return Err(error),
        }
        let connected: [bool; PORT_IDS] = core::array::from_fn(|port| self.connected(port as u8));
        Ok((1..=u8::MAX).filter(move |&port| connected[usize::from(port)]))
    }

    fn prepare_port(&self, port: u8) -> Result<(Protocol, u8), Error> {
        let protocol = self.layout.protocols[usize::from(port)].ok_or(Error::Unsupported)?;
        let io = self.layout.regs;
        let reg = self.port_register(port);
        let status = io.r32(reg);
        if status & PORT_CONNECTED == 0 {
            return Err(Error::Unsupported);
        }
        // Always reset before addressing, including SuperSpeed root ports.
        // A USB 3 device or hub released after boot scanning (Disable Slot)
        // retains its prior address until a Hot Reset (or Warm Reset if not
        // yet enabled) returns it to the Default state.
        let warm = protocol.superspeed && status & PORT_ENABLED == 0;
        let reset_bit = if warm { PORT_WARM_RESET } else { PORT_RESET };
        let reset_change = if warm {
            PORT_WARM_RESET_CHANGE | PORT_RESET_CHANGE
        } else {
            PORT_RESET_CHANGE
        };
        // Clear stale reset-change bits before asserting reset so completion
        // checks cannot observe a prior reset on an already-enabled USB 3 port.
        io.w32(
            reg,
            (status & PORT_KEEP) | PORT_RESET_CHANGE | PORT_WARM_RESET_CHANGE,
        );
        let status = io.r32(reg);
        if status & PORT_CONNECTED == 0 {
            return Err(Error::Unsupported);
        }
        io.w32(reg, (status & PORT_KEEP) | reset_bit);
        until(|| {
            let status = io.r32(reg);
            status & PORT_CONNECTED == 0
                || (status & PORT_RESET == 0
                    && status & PORT_ENABLED != 0
                    && status & reset_change != 0)
        })?;
        let status = io.r32(reg);
        let mut clear = status & (PORT_RESET_CHANGE | PORT_WARM_RESET_CHANGE | PORT_LINK_CHANGE);
        if warm && status & PORT_CONNECTED != 0 {
            clear |= status & PORT_CONNECTION_CHANGE;
        }
        if clear != 0 {
            io.w32(reg, (status & PORT_KEEP) | clear);
        }
        // USB requires a 10 ms reset recovery before addressing.
        boot_delay(10_000_000)?;
        let status = io.r32(reg);
        if status & PORT_CONNECTED == 0 {
            return Err(Error::Unsupported);
        }
        if status & PORT_ENABLED == 0 {
            return Err(Error::Invalid);
        }
        let speed = ((status >> 10) & 15) as u8;
        if (protocol.storage_speeds | protocol.full_speeds | protocol.low_speeds) & (1 << speed)
            == 0
        {
            return Err(Error::Unsupported);
        }
        Ok((protocol, speed))
    }

    fn address_port(&mut self, slot: u8, link: Link, packet: u32) -> Result<(), Error> {
        let words = self.layout.context_words;
        let input = self.input.cpu_ptr::<u32>();
        let resources = self.slot(slot);
        let dequeue = resources.ep0.pointer();
        // SAFETY: private allocated pages. The validated DCBAA slot fits,
        // and we write input fields before Address Device consumes them.
        unsafe {
            input.write_bytes(0, PAGE as usize / 4);
            self.dcbaa
                .cpu_ptr::<u64>()
                .add(usize::from(slot))
                .write_volatile(resources.output.device_addr());
            input.add(1).write_volatile(3);
            link.write_context(input.add(words), 1, None);
            let ep = input.add(2 * words);
            ep.add(1)
                .write_volatile((packet << 16) | (4 << 3) | (3 << 1));
            ep.add(2).write_volatile(dequeue as u32);
            ep.add(3).write_volatile((dequeue >> 32) as u32);
            ep.add(4).write_volatile(8);
        }
        self.command(Trb {
            parameter: self.input.device_addr(),
            status: 0,
            control: (u32::from(slot) << 24) | (11 << 10),
        })?;
        Ok(())
    }

    fn evaluate_ep0_packet(&mut self, slot: u8, packet: u8) -> Result<(), Error> {
        let words = self.layout.context_words;
        let input = self.input.cpu_ptr::<u32>();
        // SAFETY: Address Device completed, releasing this private context.
        unsafe {
            input.write_bytes(0, PAGE as usize / 4);
            input.add(1).write_volatile(1 << 1);
            input
                .add(2 * words + 1)
                .write_volatile(u32::from(packet) << 16);
        }
        self.command(Trb {
            parameter: self.input.device_addr(),
            status: 0,
            control: (u32::from(slot) << 24) | (13 << 10),
        })
        .map(drop)
    }

    fn read_descriptor(&mut self, slot: u8, kind: u8, length: u16) -> Result<&[u8], Error> {
        self.control_read(slot, [0x80, 6, 0, kind, 0, 0], length)
    }

    fn control_read(&mut self, slot: u8, setup: [u8; 6], length: u16) -> Result<&[u8], Error> {
        self.control_read_timed(slot, setup, length, None)
    }

    fn control_read_timed(
        &mut self,
        slot: u8,
        setup: [u8; 6],
        length: u16,
        timer: Option<&crate::process::TaskDeadline>,
    ) -> Result<&[u8], Error> {
        if length == 0 || u64::from(length) > PAGE {
            return Err(Error::Invalid);
        }
        let [a, b, c, d, e, f] = setup;
        let setup = u64::from_le_bytes([a, b, c, d, e, f, length as u8, (length >> 8) as u8]);
        let descriptors = [
            Trb {
                parameter: setup,
                status: 8,
                control: (2 << 10) | (1 << 6) | (3 << 16),
            },
            Trb {
                parameter: self.data.device_addr(),
                status: u32::from(length),
                control: (3 << 10) | (1 << 16) | (1 << 2),
            },
            Trb {
                parameter: 0,
                status: 0,
                control: (4 << 10) | (1 << 5),
            },
        ];
        let last = self.slot_mut(slot).ep0.submit(&descriptors);
        self.transfer(slot, 1, last, timer, Some([a, b, c, e]))?;
        // SAFETY: the status completion settled the requested data stage.
        // The borrow excludes the next command using this DMA page.
        Ok(unsafe { core::slice::from_raw_parts(self.data.cpu_ptr::<u8>(), usize::from(length)) })
    }

    #[cfg(not(feature = "qualification"))]
    fn reset_halted_ep0(&mut self, slot: u8) -> Result<(), Error> {
        let target = (u32::from(slot) << 24) | (1 << 16);
        self.command(Trb {
            parameter: 0,
            status: 0,
            control: target | (14 << 10),
        })?;
        let ring = &self.slot(slot).ep0;
        let next =
            (ring.page.device_addr() + (ring.cursor * TRB_BYTES) as u64) | u64::from(ring.cycle);
        self.command(Trb {
            parameter: next,
            status: 0,
            control: target | (16 << 10),
        })?;
        Ok(())
    }

    #[cfg(not(feature = "qualification"))]
    fn optional_descriptor<T>(
        &mut self,
        slot: u8,
        setup: [u8; 6],
        length: u16,
        decode: impl FnOnce(&[u8]) -> Option<T>,
    ) -> Result<Option<T>, Error> {
        let error = match self.control_read(slot, setup, length) {
            Ok(bytes) => return Ok(decode(bytes)),
            Err(error) => error,
        };
        if self.slot_endpoint_state(slot, 1) != 2 {
            return Err(error);
        }
        // A rejected optional GET_DESCRIPTOR can halt EP0. Discard the
        // failed TD and move hardware to the next producer location.
        self.reset_halted_ep0(slot)?;
        Ok(None)
    }

    #[cfg(not(feature = "qualification"))]
    fn optional_control_no_data(&mut self, slot: u8, setup: [u8; 8]) -> Result<bool, Error> {
        let error = match self.control_no_data(slot, setup) {
            Ok(()) => return Ok(true),
            Err(error) => error,
        };
        if self.slot_endpoint_state(slot, 1) != 2 {
            return Err(error);
        }
        self.reset_halted_ep0(slot)?;
        Ok(false)
    }

    #[cfg(not(feature = "qualification"))]
    fn string_descriptor<T>(
        &mut self,
        slot: u8,
        index: u8,
        language: u16,
        decode: impl FnOnce(&[u8]) -> Option<T>,
    ) -> Result<Option<T>, Error> {
        let [low, high] = language.to_le_bytes();
        let request = [0x80, 6, index, 3, low, high];
        let length = self.optional_descriptor(slot, request, 2, |header| {
            (header[1] == 3 && header[0] >= 4 && header[0] % 2 == 0).then_some(u16::from(header[0]))
        })?;
        match length {
            Some(length) => self.optional_descriptor(slot, request, length, decode),
            None => Ok(None),
        }
    }

    fn transfer(
        &mut self,
        slot: u8,
        endpoint: u8,
        last: u64,
        timer: Option<&crate::process::TaskDeadline>,
        setup: Option<[u8; 4]>,
    ) -> Result<(), Error> {
        self.transfer_residue(slot, endpoint, last, timer, false, None, setup)
            .map(drop)
    }

    #[allow(clippy::too_many_arguments)]
    fn transfer_residue(
        &mut self,
        slot: u8,
        endpoint: u8,
        last: u64,
        timer: Option<&crate::process::TaskDeadline>,
        allow_short: bool,
        watch: Option<u8>,
        setup: Option<[u8; 4]>,
    ) -> Result<usize, Error> {
        fence(Ordering::Release);
        self.layout.regs.w32(
            self.layout.doorbell + u64::from(slot) * 4,
            u32::from(endpoint),
        );
        let target = WaitTarget::Transfer {
            slot,
            endpoint,
            trb: last,
            setup,
        };
        let event = self.wait_completion(timer, None, None, watch, target)?;
        let residue = event.status & 0x00ff_ffff;
        const SUCCESS: u32 = 1;
        const SHORT_PACKET: u32 = 13;
        let valid_status = match event.status >> 24 {
            SUCCESS => residue == 0,
            SHORT_PACKET => allow_short && residue != 0,
            _ => false,
        };
        if (event.control >> 10) & 63 != TRANSFER_COMPLETE
            || (event.control >> 16) & 31 != u32::from(endpoint)
            || (event.control >> 24) != u32::from(slot)
            || event.parameter != last
            || !valid_status
        {
            let ep_state = self.slot_endpoint_state(slot, endpoint);
            crate::log!(
                "M27 xHCI transfer event expected slot={slot} ep={endpoint} trb={last:#x} ep_state={ep_state} got parameter={:#x} status={:#x} control={:#x}\n",
                event.parameter,
                event.status,
                event.control
            );
            return Err(Error::Invalid);
        }
        Ok(residue as usize)
    }

    pub(super) fn configure_bulk(
        &mut self,
        slot: u8,
        link: Link,
        interface: Interface,
    ) -> Result<(), Error> {
        let words = self.layout.context_words;
        let input = self.input.cpu_ptr::<u32>();
        let out = interface.out;
        let read = interface.read;
        let entries = out.dci.max(read.dci);
        // SAFETY: all fields belong to the private input page, and the
        // earlier Address Device completion released that input context.
        unsafe {
            input.write_bytes(0, PAGE as usize / 4);
            input
                .add(1)
                .write_volatile(1 | (1 << out.dci) | (1 << read.dci));
            link.write_context(input.add(words), entries, None);
            let resources = self.slot(slot);
            for (endpoint, ring, kind) in
                [(out, &resources.bulk_out, 2), (read, &resources.bulk_in, 6)]
            {
                let pointer = ring.pointer();
                let ep = input.add((usize::from(endpoint.dci) + 1) * words);
                ep.add(1).write_volatile(
                    (u32::from(endpoint.packet) << 16)
                        | (u32::from(endpoint.burst) << 8)
                        | (kind << 3)
                        | (3 << 1),
                );
                ep.add(2).write_volatile(pointer as u32);
                ep.add(3).write_volatile((pointer >> 32) as u32);
                ep.add(4).write_volatile(PAGE as u32);
            }
        }
        self.command(Trb {
            parameter: self.input.device_addr(),
            status: 0,
            control: (u32::from(slot) << 24) | (12 << 10),
        })?;
        self.control_no_data(slot, [0, 9, interface.configuration, 0, 0, 0, 0, 0])
    }

    #[cfg(not(feature = "qualification"))]
    pub(super) fn configure_hid(
        &mut self,
        slot: u8,
        link: Link,
        mut interfaces: super::hid::Interfaces,
    ) -> Result<super::hid::Interfaces, Error> {
        self.configure_interrupts(
            slot,
            link,
            interfaces
                .entries
                .map(|entry| entry.map(|i| (i.endpoint, i.interval))),
            None,
        )?;
        self.control_no_data(slot, [0, 9, interfaces.configuration, 0, 0, 0, 0, 0])?;
        for (channel, interface) in interfaces.entries.iter().enumerate() {
            if let Some(interface) = interface {
                let layout = self.set_hid_protocol(link.path, slot, *interface)?;
                if channel == 1 {
                    interfaces.mouse = layout;
                }
            }
        }
        Ok(interfaces)
    }

    #[cfg(not(feature = "qualification"))]
    fn configure_interrupts(
        &mut self,
        slot: u8,
        link: Link,
        endpoints: [Option<(Endpoint, u8)>; 2],
        hub: Option<(u8, u8)>,
    ) -> Result<(), Error> {
        let words = self.layout.context_words;
        let input = self.input.cpu_ptr::<u32>();
        let resources = self.slot(slot);
        let mut flags = 1;
        let mut entries = 1;
        // SAFETY: the input context is private and every DCI is validated
        // and unique within this configuration.
        unsafe {
            input.write_bytes(0, PAGE as usize / 4);
            for (entry, ring) in endpoints
                .into_iter()
                .zip([&resources.bulk_in, &resources.bulk_out])
            {
                let Some((endpoint, interval)) = entry else {
                    continue;
                };
                let packet = u32::from(endpoint.packet);
                let pointer = ring.pointer();
                flags |= 1 << endpoint.dci;
                entries = entries.max(endpoint.dci);
                let ep = input.add((usize::from(endpoint.dci) + 1) * words);
                ep.write_volatile(u32::from(interval) << 16);
                ep.add(1).write_volatile(
                    (packet << 16) | (u32::from(endpoint.burst) << 8) | (7 << 3) | (3 << 1),
                );
                ep.add(2).write_volatile(pointer as u32);
                ep.add(3).write_volatile((pointer >> 32) as u32);
                ep.add(4).write_volatile((packet << 16) | packet);
            }
            input.add(1).write_volatile(flags);
            link.write_context(input.add(words), entries, hub);
        }
        self.command(Trb {
            parameter: self.input.device_addr(),
            status: 0,
            control: (u32::from(slot) << 24) | (12 << 10),
        })?;
        Ok(())
    }

    #[cfg(not(feature = "qualification"))]
    fn configure_hub(
        &mut self,
        slot: u8,
        link: Link,
        protocol: Protocol,
        interface: super::hub::Interface,
    ) -> Result<super::hub::Hub, Error> {
        self.control_no_data(slot, [0, 9, interface.configuration, 0, 0, 0, 0, 0])?;
        let superspeed = protocol.superspeed;
        let high_speed = !superspeed && protocol.storage_speeds & (1 << link.speed) != 0;
        let kind = if superspeed { 0x2a } else { 0x29 };
        let prefix = self.control_read(
            slot,
            [0xa0, 6, 0, kind, 0, 0],
            if superspeed { 12 } else { 7 },
        )?;
        let ports = prefix[2];
        let bitmap_bytes = ports / 8 + 1;
        if prefix[1] != kind
            || (superspeed && prefix[0] != 12)
            || (!superspeed && prefix[0] < 7)
            || !(1..=127).contains(&ports)
            || u16::from(bitmap_bytes) > interface.status.packet
        {
            return Err(Error::Invalid);
        }
        let characteristics = u16::from_le_bytes([prefix[3], prefix[4]]);
        let power_ns = u64::from(prefix[5]) * 2_000_000;
        // Keep alternate setting zero. High-speed hubs offering per-port
        // translators also provide a shared translator in this setting.
        let think = if high_speed {
            ((characteristics >> 5) & 3) as u8
        } else {
            0
        };
        self.configure_interrupts(
            slot,
            link,
            [Some((interface.status, interface.interval)), None],
            Some((ports, think)),
        )?;
        if superspeed {
            // A hub attached to the root port has hub depth zero.
            self.control_no_data(slot, [0x20, 12, link.path.depth() as u8, 0, 0, 0, 0, 0])?;
        }
        for port in 1..=ports {
            self.hub_feature(slot, port, 8, true, None)?;
        }
        crate::klog::public!(
            "USB hub: path={} slot={} ports={} speed={} char={:#06x} pwr_ms={} tt_think={}",
            link.path,
            slot,
            ports,
            link.speed,
            characteristics,
            power_ns / 1_000_000,
            think,
        );
        Ok(super::hub::Hub {
            status: interface.status,
            ports: ports.min(super::hub::ROUTED_PORTS as u8),
            ready_at: clock::monotonic_ns()?.saturating_add(power_ns.max(100_000_000)),
            high_speed,
        })
    }

    #[cfg(not(feature = "qualification"))]
    fn hub_feature(
        &mut self,
        slot: u8,
        port: u8,
        feature: u8,
        set: bool,
        timer: Option<&crate::process::TaskDeadline>,
    ) -> Result<(), Error> {
        self.control_no_data_timed(
            slot,
            [0x23, if set { 3 } else { 1 }, feature, 0, port, 0, 0, 0],
            timer,
        )
    }

    #[cfg(not(feature = "qualification"))]
    pub(super) fn hub_status(
        &mut self,
        parent: Port,
        port: u8,
        timer: Option<&crate::process::TaskDeadline>,
    ) -> Result<super::hub::Status, Error> {
        let bytes = self.control_read_timed(parent.slot, [0xa3, 0, 0, 0, port, 0], 4, timer)?;
        Ok(super::hub::Status {
            flags: u16::from_le_bytes([bytes[0], bytes[1]]),
            changes: u16::from_le_bytes([bytes[2], bytes[3]]),
        })
    }

    #[cfg(not(feature = "qualification"))]
    pub(super) fn clear_hub_changes(
        &mut self,
        parent: Port,
        port: u8,
        status: super::hub::Status,
        timer: Option<&crate::process::TaskDeadline>,
    ) -> Result<(), Error> {
        if port == 0 {
            for bit in 0..2 {
                if status.changes & (1 << bit) != 0 {
                    self.control_no_data_timed(parent.slot, [0x20, 1, bit, 0, 0, 0, 0, 0], timer)?;
                }
            }
            return Ok(());
        }
        let features = if parent.superspeed {
            &[(0, 16), (3, 19), (4, 20), (5, 29), (6, 25), (7, 26)][..]
        } else {
            &[(0, 16), (1, 17), (2, 18), (3, 19), (4, 20)][..]
        };
        for &(bit, feature) in features {
            if status.changes & (1 << bit) != 0 {
                self.hub_feature(parent.slot, port, feature, false, timer)?;
            }
        }
        Ok(())
    }

    #[cfg(not(feature = "qualification"))]
    pub(super) fn hub_change(
        &mut self,
        parent: Port,
        timer: Option<&crate::process::TaskDeadline>,
    ) -> Result<(), Error> {
        let bytes = self.control_read_timed(parent.slot, [0xa0, 0, 0, 0, 0, 0], 4, timer)?;
        let status = super::hub::Status {
            flags: u16::from_le_bytes([bytes[0], bytes[1]]),
            changes: u16::from_le_bytes([bytes[2], bytes[3]]),
        };
        self.clear_hub_changes(parent, 0, status, timer)
    }

    /// Before the scheduler starts, wait for hub power and USB connection
    /// debounce using the same monotonic clock as the runtime state machine.
    #[cfg(not(feature = "qualification"))]
    pub(super) fn wait_for_boot_hub(&self, hub: super::hub::Hub) -> Result<(), Error> {
        boot_delay(
            hub.ready_at
                .saturating_add(100_000_000)
                .saturating_sub(clock::monotonic_ns()?),
        )
    }

    #[cfg(not(feature = "qualification"))]
    pub(super) fn enumerate_child(
        &mut self,
        parent: Port,
        hub: super::hub::Hub,
        child: u8,
        timer: Option<&crate::process::TaskDeadline>,
    ) -> Result<super::ownership::EnumerateOutcome<Port>, super::ownership::EnumerateError> {
        use super::ownership::{EnumerateError, EnumerateOutcome};
        let Some(path) = parent.path.downstream(child) else {
            return Ok(EnumerateOutcome::Unsupported);
        };

        let delay = || match timer {
            Some(timer) => park_for(timer, 10_000_000),
            None => boot_delay(10_000_000),
        };
        let initial = self
            .hub_status(parent, child, timer)
            .map_err(EnumerateError::Hub)?;
        if initial.connection_changed() || !initial.connected() {
            crate::klog::public!(
                "USB hub child {}.{child}: skip initial flags={:#06x} changes={:#06x}",
                parent.path,
                initial.flags,
                initial.changes,
            );
            return Ok(EnumerateOutcome::Transient(Error::Invalid));
        }
        let link_state = (initial.flags >> 5) & 15;
        // An inactive or compliance-mode SuperSpeed link needs a warm reset.
        let reset = if parent.superspeed && matches!(link_state, 6 | 10) {
            28
        } else {
            4
        };
        let reset_change = if reset == 28 {
            (1 << 4) | (1 << 5)
        } else {
            1 << 4
        };
        self.hub_feature(parent.slot, child, reset, true, timer)
            .map_err(EnumerateError::Hub)?;
        let deadline = clock::monotonic_ns()
            .map_err(EnumerateError::Controller)?
            .saturating_add(500_000_000);
        let status = loop {
            delay().map_err(EnumerateError::Controller)?;
            if !self.selective_port_present(parent) {
                return Ok(EnumerateOutcome::Transient(Error::Invalid));
            }
            let status = self
                .hub_status(parent, child, timer)
                .map_err(EnumerateError::Hub)?;
            if status.connection_changed() || !status.connected() {
                crate::klog::public!(
                    "USB hub child {}.{child}: lost during reset flags={:#06x} changes={:#06x}",
                    parent.path,
                    status.flags,
                    status.changes,
                );
                return Ok(EnumerateOutcome::Transient(Error::Invalid));
            }
            if status.flags & (1 << 4) == 0
                && status.enabled()
                && status.changes & reset_change != 0
            {
                break status;
            }
            if clock::monotonic_ns().map_err(EnumerateError::Controller)? >= deadline {
                crate::klog::public!(
                    "USB hub child {}.{child}: reset timeout flags={:#06x} changes={:#06x}",
                    parent.path,
                    status.flags,
                    status.changes,
                );
                return Ok(EnumerateOutcome::Transient(Error::Timeout));
            }
        };
        self.clear_hub_changes(parent, child, status, timer)
            .map_err(EnumerateError::Hub)?;
        delay().map_err(EnumerateError::Controller)?;
        if !self.selective_port_present(parent) {
            return Ok(EnumerateOutcome::Transient(Error::Invalid));
        }
        let status = self
            .hub_status(parent, child, timer)
            .map_err(EnumerateError::Hub)?;
        if status.connection_changed() || !status.connected() || !status.enabled() {
            crate::klog::public!(
                "USB hub child {}.{child}: disabled after reset flags={:#06x} changes={:#06x}",
                parent.path,
                status.flags,
                status.changes,
            );
            return Ok(EnumerateOutcome::Transient(Error::Invalid));
        }
        let protocol = self.layout.protocols[usize::from(parent.path.root)]
            .ok_or(EnumerateError::Controller(Error::Invalid))?;
        let speeds = if parent.superspeed {
            // USB 3.0 hub GET_STATUS reports the SS link. SSP hubs use
            // extended status, outside the USB 3.0 hub contract.
            protocol.super_speeds
        } else if status.flags & (1 << 9) != 0 {
            protocol.low_speeds
        } else if status.flags & (1 << 10) != 0 {
            protocol.storage_speeds
        } else {
            protocol.full_speeds
        };
        if speeds == 0 {
            crate::klog::public!(
                "USB hub child {}.{child}: unsupported speed flags={:#06x}",
                parent.path,
                status.flags,
            );
            return Ok(EnumerateOutcome::Unsupported);
        }
        let tt = if hub.high_speed && !parent.superspeed && status.flags & (1 << 10) == 0 {
            u16::from(parent.slot) | (u16::from(child) << 8)
        } else {
            parent.tt
        };
        let link = Link {
            path,
            speed: speeds.trailing_zeros() as u8,
            tt,
        };
        self.enumerate_link(link, protocol)
    }

    #[cfg(not(feature = "qualification"))]
    fn set_hid_protocol(
        &mut self,
        path: Path,
        slot: u8,
        interface: super::hid::Interface,
    ) -> Result<Option<gultall_core::usb_hid::MouseLayout>, Error> {
        let endpoint = interface.endpoint;
        let mut mouse = None;
        if interface.kind == gultall_core::usb_hid::Kind::Mouse
            && interface.report_length != 0
            && u64::from(interface.report_length) <= PAGE
        {
            mouse = self.optional_descriptor(
                slot,
                [0x81, 6, 0, 0x22, interface.number, 0],
                interface.report_length,
                |bytes| {
                    gultall_core::usb_hid::MouseLayout::parse(bytes, usize::from(endpoint.packet))
                },
            )?;
        }
        // Explicitly select report protocol (1) for checked mouse layouts
        // rather than relying on reset defaults, since firmware or multi-
        // interface receivers may retain boot protocol across handoff.
        // Fall back to boot protocol (0) if report protocol is rejected.
        let mut set_report_stalled = false;
        if mouse.is_some()
            && !self
                .optional_control_no_data(slot, [0x21, 0x0b, 1, 0, interface.number, 0, 0, 0])?
        {
            set_report_stalled = true;
            mouse = None;
        }
        if mouse.is_none() {
            self.control_no_data(slot, [0x21, 0x0b, 0, 0, interface.number, 0, 0, 0])?;
        }
        let active_protocol =
            self.optional_descriptor(slot, [0xa1, 0x03, 0, 0, interface.number, 0], 1, |bytes| {
                bytes.first().copied()
            })?;
        match interface.kind {
            gultall_core::usb_hid::Kind::Mouse => match mouse {
                Some(layout) => crate::klog::public!(
                    "USB HID: path={path} slot={slot} iface={} dci={} pkt={} iv={} mouse set_proto=1 get_proto={:?} id={:?} len={}",
                    interface.number,
                    endpoint.dci,
                    endpoint.packet,
                    interface.interval,
                    active_protocol,
                    layout.id(),
                    layout.bytes(),
                ),
                None => crate::klog::public!(
                    "USB HID: path={path} slot={slot} iface={} dci={} pkt={} iv={} mouse set_proto=0 get_proto={:?} boot report_len={} set1_stalled={}",
                    interface.number,
                    endpoint.dci,
                    endpoint.packet,
                    interface.interval,
                    active_protocol,
                    interface.report_length,
                    set_report_stalled,
                ),
            },
            gultall_core::usb_hid::Kind::Keyboard => crate::klog::public!(
                "USB HID: path={path} slot={slot} iface={} dci={} pkt={} iv={} keyboard set_proto=0 get_proto={:?}",
                interface.number,
                endpoint.dci,
                endpoint.packet,
                interface.interval,
                active_protocol,
            ),
        }
        Ok(mouse)
    }

    #[cfg(not(feature = "qualification"))]
    fn capture_hid(&mut self, event: Trb) -> bool {
        let slot = (event.control >> 24) as u8;
        if (event.control >> 10) & 63 != TRANSFER_COMPLETE || slot == 0 || slot > self.layout.slots
        {
            return false;
        }
        if let Some(transfer) = self
            .slot_mut(slot)
            .interrupts
            .iter_mut()
            .flatten()
            .find(|pending| u32::from(pending.dci) == (event.control >> 16) & 31)
        {
            for offset in 0..transfer.depth {
                let index = (transfer.head + offset) % transfer.depth;
                let entry = &mut transfer.pending[index];
                if entry.completion.is_none() && entry.trb == event.parameter {
                    entry.complete(event);
                    return true;
                }
            }
            for offset in 0..transfer.depth {
                let index = (transfer.head + offset) % transfer.depth;
                let entry = &mut transfer.pending[index];
                if entry.completion.is_none() {
                    entry.complete(event);
                    return true;
                }
            }
        }
        false
    }

    #[cfg(not(feature = "qualification"))]
    fn hid_buffer_offset(channel: usize, index: usize) -> usize {
        (channel * HID_DEPTH + index) * HID_PACKET
    }

    #[cfg(not(feature = "qualification"))]
    pub(super) fn read_interrupt(
        &mut self,
        port: Port,
        channel: usize,
        endpoint: Endpoint,
        depth: usize,
        bytes: &mut [u8; HID_PACKET],
    ) -> Result<Option<usize>, Error> {
        let mut single = [([0u8; HID_PACKET], 0usize)];
        let count = self.read_interrupt_batch(port, channel, endpoint, depth, &mut single)?;
        if count == 0 {
            return Ok(None);
        }
        *bytes = single[0].0;
        Ok(Some(single[0].1))
    }

    #[cfg(not(feature = "qualification"))]
    /// Drain completed reports under the controller gate. If initial bookkeeping
    /// allocation is exhausted, leave the channel unarmed and retry on its next
    /// poll. An error after submission still requires the caller to settle DMA.
    pub(super) fn read_interrupt_batch(
        &mut self,
        port: Port,
        channel: usize,
        endpoint: Endpoint,
        depth: usize,
        out: &mut [([u8; HID_PACKET], usize)],
    ) -> Result<usize, Error> {
        self.idle_port_events();
        let slot = port.slot;
        let capacity = usize::from(endpoint.packet);
        let depth = depth.clamp(1, HID_DEPTH);
        if self.slot(slot).interrupts[channel].is_none() {
            let bookkeeping = HidTransfer {
                dci: endpoint.dci,
                depth,
                head: 0,
                pending: [HidSlot::pending(0); HID_DEPTH],
            };
            #[cfg(feature = "m45c-interrupt-tests")]
            let allocation = if fail_first_interrupt_allocation(port, channel) {
                Err(Error::Exhausted)
            } else {
                Owned::new(bookkeeping)
            };
            #[cfg(not(feature = "m45c-interrupt-tests"))]
            let allocation = Owned::new(bookkeeping);
            let mut transfer = match allocation {
                Ok(transfer) => transfer,
                // No TD has been submitted for this channel. Other endpoints
                // and pending hub status work can continue during the retry.
                Err(Error::Exhausted) => return Ok(0),
                Err(error) => return Err(error),
            };
            let resources = self.slot_mut(slot);
            let base = resources.hid_reports.device_addr();
            let ring = if channel == 0 {
                &mut resources.bulk_in
            } else {
                &mut resources.bulk_out
            };
            for (index, slot_entry) in transfer.pending.iter_mut().take(depth).enumerate() {
                let address = base + Self::hid_buffer_offset(channel, index) as u64;
                let trb = ring.submit(&[Trb {
                    parameter: address,
                    status: u32::from(endpoint.packet),
                    control: (1 << 10) | (1 << 5) | (1 << 2),
                }]);
                *slot_entry = HidSlot::pending(trb);
            }
            resources.interrupts[channel] = Some(transfer);
            fence(Ordering::Release);
            self.layout.regs.w32(
                self.layout.doorbell + u64::from(slot) * 4,
                u32::from(endpoint.dci),
            );
            return Ok(0);
        }
        let mut drained = 0usize;
        while drained < out.len() {
            let (head, entry, event) = {
                let transfer = self.slot(slot).interrupts[channel].as_ref().unwrap();
                let head = transfer.head;
                let entry = transfer.pending[head];
                let Some(event) = entry.completion else {
                    break;
                };
                (head, entry, event)
            };
            let expected_trb = entry.trb;
            let code = event.status >> 24;
            let residue = (event.status & 0x00ff_ffff) as usize;
            let valid = match code {
                1 => residue == 0,
                13 => residue != 0 && residue <= capacity,
                _ => false,
            };
            if !valid || event.parameter != expected_trb {
                let ep_state = self.slot_endpoint_state(slot, endpoint.dci);
                crate::klog::public!(
                    "USB interrupt fault: path={} slot={} dci={} code={} residue={} ep_state={} got={:#x} expected={:#x}",
                    port.path,
                    slot,
                    endpoint.dci,
                    code,
                    residue,
                    ep_state,
                    event.parameter,
                    expected_trb,
                );
                return Err(Error::Invalid);
            }
            let count = capacity - residue;
            let offset = Self::hid_buffer_offset(channel, head);
            let resources = self.slot_mut(slot);
            // SAFETY: the completion settled DMA and this buffer's next TD has
            // yet to be queued. Its region lies within the slot's report page.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    resources.hid_reports.cpu_ptr::<u8>().add(offset),
                    out[drained].0.as_mut_ptr(),
                    count,
                );
            }
            out[drained].1 = count;
            let address = resources.hid_reports.device_addr() + offset as u64;
            let ring = if channel == 0 {
                &mut resources.bulk_in
            } else {
                &mut resources.bulk_out
            };
            let trb = ring.submit(&[Trb {
                parameter: address,
                status: u32::from(endpoint.packet),
                control: (1 << 10) | (1 << 5) | (1 << 2),
            }]);
            let transfer = resources.interrupts[channel].as_mut().unwrap();
            transfer.pending[head] = HidSlot::pending(trb);
            transfer.head = (head + 1) % transfer.depth;
            drained += 1;
        }
        if drained > 0 {
            fence(Ordering::Release);
            self.layout.regs.w32(
                self.layout.doorbell + u64::from(slot) * 4,
                u32::from(endpoint.dci),
            );
        }
        Ok(drained)
    }

    fn control_no_data(&mut self, slot: u8, setup: [u8; 8]) -> Result<(), Error> {
        self.control_no_data_timed(slot, setup, None)
    }

    fn control_no_data_timed(
        &mut self,
        slot: u8,
        setup: [u8; 8],
        timer: Option<&crate::process::TaskDeadline>,
    ) -> Result<(), Error> {
        let req = [setup[0], setup[1], setup[2], setup[4]];
        let setup = u64::from_le_bytes(setup);
        let last = self.slot_mut(slot).ep0.submit(&[
            Trb {
                parameter: setup,
                status: 8,
                control: (2 << 10) | (1 << 6),
            },
            Trb {
                parameter: 0,
                status: 0,
                control: (4 << 10) | (1 << 16) | (1 << 5),
            },
        ]);
        self.transfer(slot, 1, last, timer, Some(req))
    }

    #[cfg(feature = "m27-vtd-tests")]
    pub(crate) fn qualify_rings(&mut self) -> Result<(), Error> {
        // Cross both the link TRB and the end of the event segment.
        for _ in 0..=ENTRIES {
            self.command(Trb {
                parameter: 0,
                status: 0,
                control: 23 << 10,
            })?;
        }
        Ok(())
    }

    /// A rejected device leaves no slot behind. A failure to establish
    /// slot ownership or retire a slot is fatal to the whole scan.
    pub(super) fn enumerate(
        &mut self,
        port: u8,
    ) -> Result<super::ownership::EnumerateOutcome<Port>, super::ownership::EnumerateError> {
        let (protocol, speed) = match self.prepare_port(port) {
            Ok(link) => link,
            Err(error) => {
                let portsc = self.layout.regs.r32(self.port_register(port));
                crate::log!("M27 xHCI root port {port} link: {error:?} PORTSC={portsc:#010x}\n");
                #[cfg(not(feature = "qualification"))]
                if error != Error::Unsupported {
                    crate::klog::public!(
                        "USB port {port}: prepare_port failed ({error:?}) PORTSC={portsc:#010x}"
                    );
                }
                return Ok(if error == Error::Unsupported {
                    super::ownership::EnumerateOutcome::Unsupported
                } else {
                    super::ownership::EnumerateOutcome::Transient(error)
                });
            }
        };
        let link = Link {
            path: Path {
                root: port,
                route: 0,
            },
            speed,
            tt: 0,
        };
        self.enumerate_link(link, protocol)
    }

    fn enumerate_link(
        &mut self,
        link: Link,
        protocol: Protocol,
    ) -> Result<super::ownership::EnumerateOutcome<Port>, super::ownership::EnumerateError> {
        let max_slots = self.layout.slots;
        let outcome = super::ownership::acquire_and_enumerate(
            self,
            max_slots,
            |host| {
                let event = host.command_completion(
                    Trb {
                        parameter: 0,
                        status: 0,
                        control: (u32::from(protocol.slot_type) << 16) | (9 << 10),
                    },
                    None,
                )?;
                Ok((event.status >> 24, (event.control >> 24) as u8))
            },
            |host, slot| {
                let mut stage = "init";
                host.enumerate_slot(slot, link, protocol, &mut stage)
                    .inspect_err(|error| {
                        let portsc = host.layout.regs.r32(host.port_register(link.path.root));
                        crate::log!(
                            "M27 xHCI port {} enumeration stage={stage}: {error:?} PORTSC={portsc:#010x}",
                            link.path
                        );
                        #[cfg(not(feature = "qualification"))]
                        crate::klog::public!(
                            "USB port {} slot={} enumeration failed at {stage}: {error:?} (speed={} tt={:#06x} PORTSC={portsc:#010x})",
                            link.path,
                            slot,
                            link.speed,
                            link.tt,
                        );
                    })
            },
            |host, slot| host.disable_slot(slot),
        )?;
        Ok(match outcome {
            super::ownership::EnumerateOutcome::Bound((slot, binding)) => {
                super::ownership::EnumerateOutcome::Bound(Port {
                    slot,
                    #[cfg(any(not(feature = "qualification"), feature = "m44c-io-trace"))]
                    number: link.path.root,
                    path: link.path,
                    #[cfg(not(feature = "qualification"))]
                    superspeed: protocol.superspeed,
                    #[cfg(not(feature = "qualification"))]
                    tt: link.tt,
                    binding,
                    watch: None,
                })
            }
            super::ownership::EnumerateOutcome::Unsupported => {
                super::ownership::EnumerateOutcome::Unsupported
            }
            super::ownership::EnumerateOutcome::Transient(error) => {
                super::ownership::EnumerateOutcome::Transient(error)
            }
        })
    }

    fn enumerate_slot(
        &mut self,
        slot: u8,
        link: Link,
        protocol: Protocol,
        stage: &mut &'static str,
    ) -> Result<super::class::Binding, Error> {
        let low = protocol.low_speeds & (1 << link.speed) != 0;
        let full = protocol.full_speeds & (1 << link.speed) != 0;
        *stage = "address_port";
        self.address_port(
            slot,
            link,
            if protocol.superspeed {
                512
            } else if low || full {
                8
            } else {
                64
            },
        )?;
        if full {
            *stage = "ep0_packet";
            let prefix = self.read_descriptor(slot, 1, 8)?;
            let packet = prefix[7];
            if !matches!(packet, 8 | 16 | 32 | 64) {
                return Err(Error::Invalid);
            }
            if packet != 8 {
                self.evaluate_ep0_packet(slot, packet)?;
            }
        }
        *stage = "device_desc";
        let device = self.read_descriptor(slot, 1, 18)?;
        if device[..2] != [18, 1] || device[17] == 0 {
            return Err(Error::Invalid);
        }
        #[cfg(not(feature = "qualification"))]
        let (mut identity, is_hub) = {
            *stage = "strings";
            let mut identity = super::inventory::Device {
                controller: 0, // Filled after the device descriptor borrow ends.
                vendor: u16::from_le_bytes([device[8], device[9]]),
                product: u16::from_le_bytes([device[10], device[11]]),
                manufacturer: None,
                name: None,
                speed: if protocol.superspeed {
                    if protocol.super_speeds & (1 << link.speed) != 0 {
                        "SuperSpeed"
                    } else {
                        "SuperSpeedPlus"
                    }
                } else if full {
                    "full-speed"
                } else if low {
                    "low-speed"
                } else {
                    "high-speed"
                },
                kind: "unbound",
                transport: None,
            };
            let is_hub = device[4] == 9;
            let manufacturer = device[14];
            let product = device[15];
            identity.controller = self.layout.function.0;
            super::inventory::set(link.path, identity)?;
            if (manufacturer != 0 || product != 0)
                && let Some(language) = self.string_descriptor(slot, 0, 0, |bytes| {
                    let language = bytes.get(2..4)?;
                    Some(u16::from_le_bytes([language[0], language[1]]))
                })?
            {
                if manufacturer != 0 {
                    identity.manufacturer = self.string_descriptor(
                        slot,
                        manufacturer,
                        language,
                        super::inventory::Name::decode,
                    )?;
                }
                if product != 0 {
                    identity.name = self.string_descriptor(
                        slot,
                        product,
                        language,
                        super::inventory::Name::decode,
                    )?;
                }
            }
            super::inventory::set(link.path, identity)?;
            (identity, is_hub)
        };
        *stage = "config_header";
        let header = self.read_descriptor(slot, 2, 9)?;
        if header[..2] != [9, 2] {
            return Err(Error::Invalid);
        }
        let length = u16::from_le_bytes([header[2], header[3]]);
        if length < 9 {
            return Err(Error::Invalid);
        }
        *stage = "config_desc";
        let streams = self.slot(slot).uas.is_some();
        let config = self.read_descriptor(slot, 2, length)?;
        *stage = "select_class";
        let candidate = super::class::Binding::select(
            config,
            protocol.superspeed,
            low,
            full,
            link.path.route != 0,
            streams,
        );
        #[cfg(not(feature = "qualification"))]
        let binding = if is_hub {
            *stage = "configure_hub";
            super::bot::interface(config, protocol.superspeed)?;
            // A hub must leave a route nibble for its downstream devices.
            if link.path.depth() >= 5 || low {
                return Err(Error::Unsupported);
            }
            let interface = super::hub::Interface::parse(config, protocol.superspeed, full)?;
            let hub = self.configure_hub(slot, link, protocol, interface)?;
            super::class::Binding::Hub(hub)
        } else {
            *stage = "configure_class";
            candidate?.configure(self, slot, link)?
        };
        #[cfg(feature = "qualification")]
        let binding = {
            *stage = "configure_class";
            candidate?.configure(self, slot, link)?
        };
        #[cfg(not(feature = "qualification"))]
        {
            identity.kind = match binding {
                super::class::Binding::BulkStorage(_) | super::class::Binding::Uas(_) => "storage",
                super::class::Binding::Hub(_) => "hub",
                super::class::Binding::Hid(interfaces) => match interfaces.entries {
                    [Some(_), Some(_)] => "keyboard-mouse",
                    [Some(_), None] => "keyboard",
                    _ => "mouse",
                },
            };
            identity.transport = match binding {
                super::class::Binding::BulkStorage(_) => Some("Bulk-Only"),
                super::class::Binding::Uas(_) => Some("UAS"),
                _ => None,
            };
            super::inventory::set(link.path, identity)?;
        }
        Ok(binding)
    }

    pub(super) fn release_port(&mut self, port: Port) -> Result<(), Error> {
        self.disable_slot(port.slot)
    }

    fn disable_slot(&mut self, slot: u8) -> Result<(), Error> {
        let event = self.command(Trb {
            parameter: 0,
            status: 0,
            control: (u32::from(slot) << 24) | (10 << 10),
        })?;
        if (event.control >> 24) as u8 != slot {
            return Err(Error::Invalid);
        }
        // SAFETY: Disable Slot settled device access to the slot's context
        // and rings before we clear its address.
        unsafe {
            self.dcbaa
                .cpu_ptr::<u64>()
                .add(usize::from(slot))
                .write_volatile(0);
        }
        self.slot_mut(slot).reset();
        Ok(())
    }

    pub(super) fn pipe<'a>(
        &'a mut self,
        port: Port,
        timer: Option<&'a crate::process::TaskDeadline>,
    ) -> Pipe<'a> {
        Pipe {
            host: self,
            slot: port.slot,
            binding: port.binding,
            sense: None,
            watch: port.watch,
            #[cfg(feature = "m44c-io-trace")]
            port: port.number,
            timer,
        }
    }

    #[cfg(not(feature = "qualification"))]
    pub(super) fn forget_subtree(&self, path: Path) {
        super::inventory::remove(self.layout.function.0, Some(path));
    }

    pub(crate) fn stop(&mut self) -> Result<(), Error> {
        #[cfg(not(feature = "qualification"))]
        super::inventory::remove(self.layout.function.0, None);
        let layout = &self.layout;
        layout.regs.w32(layout.op, 0);
        let result = until(|| layout.regs.r32(layout.op + 4) & HALTED != 0);
        layout.function.write_word(4, layout.function.word(4) & !4);
        let result = result.and_then(|()| {
            if layout.function.word(4) & 4 == 0 {
                Ok(())
            } else {
                Err(Error::Unsupported)
            }
        });
        let retirement = if let Some(active) = self.active.take() {
            // SAFETY: the caller owns the controller exclusively. No CPU
            // access to its queue pages follows stop. Failed halt/BME
            // checks keep all backing pinned.
            unsafe { active.retire(result.is_ok()) }
        } else {
            Ok(())
        };
        result.and(retirement)
    }
}

fn link(page: &Page, chained: bool) -> Trb {
    Trb {
        parameter: page.device_addr(),
        status: 0,
        control: (6 << 10) | (u32::from(chained) << 4) | 2,
    }
}

fn write_trb(page: &Page, index: usize, cycle: bool, trb: Trb) {
    debug_assert!(index < ENTRIES);
    // SAFETY: the caller owns the slot. The cycle bit publishes it after
    // the rest of the descriptor. The ring remains DMA pinned.
    unsafe {
        let slot = page.cpu_ptr::<u32>().add(index * 4);
        slot.write_volatile(trb.parameter as u32);
        slot.add(1).write_volatile((trb.parameter >> 32) as u32);
        slot.add(2).write_volatile(trb.status);
        fence(Ordering::Release);
        slot.add(3).write_volatile(trb.control | u32::from(cycle));
    }
}

struct Producer {
    page: Page,
    cursor: usize,
    cycle: bool,
}

impl Producer {
    fn new(page: Page) -> Self {
        Self {
            page,
            cursor: 0,
            cycle: true,
        }
    }

    fn pointer(&self) -> u64 {
        self.page.device_addr() | 1
    }

    fn submit(&mut self, descriptors: &[Trb]) -> u64 {
        let page = &self.page;
        let last = super::ownership::submit_ring(
            &mut self.cursor,
            &mut self.cycle,
            ENTRIES,
            descriptors,
            |trb| trb.control,
            |chained| link(page, chained),
            |index, cycle, trb| write_trb(page, index, cycle, trb),
        );
        self.page.device_addr() + (last * TRB_BYTES) as u64
    }
}

#[derive(Clone, Copy)]
pub(super) struct Endpoint {
    pub(super) dci: u8,
    pub(super) packet: u16,
    pub(super) burst: u8,
}

#[derive(Clone, Copy)]
pub(super) struct Interface {
    pub(super) configuration: u8,
    pub(super) out: Endpoint,
    pub(super) read: Endpoint,
}

#[derive(Clone, Copy)]
pub(super) struct Port {
    slot: u8,
    #[cfg(any(not(feature = "qualification"), feature = "m44c-io-trace"))]
    pub(super) number: u8,
    pub(super) path: Path,
    #[cfg(not(feature = "qualification"))]
    superspeed: bool,
    #[cfg(not(feature = "qualification"))]
    tt: u16,
    binding: super::class::Binding,
    watch: Option<u8>,
}

impl Port {
    pub(super) fn binding(self) -> super::class::Binding {
        self.binding
    }

    pub(super) fn uses_uas(self) -> bool {
        matches!(self.binding, super::class::Binding::Uas(_))
    }

    #[cfg(not(feature = "qualification"))]
    pub(super) fn watch_connection(mut self) -> Self {
        self.watch = Some(self.number);
        self
    }

    #[cfg(not(feature = "qualification"))]
    fn endpoints(self) -> [u8; 3] {
        let super::class::Binding::BulkStorage(interface) = self.binding else {
            unreachable!("selective suspend requires the BOT endpoint layout")
        };
        [interface.out.dci, interface.read.dci, 1]
    }
}

pub(super) struct Pipe<'a> {
    host: &'a mut Controller,
    slot: u8,
    binding: super::class::Binding,
    sense: Option<super::bot::Sense>,
    watch: Option<u8>,
    #[cfg(feature = "m44c-io-trace")]
    port: u8,
    timer: Option<&'a crate::process::TaskDeadline>,
}

impl Bulk for Pipe<'_> {
    fn scsi(
        &mut self,
        tag: u32,
        cdb: &[u8],
        data: super::bot::Data<'_>,
    ) -> Result<super::bot::Status, Error> {
        if let super::class::Binding::Uas(interface) = self.binding {
            let (status, sense) = self.uas_single(interface, cdb, data)?;
            self.sense = sense;
            Ok(status)
        } else {
            super::bot::bot_command(self, tag, cdb, data)
        }
    }

    fn take_sense(&mut self) -> Option<super::bot::Sense> {
        self.sense.take()
    }

    fn streamed(&self) -> bool {
        matches!(self.binding, super::class::Binding::Uas(_))
    }

    #[cfg(feature = "m44c-io-trace")]
    fn trace_command(&self, tag: u32, cdb: &[u8], bytes: u32, result: &str) {
        let controller = self.host.layout.function.0;
        let port = self.port;
        let lba = match cdb {
            [0x28 | 0x2a, _, a, b, c, d, ..] => Some(u32::from_be_bytes([*a, *b, *c, *d])),
            _ => None,
        };
        crate::idle_io_trace::emit(
            format_args!("M45A_BOT"),
            format_args!(
                "controller={controller:06x} port={port} tag={tag} opcode={:#04x} lba={lba:?} requested_bytes={bytes} {result}",
                cdb[0],
            ),
        );
    }

    fn send(&mut self, bytes: &[u8]) -> Result<(), Error> {
        if bytes.is_empty() || bytes.len() > PAGE as usize || !self.host.port_unchanged(self.watch)
        {
            return Err(Error::Invalid);
        }
        // SAFETY: source is caller-owned and the private TX page has room.
        // All previous transfers on this pipe have completed.
        unsafe {
            self.host
                .tx
                .cpu_ptr::<u8>()
                .copy_from_nonoverlapping(bytes.as_ptr(), bytes.len())
        };
        let tx = self.host.tx.device_addr();
        let last = self.host.slot_mut(self.slot).bulk_out.submit(&[Trb {
            parameter: tx,
            status: bytes.len() as u32,
            control: (1 << 10) | (1 << 5),
        }]);
        self.host
            .transfer_residue(
                self.slot,
                self.bulk().out.dci,
                last,
                self.timer,
                false,
                self.watch,
                None,
            )
            .map(drop)
    }

    fn receive(&mut self, bytes: &mut [u8]) -> Result<(), Error> {
        self.read_bytes(bytes, false).map(drop)
    }

    fn receive_short(&mut self, bytes: &mut [u8]) -> Result<usize, Error> {
        self.read_bytes(bytes, true)
    }
}

impl Pipe<'_> {
    fn bulk(&self) -> Interface {
        let super::class::Binding::BulkStorage(interface) = self.binding else {
            unreachable!("BOT transfer requires a BOT binding")
        };
        interface
    }

    fn read_bytes(&mut self, bytes: &mut [u8], allow_short: bool) -> Result<usize, Error> {
        if bytes.is_empty() || bytes.len() > PAGE as usize || !self.host.port_unchanged(self.watch)
        {
            return Err(Error::Invalid);
        }
        let data = self.host.data.device_addr();
        let last = self.host.slot_mut(self.slot).bulk_in.submit(&[Trb {
            parameter: data,
            status: bytes.len() as u32,
            control: (1 << 10) | (1 << 5) | (u32::from(allow_short) << 2),
        }]);
        let residue = self.host.transfer_residue(
            self.slot,
            self.bulk().read.dci,
            last,
            self.timer,
            allow_short,
            self.watch,
            None,
        )?;
        let size = bytes.len().checked_sub(residue).ok_or(Error::Invalid)?;
        // SAFETY: the completion covers the copied prefix, and
        // no request is in flight against the device-owned staging page.
        unsafe {
            self.host
                .data
                .cpu_ptr::<u8>()
                .copy_to_nonoverlapping(bytes.as_mut_ptr(), size)
        };
        Ok(size)
    }
}
