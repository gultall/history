//! AMDI0030 GPIO controller discovery, AML mediation, and input-pin ownership.
//! Controllers are discovered independently from ACPI `_HID` and `_CRS`; the
//! trackpad worker claims its pin on the shared controller while AML mediation
//! permits only non-owned pin 0 low-8-bit debounce access with write-one-to-clear
//! status bits cleared in outgoing writes.
use crate::{aml::Trackpad, heap::Owned, memory, pci::Region, sync::Lock};
use gultall_core::{
    Error,
    acpi::{AMD_GPIO_PENDING as PENDING, AMD_GPIO_WAKE_PENDING as WAKE_PENDING},
};

const MASTER: u64 = 0xfc;
const EOI: u32 = 1 << 29;
const LEVEL: u32 = 1 << 8;
const POLARITY: u32 = 3 << 9;
const ACTIVE_LOW: u32 = 1 << 9;
const IRQ_ENABLE: u32 = 1 << 11;
const IRQ_UNMASK: u32 = 1 << 12;
const PIN_LEVEL: u32 = 1 << 16;
const OUTPUT_ENABLE: u32 = 1 << 23;

struct Controller {
    physical: u64,
    len: u64,
    registers: Region,
    owned_pin_offset: Option<u64>,
    next: Option<Owned<Self>>,
}

static CONTROLLERS: Lock<Option<Owned<Controller>>> = Lock::new(None);

pub(super) fn overlaps(range: core::ops::Range<u64>) -> bool {
    let controllers = CONTROLLERS.lock();
    let mut current = controllers.as_deref();
    while let Some(controller) = current {
        if range.start < controller.physical + controller.len && controller.physical < range.end {
            return true;
        }
        current = controller.next.as_deref();
    }
    false
}

/// Register a boot-discovered AMDI0030 GPIO controller from its `_CRS` MMIO
/// resource, independently of trackpad probing or namespace device name.
pub(super) fn register(physical: u64, len: u64) -> Result<(), Error> {
    let limit = physical.checked_add(len).ok_or(Error::Invalid)?;
    if physical < 0x1000_0000
        || !physical.is_multiple_of(4)
        || !(MASTER + 4..=0x10_0000).contains(&len)
        || crate::pci::ecam::overlaps(physical..limit)
        || crate::aml_resources::overlaps_mmio(physical..limit)
    {
        return Err(Error::Invalid);
    }
    {
        let controllers = CONTROLLERS.lock();
        let mut current = controllers.as_deref();
        while let Some(controller) = current {
            if controller.physical == physical && controller.len == len {
                return Ok(());
            }
            if physical < controller.physical + controller.len && controller.physical < limit {
                return Err(Error::Invalid);
            }
            current = controller.next.as_deref();
        }
    }
    let registers = Region {
        base: memory::device_map(physical, len)?,
        len,
    };
    if registers.r32(MASTER) == u32::MAX {
        return Err(Error::Unsupported);
    }
    let mut entry = Owned::new(Controller {
        physical,
        len,
        registers,
        owned_pin_offset: None,
        next: None,
    })?;
    let mut controllers = CONTROLLERS.lock();
    let mut current = controllers.as_deref();
    while let Some(controller) = current {
        if controller.physical == physical && controller.len == len {
            return Ok(());
        }
        if physical < controller.physical + controller.len && controller.physical < limit {
            return Err(Error::Invalid);
        }
        current = controller.next.as_deref();
    }
    entry.next = controllers.take();
    *controllers = Some(entry);
    Ok(())
}

#[derive(Clone, Copy)]
pub(super) struct Pin {
    physical: u64,
    registers: Region,
    offset: u64,
}

impl Pin {
    pub(super) fn prepare(resources: &Trackpad) -> Result<Self, Error> {
        let physical = u64::from(resources.gpio_mmio);
        let len = u64::from(resources.gpio_size);
        // The first bank's pin registers end before the master register.
        let offset = u64::from(resources.irq) * 4;
        if offset >= MASTER || resources.irq_flags != 3 {
            return Err(Error::Unsupported);
        }
        register(physical, len)?;
        let mut controllers = CONTROLLERS.lock();
        let mut current = controllers.as_deref_mut();
        while let Some(controller) = current {
            if controller.physical == physical && controller.len == len {
                if controller.owned_pin_offset.is_some() {
                    return Err(Error::Invalid);
                }
                if controller.registers.r32(offset) == u32::MAX {
                    return Err(Error::Unsupported);
                }
                controller.owned_pin_offset = Some(offset);
                return Ok(Self {
                    physical,
                    registers: controller.registers,
                    offset,
                });
            }
            current = controller.next.as_deref_mut();
        }
        Err(Error::Unsupported)
    }

    pub(super) fn release_claim(self) {
        let mut controllers = CONTROLLERS.lock();
        let mut current = controllers.as_deref_mut();
        while let Some(controller) = current {
            if controller.physical == self.physical
                && controller.owned_pin_offset == Some(self.offset)
            {
                controller.owned_pin_offset = None;
                return;
            }
            current = controller.next.as_deref_mut();
        }
    }

    /// The parent route is masked. Configure input and clear stale status
    /// from the previous owner of this pin.
    pub(super) fn configure(self) {
        let value = self.registers.r32(self.offset)
            & !(POLARITY | IRQ_UNMASK | OUTPUT_ENABLE | WAKE_PENDING);
        self.registers.w32(
            self.offset,
            value | LEVEL | ACTIVE_LOW | IRQ_ENABLE | PENDING | WAKE_PENDING,
        );
    }

    pub(super) fn set_masked(self, masked: bool) {
        let value = self.registers.r32(self.offset) & !(IRQ_UNMASK | PENDING | WAKE_PENDING);
        self.registers
            .w32(self.offset, value | if masked { 0 } else { IRQ_UNMASK });
    }

    /// Acknowledge only the selected pin, before the APIC receives its EOI.
    pub(super) fn acknowledge(self) -> bool {
        let value = self.registers.r32(self.offset);
        let attention = value & (PENDING | WAKE_PENDING) != 0 || value & PIN_LEVEL == 0;
        self.registers.w32(self.offset, value & !IRQ_UNMASK);
        self.registers.w32(MASTER, self.registers.r32(MASTER) | EOI);
        attention
    }

    pub(super) fn disable(self) {
        let value = self.registers.r32(self.offset) & !(IRQ_ENABLE | IRQ_UNMASK | WAKE_PENDING);
        self.registers.w32(self.offset, value);
    }
}

pub(crate) struct EventSample {
    pub high: bool,
    pub irq_enabled: bool,
    pub irq_unmasked: bool,
}

/// The _AEI consumer samples PIN_STS only. An enabled interrupt is a
/// controller setting, independent of the native pin claim. Reading the
/// level neither acknowledges pending events nor changes parent routing.
pub(crate) fn event_level(base: u32, size: u32) -> Result<EventSample, &'static str> {
    let controllers = CONTROLLERS.lock();
    let mut current = controllers.as_deref();
    while let Some(controller) = current {
        if controller.physical == u64::from(base) && controller.len == u64::from(size) {
            if controller.owned_pin_offset == Some(0) {
                return Err("claimed by trackpad");
            }
            let value = controller.registers.r32(0);
            if value == u32::MAX {
                return Err("register unreadable");
            }
            if value & OUTPUT_ENABLE != 0 {
                return Err("configured as output");
            }
            return Ok(EventSample {
                high: value & PIN_LEVEL != 0,
                irq_enabled: value & IRQ_ENABLE != 0,
                irq_unmasked: value & IRQ_UNMASK != 0,
            });
        }
        current = controller.next.as_deref();
    }
    Err("no matching controller window")
}

/// Mediate AML accesses targeting a discovered AMDI0030 GPIO MMIO window.
/// Returns `None` outside all controller windows, `Some(true)` if handled, or
/// `Some(false)` if refused. Only non-owned pin 0 reads and low-8-bit debounce
/// writes are permitted, with write-one-to-clear status bits (`28` and `29`)
/// cleared to zero in outgoing writes so pending interrupt/wake status is never
/// acknowledged; owned input pins, `MASTER`, explicit W1C acknowledgements, and
/// all IRQ/direction mutations are refused.
pub(super) fn access(address: u64, width: u32, write: bool, value: &mut u64) -> Option<bool> {
    let bytes = u64::from(width / 8);
    let end = address.checked_add(bytes)?;
    let (len, registers, owned_pin_offset, offset) = {
        let controllers = CONTROLLERS.lock();
        let mut current = controllers.as_deref();
        let mut matched = None;
        while let Some(controller) = current {
            let limit = controller.physical + controller.len;
            if address < limit && end > controller.physical {
                if bytes == 0 || address < controller.physical || end > limit {
                    return Some(false);
                }
                matched = Some((
                    controller.len,
                    controller.registers,
                    controller.owned_pin_offset,
                    address - controller.physical,
                ));
                break;
            }
            current = controller.next.as_deref();
        }
        matched?
    };
    if width != 32 || offset != 0 {
        return Some(false);
    }
    let current = registers.r32(offset);
    if write {
        let Ok(desired) = u32::try_from(*value) else {
            return Some(false);
        };
        let Some(word) = gultall_core::acpi::amd_gpio_debounce_write(
            len,
            owned_pin_offset,
            offset,
            width,
            current,
            desired,
        ) else {
            return Some(false);
        };
        registers.w32(offset, word);
    } else {
        if !gultall_core::acpi::amd_gpio_permits_access(
            len,
            owned_pin_offset,
            offset,
            width,
            current,
            None,
        ) {
            return Some(false);
        }
        *value = u64::from(current);
    }
    Some(true)
}
