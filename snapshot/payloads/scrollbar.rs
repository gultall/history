//! Vertical managed-window scrollbar. The application owns the line count and
//! viewport; this control translates ordered pointer events into a top line.
use crate::desktop::{WINDOW_BUTTON, WINDOW_MOTION, WINDOW_RESET, WINDOW_WHEEL};
use gultall_syscall as p;

pub(crate) const WIDTH: usize = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Scrollbar {
    pub(crate) top: usize,
    lines: usize,
    page: usize,
    drag: Option<i32>,
}

impl Scrollbar {
    pub(crate) fn set_extent(&mut self, lines: usize, page: usize) {
        self.lines = lines;
        self.page = page.max(1);
        self.top = self.top.min(self.end());
    }

    pub(crate) fn end(self) -> usize {
        self.lines.saturating_sub(self.page)
    }

    pub(crate) fn step(&mut self, delta: isize) {
        self.top = self.top.saturating_add_signed(delta).min(self.end());
    }

    fn geometry(self, height: usize) -> (usize, usize, usize) {
        let arrow = WIDTH.min(height / 2);
        let track = height - 2 * arrow;
        let thumb = if self.end() == 0 {
            track
        } else {
            ratio(self.page, track, self.lines).clamp(WIDTH.min(track), track)
        };
        let offset = ratio(self.top, track - thumb, self.end());
        (arrow, thumb, offset)
    }

    /// Returns true when the pointer message belongs to the scrollbar. The
    /// compositor's client grab keeps motion/release routed outside the strip.
    pub(crate) fn event(&mut self, op: u64, a: u64, b: u64, width: usize, height: usize) -> bool {
        let x = a as u32 as i32;
        let y = (a >> 32) as i32;
        let inside = x >= width.saturating_sub(WIDTH) as i32
            && x < width as i32
            && (0..height as i32).contains(&y);
        let (arrow, thumb, offset) = self.geometry(height);
        match op {
            WINDOW_RESET => self.drag = None,
            WINDOW_WHEEL if b as u32 == u32::from(p::REL_WHEEL) => {
                self.step(-((b >> 32) as i32 as isize));
                return true;
            }
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) => {
                if b >> 32 == 0 {
                    return self.drag.take().is_some() || inside;
                }
                if inside {
                    let y = y as usize;
                    let start = arrow + offset;
                    if y < arrow {
                        self.step(-1);
                    } else if y >= height - arrow {
                        self.step(1);
                    } else if y < start {
                        self.step(-(self.page as isize));
                    } else if y >= start + thumb {
                        self.step(self.page as isize);
                    } else if self.end() > 0 {
                        self.drag = Some((y - start) as i32);
                    }
                    return true;
                }
            }
            WINDOW_MOTION if let Some(grip) = self.drag => {
                let travel = height - 2 * arrow - thumb;
                let offset = (i64::from(y) - i64::from(grip) - arrow as i64).clamp(0, travel as i64)
                    as usize;
                if travel != 0 {
                    self.top = ratio(offset, self.end(), travel);
                }
                return true;
            }
            _ => {}
        }
        false
    }

    #[allow(dead_code)] // Some applications draw into a subregion instead.
    pub(crate) fn draw(self, pixels: &mut [u32], width: usize, height: usize) {
        self.draw_region(pixels, width, width, height);
    }

    #[allow(dead_code)] // Editor uses the same control on its preview's x axis.
    pub(crate) fn dragging(self) -> bool {
        self.drag.is_some()
    }

    #[allow(dead_code)]
    pub(crate) fn draw_horizontal(
        self,
        pixels: &mut [u32],
        stride: usize,
        length: usize,
        bar: usize,
    ) {
        self.draw_axis(length, bar, |along, across, color| {
            pixels[across * stride + along] = color;
        });
    }

    /// Draw at the right edge of a viewport with the given row stride.
    pub(crate) fn draw_region(
        self,
        pixels: &mut [u32],
        stride: usize,
        width: usize,
        height: usize,
    ) {
        let left = width.saturating_sub(WIDTH);
        self.draw_axis(height, width - left, |along, across, color| {
            pixels[along * stride + left + across] = color;
        });
    }

    fn draw_axis(self, height: usize, bar: usize, mut put: impl FnMut(usize, usize, u32)) {
        let (arrow, thumb, offset) = self.geometry(height);
        let start = arrow + offset;
        for y in 0..height {
            let button = if y < arrow {
                Some((0, arrow, false))
            } else if y >= height - arrow {
                Some((height - arrow, arrow, false))
            } else if (start..start + thumb).contains(&y) {
                Some((start, thumb, true))
            } else {
                None
            };
            for x in 0..bar {
                let color = if let Some((top, len, is_thumb)) = button {
                    let local = y - top;
                    let tip = if top == 0 { local } else { len - 1 - local };
                    if !is_thumb
                        && len >= 12
                        && bar >= 12
                        && (5..=9).contains(&tip)
                        && x.abs_diff(bar / 2) <= tip - 5
                    {
                        0x00edf1f5
                    } else if local == 0 || x == 0 {
                        0x00525865
                    } else if local + 1 == len || x + 1 == bar {
                        0x0011151b
                    } else if is_thumb && self.drag.is_some() {
                        0x00285292
                    } else {
                        0x0039404c
                    }
                } else {
                    0x001b2028
                };
                put(y, x, color);
            }
        }
    }
}

fn ratio(value: usize, scale: usize, maximum: usize) -> usize {
    (value as u128 * scale as u128)
        .checked_div(maximum as u128)
        .unwrap_or(0) as usize
}
