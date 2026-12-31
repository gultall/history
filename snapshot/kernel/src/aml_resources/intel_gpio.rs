//! Intel Alder Lake-S community 5 starts with GPP_D. The ACPI interpreter
//! is the only kernel writer of ACPI-owned TX latches and transmit gates. Native GPIO and
//! interrupt users must remain outside that ownership class.
use super::{MMIO, MmioKind};

/// Called after matching the complete ADL-S GPIO _HID and _CRS layout.
#[unsafe(no_mangle)]
extern "C" fn gultall_aml_adls_community5(base: u32) {
    let mut resources = MMIO.lock();
    let mut next = resources.as_deref_mut();
    while let Some(r) = next {
        if r.base == u64::from(base)
            && r.limit - r.base == 0x10000
            && let MmioKind::Gpio {
                s5_writable: true,
                gpp_d,
            } = &mut r.kind
        {
            *gpp_d = true;
            return;
        }
        next = r.next.as_deref_mut();
    }
}

/// Classify only a registered physical pad. The actual access revalidates
/// the resource and all hardware predicates under the mapping lock.
#[unsafe(no_mangle)]
extern "C" fn gultall_aml_adls_pad(address: u64) -> u8 {
    let resources = MMIO.lock();
    let mut next = resources.as_deref();
    while let Some(r) = next {
        if matches!(r.kind, MmioKind::Gpio { gpp_d: true, .. })
            && (r.base..r.limit).contains(&address)
            && physical_pad(address - r.base)
        {
            return 1;
        }
        next = r.next.as_deref();
    }
    0
}

/// Mediate AnyAcc Preserve operations using aligned native
/// dword accesses. Return 0 for normal dispatch, 1 on completion and 2 for
/// a denied GPIO operation. The OSL passes a valid scalar for this call.
#[unsafe(no_mangle)]
unsafe extern "C" fn gultall_aml_adls_access(
    address: u64,
    width: u32,
    write: u8,
    value: *mut u64,
) -> u8 {
    let request = (write != 0).then(|| {
        // SAFETY: the OSL passes its initialized local on stores.
        unsafe { value.read() }
    });
    match access(address, width, request) {
        Ok(None) => 0,
        Ok(Some(data)) => {
            if write == 0 {
                // SAFETY: ACPICA provides a writable output scalar on reads.
                unsafe { value.write(u64::from(data)) };
            }
            1
        }
        Err(reason) => {
            // Report only after releasing MMIO. The diagnostic looks up the
            // resource offset and shares the usual per-class reporting limit.
            crate::aml::report_denied(0, write, address, width, reason);
            2
        }
    }
}

fn access(address: u64, width: u32, request: Option<u64>) -> Result<Option<u32>, &'static str> {
    let resources = MMIO.lock();
    let mut next = resources.as_deref();
    while let Some(r) = next {
        next = r.next.as_deref();
        let MmioKind::Gpio { s5_writable, gpp_d } = r.kind else {
            continue;
        };
        if !(r.base..r.limit).contains(&address) {
            continue;
        }
        let offset = address - r.base;
        if request.is_some() {
            if !s5_writable {
                return Err("read-only GPIO resource");
            }
            if !gpp_d {
                return Err("GPP_D community not registered for this window");
            }
        } else if !gpp_d || !physical_pad(offset) {
            // Other controller reads retain the original OSL dispatch.
            return Ok(None);
        }
        let read = |off| {
            // SAFETY: aligned dwords inside a pinned 64 KiB UC community.
            // The dynamic offset is checked by physical_pad before use.
            unsafe { ((r.mapped + off) as *const u32).read_volatile() }
        };
        let cfg = host_pad(offset, read)?;
        if let Some(data) = request
            && let Some(word) = tx_word(offset, cfg, width, data, read)?
        {
            // SAFETY: the controller owner stays locked across the RMW.
            // host_pad validated this aligned and host-owned PADCFG0.
            unsafe { ((r.mapped + offset) as *mut u32).write_volatile(word) };
            // Verify the requested bit, independent of the sampled RX level.
            if (read(offset) ^ word) & (word ^ cfg) != 0 {
                return Err("GPP_D TX readback mismatch");
            }
        }
        return Ok(Some(if width == 8 { cfg & 255 } else { cfg }));
    }
    Ok(None)
}

// ADL-S GPP_D has 24 physical pads followed by a loopback and JTAG.
const PAD_BASE: u64 = 0x700;
const STRIDE: u64 = 16;
fn physical_pad(offset: u64) -> bool {
    (PAD_BASE..PAD_BASE + 24 * STRIDE).contains(&offset) && offset.is_multiple_of(STRIDE)
}

fn host_pad(offset: u64, read: impl Fn(u64) -> u32) -> Result<u32, &'static str> {
    if !physical_pad(offset) {
        return Err("outside GPP_D physical PADCFG0");
    }
    if u64::from(read(0x0c)) != PAD_BASE {
        return Err("GPP_D PADBAR mismatch");
    }
    let pad = (offset - PAD_BASE) / STRIDE;
    if read(0xa0 + 4 * (pad / 8)) >> (4 * (pad % 8)) & 15 != 0 {
        return Err("GPP_D PAD_OWN not host");
    }
    Ok(read(offset))
}

fn tx_word(
    offset: u64,
    cfg: u32,
    width: u32,
    value: u64,
    read: impl Fn(u64) -> u32,
) -> Result<Option<u32>, &'static str> {
    const PADCFGLOCK: u64 = 0x110;
    const PADCFGLOCKTX: u64 = 0x114;
    const HOSTSW_OWN: u64 = 0x150;
    const GPI_IE: u64 = 0x220;
    const ROUTES: u32 = 0xf << 17;
    const MODE: u32 = 0xf << 10;
    let bit = 1 << ((offset - PAD_BASE) / STRIDE);
    if read(HOSTSW_OWN) & bit != 0 {
        return Err("GPP_D HOSTSW_OWN not ACPI");
    }
    if read(GPI_IE) & bit != 0 {
        return Err("GPP_D native IRQ enabled");
    }
    if cfg & MODE != 0 {
        return Err("GPP_D alternate function");
    }
    if cfg & ROUTES != 0 {
        return Err("GPP_D interrupt routed");
    }
    // SGOV changes the latch. PINP uses a complete PADCFG0 value to
    // gate transmission. Reject even a combined latch and gate change.
    let (old, mask, lock, reason) = match width {
        8 => (cfg & 255, 1, PADCFGLOCKTX, "GPP_D PADCFGLOCKTX locked"),
        32 => (cfg, 1 << 8, PADCFGLOCK, "GPP_D PADCFGLOCK locked"),
        _ => return Err("GPP_D unsupported width"),
    };
    let delta = value ^ u64::from(old);
    if delta == 0 {
        return Ok(None);
    }
    if delta != u64::from(mask) {
        return Err("GPP_D Preserve mismatch");
    }
    if read(lock) & bit != 0 {
        return Err(reason);
    }
    Ok(Some(cfg ^ mask))
}
