#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Command {
    Cut,
    Copy,
    Paste,
    SelectAll,
    Probe,
}

impl Command {
    pub(crate) fn key(code: u64) -> Option<Self> {
        match code {
            45 => Some(Self::Cut),
            46 => Some(Self::Copy),
            47 => Some(Self::Paste),
            _ => None,
        }
    }
}
use crate::desktop::*;
use gultall_syscall as p;
use gultall_text::{Font, Surface};

const ROW: usize = 24;
const ITEMS: [(Command, &str); 4] = [
    (Command::SelectAll, "Select All"),
    (Command::Cut, "Cut"),
    (Command::Copy, "Copy"),
    (Command::Paste, "Paste"),
];

#[derive(Clone, Copy)]
pub(super) struct Menu {
    pub(super) rect: PixelRect,
    pub(super) paste: bool,
    selection: bool,
    highlighted: Option<usize>,
    pressed: Option<usize>,
}

pub(super) enum Event {
    Pass,
    Stay,
    Close(Option<Command>),
}

impl Menu {
    pub(super) fn new(point: u64, size: (usize, usize), selection: bool) -> Self {
        let width = size.0.min(148);
        let height = size.1.min(4 * ROW + 2);
        let x = (point as u32 as i32).max(0) as usize;
        let y = ((point >> 32) as i32).max(0) as usize;
        Self {
            rect: PixelRect {
                x: x.min(size.0 - width),
                y: y.min(size.1 - height),
                width,
                height,
            },
            paste: false,
            selection,
            highlighted: None,
            pressed: None,
        }
    }

    fn enabled(&self, index: usize) -> bool {
        match ITEMS[index].0 {
            Command::Cut | Command::Copy => self.selection,
            Command::Paste => self.paste,
            _ => true,
        }
    }

    pub(super) fn event(&mut self, op: u64, a: u64, b: u64) -> Event {
        let x = a as u32 as i32;
        let y = (a >> 32) as i32;
        let r = self.rect;
        let hover = || {
            let px = x.checked_sub(r.x as i32)? as usize;
            let py = y.checked_sub(r.y as i32)? as usize;
            (px < r.width && (1..r.height).contains(&py))
                .then_some((py.saturating_sub(1) / ROW).min(ITEMS.len() - 1))
        };
        match op {
            WINDOW_RESET | WINDOW_CONFIGURE | WINDOW_MENU_DISMISS | WINDOW_CLOSE => Event::Pass,
            WINDOW_MOTION => {
                self.highlighted = hover();
                Event::Stay
            }
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) => {
                let row = hover();
                if b >> 32 == 1 {
                    if row.is_none() {
                        return Event::Close(None);
                    }
                    self.pressed = row;
                    self.highlighted = row;
                } else if let Some(index) = self.pressed.take()
                    && row == Some(index)
                    && self.enabled(index)
                {
                    return Event::Close(Some(ITEMS[index].0));
                }
                Event::Stay
            }
            WINDOW_BUTTON | WINDOW_WHEEL => Event::Stay,
            WINDOW_KEY => {
                if b != 0 {
                    match a {
                        1 => return Event::Close(None),
                        28 | 96 if b == 1 => {
                            if let Some(index) = self.highlighted.filter(|&idx| self.enabled(idx)) {
                                return Event::Close(Some(ITEMS[index].0));
                            }
                        }
                        103 | 108 => {
                            let forward = a == 108;
                            let initial = if forward { ITEMS.len() - 1 } else { 0 };
                            let start = self.highlighted.unwrap_or(initial);
                            self.highlighted = (1..=ITEMS.len())
                                .map(|step| {
                                    (start + if forward { step } else { ITEMS.len() - step })
                                        % ITEMS.len()
                                })
                                .find(|&idx| self.enabled(idx));
                        }
                        _ => {}
                    }
                }
                Event::Stay
            }
            _ => Event::Pass,
        }
    }

    pub(super) fn draw(
        &self,
        pixels: &mut [u32],
        (w, h): (usize, usize),
        font: &mut Font,
    ) -> Result<()> {
        let r = self.rect;
        if r.width < 32 || r.height < ROW || r.x + r.width > w || r.y + r.height > h {
            return Ok(());
        }
        for row in 0..r.height {
            let index = (row.saturating_sub(1) / ROW).min(ITEMS.len() - 1);
            let line = &mut pixels[(r.y + row) * w + r.x..(r.y + row) * w + r.x + r.width];
            line.fill(if self.highlighted == Some(index) && self.enabled(index) {
                0x0022549b
            } else {
                0x00202936
            });
            line[0] = 0x00657995;
            line[r.width - 1] = 0x00657995;
            if row == 0 || row + 1 == r.height {
                line.fill(0x00657995);
            }
        }
        for (index, (command, label)) in ITEMS.iter().enumerate().take((r.height - 2) / ROW) {
            let top = r.y + 1 + ROW * index;
            use menu_icon::MenuIcon;
            let icon = match command {
                Command::Cut => MenuIcon::Cut,
                Command::Copy => MenuIcon::Copy,
                Command::Paste => MenuIcon::Paste,
                _ => MenuIcon::Generic,
            };
            menu_icon::draw(icon, self.enabled(index), |x, y, dx, dy, c| {
                for row in top + 5 + y..top + 5 + y + dy {
                    let offset = row * w + r.x + 6 + x;
                    pixels[offset..offset + dx].fill(c);
                }
            });
            let start = top * w + r.x + 26;
            let mut surface = Surface::new(&mut pixels[start..], r.width - 30, ROW, w)?;
            crate::ui_font::draw_clipped(
                &mut surface,
                font,
                14,
                16,
                r.width - 30,
                label.chars(),
                if self.enabled(index) {
                    0x00edf1f5
                } else {
                    0x008893a3
                },
            )?;
        }
        Ok(())
    }
}
