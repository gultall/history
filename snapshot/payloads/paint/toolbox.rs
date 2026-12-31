use super::{BAR, CANVAS_MARGIN, CANVAS_Y, INK, Paint};
use crate::{Result, app_menu::fill, canvas};
use gultall_text::{Font, Surface};

const SELECT: u32 = 0x00346aa7;
const PANEL: u32 = 0x00212732;
const EDGE: u32 = 0x00545d6c;
pub(super) const WIDTHS: [i32; 7] = [1, 3, 5, 7, 9, 13, 19];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tool {
    Brush,
    Eraser,
    Circle,
    Rectangle,
    Text,
    Select,
    Fill,
}

impl Tool {
    fn name(self) -> &'static str {
        match self {
            Self::Brush => "Brush",
            Self::Eraser => "Eraser",
            Self::Circle => "Circle",
            Self::Rectangle => "Rectangle",
            Self::Text => "Text",
            Self::Fill => "Fill",
            Self::Select => "Select Rectangle",
        }
    }
}

const TOOLS: [Tool; 6] = [
    Tool::Brush,
    Tool::Eraser,
    Tool::Circle,
    Tool::Rectangle,
    Tool::Text,
    Tool::Select,
];

#[derive(Clone, Copy)]
pub(super) enum Control {
    Tool(Tool),
    Previous,
    Next,
    Font,
}

#[derive(Clone, Copy)]
pub(super) struct BoxRect(pub usize, pub usize, pub usize, pub usize);

impl BoxRect {
    pub(super) fn contains(self, (x, y): (usize, usize)) -> bool {
        (self.0..self.0 + self.2).contains(&x) && (self.1..self.1 + self.3).contains(&y)
    }

    pub(super) fn fill(self, pixels: &mut [u32], width: usize, tint: u32) {
        fill(pixels, width, (self.0, self.1, self.2, self.3), tint);
    }
}

pub(super) fn left(width: usize) -> usize {
    width - 112.min(width / 2)
}

fn controls(width: usize, text: bool) -> [(BoxRect, Control); 10] {
    let left = left(width) + 4;
    let inner = width.saturating_sub(left + CANVAS_MARGIN);
    let tile = (inner / 2).saturating_sub(3);
    let button = 20.min(inner / 3);
    let item = |i: usize| {
        BoxRect(
            left + i % 2 * (tile + 6),
            CANVAS_Y + 6 + i / 2 * 30,
            tile,
            25,
        )
    };
    let y = CANVAS_Y + if text { 177 } else { 149 };
    let [a, b, c, d, e, f] = TOOLS;
    [
        (item(0), Control::Tool(a)),
        (item(1), Control::Tool(b)),
        (item(2), Control::Tool(c)),
        (item(3), Control::Tool(d)),
        (item(4), Control::Tool(e)),
        (item(5), Control::Tool(f)),
        (item(6), Control::Tool(Tool::Fill)),
        (BoxRect(left, y, button, 23), Control::Previous),
        (BoxRect(left + inner - button, y, button, 23), Control::Next),
        (
            BoxRect(left, CANVAS_Y + 149, if text { inner } else { 0 }, 23),
            Control::Font,
        ),
    ]
}

pub(super) fn hit(width: usize, tool: Tool, at: (usize, usize)) -> Option<Control> {
    controls(width, tool == Tool::Text)
        .into_iter()
        .find_map(|(rect, action)| rect.contains(at).then_some(action))
}

fn icon(tool: Tool, mut plot: impl FnMut(canvas::Point)) {
    match tool {
        Tool::Fill => {
            for i in 0..8 {
                for x in -i..=i {
                    plot((x, i - 6));
                }
                plot((i, 1 + 7 - i));
                plot((-i, 1 + 7 - i));
            }
            plot((9, 4));
            plot((9, 5));
            plot((9, 6));
        }
        Tool::Brush => {
            canvas::line((-5, 3), (6, -7), &mut plot);
            canvas::line((-4, 4), (7, -6), &mut plot);
            for y in 1..=7 {
                for x in -7..=-3 {
                    if y - x <= 12 {
                        plot((x, y));
                    }
                }
            }
        }
        Tool::Eraser => {
            for (a, b) in [
                ((-8, 3), (0, -5)),
                ((0, -5), (7, 1)),
                ((7, 1), (2, 6)),
                ((2, 6), (-5, 6)),
                ((-5, 6), (-8, 3)),
                ((-4, -1), (3, 5)),
            ] {
                canvas::line(a, b, &mut plot);
            }
        }
        Tool::Circle => canvas::circle((0, 0), (7, 0), plot),
        Tool::Rectangle => canvas::rectangle((-8, -5), (8, 5), plot),
        Tool::Select => canvas::rectangle((-8, -5), (8, 5), |(x, y)| {
            if (x + y) % 2 == 0 {
                plot((x, y));
            }
        }),
        Tool::Text => {
            for (a, b) in [((-6, 6), (0, -7)), ((0, -7), (6, 6)), ((-4, 2), (4, 2))] {
                canvas::line(a, b, &mut plot);
            }
        }
    }
}

pub(super) fn draw(state: &Paint, pixels: &mut [u32], font: &mut Font) -> Result<()> {
    let (w, h) = state.size;
    let side = left(w);
    let text = state.page.tool == Tool::Text;
    BoxRect(side, CANVAS_Y, w - side, h.saturating_sub(CANVAS_Y)).fill(pixels, w, PANEL);
    BoxRect(side, CANVAS_Y, 1, h.saturating_sub(CANVAS_Y)).fill(pixels, w, EDGE);
    let controls = controls(w, text);
    for (rect @ BoxRect(x, y, width, height), control) in controls {
        if width == 0 {
            continue;
        }
        let selected = matches!(control, Control::Tool(tool) if tool == state.page.tool);
        rect.fill(pixels, w, if selected { SELECT } else { EDGE });
        if width > 2 {
            BoxRect(x + 1, y + 1, width - 2, height - 2).fill(
                pixels,
                w,
                if selected { SELECT } else { BAR },
            );
        }
        if let Control::Tool(tool) = control {
            icon(tool, |(px, py)| {
                let at = (
                    (x + width / 2).saturating_add_signed(px as isize),
                    (y + height / 2).saturating_add_signed(py as isize),
                );
                if rect.contains(at) && at.0 < w && at.1 < h {
                    pixels[at.1 * w + at.0] = INK;
                }
            });
        }
    }
    let base = side + 5;
    let mut surface = Surface::new(pixels, w, h, w)?;
    surface.draw_line(
        font,
        13,
        (base as i64, (CANVAS_Y + 140) as i64),
        state.page.tool.name(),
        INK,
    )?;
    let value = if text {
        super::label::SIZES[state.page.text_size]
    } else {
        state.width() as u32
    };
    let label = [
        b'0' + (value / 10) as u8,
        b'0' + (value % 10) as u8,
        b' ',
        b'p',
        b'x',
    ];
    let label = core::str::from_utf8(&label[usize::from(value < 10)..]).map_err(|_| -5)?;
    let BoxRect(x, y, _, _) = controls[7].0;
    let BoxRect(right, _, _, _) = controls[8].0;
    surface.draw_line(font, 15, ((x + 5) as i64, (y + 16) as i64), "-", INK)?;
    surface.draw_line(font, 15, ((right + 5) as i64, (y + 16) as i64), "+", INK)?;
    if right >= x + 53 {
        surface.draw_line(font, 13, ((x + 25) as i64, (y + 16) as i64), label, INK)?;
    }
    if text && w - side >= 82 {
        surface.draw_line(
            font,
            12,
            ((base + 2) as i64, (CANVAS_Y + 165) as i64),
            super::label::FACES[state.page.face].0,
            INK,
        )?;
    }
    Ok(())
}
