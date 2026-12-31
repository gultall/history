//! BSP-only qualification snapshot taken before ACPI AML or driver discovery.
use crate::{
    acpi, arch, boot, framebuffer, log, memory,
    pci::{self, Function, Region},
};

const GSTS: u64 = 0x1c;

fn report_dmar(table: &[u8]) {
    let Ok(dmar) = gultall_core::dmar::Dmar::parse(table) else {
        log!("M27 DMAR invalid table\n");
        return;
    };
    log!(
        "M27 DMAR width={} flags={:#04x}\n",
        dmar.host_width,
        dmar.flags
    );
    for unit in dmar.units() {
        let base = unit.base;
        log!(
            "M27 DRHD segment={:04x} include-all={} base={:#x}\n",
            unit.segment,
            unit.include_all,
            base
        );
        match memory::device_map(base, GSTS + 4) {
            Ok(va) => {
                // SAFETY: DRHD describes this aligned VT-d register block.
                // The checked boot mapping is UC. Reads have no side effects.
                let (version, status) = unsafe {
                    (
                        (va as *const u32).read_volatile(),
                        ((va + GSTS) as *const u32).read_volatile(),
                    )
                };
                log!("M27 VTd version={:#010x} GSTS={:#010x}\n", version, status);
            }
            Err(error) => log!("M27 DRHD mapping failed: {:?}\n", error),
        }
    }
}

fn report_requesters() {
    log!("M27 REQUESTERS BEGIN\n");
    for function in pci::functions() {
        let command = function.word(4);
        let pending = function.transactions_pending();
        if command & 4 == 0 && pending != Some(true) {
            continue;
        }
        let pending = match pending {
            Some(true) => "yes",
            Some(false) => "no",
            None => "n/a",
        };
        let bus = (function.0 >> 16) & 0xff;
        let slot = (function.0 >> 11) & 0x1f;
        let f = (function.0 >> 8) & 7;
        log!(
            "{bus:02x}:{slot:02x}.{f} {:08x} class={:06x} cmd={command:04x} pending={pending}\n",
            function.read(0),
            function.read(8) >> 8
        );
    }
    log!("M27 REQUESTERS END\n");
}

fn report_ports(function: Function) {
    const PORTS: u64 = 0x400;
    let command = function.word(4);
    let id = function.read(0);
    // Use the documented assigned BAR apertures of the two qualification
    // controllers. A read-only probe cannot probe BAR length by writing.
    let aperture = match id {
        0x7a60_8086 => 64 * 1024,
        0x000d_1b36 => 16 * 1024,
        _ => return,
    };
    let lo = function.read(0x10);
    if command & 2 == 0 || lo & 7 != 4 {
        log!("M27 PORTS xHCI memory decoding or BAR unavailable\n");
        return;
    }
    let base = u64::from(lo & !15) | (u64::from(function.read(0x14)) << 32);
    if base == 0 || !base.is_multiple_of(aperture) {
        log!("M27 PORTS xHCI BAR not assigned\n");
        return;
    }
    let Ok(va) = memory::device_map(base, aperture) else {
        log!("M27 PORTS xHCI BAR map failed\n");
        return;
    };
    let regs = Region {
        base: va,
        len: aperture,
    };
    let op = u64::from(regs.r8(0));
    let ports = u64::from(regs.r32(4) >> 24);
    if op < 0x20 || !op.is_multiple_of(4) || op + PORTS + ports * 16 > aperture {
        log!("M27 PORTS xHCI register layout invalid\n");
        return;
    }
    log!(
        "M27 PORTS BEGIN count={ports} cmd={:08x} status={:08x} hcs2={:08x} hcc={:08x}\n",
        regs.r32(op),
        regs.r32(op + 4),
        regs.r32(8),
        regs.r32(0x10)
    );
    for index in 0..ports {
        let state = regs.r32(op + PORTS + index * 16);
        if state & 1 != 0 {
            log!(
                "port {} PORTSC={state:08x} speed={}\n",
                index + 1,
                (state >> 10) & 15
            );
        }
    }
    log!("M27 PORTS END\n");
}

pub(crate) fn show() {
    framebuffer::finish_splash();
    log!("M27 HANDOFF BEGIN (read-only)\n");
    log!(
        "M27 UEFI boot partition GUID bytes={:02x?}\n",
        boot::handoff().boot_partition
    );
    // The target capture identifies the direct-port controller at 00:14.0.
    let function = Function(0x14 << 11);
    if function.read(8) >> 8 == 0x0c_03_30 {
        log!(
            "M27 xHCI 00:14.0 id={:#010x} command={:#06x} BAR0={:#010x}:{:08x}\n",
            function.read(0),
            function.word(4),
            function.read(0x14),
            function.read(0x10)
        );
    } else {
        log!("M27 xHCI absent at 00:14.0\n");
    }
    if let Some(table) = acpi::tables().find(|table| &table[..4] == b"DMAR") {
        report_dmar(table);
    } else {
        log!("M27 DMAR absent\n");
    }
    report_requesters();
    if function.read(8) >> 8 == 0x0c_03_30 {
        report_ports(function);
    }
    log!("M27 HANDOFF END. Photograph these lines, then power off.\n");
    arch::halt();
}
