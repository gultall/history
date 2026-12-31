//! Boot-time power policy requests. Drivers still decide hardware eligibility.
use core::{
    fmt::{self, Write},
    sync::atomic::{AtomicU8, Ordering::Relaxed},
};

const MWAIT: u8 = 1;
const IDLE_DEADLINE: u8 = 2;
const NVME_APST: u8 = 4;
const PCIE_ASPM: u8 = 8;
const USB_SUSPEND: u8 = 16;
const LEGACY_EXT4_CACHE: u8 = 32;
const LEGACY_SETTINGS_POLL: u8 = 64;

static REQUESTED: AtomicU8 = AtomicU8::new(0);

/// Called on the BSP while the bootloader command line is still mapped.
pub(crate) fn capture() {
    use gultall_core::boot_features::{Choice, choice};
    let mut flags = 0;
    for (bit, name, default, inverted) in [
        (MWAIT, &b"mwait"[..], false, false),
        (IDLE_DEADLINE, b"idle-deadline", false, false),
        (NVME_APST, b"nvme-apst", false, false),
        (PCIE_ASPM, b"pcie-link-reporting", false, false),
        (USB_SUSPEND, b"usb-selective-suspend", false, false),
        (LEGACY_EXT4_CACHE, b"ext4-cache-mixing", true, true),
        (LEGACY_SETTINGS_POLL, b"desktop-settings-cache", true, true),
    ] {
        let setting = choice(crate::boot::options(), name);
        if matches!(setting, Choice::Invalid | Choice::Conflict) {
            let name = core::str::from_utf8(name).expect("ASCII boot feature name");
            let default = if default { "on" } else { "off" };
            crate::klog::public!(
                "Boot warning: {name}: {setting:?} request; using default ({default})"
            );
        }
        let enabled = setting.resolve(default);
        if enabled && matches!(bit, MWAIT) && !cfg!(feature = "m44c-attribution")
            || enabled
                && matches!(bit, NVME_APST | PCIE_ASPM | USB_SUSPEND)
                && cfg!(feature = "qualification")
        {
            let name = core::str::from_utf8(name).expect("ASCII boot feature name");
            crate::klog::public!(
                "Boot warning: {name} unsupported in this kernel; using default (off)"
            );
        } else if enabled != inverted {
            flags |= bit;
        }
    }
    REQUESTED.store(flags, Relaxed);
}

pub(crate) fn mwait() -> bool {
    REQUESTED.load(Relaxed) & MWAIT != 0
}

pub(crate) fn idle_deadline() -> bool {
    REQUESTED.load(Relaxed) & IDLE_DEADLINE != 0
}

pub(crate) fn nvme_apst() -> bool {
    REQUESTED.load(Relaxed) & NVME_APST != 0
}

pub(crate) fn pcie_aspm() -> bool {
    REQUESTED.load(Relaxed) & PCIE_ASPM != 0
}

pub(crate) fn usb_suspend() -> bool {
    REQUESTED.load(Relaxed) & USB_SUSPEND != 0
}

pub(crate) fn legacy_ext4_cache() -> bool {
    REQUESTED.load(Relaxed) & LEGACY_EXT4_CACHE != 0
}

fn legacy_settings_poll() -> bool {
    REQUESTED.load(Relaxed) & LEGACY_SETTINGS_POLL != 0
}

pub(crate) fn present() -> bool {
    cfg!(feature = "m44c-attribution") || REQUESTED.load(Relaxed) != 0
}

pub(crate) fn write_snapshot(out: &mut impl Write) -> fmt::Result {
    writeln!(
        out,
        concat!(
            "{{\"version\":1,\"mwait\":{},\"idle_deadline\":{},\"nvme_apst\":{},",
            "\"pcie_aspm\":{},\"usb_suspend\":{},\"usb_read_fix\":{},",
            "\"ext4_cache_mixing\":{},\"desktop_settings_cache\":{}}}"
        ),
        mwait(),
        idle_deadline(),
        nvme_apst(),
        pcie_aspm(),
        usb_suspend(),
        !(legacy_ext4_cache() || legacy_settings_poll()),
        !legacy_ext4_cache(),
        !legacy_settings_poll(),
    )
}
