//! Relative pointer capability and native report validation shared by the kernel
//! and host tests. Bitmaps use Linux EV_BITS indexing on the virtio wire.
use crate::Error;

pub const KEY_BYTES: usize = 96;
pub const REL: u16 = 2;
pub const REL_WHEEL: u16 = 8;
pub const REL_AXES: u64 = 3 | (1 << REL_WHEEL);
const BUTTONS: core::ops::Range<usize> = 0x110 / 8..0x120 / 8;

fn bit(keys: &[u8; KEY_BYTES], code: usize) -> bool {
    keys.get(code / 8)
        .is_some_and(|byte| byte & (1 << (code % 8)) != 0)
}

/// Keyboard capability returns a zero relative-axis bitmap. A relative
/// pointer must advertise both motion axes and at least one mouse button.
/// Trim pointer key and axis capabilities to the supported native vocabulary.
pub fn virtio_axes(keys: &mut [u8; KEY_BYTES], relative: &[u8]) -> Result<u64, Error> {
    if [1usize, 28, 30, 42].iter().all(|&code| bit(keys, code)) {
        return Ok(0);
    }
    let axes = relative
        .iter()
        .take(2)
        .enumerate()
        .fold(0, |acc, (index, &b)| acc | u64::from(b) << (index * 8))
        & REL_AXES;
    if axes & 3 != 3 || keys[BUTTONS].iter().all(|&b| b == 0) {
        return Err(Error::Unsupported);
    }
    keys[..BUTTONS.start].fill(0);
    keys[BUTTONS.end..].fill(0);
    Ok(axes)
}

/// The virtio HID mouse can pair a relative wheel detent with a legacy
/// BTN_GEAR release. Consume only an advertised release on a wheel source.
pub fn virtio_wheel_release(gear_caps: u8, event: (u16, u16, i32)) -> bool {
    matches!(event, (1, 0x150 | 0x151, 0)) && gear_caps & (1 << (event.1 - 0x150)) != 0
}

pub fn valid_event(keys: &[u8; KEY_BYTES], axes: u64, event: (u16, u16, i32), last: bool) -> bool {
    let (kind, code, value) = event;
    if last {
        return event == (0, 0, 0);
    }
    match kind {
        1 => bit(keys, usize::from(code)) && (0..=if axes == 0 { 2 } else { 1 }).contains(&value),
        REL => code < 64 && axes & (1 << code) != 0,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_key_and_relative_capabilities() {
        let mut keyboard = [0; KEY_BYTES];
        for code in [1, 28, 30, 42] {
            keyboard[code / 8] |= 1 << (code % 8);
        }
        assert_eq!(virtio_axes(&mut keyboard, &[]), Ok(0));
        let mut mouse = [0; KEY_BYTES];
        mouse[30 / 8] = 1 << (30 % 8);
        mouse[BUTTONS.start] = 1;
        assert_eq!(virtio_axes(&mut mouse, &[1]), Err(Error::Unsupported));
        assert_eq!(virtio_axes(&mut mouse, &[0xff, 0xff, 0xff]), Ok(REL_AXES));
        assert_eq!(mouse[30 / 8], 0);
        assert!(bit(&mouse, 0x110));
        assert_eq!(
            virtio_axes(&mut [0; KEY_BYTES], &[3, 1]),
            Err(Error::Unsupported)
        );
    }

    #[test]
    fn virtio_ignores_only_advertised_legacy_wheel_releases() {
        assert!(virtio_wheel_release(1, (1, 0x150, 0)));
        assert!(virtio_wheel_release(2, (1, 0x151, 0)));
        for event in [(1, 0x150, 1), (1, 0x151, 0), (2, 8, 0), (1, 0x110, 0)] {
            assert!(!virtio_wheel_release(1, event));
        }
    }

    #[test]
    fn validate_signed_motion_buttons_and_terminators() {
        let mut keys = [0; KEY_BYTES];
        keys[BUTTONS.start] = 1;
        for value in [i32::MIN, -1, 0, i32::MAX] {
            assert!(valid_event(&keys, 3, (REL, 0, value), false));
        }
        assert!(!valid_event(&keys, 3, (REL, 8, 1), false));
        assert!(valid_event(&keys, REL_AXES, (REL, 8, -1), false));
        assert!(!valid_event(&keys, REL_AXES, (REL, 64, 1), false));
        assert!(valid_event(&keys, 3, (1, 0x110, 0), false));
        assert!(valid_event(&keys, 3, (1, 0x110, 1), false));
        assert!(!valid_event(&keys, 3, (1, 0x110, 2), false));
        assert!(!valid_event(&keys, 3, (1, 0x111, 1), false));
        assert!(!valid_event(&keys, 3, (0, 0, 0), false));
        assert!(!valid_event(&keys, 3, (0, 0, 1), true));
        assert!(!valid_event(&keys, 3, (REL, 0, 1), true));
        assert!(valid_event(&keys, 3, (0, 0, 0), true));
    }
}
