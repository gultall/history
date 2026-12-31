//! Decode FADT power resources before the kernel binds I/O ports or MMIO.
use crate::PhysAddr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Address {
    Io(u16),
    Memory(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reset {
    pub address: Address,
    pub value: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sleep<T = Address> {
    Fixed { a: T, b: Option<T> },
    Reduced { control: T, status: T },
}

impl<T> Sleep<T> {
    pub fn try_map<U>(self, mut bind: impl FnMut(T, u8) -> Option<U>) -> Option<Sleep<U>> {
        match self {
            Self::Fixed { a, b } => Some(Sleep::Fixed {
                a: bind(a, 2)?,
                b: match b {
                    Some(address) => Some(bind(address, 2)?),
                    None => None,
                },
            }),
            Self::Reduced { control, status } => Some(Sleep::Reduced {
                control: bind(control, 1)?,
                status: bind(status, 1)?,
            }),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GpeBlock {
    pub first: u8,
    pub base: u16,
    pub half: u8,
}

impl GpeBlock {
    pub fn ports(self, gpe: u8) -> Option<(u16, u16, u8)> {
        let index = gpe.checked_sub(self.first)?;
        if index / 8 >= self.half {
            return None;
        }
        let status = self.base + u16::from(index / 8);
        Some((status, status + u16::from(self.half), 1 << (index % 8)))
    }
}

/// Reject legacy x86 platform I/O ranges (PIC, DMA, PIT, 8042/EC/speaker,
/// RTC, COM1/COM2, PCI CF8/CFC) so malformed tables cannot alias them.
pub fn platform_io_available(base: u16, size: u8) -> bool {
    let end = u32::from(base) + u32::from(size);
    size != 0
        && end <= 0x1_0000
        && ![
            (0, 0x22),
            (0x40, 0x44),
            (0x60, 0x68),
            (0x70, 0x72),
            (0x80, 0xa2),
            (0xc0, 0xe0),
            (0x2f8, 0x300),
            (0x3f8, 0x400),
            (0xcf8, 0xd00),
        ]
        .into_iter()
        .any(|(start, limit)| u32::from(base) < limit && start < end)
}

const FADT_PWR_BUTTON: u32 = 1 << 4;
const FADT_TMR_VAL_EXT: u32 = 1 << 8;
const FADT_RESET_REGISTER: u32 = 1 << 10;
const FADT_HARDWARE_REDUCED: u32 = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Span {
    address: Address,
    len: u8,
}

impl Span {
    fn overlaps(self, other: Self) -> bool {
        match (self.address, other.address) {
            (Address::Io(a), Address::Io(b)) => {
                let a_end = u32::from(a) + u32::from(self.len);
                let b_end = u32::from(b) + u32::from(other.len);
                u32::from(a) < b_end && u32::from(b) < a_end
            }
            (Address::Memory(a), Address::Memory(b)) => {
                let Some(a_end) = a.checked_add(u64::from(self.len)) else {
                    return true;
                };
                let Some(b_end) = b.checked_add(u64::from(other.len)) else {
                    return true;
                };
                a < b_end && b < a_end
            }
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Absent,
    Invalid,
    Valid(Span),
}

impl Slot {
    fn span(self) -> Option<Span> {
        match self {
            Self::Valid(span) => Some(span),
            Self::Absent | Self::Invalid => None,
        }
    }

    fn io_base(self) -> Option<u16> {
        match self.span()?.address {
            Address::Io(port) => Some(port),
            Address::Memory(_) => None,
        }
    }
}

const SMI_CMD: usize = 0;
const PM1A_EVT: usize = 1;
const PM1B_EVT: usize = 2;
const PM1A_CNT: usize = 3;
const PM1B_CNT: usize = 4;
const PM2_CNT: usize = 5;
const PM_TMR: usize = 6;
const GPE0: usize = 7;
const GPE1: usize = 8;
const SLEEP_CTRL: usize = 9;
const SLEEP_STS: usize = 10;
const RESET: usize = 11;
const CLAIM_COUNT: usize = 12;

/// Checked FADT register layout shared across all ACPI register consumers.
/// Any two overlapping register spans invalidate both conflicting claims while
/// leaving unrelated valid claims available.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FadtRegisters {
    slots: [Slot; CLAIM_COUNT],
    raw_io: [Option<(u16, u8)>; CLAIM_COUNT],
    flags: u32,
    pm1_evt_len: u8,
    pm1_cnt_len: u8,
    gpe1_base: u8,
    reset_value: u8,
    ospm_smi_commands: [u8; 5],
}

fn u32_at(table: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        table.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn address(space: u8, base: u64, bytes: u8) -> Option<Address> {
    let bytes = u64::from(bytes);
    if bytes == 0 || base == 0 || !base.is_multiple_of(bytes) {
        return None;
    }
    let last = base.checked_add(bytes - 1)?;
    match space {
        0 => {
            PhysAddr::new(last).ok()?;
            Some(Address::Memory(base))
        }
        1 => {
            u16::try_from(last).ok()?;
            Some(Address::Io(base as u16))
        }
        _ => None,
    }
}

fn gas(record: &[u8], bytes: u8) -> Option<Address> {
    // GAS access-size encodings for one byte and one word are 1 and 2.
    if record[1] != bytes * 8 || record[2] != 0 || (record[3] != 0 && record[3] != bytes) {
        return None;
    }
    address(
        record[0],
        u64::from_le_bytes(record[4..12].try_into().ok()?),
        bytes,
    )
}

fn decode_block_slot(table: &[u8], legacy: usize, extended: usize, len: u8, align: u8) -> Slot {
    let ext = table.get(extended..extended + 12);
    if let Some(record) = ext
        && record[4..] != [0; 8]
    {
        if len == 0 || record[2] != 0 {
            return Slot::Invalid;
        }
        let base = u64::from_le_bytes(record[4..12].try_into().unwrap());
        let addr = match record[0] {
            0 => {
                if base == 0 || !base.is_multiple_of(u64::from(align)) {
                    return Slot::Invalid;
                }
                let Some(last) = base.checked_add(u64::from(len) - 1) else {
                    return Slot::Invalid;
                };
                if PhysAddr::new(last).is_err() {
                    return Slot::Invalid;
                }
                Address::Memory(base)
            }
            1 => {
                let Ok(port) = u16::try_from(base) else {
                    return Slot::Invalid;
                };
                if port == 0
                    || !port.is_multiple_of(u16::from(align))
                    || !platform_io_available(port, len)
                {
                    return Slot::Invalid;
                }
                Address::Io(port)
            }
            _ => return Slot::Invalid,
        };
        return Slot::Valid(Span { address: addr, len });
    }
    let Some(old) = u32_at(table, legacy) else {
        return Slot::Absent;
    };
    if old == 0 {
        return Slot::Absent;
    }
    if len == 0 {
        return Slot::Invalid;
    }
    let Ok(port) = u16::try_from(old) else {
        return Slot::Invalid;
    };
    if !port.is_multiple_of(u16::from(align)) || !platform_io_available(port, len) {
        return Slot::Invalid;
    }
    Slot::Valid(Span {
        address: Address::Io(port),
        len,
    })
}

fn decode_pm1_cnt_slot(table: &[u8], legacy: usize, extended: usize, len: u8) -> Slot {
    if let Some(record) = table.get(extended..extended + 12)
        && record[4..] != [0; 8]
    {
        if len < 2 {
            return Slot::Invalid;
        }
        let Some(addr) = gas(record, 2) else {
            return Slot::Invalid;
        };
        if let Address::Io(port) = addr
            && !platform_io_available(port, len)
        {
            return Slot::Invalid;
        }
        return Slot::Valid(Span { address: addr, len });
    }
    let Some(old) = u32_at(table, legacy) else {
        return Slot::Absent;
    };
    if old == 0 {
        return Slot::Absent;
    }
    if len < 2 {
        return Slot::Invalid;
    }
    let Some(addr) = address(1, u64::from(old), 2) else {
        return Slot::Invalid;
    };
    if let Address::Io(port) = addr
        && !platform_io_available(port, len)
    {
        return Slot::Invalid;
    }
    Slot::Valid(Span { address: addr, len })
}

fn decode_pm_timer_slot(table: &[u8]) -> Slot {
    if table.len() < 116 || table[91] != 4 {
        return Slot::Absent;
    }
    let mut addr = u64::from(u32_at(table, 76).unwrap_or(0));
    if let Some(record) = table.get(208..220) {
        let extended = u64::from_le_bytes(record[4..12].try_into().unwrap());
        if extended != 0 {
            if record[0] != 1
                || record[2] != 0
                || !matches!(record[1], 24 | 32)
                || !matches!(record[3], 0 | 3)
            {
                return Slot::Invalid;
            }
            addr = extended;
        }
    }
    if addr == 0 {
        return Slot::Absent;
    }
    let Ok(port) = u16::try_from(addr) else {
        return Slot::Invalid;
    };
    if port > 0xfffc || !platform_io_available(port, 4) {
        return Slot::Invalid;
    }
    Slot::Valid(Span {
        address: Address::Io(port),
        len: 4,
    })
}

fn decode_reset_slot(table: &[u8], flags: u32) -> (Slot, u8) {
    if flags & FADT_RESET_REGISTER == 0 {
        return (Slot::Absent, 0);
    }
    let Some(record) = table.get(116..128) else {
        return (Slot::Invalid, 0);
    };
    let Some(&value) = table.get(128) else {
        return (Slot::Invalid, 0);
    };
    let Some(addr) = gas(record, 1) else {
        return (Slot::Invalid, 0);
    };
    let allowed = match addr {
        Address::Io(0xcf9) => true,
        Address::Io(0x64) => value == 0xfe && table.get(109).is_some_and(|b| b & 2 != 0),
        Address::Io(port) => platform_io_available(port, 1),
        Address::Memory(_) => true,
    };
    if !allowed {
        return (Slot::Invalid, 0);
    }
    (
        Slot::Valid(Span {
            address: addr,
            len: 1,
        }),
        value,
    )
}

impl FadtRegisters {
    pub fn parse(table: &[u8]) -> Self {
        let mut slots = [Slot::Absent; CLAIM_COUNT];
        let mut raw_io = [None; CLAIM_COUNT];
        let flags = u32_at(table, 112).unwrap_or(0);
        let hw_reduced = flags & FADT_HARDWARE_REDUCED != 0;
        let pm1_evt_len = table.get(88).copied().unwrap_or(0);
        let pm1_cnt_len = table.get(89).copied().unwrap_or(0);
        let pm2_cnt_len = table.get(90).copied().unwrap_or(0);
        let gpe0_len = table.get(92).copied().unwrap_or(0);
        let gpe1_len = table.get(93).copied().unwrap_or(0);
        let gpe1_base = table.get(94).copied().unwrap_or(0);

        if let Some(port32) = u32_at(table, 48)
            && port32 != 0
        {
            slots[SMI_CMD] = u16::try_from(port32)
                .ok()
                .filter(|&port| platform_io_available(port, 1))
                .map_or(Slot::Invalid, |port| {
                    Slot::Valid(Span {
                        address: Address::Io(port),
                        len: 1,
                    })
                });
        }

        if hw_reduced {
            if let Some(record) = table.get(244..256) {
                slots[SLEEP_CTRL] = gas(record, 1)
                    .filter(|addr| match *addr {
                        Address::Io(port) => platform_io_available(port, 1),
                        Address::Memory(_) => true,
                    })
                    .map_or(Slot::Invalid, |address| {
                        Slot::Valid(Span { address, len: 1 })
                    });
            }
            if let Some(record) = table.get(256..268) {
                slots[SLEEP_STS] = gas(record, 1)
                    .filter(|addr| match *addr {
                        Address::Io(port) => platform_io_available(port, 1),
                        Address::Memory(_) => true,
                    })
                    .map_or(Slot::Invalid, |address| {
                        Slot::Valid(Span { address, len: 1 })
                    });
            }
        } else {
            slots[PM1A_EVT] = decode_block_slot(table, 56, 148, pm1_evt_len, 2);
            slots[PM1B_EVT] = decode_block_slot(table, 60, 160, pm1_evt_len, 2);
            slots[PM1A_CNT] = decode_pm1_cnt_slot(table, 64, 172, pm1_cnt_len);
            slots[PM1B_CNT] = decode_pm1_cnt_slot(table, 68, 184, pm1_cnt_len);
            slots[PM2_CNT] = decode_block_slot(table, 72, 196, pm2_cnt_len, 1);
            slots[PM_TMR] = decode_pm_timer_slot(table);
            slots[GPE0] = decode_block_slot(table, 80, 220, gpe0_len, 1);
            slots[GPE1] = decode_block_slot(table, 84, 232, gpe1_len, 1);
        }

        let (reset_slot, reset_value) = decode_reset_slot(table, flags);
        slots[RESET] = reset_slot;

        // Snapshot all decoded I/O ranges before overlap invalidation so
        // external consumers (e.g. EC) never bind to an overlapping FADT port.
        for (slot, out) in slots.iter().zip(&mut raw_io) {
            if let Some(Span {
                address: Address::Io(port),
                len,
            }) = slot.span()
            {
                *out = Some((port, len));
            }
        }

        // Pairwise register span overlap check: invalidate both conflicting claims.
        let mut conflicted = [false; CLAIM_COUNT];
        for i in 0..CLAIM_COUNT {
            let Some(a) = slots[i].span() else { continue };
            for j in (i + 1)..CLAIM_COUNT {
                let Some(b) = slots[j].span() else { continue };
                if a.overlaps(b) {
                    conflicted[i] = true;
                    conflicted[j] = true;
                }
            }
        }
        for i in 0..CLAIM_COUNT {
            if conflicted[i] {
                slots[i] = Slot::Invalid;
            }
        }

        // GPE number-range overlap check between GPE0 and GPE1.
        if let (Some(g0), Some(g1)) = (slots[GPE0].span(), slots[GPE1].span()) {
            let g0_bits = u16::from(g0.len / 2) * 8;
            if g0.len % 2 != 0
                || g1.len % 2 != 0
                || u16::from(gpe1_base) < g0_bits
                || u16::from(gpe1_base) + u16::from(g1.len / 2) * 8 > 256
            {
                slots[GPE0] = Slot::Invalid;
                slots[GPE1] = Slot::Invalid;
            }
        }

        let ospm_smi_commands = [
            table.get(52).copied().unwrap_or(0),
            table.get(53).copied().unwrap_or(0),
            table.get(54).copied().unwrap_or(0),
            table.get(55).copied().unwrap_or(0),
            table.get(95).copied().unwrap_or(0),
        ];

        Self {
            slots,
            raw_io,
            flags,
            pm1_evt_len,
            pm1_cnt_len,
            gpe1_base,
            reset_value,
            ospm_smi_commands,
        }
    }

    pub fn smi_cmd(&self) -> Option<u16> {
        self.slots[SMI_CMD].io_base()
    }

    pub fn enable_command(&self) -> Option<(u16, u8)> {
        let port = self.smi_cmd()?;
        let value = self.ospm_smi_commands[0];
        (value != 0).then_some((port, value))
    }

    /// Permit firmware-initiated vendor SMI commands written to the checked
    /// FADT SMI_CMD port while refusing zero and FADT OSPM mode-control bytes.
    pub fn permits_vendor_smi(&self, port: u16, value: u8) -> bool {
        self.smi_cmd() == Some(port) && value != 0 && !self.ospm_smi_commands.contains(&value)
    }

    pub fn pm1a_cnt_io(&self) -> Option<u16> {
        if self.flags & FADT_HARDWARE_REDUCED != 0 || self.pm1_cnt_len != 2 {
            return None;
        }
        self.slots[PM1A_CNT].io_base().filter(|port| port % 2 == 0)
    }

    /// A checked PM1a status/enable pair can be observed even when
    /// firmware assigns the power button to a control method.
    pub fn pm1a_event_io(&self) -> Option<u16> {
        if self.flags & FADT_HARDWARE_REDUCED != 0
            || self.pm1_evt_len != 4
            || self.slots[PM1B_EVT] != Slot::Absent
        {
            return None;
        }
        self.slots[PM1A_EVT].io_base().filter(|port| port % 2 == 0)
    }

    /// Firmware explicitly assigns the button to a namespace device.
    pub fn control_method_button(&self) -> bool {
        self.flags & FADT_PWR_BUTTON != 0
    }

    pub fn pm1a_fixed_button_io(&self) -> Option<u16> {
        self.pm1a_event_io()
            .filter(|_| !self.control_method_button())
    }

    /// High byte of PM1a_STS (e.g. PCIe wake status clear during S5 _PTS).
    pub fn pm1a_status_high_io(&self) -> Option<u16> {
        if self.flags & FADT_HARDWARE_REDUCED != 0 || self.pm1_evt_len < 4 {
            return None;
        }
        self.slots[PM1A_EVT]
            .io_base()
            .filter(|port| port % 2 == 0)
            .and_then(|port| port.checked_add(1))
    }

    pub fn global_lock_io(&self) -> Option<(u16, u16)> {
        if self.flags & FADT_HARDWARE_REDUCED != 0
            || self.pm1_evt_len != 4
            || self.pm1_cnt_len != 2
            || self.slots[PM1B_EVT] != Slot::Absent
            || self.slots[PM1B_CNT] != Slot::Absent
        {
            return None;
        }
        let status = self.slots[PM1A_EVT]
            .io_base()
            .filter(|port| port % 2 == 0)?;
        let control = self.slots[PM1A_CNT]
            .io_base()
            .filter(|port| port % 2 == 0)?;
        Some((status, control))
    }

    pub fn gpe_blocks(&self) -> [Option<GpeBlock>; 2] {
        if self.flags & FADT_HARDWARE_REDUCED != 0 {
            return [None; 2];
        }
        let block = |slot: Slot, first: u8| {
            let span = slot.span()?;
            let Address::Io(base) = span.address else {
                return None;
            };
            let half = span.len / 2;
            if span.len % 2 != 0 || half == 0 || u16::from(first) + u16::from(half) * 8 > 256 {
                return None;
            }
            Some(GpeBlock { first, base, half })
        };
        [
            block(self.slots[GPE0], 0),
            block(self.slots[GPE1], self.gpe1_base),
        ]
    }

    pub fn pm_timer(&self) -> Option<(u16, u32)> {
        if self.flags & FADT_HARDWARE_REDUCED != 0 {
            return None;
        }
        let port = self.slots[PM_TMR].io_base()?;
        let mask = if self.flags & FADT_TMR_VAL_EXT != 0 {
            u32::MAX
        } else {
            0xffffff
        };
        Some((port, mask))
    }

    pub fn sleep(&self) -> Option<Sleep> {
        if self.flags & FADT_HARDWARE_REDUCED != 0 {
            let control = self.slots[SLEEP_CTRL].span()?.address;
            let status = self.slots[SLEEP_STS].span()?.address;
            return Some(Sleep::Reduced { control, status });
        }
        if self.pm1_cnt_len < 2 {
            return None;
        }
        let a = self.slots[PM1A_CNT].span()?.address;
        let b = match self.slots[PM1B_CNT] {
            Slot::Absent => None,
            Slot::Invalid => return None,
            Slot::Valid(span) => Some(span.address),
        };
        Some(Sleep::Fixed { a, b })
    }

    pub fn reset(&self) -> Option<Reset> {
        let address = self.slots[RESET].span()?.address;
        Some(Reset {
            address,
            value: self.reset_value,
        })
    }

    /// True if any FADT register claim covers an I/O port in `port..port + len`.
    pub fn claims_io(&self, port: u16, len: u8) -> bool {
        let Some(end) = u32::from(port).checked_add(u32::from(len)) else {
            return true;
        };
        self.raw_io.into_iter().flatten().any(|(base, width)| {
            u32::from(port) < u32::from(base) + u32::from(width) && u32::from(base) < end
        })
    }
}

pub fn reset(table: &[u8]) -> Option<Reset> {
    FadtRegisters::parse(table).reset()
}

pub fn sleep(table: &[u8]) -> Option<Sleep> {
    FadtRegisters::parse(table).sleep()
}

impl Sleep {
    pub fn contains_byte(self, address: Address) -> bool {
        match self {
            Self::Fixed { a, b } => {
                let contains = |base| match (base, address) {
                    (Address::Io(base), Address::Io(byte)) => {
                        byte.checked_sub(base).is_some_and(|offset| offset < 2)
                    }
                    (Address::Memory(base), Address::Memory(byte)) => {
                        byte.checked_sub(base).is_some_and(|offset| offset < 2)
                    }
                    _ => false,
                };
                contains(a) || b.is_some_and(contains)
            }
            Self::Reduced { control, status } => address == control || address == status,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn descriptor(space: u8, bits: u8, width: u8, base: u64) -> [u8; 12] {
        let mut bytes = [space, bits, 0, width, 0, 0, 0, 0, 0, 0, 0, 0];
        bytes[4..].copy_from_slice(&base.to_le_bytes());
        bytes
    }

    fn base_q35_fadt() -> [u8; 276] {
        let mut table = [0u8; 276];
        table[48..52].copy_from_slice(&0xb2_u32.to_le_bytes());
        table[52] = 0x02;
        table[53] = 0x03;
        table[56..60].copy_from_slice(&0x600_u32.to_le_bytes());
        table[64..68].copy_from_slice(&0x604_u32.to_le_bytes());
        table[76..80].copy_from_slice(&0x608_u32.to_le_bytes());
        table[80..84].copy_from_slice(&0x620_u32.to_le_bytes());
        table[88] = 4;
        table[89] = 2;
        table[91] = 4;
        table[92] = 16;
        table[112..116].copy_from_slice(&FADT_RESET_REGISTER.to_le_bytes());
        table[116..128].copy_from_slice(&descriptor(1, 8, 1, 0xcf9));
        table[128] = 0x06;
        table
    }

    #[test]
    fn legacy_fixed_registers_and_extended_mmio_precedence() {
        let mut table = [0; 268];
        table[89] = 2;
        table[64..68].copy_from_slice(&0xb004_u32.to_le_bytes());
        assert_eq!(
            sleep(&table[..116]),
            Some(Sleep::Fixed {
                a: Address::Io(0xb004),
                b: None
            })
        );
        assert_eq!(reset(&table[..116]), None);
        table[172..184].copy_from_slice(&descriptor(0, 16, 2, 0xa000_0020));
        table[184..196].copy_from_slice(&descriptor(1, 16, 0, 0x604));
        let fixed = sleep(&table).unwrap();
        assert_eq!(
            fixed,
            Sleep::Fixed {
                a: Address::Memory(0xa000_0020),
                b: Some(Address::Io(0x604))
            }
        );
        assert!(fixed.contains_byte(Address::Memory(0xa000_0021)));
        assert!(!fixed.contains_byte(Address::Io(0x606)));
        table[184..196].copy_from_slice(&descriptor(0, 16, 0, 0xa000_0020));
        assert_eq!(sleep(&table), None);
        table[172] = 2;
        assert_eq!(sleep(&table), None);
    }

    #[test]
    fn reduced_uses_byte_registers_and_requires_both() {
        let mut table = [0; 268];
        table[89] = 2;
        table[64..68].copy_from_slice(&0xb004_u32.to_le_bytes());
        table[112..116].copy_from_slice(&FADT_HARDWARE_REDUCED.to_le_bytes());
        table[244..256].copy_from_slice(&descriptor(0, 8, 1, 0xc000_0021));
        table[256..268].copy_from_slice(&descriptor(0, 8, 0, 0xc000_0022));
        assert_eq!(
            sleep(&table),
            Some(Sleep::Reduced {
                control: Address::Memory(0xc000_0021),
                status: Address::Memory(0xc000_0022)
            })
        );
        assert_eq!(sleep(&table[..267]), None);
        table[256..268].copy_from_slice(&descriptor(1, 8, 0, 0x1200));
        assert_eq!(
            sleep(&table),
            Some(Sleep::Reduced {
                control: Address::Memory(0xc000_0021),
                status: Address::Io(0x1200)
            })
        );
        table[256..268].copy_from_slice(&descriptor(0, 8, 0, 0xc000_0021));
        assert_eq!(sleep(&table), None);
    }

    #[test]
    fn reset_bounds_flags_and_access_geometry() {
        let mut table = [0; 129];
        table[116..128].copy_from_slice(&descriptor(0, 8, 1, 0xa100_0041));
        table[128] = 0x5a;
        assert_eq!(reset(&table), None);
        table[112..116]
            .copy_from_slice(&(FADT_RESET_REGISTER | FADT_HARDWARE_REDUCED).to_le_bytes());
        assert_eq!(
            reset(&table),
            Some(Reset {
                address: Address::Memory(0xa100_0041),
                value: 0x5a
            })
        );
        assert_eq!(reset(&table[..128]), None);
        table[116..128].copy_from_slice(&descriptor(1, 8, 0, 0xcf9));
        assert_eq!(
            reset(&table),
            Some(Reset {
                address: Address::Io(0xcf9),
                value: 0x5a
            })
        );
        table[119] = 2;
        assert_eq!(reset(&table), None);
        table[116..128].copy_from_slice(&descriptor(1, 8, 1, 0x10000));
        assert_eq!(reset(&table), None);
    }

    #[test]
    fn control_method_button_permits_event_observation_only() {
        let mut table = base_q35_fadt();
        assert!(!FadtRegisters::parse(&table).control_method_button());
        table[112] |= FADT_PWR_BUTTON as u8;
        assert!(FadtRegisters::parse(&table).control_method_button());
        let regs = FadtRegisters::parse(&table);
        assert_eq!(regs.pm1a_fixed_button_io(), None);
        assert_eq!(regs.pm1a_event_io(), Some(0x600));
        table[64..68].copy_from_slice(&0x602_u32.to_le_bytes());
        assert_eq!(FadtRegisters::parse(&table).pm1a_event_io(), None);
    }

    #[test]
    fn pm1a_evt_cnt_overlap_rejects_both_while_preserving_timer_and_reset() {
        let mut table = base_q35_fadt();
        let clean = FadtRegisters::parse(&table);
        assert_eq!(clean.pm1a_cnt_io(), Some(0x604));
        assert_eq!(clean.pm1a_fixed_button_io(), Some(0x600));
        assert_eq!(clean.global_lock_io(), Some((0x600, 0x604)));
        assert_eq!(clean.pm_timer(), Some((0x608, 0xffffff)));
        assert!(clean.sleep().is_some());
        assert!(clean.reset().is_some());

        // Overlap PM1a_CNT (0x602..0x604) with PM1a_EVT (0x600..0x604).
        table[64..68].copy_from_slice(&0x602_u32.to_le_bytes());
        let bad = FadtRegisters::parse(&table);
        assert_eq!(bad.pm1a_cnt_io(), None);
        assert_eq!(bad.pm1a_fixed_button_io(), None);
        assert_eq!(bad.pm1a_status_high_io(), None);
        assert_eq!(bad.global_lock_io(), None);
        assert_eq!(bad.sleep(), None);
        assert_eq!(bad.pm_timer(), Some((0x608, 0xffffff)));
        assert_eq!(
            bad.reset(),
            Some(Reset {
                address: Address::Io(0xcf9),
                value: 0x06
            })
        );
        assert!(bad.claims_io(0x600, 1));
        assert!(bad.claims_io(0x602, 1));
    }

    #[test]
    fn pm1a_evt_gpe0_and_smi_overlaps_and_reserved_ports_are_rejected() {
        let mut table = base_q35_fadt();
        table[80..84].copy_from_slice(&0x5fe_u32.to_le_bytes());
        table[92] = 4;
        let evt_gpe = FadtRegisters::parse(&table);
        assert_eq!(evt_gpe.pm1a_fixed_button_io(), None);
        assert_eq!(evt_gpe.gpe_blocks(), [None, None]);
        assert_eq!(evt_gpe.pm1a_cnt_io(), Some(0x604));
        assert!(evt_gpe.sleep().is_some());

        let mut smi_overlap = base_q35_fadt();
        smi_overlap[48..52].copy_from_slice(&0x604_u32.to_le_bytes());
        let bad_smi = FadtRegisters::parse(&smi_overlap);
        assert_eq!(bad_smi.smi_cmd(), None);
        assert_eq!(bad_smi.enable_command(), None);
        assert_eq!(bad_smi.pm1a_cnt_io(), None);
        assert_eq!(bad_smi.sleep(), None);
        assert_eq!(bad_smi.pm_timer(), Some((0x608, 0xffffff)));

        let mut reserved_smi = base_q35_fadt();
        reserved_smi[48..52].copy_from_slice(&0x66_u32.to_le_bytes());
        assert_eq!(FadtRegisters::parse(&reserved_smi).smi_cmd(), None);
        assert!(!platform_io_available(0x66, 1));
    }

    #[test]
    fn gpe0_gpe1_overlap_and_vendor_smi_policy() {
        let mut table = base_q35_fadt();
        // GPE0 has 16 bytes -> 64 GPE bits (0..64). GPE1 base 32 overlaps.
        table[84..88].copy_from_slice(&0x640_u32.to_le_bytes());
        table[93] = 8;
        table[94] = 32;
        assert_eq!(FadtRegisters::parse(&table).gpe_blocks(), [None, None]);

        // Disjoint GPE1 base 64 but overlapping port 0x628.
        table[94] = 64;
        table[84..88].copy_from_slice(&0x628_u32.to_le_bytes());
        assert_eq!(FadtRegisters::parse(&table).gpe_blocks(), [None, None]);

        // Disjoint both in ports and bit numbers.
        table[84..88].copy_from_slice(&0x640_u32.to_le_bytes());
        let ok = FadtRegisters::parse(&table);
        assert_eq!(
            ok.gpe_blocks(),
            [
                Some(GpeBlock {
                    first: 0,
                    base: 0x620,
                    half: 8
                }),
                Some(GpeBlock {
                    first: 64,
                    base: 0x640,
                    half: 4
                })
            ]
        );

        // Vendor SMI command allows non-zero non-OSPM bytes on SMI_CMD only.
        table[54] = 0x54;
        table[55] = 0x55;
        table[95] = 0x95;
        let smi = FadtRegisters::parse(&table);
        assert!(smi.permits_vendor_smi(0xb2, 0x0a));
        assert!(!smi.permits_vendor_smi(0xb0, 0x0a));
        for forbidden in [0x00, 0x02, 0x03, 0x54, 0x55, 0x95] {
            assert!(!smi.permits_vendor_smi(0xb2, forbidden));
        }
    }
}
