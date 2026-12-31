//! Gregorian UTC conversion used for RTC validation. No timezone policy here.
pub fn leap(y: u32) -> bool {
    y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400))
}
pub fn month_days(y: u32, m: u32) -> Option<u32> {
    Some(match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => 28 + u32::from(leap(y)),
        _ => return None,
    })
}
/// RTC contract supports 2000..2099; invalid dates never normalize silently.
pub fn epoch(y: u32, m: u32, d: u32, h: u32, min: u32, sec: u32) -> Option<u64> {
    if !(2000..=2099).contains(&y) {
        return None;
    }
    unix_epoch(y, m, d, h, min, sec)
}

/// Convert a Gregorian date from 1970 onward to Unix
/// seconds. The RTC applies its own narrower range before calling this.
pub fn unix_epoch(y: u32, m: u32, d: u32, h: u32, min: u32, sec: u32) -> Option<u64> {
    if y < 1970 || d == 0 || d > month_days(y, m)? || h > 23 || min > 59 || sec > 59 {
        return None;
    }
    let prior = u64::from(y - 1);
    let leap_days = prior / 4 - prior / 100 + prior / 400 - 477;
    let years = u64::from(y - 1970) * 365 + leap_days;
    let months = (1..m)
        .map(|month| u64::from(month_days(y, month).unwrap()))
        .sum::<u64>();
    Some((years + months + u64::from(d - 1)) * 86_400 + u64::from(h * 3600 + min * 60 + sec))
}
/// Convert a signed Unix second to UTC fields. The bounds include every
/// timestamp representable in the native ext4 inode layout.
pub fn utc_parts(seconds: i64) -> Option<(u32, u32, u32, u32, u32, u32)> {
    let mut days = seconds.div_euclid(86_400);
    if !(-25_568..=174_000).contains(&days) {
        return None;
    }
    let clock = seconds.rem_euclid(86_400) as u32;
    let mut year = 1970;
    while days < 0 {
        year -= 1;
        days += 365 + i64::from(leap(year));
    }
    while days >= 365 + i64::from(leap(year)) {
        days -= 365 + i64::from(leap(year));
        year += 1;
    }
    let mut month = 1;
    while days >= i64::from(month_days(year, month)?) {
        days -= i64::from(month_days(year, month)?);
        month += 1;
    }
    Some((
        year,
        month,
        days as u32 + 1,
        clock / 3600,
        clock / 60 % 60,
        clock % 60,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signed_epoch_and_leap_day_round_trip() {
        assert_eq!(utc_parts(-1), Some((1969, 12, 31, 23, 59, 59)));
        assert_eq!(utc_parts(0), Some((1970, 1, 1, 0, 0, 0)));
        let leap_day = epoch(2000, 2, 29, 12, 34, 56).unwrap() as i64;
        assert_eq!(utc_parts(leap_day), Some((2000, 2, 29, 12, 34, 56)));
        assert!(utc_parts(i64::MIN).is_none());
        assert!(utc_parts(i64::MAX).is_none());
    }

    #[test]
    fn dates() {
        assert_eq!(epoch(2000, 1, 1, 0, 0, 0), Some(946684800));
        assert_eq!(epoch(2026, 11, 14, 0, 0, 0), Some(1794614400));
        assert!(epoch(2000, 2, 29, 0, 0, 0).is_some());
        for (y, m, d, h, n, s) in [
            (2100, 1, 1, 0, 0, 0),
            (2026, 2, 29, 0, 0, 0),
            (2026, 0, 1, 0, 0, 0),
            (2026, 1, 0, 0, 0, 0),
            (2026, 1, 1, 24, 0, 0),
            (2026, 1, 1, 0, 60, 0),
            (2026, 1, 1, 0, 0, 60),
        ] {
            assert!(epoch(y, m, d, h, n, s).is_none());
        }
    }
}

/// Decode MC146818 fields: second, minute, hour, day, month, year, century, B, D.
pub fn rtc_epoch(v: [u8; 9]) -> Option<u64> {
    if v[8] & 0x80 == 0 || v[7] & 0x80 != 0 {
        return None;
    }
    let binary = v[7] & 4 != 0;
    let number = |n: u8| -> Option<u32> {
        if binary {
            Some(u32::from(n))
        } else if n & 15 <= 9 && n >> 4 <= 9 {
            Some(u32::from(n >> 4) * 10 + u32::from(n & 15))
        } else {
            None
        }
    };
    let mut hour = number(v[2] & 0x7f)?;
    if v[7] & 2 == 0 {
        if !(1..=12).contains(&hour) {
            return None;
        }
        hour = hour % 12 + if v[2] & 0x80 != 0 { 12 } else { 0 };
    } else if v[2] & 0x80 != 0 {
        return None;
    }
    // Year is a two-digit field in both formats. Reject invalid binary values
    // before combining them with the century, rather than normalizing overflow.
    let year = number(v[5])?;
    if year > 99 {
        return None;
    }
    epoch(
        number(v[6])? * 100 + year,
        number(v[4])?,
        number(v[3])?,
        hour,
        number(v[1])?,
        number(v[0])?,
    )
}

/// Encode second, minute, hour, weekday, day, month, year and century
/// for an MC146818-compatible RTC while retaining its register B mode.
pub fn rtc_fields(seconds: u64, mode: u8) -> Option<[u8; 8]> {
    let (year, month, day, hour, minute, second) = utc_parts(i64::try_from(seconds).ok()?)?;
    if !(2000..=2099).contains(&year) {
        return None;
    }
    let number = |n: u32| {
        if mode & 4 != 0 {
            n as u8
        } else {
            (((n / 10) << 4) | (n % 10)) as u8
        }
    };
    let hour = if mode & 2 != 0 {
        number(hour)
    } else {
        let twelve_hour = (hour + 11) % 12 + 1;
        number(twelve_hour) | if hour >= 12 { 0x80 } else { 0 }
    };
    Some([
        number(second),
        number(minute),
        hour,
        number(((seconds / 86_400 + 4) % 7 + 1) as u32),
        number(day),
        number(month),
        number(year % 100),
        number(year / 100),
    ])
}

#[cfg(test)]
mod rtc_tests {
    use super::*;
    #[test]
    fn round_trip_all_rtc_modes() {
        for mode in [0, 2, 4, 6] {
            for hour in [0, 5, 12, 23] {
                let value = epoch(2028, 2, 29, hour, 58, 59).unwrap();
                let [s, m, h, w, d, month, y, c] = rtc_fields(value, mode).unwrap();
                assert_eq!(w, 3); // Tuesday, with Sunday as day 1.
                assert_eq!(
                    rtc_epoch([s, m, h, d, month, y, c, mode, 0x80]),
                    Some(value)
                );
            }
        }
        assert!(rtc_fields(0, 6).is_none());
    }
    #[test]
    fn binary_year_does_not_overflow_into_century() {
        for year in [100, 150, 255] {
            assert_eq!(rtc_epoch([0, 0, 0, 1, 1, year, 19, 6, 128]), None);
            assert_eq!(rtc_epoch([0, 0, 0, 1, 1, year, 20, 6, 128]), None);
        }
        for year in [0, 99] {
            assert_eq!(
                rtc_epoch([0, 0, 0, 1, 1, year, 20, 6, 128]),
                epoch(2000 + u32::from(year), 1, 1, 0, 0, 0)
            );
            for century in [19, 21] {
                assert_eq!(rtc_epoch([0, 0, 0, 1, 1, year, century, 6, 128]), None);
            }
        }
    }
    #[test]
    fn formats_and_invalid_source() {
        let bcd = [0x59, 0x58, 0x23, 0x14, 0x11, 0x26, 0x20, 2, 0x80];
        let expected = epoch(2026, 11, 14, 23, 58, 59);
        assert_eq!(rtc_epoch(bcd), expected);
        assert_eq!(rtc_epoch([59, 58, 23, 14, 11, 26, 20, 6, 128]), expected);
        let mut v = bcd;
        v[2] = 0x91;
        v[7] = 0;
        assert_eq!(rtc_epoch(v), expected);
        v[2] = 0x12;
        assert_eq!(rtc_epoch(v), epoch(2026, 11, 14, 0, 58, 59));
        v[2] = 0x92;
        assert_eq!(rtc_epoch(v), epoch(2026, 11, 14, 12, 58, 59));
        for (at, byte) in [
            (0, 0x6a),
            (2, 0x24),
            (3, 0),
            (4, 0x13),
            (6, 0x19),
            (7, 0x82),
            (8, 0),
        ] {
            let mut v = bcd;
            v[at] = byte;
            assert_eq!(rtc_epoch(v), None);
        }
    }
}
