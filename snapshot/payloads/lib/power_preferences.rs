//! Per-user applet settings and the compositor's remembered panel setting.
use crate::{FileChanges, Personal, Settings, fs, save_override, update_overrides};

const FILE: &[u8] = b"power.jsonc";
const SHOW: &str = "show_battery_percentage";
const LOCK: &str = "lock_on_lid_close";
const FIXED: &str = "fixed_sign_in_brightness";
const LAST: &str = "last_brightness";
const MINUTES: &str = "screen_saver_minutes";
const SECURE: &str = "lock_on_screen_saver";
const FLURRY: &str = "screen_saver_flurry";
const KEYS: &[&str] = &[SHOW, LOCK, FIXED, LAST, MINUTES, SECURE, FLURRY];

/// Zero disables automatic activation. The lock choice is independent of the timer.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Saver {
    pub minutes: u16,
    pub lock: bool,
    pub flurry: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Preferences {
    pub saver: Saver,
    pub show_percentage: bool,
    pub lock_on_close: bool,
    pub fixed: Option<u64>,
    pub last: Option<u64>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            saver: Saver::default(),
            show_percentage: true,
            lock_on_close: true,
            fixed: None,
            last: None,
        }
    }
}

impl Preferences {
    pub fn load(home: &[u8]) -> Result<Self, i64> {
        fs::validate_home(home)?;
        Self::load_path(&fs::path(home, b"/etc/", FILE)?)
    }

    pub fn refresh(home: &[u8], files: &mut FileChanges<1>) -> Result<Option<Self>, i64> {
        fs::validate_home(home)?;
        let path = fs::path(home, b"/etc/", FILE)?;
        if !files.changed([&path])? {
            return Ok(None);
        }
        let loaded = Self::load_path(&path);
        if matches!(loaded, Err(error) if error != -22) {
            files.retry();
        }
        loaded.map(Some)
    }

    fn load_path(path: &[u8]) -> Result<Self, i64> {
        let Some(bytes) = fs::read(path)? else {
            return Ok(Self::default());
        };
        let file = Settings::from_jsonc(&bytes)?;
        let level = |key| {
            file.unsigned(key)
                .ok()
                .flatten()
                .filter(|value| (1..=10_000).contains(value))
        };
        Ok(Self {
            saver: Saver {
                minutes: u16::try_from(file.unsigned(MINUTES)?.unwrap_or(0)).map_err(|_| -22)?,
                lock: file.boolean(SECURE)?.unwrap_or(false),
                flurry: file.boolean(FLURRY)?.unwrap_or(false),
            },
            show_percentage: file.boolean(SHOW).ok().flatten().unwrap_or(true),
            lock_on_close: file.boolean(LOCK).ok().flatten().unwrap_or(true),
            fixed: level(FIXED),
            last: level(LAST),
        })
    }

    /// Publish only controls that changed in this applet instance. The
    /// compositor owns the independent last-brightness field.
    pub fn save(self, home: &[u8], prior: Self) -> Result<(), i64> {
        let mut digits = [0; 5];
        let fixed = self
            .fixed
            .map(|value| encode_level(value, &mut digits))
            .transpose()?;
        update_overrides(FILE, Personal { home, keys: KEYS }, |_, edit| {
            if self.saver.minutes != prior.saver.minutes {
                let mut buf = [0; 5];
                edit(
                    MINUTES,
                    Some(decimal(u64::from(self.saver.minutes), &mut buf)),
                )?;
            }
            if self.saver.lock != prior.saver.lock {
                edit(SECURE, Some(boolean(self.saver.lock)))?;
            }
            if self.saver.flurry != prior.saver.flurry {
                edit(FLURRY, Some(boolean(self.saver.flurry)))?;
            }
            if self.show_percentage != prior.show_percentage {
                edit(SHOW, Some(boolean(self.show_percentage)))?;
            }
            if self.lock_on_close != prior.lock_on_close {
                edit(LOCK, Some(boolean(self.lock_on_close)))?;
            }
            if self.fixed != prior.fixed {
                edit(FIXED, fixed)?;
            }
            Ok(())
        })
    }
}

pub fn remember(home: &[u8], level: u64) -> Result<(), i64> {
    let mut digits = [0; 5];
    let digits = encode_level(level, &mut digits)?;
    save_override(FILE, Personal { home, keys: KEYS }, LAST, Some(digits))
}

fn boolean(value: bool) -> &'static [u8] {
    if value { b"true" } else { b"false" }
}

fn encode_level(level: u64, digits: &mut [u8; 5]) -> Result<&[u8], i64> {
    if !(1..=10_000).contains(&level) {
        return Err(-22);
    }
    Ok(decimal(level, digits))
}
fn decimal(mut level: u64, digits: &mut [u8; 5]) -> &[u8] {
    if level == 0 {
        return b"0";
    }
    let mut first = digits.len();
    while level != 0 {
        first -= 1;
        digits[first] = b'0' + (level % 10) as u8;
        level /= 10;
    }
    &digits[first..]
}
