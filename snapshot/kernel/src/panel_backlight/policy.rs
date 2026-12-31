//! Backlight levels are logical active ticks in a validated nonzero PWM period.

pub(crate) struct State {
    period: u32,
    selected: u32,
    open: bool,
    restore_pending: bool,
    lid_open: Option<bool>,
    close_sequence: u64,
    armed: bool,
    lock_pending: bool,
}

impl State {
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn new(period: u32, selected: u32) -> Self {
        assert!(selected != 0 && selected <= period);
        Self {
            period,
            selected,
            open: false,
            restore_pending: false,
            lid_open: None,
            close_sequence: 0,
            armed: false,
            lock_pending: false,
        }
    }

    /// Remember a lid change even if firmware temporarily gates PWM access.
    /// The next valid hardware sample can then finish blanking or restoration.
    pub(crate) fn lid(&mut self, open: bool, observed: Option<u32>) -> Option<u32> {
        if !open && self.lid_open != Some(false) {
            self.close_sequence = self.close_sequence.wrapping_add(1);
            self.lock_pending |= self.armed;
        }
        self.lid_open = Some(open);
        self.visibility(observed)
    }

    fn visibility(&mut self, observed: Option<u32>) -> Option<u32> {
        let open = self.lid_open == Some(true) && !self.lock_pending;
        self.open = open;
        if !open {
            if !self.restore_pending
                && let Some(level) = observed.filter(|level| *level != 0)
            {
                self.selected = level;
            }
            self.restore_pending = true;
            observed.filter(|level| *level != 0).map(|_| 0)
        } else if self.restore_pending {
            let level = observed?;
            self.restore_pending = false;
            (level != self.selected).then_some(self.selected)
        } else {
            None
        }
    }

    pub(crate) fn arm(&mut self, armed: bool) -> bool {
        self.armed = armed;
        self.lock_pending
    }

    /// The firmware graphics worker calls this after clearing retired scanout.
    pub(crate) fn retire_display(&mut self, observed: Option<u32>) -> Option<u32> {
        self.armed = false;
        if !core::mem::take(&mut self.lock_pending) {
            return None;
        }
        self.visibility(observed)
    }

    /// Express the selection as 1–10000 units of 0.01% of the PWM period.
    pub(crate) fn brightness(&self) -> u64 {
        let period = u64::from(self.period);
        ((u64::from(self.selected) * 10_000 + period / 2) / period).max(1)
    }

    pub(crate) fn close_sequence(&self) -> u64 {
        self.close_sequence
    }

    pub(crate) fn select(&mut self, level: u64, observed: u32) -> Option<u32> {
        self.selected = ((level * u64::from(self.period) + 5_000) / 10_000).max(1) as u32;
        if self.open {
            (self.selected != observed).then_some(self.selected)
        } else {
            self.restore_pending = true;
            None
        }
    }

    /// Advance one tenth of the PWM period, with a minimum of one active
    /// tick. If firmware already moved in this direction, keep its level.
    pub(crate) fn press(&mut self, brighter: bool, observed: u32) -> Option<u32> {
        if !self.open || self.restore_pending {
            return None;
        }
        if (brighter && observed > self.selected)
            || (!brighter && observed < self.selected && observed != 0)
        {
            self.selected = observed;
            return None;
        }
        let step = self.period.div_ceil(10);
        self.selected = if brighter {
            observed.saturating_add(step).min(self.period)
        } else {
            observed.saturating_sub(step).max(1)
        };
        (self.selected != observed).then_some(self.selected)
    }
}

#[cfg(test)]
mod tests {
    use super::State;

    #[test]
    fn lid_keeps_the_selected_brightness_and_ignores_keys_while_closed() {
        let mut panel = State::new(800, 566);
        assert_eq!(panel.lid(true, Some(566)), None);
        assert_eq!(panel.press(false, 566), Some(486));
        assert_eq!(panel.lid(false, Some(486)), Some(0));
        assert_eq!(panel.press(true, 0), None);
        assert_eq!(panel.lid(false, Some(0)), None);
        assert_eq!(panel.lid(true, Some(0)), Some(486));
        assert_eq!(panel.lid(true, Some(486)), None);
    }

    #[test]
    fn keys_hold_at_each_limit_and_firmware_is_not_counted_twice() {
        let mut panel = State::new(800, 750);
        assert_eq!(panel.press(true, 750), None);
        panel.lid(true, Some(750));
        assert_eq!(panel.press(true, 790), None);
        assert_eq!(panel.press(true, 790), Some(800));
        assert_eq!(panel.press(true, 800), None);
        assert_eq!(panel.press(false, 2), None);
        assert_eq!(panel.press(false, 2), Some(1));
        assert_eq!(panel.press(false, 1), None);
    }

    #[test]
    fn restoration_waits_for_the_firmware_control_to_return() {
        let mut panel = State::new(800, 400);
        panel.lid(true, Some(400));
        assert_eq!(panel.lid(false, None), None);
        assert_eq!(panel.lid(true, None), None);
        assert_eq!(panel.press(true, 0), None);
        assert_eq!(panel.lid(true, Some(0)), Some(400));
        assert_eq!(panel.press(true, 400), Some(480));
    }

    #[test]
    fn brief_lid_close_keeps_pixels_hidden_until_the_display_lease_retires() {
        let mut panel = State::new(800, 400);
        panel.lid(true, Some(400));
        assert!(!panel.arm(true));
        assert_eq!(panel.lid(false, Some(400)), Some(0));
        assert_eq!(panel.lid(false, Some(0)), None);
        assert_eq!(panel.close_sequence(), 1);
        assert_eq!(panel.lid(true, Some(0)), None);
        assert!(panel.arm(false));
        assert_eq!(panel.select(7_500, 0), None);
        assert_eq!(panel.brightness(), 7_500);
        assert_eq!(panel.retire_display(Some(0)), Some(600));
        assert_eq!(panel.press(false, 600), Some(520));
        assert_eq!(panel.brightness(), 6_500);
    }

    #[test]
    fn retiring_a_closed_display_leaves_the_physical_lid_in_control() {
        let mut panel = State::new(800, 400);
        panel.lid(true, Some(400));
        panel.arm(true);
        assert_eq!(panel.lid(false, Some(400)), Some(0));
        assert_eq!(panel.retire_display(Some(0)), None);
        assert_eq!(panel.lid(true, Some(0)), Some(400));
        assert_eq!(panel.lid(false, Some(400)), Some(0));
        assert_eq!(panel.lid(true, Some(0)), Some(400));
        assert_eq!(panel.close_sequence(), 2);
    }
}
