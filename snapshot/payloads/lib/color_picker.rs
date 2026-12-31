//! Reusable opaque RGB picker for an application-modal client area.
//! The caller routes input to the picker while open and commits only Accepted.
//! The dialog needs a client area of at least 310 × 212 pixels.
use crate::{
    desktop::{Result, printable_with_locks},
    desktop_geometry::{Point, Rect},
};

const COLUMNS: usize = 5;
const PRESETS: [(&str, u32); 20] = [
    ("Black", 0x000000),
    ("Gray", 0x808080),
    ("Silver", 0xc0c0c0),
    ("White", 0xffffff),
    ("Cream", 0xfff1cb),
    ("Navy", 0x000080),
    ("Blue", 0x0000ff),
    ("Teal", 0x008080),
    ("Aqua", 0x00ffff),
    ("Sky", 0xaed8ff),
    ("Green", 0x008000),
    ("Olive", 0x808000),
    ("Lime", 0x00ff00),
    ("Yellow", 0xffff00),
    ("Mint", 0xbce8cd),
    ("Maroon", 0x800000),
    ("Red", 0xff0000),
    ("Purple", 0x800080),
    ("Fuchsia", 0xff00ff),
    ("Lilac", 0xe0c5fa),
];
const RIM: u32 = 0x8398b5;
const EDGE: u32 = 0x0b1321;
const FACE: u32 = 0x202c3e;
const INK: u32 = 0xf2f6fd;
const MUTED: u32 = 0xb4c3d8;
const FOCUS: u32 = 0xa6cdff;
const BLUE: u32 = 0x245eab;

pub fn color_name(rgb: u32) -> &'static str {
    PRESETS
        .iter()
        .find_map(|&(name, value)| (value == rgb).then_some(name))
        .unwrap_or("Custom color")
}

/// Paint hooks use client-relative coordinates and clip to the client surface.
pub trait Painter {
    fn fill(&mut self, rect: Rect, color: u32);
    fn label(
        &mut self,
        rect: Rect,
        text: &str,
        size: u32,
        color: u32,
        centered: bool,
    ) -> Result<()>;
}

fn inset(r: Rect, n: i32) -> Rect {
    Rect::new(r.x + n, r.y + n, r.w - 2 * n, r.h - 2 * n)
}

fn bevel(p: &mut impl Painter, r: Rect, upper: u32, lower: u32) {
    p.fill(Rect::new(r.x, r.y, r.w, 1), upper);
    p.fill(Rect::new(r.x, r.y, 1, r.h), upper);
    p.fill(Rect::new(r.x, r.bottom() - 1, r.w, 1), lower);
    p.fill(Rect::new(r.right() - 1, r.y, 1, r.h), lower);
}

fn chip(p: &mut impl Painter, r: Rect, color: u32) {
    p.fill(r, color);
    bevel(p, r, RIM, EDGE);
}

/// Paint the drop arrow and current color for a host's inline picker button.
pub fn draw_swatch_button(p: &mut impl Painter, r: Rect, color: u32, enabled: bool, focused: bool) {
    p.fill(r, if enabled { FACE } else { 0x253041 });
    bevel(p, r, if focused && enabled { FOCUS } else { RIM }, EDGE);
    let chip_width = r.w - 27;
    chip(p, Rect::new(r.x + 4, r.y + 3, chip_width, r.h - 6), color);
    let center = r.right() - 11;
    for row in 0..4 {
        p.fill(
            Rect::new(center - 3 + row, r.y + (r.h - 4) / 2 + row, 7 - 2 * row, 1),
            if enabled { INK } else { 0x8292a8 },
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Preset(usize),
    Advanced,
    Channel(usize),
    Ok,
    Cancel,
}

struct Layout(Rect);

impl Layout {
    fn new(client: Rect, advanced: bool) -> Self {
        let w = (client.w - 8).clamp(1, 398);
        let h = (client.h - 8).clamp(1, if advanced { 206 } else { 174 });
        Self(Rect::new(
            client.x + (client.w - w) / 2,
            client.y + (client.h - h) / 2,
            w,
            h,
        ))
    }

    fn preset(&self, index: usize) -> Rect {
        let r = self.0;
        let width = (r.w - 126) / COLUMNS as i32;
        Rect::new(
            r.x + 12 + (index % COLUMNS) as i32 * width,
            r.y + 48 + (index / COLUMNS) as i32 * 21,
            width - 5,
            18,
        )
    }

    fn preview(&self, new: bool) -> Rect {
        let r = self.0;
        Rect::new(r.right() - 102, r.y + if new { 99 } else { 49 }, 90, 29)
    }

    fn channel(&self, index: usize) -> Rect {
        let r = self.0;
        let slot = (r.w - 24) / 3;
        Rect::new(r.x + 12 + index as i32 * slot, r.y + 153, slot - 9, 19)
    }

    fn button(&self, target: Target) -> Rect {
        let r = self.0;
        let (x, w) = match target {
            Target::Advanced => (r.x + 12, 108),
            Target::Ok => (r.right() - 154, 67),
            Target::Cancel => (r.right() - 79, 67),
            _ => unreachable!(),
        };
        Rect::new(x, r.bottom() - 29, w, 22)
    }

    fn hit(&self, point: Point, advanced: bool) -> Option<Target> {
        (0..PRESETS.len())
            .map(Target::Preset)
            .chain([Target::Advanced, Target::Ok, Target::Cancel])
            .chain((0..if advanced { 3 } else { 0 }).map(Target::Channel))
            .find(|&target| {
                match target {
                    Target::Preset(index) => self.preset(index),
                    Target::Channel(index) => self.channel(index),
                    _ => self.button(target),
                }
                .contains(point)
            })
    }
}

#[derive(Clone, Copy)]
struct Digits {
    bytes: [u8; 3],
    len: usize,
}

impl Digits {
    fn new(value: u8) -> Self {
        let digits = [
            b'0' + value / 100,
            b'0' + value / 10 % 10,
            b'0' + value % 10,
        ];
        let start = if value >= 100 {
            0
        } else if value >= 10 {
            1
        } else {
            2
        };
        let mut bytes = [0; 3];
        bytes[..3 - start].copy_from_slice(&digits[start..]);
        Self {
            bytes,
            len: 3 - start,
        }
    }

    fn text(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap()
    }

    fn value(&self) -> Option<u8> {
        self.text().parse().ok()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Pending,
    Accepted(u32),
    Cancelled,
}

/// A transient draft. The host retains its original RGB value until acceptance.
pub struct Picker {
    current: u32,
    preview: u32,
    channels: [Digits; 3],
    advanced: bool,
    focus: Target,
    replace_digit: bool,
    pressed: Option<Target>,
    last_preset: Option<(usize, u64)>,
}

impl Picker {
    pub fn new(rgb: u32) -> Self {
        let color = rgb & 0xff_ffff;
        let first = PRESETS
            .iter()
            .position(|&(_, value)| value == color)
            .unwrap_or(0);
        Self {
            current: color,
            preview: color,
            channels: Self::channels(color),
            advanced: false,
            focus: Target::Preset(first),
            replace_digit: true,
            pressed: None,
            last_preset: None,
        }
    }

    fn channels(rgb: u32) -> [Digits; 3] {
        [16, 8, 0].map(|shift| Digits::new((rgb >> shift) as u8))
    }

    fn valid_color(&self) -> Option<u32> {
        let [red, green, blue] = self.channels.map(|channel| channel.value());
        Some(u32::from(red?) << 16 | u32::from(green?) << 8 | u32::from(blue?))
    }

    pub fn reset_pointer(&mut self) {
        self.pressed = None;
        self.last_preset = None;
    }

    fn focus(&mut self, target: Target) {
        self.focus = target;
        self.replace_digit = true;
    }

    fn select(&mut self, index: usize) {
        self.preview = PRESETS[index].1;
        self.channels = Self::channels(self.preview);
    }

    fn activate(&mut self, target: Target) -> Outcome {
        self.focus(target);
        match target {
            Target::Preset(index) => self.select(index),
            Target::Advanced => {
                self.advanced = !self.advanced;
                if !self.advanced && self.valid_color().is_none() {
                    self.channels = Self::channels(self.preview);
                }
            }
            Target::Channel(_) => {}
            Target::Ok => {
                if let Some(color) = self.valid_color() {
                    return Outcome::Accepted(color);
                }
            }
            Target::Cancel => return Outcome::Cancelled,
        }
        Outcome::Pending
    }

    pub fn pointer(&mut self, client: Rect, point: Point, down: bool, now: u64) -> Outcome {
        let hit = Layout::new(client, self.advanced).hit(point, self.advanced);
        if down {
            self.pressed = hit;
            return Outcome::Pending;
        }
        if let Some(target) = self.pressed.take()
            && hit == Some(target)
        {
            let previous = self.last_preset.take();
            let outcome = self.activate(target);
            if let Target::Preset(index) = target {
                if previous.is_some_and(|(prior, tick)| {
                    prior == index && now.saturating_sub(tick) < 450_000_000
                }) {
                    return Outcome::Accepted(self.preview);
                }
                self.last_preset = Some((index, now));
            }
            return outcome;
        }
        self.last_preset = None;
        Outcome::Pending
    }

    pub fn key(&mut self, code: u16, shift: bool, ctrl: bool, locks: u64) -> Outcome {
        self.last_preset = None;
        if code == 1 {
            return Outcome::Cancelled;
        }
        if code == 15 {
            let grid = if let Target::Preset(index) = self.focus {
                index
            } else {
                PRESETS
                    .iter()
                    .position(|&(_, value)| value == self.preview)
                    .unwrap_or(0)
            };
            let order = [
                Target::Preset(grid),
                Target::Advanced,
                Target::Channel(0),
                Target::Channel(1),
                Target::Channel(2),
                Target::Ok,
                Target::Cancel,
            ];
            let at = order.iter().position(|&item| item == self.focus).unwrap();
            for offset in 1..order.len() {
                let next =
                    order[(at + if shift { order.len() - offset } else { offset }) % order.len()];
                if self.advanced || !matches!(next, Target::Channel(_)) {
                    self.focus(next);
                    break;
                }
            }
            return Outcome::Pending;
        }
        if matches!(code, 28 | 96) {
            return self.activate(match self.focus {
                Target::Advanced | Target::Cancel => self.focus,
                _ => Target::Ok,
            });
        }
        if code == 57 && !matches!(self.focus, Target::Channel(_)) {
            return self.activate(self.focus);
        }
        match self.focus {
            Target::Preset(index) if matches!(code, 103 | 105 | 106 | 108) => {
                let next = match code {
                    103 => index.checked_sub(COLUMNS),
                    105 => index.checked_sub(1),
                    106 => Some(index + 1),
                    _ => Some(index + COLUMNS),
                };
                if let Some(next) = next.filter(|&next| next < PRESETS.len()) {
                    self.activate(Target::Preset(next));
                }
            }
            Target::Channel(index) => {
                let digits = &mut self.channels[index];
                if ctrl {
                    if code == 30 {
                        self.replace_digit = true;
                    }
                } else if matches!(code, 14 | 111) {
                    digits.len = if self.replace_digit || code == 111 {
                        0
                    } else {
                        digits.len.saturating_sub(1)
                    };
                    self.replace_digit = false;
                } else if let Some(byte) =
                    printable_with_locks(u64::from(code), shift, locks).filter(u8::is_ascii_digit)
                {
                    if core::mem::take(&mut self.replace_digit) {
                        digits.len = 0;
                    }
                    if digits.len < digits.bytes.len() {
                        digits.bytes[digits.len] = byte;
                        digits.len += 1;
                    }
                }
                if let Some(color) = self.valid_color() {
                    self.preview = color;
                }
            }
            _ => {}
        }
        Outcome::Pending
    }

    pub fn paint(&self, client: Rect, p: &mut impl Painter) -> Result<()> {
        let layout = Layout::new(client, self.advanced);
        let r = layout.0;
        p.fill(r, FACE);
        bevel(p, r, RIM, EDGE);
        p.fill(Rect::new(r.x + 1, r.y + 1, r.w - 2, 24), 0x214881);
        p.label(
            Rect::new(r.x + 10, r.y + 2, r.w - 20, 22),
            "Choose Color",
            16,
            INK,
            false,
        )?;
        p.label(
            Rect::new(r.x + 12, r.y + 29, r.w - 124, 17),
            "Basic colors",
            14,
            MUTED,
            false,
        )?;
        for (index, &(_, color)) in PRESETS.iter().enumerate() {
            let swatch = layout.preset(index);
            let highlighted = self.focus == Target::Preset(index) || color == self.preview;
            p.fill(swatch, if highlighted { FOCUS } else { EDGE });
            chip(p, inset(swatch, if highlighted { 2 } else { 1 }), color);
        }
        for (new, color, title) in [
            (false, self.current, "Current"),
            (true, self.preview, "New"),
        ] {
            let swatch = layout.preview(new);
            p.label(
                Rect::new(swatch.x, swatch.y - 19, swatch.w, 17),
                title,
                14,
                MUTED,
                false,
            )?;
            chip(p, swatch, color);
            if new && !self.advanced {
                p.label(
                    Rect::new(swatch.x, swatch.bottom() + 2, swatch.w, 15),
                    color_name(color),
                    13,
                    INK,
                    false,
                )?;
            }
        }
        if self.advanced {
            for (index, name) in ["Red", "Green", "Blue"].into_iter().enumerate() {
                let input = layout.channel(index);
                let focused = self.focus == Target::Channel(index);
                let invalid = self.channels[index].value().is_none();
                p.label(
                    Rect::new(input.x, input.y - 17, input.w, 16),
                    if invalid {
                        ["Red (0–255)", "Green (0–255)", "Blue (0–255)"][index]
                    } else {
                        name
                    },
                    13,
                    if invalid { 0xffad9a } else { MUTED },
                    false,
                )?;
                p.fill(
                    input,
                    if focused && self.replace_digit {
                        BLUE
                    } else {
                        EDGE
                    },
                );
                bevel(p, input, if focused { FOCUS } else { RIM }, EDGE);
                p.label(inset(input, 2), self.channels[index].text(), 14, INK, true)?;
            }
        }
        for (target, text) in [
            (
                Target::Advanced,
                if self.advanced {
                    "Advanced <<"
                } else {
                    "Advanced >>"
                },
            ),
            (Target::Ok, "OK"),
            (Target::Cancel, "Cancel"),
        ] {
            let button = layout.button(target);
            let enabled = target != Target::Ok || self.valid_color().is_some();
            p.fill(
                button,
                if target == Target::Ok && enabled {
                    BLUE
                } else {
                    FACE
                },
            );
            bevel(
                p,
                button,
                if self.focus == target { FOCUS } else { RIM },
                EDGE,
            );
            p.label(button, text, 14, if enabled { INK } else { MUTED }, true)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_preview_then_commit_and_a_double_click_accepts() {
        let bounds = Rect::new(0, 0, 522, 308);
        let mut picker = Picker::new(0x008080);
        let r = Layout::new(bounds, false).preset(5);
        let at = Point {
            x: r.x + 4,
            y: r.y + 4,
        };
        for now in [1, 2] {
            assert_eq!(picker.pointer(bounds, at, true, now), Outcome::Pending);
            assert_eq!(
                picker.pointer(bounds, at, false, now),
                if now == 1 {
                    Outcome::Pending
                } else {
                    Outcome::Accepted(0x000080)
                }
            );
            assert_eq!(picker.current, 0x008080);
            assert_eq!(picker.preview, 0x000080);
        }
    }

    #[test]
    fn advanced_channels_require_a_byte_and_escape_cancels() {
        let mut picker = Picker::new(0x008080);
        picker.activate(Target::Advanced);
        picker.activate(Target::Channel(0));
        picker.key(14, false, false, 0);
        assert_eq!(picker.key(28, false, false, 0), Outcome::Pending);
        picker.focus(Target::Channel(0));
        for key in [4, 4, 4] {
            picker.key(key, false, false, 0);
        }
        assert_eq!(picker.valid_color(), None);
        assert_eq!(picker.key(1, false, false, 0), Outcome::Cancelled);
    }
}
