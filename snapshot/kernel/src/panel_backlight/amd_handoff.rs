//! Boot-only reads of Strix DCN 3.5.0 display and DMUB handoff state.

use super::registers;
use crate::{boot, pci};
use gultall_core::{Error, pci::bridge_window};

// Strix Point Radeon 880M/890M, revision D1, with DMU 3.5.0. The DMU segment 2
// dword base and apertures are recorded in the AMD P16s qualification evidence.
const STRIX_DEVICE: u32 = 0x150e_1002;
const STRIX_REVISION: u8 = 0xd1;
const REGISTER_BYTES: u64 = 512 * 1024;
const FRAMEBUFFER_BYTES: u64 = 256 * 1024 * 1024;
const SEGMENT_2: u64 = 0x34c0;

// AMD's upstream dcn_3_5_0_offset.h and dcn_3_5_0_sh_mask.h use dword indices.
const DMUB_INBOX1: u64 = 0x01d5;
const DMUB_OUTBOX1: u64 = 0x01dd;
const DMUB_BOOT_STATUS: u64 = 0x01e3;
const DMUB_CONTROL: u64 = 0x01f6;
const DMUB_ENABLE: u32 = 1 << 16;
const DMUB_MAILBOX_READY: u32 = 1 << 1;
const PANEL_SEQUENCE: [u64; 2] = [0x2f15, 0x2f81];
const PANEL_DIGON: u32 = 1 << 1;
const PANEL_BLON: u32 = 1 << 3;
const DIG_CLOCK: [u64; 5] = [0x20bb, 0x21df, 0x2303, 0x2427, 0x254b];
const DIG_CLOCK_ENABLE: u32 = 1 << 4;
const DIG_MODE: u32 = 7;

pub(super) fn report() {
    let mut devices = pci::functions().filter(|gpu| {
        gpu.read(0) == STRIX_DEVICE
            && gpu.byte(8) == STRIX_REVISION
            && matches!(gpu.read(8) >> 8, 0x03_00_00 | 0x03_80_00)
    });
    let Some(gpu) = devices.next() else {
        return;
    };
    if devices.next().is_some() {
        crate::klog::public!("AMD DCN 3.5 handoff: multiple matching PCI functions");
        return;
    }
    let Some(bar) = aperture(gpu) else {
        crate::klog::public!(
            "AMD DCN 3.5 handoff {:06x}: firmware display apertures unavailable",
            gpu.0
        );
        return;
    };
    if let Err(error) = report_dmub(bar) {
        crate::klog::public!("AMD DCN 3.5 handoff: DMUB registers unavailable ({error:?})");
    }
    report_display(bar);
}

fn aperture(gpu: pci::Function) -> Option<u64> {
    let power = gpu.capability(1).filter(|&offset| offset <= 0xf8)?;
    if gpu.byte(14) & 0x7f != 0 || gpu.word(4) & 2 == 0 || gpu.word(power + 4) & 3 != 0 {
        return None;
    }
    let fb_lo = gpu.read(0x10);
    let regs = gpu.read(0x24);
    let bar = u64::from(regs & !15);
    let frame = (u64::from(gpu.read(0x14)) << 32) | u64::from(fb_lo & !15);
    if regs & 15 != 0
        || bar == 0
        || !bar.is_multiple_of(REGISTER_BYTES)
        || fb_lo & 15 != 12
        || frame == 0
        || !frame.is_multiple_of(FRAMEBUFFER_BYTES)
    {
        return None;
    }
    let display = &boot::handoff().display;
    let display_end = display.physical.checked_add(display.bytes)?;
    let frame_end = frame.checked_add(FRAMEBUFFER_BYTES)?;
    if display.bytes == 0 || display.physical < frame || display_end > frame_end {
        return None;
    }

    // Validate the assigned non-prefetchable register window and its forwarding
    // path as found. BAR sizing would disable decode on the retained GOP device.
    let bus = (gpu.0 >> 16) as u8;
    if bus == 0 {
        return None;
    }
    let mut bridges = pci::functions()
        .take_while(|port| port.0 >> 16 == 0)
        .filter(|port| port.byte(14) & 0x7f == 1 && port.byte(0x19) == bus);
    let bridge = bridges.next()?;
    if bridges.next().is_some()
        || bridge.word(4) & 2 == 0
        || bridge.byte(0x18) != 0
        || bridge.byte(0x1a) < bus
    {
        return None;
    }
    let (base, limit) = (bridge.word(0x20), bridge.word(0x22));
    let registers = bridge_window(base, limit, 0, 0)?;
    let (base, limit) = (bridge.word(0x24), bridge.word(0x26));
    if base & 15 != 1 || limit & 15 != 1 {
        return None;
    }
    let framebuffer = bridge_window(base, limit, bridge.read(0x28), bridge.read(0x2c))?;
    (registers.start <= bar
        && bar + REGISTER_BYTES <= registers.end
        && framebuffer.start <= display.physical
        && display_end <= framebuffer.end)
        .then_some(bar)
}

fn read<const N: usize>(bar: u64, index: u64) -> Result<[u32; N], Error> {
    let offset = (SEGMENT_2 + index) * 4;
    let bytes = N as u64 * 4;
    if offset + bytes > REGISTER_BYTES {
        return Err(Error::Invalid);
    }
    let region = registers(bar, offset, bytes)?;
    let values = core::array::from_fn(|word| region.r32(word as u64 * 4));
    if values.contains(&u32::MAX) {
        return Err(Error::Invalid);
    }
    Ok(values)
}

fn report_dmub(bar: u64) -> Result<(), Error> {
    let [control] = read(bar, DMUB_CONTROL)?;
    let [status, firmware] = read(bar, DMUB_BOOT_STATUS)?;
    let enabled = control & DMUB_ENABLE != 0;
    let ready = enabled && status & DMUB_MAILBOX_READY != 0;
    crate::klog::public!(
        "AMD DCN 3.5 handoff: DMUB enabled={enabled} boot-status={status:#x} firmware={firmware:#010x} mailbox-ready={ready}"
    );
    if ready {
        let [in_size, in_write, in_read] = read(bar, DMUB_INBOX1)?;
        let [out_size, out_write, out_read] = read(bar, DMUB_OUTBOX1)?;
        crate::klog::public!(
            "AMD DCN 3.5 handoff: DMUB inbox1 size={in_size} read={in_read} write={in_write} outbox1 size={out_size} read={out_read} write={out_write}"
        );
    }
    Ok(())
}

fn report_display(bar: u64) {
    for (instance, offset) in PANEL_SEQUENCE.into_iter().enumerate() {
        match read(bar, offset) {
            Ok([state]) => {
                let power = state & PANEL_DIGON != 0;
                let backlight = state & PANEL_BLON != 0;
                crate::klog::public!(
                    "AMD DCN 3.5 handoff: panel-sequencer={instance} state={state:#x} digital-power={power} backlight={backlight}"
                );
            }
            Err(error) => crate::klog::public!(
                "AMD DCN 3.5 handoff: panel-sequencer={instance} unavailable ({error:?})"
            ),
        }
    }
    let mut displayport = 0u8;
    let mut unavailable = 0u8;
    for (instance, offset) in DIG_CLOCK.into_iter().enumerate() {
        // The encoder uses mode 0 for both SST DisplayPort and eDP.
        match read(bar, offset) {
            Ok([clock]) if clock & DIG_CLOCK_ENABLE != 0 && clock & DIG_MODE == 0 => {
                displayport |= 1 << instance;
            }
            Err(_) => unavailable |= 1 << instance,
            Ok(_) => {}
        }
    }
    crate::klog::public!(
        "AMD DCN 3.5 handoff: active SST DisplayPort DIGs={displayport:#07b} unavailable DIGs={unavailable:#07b}"
    );
}
