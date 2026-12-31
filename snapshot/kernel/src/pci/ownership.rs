//! Firmware DMA handoff before native drivers can enable bus mastering.
use super::{Bar, Function, functions};
use crate::{clock, dma::Platform, sync::Lock};
use gultall_core::{Error, pci::XHCI_CLASS};

// One forwarding bridge per secondary bus in a valid segment-zero topology.
static STORAGE_BRIDGES: Lock<[Option<Function>; 256]> = Lock::new([None; 256]);

pub(super) fn q35() -> bool {
    core::arch::x86_64::__cpuid(1).ecx & (1 << 31) != 0 && Function(0).read(0) == 0x29c0_8086
}

/// VirtualBox's Minimal provider exposes an anonymous hypervisor leaf.
/// Match the VirtualBox firmware and emulated VMMDev as well.
pub(crate) fn virtualbox() -> bool {
    let cpuid = core::arch::x86_64::__cpuid(0x4000_0000);
    core::arch::x86_64::__cpuid(1).ecx & (1 << 31) != 0
        && cpuid.eax == 0x4000_0010
        && [cpuid.ebx, cpuid.ecx, cpuid.edx] == [0; 3]
        && functions().any(|f| f.read(0) == 0xcafe_80ee && f.read(8) >> 8 == 0x08_80_00)
        && crate::acpi::tables()
            .any(|table| table.starts_with(b"FACP") && table.get(10..16) == Some(b"VBOX  "))
}

pub(crate) fn vmware() -> bool {
    let cpuid = core::arch::x86_64::__cpuid(0x4000_0000);
    core::arch::x86_64::__cpuid(1).ecx & (1 << 31) != 0
        && [cpuid.ebx, cpuid.ecx, cpuid.edx].map(u32::to_le_bytes) == [*b"VMwa", *b"reVM", *b"ware"]
        && functions().any(|f| f.read(0) == 0x0405_15ad && f.read(8) >> 8 == 0x03_00_00)
}

/// The Strix FCH exposes the LPC command Bus Master bit as set even while
/// the LPC devices use programmed I/O. Keep both integrated functions under
/// the AMD-Vi deny policy. The Lenovo subsystem and chip/revision identify
/// the board wiring observed in Fedora's shared LPC/SMBus IOMMU group.
pub(super) fn amd_p16s_fch() -> Option<[Function; 2]> {
    let smbus = Function(0x14 << 11);
    let lpc = Function(smbus.0 | 3 << 8);
    (Function(0).read(0) == 0x1507_1022
        && smbus.read(0) == 0x790b_1022
        && smbus.read(8) == 0x0c05_0071
        && lpc.read(0) == 0x790e_1022
        && lpc.read(8) == 0x0601_0051
        && [smbus, lpc].iter().all(|f| f.read(0x2c) == 0x512e_17aa)
        && lpc.word(4) & 4 != 0)
        .then_some([smbus, lpc])
}

/// These conventional functions have no PCIe Transactions Pending status.
/// The exceptions are scoped to the firmware handoffs previously qualified.
fn emulated_legacy(function: Function, q35: bool, virtualbox: bool, vmware: bool) -> bool {
    let id = function.read(0);
    // These emulated functions stop DMA with their firmware/driver lifecycle.
    (q35 && (matches!(id, 0x1111_1234 | 0x2918_8086 | 0x2930_8086) || function.word(0) == 0x1af4))
        || (virtualbox
            && matches!(
                (id, function.read(8) >> 8),
                (0x0405_15ad, 0x03_00_00)
                    | (0xcafe_80ee, 0x08_80_00)
                    | (0x2415_8086, 0x04_01_00)
                    | (0x7113_8086, 0x06_80_00)
                    | (0x27b9_8086, 0x06_01_00)
                    | (0x2448_8086, 0x06_04_01)
                    | (0x4e56_80ee, 0x01_08_02)
            ))
        || (vmware
            && matches!(
                (id, function.read(8) >> 8),
                (0x0405_15ad, 0x03_00_00)
                    | (0x7191_8086, 0x06_04_00)
                    | (0x0790_15ad, 0x06_04_01)
                    | (0x07a0_15ad, 0x06_04_00)
                    | (0x7110_8086, 0x06_01_00)
                    | (0x7111_8086, 0x01_01_8a)
                    | (0x7113_8086, 0x06_80_00)
                    | (0x07e0_15ad, 0x01_08_02)
            ))
}

fn chipset_legacy(function: Function) -> bool {
    // The previously qualified eSPI and idle audio functions lack PCIe Device
    // Status. Their existing drain requirement belongs to these functions.
    matches!(
        (function.read(0), function.read(8) >> 16),
        (0x7a0d_8086, 0x0601) | (0x7a50_8086, 0x0403)
    )
}

fn xhci_firmware_bar(function: Function) -> Result<Option<Bar>, Error> {
    let mut records = crate::boot::xhci_bars()
        .iter()
        .filter(|bar| bar.requester == u64::from(function.0));
    let Some(record) = records.next() else {
        return Ok(None);
    };
    let low = function.read(0x10);
    let wide = low & 7 == 4;
    let high = if wide { function.read(0x14) } else { 0 };
    let base = (u64::from(high) << 32) | u64::from(low & !15);
    if records.next().is_some()
        || function.byte(0x0e) & 0x7f != 0
        || function.word(4) & 2 == 0
        || !matches!(low & 7, 0 | 4)
        || base != record.base
        || !record.len.is_power_of_two()
        || !base.is_multiple_of(record.len)
    {
        return Err(Error::Invalid);
    }
    Ok(Some(Bar {
        base,
        len: record.len,
        wide,
    }))
}

pub(super) fn quiesce(
    remapper_control: impl Fn(Function) -> bool,
    blocked_firmware: Option<[Function; 2]>,
    mut platform: Option<&mut Platform<'_>>,
) -> Result<(), Error> {
    let q35 = q35();
    let virtualbox = virtualbox();
    let vmware = vmware();
    // The VMware PIIX4 ISA bridge advertises a hardwired Bus Master bit.
    // Its legacy DMA engine has no active peripheral in the NVMe/PS2 profile.
    let vmware_isa = |function: Function| {
        vmware
            && function.0 == 0x003800
            && function.read(0) == 0x7110_8086
            && function.read(8) >> 8 == 0x06_01_00
    };
    // Remapper command and event engines have their own handoff protocol.
    // Their validated control functions retain the firmware PCI command bits.
    let endpoints = || {
        functions().filter(|&function| {
            function.read(8) >> 8 != 0x06_00_00
                && !remapper_control(function)
                && !vmware_isa(function)
                && !blocked_firmware.is_some_and(|group| group.iter().any(|f| f.0 == function.0))
        })
    };
    let mut unaccounted = false;
    let mut record_error = None;
    for function in endpoints() {
        if function.word(4) & 4 == 0 {
            continue;
        }
        let xhci = function.read(8) >> 8 == XHCI_CLASS;
        if xhci {
            // A firmware-active xHCI must be halted through its verified
            // firmware BAR. PCIe Transactions Pending cannot show HCHalted or
            // the release of legacy ownership.
            match xhci_firmware_bar(function) {
                Ok(Some(_)) => {}
                Ok(None) => {
                    crate::klog::public!(
                        "USB {:06x}: firmware BAR 0 unavailable for xHCI handoff",
                        function.0
                    );
                    unaccounted = true;
                    continue;
                }
                Err(error) => {
                    crate::klog::public!(
                        "USB {:06x}: firmware BAR 0 record rejected: {error:?}",
                        function.0
                    );
                    record_error.get_or_insert(error);
                    continue;
                }
            }
        }
        if function.transactions_pending().is_some()
            || emulated_legacy(function, q35, virtualbox, vmware)
        {
            continue;
        }
        let result = if xhci || chipset_legacy(function) {
            platform
                .as_deref_mut()
                .ok_or(Error::Unsupported)
                .and_then(|platform| platform.require_handoff_drain(function))
        } else {
            Err(Error::Unsupported)
        };
        if let Err(error) = result {
            crate::klog::public!(
                "PCI DMA: unaccounted bus master {:02x}:{:02x}.{} id={:#010x} class={:06x}: {error:?}",
                function.0 >> 16,
                (function.0 >> 11) & 0x1f,
                (function.0 >> 8) & 7,
                function.read(0),
                function.read(8) >> 8,
            );
            unaccounted = true;
        }
    }
    if let Some(error) = record_error {
        return Err(error);
    }
    if unaccounted {
        return Err(Error::Unsupported);
    }

    // Stop endpoints before bridges. Keep decoding enabled for MMIO and
    // firmware scanout. Re-enable forwarding only after DMA is configured.
    for bridge in [false, true] {
        for function in endpoints().filter(|f| (f.byte(14) & 0x7f == 1) == bridge) {
            if function.word(4) & 4 != 0 {
                if function.read(8) >> 8 == XHCI_CLASS {
                    let bar = xhci_firmware_bar(function)?.ok_or(Error::Unsupported)?;
                    let regs = bar.region(0, bar.len)?;
                    crate::usb::xhci::halt_firmware(regs).inspect_err(|error| {
                        crate::klog::public!(
                            "USB {:06x}: firmware handoff failed: {error:?}",
                            function.0
                        );
                    })?;
                    crate::klog::public!(
                        "USB {:06x}: halted firmware xHCI before revoking bus mastering",
                        function.0
                    );
                }
                function.write_word(4, function.word(4) & !4);
                if function.word(4) & 4 != 0 {
                    crate::klog::public!(
                        "PCI DMA: {:06x} id={:#010x} class={:06x} did not stop bus mastering",
                        function.0,
                        function.read(0),
                        function.read(8) >> 8
                    );
                    return Err(Error::Unsupported);
                }
            }
            drain_pending(function)?;
        }
    }
    if endpoints().any(|f| f.word(4) & 4 != 0) {
        return Err(Error::Unsupported);
    }
    Ok(())
}

fn drain_pending(function: Function) -> Result<(), Error> {
    if function.transactions_pending() != Some(true) {
        return Ok(());
    }
    let deadline = clock::monotonic_ns()?
        .checked_add(100_000_000)
        .ok_or(Error::Invalid)?;
    loop {
        match function.transactions_pending() {
            Some(false) => return Ok(()),
            Some(true) => (),
            None => return Err(Error::Unsupported),
        }
        if clock::monotonic_ns()? >= deadline {
            crate::klog::public!("PCI DMA: pending transactions at {:06x}", function.0);
            return Err(Error::Timeout);
        }
        core::hint::spin_loop();
    }
}

pub(super) fn enable_forwarding(requesters: impl Iterator<Item = Function>) -> Result<(), Error> {
    let mut bridges: [Option<Function>; 256] = [None; 256];
    for endpoint in requesters {
        let bus = (endpoint.0 >> 16) as u8;
        for bridge in functions().filter(|f| f.byte(14) & 0x7f == 1) {
            let secondary = bridge.byte(0x19);
            if secondary != 0 && (secondary..=bridge.byte(0x1a)).contains(&bus) {
                let prior = &mut bridges[usize::from(secondary)];
                if u32::from(secondary) <= bridge.0 >> 16 || prior.is_some_and(|f| f.0 != bridge.0)
                {
                    return Err(Error::Invalid);
                }
                *prior = Some(bridge);
            }
        }
    }
    for bridge in bridges.iter().flatten() {
        bridge.write_word(4, bridge.word(4) | 4);
    }
    *STORAGE_BRIDGES.lock() = bridges;
    Ok(())
}

/// Retire forwarding after the native storage endpoints have stopped. Keep
/// CPU access to device registers and firmware framebuffer decoding intact.
pub(super) fn retire_forwarding() -> Result<(), Error> {
    let bridges = *STORAGE_BRIDGES.lock();
    // Secondary bus numbers increase along each valid bridge path.
    for (secondary, bridge) in bridges.into_iter().enumerate().rev() {
        let Some(bridge) = bridge else { continue };
        let subordinate = bridge.byte(0x1a);
        if usize::from(bridge.byte(0x19)) != secondary || usize::from(subordinate) < secondary {
            return Err(Error::Invalid);
        }
        let buses = secondary as u32..=u32::from(subordinate);
        if functions().any(|f| buses.contains(&(f.0 >> 16)) && f.word(4) & 4 != 0) {
            crate::klog::public!(
                "PCI DMA: bridge {:06x} has an active downstream requester",
                bridge.0
            );
            return Err(Error::Unsupported);
        }
        bridge.write_word(4, bridge.word(4) & !4);
        if bridge.word(4) & 4 != 0 {
            return Err(Error::Unsupported);
        }
        drain_pending(bridge)?;
        crate::klog::public!("PCI DMA: bridge {:06x} forwarding retired", bridge.0);
    }
    Ok(())
}
