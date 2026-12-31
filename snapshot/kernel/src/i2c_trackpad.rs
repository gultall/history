//! DesignWare PIO and the captured ELAN HID-over-I²C protocol.
//! The sole worker owns transactions and report state. IRQ only masks the
//! device's attention line and wakes the worker. No DMA or shared kernel lock
//! spans a transfer. PIO checks FIFO progress only while a transfer is active.
mod amd_gpio;
pub(crate) use amd_gpio::event_level;

use crate::{
    aml::{self, Trackpad},
    arch, clock,
    heap::{Allocation, Owned},
    input,
    ioapic::{self, Route},
    pci::{self, Function, Region},
    process::TaskDeadline,
    sync::Lock,
    task::{self, Task, WakeBatch},
    virtio_pci::Vector,
};
use core::sync::atomic::{AtomicBool, Ordering};
use gultall_core::{
    Error,
    elan::{self, InputReport, Motion, Scroll, Tap},
};

const IC_CON: u64 = 0;
const IC_TAR: u64 = 4;
const IC_DATA_CMD: u64 = 0x10;
const IC_FS_HCNT: u64 = 0x1c;
const IC_FS_LCNT: u64 = 0x20;
const IC_INTR_MASK: u64 = 0x30;
const IC_RAW_INTR_STAT: u64 = 0x34;
const IC_CLR_INTR: u64 = 0x40;
const IC_ENABLE: u64 = 0x6c;
const IC_STATUS: u64 = 0x70;
const IC_SDA_HOLD: u64 = 0x7c;
const IC_DMA_CR: u64 = 0x88;
const IC_ENABLE_STATUS: u64 = 0x9c;
const IC_COMP_PARAM: u64 = 0xf4;
const IC_COMP_TYPE: u64 = 0xfc;
const LPSS_RESETS: u64 = 0x204;
const LPSS_REMAP: u64 = 0x240;
const READ: u32 = 1 << 8;
const STOP: u32 = 1 << 9;
const RESTART: u32 = 1 << 10;
const TX_ERROR: u32 = (1 << 6) | (1 << 3) | (1 << 1) | 1;
const STOP_DET: u32 = 1 << 9;
const TRANSFER_NS: u64 = 100_000_000;
const POWER_SETTLE_NS: u64 = 60_000_000;
// HID reset completion is signalled by a zero-length read on the attention IRQ.
const RESET_NS: u64 = 1_000_000_000;
// A continuously asserted attention line with no report must not keep a CPU
// in PIO. Limit the backoff to roughly one to two normal report intervals.
const EMPTY_DELAY_NS: u64 = 1_000_000;
const MAX_EMPTY_DELAY_NS: u64 = 8_000_000;
// Isolated bad frames should not disable the device. Stop servicing attention
// when an entire burst stays undecodable, so a stuck line cannot spin forever.
const MAX_BAD_REPORTS: u8 = 8;

type Failure = (&'static str, Error);
const ELAN_DESCRIPTOR: &[u8] =
    include_bytes!("../../core/tests/fixtures/elan0685-report-descriptor.bin");

struct Bus {
    pci: Option<(Function, bool)>,
    mmio: Region,
    rx_depth: usize,
}

fn deadline(ns: u64) -> Result<u64, Error> {
    clock::monotonic_ns()?.checked_add(ns).ok_or(Error::Timeout)
}

fn wait_until(end: u64, condition: impl Fn() -> bool) -> Result<(), Error> {
    while !condition() {
        if clock::monotonic_ns()? >= end {
            return Err(Error::Timeout);
        }
        core::hint::spin_loop();
    }
    Ok(())
}

fn enter_d0(f: Function) -> Result<(), Error> {
    if f.word(6) & 0x10 == 0 || f.byte(14) & 0x7f != 0 {
        return Err(Error::Unsupported);
    }
    let mut at = u16::from(f.byte(0x34));
    let mut seen = [false; 256]; // PCI mechanism #1 envelope.
    while at != 0 {
        if !(0x40..=0xfc).contains(&at) || at & 3 != 0 || seen[at as usize] {
            return Err(Error::Invalid);
        }
        seen[at as usize] = true;
        if f.byte(at) == 1 {
            let pm = f.word(at + 4);
            if pm & 3 != 0 {
                f.write_word(at + 4, pm & !(0x8100 | 3));
                // PCI PM requires 10 ms recovery from D3hot before register IO.
                let end = deadline(10_000_000)?;
                while clock::monotonic_ns()? < end {
                    core::hint::spin_loop();
                }
            }
            return if f.word(at + 4) & 3 == 0 {
                Ok(())
            } else {
                Err(Error::Unsupported)
            };
        }
        at = u16::from(f.byte(at + 1));
    }
    Err(Error::Unsupported)
}

impl Bus {
    fn new(r: &Trackpad) -> Result<Self, Failure> {
        if r.bus_hz != 400_000 {
            return Err(("PCI identity or bus speed", Error::Unsupported));
        }
        if r.controller_mmio != 0 {
            return Self::new_platform(r);
        }
        Self::new_lpss(r)
    }

    fn new_lpss(r: &Trackpad) -> Result<Self, Failure> {
        let f = Function(r.controller);
        let (id, subsystem) = (f.read(0), f.read(0x2c));
        if id != 0x7a4c8086 || subsystem != 0x230417aa {
            crate::log!(
                "ELAN PCI identity={:08x} subsystem={:08x} bus={}\n",
                id,
                subsystem,
                r.bus_hz
            );
            return Err(("PCI identity or bus speed", Error::Unsupported));
        }
        // Disable bus mastering and INTx before touching controller state.
        let command = f.word(4);
        f.write_word(4, (command & !4) | (1 << 10));
        enter_d0(f).map_err(|e| ("PCI D0", e))?;
        let mut bar = f.bars().map_err(|e| ("size PCI BAR", e))?[0];
        let assigned_bar = bar.base == 0;
        crate::log!(
            "ELAN firmware BAR base={:#x} bytes={:#x}\n",
            bar.base,
            bar.len
        );
        if assigned_bar {
            bar = pci::place_root_bar0(bar, r.pci_window_start..r.pci_window_end)
                .map_err(|e| ("find an address for unassigned PCI BAR", e))?;
        }
        let mmio = bar.region(0, 0x300).map_err(|e| ("map PCI BAR", e))?;
        if assigned_bar {
            f.assign_bar0(bar)
                .map_err(|e| ("program unassigned PCI BAR", e))?;
            crate::log!(
                "ELAN assigned PCI BAR base={:#x} bytes={:#x}\n",
                bar.base,
                bar.len
            );
        }
        f.write_word(4, (command & !5) | (1 << 10) | 2);
        mmio.w32(LPSS_RESETS, 0);
        mmio.w32(LPSS_RESETS, 3); // Release function reset, leave iDMA in reset.
        mmio.w32(LPSS_REMAP, bar.base as u32);
        mmio.w32(LPSS_REMAP + 4, (bar.base >> 32) as u32);
        // Raptor Lake LPSS uses a 133 MHz input clock. Use Fast-mode tHIGH
        // 600 ns, tLOW 1300 ns, with the platform's 208 ns falling time and
        // 230 ns SDA hold. Extend tLOW to keep the clock at or below 400 kHz.
        let cycles = |ns: u32| (133 * ns).div_ceil(1000);
        let high = cycles(600 + 208);
        let low = cycles(1300 + 208).max(133_000_000u32.div_ceil(r.bus_hz) - high);
        let bus = Self::enable(
            mmio,
            Some((f, assigned_bar)),
            r.address,
            Some((high - 3, low - 1, cycles(230))),
        )?;
        crate::log!(
            "ELAN LPSS BAR={:#x} bytes={:#x} PIO RX depth={} bus={}\n",
            bar.base,
            bar.len,
            bus.rx_depth,
            r.bus_hz
        );
        Ok(bus)
    }

    fn new_platform(r: &Trackpad) -> Result<Self, Failure> {
        let physical = u64::from(r.controller_mmio);
        let len = u64::from(r.controller_size);
        if len < 0x100 || !physical.is_multiple_of(4) {
            return Err(("validate platform DesignWare MMIO", Error::Invalid));
        }
        let mmio = Region {
            base: crate::memory::device_map(physical, len)
                .map_err(|e| ("map platform DesignWare MMIO", e))?,
            len,
        };
        // The firmware configuration supplies the clock and timings on this
        // ACPI adapter. Keep its Fast-mode counters and SDA hold settings.
        let bus = Self::enable(mmio, None, r.address, None)?;
        crate::klog::public!(
            "ELAN platform DesignWare MMIO={physical:#x} PIO RX depth={} bus={}",
            bus.rx_depth,
            r.bus_hz
        );
        Ok(bus)
    }

    fn enable(
        mmio: Region,
        pci: Option<(Function, bool)>,
        address: u16,
        timing: Option<(u32, u32, u32)>,
    ) -> Result<Self, Failure> {
        if mmio.r32(IC_COMP_TYPE) != 0x44570140 {
            if let Some((function, assigned_bar)) = pci {
                Self::retire_lpss(mmio, function, assigned_bar);
            }
            return Err(("DesignWare component ID", Error::Unsupported));
        }
        if timing.is_none() && !(6..=0xffff).contains(&mmio.r32(IC_FS_HCNT)) {
            return Err((
                "platform DesignWare Fast-mode high count",
                Error::Unsupported,
            ));
        }
        if timing.is_none() && !(8..=0xffff).contains(&mmio.r32(IC_FS_LCNT)) {
            return Err((
                "platform DesignWare Fast-mode low count",
                Error::Unsupported,
            ));
        }
        let bus = Self {
            pci,
            mmio,
            rx_depth: ((mmio.r32(IC_COMP_PARAM) >> 8) & 255) as usize + 1,
        };
        mmio.w32(IC_ENABLE, 0);
        deadline(TRANSFER_NS)
            .and_then(|end| wait_until(end, || mmio.r32(IC_ENABLE_STATUS) & 1 == 0))
            .map_err(|e| ("disable DesignWare", e))?;
        mmio.w32(IC_INTR_MASK, 0);
        mmio.w32(IC_DMA_CR, 0);
        mmio.r32(IC_CLR_INTR);
        if let Some((high, low, hold)) = timing {
            mmio.w32(IC_FS_HCNT, high);
            mmio.w32(IC_FS_LCNT, low);
            mmio.w32(IC_SDA_HOLD, hold);
        }
        mmio.w32(IC_CON, 1 | (2 << 1) | (1 << 5) | (1 << 6));
        mmio.w32(IC_TAR, u32::from(address));
        mmio.w32(IC_ENABLE, 1);
        deadline(TRANSFER_NS)
            .and_then(|end| wait_until(end, || mmio.r32(IC_ENABLE_STATUS) & 1 != 0))
            .map_err(|e| ("enable DesignWare", e))?;
        Ok(bus)
    }

    fn retire_lpss(mmio: Region, function: Function, assigned_bar: bool) {
        mmio.w32(LPSS_RESETS, 0);
        function.write_word(4, function.word(4) & !7);
        if assigned_bar {
            function.clear_bar0();
        }
    }

    fn transfer(&mut self, write: &[u8], read: &mut [u8]) -> Result<(), Error> {
        let m = self.mmio;
        let end = deadline(TRANSFER_NS)?;
        let mut sent = 0;
        let mut issued = 0;
        let mut received = 0;
        let mut stopped = false;
        let total = write.len() + read.len();
        if total == 0 {
            return Err(Error::Invalid);
        }
        m.r32(IC_CLR_INTR);
        loop {
            let status = m.r32(IC_RAW_INTR_STAT);
            if status & TX_ERROR != 0 {
                crate::log!(
                    "ELAN I2C abort flags={:#x} source={:#x}\n",
                    status,
                    m.r32(0x80)
                );
                return Err(Error::Invalid);
            }
            stopped |= status & STOP_DET != 0;
            while m.r32(IC_STATUS) & (1 << 3) != 0 {
                if received == issued {
                    crate::log!("ELAN I2C RX FIFO supplied an unrequested byte\n");
                    return Err(Error::Invalid);
                }
                read[received] = m.r32(IC_DATA_CMD) as u8;
                received += 1;
            }
            if stopped && sent == write.len() && received == read.len() {
                return wait_until(end, || m.r32(IC_STATUS) & (1 << 5) == 0);
            }
            while m.r32(IC_STATUS) & (1 << 1) != 0 {
                let command = if sent < write.len() {
                    let byte = write[sent];
                    sent += 1;
                    u32::from(byte)
                } else if issued < read.len() && issued - received < self.rx_depth {
                    let restart = if issued == 0 && sent != 0 { RESTART } else { 0 };
                    issued += 1;
                    READ | restart
                } else {
                    break;
                };
                let stop = if sent + issued == total { STOP } else { 0 };
                m.w32(IC_DATA_CMD, command | stop);
            }
            if clock::monotonic_ns()? >= end {
                return Err(Error::Timeout);
            }
            core::hint::spin_loop();
        }
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        // Disconnect masks attention first. Disable interrupts, controller and
        // decode, then leave the function held in reset with DMA disabled.
        self.mmio.w32(IC_INTR_MASK, 0);
        self.mmio.w32(IC_ENABLE, 0);
        if let Some((function, assigned_bar)) = self.pci {
            Self::retire_lpss(self.mmio, function, assigned_bar);
        }
    }
}

struct Hid {
    report_register: u16,
    command_register: u16,
    data_register: u16,
    input: Allocation,
}

fn word(bytes: &[u8]) -> u16 {
    u16::from_le_bytes(bytes.try_into().unwrap())
}

impl Hid {
    fn discover(bus: &mut Bus, selector: u16) -> Result<Self, Error> {
        let mut bytes = [0; 30];
        bus.transfer(&selector.to_le_bytes(), &mut bytes)?;
        let field = |i: usize| word(&bytes[i..i + 2]);
        let input = usize::from(field(10));
        if field(0) != 30
            || field(2) != 0x100
            || field(4) as usize != ELAN_DESCRIPTOR.len()
            || field(20) != 0x04f3
            || field(22) != 0x320b
            || input < elan::TOUCHPAD_INPUT_BYTES
        {
            return Err(Error::Unsupported);
        }
        Ok(Self {
            report_register: field(6),
            command_register: field(16),
            data_register: field(18),
            input: Allocation::new(input, 1)?,
        })
    }

    fn command(&self, bus: &mut Bus, opcode: u8, argument: u8) -> Result<(), Error> {
        let [low, high] = self.command_register.to_le_bytes();
        bus.transfer(&[low, high, argument, opcode], &mut [])
    }

    fn feature(&self, bus: &mut Bus, id: u8, value: u16) -> Result<(), Error> {
        let [command_low, command_high] = self.command_register.to_le_bytes();
        let [data_low, data_high] = self.data_register.to_le_bytes();
        let [low, high] = value.to_le_bytes();
        let bytes = [
            command_low,
            command_high,
            0x30 | id,
            3,
            data_low,
            data_high,
            5,
            0,
            id,
            low,
            high,
        ];
        bus.transfer(&bytes, &mut [])
    }

    fn select_mode(&self, bus: &mut Bus) -> Result<(), Failure> {
        let mut descriptor = [0; ELAN_DESCRIPTOR.len()];
        bus.transfer(&self.report_register.to_le_bytes(), &mut descriptor)
            .map_err(|e| ("read HID report descriptor", e))?;
        if descriptor != ELAN_DESCRIPTOR {
            return Err(("match HID report descriptor", Error::Unsupported));
        }
        self.feature(bus, 3, 3)
            .map_err(|e| ("set HID input mode", e))?;
        self.feature(bus, 5, 3)
            .map_err(|e| ("enable HID surface and buttons", e))
    }

    fn receive(&mut self, bus: &mut Bus) -> Result<&[u8], Error> {
        bus.transfer(&[], self.input.as_mut_slice())?;
        Ok(self.input.as_slice())
    }
}

struct Prepared {
    bus: Bus,
    hid: Hid,
    route: Route,
    pin: Option<amd_gpio::Pin>,
}

static PREPARED: Lock<Option<Prepared>> = Lock::new(None);
static DIAGNOSTICS: AtomicBool = AtomicBool::new(false);
static PROBE_FAILURE: Lock<Option<ProbeFailure>> = Lock::new(None);

#[derive(Clone, Copy)]
enum ProbeFailure {
    Aml(aml::Failure),
    Device {
        resources: Trackpad,
        failure: Failure,
    },
}

impl ProbeFailure {
    fn report(self, replay: bool) {
        match self {
            Self::Aml(error) => error.report(replay),
            Self::Device {
                resources,
                failure: (stage, error),
            } => {
                if replay {
                    resources.report();
                    crate::log!("ELAN trackpad probe omitted: {:?} at {}\n", error, stage);
                } else {
                    crate::klog::report(format_args!(
                        "ELAN trackpad probe omitted: {:?} at {} (GSI {} flags {:#x} GPIO {})",
                        error, stage, resources.irq, resources.irq_flags, resources.gpio
                    ));
                }
            }
        }
    }
}

pub fn probe(madt: &[u8], diagnostics: bool, discovery: Result<Trackpad, aml::Failure>) {
    DIAGNOSTICS.store(diagnostics, Ordering::Relaxed);
    let result = discovery.map_err(ProbeFailure::Aml).and_then(|resources| {
        resources.report();
        let prepared = prepare(madt, resources)
            .map_err(|failure| ProbeFailure::Device { resources, failure })?;
        if resources.gpio != 0 {
            crate::klog::public!(
                "ELAN trackpad probed at I2C address {:#x}, GPIO pin {}, parent GSI {}",
                resources.address,
                resources.irq,
                resources.gpio_irq
            );
        } else {
            crate::klog::event(format_args!(
                "ELAN trackpad probed at I2C address {:#x}, GSI {}",
                resources.address, resources.irq
            ));
        }
        Ok(prepared)
    });
    match result {
        Ok(prepared) => *PREPARED.lock() = Some(prepared),
        Err(failure) => {
            failure.report(false);
            if diagnostics {
                *PROBE_FAILURE.lock() = Some(failure);
            }
        }
    }
}

/// Return whether firmware trackpad discovery already owns this IOAPIC entry.
pub(crate) fn uses_route(route: Route) -> bool {
    PREPARED
        .lock()
        .as_ref()
        .is_some_and(|prepared| prepared.route.same_entry(route))
}

/// Register an AMDI0030 GPIO controller discovered from ACPI `_HID` and `_CRS`.
pub(crate) fn register_amd_gpio(physical: u64, len: u64) -> Result<(), Error> {
    amd_gpio::register(physical, len)
}

/// Return whether a physical range overlaps any registered AMDI0030 GPIO window.
pub(crate) fn amd_gpio_overlaps(range: core::ops::Range<u64>) -> bool {
    amd_gpio::overlaps(range)
}

/// Mediate AML accesses to the discovered AMDI0030 GPIO MMIO window.
pub(crate) fn amd_gpio_access(
    address: u64,
    width: u32,
    write: bool,
    value: &mut u64,
) -> Option<bool> {
    amd_gpio::access(address, width, write, value)
}

fn prepare(madt: &[u8], resources: Trackpad) -> Result<Prepared, Failure> {
    let (gsi, flags, pin) = if resources.gpio != 0 {
        let pin = amd_gpio::Pin::prepare(&resources).map_err(|e| ("prepare AMD GPIO", e))?;
        (resources.gpio_irq, resources.gpio_irq_flags, Some(pin))
    } else {
        (resources.irq, resources.irq_flags, None)
    };
    let result = (|| {
        if flags != 3 {
            return Err(("validate GPIO/IRQ resource", Error::Unsupported));
        }
        let route = ioapic::device_route(madt, gsi, true, true).map_err(|e| ("resolve GSI", e))?;
        let mut bus = Bus::new(&resources)?;
        let hid = Hid::discover(&mut bus, resources.descriptor)
            .map_err(|e| ("read HID descriptor", e))?;
        Ok(Prepared {
            bus,
            hid,
            route,
            pin,
        })
    })();
    let retain_pin_for_test =
        cfg!(feature = "m27-s5-tests") && crate::boot::flag(b"acpi-amd-gpio-pin-test");
    if result.is_err()
        && !retain_pin_for_test
        && let Some(pin) = pin
    {
        pin.release_claim();
    }
    result
}

struct Interrupt {
    route: Route,
    pin: Option<amd_gpio::Pin>,
    vector: u8,
    waiting: bool,
    pending: bool,
    unrelated: bool,
    worker: *mut Task,
}

impl Interrupt {
    fn set_masked(&self, masked: bool) {
        if let Some(pin) = self.pin {
            pin.set_masked(masked);
        }
        self.route.set_masked(self.vector, masked);
    }
}
// SAFETY: task is a boot-owned worker from publication onward and its pointer
// and wait state are only accessed under ATTENTION.
unsafe impl Send for Interrupt {}

static ATTENTION: Lock<Option<Interrupt>> = Lock::new(None);

pub fn interrupt(vector: usize) -> bool {
    let mut attention = ATTENTION.lock();
    let Some(irq) = attention
        .as_mut()
        .filter(|irq| usize::from(irq.vector) == vector)
    else {
        return false;
    };
    irq.route.set_masked(irq.vector, true);
    if irq.worker.is_null() {
        // The vector remains registered to absorb an already pending IRQ.
        return true;
    }
    if irq.pin.is_none_or(amd_gpio::Pin::acknowledge) {
        irq.pending = true;
    } else if irq.waiting {
        // Firmware can leave another GPIO source enabled on the same parent.
        // Stop instead of unmasking an unowned interrupt that could storm.
        irq.unrelated = true;
    }
    let mut wakes = WakeBatch::new();
    if irq.waiting {
        wakes.wake(irq.worker);
    }
    drop(attention);
    wakes.publish();
    true
}

fn wait_attention(end: Option<u64>) -> Result<(), Error> {
    loop {
        let flags = arch::disable();
        let mut state = ATTENTION.lock();
        let irq = state.as_mut().unwrap();
        if irq.unrelated {
            drop(state);
            arch::restore(flags);
            return Err(Error::Unsupported);
        }
        if core::mem::take(&mut irq.pending) {
            drop(state);
            arch::restore(flags);
            return Ok(());
        }
        if end.is_some_and(|limit| !clock::monotonic_ns().is_ok_and(|now| now < limit)) {
            drop(state);
            arch::restore(flags);
            return Err(Error::Timeout);
        }
        task::prepare_park(task::current());
        irq.waiting = true;
        irq.set_masked(false);
        let mut wakes = WakeBatch::new();
        if end.is_some_and(|limit| !clock::monotonic_ns().is_ok_and(|now| now < limit)) {
            irq.set_masked(true);
            wakes.wake(irq.worker);
        }
        drop(state);
        wakes.publish();
        task::park(flags);
        ATTENTION.lock().as_mut().unwrap().waiting = false;
    }
}

struct Worker {
    prepared: Prepared,
    input: input::Registration,
    timer: TaskDeadline,
    #[cfg(feature = "trackpad-handoff-trace")]
    trace: Option<crate::trackpad_trace::Trace>,
}

static STARTING: Lock<Option<Owned<Worker>>> = Lock::new(None);

pub fn activate() {
    #[cfg(feature = "trackpad-handoff-trace")]
    let mut trace = crate::trackpad_trace::Trace::create();
    let failure = PROBE_FAILURE.lock().take();
    if let Some(failure) = failure {
        failure.report(true);
    }
    let Some(prepared) = PREPARED.lock().take() else {
        #[cfg(feature = "trackpad-handoff-trace")]
        crate::trackpad_trace::note(&mut trace, "ELAN probe did not find a usable trackpad.\n");
        return;
    };
    if let Err(error) = activate_prepared(
        prepared,
        #[cfg(feature = "trackpad-handoff-trace")]
        trace,
    ) {
        crate::klog::report(format_args!(
            "ELAN trackpad activation omitted: {:?}",
            error
        ));
    }
}

fn activate_prepared(
    prepared: Prepared,
    #[cfg(feature = "trackpad-handoff-trace")] trace: Option<crate::trackpad_trace::Trace>,
) -> Result<(), Error> {
    let route = prepared.route;
    let pin = prepared.pin;
    let mut caps = [0; input::KEY_BYTES];
    caps[0x110 / 8] = 1;
    let source = input::Source::touchpad(caps, gultall_core::input::REL_AXES)?;
    let input = input::Registration::prepare(b"relmouse-elan", source)?;
    let vector = Vector::reserve()?;
    let context = Owned::new(Worker {
        prepared,
        input,
        timer: TaskDeadline::new()?,
        #[cfg(feature = "trackpad-handoff-trace")]
        trace,
    })?;
    let worker = task::construct_worker(worker_entry as *const () as u64)?;
    if let Err(error) = context.input.publish() {
        // SAFETY: private worker never ran or reached an interrupt route.
        unsafe { task::discard(worker) };
        return Err(error);
    }
    let vector = vector.publish() as u8;
    let owner = if pin.is_some() {
        "amd-gpio-trackpad"
    } else {
        "i2c-trackpad"
    };
    route.configure(vector, arch::by_index(0).apic, owner);
    if let Some(pin) = pin {
        pin.configure();
    }
    *ATTENTION.lock() = Some(Interrupt {
        route,
        pin,
        vector,
        waiting: false,
        pending: false,
        unrelated: false,
        worker,
    });
    *STARTING.lock() = Some(context);
    // SAFETY: route and fully initialized context precede runnable publication.
    unsafe { task::publish_worker(worker) };
    Ok(())
}

extern "C" fn worker_entry() -> ! {
    let mut context = STARTING.lock().take().expect("published trackpad context");
    let result = run(&mut context);
    let flags = arch::disable();
    let unrelated = {
        let mut state = ATTENTION.lock();
        let irq = state.as_mut().unwrap();
        irq.route.set_masked(irq.vector, true);
        if let Some(pin) = irq.pin {
            pin.disable();
        }
        irq.worker = core::ptr::null_mut();
        irq.unrelated
    };
    arch::restore(flags);
    if unrelated {
        crate::klog::public!("AMD GPIO trackpad route masked after an unrelated parent interrupt");
    }
    context.input.retire();
    #[cfg(feature = "trackpad-handoff-trace")]
    crate::trackpad_trace::note(&mut context.trace, "ELAN worker stopped.\n");
    drop(context);
    let (stage, error) = result.unwrap_err();
    crate::klog::report(format_args!(
        "ELAN trackpad offline: {:?} at {}",
        error, stage
    ));
    loop {
        let flags = arch::disable();
        task::prepare_park(task::current());
        task::park(flags);
    }
}

fn delay(timer: &TaskDeadline, ns: u64) -> Result<(), Error> {
    let end = deadline(ns)?;
    timer.wait(end, || {
        loop {
            let flags = arch::disable();
            let current = task::current();
            task::prepare_park(current);
            let now = clock::monotonic_ns();
            let ready = !now.is_ok_and(|now| now < end);
            if ready {
                let mut wakes = WakeBatch::new();
                wakes.wake(current);
                wakes.publish();
            }
            task::park(flags);
            if ready {
                return now.map(|_| ());
            }
        }
    })
}

fn run(context: &mut Worker) -> Result<(), Failure> {
    let source = &context.input.source;
    let Prepared { bus, hid, .. } = &mut context.prepared;
    hid.command(bus, 8, 0).map_err(|e| ("power on HID", e))?;
    delay(&context.timer, POWER_SETTLE_NS).map_err(|e| ("settle HID power", e))?;
    hid.command(bus, 1, 0).map_err(|e| ("send HID reset", e))?;
    let end = deadline(RESET_NS).map_err(|e| ("arm reset deadline", e))?;
    context.timer.wait(end, || {
        loop {
            wait_attention(Some(end)).map_err(|e| ("wait for HID reset IRQ", e))?;
            let wire = hid
                .receive(bus)
                .map_err(|e| ("transfer HID reset reply", e))?;
            if matches!(elan::input_report(wire), Ok(InputReport::Reset)) {
                return Ok::<(), Failure>(());
            }
        }
    })?;
    hid.select_mode(bus)?;
    crate::klog::report(format_args!(
        "INPUT /dev/relmouse-elan ready source={} HID wire bytes={}",
        source.id,
        hid.input.layout().size()
    ));

    let mut motion = Motion::default();
    let mut tap = Tap::default();
    let mut scroll = Scroll::default();
    let mut tap_boundary = source.report_boundary();
    let mut carry = (0, 0);
    let mut clicked = false;
    let mut button_armed = true;
    let mut bad_reports = 0;
    let mut empty_delay = EMPTY_DELAY_NS;
    let mut show_first_touch = DIAGNOSTICS.load(Ordering::Relaxed);
    loop {
        wait_attention(None).map_err(|e| ("wait for HID input", e))?;
        let boundary = source.report_boundary();
        let wire = hid.receive(bus).map_err(|e| ("transfer HID input", e))?;
        match elan::input_report(wire) {
            // A zero length completes reset only if we have a reset pending.
            // Unsolicited empty attention carries no pointer state.
            Ok(InputReport::Other | InputReport::Reset) => {
                delay(&context.timer, empty_delay)
                    .map_err(|e| ("back off empty HID attention", e))?;
                empty_delay = (empty_delay * 2).min(MAX_EMPTY_DELAY_NS);
            }
            Err(error) => {
                bad_reports += 1;
                if bad_reports == 1 || bad_reports == MAX_BAD_REPORTS {
                    crate::log!(
                        "ELAN discarded HID frame: {:?} wire={} prefix={:02x?} consecutive={}\n",
                        error,
                        wire.len(),
                        &wire[..4],
                        bad_reports
                    );
                }
                if bad_reports == MAX_BAD_REPORTS {
                    return Err(("receive valid HID reports", Error::Invalid));
                }
                if bad_reports == 1 {
                    source
                        .capture_loss()
                        .map_err(|e| ("recover pointer report gap", e))?;
                    motion = Motion::default();
                    scroll = Scroll::default();
                    tap.suppress();
                    carry = (0, 0);
                    clicked = false;
                    button_armed = false;
                    #[cfg(feature = "trackpad-handoff-trace")]
                    crate::trackpad_trace::note(&mut context.trace, "Bad report: pointer reset.\n");
                }
            }
            Ok(InputReport::Touchpad(report)) => {
                bad_reports = 0;
                let boundary_changed = boundary != tap_boundary;
                if boundary_changed {
                    tap.suppress();
                    tap_boundary = boundary;
                    scroll = Scroll::default();
                    motion = Motion::default();
                    carry = (0, 0);
                }
                let now = clock::monotonic_ns().map_err(|e| ("timestamp touchpad report", e))?;
                let tapped = tap.observe(&report, now);
                empty_delay = EMPTY_DELAY_NS;
                // Following loss, consume a release before recognizing another
                // press. A still-held click must not become a fresh action.
                button_armed |= !report.clicked;
                let next_clicked = button_armed && report.clicked;
                if show_first_touch && report.fingers.iter().any(Option::is_some) {
                    show_first_touch = false;
                    crate::log!("ELAN first touch received\n");
                }
                // The descriptor has 31 units/mm. Initially use about eight
                // desktop pixels/mm. Retain fractions for the same contact.
                let wheel = scroll.track(&report);
                let (x, y) = motion
                    .track(&report)
                    .map_or((0, 0), |(dx, dy)| (carry.0 + dx, carry.1 + dy));
                carry = (x % 4, y % 4);
                let mut events = [(0, 0, 0); 5];
                let mut count = 0;
                for event in [
                    (input::REL, 0, x / 4),
                    (input::REL, 1, y / 4),
                    (input::REL, gultall_core::input::REL_WHEEL, wheel),
                ] {
                    if event.2 != 0 {
                        events[count] = event;
                        count += 1;
                    }
                }
                if next_clicked != clicked {
                    events[count] = (1, 0x110, i32::from(next_clicked));
                    count += 1;
                }
                if count != 0 {
                    source
                        .report_at(&events[..=count], boundary)
                        .map_err(|e| ("publish touchpad report", e))?;
                }
                #[cfg(feature = "trackpad-handoff-trace")]
                if let Some(trace) = &mut context.trace {
                    trace.observe(crate::trackpad_trace::Sample {
                        now,
                        wire,
                        report: &report,
                        down: next_clicked,
                        primary: motion.primary_id(),
                        delta: (x / 4, y / 4),
                        boundary_changed,
                    });
                }
                clicked = next_clicked;
                if tapped && button_armed && !clicked {
                    for down in [1, 0] {
                        source
                            .report_at(&[(1, 0x110, down), (0, 0, 0)], boundary)
                            .map_err(|e| ("publish tap click", e))?;
                    }
                }
            }
        }
    }
}
