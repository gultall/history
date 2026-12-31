//! Boolean feature options with deterministic fallback after conflicting input.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Default,
    On,
    Off,
    Invalid,
    Conflict,
}

impl Choice {
    pub fn resolve(self, default: bool) -> bool {
        match self {
            Self::On => true,
            Self::Off => false,
            _ => default,
        }
    }
}

pub fn choice<'a>(options: impl Iterator<Item = &'a [u8]>, key: &[u8]) -> Choice {
    let mut selected = None;
    for option in options {
        let Some(value) = option.strip_prefix(key) else {
            continue;
        };
        let next = match value {
            b"=on" => Choice::On,
            b"=off" => Choice::Off,
            b"=default" => Choice::Default,
            [] => Choice::Invalid,
            _ if value.starts_with(b"=") => Choice::Invalid,
            _ => continue,
        };
        if next == Choice::Invalid {
            return next;
        }
        if selected.is_some_and(|previous| previous != next) {
            return Choice::Conflict;
        }
        selected = Some(next);
    }
    selected.unwrap_or(Choice::Default)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_only_the_named_feature() {
        let option = |line: &[u8]| choice(line.split(|b| *b == b' '), b"usb-selective-suspend");
        assert_eq!(option(b"usb-selective-suspend-other=on"), Choice::Default);
        assert_eq!(
            option(b"usb-selective-suspend=on nvme-apst=off"),
            Choice::On
        );
        assert_eq!(
            option(b"usb-selective-suspend=off usb-selective-suspend=off"),
            Choice::Off
        );
        assert_eq!(option(b"usb-selective-suspend=default"), Choice::Default);
        assert_eq!(option(b"usb-selective-suspend=auto"), Choice::Invalid);
        assert_eq!(option(b"usb-selective-suspend"), Choice::Invalid);
        for line in [
            &b"usb-selective-suspend=on usb-selective-suspend=off"[..],
            &b"usb-selective-suspend=off usb-selective-suspend=on"[..],
        ] {
            assert_eq!(option(line), Choice::Conflict);
            assert!(!option(line).resolve(false));
            assert!(option(line).resolve(true));
        }
    }
}
