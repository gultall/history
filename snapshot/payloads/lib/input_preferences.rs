//! Signed-in desktop input policy. The machine's former compositor
//! natural-scroll preference supplies the default when this layer omits it.
use crate::{FileChanges, Personal, Settings, fs};
use core::ops::RangeInclusive;

pub const FILE: &[u8] = b"input.jsonc";
pub const KEYS: [&str; 8] = [
    "repeat",
    "repeat_delay_ms",
    "repeat_interval_ms",
    "primary_right",
    "speed_percent",
    "acceleration",
    "double_click_ms",
    "natural_scroll",
];

pub const RANGES: [RangeInclusive<u64>; 8] = [
    0..=1,
    100..=1500,
    15..=150,
    0..=1,
    25..=300,
    0..=1,
    150..=1000,
    0..=1,
];
pub const BOOLEAN: [bool; 8] = [true, false, false, true, false, true, false, true];
pub const MILLIS: u64 = 1_000_000;

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub struct Preferences(pub [u64; 8]);

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub struct Inspection {
    pub options: Preferences,
    pub overrides: [bool; 8],
    pub invalid: [bool; 8],
}

impl Inspection {
    pub fn has_invalid(&self) -> bool {
        self.invalid.contains(&true)
    }

    pub fn has_invalid_in(&self, range: core::ops::Range<usize>) -> bool {
        self.invalid[range].contains(&true)
    }
}

impl Preferences {
    pub const DEFAULT: Self = Self([
        1,
        400,
        35,
        0,
        100,
        0,
        crate::desktop::DEFAULT_DOUBLE_CLICK_NS / MILLIS,
        0,
    ]);

    pub fn inspect_settings(mut options: Self, settings: &Settings) -> Inspection {
        let mut invalid = [false; 8];
        for (i, key) in KEYS.iter().enumerate() {
            let parsed = if BOOLEAN[i] {
                settings.boolean(key).map(|value| value.map(u64::from))
            } else {
                settings.unsigned(key)
            };
            match parsed {
                Ok(Some(value)) if RANGES[i].contains(&value) => {
                    options.0[i] = value;
                }
                Ok(None) => {}
                Ok(Some(_)) | Err(_) => {
                    invalid[i] = true;
                }
            }
        }
        Inspection {
            options,
            overrides: KEYS.map(|key| settings.is_overridden(key)),
            invalid,
        }
    }

    pub fn inspect(home: Option<&[u8]>) -> Result<Inspection, i64> {
        let mut options = Self::DEFAULT;
        if let Ok(settings) = Settings::load(b"compositor.jsonc", None)
            && settings.unsigned("version") == Ok(Some(1))
        {
            options.0[7] = settings.boolean("natural_scroll")?.unwrap_or(false).into();
        }
        let settings = match Settings::load(FILE, home.map(|home| Personal { home, keys: &KEYS })) {
            Ok(settings) => settings,
            Err(-2) => {
                return Ok(Inspection {
                    options,
                    overrides: [false; 8],
                    invalid: [false; 8],
                });
            }
            Err(error) => return Err(error),
        };
        Ok(Self::inspect_settings(options, &settings))
    }

    pub fn load(home: Option<&[u8]>) -> Result<(Self, [bool; 8]), i64> {
        let inspection = Self::inspect(home)?;
        if inspection.has_invalid() {
            return Err(-22);
        }
        Ok((inspection.options, inspection.overrides))
    }

    pub fn refresh(home: &[u8], files: &mut FileChanges<5>) -> Result<Option<Self>, i64> {
        fs::validate_home(home)?;
        let personal = fs::path(home, b"/etc/", FILE)?;
        if !files.changed([
            b"/etc/compositor.jsonc",
            b"/data/etc/compositor.jsonc",
            b"/etc/input.jsonc",
            b"/data/etc/input.jsonc",
            &personal,
        ])? {
            return Ok(None);
        }
        let loaded = Self::load(Some(home));
        if matches!(loaded, Err(error) if error != -22) {
            files.retry();
        }
        loaded.map(|(options, _)| Some(options))
    }

    pub const fn double_click_ns(self) -> u64 {
        self.0[6] * MILLIS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspect_reports_invalid_keys_without_discarding_valid_siblings() {
        let settings =
            Settings::from_jsonc(br#"{"speed_percent":500,"repeat":false,"custom":"keep"}"#)
                .unwrap();
        let inspected = Preferences::inspect_settings(Preferences::DEFAULT, &settings);
        assert_eq!(inspected.options.0[0], 0);
        assert_eq!(inspected.options.0[4], Preferences::DEFAULT.0[4]);
        assert!(!inspected.invalid[0]);
        assert!(inspected.invalid[4]);
        assert!(inspected.has_invalid_in(3..8));
        assert!(!inspected.has_invalid_in(0..3));
    }

    #[test]
    fn inspect_flags_wrong_types_and_out_of_range_values_in_both_groups() {
        let settings = Settings::from_jsonc(
            br#"{"repeat":"yes","repeat_delay_ms":9999,"natural_scroll":true}"#,
        )
        .unwrap();
        let inspected = Preferences::inspect_settings(Preferences::DEFAULT, &settings);
        assert!(inspected.invalid[0]);
        assert!(inspected.invalid[1]);
        assert!(!inspected.invalid[7]);
        assert_eq!(inspected.options.0[7], 1);
        assert!(inspected.has_invalid_in(0..3));
        assert!(!inspected.has_invalid_in(3..8));
    }
}
