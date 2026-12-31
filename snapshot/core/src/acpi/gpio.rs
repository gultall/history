//! Sampled active-high ACPI GPIO events. Input samples alone carry no
//! button semantics. Only a firmware Notify can identify a button event.

pub struct RisingEdge {
    stable: bool,
    candidate: bool,
    since_ns: u64,
    debounce_ns: u64,
}

impl RisingEdge {
    /// GPIO connection descriptors express debounce in hundredths of a
    /// millisecond. A high initial level never counts as a rising edge.
    pub fn new(initial: bool, debounce: u16) -> Self {
        Self {
            stable: initial,
            candidate: initial,
            since_ns: 0,
            debounce_ns: u64::from(debounce) * 10_000,
        }
    }

    pub fn sample(&mut self, high: bool, now_ns: u64) -> bool {
        if high != self.candidate {
            self.candidate = high;
            self.since_ns = now_ns;
        }
        if self.stable == high || now_ns.saturating_sub(self.since_ns) < self.debounce_ns {
            return false;
        }
        self.stable = high;
        high
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firmware_debounce_filters_both_edges_and_never_repeats() {
        let mut edge = RisingEdge::new(true, 5000);
        for (ms, high) in [
            (0, true),
            (50, true),
            (100, false),
            (149, true),
            (200, true),
            (210, false),
            (260, false),
            (265, true),
            (300, false),
            (320, true),
            (369, true),
        ] {
            assert!(!edge.sample(high, ms * 1_000_000));
        }
        assert!(edge.sample(true, 370_000_000));
        assert!(!edge.sample(true, 470_000_000));
        let mut edge = RisingEdge::new(false, 1);
        assert!(!edge.sample(true, 100));
        assert!(!edge.sample(true, 10_099));
        assert!(edge.sample(true, 10_100));
    }
}
