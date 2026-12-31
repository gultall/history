//! Userspace calendar presentation and preferences. UTC conversion is shared
//! with the machine timezone library used by `now`.
#![allow(dead_code)]
use core::fmt::{self, Write};
use gultall_settings::{Personal, Settings, timezone};
use gultall_syscall as p;

pub const FILE: &[u8] = b"clock.jsonc";
const KEY: &str = "taskbarClock";
const FIELDS: &[&str] = &[
    "showDate",
    "showWeekday",
    "showTime",
    "showSeconds",
    "use24Hour",
];
pub const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
pub const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub date: bool,
    pub weekday: bool,
    pub time: bool,
    pub seconds: bool,
    pub hour24: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            date: true,
            weekday: true,
            time: true,
            seconds: false,
            hour24: false,
        }
    }
}

impl Options {
    pub fn read(home: &[u8]) -> Result<Self, i64> {
        Self::resolve(Some(home)).map(|(options, _)| options)
    }

    pub fn resolve(home: Option<&[u8]>) -> Result<(Self, bool), i64> {
        let defaults = Self::default();
        let doc = match Settings::load(FILE, home.map(|home| Personal { home, keys: &[KEY] })) {
            Ok(doc) => doc,
            Err(-2) => return Ok((defaults, false)),
            Err(error) => return Err(error),
        };
        let Some(doc) = doc.object(KEY)? else {
            return Ok((defaults, false));
        };
        let personal = FIELDS.iter().any(|field| doc.is_overridden(field));
        let time = doc.boolean("showTime")?.unwrap_or(defaults.time);
        let date = doc.boolean("showDate")?.unwrap_or(defaults.date);
        Ok((
            Self {
                date,
                weekday: doc.boolean("showWeekday")?.unwrap_or(defaults.weekday),
                time: time || !date,
                seconds: doc.boolean("showSeconds")?.unwrap_or(defaults.seconds),
                hour24: doc.boolean("use24Hour")?.unwrap_or(defaults.hour24),
            },
            personal,
        ))
    }

    /// Publish all display settings together. An invalid edit has no side effect.
    pub fn save(self, home: &[u8]) -> Result<(), i64> {
        if !self.date && !self.time {
            return Err(-22);
        }
        let mut value = Text::<128>::new();
        write!(
            value,
            "{{\"showDate\":{},\"showWeekday\":{},\"showTime\":{},\"showSeconds\":{},\"use24Hour\":{}}}",
            self.date, self.weekday, self.time, self.seconds, self.hour24
        )
        .map_err(|_| -75)?;
        gultall_settings::patch_object_override(
            FILE,
            Personal { home, keys: &[KEY] },
            KEY,
            FIELDS,
            Some(value.as_str().as_bytes()),
        )
    }

    pub fn clear(home: &[u8]) -> Result<(), i64> {
        gultall_settings::patch_object_override(
            FILE,
            Personal { home, keys: &[KEY] },
            KEY,
            FIELDS,
            None,
        )
    }

    /// Date first, then time, with no empty rows for hidden fields.
    /// Use the same visual hierarchy in the tray and its settings preview.
    pub fn label_pixels(self, local: Option<Local>, index: usize) -> u32 {
        if local.is_some() && self.date && self.time {
            if index == 0 { 12 } else { 15 }
        } else {
            13
        }
    }

    pub fn labels(self, local: Option<Local>) -> impl Iterator<Item = Text<24>> {
        let Some(local) = local else {
            let mut unavailable = Text::new();
            unavailable.write_str("--:--").unwrap();
            return [Some(unavailable), None].into_iter().flatten();
        };
        [
            self.date.then(|| local.short_date(self.weekday)),
            self.time.then(|| local.time(self)),
        ]
        .into_iter()
        .flatten()
    }
}

pub struct Text<const N: usize> {
    bytes: [u8; N],
    len: usize,
}

impl<const N: usize> Text<N> {
    pub const fn new() -> Self {
        Self {
            bytes: [0; N],
            len: 0,
        }
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap()
    }
}

impl<const N: usize> Write for Text<N> {
    fn write_str(&mut self, value: &str) -> fmt::Result {
        let end = self.len.checked_add(value.len()).ok_or(fmt::Error)?;
        self.bytes
            .get_mut(self.len..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(value.as_bytes());
        self.len = end;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Local {
    pub year: u32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub weekday: u32,
    pub rules: timezone::Local,
}

impl Local {
    pub fn from_parts(rules: timezone::Local) -> Self {
        let [year, month, day, hour, minute, second] = rules.fields;
        Self {
            year,
            month,
            day,
            hour,
            minute,
            second,
            weekday: rules.weekday,
            rules,
        }
    }

    pub fn fields(self) -> [u32; 6] {
        [
            self.year,
            self.month,
            self.day,
            self.hour,
            self.minute,
            self.second,
        ]
    }

    pub fn time(self, style: Options) -> Text<24> {
        let hour = if style.hour24 {
            self.hour
        } else {
            (self.hour + 11) % 12 + 1
        };
        let mut text = Text::new();
        if style.hour24 {
            write!(text, "{hour:02}:{:02}", self.minute).unwrap();
        } else {
            write!(text, "{hour}:{:02}", self.minute).unwrap();
        }
        if style.seconds {
            write!(text, ":{:02}", self.second).unwrap();
        }
        if !style.hour24 {
            text.write_str(if self.hour < 12 { " AM" } else { " PM" })
                .unwrap();
        }
        text
    }

    fn short_date(self, weekday: bool) -> Text<24> {
        let mut text = Text::new();
        if weekday {
            write!(text, "{}, ", &DAYS[self.weekday as usize][..3]).unwrap();
        }
        write!(
            text,
            "{} {}",
            &MONTHS[self.month as usize - 1][..3],
            self.day
        )
        .unwrap();
        text
    }

    pub fn zone(self) -> Text<56> {
        let mut label = Text::new();
        write!(
            label,
            "{} ({})",
            self.rules.abbreviation(),
            self.rules.offset_label()
        )
        .unwrap();
        label
    }
}

pub fn sample_utc() -> Option<i64> {
    // SAFETY: pointer-free wall-clock query.
    let utc = unsafe { p::wall_time() };
    (utc >= 0).then_some(utc)
}

pub fn days(year: u32, month: u32) -> u32 {
    match month {
        2 => {
            28 + u32::from(
                year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)),
            )
        }
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Weekday of the first of a Gregorian month, Sunday = 0.
pub fn first_weekday(year: u32, month: u32) -> u32 {
    let previous = year - 1;
    let jan = (previous + previous / 4 - previous / 100 + previous / 400 + 1) % 7;
    (jan + (1..month).map(|m| days(year, m)).sum::<u32>()) % 7
}

/// Integer unit vector at one of the clock's 60 minute marks.
pub fn hand(mark: u32, radius: i32) -> (i32, i32) {
    const SIN: [i32; 16] = [
        0, 105, 208, 309, 407, 500, 588, 669, 743, 809, 866, 914, 951, 978, 995, 1000,
    ];
    let sine = |mark: u32| {
        let mark = mark % 60;
        let quarter = mark % 15;
        let index = if (mark / 15).is_multiple_of(2) {
            quarter
        } else {
            15 - quarter
        };
        SIN[index as usize] * if mark >= 30 { -1 } else { 1 }
    };
    (radius * sine(mark) / 1000, -radius * sine(mark + 15) / 1000)
}

pub const FACE_SIDE: usize = 112;
pub const FACE: &[u8; FACE_SIDE * FACE_SIDE * 4] =
    include_bytes!("../compositor/art/clock-face.rgba");

/// Paint the hands over the embedded face. Coordinates are relative to its center.
pub fn hands(local: Option<Local>, mut pixel: impl FnMut(i32, i32, u32)) {
    let Some(local) = local else { return };
    let hour = local.hour % 12 * 5 + local.minute / 12;
    for (mark, length, width) in [(hour, 27, 2), (local.minute, 41, 1)] {
        let (dx, dy) = hand(mark, length);
        let steps = dx.abs().max(dy.abs());
        for step in 0..=steps {
            let (x, y) = (dx * step / steps, dy * step / steps);
            for offset in -width..=width {
                let (x, y) = if dx.abs() > dy.abs() {
                    (x, y + offset)
                } else {
                    (x + offset, y)
                };
                pixel(x, y, 0x21272e);
            }
        }
    }
    for y in -3..=3 {
        for x in -3..=3 {
            if x * x + y * y <= 10 {
                pixel(x, y, 0x1b2027);
            }
        }
    }
    pixel(-1, -1, 0x8d939b);
}
