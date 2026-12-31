use crate::{
    desktop_geometry::{Point, Rect},
    local_clock::Local,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Previous,
    Next,
    Settings,
    Close,
}

impl Action {
    const ALL: [Self; 4] = [Self::Previous, Self::Next, Self::Settings, Self::Close];
}

#[derive(Clone, Copy)]
pub(super) struct Flyout {
    pub year: u32,
    pub month: u32,
    pub focus: usize,
    pressed: Option<Action>,
}

impl Flyout {
    pub fn new(clock: Option<Local>) -> Self {
        Self {
            year: clock.map_or(2007, |value| value.year),
            month: clock.map_or(1, |value| value.month),
            focus: 2,
            pressed: None,
        }
    }

    pub fn layout(width: i32, top: i32) -> Rect {
        let width_fit = width.min(398);
        let height_fit = top.min(246);
        Rect::new(width - width_fit, top - height_fit, width_fit, height_fit)
    }

    pub fn control(panel: Rect, action: Action) -> Rect {
        match action {
            Action::Previous => Rect::new(panel.x + 11, panel.y + 40, 26, 24),
            Action::Next => Rect::new(panel.x + 181, panel.y + 40, 26, 24),
            Action::Settings => Rect::new(panel.x + 11, panel.bottom() - 30, panel.w - 22, 26),
            Action::Close => Rect::new(panel.right() - 30, panel.y + 4, 24, 21),
        }
    }

    fn navigate(&mut self, action: Action) -> Option<Action> {
        match action {
            Action::Previous | Action::Next => {
                let current = self.year * 12 + self.month - 1;
                let next = if action == Action::Next {
                    current + 1
                } else {
                    current - 1
                };
                let next = next.clamp(2007 * 12, 2099 * 12 + 11);
                self.year = next / 12;
                self.month = next % 12 + 1;
                None
            }
            other => Some(other),
        }
    }

    pub fn key(&mut self, code: u64, shift: bool) -> Option<Action> {
        match code {
            1 => Some(Action::Close),
            28 | 57 => self.navigate(Action::ALL[self.focus]),
            105 => self.navigate(Action::Previous),
            106 => self.navigate(Action::Next),
            15 => {
                self.focus = (self.focus + if shift { 3 } else { 1 }) % 4;
                None
            }
            _ => None,
        }
    }

    pub fn cancel_pointer(&mut self) {
        self.pressed = None;
    }

    pub fn button(&mut self, panel: Rect, point: Point, down: bool) -> Option<Action> {
        if !panel.contains(point) && down {
            return Some(Action::Close);
        }
        let hit = Action::ALL
            .into_iter()
            .position(|action| Self::control(panel, action).contains(point));
        if down {
            self.pressed = hit.map(|index| {
                self.focus = index;
                Action::ALL[index]
            });
            None
        } else {
            let pressed = self.pressed.take();
            let action = hit.map(|index| Action::ALL[index])?;
            if pressed == Some(action) {
                self.navigate(action)
            } else {
                None
            }
        }
    }

    pub fn focused(self, action: Action) -> bool {
        Action::ALL[self.focus] == action
    }
}
