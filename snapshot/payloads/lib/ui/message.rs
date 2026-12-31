use crate::{
    Buttons, Choice, Icon, Input, Result,
    desktop::PixelRect,
    desktop::{WINDOW_BUTTON, WINDOW_CLOSE, WINDOW_CONFIGURE, WINDOW_KEY, WINDOW_RESET},
    dialog_paint::{INK, Paint, contains, point, rect},
    style,
};
use gultall_syscall as p;
use gultall_text::Font;

impl Choice {
    fn label(self, custom: &str) -> &str {
        match self {
            Self::Ok => "OK",
            Self::Cancel => "Cancel",
            Self::Yes => "Yes",
            Self::No => "No",
            Self::Discard => "Discard",
            Self::Save => "Save",
            Self::Custom => custom,
        }
    }
}

/// An owner-modal message with a caller-selected initial default. Escape
/// and title-bar Close always dismiss.
pub struct Message<'a> {
    title: &'a str,
    lines: [&'a str; 8],
    line_count: usize,
    icon: Icon,
    buttons: &'static [Choice],
    custom: &'a str,
    default: usize,
    pressed: Option<Choice>,
}

impl<'a> Message<'a> {
    /// Returns EINVAL for an invalid default, a title beyond the desktop
    /// protocol limit, more than eight lines, or a blank or multi-line
    /// custom button caption.
    pub fn new(
        title: &'a str,
        lines: &[&'a str],
        icon: Icon,
        buttons: Buttons<'a>,
        default: Choice,
    ) -> Result<Self> {
        if title.len() > crate::desktop::WINDOW_TITLE_MAX || lines.len() > 8 {
            return Err(-22);
        }
        let custom = match buttons {
            Buttons::CustomCancel(label) => {
                if label.trim().is_empty() || label.chars().any(char::is_control) {
                    return Err(-22);
                }
                label
            }
            _ => "",
        };
        let buttons: &[_] = match buttons {
            Buttons::Ok => &[Choice::Ok],
            Buttons::OkCancel => &[Choice::Ok, Choice::Cancel],
            Buttons::YesNo => &[Choice::Yes, Choice::No],
            Buttons::DiscardCancel => &[Choice::Discard, Choice::Cancel],
            Buttons::SaveDiscardCancel => &[Choice::Save, Choice::Discard, Choice::Cancel],
            Buttons::CustomCancel(_) => &[Choice::Custom, Choice::Cancel],
        };
        let mut stored = [""; 8];
        stored[..lines.len()].copy_from_slice(lines);
        Ok(Self {
            title,
            lines: stored,
            line_count: lines.len(),
            icon,
            buttons,
            custom,
            default: buttons
                .iter()
                .position(|&choice| choice == default)
                .ok_or(-22)?,
            pressed: None,
        })
    }

    pub(super) fn caption(&self) -> &str {
        self.title
    }

    pub fn title(&self) -> &[u8] {
        self.title.as_bytes()
    }

    pub fn size(&self) -> (usize, usize) {
        (448, 90 + self.line_count * 22)
    }

    fn button_rect(&self, area: PixelRect, index: usize) -> PixelRect {
        let gap = 10;
        let width = (area
            .width
            .saturating_sub(20 + gap * (self.buttons.len() - 1))
            / self.buttons.len())
        .min(if self.custom.is_empty() { 94 } else { 200 });
        let group = (width + gap) * self.buttons.len() - gap;
        rect(
            area.x + area.width.saturating_sub(group) / 2 + index * (width + gap),
            area.y + area.height.saturating_sub(38),
            width,
            27,
        )
    }

    pub fn draw(&self, pixels: &mut [u32], size: (usize, usize), font: &mut Font) -> Result<()> {
        if size.0.checked_mul(size.1) != Some(pixels.len()) {
            return Err(-22);
        }
        let mut paint = Paint { pixels, size, font };
        paint.pixels.fill(style::BACK);
        self.paint(&mut paint, rect(0, 0, size.0, size.1))
    }

    pub(super) fn paint(&self, paint: &mut Paint<'_>, area: PixelRect) -> Result<()> {
        let at = |x, y, w, h| rect(area.x + x, area.y + y, w, h);
        style::message_icon(paint, area.x + 18, area.y + 14, self.icon)?;
        for (i, line) in self.lines[..self.line_count].iter().enumerate() {
            paint.text(
                at(66, 12 + i * 20, area.width.saturating_sub(81), 20),
                line,
                INK,
            )?;
        }
        for (index, choice) in self.buttons.iter().enumerate() {
            let r = self.button_rect(area, index);
            style::button(
                paint,
                r,
                choice.label(self.custom),
                index == 0,
                self.default == index,
                true,
            )?;
        }
        Ok(())
    }

    pub fn event(&mut self, size: (usize, usize), op: u64, a: u64, b: u64) -> Input<Choice> {
        self.event_in(rect(0, 0, size.0, size.1), op, a, b)
    }

    pub(super) fn event_in(&mut self, area: PixelRect, op: u64, a: u64, b: u64) -> Input<Choice> {
        match op {
            WINDOW_CLOSE => return Input::Dismiss,
            WINDOW_RESET | WINDOW_CONFIGURE => self.pressed = None,
            WINDOW_KEY if b == 1 => match a {
                1 => return Input::Dismiss,
                28 | 96 => return Input::Select(self.buttons[self.default]),
                15 | 106 => self.default = (self.default + 1) % self.buttons.len(),
                105 => self.default = (self.default + self.buttons.len() - 1) % self.buttons.len(),
                32 if self.buttons.contains(&Choice::Discard) => {
                    return Input::Select(Choice::Discard);
                }
                _ => {}
            },
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) => {
                let hit = point(a).and_then(|(x, y)| {
                    self.buttons
                        .iter()
                        .copied()
                        .enumerate()
                        .find_map(|(i, choice)| {
                            contains(self.button_rect(area, i), x, y).then_some(choice)
                        })
                });
                if b >> 32 == 1 {
                    self.pressed = hit;
                } else if let Some(pressed) = self.pressed.take()
                    && hit == Some(pressed)
                {
                    return Input::Select(pressed);
                }
            }
            _ => {}
        }
        Input::Stay
    }
}

#[cfg(test)]
#[test]
fn dismissal_does_not_activate_destructive_default() {
    let mut message = Message::new(
        "Paint",
        &[],
        Icon::Question,
        Buttons::DiscardCancel,
        Choice::Discard,
    )
    .unwrap();
    assert!(matches!(
        message.event(message.size(), WINDOW_KEY, 1, 1),
        Input::Dismiss
    ));
    assert!(matches!(
        message.event(message.size(), WINDOW_CLOSE, 0, 0),
        Input::Dismiss
    ));
    assert!(matches!(
        message.event(message.size(), WINDOW_KEY, 28, 1),
        Input::Select(Choice::Discard)
    ));
}

#[cfg(test)]
#[test]
fn custom_caption_does_not_select_a_standard_action() {
    let make = |label, default| {
        Message::new(
            "Confirm",
            &[],
            Icon::Question,
            Buttons::CustomCancel(label),
            default,
        )
    };
    for label in ["", "  ", "A\nB"] {
        assert!(make(label, Choice::Custom).is_err());
    }
    assert!(make("Save", Choice::Save).is_err());
    let mut message = make("Save", Choice::Cancel).unwrap();
    let size = message.size();
    assert!(matches!(
        message.event(size, WINDOW_KEY, 28, 1),
        Input::Select(Choice::Cancel)
    ));
    message.event(size, WINDOW_KEY, 15, 1);
    assert!(matches!(
        message.event(size, WINDOW_KEY, 28, 1),
        Input::Select(Choice::Custom)
    ));
    assert!(matches!(
        message.event(size, WINDOW_CLOSE, 0, 0),
        Input::Dismiss
    ));
}
