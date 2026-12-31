//! Boot initializes ACPICA on the BSP. Runtime callers serialize complete
//! operations, including EC transactions, under a sleeping interpreter lock.
mod facs_lock;
mod gpio;
use crate::{aml_resources, arch, boot, clock, heap::Allocation, memory, pci::Function};
use crate::{process::TaskDeadline, sync::Lock, threads::SleepLock};
use core::{
    ffi::{CStr, c_char, c_void},
    mem, ptr,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};

static EC_PATH: Lock<Option<&'static CStr>> = Lock::new(None);
static EC: crate::sync::Lock<Option<crate::acpi_ec::Controller>> = crate::sync::Lock::new(None);
/// Retained narrowly scoped quirk: ThinkPad P16 Gen 2 (TP-N3T) routes _Q14/_Q15
/// brightness keys through firmware display state without always emitting Notify(0x86/0x87).
static TP_N3T_PANEL_QUIRK: AtomicBool = AtomicBool::new(false);
static INTERPRETER: SleepLock = SleepLock::new();
static RUNTIME: AtomicBool = AtomicBool::new(false);
static CLOSING: AtomicBool = AtomicBool::new(false);
static S5_ACTIVE: AtomicBool = AtomicBool::new(false);
static DEADLINE: AtomicU64 = AtomicU64::new(0);
static OPERATION: Lock<Operation> = Lock::new(Operation::Method("boot"));
static POWER: Lock<PowerStatus> = Lock::new(PowerStatus::UNKNOWN);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Operation {
    Method(&'static str),
    Ec(u8),
    Gpe(u8),
}

impl core::fmt::Display for Operation {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Method(name) => f.write_str(name),
            Self::Ec(query) => write!(f, "_Q{query:02X}"),
            Self::Gpe(number) => write!(f, "GPE {number:#04x}"),
        }
    }
}

/// Translate a PCI_Config request into the same validated ECAM window used
/// by AML SystemMemory accesses.
#[unsafe(no_mangle)]
extern "C" fn gultall_aml_s5_pci_address(bdf: u32, register: u32) -> u64 {
    aml_resources::pci_address(bdf, register).unwrap_or(0)
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_s5_add_gpio(base: u64, len: u64, writable: u8) -> u8 {
    let result = aml_resources::add_gpio(base, len, writable != 0);
    if let Err(error) = result {
        crate::klog::public!("ACPI S5 GPIO resource unavailable: {error:?}");
    }
    u8::from(result.is_ok())
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_register_amd_gpio(base: u32, len: u32) -> u8 {
    let result = crate::i2c_trackpad::register_amd_gpio(u64::from(base), u64::from(len));
    if let Err(error) = result {
        crate::klog::public!("ACPI AMDI0030 GPIO resource unavailable: {error:?}");
    }
    u8::from(result.is_ok())
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_vmware_s5_write(bdf: u32, reg: u16, width: u32, value: u64) -> u8 {
    u8::from(s5_active() && aml_resources::vmware_s5_write(bdf, reg, width, value))
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_virtualbox_debug_io(port: u16, width: u32) -> u8 {
    u8::from(aml_resources::virtualbox_debug_io(s5_active(), port, width))
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_timer_read(port: u16, width: u32) -> u8 {
    u8::from(crate::acpi_events::permits_timer_read(port, width))
}

/// Returns 0 outside FADT SMI_CMD, 1 if executed, 2 if rejected on SMI_CMD.
#[unsafe(no_mangle)]
extern "C" fn gultall_aml_vendor_smi(port: u16, width: u32, value: u32) -> u8 {
    let Some(smi_port) = crate::acpi_events::smi_command_port() else {
        return 0;
    };
    if port != smi_port {
        return 0;
    }
    if width != 8 || EC.lock().is_some_and(|ec| ec.overlaps_io(port, 1)) {
        gultall_aml_denied(1, 1, u64::from(port), width, 2);
        return 2;
    }
    let command = value as u8;
    if !crate::acpi_events::permits_vendor_smi(port, command) {
        gultall_aml_denied(1, 1, u64::from(port), width, 5);
        return 2;
    }
    arch::outb(port, command);
    static SEEN: Lock<[(Option<Operation>, u8); 16]> = Lock::new([(None, 0); 16]);
    let operation = *OPERATION.lock();
    let mut seen = SEEN.lock();
    let already = seen
        .iter()
        .any(|&(op, cmd)| op == Some(operation) && cmd == command);
    if !already && let Some(slot) = seen.iter_mut().find(|slot| slot.0.is_none()) {
        *slot = (Some(operation), command);
        drop(seen);
        crate::klog::public!("ACPI vendor SMI command {command:#04x} completed ({operation})");
    }
    1
}

#[unsafe(no_mangle)]
unsafe extern "C" fn gultall_aml_pm1a_status_high_read(
    port: u16,
    width: u32,
    value: *mut u32,
) -> u8 {
    if !s5_active() || width != 8 || crate::acpi_events::pm1a_status_high_io() != Some(port) {
        return 0;
    }
    // SAFETY: the C OSL supplies a valid writable output scalar.
    unsafe { value.write(u32::from(arch::inb(port))) };
    1
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_pm1a_status_high_write(port: u16, width: u32, value: u32) -> u8 {
    if !s5_active()
        || width != 8
        || crate::acpi_events::pm1a_status_high_io() != Some(port)
        || value > u32::from(u8::MAX)
    {
        return 0;
    }
    // Preserve stores of zero must not replay unrelated W1C status.
    let Some(outgoing) = gultall_core::acpi::sleep::pm1_status_write(arch::inb(port), value as u8)
    else {
        return 0;
    };
    if outgoing != 0 {
        arch::outb(port, outgoing);
    }
    1
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_enable_i8042() {
    crate::i8042::enable_from_namespace();
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_lap_mode(state: u8) {
    if state <= 1 {
        crate::klog::public!("ACPI _Q3C: lap mode={state}");
    } else {
        // The OSL reports an unavailable indicator once per boot.
        crate::klog::public!("ACPI _Q3C completed without observable VCQL state");
    }
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_ac_notified(query: u8) {
    crate::klog::public!("ACPI _Q{query:02X}: AC adapter status notification delivered");
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_lid_observed(open: u8) {
    let position = if open == 0 { "closed" } else { "open" };
    crate::klog::public!("ACPI lid {position}");
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_add_debug_buffer(base: u64, limit: u64) -> u8 {
    let result = aml_resources::add_debug_buffer(base, limit);
    if let Err(error) = result {
        crate::klog::public!("ACPI debug buffer unavailable: {error:?}");
    }
    u8::from(result.is_ok())
}

/// Returns zero outside AMDI0030 GPIO, one on success, two on rejection.
#[unsafe(no_mangle)]
unsafe extern "C" fn gultall_aml_amd_gpio_access(
    address: u64,
    width: u32,
    write: u8,
    value: *mut u64,
) -> u8 {
    let mut data = if write != 0 {
        // SAFETY: for a write, the C caller passes its initialized local value.
        unsafe { value.read() }
    } else {
        0
    };
    match crate::i2c_trackpad::amd_gpio_access(address, width, write != 0, &mut data) {
        None => 0,
        Some(true) => {
            if write == 0 {
                // SAFETY: the C OSL supplies a valid writable output scalar.
                unsafe { value.write(data) };
            }
            1
        }
        Some(false) => {
            gultall_aml_denied(0, write, address, width, 2);
            2
        }
    }
}

/// Returns zero outside the ECAM window, one on success, two on rejection.
#[unsafe(no_mangle)]
unsafe extern "C" fn gultall_aml_s5_ecam_access(
    address: u64,
    width: u32,
    write: u8,
    value: *mut u64,
) -> u8 {
    // SAFETY: for a write, the C caller passes its initialized local value.
    let data = (write != 0).then(|| unsafe { value.read() });
    let Some(mapped) = aml_resources::ecam_address(address, width, data, s5_active()) else {
        return 0;
    };
    let Ok(mapped) = mapped else {
        gultall_aml_denied(2, write, address, width, 2);
        return 2;
    };
    crate::pci::with_config_access(|| {
        // SAFETY: the checked ECAM mapping is UC and pinned, and the C OSL
        // checks alignment. Writes have already passed S5 ownership checks.
        unsafe {
            match (data, width) {
                (Some(value), 8) => (mapped as *mut u8).write_volatile(value as u8),
                (Some(value), 16) => (mapped as *mut u16).write_volatile(value as u16),
                (Some(value), 32) => (mapped as *mut u32).write_volatile(value as u32),
                (None, 8) => value.write(u64::from((mapped as *const u8).read_volatile())),
                (None, 16) => value.write(u64::from((mapped as *const u16).read_volatile())),
                (None, 32) => value.write(u64::from((mapped as *const u32).read_volatile())),
                _ => unreachable!(),
            }
        }
    });
    1
}

pub(crate) fn ecdt(table: &'static [u8]) {
    if gultall_core::acpi::tp_n3t_panel_quirk(table) {
        TP_N3T_PANEL_QUIRK.store(true, Ordering::Relaxed);
    }
    *EC_PATH.lock() = gultall_core::acpi::ecdt_resources(table).map(|resources| resources.path);
    *EC.lock() = crate::acpi_ec::Controller::from_ecdt(table);
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_bind_ec(data: u16, command: u16, gpe: u8, global_lock: u8) -> u8 {
    let controller = if data == 0 && command == 0 {
        EC.lock().filter(|controller| controller.ports_available())
    } else {
        crate::acpi_ec::Controller::from_namespace(data, command, gpe)
    };
    let Some(controller) = controller else {
        return 0;
    };
    *EC.lock() = Some(controller.with_global_lock(global_lock != 0));
    1
}

pub(crate) fn with_ec_global_lock<T>(
    required: bool,
    operation: impl FnOnce() -> Result<T, gultall_core::Error>,
) -> Result<T, gultall_core::Error> {
    facs_lock::with_ec_lock(required, operation)
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_runtime() -> u8 {
    u8::from(RUNTIME.load(Ordering::Relaxed))
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_s5_active() -> u8 {
    u8::from(s5_active())
}

pub(crate) fn s5_active() -> bool {
    S5_ACTIVE.load(Ordering::Relaxed)
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_expired() -> u8 {
    let deadline = DEADLINE.load(Ordering::Relaxed);
    u8::from(
        deadline != 0
            && (facs_lock::failed() || !clock::monotonic_ns().is_ok_and(|now| now < deadline)),
    )
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_denied(space: u8, write: u8, address: u64, width: u32, reason: u8) {
    let reason = match reason {
        1 => "invalid range or width",
        2 => "outside the authorized firmware resource or conflicts with its owner",
        4 => "non-zero PCI segment",
        5 => "reserved or FADT OSPM mode-control command",
        6 => "FACS Global Lock region protected",
        7 => "EC transport error",
        _ => "unsupported address-space operation",
    };
    report_denied(space, write, address, width, reason);
}

/// Share bounded AML diagnostics with register owners. Reasons are static
/// policy descriptions and may not contain physical addresses or live data.
pub(crate) fn report_denied(space: u8, write: u8, address: u64, width: u32, reason: &'static str) {
    if S5_ACTIVE.load(Ordering::Relaxed) {
        let error = format_args!(
            "S5 AML access failed: space={space:#x} address={address:#x} width={width}\n"
        );
        crate::framebuffer::emergency(error);
        crate::serial::emergency(error);
    }
    static REPORTED: Lock<[u8; 10]> = Lock::new([0; 10]);
    let region = match space {
        0 => "SystemMemory",
        1 => "SystemIO",
        2 => "PCI_Config",
        3 => "EmbeddedControl",
        8 => "GeneralPurposeIO",
        _ => "unknown",
    };
    let class = if space < 4 { space } else { 4 };
    let index = usize::from(class * 2 + u8::from(write != 0));
    let mut reported = REPORTED.lock();
    if reported[index] >= 8 {
        return;
    }
    reported[index] += 1;
    drop(reported);
    let access = if write == 0 { "read" } else { "write" };
    let operation = *OPERATION.lock();
    if space == 0 && address != 0 {
        let (owner, offset) = aml_resources::diagnostic_offset(address);
        crate::klog::public!(
            "ACPI runtime rejected {region} {access}, width={width}: {operation}: {reason} ({owner} offset={offset:#x})"
        );
    } else {
        crate::klog::public!(
            "ACPI runtime rejected {region} {access}, width={width}: {operation}: {reason}"
        );
    }
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_runtime_denied(space: u8, write: u8, width: u32, reason: u8) {
    gultall_aml_denied(space, write, 0, width, reason);
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_ec(address: u8, write: u8, value: u8) -> u32 {
    let deadline = DEADLINE.load(Ordering::Relaxed);
    let Some(controller) = *EC.lock() else {
        gultall_aml_denied(3, write, u64::from(address), 8, 2);
        return 256;
    };
    match controller.transfer(address, (write != 0).then_some(value), deadline) {
        Ok(value) => value.into(),
        Err(_) => {
            gultall_aml_denied(3, write, u64::from(address), 8, 7);
            256
        }
    }
}

#[repr(C, align(16))]
enum Backing {
    Small(Allocation),
    Large(memory::BootScratch),
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_alloc(size: usize) -> *mut c_void {
    let Some(total) = size.checked_add(mem::size_of::<Backing>()) else {
        return ptr::null_mut();
    };
    let (backing, address) = if total <= gultall_core::PAGE as usize {
        let Ok(mut small) = Allocation::new(total, mem::align_of::<Backing>()) else {
            return ptr::null_mut();
        };
        let address = small.as_mut_ptr();
        (Backing::Small(small), address)
    } else {
        if gultall_aml_runtime() != 0 {
            return ptr::null_mut();
        }
        let Ok(mut large) = memory::BootScratch::new(total) else {
            return ptr::null_mut();
        };
        let address = large.as_mut_ptr();
        (Backing::Large(large), address)
    };
    // SAFETY: backing is uniquely owned, initialized and suitably aligned.
    // Store its release token immediately before the C payload.
    unsafe {
        let header = address.cast::<Backing>();
        header.write(backing);
        header.add(1).cast()
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn gultall_aml_free(payload: *mut c_void) {
    if payload.is_null() {
        return;
    }
    // SAFETY: ACPICA returns exactly one still-owned payload from aml_alloc.
    let backing = unsafe { payload.cast::<Backing>().sub(1).read() };
    match backing {
        Backing::Small(owner) => drop(owner),
        // Pinned boot mappings are shared by all current address spaces.
        // During the one-way transition, retain them through machine reset.
        Backing::Large(owner) if gultall_aml_runtime() != 0 => mem::forget(owner),
        Backing::Large(owner) => drop(owner),
    }
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_rsdp() -> u64 {
    boot::rsdp()
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_table(pa: u64, len: usize) -> *const u8 {
    if gultall_aml_runtime() != 0 {
        return ptr::null();
    }
    memory::firmware_bytes(pa, len).map_or(ptr::null(), <[u8]>::as_ptr)
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_region(pa: u64, len: u64, write: u8, value: u64) -> *mut c_void {
    let runtime = gultall_aml_runtime() != 0;
    if runtime
        && let Some(va) =
            aml_resources::mmio_address(pa, len, (write != 0).then_some(value), s5_active())
    {
        return va as *mut c_void;
    }
    if runtime && write != 0 && facs_lock::overlaps_facs(pa, len) {
        gultall_aml_denied(0, 1, pa, (len * 8) as u32, 6);
        return ptr::null_mut();
    }
    match memory::aml_region(pa, len, runtime) {
        Ok(va) => va as *mut c_void,
        Err(_) => {
            if runtime {
                gultall_aml_denied(0, write, pa, (len * 8) as u32, 2);
            }
            ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_time() -> u64 {
    // run() requires a working firmware clock before entering the interpreter.
    clock::monotonic_ns().unwrap_or(0)
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_delay(microseconds: u64) {
    let Ok(now) = clock::monotonic_ns() else {
        return;
    };
    let deadline = now.saturating_add(microseconds.saturating_mul(1000));
    let budget = DEADLINE.load(Ordering::Relaxed);
    let deadline = if budget == 0 {
        deadline
    } else {
        deadline.min(budget)
    };
    while clock::monotonic_ns().is_ok_and(|now| now < deadline) {
        core::hint::spin_loop();
    }
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_sleep(microseconds: u64) {
    if gultall_aml_runtime() != 0
        && !s5_active()
        && let Ok(now) = clock::monotonic_ns()
    {
        let duration = microseconds
            .saturating_mul(1000)
            .min(DEADLINE.load(Ordering::Relaxed).saturating_sub(now));
        let current = crate::task::current();
        // SAFETY: the runtime caller executes as the current kernel worker.
        // Its task remains alive for the duration of the inline timed wait.
        let task = unsafe { &*current };
        let _ = crate::process::sleep_for(task, duration);
    } else {
        gultall_aml_delay(microseconds);
    }
}

static VISIBLE: AtomicBool = AtomicBool::new(false);

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_trackpad_parent(controller: u32, dsdt: u32, bytes: u32, revision: u32) {
    crate::klog::public!(
        "AML trackpad parent I2C0={controller:#x} DSDT status={dsdt:#x} bytes={bytes} OEM revision={revision:#x}"
    );
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_trackpad_namespace(
    node: u32,
    hid: u32,
    matches: u32,
    sta: u32,
    flags: u64,
) {
    crate::klog::public!(
        "AML TPD0 namespace={node:#x} _HID status={hid:#x} ELAN0685={} _STA status={sta:#x} flags={flags:#x}",
        matches != 0
    );
}

#[unsafe(no_mangle)]
unsafe extern "C" fn gultall_aml_log(text: *const c_char) {
    // SAFETY: OSL passes a NUL-terminated stack buffer for this synchronous call.
    if let Ok(text) = unsafe { CStr::from_ptr(text) }.to_str() {
        if gultall_aml_runtime() != 0 && !s5_active() {
            static LOG_WINDOW: Lock<(u64, u8)> = Lock::new((0, 0));
            let mut window = LOG_WINDOW.lock();
            let now = clock::monotonic_ns().unwrap_or(0);
            if now >= window.0 {
                *window = (now.saturating_add(1_000_000_000), 0);
            }
            if window.1 >= 32 {
                return;
            }
            window.1 += 1;
        }
        if VISIBLE.load(Ordering::Relaxed) {
            crate::console::print(format_args!("{text}"));
        } else {
            crate::serial::print(format_args!("{text}"));
        }
    }
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_in(port: u16, width: u32) -> u32 {
    match width {
        8 => arch::inb(port).into(),
        16 => arch::inw(port).into(),
        32 => arch::inl(port),
        _ => unreachable!(),
    }
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_out(port: u16, width: u32, value: u32) {
    match width {
        8 => arch::outb(port, value as u8),
        16 => arch::outw(port, value as u16),
        32 => arch::outl(port, value),
        _ => unreachable!(),
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn gultall_aml_pci_read(
    segment: u16,
    bdf: u32,
    register: u16,
    width: u32,
    value: *mut u64,
) -> u8 {
    let address = crate::pci::Address::new(segment, Function(bdf));
    let Some(data) = address.read_config(register, width) else {
        return 0;
    };
    // SAFETY: the C OSL supplies the ACPICA output pointer for this request.
    unsafe { value.write(u64::from(data)) };
    1
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_pci_write(bdf: u32, register: u16, width: u32, value: u32) {
    let f = Function(bdf);
    match width {
        8 => f.write_byte(register, value as u8),
        16 => f.write_word(register, value as u16),
        32 => f.write(register, value),
        _ => unreachable!(),
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Trackpad {
    pub pci_window_start: u64,
    pub pci_window_end: u64,
    pub controller_mmio: u32,
    pub controller_size: u32,
    pub gpio_mmio: u32,
    pub gpio_size: u32,
    pub controller: u32,
    pub bus_hz: u32,
    pub irq: u32,
    pub gpio_irq: u32,
    pub address: u16,
    pub descriptor: u16,
    pub irq_flags: u8,
    pub gpio_irq_flags: u8,
    pub gpio: u8,
    stage: u8,
}

const _: () = assert!(mem::size_of::<Trackpad>() == 56);

impl Trackpad {
    pub fn report(self) {
        let model = if self.gpio != 0 {
            "ELAN0688"
        } else {
            "ELAN0685"
        };
        crate::log!(
            "AML {model} controller={:#x} address={:#x} speed={} HID register={:#x} interrupt={} flags={:#x} gpio={}\n",
            self.controller,
            self.address,
            self.bus_hz,
            self.descriptor,
            self.irq,
            self.irq_flags,
            self.gpio
        );
        if self.gpio != 0 {
            crate::log!(
                "ELAN MMIO I2C={:#x}+{:#x} GPIO={:#x}+{:#x} parent GSI={}\n",
                self.controller_mmio,
                self.controller_size,
                self.gpio_mmio,
                self.gpio_size,
                self.gpio_irq
            );
        } else {
            crate::log!(
                "ELAN PCI root window={:#x}..{:#x}\n",
                self.pci_window_start,
                self.pci_window_end
            );
        }
    }
}

unsafe extern "C" {
    fn gultall_aml_boot(
        trackpad: *mut Trackpad,
        a: *mut u8,
        b: *mut u8,
        retain: *mut u8,
        s5: *mut u8,
        ec_bound: *mut u8,
        ec_path: *const core::ffi::c_char,
    ) -> u32;
    fn gultall_aml_prepare_s5() -> u32;
    fn gultall_aml_sample_ac(sample: *mut PowerSample) -> u32;
    fn gultall_aml_sample_battery(sample: *mut PowerSample) -> u32;
    fn gultall_aml_enable_notifications() -> u32;
    fn gultall_aml_enable_panel(native_panel: u8) -> u32;
    fn gultall_aml_discover_gpes(modes: *mut u8);
    fn gultall_aml_gpe_event(number: u8, pressed: *mut u8) -> u32;
    fn gultall_aml_ec_event(query: u8, panel_queries: u8, pressed: *mut u8) -> u32;
}

/// Stop admission and wait for any in-flight runtime operation before native
/// storage controllers are quiesced for the irreversible transition.
pub(crate) fn stop_runtime() {
    CLOSING.store(true, Ordering::Release);
    let _owner = INTERPRETER.cleanup();
    crate::acpi_events::stop();
}

fn run(operation: Operation, budget: u64, evaluate: impl FnOnce() -> u32) -> Result<(), u32> {
    let deadline = clock::monotonic_ns()
        .map_err(|_| 0x11u32)?
        .saturating_add(budget);
    *OPERATION.lock() = operation;
    DEADLINE.store(deadline, Ordering::Relaxed);
    let status = evaluate();
    let expired = gultall_aml_expired() != 0;
    DEADLINE.store(0, Ordering::Relaxed);
    let lock_result = facs_lock::finish();
    match status {
        0 if expired => Err(0x11),
        0 => lock_result,
        error => Err(error),
    }
}

/// Evaluate the committed shutdown method under the same interpreter lock as
/// runtime power queries, with the separately audited S5 write permission.
pub(crate) fn prepare_s5() -> Result<(), u32> {
    let _owner = INTERPRETER.cleanup();
    if facs_lock::required() && !hardware_global_lock_available() {
        return Err(0x0f); // AE_SUPPORT
    }
    S5_ACTIVE.store(true, Ordering::Relaxed);
    // SAFETY: the sleeping lock gives this continuation sole ACPICA ownership.
    let result = run(Operation::Method("_PTS"), 15_000_000_000, || unsafe {
        gultall_aml_prepare_s5()
    });
    S5_ACTIVE.store(false, Ordering::Relaxed);
    result
}

pub(crate) fn hardware_global_lock_available() -> bool {
    facs_lock::available()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct PowerStatus {
    pub(crate) charge: Option<u8>,
    pub(crate) ac: Option<bool>,
    pub(crate) critical: bool,
    pub(crate) sampled_at_ns: Option<u64>,
    pub(crate) battery_unit: Option<&'static str>,
    pub(crate) battery_remaining: Option<u32>,
    pub(crate) battery_last_full: Option<u32>,
    pub(crate) battery_present: Option<bool>,
    pub(crate) battery_state: Option<&'static str>,
    pub(crate) battery_rate: Option<u32>,
    pub(crate) battery_voltage: Option<u32>,
}

impl PowerStatus {
    const UNKNOWN: Self = Self {
        charge: None,
        ac: None,
        critical: false,
        sampled_at_ns: None,
        battery_unit: None,
        battery_remaining: None,
        battery_last_full: None,
        battery_present: None,
        battery_state: None,
        battery_rate: None,
        battery_voltage: None,
    };
}

#[repr(C)]
struct PowerSample {
    remaining: u32,
    full: u32,
    state: u32,
    ac: u32,
    battery_info: u32,
    battery_status: u32,
    unit: u32,
    present: u32,
    rate: u32,
    voltage: u32,
}

impl PowerSample {
    fn status(&self, sampled_at_ns: u64) -> PowerStatus {
        let charge = if self.full == 0 || self.full == u32::MAX || self.remaining == u32::MAX {
            None
        } else {
            let full = u64::from(self.full);
            let percent = (u64::from(self.remaining) * 100 + full / 2) / full;
            Some(percent.min(100) as u8)
        };
        PowerStatus {
            charge,
            ac: match self.ac {
                0 => Some(false),
                1 => Some(true),
                _ => None,
            },
            critical: self.state != u32::MAX && self.state & 4 != 0,
            sampled_at_ns: Some(sampled_at_ns),
            battery_unit: match self.unit {
                0 => Some("mWh"),
                1 => Some("mAh"),
                _ => None,
            },
            battery_remaining: (self.unit <= 1 && self.remaining != u32::MAX)
                .then_some(self.remaining),
            battery_last_full: (self.unit <= 1).then_some(self.full),
            battery_present: match self.present {
                0 => Some(false),
                1 => Some(true),
                _ => None,
            },
            battery_state: match self.state {
                u32::MAX => None,
                state => match state & 3 {
                    0 => Some("idle"),
                    1 => Some("discharging"),
                    2 => Some("charging"),
                    _ => None,
                },
            },
            battery_rate: (self.unit <= 1 && self.rate != u32::MAX).then_some(self.rate),
            battery_voltage: (self.voltage != 0 && self.voltage != u32::MAX)
                .then_some(self.voltage),
        }
    }
}

/// Readers receive a copied sample and never enter AML.
pub(crate) fn power_status() -> PowerStatus {
    *POWER.lock()
}

const POWER_KEY: u16 = 116;
static BUTTON: Lock<Option<crate::input::Registration>> = Lock::new(None);

/// Resolve SCI resources before starting other CPUs. Polling remains
/// available if the platform does not expose a supported SCI layout.
pub(crate) fn prepare_events(madt: &[u8]) {
    if !RUNTIME.load(Ordering::Acquire) {
        return;
    }
    let mut modes = [0; 256];
    // SAFETY: the BSP still owns ACPICA and supplies 256 writable bytes.
    unsafe { gultall_aml_discover_gpes(modes.as_mut_ptr()) };
    if let Err(error) = crate::acpi_events::prepare(madt, EC.lock().map(|ec| ec.gpe()), modes) {
        crate::klog::public!("ACPI SCI route unavailable: {error:?}");
    }
}

/// Register the button before init enumerates the seat's sources.
pub(crate) fn start_runtime() {
    if !RUNTIME.load(Ordering::Acquire) {
        return;
    }
    match crate::task::construct_worker(sample_power as *const () as u64) {
        Ok(worker) => {
            let mut keys = [0; crate::input::KEY_BYTES];
            keys[usize::from(POWER_KEY / 8)] = 1 << (POWER_KEY % 8);
            let registration = crate::input::Source::new(keys)
                .and_then(|source| crate::input::Registration::prepare(b"power-button", source))
                .and_then(|registration| {
                    registration.publish()?;
                    Ok(registration)
                });
            match registration {
                Ok(registration) => *BUTTON.lock() = Some(registration),
                Err(error) => crate::klog::public!("ACPI power button unavailable: {error:?}"),
            }
            crate::acpi_events::start(worker);
            // SAFETY: the scheduler takes ownership of the new worker, whose
            // SCI route cannot interrupt before the worker first unmasks it.
            unsafe { crate::task::publish_worker(worker) };
        }
        Err(error) => crate::klog::public!("ACPI power worker unavailable: {error:?}"),
    }
}

fn report_button() {
    let source = BUTTON.lock().as_ref().map(|button| button.source.clone());
    if let Some(source) = source
        && source
            .report(&[(1, POWER_KEY, 1), (1, POWER_KEY, 0), (0, 0, 0)])
            .is_ok()
    {
        crate::klog::public!("ACPI power button delivered");
    }
}

/// A consumed AML query can fail independently of the EC transport. Only
/// a transport failure warrants dropping SCI delivery. Limit each pass so
/// repeated events leave time for other sources and telemetry.
fn service_controller(
    last_query: &mut Option<u8>,
    receipts: &mut [u8; 256],
    events: &crate::acpi_events::Pending,
) -> Result<(), u32> {
    let Some(ec) = *EC.lock() else { return Ok(()) };
    let panel_queries =
        u8::from(TP_N3T_PANEL_QUIRK.load(Ordering::Relaxed) && crate::panel_backlight::available());
    let deadline = clock::monotonic_ns()
        .map_err(|_| 0x11u32)?
        .saturating_add(1_000_000_000);
    for _ in 0..8 {
        let mut query = None;
        let transport = run(
            Operation::Method("EC query transport"),
            50_000_000,
            || match ec.query(DEADLINE.load(Ordering::Relaxed)) {
                Ok(value) => {
                    query = value;
                    0
                }
                Err(_) => 0x11,
            },
        );
        // Record the returned byte before dispatch, even if the transport
        // budget expired at completion. Idle polls have no response. Limit
        // each code independently so a noisy source cannot hide another.
        if let Some(code) = query {
            let count = &mut receipts[usize::from(code)];
            if *count < 4 {
                *count += 1;
                crate::klog::public!(
                    "ACPI EC received query={code:#04x} ({}/4) irq={} ec_gpe={} transport={transport:?}",
                    *count,
                    events.from_irq,
                    events.ec
                );
            }
        }
        transport?;
        let Some(query @ 1..) = query else { break };
        *last_query = Some(query);
        let mut pressed = 0;
        // SAFETY: sole ACPICA ownership and a private synchronous output.
        // Firmware AC-change handlers include a 500 ms stabilization delay.
        let status = run(Operation::Ec(query), 1_000_000_000, || unsafe {
            gultall_aml_ec_event(query, panel_queries, &mut pressed)
        });
        if let Err(status) = status {
            static REPORTED: Lock<[u64; 4]> = Lock::new([0; 4]);
            let mut reported = REPORTED.lock();
            let slot = &mut reported[usize::from(query / 64)];
            let bit = 1 << (query % 64);
            if *slot & bit == 0 {
                *slot |= bit;
                crate::klog::public!(
                    "ACPI runtime _Q{query:02X} failed with ACPICA status {status:#x}"
                );
            }
        }
        if pressed != 0 {
            report_button();
        }
        if crate::process::now() >= deadline {
            break;
        }
    }
    Ok(())
}

extern "C" fn sample_power() -> ! {
    if let Ok(timer) = TaskDeadline::new() {
        let mut event_input = None;
        let mut last_battery_status = None;
        let mut last_ac_error = None;
        {
            let _owner = INTERPRETER.cleanup();
            if !CLOSING.load(Ordering::Acquire) {
                if let Err(status) = run(
                    Operation::Method("button discovery"),
                    250_000_000,
                    // SAFETY: the sleeping lock gives this worker sole ACPICA ownership.
                    || unsafe { gultall_aml_enable_notifications() },
                ) {
                    crate::klog::public!("ACPI button notification registration: {status:#x}");
                }
                event_input = gpio::Input::discover();
                let native_panel = u8::from(crate::panel_backlight::available());
                if let Err(status) = run(
                    Operation::Method("lid/panel discovery"),
                    250_000_000,
                    // SAFETY: the worker owns the interpreter through registration.
                    || unsafe { gultall_aml_enable_panel(native_panel) },
                ) {
                    crate::klog::public!("ACPI lid and panel discovery: {status:#x}");
                }
            }
        }
        let mut receipts = [0u8; 256];
        let mut next_sample = 0;
        loop {
            let mut sample = PowerSample {
                remaining: u32::MAX,
                full: u32::MAX,
                state: u32::MAX,
                ac: u32::MAX,
                battery_info: u32::MAX,
                battery_status: u32::MAX,
                unit: u32::MAX,
                present: u32::MAX,
                rate: u32::MAX,
                voltage: u32::MAX,
            };
            let pending = {
                let _owner = INTERPRETER.cleanup();
                if CLOSING.load(Ordering::Acquire) {
                    break;
                }
                let events = crate::acpi_events::acknowledge();
                if event_input.as_mut().is_some_and(|input| !input.poll()) {
                    event_input = None;
                }
                let crate::acpi_events::Pending {
                    fixed_button,
                    ec: ec_gpe,
                    from_irq,
                    ..
                } = events;
                if fixed_button {
                    report_button();
                }
                let saw_gpe = events.handled_gpe;
                for number in events.gpes() {
                    let mut pressed = 0;
                    // SAFETY: the worker has sole ACPICA ownership and the
                    // output is private to this synchronous evaluation.
                    let status = run(Operation::Gpe(number), 250_000_000, || unsafe {
                        gultall_aml_gpe_event(number, &mut pressed)
                    });
                    crate::acpi_events::finish_gpe(number, status.is_ok());
                    if let Err(error) = status {
                        crate::klog::public!(
                            "ACPI GPE {number:#04x} masked after AML error {error:#x}"
                        );
                    }
                    if pressed != 0 {
                        report_button();
                    }
                }
                let mut last_query = None;
                let service = service_controller(&mut last_query, &mut receipts, &events);
                let saw_query = last_query.is_some();
                let ec_fallback = service.is_err() && crate::acpi_events::poll_ec_after_error();
                if ec_fallback {
                    crate::klog::public!(
                        "ACPI EC switched to polling after a transport error: {service:?} last_query={last_query:x?}",
                    );
                }
                if from_irq
                    && !events.isolated_button
                    && !fixed_button
                    && !ec_gpe
                    && !saw_query
                    && !saw_gpe
                    && !ec_fallback
                {
                    crate::acpi_events::unclaimed_interrupt();
                }
                if fixed_button || saw_query || saw_gpe || crate::process::now() >= next_sample {
                    // SAFETY: sole ACPICA ownership and a private synchronous output.
                    let ac = run(Operation::Method("_PSR/_LID"), 250_000_000, || unsafe {
                        gultall_aml_sample_ac(&mut sample)
                    });
                    let ac_error = ac.err();
                    if ac_error != last_ac_error {
                        if let Some(status) = ac_error {
                            crate::klog::public!("ACPI adapter status unavailable: {status:#x}");
                        }
                        last_ac_error = ac_error;
                    }
                    // SAFETY: same ownership. Use a new budget in case AC sampling stalled.
                    let battery = run(
                        Operation::Method("_BIX/_BIF/_BST"),
                        250_000_000,
                        || unsafe { gultall_aml_sample_battery(&mut sample) },
                    );
                    let diagnostic = (battery.err(), sample.battery_info, sample.battery_status);
                    if last_battery_status.replace(diagnostic) != Some(diagnostic)
                        && diagnostic != (None, 0, 0)
                    {
                        crate::klog::public!(
                            "ACPI battery unavailable: sample={:?} info={:#x} status={:#x}",
                            diagnostic.0,
                            diagnostic.1,
                            diagnostic.2
                        );
                    }
                    let sampled_at_ns = crate::process::now();
                    *POWER.lock() =
                        if ac.is_ok() || battery.is_ok() || sample.ac <= 1 || sample.present <= 1 {
                            sample.status(sampled_at_ns)
                        } else {
                            PowerStatus::UNKNOWN
                        };
                    next_sample = sampled_at_ns.saturating_add(2_000_000_000);
                }
                crate::acpi_events::clear_ec_edge();
                service.is_ok() && EC.lock().is_some_and(|ec| ec.event_pending())
            };
            let now = crate::process::now();
            let deadline = if pending {
                next_sample.min(now.saturating_add(20_000_000))
            } else if EC.lock().is_some() && crate::acpi_events::polling() {
                next_sample.min(now.saturating_add(100_000_000))
            } else {
                next_sample
            };
            let deadline = if event_input.is_some() {
                deadline.min(now.saturating_add(25_000_000))
            } else {
                deadline
            };
            crate::acpi_events::wait(&timer, deadline);
        }
    } else {
        crate::klog::public!("ACPI power worker timer allocation failed");
    }
    crate::acpi_events::stop();
    crate::task::finish_worker()
}

#[derive(Clone, Copy)]
pub enum Failure {
    Clock,
    Interpreter { stage: &'static str, status: u32 },
}

impl Failure {
    pub fn report(self, replay: bool) {
        let print = |args| {
            if replay {
                crate::log!("{}\n", args);
            } else {
                crate::klog::report(args);
            }
        };
        match self {
            Self::Clock => print(format_args!("AML unavailable: no monotonic firmware clock")),
            Self::Interpreter { stage, status } => print(format_args!(
                "AML trackpad discovery status={:#x} at {}",
                status, stage
            )),
        }
    }
}

pub(crate) struct BootDiscovery {
    pub trackpad: Option<Result<Trackpad, Failure>>,
    pub sleep_types: Option<(u8, u8, bool)>,
}

/// Evaluate the requested firmware contracts in one BSP-owned interpreter
/// session before publishing CPUs. Only validated, copied results escape.
pub(crate) fn discover_boot(trackpad_enabled: bool, visible: bool, sleep: bool) -> BootDiscovery {
    let mut result = BootDiscovery {
        trackpad: trackpad_enabled.then_some(Err(Failure::Clock)),
        sleep_types: None,
    };
    facs_lock::configure();
    aml_resources::discover_hardware_resources();
    let ec_path = *EC_PATH.lock();
    if gultall_aml_rsdp() == 0 || clock::monotonic_ns().is_err() {
        return result;
    }
    let mut trackpad = Trackpad::default();
    let (mut a, mut b) = (u8::MAX, u8::MAX);
    let mut retained = 0;
    let mut s5_aml = 0;
    let mut ec_bound = 0;
    let trackpad_out = if trackpad_enabled {
        &mut trackpad
    } else {
        ptr::null_mut()
    };
    let (a_out, b_out) = if sleep {
        (&mut a as *mut u8, &mut b as *mut u8)
    } else {
        (ptr::null_mut(), ptr::null_mut())
    };
    VISIBLE.store(visible, Ordering::Relaxed);
    // SAFETY: called on the BSP before CPU publication with a live checked
    // boot memory map. Non-null outputs are private and live until the call
    // ends. The optional ECDT path is a validated, retained C string.
    let status = run(
        Operation::Method("namespace initialization"),
        5_000_000_000,
        || {
            // SAFETY: only the BSP can enter ACPICA during this phase. The
            // validated outputs and ECDT string remain live for the call.
            unsafe {
                gultall_aml_boot(
                    trackpad_out,
                    a_out,
                    b_out,
                    &mut retained,
                    &mut s5_aml,
                    &mut ec_bound,
                    ec_path.map_or(ptr::null(), core::ffi::CStr::as_ptr),
                )
            }
        },
    )
    .err()
    .unwrap_or(0);
    VISIBLE.store(false, Ordering::Relaxed);
    if let Some(path) = ec_path
        && ec_bound == 0
    {
        crate::klog::public!("ACPI EC unavailable at {:?}", path);
    }
    if ec_bound == 0 {
        *EC.lock() = None;
    }
    RUNTIME.store(retained != 0, Ordering::Release);
    if retained != 0 {
        crate::klog::public!(
            "ACPI runtime namespace ready; embedded controller={}",
            ec_bound != 0
        );
    } else {
        crate::klog::public!("ACPI runtime namespace unavailable: ACPICA status {status:#x}");
    }
    result.trackpad = trackpad_enabled.then(|| trackpad_result(trackpad, status));
    if s5_aml != 0 && facs_lock::required() && !hardware_global_lock_available() {
        crate::klog::public!("ACPI S5 unavailable: FACS Global Lock resources");
    } else {
        result.sleep_types = (a < 8 && b < 8).then_some((a, b, s5_aml != 0));
    }
    result
}

fn trackpad_result(trackpad: Trackpad, status: u32) -> Result<Trackpad, Failure> {
    if status != 0 {
        let stage = match trackpad.stage {
            1 => "initialize ACPICA",
            2 => "initialize ACPI tables",
            3 => "install SystemMemory handler",
            4 => "load AML tables",
            5 => "enable AML subsystem",
            6 => "initialize AML namespace",
            7 => "find ELAN0685",
            8 => "read trackpad _CRS",
            9 => "bind firmware controllers",
            10 => "read HID _DSM",
            11 => "controller _PS0",
            12 => "trackpad _PS0",
            _ => "AML discovery",
        };
        Err(Failure::Interpreter { stage, status })
    } else {
        Ok(trackpad)
    }
}
