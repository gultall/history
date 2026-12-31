//! TZif footer recurrence. Offsets in the input are seconds west of UTC.
use super::{Type, civil};

#[derive(Clone, Copy)]
enum Day {
    Julian(u32, bool),
    Month(u32, u32, u32),
}

#[derive(Clone, Copy)]
struct Rule {
    day: Day,
    time: i32,
}

impl Rule {
    fn transition(self, year: u32, before: i32) -> Option<i64> {
        let january = civil::epoch([year, 1, 1, 0, 0, 0])?;
        let day = match self.day {
            Day::Julian(day, false) => january + i64::from(day) * 86400,
            Day::Julian(day, true) => {
                let leap = u32::from(civil::days(year, 2) == 29 && day >= 60);
                january + i64::from(day - 1 + leap) * 86400
            }
            Day::Month(month, week, weekday) => {
                let first = civil::epoch([year, month, 1, 0, 0, 0])?;
                let mut date = 1 + (7 + weekday - civil::weekday(first)) % 7 + (week - 1) * 7;
                if date > civil::days(year, month) {
                    date -= 7;
                }
                first + i64::from(date - 1) * 86400
            }
        };
        Some(day + i64::from(self.time) - i64::from(before))
    }
}

#[derive(Clone, Copy)]
pub(super) struct Footer<'a> {
    pub standard: Type<'a>,
    pub daylight: Option<Type<'a>>,
    rules: Option<(Rule, Rule)>,
}

impl<'a> Footer<'a> {
    pub fn parse(mut input: &'a [u8]) -> Option<Self> {
        let abbr = name(&mut input)?;
        let offset = -hms(&mut input, 24)?;
        let standard = Type {
            abbr,
            offset,
            daylight: false,
        };
        if input.is_empty() {
            return Some(Self {
                standard,
                daylight: None,
                rules: None,
            });
        }
        let abbr = name(&mut input)?;
        let offset = if input.first() == Some(&b',') {
            offset + 3600
        } else {
            -hms(&mut input, 24)?
        };
        let daylight = Type {
            abbr,
            offset,
            daylight: true,
        };
        eat(&mut input, b',')?;
        let start = rule(&mut input)?;
        eat(&mut input, b',')?;
        let end = rule(&mut input)?;
        input.is_empty().then_some(Self {
            standard,
            daylight: Some(daylight),
            rules: Some((start, end)),
        })
    }

    pub fn at(self, utc: i64) -> Option<Type<'a>> {
        let Some((start, end)) = self.rules else {
            return Some(self.standard);
        };
        let dst = self.daylight?;
        let year = civil::fields(utc)?[0];
        let mut latest = i64::MIN;
        let mut result = self.standard;
        for year in [year - 1, year, year + 1] {
            for (transition, value) in [
                (start.transition(year, self.standard.offset)?, dst),
                (end.transition(year, dst.offset)?, self.standard),
            ] {
                if transition <= utc && transition >= latest {
                    latest = transition;
                    result = value;
                }
            }
        }
        Some(result)
    }
}

fn eat(input: &mut &[u8], byte: u8) -> Option<()> {
    *input = input.strip_prefix(&[byte])?;
    Some(())
}

fn name<'a>(input: &mut &'a [u8]) -> Option<&'a str> {
    let quoted = eat(input, b'<').is_some();
    let n = input
        .iter()
        .take_while(|b| {
            b.is_ascii_alphabetic() || (quoted && (b.is_ascii_digit() || matches!(b, b'+' | b'-')))
        })
        .count();
    let (name, rest) = input.split_at(n);
    *input = rest;
    if quoted {
        eat(input, b'>')?;
    }
    (3..=32)
        .contains(&name.len())
        .then(|| core::str::from_utf8(name).ok())
        .flatten()
}

fn number(input: &mut &[u8], min: u32, max: u32) -> Option<u32> {
    let n = input.iter().take_while(|b| b.is_ascii_digit()).count();
    if n == 0 {
        return None;
    }
    let (digits, rest) = input.split_at(n);
    let value = core::str::from_utf8(digits).ok()?.parse::<u32>().ok()?;
    *input = rest;
    (min..=max).contains(&value).then_some(value)
}

fn hms(input: &mut &[u8], max: u32) -> Option<i32> {
    let sign = if eat(input, b'-').is_some() {
        -1
    } else {
        eat(input, b'+');
        1
    };
    let mut seconds = number(input, 0, max)? * 3600;
    if eat(input, b':').is_some() {
        seconds += number(input, 0, 59)? * 60;
        if eat(input, b':').is_some() {
            seconds += number(input, 0, 59)?;
        }
    }
    Some(sign * seconds as i32)
}

fn rule(input: &mut &[u8]) -> Option<Rule> {
    let day = if eat(input, b'M').is_some() {
        let month = number(input, 1, 12)?;
        eat(input, b'.')?;
        let week = number(input, 1, 5)?;
        eat(input, b'.')?;
        Day::Month(month, week, number(input, 0, 6)?)
    } else if eat(input, b'J').is_some() {
        Day::Julian(number(input, 1, 365)?, true)
    } else {
        Day::Julian(number(input, 0, 365)?, false)
    };
    let time = if eat(input, b'/').is_some() {
        hms(input, 167)?
    } else {
        7200
    };
    Some(Rule { day, time })
}
