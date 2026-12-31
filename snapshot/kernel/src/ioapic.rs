//! Permanent I/O APIC mappings discovered from MADT. A short lock serializes
//! the shared indirect address latch across routes. A driver owns its entry.
use crate::{memory, sync::Lock};
use gultall_core::Error;

#[derive(Clone, Copy)]
pub struct Route {
    base: u64,
    reg: u32,
    flags: u32,
    gsi: u32,
}
static ACCESS: Lock<()> = Lock::new(());
static KEYBOARD: Lock<Option<Route>> = Lock::new(None);
static AUX: Lock<Option<Route>> = Lock::new(None);
const MASK: u32 = 1 << 16;

fn read(base: u64, reg: u32) -> u32 {
    // SAFETY: validated permanent UC mapping; caller owns ACCESS.
    unsafe {
        (base as *mut u32).write_volatile(reg);
        ((base + 16) as *const u32).read_volatile()
    }
}
fn write(base: u64, reg: u32, value: u32) {
    // SAFETY: same mapping and indirect-register serialization as read.
    unsafe {
        (base as *mut u32).write_volatile(reg);
        ((base + 16) as *mut u32).write_volatile(value);
    }
}

fn entries(madt: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut at = 44;
    core::iter::from_fn(move || {
        if at + 2 > madt.len() {
            return None;
        }
        let n = madt[at + 1] as usize;
        if n < 2 || at + n > madt.len() {
            return None;
        }
        let e = &madt[at..at + n];
        at += n;
        Some(e)
    })
}

fn resolve(madt: &[u8], gsi: u32, active_low: bool, level: bool) -> Result<Route, Error> {
    let mut route = None;
    for e in entries(madt).filter(|e| e[0] == 1 && e.len() >= 12) {
        let pa = u32::from_le_bytes(e[4..8].try_into().unwrap());
        let first = u32::from_le_bytes(e[8..12].try_into().unwrap());
        if pa == 0 || pa & 0xfff != 0 {
            return Err(Error::Invalid);
        }
        let base = memory::device_map(u64::from(pa), 0x20)?;
        let last = {
            let _access = ACCESS.lock();
            (read(base, 1) >> 16) & 255
        };
        if gsi < first || gsi - first > last {
            continue;
        }
        if route.is_some() {
            return Err(Error::Invalid);
        }
        let reg = 0x10 + (gsi - first) * 2;
        // The I/O APIC register selector has only eight bits.
        if reg + 1 > 255 {
            return Err(Error::Unsupported);
        }
        let flags = (u32::from(active_low) << 13) | (u32::from(level) << 15);
        route = Some(Route {
            base,
            reg,
            flags,
            gsi,
        });
    }
    route.ok_or(Error::Unsupported)
}

/// Resolve an exclusive ACPI GSI while mappings are still private to the BSP.
/// Callers own the returned entry and publish a fixed vector before unmasking.
pub fn device_route(madt: &[u8], gsi: u32, active_low: bool, level: bool) -> Result<Route, Error> {
    let result = resolve(madt, gsi, active_low, level)?;
    if [&KEYBOARD, &AUX]
        .iter()
        .any(|slot| slot.lock().is_some_and(|r| r.same_entry(result)))
    {
        return Err(Error::Invalid);
    }
    Ok(result)
}

impl Route {
    pub(crate) fn same_entry(self, other: Self) -> bool {
        self.base == other.base && self.reg == other.reg
    }

    pub fn configure(self, vector: u8, apic: u32, owner: &'static str) {
        let _access = ACCESS.lock();
        write(self.base, self.reg, self.flags | MASK | u32::from(vector));
        write(self.base, self.reg + 1, apic << 24);
        crate::system_reports::platform::ioapic(vector, apic, self.gsi, self.flags, owner);
    }

    /// Quiesce the entry without changing its destination or vector.
    pub fn mask_existing(self) {
        let _access = ACCESS.lock();
        write(self.base, self.reg, read(self.base, self.reg) | MASK);
    }

    pub fn set_masked(self, vector: u8, masked: bool) {
        let _access = ACCESS.lock();
        write(
            self.base,
            self.reg,
            self.flags | if masked { MASK } else { 0 } | u32::from(vector),
        );
        crate::system_reports::platform::mask(usize::from(vector), masked);
    }
}

/// ACPI SCI uses level signaling and active low unless MADT explicitly
/// overrides the polarity. Reject edge overrides for this masked transport.
pub(crate) fn sci_route(madt: &[u8], sci: u16) -> Result<Route, Error> {
    let mut gsi = u32::from(sci);
    let mut flags = 0u16;
    let mut overridden = false;
    for entry in
        entries(madt).filter(|e| e[0] == 2 && e.len() >= 10 && e[2] == 0 && u16::from(e[3]) == sci)
    {
        if overridden {
            return Err(Error::Invalid);
        }
        overridden = true;
        gsi = u32::from_le_bytes(entry[4..8].try_into().unwrap());
        flags = u16::from_le_bytes(entry[8..10].try_into().unwrap());
    }
    if flags & !15 != 0 || flags & 3 == 2 || !matches!(flags >> 2, 0 | 3) {
        return Err(Error::Invalid);
    }
    device_route(madt, gsi, flags & 3 != 1, true)
}

fn isa_route(madt: &[u8], irq: u8) -> Result<(Route, u32), Error> {
    let mut gsi = u32::from(irq);
    let mut flags = 0u16;
    let mut overridden = false;
    for e in entries(madt) {
        if e[0] == 2 && e.len() >= 10 && e[2] == 0 && e[3] == irq {
            if overridden {
                return Err(Error::Invalid);
            }
            overridden = true;
            gsi = u32::from_le_bytes(e[4..8].try_into().unwrap());
            flags = u16::from_le_bytes(e[8..10].try_into().unwrap());
        }
    }
    if flags & !15 != 0 || flags & 3 == 2 || (flags >> 2) & 3 == 2 {
        return Err(Error::Invalid);
    }
    Ok((
        resolve(madt, gsi, flags & 3 == 3, (flags >> 2) & 3 == 3)?,
        gsi,
    ))
}

pub fn discover(madt: &[u8]) {
    match isa_route(madt, 1) {
        Ok((route, gsi)) => {
            route.set_masked(66, true);
            *KEYBOARD.lock() = Some(route);
            crate::klog::public!("I8042 route irq=1 gsi={} vector=66", gsi);
        }
        Err(e) => crate::klog::public!("I8042 IRQ route unavailable: {:?}", e),
    }
}

/// Reserve the AUX GSI before resolving opt-in device routes.
pub fn discover_aux(madt: &[u8]) {
    let result = isa_route(madt, 12).and_then(|(route, gsi)| {
        if KEYBOARD.lock().is_some_and(|key| key.same_entry(route)) {
            return Err(Error::Invalid);
        }
        *AUX.lock() = Some(route);
        crate::klog::public!("I8042 AUX route irq=12 gsi={}", gsi);
        Ok(())
    });
    if let Err(e) = result {
        crate::klog::public!("I8042 AUX IRQ route unavailable: {:?}", e);
    }
}

pub fn aux() -> Option<Route> {
    *AUX.lock()
}
pub fn available() -> bool {
    KEYBOARD.lock().is_some()
}
pub fn enable(apic: u32, irq_enabled: bool) {
    if let Some(r) = *KEYBOARD.lock() {
        r.configure(66, apic, "i8042-keyboard");
        r.set_masked(66, !irq_enabled);
    }
}
pub fn mask() {
    if let Some(r) = *KEYBOARD.lock() {
        r.set_masked(66, true);
    }
}
