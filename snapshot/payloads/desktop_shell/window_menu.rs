//! Context menu for one stable top-level ID. Re-evaluate the commands
//! against the latest snapshot at paint, press and activation time.
use super::{Rect, TopLevel, p, paint, wire};

const ROW: i32 = 26;
const RULE: i32 = 7;
const INSET: i32 = 5;
const LABELS: [&[u8]; 4] = [b"Restore", b"Minimize", b"Maximize", b"Close"];

#[derive(Clone, Copy)]
pub(super) struct Menu {
    pub id: u64,
    pub revision: u64,
    count: usize,
    width: i32,
    anchor: i32,
    selected: Option<usize>,
    pressed: Option<Choice>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Choice {
    Dismiss,
    Application(u64),
    Window(u64),
}

impl Menu {
    pub fn new(task: &TopLevel, anchor: i32) -> Self {
        Self {
            id: task.id,
            revision: task.task_actions.revision,
            count: task.task_actions.actions.items().len(),
            width: task
                .task_actions
                .actions
                .items()
                .map(|item| 32 + item.label.text().len() as i32 * 14)
                .max()
                .unwrap_or(0)
                .max(180),
            anchor,
            selected: None,
            pressed: None,
        }
    }

    pub fn matches(self, task: &TopLevel) -> bool {
        self.id == task.id && self.revision == task.task_actions.revision
    }

    fn rules(self) -> i32 {
        RULE * (1 + i32::from(self.count > 0))
    }

    fn panel(self, width: i32, top: i32) -> Rect {
        let w = width.min(self.width);
        let h = top.min((LABELS.len() + self.count) as i32 * ROW + self.rules() + INSET * 2);
        Rect::new(self.anchor.clamp(0, width - w), top - h, w, h)
    }

    fn row(self, panel: Rect, index: usize) -> Rect {
        let h = ((panel.h - INSET * 2 - self.rules()) / (LABELS.len() + self.count) as i32).max(0);
        let y = panel.y
            + INSET
            + index as i32 * h
            + RULE
                * (i32::from(self.count > 0 && index >= self.count)
                    + i32::from(index == self.count + 3));
        Rect::new(panel.x + INSET, y, panel.w - INSET * 2, h)
    }

    fn choice(task: &TopLevel, index: usize) -> Option<Choice> {
        let mut items = task.task_actions.actions.items();
        let index = match index.checked_sub(items.len()) {
            Some(index) => index,
            None => return Some(Choice::Application(items.nth(index)?.id)),
        };
        let minimized = task.state & 1 != 0;
        let maximized = task.state & wire::MAXIMIZED != 0;
        Some(Choice::Window(match index {
            0 if minimized => wire::RESTORE,
            0 if maximized => wire::UNMAXIMIZE,
            1 if !minimized => wire::MINIMIZE,
            2 if minimized || !maximized => wire::MAXIMIZE,
            3 => wire::ACTIVATE_AND_CLOSE,
            _ => return None,
        }))
    }

    pub fn cancel_pointer(&mut self) {
        self.pressed = None;
    }

    pub fn input(
        &mut self,
        task: &TopLevel,
        width: i32,
        top: i32,
        op: u64,
        a: u64,
        b: u64,
    ) -> Option<Choice> {
        if !self.matches(task) {
            return Some(Choice::Dismiss);
        }
        let layout = *self;
        let panel = layout.panel(width, top);
        let point = wire::point(a);
        let enabled =
            || (0..LABELS.len() + layout.count).filter(|&i| Self::choice(task, i).is_some());
        let hit = || enabled().find(|&i| layout.row(panel, i).contains(point));
        match op {
            wire::MOTION => self.selected = hit(),
            wire::BUTTON if b >> 32 & 1 != 0 && !panel.contains(point) => {
                return Some(Choice::Dismiss);
            }
            wire::BUTTON if b as u16 == p::BTN_LEFT => {
                self.selected = hit();
                let choice = self.selected.and_then(|i| Self::choice(task, i));
                if b >> 32 & 1 != 0 {
                    self.pressed = choice;
                } else {
                    let pressed = self.pressed.take();
                    return choice.filter(|_| pressed == choice);
                }
            }
            wire::KEY => match a {
                1 => return Some(Choice::Dismiss),
                28 => return Self::choice(task, self.selected?),
                103 => {
                    self.selected = enabled()
                        .rev()
                        .find(|&i| self.selected.is_none_or(|s| i < s))
                        .or_else(|| enabled().next_back())
                }
                108 | 15 => {
                    self.selected = enabled()
                        .find(|&i| self.selected.is_none_or(|s| i > s))
                        .or_else(|| enabled().next())
                }
                _ => {}
            },
            wire::TOGGLE_MENU => return Some(Choice::Dismiss),
            _ => {}
        }
        None
    }

    pub fn paint(self, task: &TopLevel, width: i32, top: i32, canvas: &mut paint::Canvas) {
        let panel = self.panel(width, top);
        canvas.menu_panel(panel, top);
        let app_labels = task
            .task_actions
            .actions
            .items()
            .map(|item| item.label.text());
        for (index, label) in app_labels.chain(LABELS).enumerate() {
            let row = self.row(panel, index);
            if (self.count > 0 && index == self.count) || index == self.count + 3 {
                canvas.menu_rule(row, RULE);
            }
            canvas.window_command(
                row,
                label,
                Self::choice(task, index).is_some(),
                self.selected == Some(index),
            );
        }
    }
}

#[cfg(test)]
#[test]
fn menu_observes_state_and_requires_matching_enabled_commands() {
    use crate::desktop_geometry::Title;
    let mut task = TopLevel {
        task_actions: Default::default(),
        id: 31,
        title: Title::new(b"Editor").unwrap(),
        state: 0,
        icon: None,
    };
    let mut menu = Menu::new(&task, 790);
    let panel = menu.panel(800, 556);
    assert_eq!(panel.right(), 800);
    let layout = menu;
    let row = |i| wire::pair(panel.x + 24, layout.row(panel, i).y + 8);
    let press = u64::from(p::BTN_LEFT) | (1 << 32);
    let release = u64::from(p::BTN_LEFT);
    let mut event = |task: &TopLevel, op, a, b| menu.input(task, 800, 556, op, a, b);
    assert_eq!(event(&task, wire::BUTTON, row(0), press), None);
    assert_eq!(event(&task, wire::BUTTON, row(0), release), None);
    event(&task, wire::KEY, 108, 0);
    assert_eq!(
        event(&task, wire::KEY, 28, 0),
        Some(Choice::Window(wire::MINIMIZE))
    );
    task.state = wire::MAXIMIZED;
    assert_eq!(Menu::choice(&task, 2), None);
    event(&task, wire::BUTTON, row(0), press);
    task.state |= 1;
    assert_eq!(event(&task, wire::BUTTON, row(0), release), None);
    assert_eq!(Menu::choice(&task, 1), None);
    event(&task, wire::BUTTON, row(0), press);
    assert_eq!(
        event(&task, wire::BUTTON, row(0), release),
        Some(Choice::Window(wire::RESTORE))
    );
    assert_eq!(event(&task, wire::KEY, 1, 0), Some(Choice::Dismiss));
    assert_eq!(event(&task, wire::BUTTON, 0, press), Some(Choice::Dismiss));
}

#[test]
fn actions_precede_standard_rows_and_replacement_cancels_a_press() {
    use crate::desktop_geometry::Title;
    let mut task = TopLevel {
        task_actions: Default::default(),
        id: 13,
        title: Title::new(b"Editor").unwrap(),
        state: 1,
        icon: None,
    };
    let standard = Menu::new(&task, 0);
    for (id, label) in [(4, b"Test".as_slice()), (8, b"More"), (9, b"Last")] {
        task.task_actions.actions.add(id, label).unwrap();
    }
    task.task_actions.revision = 1;
    let mut menu = Menu::new(&task, 0);
    let panel = menu.panel(800, 556);
    assert_eq!(panel.h - standard.panel(800, 556).h, 3 * ROW + RULE);
    assert_eq!(
        menu.row(panel, 3).y,
        standard.row(standard.panel(800, 556), 0).y
    );
    assert_eq!(Menu::choice(&task, 3), Some(Choice::Window(wire::RESTORE)));
    assert_eq!(
        Menu::choice(&task, 6),
        Some(Choice::Window(wire::ACTIVATE_AND_CLOSE))
    );
    menu.input(&task, 800, 556, wire::KEY, 108, 0);
    assert_eq!(
        menu.input(&task, 800, 556, wire::KEY, 28, 0),
        Some(Choice::Application(4))
    );
    let point = wire::pair(30, menu.row(panel, 1).y + 6);
    let release = u64::from(p::BTN_LEFT);
    let press = release | 1 << 32;
    assert_eq!(
        menu.input(&task, 800, 556, wire::BUTTON, point, press),
        None
    );
    assert_eq!(
        menu.input(&task, 800, 556, wire::BUTTON, point, release),
        Some(Choice::Application(8))
    );
    menu.input(&task, 800, 556, wire::BUTTON, point, press);
    task.task_actions.revision = 2;
    assert_eq!(
        menu.input(&task, 800, 556, wire::BUTTON, point, release),
        Some(Choice::Dismiss)
    );
}
