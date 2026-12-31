//! The signed-in desktop's local actions dialog. Input stays with the modal
//! until it closes or hands off to the lock screen.

use crate::desktop_geometry::{Point, Rect};

pub(super) const LABELS: [&[u8]; 5] = [
    b"Lock computer",
    b"Log out",
    b"Shut down",
    b"Restart",
    b"Cancel",
];
pub(super) const CANCEL: usize = LABELS.len() - 1;

/// Carries artwork coordinates from the mockup into the current display mode.
/// Painting and hit testing use the same scaled edges.
pub(super) struct Layout {
    pub panel: Rect,
    scale: i32,
}

impl Layout {
    pub const WIDTH: usize = 387;
    pub const HEIGHT: usize = 298;

    pub fn new(width: i32, height: i32) -> Self {
        let scale = (width * 100 / 600).min(height * 100 / 350).clamp(1, 200);
        let w = Self::WIDTH as i32 * scale / 100;
        let h = Self::HEIGHT as i32 * scale / 100;
        Self {
            panel: Rect::new((width - w) / 2, (height - h) / 2, w, h),
            scale,
        }
    }

    pub fn px(&self, value: i32) -> i32 {
        value * self.scale / 100
    }

    pub fn rect(&self, x: i32, y: i32, width: i32, height: i32) -> Rect {
        let (x, y) = (x - 108, y - 31);
        let (left, top) = (self.px(x), self.px(y));
        Rect::new(
            self.panel.x + left,
            self.panel.y + top,
            self.px(x + width) - left,
            self.px(y + height) - top,
        )
    }

    pub fn button(&self, index: usize) -> Rect {
        if index == CANCEL {
            self.rect(359, 270, 110, 34)
        } else {
            self.rect(
                129 + 175 * (index % 2) as i32,
                140 + 55 * (index / 2) as i32,
                165,
                43,
            )
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Dialog {
    pub selected: usize,
    pressed: Option<usize>,
}

impl Dialog {
    pub const fn new() -> Self {
        Self {
            selected: 0,
            pressed: None,
        }
    }

    pub fn cancel_pointer(&mut self) {
        self.pressed = None;
    }

    pub fn activate_pointer(&mut self, layout: &Layout, point: Point, down: bool) -> Option<usize> {
        let target = (0..LABELS.len()).find(|&i| layout.button(i).contains(point));
        if down {
            self.pressed = target;
            if let Some(index) = target {
                self.selected = index;
            }
            None
        } else {
            self.pressed.take().filter(|&index| Some(index) == target)
        }
    }

    pub fn key(&mut self, code: u16, shift: bool) -> Option<usize> {
        let count = LABELS.len();
        match code {
            1 => return Some(CANCEL),
            28 | 57 | 96 => return Some(self.selected),
            15 if shift => self.selected = (self.selected + count - 1) % count,
            15 => self.selected = (self.selected + 1) % count,
            105 if self.selected < CANCEL => self.selected &= !1,
            106 if self.selected < CANCEL => self.selected |= 1,
            108 => {
                self.selected = match self.selected {
                    0 | 1 => self.selected + 2,
                    2 | 3 => CANCEL,
                    _ => self.selected,
                }
            }
            103 => {
                self.selected = match self.selected {
                    2 | 3 => self.selected - 2,
                    CANCEL => 3,
                    _ => self.selected,
                }
            }
            _ => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrow_keys_follow_the_two_column_layout() {
        let mut dialog = Dialog::new();
        for (key, selection) in [
            (105, 0),
            (106, 1),
            (108, 3),
            (108, CANCEL),
            (103, 3),
            (105, 2),
        ] {
            assert_eq!(dialog.key(key, false), None);
            assert_eq!(dialog.selected, selection);
        }
        assert_eq!(dialog.key(28, false), Some(2));
    }
}
