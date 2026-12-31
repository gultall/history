//! Selected brightness and lid transitions reported by the kernel.
use crate::{
    desktop::Result,
    system_report::{self, Value},
};

/// Read the built-in panel's brightness and lid-close sequence from `/sys/power`.
///
/// Returns `Ok(Some((brightness, closes)))` on a supported panel, `Ok(None)` when
/// the system has no panel backlight backend, and `Err(errno)` when `/sys/power`
/// could not be read or parsed.
pub(super) fn read() -> Result<Option<(u64, u64)>> {
    let (mut brightness, mut closes) = (None, None);
    system_report::read(b"/sys/power", |name, value| {
        match (name, value) {
            (b"panel_brightness", Value::Number(level @ 1..=10_000)) => {
                brightness = Some(level);
            }
            (b"lid_close_sequence", Value::Number(sequence)) => closes = Some(sequence),
            _ => {}
        }
        Ok(())
    })?;
    match (brightness, closes) {
        (Some(brightness), Some(closes)) => Ok(Some((brightness, closes))),
        (None, None) => Ok(None),
        _ => Err(-74),
    }
}
