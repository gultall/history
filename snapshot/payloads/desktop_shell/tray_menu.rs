//! Current shell-owned context menu for an immutable tray registration.

use crate::{
    desktop_geometry::{Point, Rect},
    tray_wire::Registration,
};

const ROW: i32 = 24;
const INSET: i32 = 4;

#[derive(Clone, Copy)]
pub(super) struct Menu {
    pub id: u64,
    pub revision: u64,
    anchor: i32,
    selected: Option<usize>,
    pressed: Option<usize>,
}

impl Menu {
    pub fn new(entry: &Registration, anchor: i32) -> Self {
        Self {
            id: entry.id,
            revision: entry.revision,
            anchor,
            selected: None,
            pressed: None,
        }
    }

    pub fn panel(self, width: i32, top: i32, count: usize) -> Rect {
        let w = width.min(240);
        let h = top.min(count as i32 * ROW + INSET * 2);
        Rect::new(self.anchor.clamp(0, width - w), top - h, w, h)
    }

    pub fn row(panel: Rect, count: usize, index: usize) -> Rect {
        let h = ((panel.h - INSET * 2) / count as i32).clamp(0, ROW);
        Rect::new(
            panel.x + INSET,
            panel.y + INSET + index as i32 * h,
            panel.w - INSET * 2,
            h,
        )
    }

    pub fn selected(self) -> Option<usize> {
        self.selected
    }

    fn hit(self, entry: &Registration, width: i32, top: i32, point: Point) -> Option<usize> {
        let count = entry.icon.items().len();
        let panel = self.panel(width, top, count);
        entry.icon.items().enumerate().find_map(|(index, item)| {
            (item.enabled && Self::row(panel, count, index).contains(point)).then_some(index)
        })
    }

    pub fn cancel_pointer(&mut self) {
        self.pressed = None;
    }

    pub fn motion(&mut self, entry: &Registration, width: i32, top: i32, point: Point) {
        self.selected = self.hit(entry, width, top, point);
    }

    pub fn button(
        &mut self,
        entry: &Registration,
        width: i32,
        top: i32,
        point: Point,
        down: bool,
    ) -> Option<u64> {
        let hit = self.hit(entry, width, top, point);
        if down {
            self.pressed = hit;
            self.selected = hit;
            None
        } else {
            let pressed = self.pressed.take();
            hit.filter(|index| pressed == Some(*index))
                .and_then(|index| entry.icon.items().nth(index))
                .map(|item| item.action)
        }
    }

    pub fn key(&mut self, entry: &Registration, code: u16) -> Option<u64> {
        let items = || {
            entry
                .icon
                .items()
                .enumerate()
                .filter(|(_, item)| item.enabled)
        };
        match code {
            28 => {
                return entry
                    .icon
                    .items()
                    .nth(self.selected?)
                    .map(|item| item.action);
            }
            103 => {
                self.selected = items()
                    .filter(|(i, _)| self.selected.is_none_or(|j| *i < j))
                    .last()
                    .or_else(|| items().last())
                    .map(|(i, _)| i);
            }
            108 | 15 => {
                self.selected = items()
                    .find(|(i, _)| self.selected.is_none_or(|j| *i > j))
                    .or_else(|| items().next())
                    .map(|(i, _)| i);
            }
            _ => {}
        }
        None
    }
}

#[cfg(test)]
#[test]
fn menu_skips_disabled_actions_and_requires_a_matching_pointer_release() {
    use crate::{desktop_geometry::Title, tray_wire};
    let mut icon = tray_wire::Icon::new([0; tray_wire::PIXELS]);
    for (action, enabled) in [(1, false), (2, true), (3, true)] {
        icon.add(tray_wire::Item {
            icon: crate::desktop::menu_icon::MenuIcon::Generic,
            action,
            enabled,
            label: Title::new(b"Action").unwrap(),
        })
        .unwrap();
    }
    let entry = Registration {
        id: 1,
        revision: 1,
        icon,
    };
    let mut menu = Menu::new(&entry, 500);
    menu.key(&entry, 108);
    assert_eq!(menu.key(&entry, 28), Some(2));
    menu.key(&entry, 103);
    assert_eq!(menu.key(&entry, 28), Some(3));
    let p = menu.panel(800, 556, 3);
    let row = Menu::row(p, 3, 1);
    let enabled = Point {
        x: row.x + 10,
        y: row.y + 10,
    };
    assert_eq!(menu.button(&entry, 800, 556, enabled, true), None);
    assert_eq!(
        menu.button(&entry, 800, 556, Point { x: 0, y: 0 }, false),
        None
    );
    assert_eq!(menu.button(&entry, 800, 556, enabled, false), None);
    assert_eq!(menu.button(&entry, 800, 556, enabled, true), None);
    assert_eq!(menu.button(&entry, 800, 556, enabled, false), Some(2));
}
