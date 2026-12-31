//! Unix civil-date adapter. Gregorian arithmetic is shared with the RTC.
#[path = "../../../core/src/civil.rs"]
#[allow(dead_code)] // The RTC owns hardware-specific entry points.
mod gregorian;

pub fn days(year: u32, month: u32) -> u32 {
    gregorian::month_days(year, month).unwrap()
}

pub fn epoch([year, month, day, hour, minute, second]: [u32; 6]) -> Option<i64> {
    i64::try_from(gregorian::unix_epoch(
        year, month, day, hour, minute, second,
    )?)
    .ok()
}

pub fn fields(seconds: i64) -> Option<[u32; 6]> {
    let (year, month, day, hour, minute, second) = gregorian::utc_parts(seconds)?;
    Some([year, month, day, hour, minute, second])
}

pub fn weekday(seconds: i64) -> u32 {
    (seconds.div_euclid(86400) + 4).rem_euclid(7) as u32
}
