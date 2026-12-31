//! Partition sizes are parsed as integer bytes and rounded up to one sector.

use core::fmt::Write;

use super::Text;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unit {
    Mb,
    Gb,
    Mib,
    Gib,
    Sectors,
}

impl Unit {
    pub(super) const ALL: [Self; 5] = [Self::Mb, Self::Gb, Self::Mib, Self::Gib, Self::Sectors];

    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Mb => "MB",
            Self::Gb => "GB",
            Self::Mib => "MiB",
            Self::Gib => "GiB",
            Self::Sectors => "Sectors",
        }
    }

    const fn bytes(self) -> u64 {
        match self {
            Self::Mb => 1_000_000,
            Self::Gb => 1_000_000_000,
            Self::Mib => 1 << 20,
            Self::Gib => 1 << 30,
            Self::Sectors => 512,
        }
    }
}

pub(super) struct SizeInput {
    pub text: Text<32>,
    pub unit: Unit,
    pub selected: bool,
}

impl SizeInput {
    pub const fn new(unit: Unit) -> Self {
        Self {
            text: Text::new(),
            unit,
            selected: false,
        }
    }

    pub fn with_bytes(bytes: u64) -> Self {
        let unit = if bytes.is_multiple_of(Unit::Mib.bytes()) {
            Unit::Mib
        } else {
            Unit::Sectors
        };
        let mut input = Self::new(unit);
        // Every u64 size fits the fixed decimal input.
        let _ = write!(input.text, "{}", bytes / unit.bytes());
        input.selected = true;
        input
    }

    pub fn key(&mut self, code: u16) {
        let value = match code {
            2..=11 => b'0' + ((code - 1) % 10) as u8,
            34 => b'G',
            50 => b'M',
            23 => b'I',
            48 => b'B',
            31 => b'S',
            52 => b'.',
            57 => b' ',
            14 => {
                self.text.len = if self.selected {
                    0
                } else {
                    self.text.len.saturating_sub(1)
                };
                self.selected = false;
                return;
            }
            _ => return,
        };
        if self.selected {
            self.text.len = 0;
            self.selected = false;
        }
        if self.text.len < self.text.data.len() {
            self.text.data[self.text.len] = value;
            self.text.len += 1;
        }
    }

    pub fn bytes(&self) -> Option<u64> {
        parse(self.text.text(), self.unit)
    }

    pub fn displayed_unit(&self) -> Option<Unit> {
        let (_, suffix) = split_input(self.text.text());
        unit(suffix, self.unit)
    }

    pub fn select_unit(&mut self, unit: Unit) {
        let (number, suffix) = split_input(self.text.text());
        if !suffix.is_empty() {
            let mut text = Text::new();
            // The number is a prefix of the text that already fit.
            let _ = text.write_str(number);
            self.text = text;
        }
        self.unit = unit;
    }
}

fn split_input(text: &str) -> (&str, &str) {
    let text = text.trim_ascii();
    let end = text
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(text.len());
    let (number, suffix) = text.split_at(end);
    (number, suffix.trim_ascii())
}

fn unit(suffix: &str, default: Unit) -> Option<Unit> {
    if suffix.is_empty() {
        Some(default)
    } else if suffix.eq_ignore_ascii_case("s") {
        Some(Unit::Sectors)
    } else {
        Unit::ALL
            .into_iter()
            .find(|unit| suffix.eq_ignore_ascii_case(unit.label()))
    }
}

fn parse(text: &str, default: Unit) -> Option<u64> {
    let (number, suffix) = split_input(text);
    let unit = unit(suffix, default)?;
    let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
    if whole.is_empty()
        || fraction.len() > 3
        || (number.contains('.') && fraction.is_empty())
        || (unit == Unit::Sectors && !fraction.is_empty())
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|n| n.is_ascii_digit())
    {
        return None;
    }
    let parse = |text: &str| {
        text.bytes().try_fold(0u64, |n, digit| {
            n.checked_mul(10)?.checked_add(u64::from(digit - b'0'))
        })
    };
    let fractional = parse(fraction)?
        .checked_mul(unit.bytes())?
        .div_ceil(10u64.pow(fraction.len() as u32));
    let bytes = parse(whole)?
        .checked_mul(unit.bytes())?
        .checked_add(fractional)?;
    if bytes == 0 {
        return None;
    }
    bytes.checked_next_multiple_of(512)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supports_decimal_and_binary_units_with_sector_alignment() {
        assert_eq!(parse("64GB", Unit::Mib), Some(64_000_000_000));
        assert_eq!(parse("1.5 GiB", Unit::Mb), Some(1_610_612_736));
        assert_eq!(parse("1", Unit::Mb), Some(1_000_448));
        assert_eq!(parse("7s", Unit::Mb), Some(3584));
    }

    #[test]
    fn typing_replaces_the_suggested_size() {
        let mut input = SizeInput::with_bytes(36 << 20);
        assert_eq!(input.bytes(), Some(36 << 20));
        input.key(7); // 6
        input.key(5); // 4
        input.key(34); // G
        input.key(48); // B
        assert_eq!(input.bytes(), Some(64_000_000_000));
        assert_eq!(input.displayed_unit(), Some(Unit::Gb));
        input.select_unit(Unit::Mb);
        assert_eq!(input.displayed_unit(), Some(Unit::Mb));
        assert_eq!(input.bytes(), Some(64_000_000));
    }

    #[test]
    fn rejects_invalid_or_unrepresentable_sizes() {
        for text in [
            "0",
            ".",
            "1.",
            "10 TB",
            "1.5s",
            "1.0001",
            "18446744073709551615GB",
        ] {
            assert_eq!(parse(text, Unit::Mib), None, "{text}");
        }
    }
}
