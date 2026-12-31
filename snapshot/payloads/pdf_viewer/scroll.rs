//! A rolling strip of viewport-sized rasters. Only the leading edge needs
//! a worker request. Animation itself copies rows from resident frames.
use super::*;

const GAP: isize = 10;
const TICK: u64 = 16_666_667;
const DURATION: u64 = 170_000_000;

impl Frame {
    pub(super) fn matches(&self, mut view: View) -> bool {
        // Backward requests may ask for the bottom of an unknown page.
        if let Some(layout) = view.layout(self.points) {
            view.pan = layout.origin;
        }
        self.view == view
    }

    fn bottom(&self) -> isize {
        self.top + self.height as isize
    }
    fn full_height(&self) -> usize {
        self.view.layout(self.points).unwrap().full.1
    }
    pub(super) fn neighbor(&self, direction: isize, continuous: bool) -> Option<View> {
        let mut v = self.view;
        if direction < 0 {
            if v.pan.1 > 0 {
                v.pan.1 = v.pan.1.saturating_sub(self.height);
            } else if continuous && v.page > 1 {
                v.page -= 1;
                // The shared layout clamps to the last viewport on this page.
                v.pan.1 = u32::MAX as usize;
            } else {
                return None;
            }
        } else if v.pan.1 + self.height < self.full_height() {
            v.pan.1 += self.height;
        } else if continuous && v.page < self.count {
            v.page += 1;
            v.pan.1 = 0;
        } else {
            return None;
        }
        Some(v)
    }
}

impl Viewer {
    pub(super) fn current(&self) -> Option<&Frame> {
        let center = self.viewport().1 as isize / 2;
        self.frames
            .iter()
            .min_by_key(|f| (f.top - center).max(center - f.bottom()).max(0))
    }

    pub(super) fn append(&mut self, mut f: Frame, direction: isize) {
        if direction == 0 {
            self.frames.clear();
            f.top = self.viewport().1.saturating_sub(f.height) as isize / 2;
        } else {
            let edge = if direction < 0 {
                &self.frames[0]
            } else {
                self.frames.last().unwrap()
            };
            f.top = if edge.view.page == f.view.page {
                edge.top + f.view.pan.1 as isize - edge.view.pan.1 as isize
            } else if !self.continuous {
                // Each fitted page gets its own centered slot in paged mode.
                edge.top + direction * (self.viewport().1 as isize + GAP) + self.inset(&f)
                    - self.inset(edge)
            } else if direction < 0 {
                edge.top - GAP - f.height as isize
            } else {
                edge.bottom() + GAP
            };
        }
        self.frames.push(f);
        if direction < 0 {
            self.frames.rotate_right(1);
        }
        self.track();
    }

    pub(super) fn track(&mut self) {
        let Some(f) = self.current() else { return };
        let y = (f.view.pan.1 as isize - f.top).max(0) as usize;
        let pan = (
            f.view.pan.0,
            y.min(f.full_height().saturating_sub(self.viewport().1)),
        );
        self.page = f.view.page;
        self.pan = pan;
    }

    pub(super) fn inset(&self, f: &Frame) -> isize {
        (self.viewport().1.saturating_sub(f.height) / 2) as isize
    }

    pub(super) fn stop_scroll(&mut self) {
        self.travel = 0;
        self.movement = Default::default();
        self.motion_end = 0;
        if self.turn.take().is_some() && !self.continuous && self.zoom.is_none() {
            // A paged slide only borrows its neighbors for the transition.
            if let Some(i) = self.frames.iter().position(|f| f.view.page == self.page) {
                self.frames.swap(0, i);
                self.frames.truncate(1);
                self.frames[0].top = self.inset(&self.frames[0]);
            }
        }
    }

    pub(super) fn vertical(&mut self, steps: isize, input: movement::Input) {
        let Some(f) = self.current() else { return };
        if self.busy() || steps == 0 {
            return;
        }
        let h = self.viewport().1;
        if !self.continuous && f.full_height() <= h {
            // With no vertical range, Page View turns one page per step.
            let target = self.turn.unwrap_or(self.page);
            let page = (target as isize + steps).clamp(1, f.count as isize) as u32;
            if self.zoom.is_some() {
                self.go(page);
            } else {
                self.turn = Some(page);
                self.motion_end = 0;
                self.blocked = false;
            }
        } else {
            let delta = self.movement.distance(input, h, steps);
            self.scroll(delta);
        }
    }

    pub(super) fn scroll(&mut self, delta: isize) {
        if self.busy() || self.frames.is_empty() || (self.turn.is_some() && !self.continuous) {
            return;
        }
        self.turn = None;
        self.motion_end = 0;
        if delta.signum() != self.travel.signum() {
            self.travel = 0;
        }
        self.travel = self.travel.saturating_add(delta);
        self.blocked = false;
    }

    // Return a request only when a new strip is needed. Keep one viewport
    // behind the reader so reversing direction usually needs no raster work.
    pub(super) fn advance(&mut self, now: u64) -> Option<(isize, View)> {
        if self.frames.is_empty() || self.blocked {
            return None;
        }
        let h = self.viewport().1 as isize;
        let first = &self.frames[0];
        let last = self.frames.last().unwrap();
        let sliding = self.turn.is_some();
        let prev = first.neighbor(-1, self.continuous || sliding);
        let next = last.neighbor(1, self.continuous || sliding);
        let low = first.top - if prev.is_none() { self.inset(first) } else { 0 };
        let high = last.bottom() - h
            + if next.is_none() {
                h - last.height as isize - self.inset(last)
            } else {
                0
            };
        if let Some(target) = self.turn {
            self.travel = if let Some(f) = self.frames.iter().find(|f| f.view.page == target) {
                f.top - self.inset(f)
            } else if target < first.view.page {
                -h
            } else {
                h
            };
            if self.travel == 0 {
                self.stop_scroll();
                self.dirty = true;
                return None;
            }
        }
        if prev.is_none() {
            self.travel = self.travel.max(low.min(0));
        }
        if next.is_none() {
            self.travel = self.travel.min(high.max(0));
        }
        if self.continuous && low > 0 && prev.is_some() {
            return Some((-1, prev?));
        }
        if self.continuous && high < 0 && next.is_some() {
            return Some((1, next?));
        }
        if self.travel == 0 || now < self.tick {
            return None;
        }
        if self.travel < 0 && low >= 0 {
            return Some((-1, prev?));
        }
        if self.travel > 0 && high <= 0 {
            return Some((1, next?));
        }
        // Quadratic ease-out. Use the fraction of *time* remaining so
        // late presentations catch up instead of stretching the animation.
        let previous = if self.motion_end == 0 {
            let start = now.saturating_sub(TICK);
            self.motion_end = start.saturating_add(DURATION);
            start
        } else {
            self.tick.saturating_sub(TICK)
        };
        let before = self.motion_end.saturating_sub(previous).max(1) as i128;
        let after = self.motion_end.saturating_sub(now) as i128;
        let remaining = self.travel as i128 * after * after / (before * before);
        let step = (self.travel - remaining as isize).clamp(low.min(0), high.max(0));
        // A burst can span several still-unmeasured pages. Start the
        // next segment when its pixels arrive.
        if step != self.travel - remaining as isize {
            self.motion_end = 0;
        }
        self.travel -= step;
        for frame in self.frames.iter_mut() {
            frame.top -= step;
        }
        while self.frames.len() > 1 && self.frames[0].bottom() < -h {
            self.frames.rotate_left(1);
            self.frames.pop();
        }
        while self.frames.len() > 1 && self.frames.last().unwrap().top > 2 * h {
            self.frames.pop();
        }
        self.track();
        self.tick = now.saturating_add(TICK);
        self.dirty = true;
        None
    }
}
