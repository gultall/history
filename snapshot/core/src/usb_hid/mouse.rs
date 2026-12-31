//! Checked relative mouse input report layouts. Unsupported layouts use boot mode.
const MAX_OTHER_REPORTS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Field {
    offset: u16,
    size: u8,
}

impl Field {
    fn get(self, report: &[u8], signed: bool) -> i32 {
        let mut value = 0u32;
        for bit in 0..usize::from(self.size) {
            let position = usize::from(self.offset) + bit;
            value |= u32::from(report[position / 8] >> (position % 8) & 1) << bit;
        }
        if signed {
            let shift = 32 - self.size;
            ((value << shift) as i32) >> shift
        } else {
            value as i32
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseReport {
    /// Valid mouse report with button mask (bits 0..3) and signed [X, Y, Wheel] deltas.
    Mouse { buttons: u8, axes: [i32; 3] },
    /// Valid non-mouse report ID declared in the same HID report descriptor.
    /// Callers should ignore it without resetting held mouse state.
    Other,
    /// Short, oversized, or undeclared report.
    Malformed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MouseLayout {
    bytes: u16,
    id: Option<u8>,
    other_count: u8,
    buttons: [Option<Field>; 3],
    axes: [Field; 3],
    others: [(u8, u8); MAX_OTHER_REPORTS],
}

impl MouseLayout {
    /// Select report protocol only for a checked relative X/Y/Wheel layout.
    /// Unrelated report IDs in the same descriptor are recorded so callers can
    /// ignore valid non-mouse reports without losing mouse button state. The
    /// input endpoint must carry the complete mouse report in a single packet.
    pub fn parse(mut descriptor: &[u8], packet: usize) -> Option<Self> {
        let mut page = 0;
        let mut signed = false;
        let (mut size, mut count) = (0usize, 0usize);
        let mut current_id = None;
        let mut uses_ids = false;
        let mut unnumbered_bits = 0usize;
        let mut id_bits = [0u16; 256];
        let mut mouse_id = None;
        let mut seen_mouse_field = false;
        let mut locals = Usages::default();
        let mut depth = 0usize;
        let mut in_mouse = false;
        let mut buttons = [None; 3];
        let mut axes = [None; 3];
        while let Some((&prefix, tail)) = descriptor.split_first() {
            // Long items and global stacks are outside this layout subset.
            if prefix == 0xfe {
                return None;
            }
            let n = [0, 1, 2, 4][usize::from(prefix & 3)];
            let (data, rest) = tail.split_at_checked(n)?;
            descriptor = rest;
            let mut bytes = [0; 4];
            bytes[..n].copy_from_slice(data);
            let v = u32::from_le_bytes(bytes);
            match prefix & 0xfc {
                0x04 => page = u16::try_from(v).ok()?,
                0x14 if n != 0 => signed = data[n - 1] & 0x80 != 0,
                0x74 => size = v as usize,
                0x84 => {
                    let next = u8::try_from(v).ok().filter(|&v| v != 0)?;
                    if !uses_ids && unnumbered_bits != 0 {
                        return None;
                    }
                    uses_ids = true;
                    current_id = Some(next);
                }
                0x94 => count = v as usize,
                0xa4 | 0xb4 | 0xa8 => return None,
                0x08 => locals.push(usage(page, v, n))?,
                0x18 => locals.min = Some(usage(page, v, n)),
                0x28 => locals.max = Some(usage(page, v, n)),
                0xa0 => {
                    if depth == 0 {
                        in_mouse = v == 1 && locals.get(0) == Some((1, 2));
                    }
                    depth = depth.checked_add(1)?;
                }
                0xc0 => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        in_mouse = false;
                    }
                }
                0x80 => {
                    if size == 0 || count == 0 {
                        return None;
                    }
                    let offset = if uses_ids {
                        let id = current_id?;
                        let bits = id_bits[usize::from(id)];
                        if bits == 0 { 8 } else { usize::from(bits) }
                    } else {
                        unnumbered_bits
                    };
                    let end = offset.checked_add(size.checked_mul(count)?)?;
                    let end_u16 = u16::try_from(end).ok()?;
                    // Data, Variable are required. Relative is required for axes.
                    if in_mouse && v & 3 == 2 {
                        for index in 0..count {
                            let Some((page, code)) = locals.get(index) else {
                                continue;
                            };
                            let target = match (page, code) {
                                (9, 1..=3) if v & 4 == 0 => &mut buttons[usize::from(code - 1)],
                                (1, 0x30) if v & 4 != 0 && signed => &mut axes[0],
                                (1, 0x31) if v & 4 != 0 && signed => &mut axes[1],
                                (1, 0x38) if v & 4 != 0 && signed => &mut axes[2],
                                _ => continue,
                            };
                            if seen_mouse_field && mouse_id != current_id {
                                return None;
                            }
                            seen_mouse_field = true;
                            mouse_id = current_id;
                            if size > 32 || target.is_some() {
                                return None;
                            }
                            *target = Some(Field {
                                offset: u16::try_from(offset + index * size).ok()?,
                                size: size as u8,
                            });
                        }
                    }
                    if let Some(id) = current_id {
                        id_bits[usize::from(id)] = end_u16;
                    } else {
                        unnumbered_bits = end;
                    }
                }
                _ => {}
            }
            if prefix & 0x0c == 0 {
                locals = Usages::default();
            }
        }
        if depth != 0 || !seen_mouse_field {
            return None;
        }
        let mouse_bits = match mouse_id {
            Some(id) => usize::from(id_bits[usize::from(id)]),
            None => unnumbered_bits,
        };
        let bytes = mouse_bits.div_ceil(8);
        if bytes == 0 || bytes > packet {
            return None;
        }
        let bytes = u16::try_from(bytes).ok()?;
        let mut others = [(0, 0); MAX_OTHER_REPORTS];
        let mut other_count = 0u8;
        if uses_ids {
            for id in 1u8..=u8::MAX {
                let bits = id_bits[usize::from(id)];
                if Some(id) == mouse_id || bits == 0 {
                    continue;
                }
                if usize::from(other_count) >= MAX_OTHER_REPORTS {
                    return None;
                }
                others[usize::from(other_count)] = (id, u8::try_from(bits.div_ceil(8)).ok()?);
                other_count += 1;
            }
        }
        Some(Self {
            bytes,
            id: mouse_id,
            other_count,
            buttons: [Some(buttons[0]?), buttons[1], buttons[2]],
            axes: [axes[0]?, axes[1]?, axes[2]?],
            others,
        })
    }

    pub fn id(self) -> Option<u8> {
        self.id
    }

    pub fn bytes(self) -> usize {
        usize::from(self.bytes)
    }

    pub fn decode(self, report: &[u8]) -> MouseReport {
        if let Some(id) = self.id {
            let Some(&first) = report.first() else {
                return MouseReport::Malformed;
            };
            if first != id {
                let matched = self.others[..usize::from(self.other_count)].iter().any(
                    |&(other_id, other_bytes)| {
                        other_id == first && report.len() == usize::from(other_bytes)
                    },
                );
                return if matched {
                    MouseReport::Other
                } else {
                    MouseReport::Malformed
                };
            }
        }
        if report.len() != usize::from(self.bytes) {
            return MouseReport::Malformed;
        }
        let buttons = self
            .buttons
            .iter()
            .enumerate()
            .fold(0, |held, (index, field)| {
                held | (u8::from(field.is_some_and(|f| f.get(report, false) != 0)) << index)
            });
        MouseReport::Mouse {
            buttons,
            axes: self.axes.map(|field| field.get(report, true)),
        }
    }

    pub fn buttons(self) -> u8 {
        self.buttons
            .iter()
            .enumerate()
            .fold(0, |bits, (index, field)| {
                bits | (u8::from(field.is_some()) << index)
            })
    }
}

type Usage = (u16, u16);
fn usage(page: u16, value: u32, bytes: usize) -> Usage {
    (
        if bytes == 4 {
            (value >> 16) as u16
        } else {
            page
        },
        value as u16,
    )
}

#[derive(Default)]
struct Usages {
    // Enough explicit usages for common mouse fields. Larger sets fall
    // back to boot mode rather than interpreting an incomplete layout.
    explicit: [Usage; 16],
    count: usize,
    min: Option<Usage>,
    max: Option<Usage>,
}

impl Usages {
    fn push(&mut self, usage: Usage) -> Option<()> {
        *self.explicit.get_mut(self.count)? = usage;
        self.count += 1;
        Some(())
    }

    fn get(&self, index: usize) -> Option<Usage> {
        if index < self.count {
            return Some(self.explicit[index]);
        }
        if let (Some((page, min)), Some((max_page, max))) = (self.min, self.max)
            && page == max_page
            && min <= max
        {
            let position = (index - self.count).min(usize::from(max - min));
            return Some((page, min + position as u16));
        }
        self.count.checked_sub(1).map(|last| self.explicit[last])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Captured Logitech Bolt receiver (046d:c548) interface 1 report descriptor:
    // Report ID 2 (mouse: 16 buttons, 16-bit X/Y, 8-bit wheel, 8-bit AC pan),
    // Report ID 3 (consumer control, 5 bytes), Report ID 4 (system control, 2 bytes),
    // Report ID 11 (3 bytes).
    const LOGI_BOLT_MOUSE: [u8; 158] = [
        0x05, 0x01, 0x09, 0x02, 0xa1, 0x01, 0x85, 0x02, 0x09, 0x01, 0xa1, 0x00, 0x95, 0x10, 0x75,
        0x01, 0x15, 0x00, 0x25, 0x01, 0x05, 0x09, 0x19, 0x01, 0x29, 0x10, 0x81, 0x02, 0x95, 0x02,
        0x75, 0x10, 0x16, 0x01, 0x80, 0x26, 0xff, 0x7f, 0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x81,
        0x06, 0x95, 0x01, 0x75, 0x08, 0x15, 0x81, 0x25, 0x7f, 0x09, 0x38, 0x81, 0x06, 0x95, 0x01,
        0x05, 0x0c, 0x0a, 0x38, 0x02, 0x81, 0x06, 0xc0, 0xc0, 0x05, 0x0c, 0x09, 0x01, 0xa1, 0x01,
        0x85, 0x03, 0x95, 0x02, 0x75, 0x10, 0x15, 0x01, 0x26, 0xff, 0x02, 0x19, 0x01, 0x2a, 0xff,
        0x02, 0x81, 0x00, 0xc0, 0x05, 0x01, 0x09, 0x80, 0xa1, 0x01, 0x85, 0x04, 0x95, 0x01, 0x75,
        0x02, 0x15, 0x01, 0x25, 0x03, 0x09, 0x82, 0x09, 0x81, 0x09, 0x83, 0x81, 0x00, 0x75, 0x01,
        0x15, 0x00, 0x25, 0x01, 0x09, 0x9b, 0x81, 0x06, 0x75, 0x05, 0x81, 0x03, 0xc0, 0x05, 0x01,
        0x09, 0x13, 0xa1, 0x01, 0x85, 0x0b, 0x95, 0x01, 0x75, 0x01, 0x15, 0x00, 0x25, 0x01, 0x09,
        0xe1, 0x81, 0x06, 0x75, 0x0f, 0x81, 0x03, 0xc0,
    ];

    #[test]
    fn accepts_signed_wheel_and_rejects_short_or_oversized_reports() {
        // PixArt 093a:2510 wire descriptor from the Linux HID introduction.
        let descriptor = [
            0x05, 0x01, 0x09, 0x02, 0xa1, 0x01, 0x09, 0x01, 0xa1, 0x00, 0x05, 0x09, 0x19, 0x01,
            0x29, 0x03, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x03, 0x81, 0x02, 0x75, 0x05,
            0x95, 0x01, 0x81, 0x01, 0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x09, 0x38, 0x15, 0x81,
            0x25, 0x7f, 0x75, 0x08, 0x95, 0x03, 0x81, 0x06, 0xc0, 0xc0,
        ];
        let layout = MouseLayout::parse(&descriptor, 4).unwrap();
        assert_eq!(layout.id(), None);
        assert_eq!(layout.bytes(), 4);
        assert_eq!(
            layout.decode(&[5, 250, 9, 254]),
            MouseReport::Mouse {
                buttons: 5,
                axes: [-6, 9, -2],
            }
        );
        assert_eq!(layout.decode(&[5, 250, 9]), MouseReport::Malformed);
        assert_eq!(layout.decode(&[5, 250, 9, 0, 0]), MouseReport::Malformed);
        assert!(MouseLayout::parse(&descriptor, 3).is_none());
        assert!(MouseLayout::parse(&descriptor[..descriptor.len() - 3], 4).is_none());
    }

    #[test]
    fn parses_logi_bolt_multi_report_descriptor_and_distinguishes_other_ids() {
        let layout = MouseLayout::parse(&LOGI_BOLT_MOUSE, 64).unwrap();
        assert_eq!(layout.id(), Some(2));
        assert_eq!(layout.bytes(), 9);
        assert_eq!(layout.buttons(), 0b111);

        // 16-bit signed X = -300 (0xfed4), Y = 512 (0x0200), wheel = -1, left+middle held.
        assert_eq!(
            layout.decode(&[2, 0x05, 0x00, 0xd4, 0xfe, 0x00, 0x02, 0xff, 0x00]),
            MouseReport::Mouse {
                buttons: 5,
                axes: [-300, 512, -1],
            }
        );
        // Wheel up (+1) with zero X/Y.
        assert_eq!(
            layout.decode(&[2, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00]),
            MouseReport::Mouse {
                buttons: 1,
                axes: [0, 0, 1],
            }
        );

        // Valid unrelated report IDs declared in the same descriptor are ignored cleanly.
        assert_eq!(
            layout.decode(&[3, 0xe9, 0x00, 0x00, 0x00]),
            MouseReport::Other
        );
        assert_eq!(layout.decode(&[4, 0x00]), MouseReport::Other);
        assert_eq!(layout.decode(&[0x0b, 0x01, 0x00]), MouseReport::Other);

        // Malformed reports: empty, wrong mouse length, wrong other-ID length, undeclared ID.
        assert_eq!(layout.decode(&[]), MouseReport::Malformed);
        assert_eq!(layout.decode(&[2, 0, 0, 0]), MouseReport::Malformed);
        assert_eq!(
            layout.decode(&[2, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
            MouseReport::Malformed
        );
        assert_eq!(layout.decode(&[3, 0, 0]), MouseReport::Malformed);
        assert_eq!(layout.decode(&[99, 0, 0]), MouseReport::Malformed);

        // Packet too small for 9-byte mouse report falls back to boot mode.
        assert!(MouseLayout::parse(&LOGI_BOLT_MOUSE, 8).is_none());
    }

    #[test]
    fn rejects_mixed_unnumbered_and_numbered_or_split_mouse_report_ids() {
        // Unnumbered input followed by Report ID 2 is invalid HID.
        let mixed = [
            0x05, 0x01, 0x09, 0x02, 0xa1, 0x01, 0x05, 0x09, 0x19, 0x01, 0x29, 0x03, 0x15, 0x00,
            0x25, 0x01, 0x75, 0x01, 0x95, 0x03, 0x81, 0x02, 0x75, 0x05, 0x95, 0x01, 0x81, 0x01,
            0x85, 0x02, 0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x09, 0x38, 0x15, 0x81, 0x25, 0x7f,
            0x75, 0x08, 0x95, 0x03, 0x81, 0x06, 0xc0,
        ];
        assert!(MouseLayout::parse(&mixed, 64).is_none());

        // Mouse buttons in Report ID 1 and axes in Report ID 2 must fall back to boot mode.
        let split = [
            0x05, 0x01, 0x09, 0x02, 0xa1, 0x01, 0x85, 0x01, 0x05, 0x09, 0x19, 0x01, 0x29, 0x03,
            0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x03, 0x81, 0x02, 0x75, 0x05, 0x95, 0x01,
            0x81, 0x01, 0x85, 0x02, 0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x09, 0x38, 0x15, 0x81,
            0x25, 0x7f, 0x75, 0x08, 0x95, 0x03, 0x81, 0x06, 0xc0,
        ];
        assert!(MouseLayout::parse(&split, 64).is_none());
    }
}
