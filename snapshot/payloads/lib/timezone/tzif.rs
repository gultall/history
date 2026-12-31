//! Checked views of RFC 9636 TZif, with the Unix (non-leap) time scale.
use super::posix::Footer;

#[derive(Clone, Copy)]
pub(super) struct Type<'a> {
    pub offset: i32,
    pub daylight: bool,
    pub abbr: &'a str,
}

pub(super) struct Tzif<'a> {
    transitions: &'a [u8],
    indices: &'a [u8],
    types: &'a [u8],
    names: &'a [u8],
    width: usize,
    pub footer: Option<Footer<'a>>,
}

fn take<'a>(input: &mut &'a [u8], count: usize) -> Option<&'a [u8]> {
    let (bytes, rest) = input.split_at_checked(count)?;
    *input = rest;
    Some(bytes)
}

fn header(input: &mut &[u8]) -> Option<(u8, [usize; 6])> {
    let bytes = take(input, 44)?;
    if &bytes[..4] != b"TZif" || !matches!(bytes[4], 0 | b'2' | b'3' | b'4') {
        return None;
    }
    let counts = core::array::from_fn(|i| {
        let start = 20 + i * 4;
        u32::from_be_bytes(bytes[start..start + 4].try_into().unwrap()) as usize
    });
    Some((bytes[4], counts))
}

impl<'a> Tzif<'a> {
    pub fn parse(mut bytes: &'a [u8]) -> Option<Self> {
        let (version, mut counts) = header(&mut bytes)?;
        let width = if version == 0 {
            4
        } else {
            let [ut, standard, leap, times, types, names] = counts;
            take(
                &mut bytes,
                ut + standard + leap * 8 + times * 5 + types * 6 + names,
            )?;
            let (second_version, second_counts) = header(&mut bytes)?;
            if second_version != version {
                return None;
            }
            counts = second_counts;
            8
        };
        let [ut, standard, leap, times, types, names] = counts;
        if !(1..=256).contains(&types)
            || leap != 0
            || (ut != 0 && ut != types)
            || (standard != 0 && standard != types)
        {
            return None;
        }
        let transitions = take(&mut bytes, times * width)?;
        let indices = take(&mut bytes, times)?;
        let table = take(&mut bytes, types * 6)?;
        let names = take(&mut bytes, names)?;
        let flags = take(&mut bytes, standard + ut)?;
        if flags.iter().any(|&value| value > 1) {
            return None;
        }
        let footer = if width == 4 {
            if !bytes.is_empty() {
                return None;
            }
            None
        } else {
            let rule = bytes.strip_prefix(b"\n")?.strip_suffix(b"\n")?;
            if rule.is_empty() {
                None
            } else {
                Some(Footer::parse(rule)?)
            }
        };
        let zone = Self {
            transitions,
            indices,
            types: table,
            names,
            width,
            footer,
        };
        if indices.iter().any(|&i| usize::from(i) >= types)
            || (1..times).any(|i| zone.transition(i - 1) >= zone.transition(i))
            || zone.types().any(|value| value.is_none())
        {
            return None;
        }
        Some(zone)
    }

    fn transition(&self, index: usize) -> i64 {
        let bytes = &self.transitions[index * self.width..][..self.width];
        if self.width == 4 {
            i64::from(i32::from_be_bytes(bytes.try_into().unwrap()))
        } else {
            i64::from_be_bytes(bytes.try_into().unwrap())
        }
    }

    fn time_type(&self, index: usize) -> Option<Type<'a>> {
        let bytes = self.types.get(index * 6..)?.first_chunk::<6>()?;
        let offset = i32::from_be_bytes(bytes[..4].try_into().unwrap());
        let names = self.names.get(usize::from(bytes[5])..)?;
        let abbr = core::str::from_utf8(&names[..names.iter().position(|&b| b == 0)?]).ok()?;
        if !(-89999..=93599).contains(&offset)
            || bytes[4] > 1
            || abbr.len() > 32
            || !abbr.bytes().all(|byte| byte.is_ascii_graphic())
        {
            return None;
        }
        Some(Type {
            offset,
            daylight: bytes[4] == 1,
            abbr,
        })
    }

    pub fn types(&self) -> impl Iterator<Item = Option<Type<'a>>> + '_ {
        (0..self.types.len() / 6).map(|i| self.time_type(i))
    }

    pub fn at(&self, utc: i64) -> Option<Type<'a>> {
        let mut lo = 0;
        let mut hi = self.indices.len();
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.transition(mid) <= utc {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        if lo == self.indices.len()
            && let Some(footer) = self.footer
            && (lo == 0 || utc > self.transition(lo - 1))
        {
            return footer.at(utc);
        }
        self.time_type(if lo == 0 {
            0
        } else {
            usize::from(self.indices[lo - 1])
        })
    }
}
