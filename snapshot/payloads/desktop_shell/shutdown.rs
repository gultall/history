//! Menu-only confirmation. The secure attention dialog has its own input path.
use crate::{
    desktop_geometry::{Point, Rect},
    desktop_shell::LOG_OUT,
    shell_protocol as wire,
};
use gultall_syscall as p;

pub const OPTIONS: [(&[u8], u64); 4] = [
    (b"Shut Down", p::POWER_SHUTDOWN),
    (b"Restart", p::POWER_REBOOT),
    (b"Log Out", LOG_OUT),
    (b"Lock", wire::MENU_LOCK),
];
pub const OK: usize = 4;
pub const CANCEL: usize = 5;
pub const CLOSE: usize = 6;

pub struct Layout(pub Rect);
impl Layout {
    pub fn new(width: i32, height: i32) -> Self {
        let w = width.min(346);
        Self(Rect::new(
            (width - w) / 2,
            (height - 238).max(0) / 2,
            w,
            238,
        ))
    }
    pub fn control(&self, index: usize) -> Rect {
        let Rect { x, y, w, .. } = self.0;
        match index {
            CLOSE => Rect::new(x + w - 26, y + 4, 21, 19),
            CANCEL => Rect::new(x + w - 98, y + 195, 82, 28),
            OK => Rect::new(x + w - 188, y + 195, 82, 28),
            _ => Rect::new(x + 18, y + 65 + 29 * index as i32, w - 36, 27),
        }
    }
}
#[derive(Default, Clone, Copy)]
pub struct Dialog {
    pub choice: usize,
    pub focus: usize,
    pub pressed: Option<usize>,
}
impl Dialog {
    // Only OK or explicit Enter can dispatch. A click requires a matched release.
    pub fn input(&mut self, layout: Layout, op: u64, a: u64, b: u64) -> Option<usize> {
        let target = match op {
            wire::BUTTON if b as u16 == p::BTN_LEFT => {
                let point: Point = wire::point(a);
                let hit = (0..=CLOSE).find(|&i| layout.control(i).contains(point));
                if b >> 32 & 1 != 0 {
                    self.pressed = hit;
                    return None;
                }
                self.pressed.take().filter(|&i| hit == Some(i))?
            }
            wire::KEY => {
                self.pressed = None;
                match a {
                    1 => CANCEL,
                    28 | 96 if self.focus == CANCEL => CANCEL,
                    28 | 96 => OK,
                    57 => self.focus,
                    15 => {
                        self.focus = match (self.focus, b & 1 != 0) {
                            (OK, false) => CANCEL,
                            (CANCEL, true) => OK,
                            (OK, true) | (CANCEL, false) => self.choice,
                            (_, true) => CANCEL,
                            _ => OK,
                        };
                        return None;
                    }
                    103 | 105 => (self.choice + 3) % 4,
                    108 | 106 => (self.choice + 1) % 4,
                    _ => return None,
                }
            }
            _ => return None,
        };
        match target {
            OK => Some(self.choice),
            CLOSE | CANCEL => Some(CANCEL),
            _ => {
                self.focus = target;
                self.choice = target;
                None
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selection_requires_confirmation() {
        for index in 0..4 {
            let mut d = Dialog::default();
            let mut key = |code| d.input(Layout::new(800, 556), wire::KEY, code, 0);
            for _ in 0..index {
                assert_eq!(key(108), None)
            }
            assert_eq!(key(57), None);
            assert_eq!(key(28), Some(index));
            assert_eq!(key(1), Some(CANCEL));
            assert_eq!(key(15), None);
            assert_eq!(key(15), None);
            assert_eq!(key(28), Some(CANCEL));
        }
    }
}
