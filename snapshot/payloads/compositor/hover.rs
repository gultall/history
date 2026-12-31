//! Noninteractive taskbar overlay. Owned by the compositor scene, checked
//! on motion, panel publication and the shell's ordinary 5 ms poll.
use super::{Point, Rect, Windows};
use crate::shell_protocol as wire;

#[derive(Clone, Copy, Default)]
pub(super) struct Strip {
    pub start: i32,
    pub end: i32,
    pub revision: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Preview {
    pub index: usize,
    id: u64,
    anchor: i32,
}

impl Preview {
    pub fn bounds(self, width: i32, top: i32) -> Rect {
        let w = width.min(296);
        let h = top.min(234);
        Rect::new((self.anchor - w / 2).clamp(0, width - w), top - h, w, h)
    }
}

impl Strip {
    fn hit(self, windows: &Windows, panel: Rect, point: Point) -> Option<Preview> {
        if !(self.start..self.end).contains(&point.x) || !panel.contains(point) {
            return None;
        }
        let count = windows.top_levels().count();
        windows
            .top_levels()
            .enumerate()
            .find_map(|(ordinal, (index, id, _, _))| {
                let button =
                    wire::task_button(self.start, self.end, panel.y, panel.h, count, ordinal);
                button.contains(point).then_some(Preview {
                    index,
                    id,
                    anchor: button.x + button.w / 2,
                })
            })
    }
}

pub(super) struct Hover {
    point: Option<Point>,
    target: Option<Preview>,
    deadline: u64,
    // Allow crossing the narrow gutter between adjacent buttons.
    warm_until: u64,
    pub visible: Option<Preview>,
}

impl Hover {
    pub const fn new() -> Self {
        Self {
            point: None,
            target: None,
            deadline: 0,
            warm_until: 0,
            visible: None,
        }
    }

    pub fn cancel(&mut self) {
        *self = Self::new();
    }

    pub fn remove(&mut self, index: usize) {
        if self.target.is_some_and(|p| p.index == index) {
            self.cancel();
        }
    }

    pub fn motion(&mut self, windows: &Windows, strip: Strip, panel: Rect, point: Point, now: u64) {
        if !panel.contains(point) || !(strip.start..strip.end).contains(&point.x) {
            self.cancel();
            return;
        }
        self.point = Some(point);
        self.refresh(windows, strip, panel, now);
    }

    pub fn refresh(&mut self, windows: &Windows, strip: Strip, panel: Rect, now: u64) {
        let Some(point) = self.point else {
            return;
        };
        // Never map an ordinal painted for an earlier window set onto a
        // different slot. The next shell frame retries against its snapshot.
        let target = if strip.revision == windows.revision {
            strip.hit(windows, panel, point)
        } else {
            None
        };
        self.set(target, now);
    }

    fn set(&mut self, target: Option<Preview>, now: u64) {
        if self.target == target {
            return;
        }
        if self.visible.take().is_some() {
            self.warm_until = now.saturating_add(120_000_000);
        }
        self.target = target;
        let delay = if now < self.warm_until {
            100_000_000
        } else {
            500_000_000
        };
        self.deadline = now.saturating_add(delay);
    }

    pub fn poll(&mut self, now: u64) -> bool {
        if self.target.is_some() && self.visible.is_none() && now >= self.deadline {
            self.visible = self.target;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Title,
        paint::{Canvas, ChromeFont},
        window::Snapshot,
    };

    #[test]
    fn dwell_handoff_clamping_and_retirement() {
        let mut hover = Hover::new();
        let left = Preview {
            index: 0,
            id: 17,
            anchor: 90,
        };
        let right = Preview {
            index: 1,
            id: 18,
            anchor: 790,
        };
        assert_eq!(left.bounds(800, 556).x, 0);
        assert_eq!(right.bounds(800, 556).right(), 800);
        assert_eq!(right.bounds(230, 110), Rect::new(0, 0, 230, 110));
        hover.set(Some(left), 0);
        hover.set(Some(left), 250_000_000);
        assert!(!hover.poll(499_999_999));
        assert!(hover.poll(500_000_000));
        assert_eq!(hover.visible, Some(left));
        hover.set(None, 510_000_000);
        assert_eq!(hover.visible, None);
        hover.set(Some(right), 520_000_000);
        assert!(!hover.poll(619_999_999));
        assert!(hover.poll(620_000_000));
        assert_eq!(hover.visible, Some(right));
        hover.remove(1);
        assert_eq!(hover.visible, None);
        hover.set(Some(left), 700_000_000);
        hover.remove(0);
        assert!(!hover.poll(2_000_000_000));
        hover.set(Some(left), 3_000_000_000);
        hover.cancel();
        assert!(!hover.poll(4_000_000_000));
    }

    #[test]
    fn minimized_unpainted_window_has_a_full_label_without_restoring() {
        let mut windows = Windows::new();
        windows.reserve(2).unwrap();
        let point = Point { x: 180, y: 580 };
        windows.display(800, 600, point);
        for i in 0..2 {
            windows.add_slot();
            let title = Title::new(b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ").unwrap();
            windows.create(i, title, 248, 148);
        }
        let id = windows.top_levels().next().unwrap().1;
        windows.shell_action(id, wire::MINIMIZE).unwrap();
        let strip = Strip {
            start: 118,
            end: 414,
            revision: windows.revision,
        };
        let panel = Rect::new(0, 556, 800, 44);
        let mut hover = Hover::new();
        hover.motion(&windows, strip, panel, point, 0);
        assert!(hover.poll(500_000_000));
        let preview = hover.visible.unwrap();
        assert_eq!(preview.id, id);
        let mut view = Snapshot::new();
        view.reserve(2).unwrap();
        windows.snapshot_into(&mut view);
        assert_eq!(view.active, Some(1));
        assert_eq!(view.visible().count(), 1);
        let mut pixels = vec![0; 800 * 600];
        let mut font = ChromeFont::bitmap();
        let mut canvas = Canvas::new(
            &mut pixels,
            800,
            600,
            556,
            0,
            &mut font,
            Rect::new(0, 0, 800, 600),
        );
        canvas.task_preview(preview, &view, &[None, None], &[None, None]);
        let card = preview.bounds(800, 556);
        let painted = |x, y| pixels[(y * 800 + x) as usize] != 0x343840;
        // Fallback outline and final glyph in each row of a maximum title.
        assert!(painted(card.x + 11, 526));
        for y in [518, 534] {
            assert!(
                (y..y + 14).any(|row| (0..12).any(|x| painted(card.x + 38 + 17 * 12 + x, row)))
            );
        }
        hover.motion(
            &windows,
            strip,
            panel,
            Point { x: 180, y: 551 },
            600_000_000,
        );
        assert_eq!(hover.visible, None);
        windows.remove(0);
        hover.motion(&windows, strip, panel, point, 700_000_000);
        assert!(!hover.poll(1_300_000_000));
    }
}
