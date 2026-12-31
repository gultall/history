//! Versioned BSP handoff. All nonphysical ranges are offsets within the
//! boot-record mapping. The loader owns a linear allocation for that record.
pub const MAGIC: u64 = 0x3144_4e48_534f_4450;
pub const VERSION: u64 = 2;
pub const RECORD_VA: u64 = 0xffff_ff80_4000_0000;
pub const STACK_BASE: u64 = 0xffff_c000_0000_0000 + 0x1000_0000;
pub const STACK_PAGES: u64 = 8;
pub const STACK_TOP: u64 = STACK_BASE + (STACK_PAGES + 1) * crate::PAGE;
pub const TEMPORARY: u64 = 0xffff_d100_0000_0000;
pub const TEMPORARY_CONTROL: u64 = TEMPORARY + 0x20_0000;
pub const FRAMEBUFFER: u64 = 0xffff_f080_0000_0000;
pub const LOCAL_APIC: u64 = 0xffff_f000_0000_0000;
pub const APIC_BASE_MSR: u32 = 0x1b;
pub const APIC_BASE_ADDRESS: u64 = 0x000f_ffff_ffff_f000;
pub const RECURSIVE: usize = 510;
pub const PAT: u64 = 0x0007_0106_0007_0406;

#[derive(Clone, Copy)]
#[repr(C)]
pub struct Extent {
    pub base: u64,
    pub len: u64,
    pub kind: u64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Display {
    pub physical: u64,
    pub bytes: u64,
    pub width: u64,
    pub height: u64,
    pub stride: u64,
    pub red: u32,
    pub green: u32,
    pub blue: u32,
    pub reserved: u32,
}

/// Firmware-assigned xHCI BAR 0. The requester is segment-zero PCI BDF in
/// configuration mechanism #1 encoding. The kernel rechecks its address, and
/// a bus-mastering xHCI without exactly one matching record is refused.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct XhciBar {
    pub requester: u64,
    pub base: u64,
    pub len: u64,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct Handoff {
    pub magic: u64,
    pub version: u64,
    pub bytes: u64,
    pub physical: u64,
    pub root: u64,
    pub kernel_base: u64,
    pub kernel_bytes: u64,
    pub stack_base: u64,
    pub table_base: u64,
    pub table_bytes: u64,
    pub transition: u64,
    pub trampoline: u64,
    pub ap_root: u64,
    pub ap_tables_bytes: u64,
    pub rsdp: u64,
    pub smbios32: u64,
    pub smbios64: u64,
    pub extents: u64,
    pub extent_count: u64,
    pub options: u64,
    pub options_len: u64,
    pub boot_partition: [u8; 16],
    pub display: Display,
    pub xhci_bars: u64,
    pub xhci_bar_count: u64,
}

impl Handoff {
    pub fn checked_range(&self, offset: u64, size: u64) -> Option<core::ops::Range<usize>> {
        let end = offset.checked_add(size)?;
        if offset < size_of::<Self>() as u64 || end > self.bytes || end > isize::MAX as u64 {
            return None;
        }
        Some(offset as usize..end as usize)
    }
}
