//! USB HID boot reports translated to the native input vocabulary.
mod mouse;
use crate::input::{KEY_BYTES, REL, REL_WHEEL};
pub use mouse::{MouseLayout, MouseReport};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Keyboard,
    Mouse,
}

// Keyboard/Keypad usage page, starting at Keyboard A (0x04).
const KEYS: &[u16] = &[
    30, 48, 46, 32, 18, 33, 34, 35, 23, 36, 37, 38, 50, 49, 24, 25, 16, 19, 31, 20, 22, 47, 17, 45,
    21, 44, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 28, 1, 14, 15, 57, 12, 13, 26, 27, 43, 43, 39, 40, 41,
    51, 52, 53, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 87, 88, 99, 70, 119, 110, 102, 104,
    111, 107, 109, 106, 105, 108, 103, 69, 98, 55, 74, 78, 96, 79, 80, 81, 75, 76, 77, 71, 72, 73,
    82, 83, 86, 127, 0, 117, 183, 184, 185, 186, 187, 188, 189, 190, 191, 192, 193, 194,
];
const MODIFIERS: [u16; 8] = [29, 42, 56, 125, 97, 54, 100, 126];
const BUTTONS: [u16; 3] = [0x110, 0x111, 0x112];

impl Kind {
    pub fn minimum(self) -> usize {
        match self {
            Self::Keyboard => 8,
            Self::Mouse => 3,
        }
    }

    pub fn caps(self) -> [u8; KEY_BYTES] {
        let mut caps = [0; KEY_BYTES];
        let codes = match self {
            Self::Keyboard => KEYS.iter().chain(&MODIFIERS),
            Self::Mouse => BUTTONS.iter().chain(&[]),
        };
        for &code in codes.filter(|&&code| code != 0) {
            caps[usize::from(code / 8)] |= 1 << (code % 8);
        }
        caps
    }
}

type Event = (u16, u16, i32);

// At most eight modifier changes, six releases, six presses and SYN_REPORT.
pub struct Report {
    events: [Event; 21],
    len: usize,
}

impl Report {
    fn push(&mut self, event: Event) {
        self.events[self.len] = event;
        self.len += 1;
    }

    fn finish(mut self) -> Option<Self> {
        if self.len == 0 {
            return None;
        }
        self.push((0, 0, 0));
        Some(self)
    }

    pub fn events(&self) -> &[Event] {
        &self.events[..self.len]
    }
}

/// Tracks observed state for one interface. Rollover leaves the previous
/// non-modifier keys observed until a valid array arrives.
pub struct Decoder {
    kind: Kind,
    modifiers: u8,
    keys: [u16; 6],
}

impl Decoder {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            modifiers: 0,
            keys: [0; 6],
        }
    }

    pub fn mouse_buttons(&self) -> u8 {
        self.modifiers
    }

    pub fn update_mouse(&mut self, buttons: u8, axes: [i32; 3]) -> Option<Report> {
        let mut report = Report {
            events: [(0, 0, 0); 21],
            len: 0,
        };
        for (index, code) in BUTTONS.into_iter().enumerate() {
            if (buttons ^ self.modifiers) & (1 << index) != 0 {
                report.push((1, code, i32::from(buttons >> index & 1)));
            }
        }
        self.modifiers = buttons;
        for (axis, value) in [0, 1, REL_WHEEL].into_iter().zip(axes) {
            if value != 0 {
                report.push((REL, axis, value));
            }
        }
        report.finish()
    }

    pub fn update(&mut self, bytes: &[u8]) -> Option<Report> {
        if bytes.len() < self.kind.minimum() {
            return None;
        }
        if self.kind == Kind::Mouse {
            return self.update_mouse(
                bytes[0] & 7,
                [i32::from(bytes[1] as i8), i32::from(bytes[2] as i8), 0],
            );
        }
        let mut report = Report {
            events: [(0, 0, 0); 21],
            len: 0,
        };
        let bits = bytes[0];
        for (bit, &code) in MODIFIERS.iter().enumerate() {
            if (bits ^ self.modifiers) & (1 << bit) != 0 {
                report.push((1, code, i32::from(bits >> bit & 1)));
            }
        }
        self.modifiers = bits;
        if !bytes[2..8].iter().any(|usage| matches!(usage, 1..=3)) {
            let mut keys = [0; 6];
            for (i, &usage) in bytes[2..8].iter().enumerate() {
                let code = KEYS
                    .get(usize::from(usage.wrapping_sub(4)))
                    .copied()
                    .unwrap_or(0);
                if !keys[..i].contains(&code) {
                    keys[i] = code;
                }
            }
            for code in self
                .keys
                .into_iter()
                .filter(|code| *code != 0 && !keys.contains(code))
            {
                report.push((1, code, 0));
            }
            for code in keys
                .into_iter()
                .filter(|code| *code != 0 && !self.keys.contains(code))
            {
                report.push((1, code, 1));
            }
            self.keys = keys;
        }
        report.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_deduplicates_and_preserves_keys_through_rollover() {
        let mut keyboard = Decoder::new(Kind::Keyboard);
        assert_eq!(
            keyboard.update(&[2, 0, 4, 4, 0, 0, 0, 0]).unwrap().events(),
            &[(1, 42, 1), (1, 30, 1), (0, 0, 0)]
        );
        assert_eq!(
            keyboard.update(&[0, 0, 1, 1, 1, 1, 1, 1]).unwrap().events(),
            &[(1, 42, 0), (0, 0, 0)]
        );
        assert!(keyboard.update(&[0; 7]).is_none());
        assert_eq!(
            keyboard.update(&[0; 8]).unwrap().events(),
            &[(1, 30, 0), (0, 0, 0)]
        );
        assert!(keyboard.update(&[0; 8]).is_none());
    }

    #[test]
    fn mouse_preserves_signed_motion_and_tracks_buttons_independently() {
        let mut mouse = Decoder::new(Kind::Mouse);
        assert_eq!(
            mouse.update(&[1, 255, 9, 3]).unwrap().events(),
            &[(1, 0x110, 1), (REL, 0, -1), (REL, 1, 9), (0, 0, 0)]
        );
        assert_eq!(
            mouse.update(&[2, 0, 0]).unwrap().events(),
            &[(1, 0x110, 0), (1, 0x111, 1), (0, 0, 0)]
        );
    }
}
