//! Resource Monitor battery observations and unit-safe estimates.

pub(crate) const SECOND: u64 = 1_000_000_000;
pub(crate) const FRESH_NS: u64 = 5 * SECOND;
pub(crate) const HISTORY_NS: u64 = 60 * SECOND;

#[derive(Clone, Copy)]
pub(crate) enum Unit {
    Energy,
    Charge,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    Charging,
    Discharging,
    Idle,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Sample {
    pub present: Option<bool>,
    pub stamp: Option<u64>,
    pub ac: Option<bool>,
    pub percent: Option<u64>,
    pub state: Option<State>,
    pub unit: Option<Unit>,
    pub remaining: Option<u64>,
    pub full: Option<u64>,
    pub rate: Option<u64>,
    pub millivolts: Option<u64>,
}

impl Sample {
    pub fn fresh(self, now: u64) -> bool {
        self.stamp
            .and_then(|stamp| now.checked_sub(stamp))
            .is_some_and(|age| age <= FRESH_NS)
    }

    pub fn milliwatts(self, now: u64) -> Option<u64> {
        if !self.fresh(now) {
            return None;
        }
        let rate = self.rate?;
        match self.unit? {
            Unit::Energy => Some(rate),
            Unit::Charge => {
                let volts = self.millivolts.filter(|&value| value != 0)?;
                Some(rate.checked_mul(volts)? / 1_000)
            }
        }
    }

    pub fn estimate_seconds(self, now: u64) -> Option<u64> {
        if !self.fresh(now) {
            return None;
        }
        self.unit?;
        let rate = self.rate.filter(|&value| value != 0)?;
        let remaining = self.remaining?;
        if self.full.is_some_and(|full| full < remaining) {
            return None;
        }
        let change = match self.state? {
            State::Charging => self.full.filter(|&full| full != 0)? - remaining,
            State::Discharging => remaining,
            State::Idle => return None,
        };
        Some(change.checked_mul(3_600)?.div_ceil(rate))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: Sample = Sample {
        present: Some(true),
        stamp: Some(SECOND),
        ac: Some(false),
        percent: Some(40),
        state: Some(State::Discharging),
        unit: Some(Unit::Energy),
        remaining: Some(20_000),
        full: Some(50_000),
        rate: Some(10_000),
        millivolts: Some(12_500),
    };

    #[test]
    fn energy_and_charge_telemetry_use_their_own_rate_units() {
        assert_eq!(SAMPLE.milliwatts(SECOND), Some(10_000));
        assert_eq!(SAMPLE.estimate_seconds(SECOND), Some(7_200));
        assert_eq!(
            Sample {
                full: None,
                ..SAMPLE
            }
            .estimate_seconds(SECOND),
            Some(7_200)
        );
        let charge = Sample {
            unit: Some(Unit::Charge),
            state: Some(State::Charging),
            ..SAMPLE
        };
        assert_eq!(charge.milliwatts(SECOND), Some(125_000));
        assert_eq!(charge.estimate_seconds(SECOND), Some(10_800));
        let voltage_missing = Sample {
            millivolts: None,
            ..charge
        };
        assert_eq!(voltage_missing.milliwatts(SECOND), None);
        assert_eq!(voltage_missing.estimate_seconds(SECOND), Some(10_800));
    }

    #[test]
    fn suppresses_estimates_without_coherent_current_measurements() {
        for sample in [
            Sample {
                rate: None,
                ..SAMPLE
            },
            Sample {
                rate: Some(0),
                ..SAMPLE
            },
            Sample {
                unit: None,
                ..SAMPLE
            },
            Sample {
                state: Some(State::Idle),
                ..SAMPLE
            },
            Sample {
                full: Some(10),
                ..SAMPLE
            },
        ] {
            assert_eq!(sample.estimate_seconds(SECOND), None);
        }
        assert!(!SAMPLE.fresh(0));
        assert_eq!(SAMPLE.estimate_seconds(SECOND + FRESH_NS + 1), None);
        assert_eq!(SAMPLE.milliwatts(SECOND + FRESH_NS + 1), None);
    }
}
