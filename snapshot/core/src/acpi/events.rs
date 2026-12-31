//! Recovery policy for a shared, level-triggered ACPI SCI.

pub const POWER_BUTTON: u16 = 1 << 8;

/// A control-method button can also leave an enabled PM1 fixed source
/// asserted. Isolate that source alone on a live SCI. Never feed a status
/// word into the enable register or acknowledge unrelated W1C bits.
pub fn isolate_control_button(fixed: bool, control: u16, status: u16, enable: u16) -> Option<u16> {
    (!fixed && control & 1 != 0 && status & enable & POWER_BUTTON != 0)
        .then_some(enable & !POWER_BUTTON)
}

/// Emit one diagnostic for a transient retry and one for a persistent storm.
#[derive(Debug, PartialEq, Eq)]
pub enum SciNotice {
    Retry,
    Poll,
}

/// An SCI already in flight can arrive after the worker clears its source.
/// Allow three re-arms in the same one-second interval used for GPE storms.
/// An unknown source cannot be masked individually, so use a smaller budget
/// than for known GPEs. Claimed events and timer wakes never reset it.
#[derive(Default)]
pub struct SciGuard {
    first_ns: u64,
    count: u8,
    recheck: Option<u64>,
}

impl SciGuard {
    const RETRIES: u8 = 3;

    /// Once exhausted, the shared route must remain masked until teardown.
    pub fn polling(&self) -> bool {
        self.count > Self::RETRIES
    }

    /// The worker must take another masked sample before rearming after
    /// a burst. An early wake cannot shorten this quiet period.
    pub fn recheck_at(&self) -> Option<u64> {
        self.recheck
    }

    pub fn sampled(&mut self, now_ns: u64) {
        if self.recheck.is_some_and(|at| now_ns >= at) {
            self.recheck = None;
        }
    }

    /// Record only an IRQ for which the worker found no source. The worker
    /// re-arms normally unless this selects polling. Time is monotonic ns.
    pub fn unclaimed(&mut self, now_ns: u64) -> Option<SciNotice> {
        if self.polling() {
            return None;
        }
        let first = self.count == 0;
        if first || now_ns.saturating_sub(self.first_ns) >= 1_000_000_000 {
            self.first_ns = now_ns;
            self.count = 0;
        }
        self.count += 1;
        // Retry an isolated delivery immediately. For a repeated level,
        // leave the route masked for one EC polling interval per retry.
        self.recheck = (2..=Self::RETRIES)
            .contains(&self.count)
            .then(|| now_ns.saturating_add(100_000_000));
        if first {
            Some(SciNotice::Retry)
        } else if self.polling() {
            Some(SciNotice::Poll)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolate_only_an_active_control_method_alias_in_acpi_mode() {
        for enable in 0..=u16::MAX {
            let masked = isolate_control_button(false, 1, 0x8100, enable);
            assert_eq!(masked, (enable & 0x100 != 0).then_some(enable & !0x100));
        }
        assert_eq!(isolate_control_button(true, 1, 0x100, 0x100), None);
        assert_eq!(isolate_control_button(false, 0, 0x100, 0x100), None);
        assert_eq!(isolate_control_button(false, 1, 0x8000, 0x100), None);
    }

    #[test]
    fn isolated_empty_irqs_rearm_and_report_once() {
        let mut guard = SciGuard::default();
        assert_eq!(guard.unclaimed(19_309_766_000), Some(SciNotice::Retry));
        for second in 1..100 {
            assert!(!guard.polling());
            assert_eq!(
                guard.unclaimed(19_309_766_000 + second * 1_000_000_000),
                None
            );
        }
        assert!(!guard.polling());
    }

    #[test]
    fn transient_level_waits_for_masked_resample_without_resetting_budget() {
        let mut guard = SciGuard::default();
        assert_eq!(guard.unclaimed(0), Some(SciNotice::Retry));
        assert_eq!(guard.recheck_at(), None);
        for start in [10, 100_000_010] {
            assert_eq!(guard.unclaimed(start), None);
            guard.sampled(start + 99_999_999);
            assert_eq!(guard.recheck_at(), Some(start + 100_000_000));
            guard.sampled(start + 100_000_000);
            assert_eq!(guard.recheck_at(), None);
            assert!(!guard.polling());
        }
        assert_eq!(guard.unclaimed(200_000_010), Some(SciNotice::Poll));
        assert_eq!(guard.recheck_at(), None);
    }

    #[test]
    fn held_level_requires_polling_even_without_clock_progress() {
        let mut guard = SciGuard::default();
        assert_eq!(guard.unclaimed(0), Some(SciNotice::Retry));
        assert_eq!(guard.unclaimed(0), None);
        assert_eq!(guard.unclaimed(0), None);
        assert!(!guard.polling());
        assert_eq!(guard.unclaimed(0), Some(SciNotice::Poll));
        assert!(guard.polling());
        assert_eq!(guard.unclaimed(u64::MAX), None);
        assert!(guard.polling());
    }

    #[test]
    fn shared_irq_budget_expires_at_window_boundary() {
        let mut guard = SciGuard::default();
        assert_eq!(guard.unclaimed(0), Some(SciNotice::Retry));
        assert_eq!(guard.unclaimed(250_000_000), None);
        assert_eq!(guard.unclaimed(999_999_999), None);
        assert_eq!(guard.unclaimed(1_000_000_000), None);
        assert_eq!(guard.unclaimed(1_000_000_001), None);
        assert_eq!(guard.unclaimed(1_000_000_002), None);
        assert_eq!(guard.unclaimed(1_999_999_999), Some(SciNotice::Poll));
    }
}
