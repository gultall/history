//! Firmware-discovered FADT power registers and namespace S5 preparation.
use crate::{arch, memory, sync::Lock};
use gultall_core::acpi::power::{Address, FadtRegisters, Sleep, platform_io_available};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Shutdown,
    Reboot,
}

impl Action {
    pub(crate) fn from_raw(value: u64) -> Option<Self> {
        match value {
            1 => Some(Self::Shutdown),
            2 => Some(Self::Reboot),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
enum RegisterAddress {
    Port(u16),
    Memory(u64),
}

impl RegisterAddress {
    fn bind(address: Address, bytes: u8) -> Option<Self> {
        match address {
            Address::Io(port) => Some(Self::Port(port)),
            Address::Memory(physical) => memory::device_map(physical, u64::from(bytes))
                .ok()
                .map(Self::Memory),
        }
    }

    fn read_word(self) -> u16 {
        match self {
            Self::Port(port) => arch::inw(port),
            // SAFETY: FADT validation established width and alignment. The
            // boot aperture permanently maps the advertised device register UC.
            Self::Memory(va) => unsafe { (va as *const u16).read_volatile() },
        }
    }

    fn write_word(self, value: u16) {
        match self {
            Self::Port(port) => arch::outw(port, value),
            // SAFETY: as in read_word; this is a writable control register.
            Self::Memory(va) => unsafe { (va as *mut u16).write_volatile(value) },
        }
    }

    fn write_byte(self, value: u8) {
        match self {
            Self::Port(port) => arch::outb(port, value),
            // SAFETY: the permanent UC mapping covers the firmware's byte register.
            Self::Memory(va) => unsafe { (va as *mut u8).write_volatile(value) },
        }
    }
}

#[derive(Clone, Copy)]
enum Transition {
    Reset(RegisterAddress, u8),
    Sleep(Sleep<RegisterAddress>, u8, u8, bool),
}

pub(crate) struct Prepared {
    transition: Transition,
    s5_status: Option<u16>,
}

#[derive(Debug)]
pub(crate) enum FirmwareFailure {
    #[cfg(not(feature = "qualification"))]
    Usb(gultall_core::Error),
    #[cfg(not(feature = "qualification"))]
    Pci(gultall_core::Error),
    #[cfg(not(feature = "qualification"))]
    Nvme(gultall_core::Error),
    Aml(u32),
}

impl core::fmt::Display for FirmwareFailure {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            #[cfg(not(feature = "qualification"))]
            Self::Usb(error) => write!(f, "USB quiescence {error:?}"),
            #[cfg(not(feature = "qualification"))]
            Self::Pci(error) => write!(f, "PCI storage forwarding {error:?}"),
            #[cfg(not(feature = "qualification"))]
            Self::Nvme(error) => write!(f, "NVMe quiescence {error:?}"),
            Self::Aml(status) => write!(f, "ACPICA status {status:#x}"),
        }
    }
}

impl Prepared {
    /// Called after storage flush and process retirement, in thread context.
    /// Failure after this point cannot return to the retired session.
    pub(crate) fn prepare_firmware(&self) -> Result<(), FirmwareFailure> {
        crate::aml::stop_runtime();
        #[cfg(not(feature = "qualification"))]
        crate::nvme::shutdown().map_err(FirmwareFailure::Nvme)?;
        #[cfg(not(feature = "qualification"))]
        crate::usb::quiesce().map_err(FirmwareFailure::Usb)?;
        #[cfg(not(feature = "qualification"))]
        crate::pci::retire_storage_forwarding().map_err(FirmwareFailure::Pci)?;
        if let Transition::Sleep(_, _, _, true) = self.transition {
            crate::aml::prepare_s5().map_err(FirmwareFailure::Aml)?;
            crate::klog::public!("power: firmware prepared S5");
        }
        Ok(())
    }
}

pub(crate) struct BootPower {
    reset: Option<Transition>,
    sleep: Option<Sleep<RegisterAddress>>,
}

impl BootPower {
    pub(crate) fn has_sleep_control(&self) -> bool {
        self.sleep.is_some()
    }

    pub(crate) fn publish(self, types: Option<(u8, u8, bool)>) {
        let sleep = self
            .sleep
            .zip(types)
            .map(|(control, (type_a, type_b, aml))| {
                Transition::Sleep(control, type_a, type_b, aml)
            });
        *RESET.lock() = self.reset;
        *SLEEP.lock() = sleep;
        crate::klog::public!(
            "ACPI power: S5={} reset={}",
            sleep.is_some(),
            self.reset.is_some()
        );
    }
}

static FIRMWARE: Lock<&'static [u8]> = Lock::new(&[]);
static SLEEP: Lock<Option<Transition>> = Lock::new(None);
static RESET: Lock<Option<Transition>> = Lock::new(None);

pub(crate) fn fadt(table: &'static [u8]) {
    *FIRMWARE.lock() = table;
}

fn available(address: Address, bytes: u8) -> bool {
    match address {
        Address::Io(port) => platform_io_available(port, bytes),
        // Device mapping also rejects RAM and firmware storage. A power
        // descriptor may never borrow an existing APIC or other device page.
        Address::Memory(physical) => !memory::boot_mapping_present(physical & !0xfff),
    }
}

pub(crate) fn discover() -> BootPower {
    let regs = FadtRegisters::parse(*FIRMWARE.lock());
    let sleep = regs.sleep();
    // Check every candidate before creating any mapping: disjoint power
    // registers can share one physical page, including sleep control/status.
    let reset = regs.reset().filter(|reset| match reset.address {
        Address::Io(_) => true,
        address => available(address, 1),
    });
    let sleep = sleep
        .and_then(|sleep| {
            sleep.try_map(|address, bytes| available(address, bytes).then_some(address))
        })
        .and_then(|sleep| sleep.try_map(RegisterAddress::bind));
    let reset = reset.and_then(|reset| {
        Some(Transition::Reset(
            RegisterAddress::bind(reset.address, 1)?,
            reset.value,
        ))
    });
    BootPower { reset, sleep }
}

/// Preflight before stopping services. Devices requiring unsupported AML or
/// register address spaces return EOPNOTSUPP without affecting the session.
pub(crate) fn prepare(action: Action) -> Result<Prepared, i64> {
    let transition = match action {
        Action::Shutdown => *SLEEP.lock(),
        Action::Reboot => *RESET.lock(),
    }
    .ok_or(-95)?;
    let s5_status = match transition {
        Transition::Sleep(
            Sleep::Fixed {
                a: RegisterAddress::Port(control),
                b: None,
            },
            ..,
        ) => {
            let regs = FadtRegisters::parse(*FIRMWARE.lock());
            regs.pm1a_event_io()
                .filter(|_| regs.pm1a_cnt_io() == Some(control))
        }
        _ => None,
    };
    Ok(Prepared {
        transition,
        s5_status,
    })
}

/// The caller has retired user services and completed native storage I/O.
/// Returning means firmware failed to perform the transition.
pub(crate) fn enter(prepared: Prepared) {
    match prepared.transition {
        Transition::Reset(RegisterAddress::Port(0xcf9), value) => {
            crate::pci::with_config_access(|| arch::outb(0xcf9, value));
        }
        Transition::Reset(register, value) => register.write_byte(value),
        Transition::Sleep(Sleep::Fixed { a, b }, type_a, type_b, _) => {
            const ENABLE: u16 = 1 << 13;
            const TYPE: u16 = 7 << 10;
            const GLOBAL_RELEASE: u16 = 1 << 2;
            // After _PTS and immediately before programming SLP_TYP,
            // retire stale wake state on the validated single PM1 pair.
            if let Some(status) = prepared.s5_status {
                let ack = gultall_core::acpi::sleep::s5_status_ack(arch::inw(status));
                if ack != 0 {
                    arch::outw(status, ack);
                }
            }
            // PM1a and PM1b are one logical control group except for SLP_TYP.
            // Preserve the other bits but never replay the write-only GBL_RLS.
            let current = a.read_word() | b.map_or(0, RegisterAddress::read_word);
            let control = current & !(ENABLE | TYPE | GLOBAL_RELEASE);
            let a_value = control | (u16::from(type_a) << 10);
            let b_value = control | (u16::from(type_b) << 10);
            a.write_word(a_value);
            if let Some(b) = b {
                b.write_word(b_value);
            }
            a.write_word(a_value | ENABLE);
            if let Some(b) = b {
                b.write_word(b_value | ENABLE);
            }
        }
        Transition::Sleep(Sleep::Reduced { control, status }, type_a, _, _) => {
            // WAK_STS is write-one-to-clear. The reduced sleep-control
            // register takes SLP_TYP and SLP_EN in a single byte write.
            status.write_byte(1 << 7);
            control.write_byte((type_a << 2) | (1 << 5));
        }
    }
}
