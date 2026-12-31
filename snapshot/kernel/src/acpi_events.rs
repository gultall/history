//! SCI transport for FADT fixed events and namespace handlers.
//! The interrupt masks the level route and wakes the thread that owns AML.
use crate::{
    arch,
    ioapic::Route,
    process::TaskDeadline,
    sync::Lock,
    task::{self, Task, WakeBatch},
};
use gultall_core::{
    Error,
    acpi::events::{POWER_BUTTON, SciGuard, SciNotice, isolate_control_button},
    acpi::power::{FadtRegisters, GpeBlock, platform_io_available},
};

#[derive(Clone, Copy)]
struct Ports {
    control: u16,
    event: Option<u16>,
    fixed: Option<u16>,
    // (status register, enable register, mask)
    ec: Option<(u16, u16, u8)>,
    gpe: [Option<GpeBlock>; 2],
}

#[derive(Default)]
pub(crate) struct Pending {
    pub(crate) fixed_button: bool,
    pub(crate) isolated_button: bool,
    pub(crate) ec: bool,
    pub(crate) from_irq: bool,
    pub(crate) handled_gpe: bool,
    gpes: [u64; 4],
}

impl Pending {
    pub(crate) fn gpes(&self) -> impl Iterator<Item = u8> + '_ {
        (0..=u8::MAX).filter(|gpe| self.gpes[usize::from(*gpe / 64)] & (1 << (*gpe % 64)) != 0)
    }
}

/// Status at dispatch, before servicing the EC can change the evidence.
/// Only the first retry and permanent fallback publish these masks.
#[derive(Clone, Copy, Default)]
struct Sources {
    pm1: Option<(u16, u16)>,
    fixed_button: bool,
    active_gpes: [u64; 4],
}

struct Interrupt {
    route: Route,
    vector: u8,
    ports: Ports,
    worker: *mut Task,
    waiting: bool,
    pending: bool,
    guard: SciGuard,
    sources: Sources,
    isolated_button_once: bool,
    handlers: [u8; 256],
    gpe_window: u64,
    gpe_count: [u8; 256],
}

// SAFETY: STATE serializes the worker pointer and its wait state. The worker
// masks the route and removes the pointer before leaving its continuation.
unsafe impl Send for Interrupt {}

static FADT: Lock<&'static [u8]> = Lock::new(&[]);
static PREPARED: Lock<Option<(Route, Ports)>> = Lock::new(None);
static HANDLERS: Lock<[u8; 256]> = Lock::new([0; 256]);
static STATE: Lock<Option<Interrupt>> = Lock::new(None);

pub(crate) fn fadt(table: &'static [u8]) {
    *FADT.lock() = table;
}

pub(crate) fn fadt_facs() -> Result<Option<u64>, Error> {
    gultall_core::acpi::facs_address(*FADT.lock())
}

pub(crate) fn fadt_registers() -> FadtRegisters {
    FadtRegisters::parse(*FADT.lock())
}

pub(crate) fn smi_command_port() -> Option<u16> {
    fadt_registers().smi_cmd()
}

pub(crate) fn permits_vendor_smi(port: u16, value: u8) -> bool {
    fadt_registers().permits_vendor_smi(port, value)
}

pub(crate) fn pm1a_status_high_io() -> Option<u16> {
    fadt_registers().pm1a_status_high_io()
}

/// AML may read the FADT-owned PM timer without altering native clock
/// state. Status, enable, sleep and reset ports remain with their owners.
pub(crate) fn permits_timer_read(port: u16, width: u32) -> bool {
    width == 32
        && fadt_registers()
            .pm_timer()
            .is_some_and(|(timer, _)| timer == port)
}

/// Reject aliases of fixed ACPI registers and x86 platform ports. The
/// low ISA range only admits the conventional EC data/command addresses.
pub(crate) fn ec_ports_available(data: u16, command: u16) -> bool {
    let regs = fadt_registers();
    data != command
        && [data, command].into_iter().all(|port| {
            let usable =
                matches!(port, 0x62 | 0x66) || port >= 0x100 && platform_io_available(port, 1);
            usable && !regs.claims_io(port, 1)
        })
}

/// The current implementation supports one PM1 fixed register block. Give the
/// terminal Global Lock consumer access only to its checked status/control ports.
pub(crate) fn global_lock_resources() -> Option<(&'static [u8], u16, u16)> {
    let table = *FADT.lock();
    let (status, control) = FadtRegisters::parse(table).global_lock_io()?;
    Some((table, status, control))
}

/// Resolve the firmware-described SCI and its checked I/O registers while
/// device mappings remain private to the BSP. Only supported sources are armed.
pub(crate) fn prepare(
    madt: &[u8],
    ec_gpe: Option<u8>,
    mut handlers: [u8; 256],
) -> Result<(), Error> {
    let table = *FADT.lock();
    let sci = u16::from_le_bytes(
        table
            .get(46..48)
            .ok_or(Error::Unsupported)?
            .try_into()
            .unwrap(),
    );
    if sci == 0 {
        return Err(Error::Unsupported);
    }
    let regs = FadtRegisters::parse(table);
    let control = regs.pm1a_cnt_io().ok_or(Error::Unsupported)?;
    let fixed = regs.pm1a_fixed_button_io();
    let gpe = regs.gpe_blocks();
    let ports = |number| gpe.iter().flatten().find_map(|block| block.ports(number));
    let ec = ec_gpe.and_then(ports);
    for (number, mode) in (0..=u8::MAX).zip(&mut handlers) {
        if Some(number) == ec_gpe || ports(number).is_none() {
            *mode = 0;
        }
    }
    let route = crate::ioapic::sci_route(madt, sci)?;
    if crate::i2c_trackpad::uses_route(route) {
        return Err(Error::Invalid);
    }
    *HANDLERS.lock() = handlers;
    *PREPARED.lock() = Some((
        route,
        Ports {
            control,
            event: regs.pm1a_event_io(),
            fixed,
            ec,
            gpe,
        },
    ));
    Ok(())
}

/// Enter ACPI mode after SMP startup and before programming legacy input.
/// Firmware may change controller routing during the ACPI-enable SMI.
pub(crate) fn enter_boot_mode() {
    let regs = fadt_registers();
    let Some(control) = regs.pm1a_cnt_io() else {
        return;
    };
    if let Some((route, _)) = *PREPARED.lock() {
        route.mask_existing();
    }
    let command = regs.enable_command();
    if let Err(error) = enable_mode(control, command) {
        *PREPARED.lock() = None;
        crate::klog::public!("ACPI SCI mode unavailable: {error:?}");
    }
}

fn enable_mode(control: u16, command: Option<(u16, u8)>) -> Result<(), Error> {
    if arch::inw(control) & 1 != 0 {
        return Ok(());
    }
    let (port, command) = command.ok_or(Error::Unsupported)?;
    let deadline = crate::clock::monotonic_ns()?.saturating_add(100_000_000);
    crate::klog::public!("ACPI SCI: requesting firmware ACPI mode via {port:#06x}");
    arch::outb(port, command);
    while arch::inw(control) & 1 == 0 {
        if crate::clock::monotonic_ns()? >= deadline {
            return Err(Error::Timeout);
        }
        core::hint::spin_loop();
    }
    crate::klog::public!("ACPI SCI: firmware ACPI mode enabled");
    Ok(())
}

pub(crate) fn start(worker: *mut Task) {
    let Some((route, ports)) = PREPARED.lock().take() else {
        return;
    };
    let Ok(vector) = crate::virtio_pci::Vector::reserve() else {
        return;
    };
    let vector = vector.publish() as u8;
    route.configure(vector, arch::by_index(0).apic, "acpi-sci");
    crate::klog::public!("ACPI SCI configured vector={vector}");
    *STATE.lock() = Some(Interrupt {
        route,
        vector,
        ports,
        worker,
        waiting: false,
        pending: false,
        guard: SciGuard::default(),
        sources: Sources::default(),
        isolated_button_once: false,
        handlers: *HANDLERS.lock(),
        gpe_window: 0,
        gpe_count: [0; 256],
    });
}

pub(crate) fn interrupt(vector: usize) -> bool {
    let mut state = STATE.lock();
    let Some(irq) = state
        .as_mut()
        .filter(|irq| usize::from(irq.vector) == vector)
    else {
        return false;
    };
    irq.route.set_masked(irq.vector, true);
    if irq.guard.polling() {
        return true;
    }
    irq.pending = true;
    let mut wakes = WakeBatch::new();
    if irq.waiting {
        wakes.wake(irq.worker);
    }
    drop(state);
    wakes.publish();
    true
}

/// Called from the AML worker with the route masked. Clear only owned
/// write-one-to-clear status bits. Preserve edges across worker sleep.
pub(crate) fn acknowledge() -> Pending {
    let now = crate::process::now();
    let mut noisy = [0u64; 4];
    let flags = arch::disable();
    let mut state = STATE.lock();
    let mut result = Pending::default();
    if let Some(irq) = state.as_mut() {
        irq.route.set_masked(irq.vector, true);
        result.from_irq = core::mem::take(&mut irq.pending);
        irq.guard.sampled(now);
        let status = irq
            .ports
            .event
            .filter(|_| result.from_irq || irq.ports.fixed.is_some())
            .map(|port| (port, arch::inw(port)));
        if result.from_irq {
            irq.sources = Sources {
                pm1: status.map(|(port, sts)| (sts, arch::inw(port + 2))),
                fixed_button: irq.ports.fixed.is_some(),
                active_gpes: [0; 4],
            };
        }
        // A control-method device reports through Notify. A simultaneous
        // fixed source must not synthesize a second key or hold SCI high.
        // Credit only the first successful isolation to avoid bypassing
        // the storm guard if firmware keeps re-enabling the source.
        if result.from_irq
            && let Some(port) = irq.ports.event
            && let Some((sts, enable)) = irq.sources.pm1
            && sts & enable & POWER_BUTTON != 0
            && let Some(masked) = isolate_control_button(
                irq.sources.fixed_button,
                arch::inw(irq.ports.control),
                sts,
                enable,
            )
        {
            arch::outw(port + 2, masked);
            if arch::inw(port + 2) & POWER_BUTTON == 0 {
                // Disabling delivery does not retire the latched event.
                // W1C only the active alias, never replay the status word.
                arch::outw(port, POWER_BUTTON);
                if !irq.isolated_button_once {
                    irq.isolated_button_once = true;
                    result.isolated_button = true;
                }
            }
        }
        if let Some(port) = irq.ports.fixed
            && status.is_some_and(|(_, sts)| sts & POWER_BUTTON != 0)
        {
            arch::outw(port, POWER_BUTTON);
            result.fixed_button = true;
        }
        if let Some((status, _, mask)) = irq.ports.ec
            && arch::inb(status) & mask != 0
        {
            arch::outb(status, mask);
            result.ec = true;
        }
        if now >= irq.gpe_window {
            irq.gpe_window = now.saturating_add(1_000_000_000);
            irq.gpe_count.fill(0);
        }
        for block in irq.ports.gpe.into_iter().flatten() {
            for index in 0..block.half {
                let status = block.base + u16::from(index);
                let enable = status + u16::from(block.half);
                let active = arch::inb(status) & arch::inb(enable);
                for bit in 0..8 {
                    let number = block.first + index * 8 + bit;
                    let mask = 1 << bit;
                    let mode = irq.handlers[usize::from(number)];
                    if active & mask == 0 {
                        continue;
                    }
                    if result.from_irq {
                        irq.sources.active_gpes[usize::from(number / 64)] |= 1 << (number % 64);
                    }
                    if mode == 0 {
                        continue;
                    }
                    arch::outb(enable, arch::inb(enable) & !mask);
                    result.handled_gpe = true;
                    let count = &mut irq.gpe_count[usize::from(number)];
                    if *count == 16 {
                        irq.handlers[usize::from(number)] = 0;
                        noisy[usize::from(number / 64)] |= 1 << (number % 64);
                        continue;
                    }
                    *count += 1;
                    if mode == 1 {
                        arch::outb(status, mask);
                    }
                    result.gpes[usize::from(number / 64)] |= 1 << (number % 64);
                }
            }
        }
    }
    drop(state);
    arch::restore(flags);
    if result.isolated_button {
        crate::klog::public!("ACPI SCI: masked stray fixed source for control-method power button");
    }
    for number in 0..=u8::MAX {
        if noisy[usize::from(number / 64)] & (1 << (number % 64)) != 0 {
            crate::klog::public!("ACPI GPE {number:#04x} masked after repeated assertion");
        }
    }
    result
}

/// Clear a level source after its method runs. A failing source stays
/// masked for the rest of the boot, while other events can still rearm.
pub(crate) fn finish_gpe(number: u8, success: bool) {
    let flags = arch::disable();
    if let Some(irq) = STATE.lock().as_mut() {
        if irq.handlers[usize::from(number)] == 2
            && let Some((status, _, mask)) = irq.gpe_ports(number)
        {
            arch::outb(status, mask);
        }
        if !success {
            irq.handlers[usize::from(number)] = 0;
        }
    }
    arch::restore(flags);
}

/// Mask SCI while the current AML worker polls its owned fixed status bit.
/// The interrupt and acknowledgment paths leave GBL_STS alone.
pub(crate) fn mask_for_global_lock(control: u16) -> bool {
    let flags = arch::disable();
    let masked = STATE.lock().as_ref().is_none_or(|irq| {
        if irq.worker != task::current() || irq.waiting || irq.ports.control != control {
            return false;
        }
        irq.route.set_masked(irq.vector, true);
        true
    });
    arch::restore(flags);
    masked
}

pub(crate) fn polling() -> bool {
    let flags = arch::disable();
    let polling = STATE
        .lock()
        .as_ref()
        .is_none_or(|irq| irq.guard.polling() || irq.ports.ec.is_none());
    arch::restore(flags);
    polling
}

/// Detach only the EC source when its transport stops responding. An
/// unrouted controller is already polled and cannot hold the shared SCI.
pub(crate) fn poll_ec_after_error() -> bool {
    let flags = arch::disable();
    let changed = STATE.lock().as_mut().is_some_and(|irq| {
        let Some((status, enable, mask)) = irq.ports.ec.take() else {
            return false;
        };
        arch::outb(enable, arch::inb(enable) & !mask);
        arch::outb(status, mask);
        true
    });
    arch::restore(flags);
    changed
}

/// A late delivery can find its source already gone. Account only for
/// unclaimed IRQs, preserving pending work and every enabled source on
/// retry. Only wait() may unmask the route after the worker finishes AML.
pub(crate) fn unclaimed_interrupt() {
    let now = crate::process::now();
    let flags = arch::disable();
    let notice = STATE.lock().as_mut().and_then(|irq| {
        let notice = irq.guard.unclaimed(now);
        if notice == Some(SciNotice::Poll) {
            irq.route.set_masked(irq.vector, true);
            irq.disable_sources();
            irq.pending = false;
        }
        notice.map(|notice| (notice, irq.sources))
    });
    arch::restore(flags);
    let Some((notice, sources)) = notice else {
        return;
    };
    crate::klog::public!(
        "ACPI SCI sources pm1_sts_en={:04x?} fixed_button={} gpe_active_lo_to_hi={:016x?}",
        sources.pm1,
        sources.fixed_button,
        sources.active_gpes
    );
    match notice {
        SciNotice::Retry => {
            crate::klog::public!("ACPI SCI: unclaimed interrupt, retrying route");
        }
        SciNotice::Poll => {
            crate::klog::public!(
                "ACPI SCI switched to polling after repeated unclaimed interrupts"
            );
        }
    }
}

/// EC command completion also raises its GPE. Clear completion edges before
/// unmasking. The worker rechecks SCI_EVT afterward for actual notifications.
pub(crate) fn clear_ec_edge() {
    let flags = arch::disable();
    if let Some((status, _, mask)) = STATE.lock().as_ref().and_then(|irq| irq.ports.ec) {
        arch::outb(status, mask);
    }
    arch::restore(flags);
}

pub(crate) fn wait(timer: &TaskDeadline, deadline: u64) {
    // Only this worker changes the guard. A timer wake during a quiet
    // period can service events but must not re-enable the route early.
    let flags = arch::disable();
    let recheck = STATE.lock().as_ref().and_then(|irq| irq.guard.recheck_at());
    arch::restore(flags);
    let deadline = recheck.map_or(deadline, |at| deadline.min(at));
    timer.wait(deadline, || {
        let flags = arch::disable();
        let mut state = STATE.lock();
        if let Some(irq) = state.as_mut().filter(|irq| !irq.guard.polling()) {
            if irq.pending {
                drop(state);
                arch::restore(flags);
                return;
            }
            irq.waiting = true;
            if let Some(port) = irq.ports.fixed {
                let enabled = arch::inw(port + 2);
                arch::outw(port + 2, enabled | POWER_BUTTON);
            }
            if let Some((_, enable, mask)) = irq.ports.ec {
                arch::outb(enable, arch::inb(enable) | mask);
            }
            irq.configure_gpes(true);
            if recheck.is_none() {
                irq.route.set_masked(irq.vector, false);
            }
        }
        let worker = task::current();
        task::prepare_park(worker);
        let mut wakes = WakeBatch::new();
        if crate::process::now() >= deadline {
            wakes.wake(worker);
        }
        drop(state);
        wakes.publish();
        task::park(flags);
        let flags = arch::disable();
        if let Some(irq) = STATE.lock().as_mut() {
            irq.waiting = false;
        }
        arch::restore(flags);
    });
}

/// Remove our sources and the externally wakeable pointer before retirement.
/// Boot firmware and unrelated status/enable bits retain their own policy.
pub(crate) fn stop() {
    let flags = arch::disable();
    if let Some(irq) = STATE.lock().take() {
        irq.route.set_masked(irq.vector, true);
        irq.disable_sources();
    }
    arch::restore(flags);
}

impl Interrupt {
    fn gpe_ports(&self, number: u8) -> Option<(u16, u16, u8)> {
        self.ports
            .gpe
            .iter()
            .flatten()
            .find_map(|block| block.ports(number))
    }

    fn configure_gpes(&self, enabled: bool) {
        for block in self.ports.gpe.into_iter().flatten() {
            for index in 0..block.half {
                let begin = usize::from(block.first) + usize::from(index) * 8;
                let mask = self.handlers[begin..begin + 8]
                    .iter()
                    .enumerate()
                    .fold(0, |mask, (bit, mode)| mask | (u8::from(*mode != 0) << bit));
                if mask != 0 {
                    let port = block.base + u16::from(index) + u16::from(block.half);
                    let old = arch::inb(port);
                    arch::outb(port, if enabled { old | mask } else { old & !mask });
                }
            }
        }
    }

    fn disable_sources(&self) {
        if arch::inw(self.ports.control) & 1 == 0 {
            return;
        }
        self.configure_gpes(false);
        if let Some(port) = self.ports.fixed {
            arch::outw(port + 2, arch::inw(port + 2) & !POWER_BUTTON);
        }
        if let Some((_, enable, mask)) = self.ports.ec {
            arch::outb(enable, arch::inb(enable) & !mask);
        }
    }
}
