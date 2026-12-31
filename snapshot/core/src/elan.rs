//! Wire decoding for the ELAN0685 04f3:320b descriptor captured on the P16 Gen 2.
//! The transport must verify that descriptor before using this fixed report map.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Finger {
    pub id: u8,
    pub x: u16,
    pub y: u16,
}

#[derive(Debug, PartialEq, Eq)]
pub struct TouchpadReport {
    pub clicked: bool,
    pub scan_time: u16,
    /// Count of fingers still touching, including unconfident contacts.
    pub active_contacts: u8,
    pub fingers: [Option<Finger>; 5],
}

#[derive(Debug, PartialEq, Eq)]
pub enum InputReport {
    Reset,
    Other,
    Touchpad(TouchpadReport),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportError {
    Header,
    Length,
    TouchLength,
    ContactCount,
    DuplicateContact,
    Coordinates,
}

pub const TOUCHPAD_INPUT_BYTES: usize = 31;

/// Decode a read sized for the device's advertised maximum input transfer.
/// The 16-bit prefix is the meaningful transfer length including itself.
/// Report count includes records describing fingers that have just lifted.
pub fn input_report(transfer: &[u8]) -> Result<InputReport, ReportError> {
    let length = usize::from(word(transfer.get(..2).ok_or(ReportError::Header)?));
    match length {
        0 => return Ok(InputReport::Reset),
        // Empty input or the ELAN attention-without-data sentinel.
        2 | 0xffff => return Ok(InputReport::Other),
        _ => {}
    }
    let report = transfer.get(2..length).ok_or(ReportError::Length)?;
    match report.first() {
        Some(0x54) => {}
        Some(_) => return Ok(InputReport::Other),
        None => return Err(ReportError::Length),
    }
    if length != TOUCHPAD_INPUT_BYTES {
        return Err(ReportError::TouchLength);
    }
    let count = (report[1] >> 4) as usize;
    let records = report[4..].as_chunks::<5>().0;
    if count > records.len() {
        return Err(ReportError::ContactCount);
    }
    let mut fingers = [None; 5];
    let mut seen = 0u16;
    let mut active_contacts = 0;
    for (out, record) in fingers.iter_mut().zip(&records[..count]) {
        active_contacts += u8::from(record[0] & 2 != 0);
        if record[0] & 3 != 3 {
            continue;
        }
        let id = record[0] >> 4;
        let mask = 1 << id;
        let x = word(&record[1..3]);
        let y = word(&record[3..5]);
        if seen & mask != 0 {
            return Err(ReportError::DuplicateContact);
        }
        if x > 3528 || y > 2002 {
            return Err(ReportError::Coordinates);
        }
        seen |= mask;
        *out = Some(Finger { id, x, y });
    }
    Ok(InputReport::Touchpad(TouchpadReport {
        clicked: report[1] & 1 != 0,
        scan_time: word(&report[2..4]),
        active_contacts,
        fingers,
    }))
}

fn word(bytes: &[u8]) -> u16 {
    u16::from_le_bytes(bytes.try_into().unwrap())
}

/// Match the current primary finger by ID across reordered reports. The caller
/// owns one tracker per source. Reset it on transport loss or malformed input
/// so the next sample starts from a fresh position. Deltas are sensor units.
/// An unclicked multi-contact report resets the pointer baseline for gesture
/// handling. During a physical click, another confident finger can take over
/// when it moves clearly farther than the primary. None indicates a fresh
/// baseline or no pointer motion.
#[derive(Default)]
pub struct Motion {
    previous: Option<Finger>,
    drag: Option<DragMotion>,
}

struct DragMotion {
    primary: Finger,
    alternate: Finger,
    intervals: u8,
}

impl DragMotion {
    fn reassess(&mut self, primary: Finger, alternate: Finger) -> bool {
        // Measure net motion over five report intervals (about 40 ms on the
        // captured ELAN). Net motion discounts back-and-forth contact jitter.
        self.intervals += 1;
        if self.intervals < 5 {
            return false;
        }
        let current = distance(self.primary, primary);
        let other = distance(self.alternate, alternate);
        *self = Self {
            primary,
            alternate,
            intervals: 0,
        };
        // Require roughly half a millimeter of travel and a clear lead over
        // the current finger. Near ties leave steering with the primary.
        other >= 16 && other > current + current / 2 + 8
    }
}

fn distance(from: Finger, to: Finger) -> u32 {
    u32::from(from.x.abs_diff(to.x)) + u32::from(from.y.abs_diff(to.y))
}

impl Motion {
    /// Contact supplying the current motion baseline, if one is tracked.
    pub fn primary_id(&self) -> Option<u8> {
        self.previous.map(|finger| finger.id)
    }

    pub fn track(&mut self, report: &TouchpadReport) -> Option<(i32, i32)> {
        if !report.clicked && report.active_contacts != 1 {
            *self = Self::default();
            return None;
        }
        let mut fingers = report.fingers.iter().flatten().copied();
        let Some((last, primary)) = self.previous.and_then(|last| {
            fingers
                .clone()
                .find(|f| f.id == last.id)
                .map(|now| (last, now))
        }) else {
            self.previous = fingers.next();
            self.drag = None;
            return None;
        };
        if report.clicked
            && report.active_contacts == 2
            && let Some(alternate) = fingers.find(|f| f.id != primary.id)
        {
            match &mut self.drag {
                Some(drag)
                    if drag.primary.id == primary.id && drag.alternate.id == alternate.id =>
                {
                    if drag.reassess(primary, alternate) {
                        self.previous = Some(alternate);
                        self.drag = None;
                        return None;
                    }
                }
                _ => {
                    self.drag = Some(DragMotion {
                        primary,
                        alternate,
                        intervals: 0,
                    });
                }
            }
        } else {
            self.drag = None;
        }
        self.previous = Some(primary);
        Some((
            i32::from(primary.x) - i32::from(last.x),
            i32::from(primary.y) - i32::from(last.y),
        ))
    }
}

/// Two confident contacts form a vertical wheel gesture. Reordering preserves
/// the baseline. A physical click, a different pair, or loss of confidence
/// discards the baseline and fractional motion.
#[derive(Default)]
pub struct Scroll {
    previous: Option<([u8; 2], i32)>,
    carry: i32,
}

impl Scroll {
    pub fn track(&mut self, report: &TouchpadReport) -> i32 {
        let mut fingers = report.fingers.iter().flatten();
        let pair = match (
            report.clicked,
            report.active_contacts,
            fingers.next(),
            fingers.next(),
        ) {
            (false, 2, Some(a), Some(b)) => {
                let mut ids = [a.id, b.id];
                ids.sort_unstable();
                Some((ids, i32::from(a.y) + i32::from(b.y)))
            }
            _ => None,
        };
        let previous = core::mem::replace(&mut self.previous, pair);
        if let (Some((old, from)), Some((new, to))) = (previous, pair)
            && old == new
        {
            // Two millimeters of centroid travel per wheel detent.
            let movement = self.carry + to - from;
            self.carry = movement % 124;
            // Sensor Y increases downward. Positive wheel values scroll up.
            return -(movement / 124);
        }
        self.carry = 0;
        0
    }
}

/// Single-finger tap policy. At 31 sensor units/mm a tap stays within 2 mm
/// of its first contact and ends within 180 ms. Physical click, a second
/// contact, lost confidence and report loss suppress tapping until lift.
#[derive(Default)]
pub enum Tap {
    #[default]
    Idle,
    Down(Finger, u64),
    Suppressed,
}

impl Tap {
    pub fn suppress(&mut self) {
        *self = Self::Suppressed;
    }

    pub fn observe(&mut self, report: &TouchpadReport, now: u64) -> bool {
        const TAP_NS: u64 = 180_000_000;
        const MAX_TRAVEL: i32 = 62;
        if report.active_contacts == 0 {
            let tapped = !report.clicked
                && matches!(*self, Self::Down(_, start) if now.saturating_sub(start) <= TAP_NS);
            *self = Self::Idle;
            return tapped;
        }
        let finger = report.fingers.iter().flatten().next().copied();
        if report.clicked || report.active_contacts != 1 || finger.is_none() {
            self.suppress();
            return false;
        }
        let finger = finger.unwrap();
        match *self {
            Self::Idle => *self = Self::Down(finger, now),
            Self::Down(first, start) => {
                let dx = i32::from(finger.x) - i32::from(first.x);
                let dy = i32::from(finger.y) - i32::from(first.y);
                if finger.id != first.id
                    || now.saturating_sub(start) > TAP_NS
                    || dx * dx + dy * dy > MAX_TRAVEL * MAX_TRAVEL
                {
                    self.suppress();
                }
            }
            Self::Suppressed => {}
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // First Fedora report. The LE length prefix is supplied by the transport.
    fn sample() -> [u8; TOUCHPAD_INPUT_BYTES] {
        let mut bytes = [0; TOUCHPAD_INPUT_BYTES];
        bytes[..11].copy_from_slice(&[31, 0, 0x54, 0x10, 0xd2, 0xc3, 3, 0x97, 4, 0x72, 5]);
        bytes
    }

    fn touchpad(bytes: &[u8]) -> TouchpadReport {
        let InputReport::Touchpad(report) = input_report(bytes).unwrap() else {
            panic!("expected touchpad report");
        };
        report
    }

    #[test]
    fn scroll_preserves_contact_identity_and_drops_stale_residue() {
        let mut scroll = Scroll::default();
        let mut report = TouchpadReport {
            clicked: false,
            scan_time: 0,
            active_contacts: 2,
            fingers: [None; 5],
        };
        let pair = |id, y| Some(Finger { id, x: 0, y });
        report.fingers[..2].copy_from_slice(&[pair(1, 400), pair(2, 400)]);
        assert_eq!(scroll.track(&report), 0);
        report.fingers[..2].copy_from_slice(&[pair(2, 360), pair(1, 360)]);
        assert_eq!(scroll.track(&report), 0);
        report.fingers[..2].copy_from_slice(&[pair(1, 330), pair(2, 330)]);
        assert_eq!(scroll.track(&report), 1);
        report.fingers[..2].copy_from_slice(&[pair(1, 390), pair(3, 390)]);
        assert_eq!(scroll.track(&report), 0);
        report.fingers[..2].copy_from_slice(&[pair(1, 460), pair(3, 460)]);
        assert_eq!(scroll.track(&report), -1);
        report.active_contacts = 1;
        report.fingers[1] = None;
        assert_eq!(scroll.track(&report), 0);
    }

    #[test]
    fn actual_report_and_bounded_length() {
        let bytes = sample();
        assert_eq!(
            touchpad(&bytes),
            TouchpadReport {
                clicked: false,
                scan_time: 0xc3d2,
                active_contacts: 1,
                fingers: [
                    Some(Finger {
                        id: 0,
                        x: 1175,
                        y: 1394
                    }),
                    None,
                    None,
                    None,
                    None,
                ],
            }
        );
        for len in 0..bytes.len() {
            assert_eq!(
                input_report(&bytes[..len]),
                Err(if len < 2 {
                    ReportError::Header
                } else {
                    ReportError::Length
                })
            );
        }
        assert_eq!(input_report(&[0, 0]), Ok(InputReport::Reset));
        assert_eq!(input_report(&[255, 255]), Ok(InputReport::Other));
        assert_eq!(input_report(&[2, 0]), Ok(InputReport::Other));
        assert_eq!(input_report(&[3, 0, 1]), Ok(InputReport::Other));
    }

    #[test]
    fn track_contact_by_id_and_rebase_after_lift() {
        let mut tracker = Motion::default();
        let mut bytes = sample();
        assert_eq!(tracker.track(&touchpad(&bytes)), None);
        bytes[3] = 0x21;
        bytes.copy_within(6..11, 11);
        bytes[6] = 0x13;
        bytes[11 + 1] += 8;
        assert!(touchpad(&bytes).clicked);
        assert_eq!(tracker.track(&touchpad(&bytes)), Some((8, 0)));
        bytes[11] = 1; // first contact has lifted but is still counted
        bytes[3] = 0x20;
        let report = touchpad(&bytes);
        assert!(!report.clicked);
        assert_eq!(tracker.track(&report), None);
        bytes[7] -= 4;
        assert_eq!(tracker.track(&touchpad(&bytes)), Some((-4, 0)));
    }

    #[test]
    fn physical_click_keeps_pointer_drag_and_clears_wheel_baseline() {
        let mut motion = Motion::default();
        let mut scroll = Scroll::default();
        let mut report = touchpad(&sample());
        assert_eq!(motion.track(&report), None);
        assert_eq!(scroll.track(&report), 0);

        // A thumb presses the clickpad while the moving finger keeps its ID.
        let mut primary = report.fingers[0].unwrap();
        let thumb = Finger {
            id: 3,
            x: 1500,
            y: 1900,
        };
        report.clicked = true;
        report.active_contacts = 2;
        for delta in [(20i32, 0i32), (-30, 0), (0, 130), (0, -130)] {
            primary.x = primary.x.checked_add_signed(delta.0 as i16).unwrap();
            primary.y = primary.y.checked_add_signed(delta.1 as i16).unwrap();
            report.fingers[..2].copy_from_slice(&[Some(thumb), Some(primary)]);
            assert_eq!(motion.track(&report), Some(delta));
            assert_eq!(scroll.track(&report), 0);
        }

        // Releasing the click while both fingers stay down starts scrolling
        // from a fresh baseline. Pressing again clears any wheel residue.
        report.clicked = false;
        assert_eq!(motion.track(&report), None);
        assert_eq!(scroll.track(&report), 0);
        primary.y += 150;
        report.fingers[1] = Some(primary);
        assert_eq!(motion.track(&report), None);
        assert_eq!(scroll.track(&report), -1);
        report.clicked = true;
        assert_eq!(motion.track(&report), None);
        assert_eq!(scroll.track(&report), 0);
        report.clicked = false;
        primary.y += 150;
        report.fingers[1] = Some(primary);
        assert_eq!(scroll.track(&report), 0);
    }

    #[test]
    fn held_click_hands_motion_to_the_moving_finger_and_back() {
        let mut motion = Motion::default();
        let mut report = touchpad(&sample());
        let mut first = report.fingers[0].unwrap();
        let mut second = Finger {
            id: 1,
            x: 2400,
            y: 1800,
        };
        assert_eq!(motion.track(&report), None);
        report.clicked = true;
        report.active_contacts = 2;
        report.fingers[1] = Some(second);
        assert_eq!(motion.track(&report), Some((0, 0)));

        for step in 1..=5 {
            first.x += 1;
            second.y -= 4;
            report.fingers[0] = Some(second);
            report.fingers[1] = Some(first);
            assert_eq!(motion.track(&report), (step < 5).then_some((1, 0)));
        }
        assert_eq!(motion.primary_id(), Some(second.id));

        second.y -= 9;
        report.fingers[..2].copy_from_slice(&[Some(first), Some(second)]);
        assert_eq!(motion.track(&report), Some((0, -9)));
        for step in 1..=5 {
            first.x += 9;
            second.y -= 1;
            report.fingers[..2].copy_from_slice(&[Some(first), Some(second)]);
            assert_eq!(motion.track(&report), (step < 5).then_some((0, -1)));
        }
        assert_eq!(motion.primary_id(), Some(first.id));

        report.active_contacts = 1;
        second.x += 12;
        report.fingers[..2].copy_from_slice(&[None, Some(second)]);
        assert_eq!(motion.track(&report), None);
        assert_eq!(motion.primary_id(), Some(second.id));
        second.x += 12;
        report.fingers[1] = Some(second);
        assert_eq!(motion.track(&report), Some((12, 0)));
    }

    #[test]
    fn held_click_ignores_jitter_and_keeps_primary_when_both_move_together() {
        let mut motion = Motion::default();
        let mut report = touchpad(&sample());
        let mut first = report.fingers[0].unwrap();
        let mut second = Finger { id: 1, ..first };
        assert_eq!(motion.track(&report), None);
        report.clicked = true;
        report.active_contacts = 2;
        report.fingers[1] = Some(second);
        assert_eq!(motion.track(&report), Some((0, 0)));

        for step in 0..10 {
            second.x = first.x + if step % 2 == 0 { 12 } else { 0 };
            report.fingers[1] = Some(second);
            assert_eq!(motion.track(&report), Some((0, 0)));
        }
        for _ in 0..10 {
            first.x += 9;
            second.x += 12;
            report.fingers[..2].copy_from_slice(&[Some(first), Some(second)]);
            assert_eq!(motion.track(&report), Some((9, 0)));
        }
        assert_eq!(motion.primary_id(), Some(first.id));
    }

    #[test]
    fn malformed_reports_cannot_update_motion() {
        let mut bytes = sample();
        bytes[3] = 0x60;
        assert_eq!(input_report(&bytes), Err(ReportError::ContactCount));
        bytes[3] = 0x20;
        bytes.copy_within(6..11, 11);
        assert_eq!(input_report(&bytes), Err(ReportError::DuplicateContact));
        bytes[3] = 0x10;
        bytes[8] = 255;
        assert_eq!(input_report(&bytes), Err(ReportError::Coordinates));
    }
    #[test]
    fn unconfident_contact_cannot_invalidate_a_valid_contact_or_click() {
        let mut bytes = sample();
        bytes[3] = 0x21;
        bytes[11..16].copy_from_slice(&[2, 255, 255, 255, 255]);
        let report = touchpad(&bytes);
        assert!(report.clicked);
        assert_eq!(report.fingers.iter().flatten().count(), 1);
        assert_eq!(report.fingers[0].unwrap().x, 1175);
    }
    #[test]
    fn tap_requires_one_short_stationary_confident_contact_without_click() {
        let down = touchpad(&sample());
        let mut up = touchpad(&sample());
        up.active_contacts = 0;
        up.fingers.fill(None);
        let mut tap = Tap::default();
        assert!(!tap.observe(&down, 0));
        assert!(tap.observe(&up, 100_000_000));
        assert!(!tap.observe(&up, 101_000_000));
        for cancelled in [
            TouchpadReport {
                clicked: true,
                ..down
            },
            TouchpadReport {
                active_contacts: 2,
                ..down
            },
            TouchpadReport {
                fingers: [None; 5],
                ..down
            },
            TouchpadReport {
                fingers: [
                    Some(Finger {
                        id: 0,
                        x: 1238,
                        y: 1394,
                    }),
                    None,
                    None,
                    None,
                    None,
                ],
                ..down
            },
        ] {
            assert!(!tap.observe(&down, 0));
            assert!(!tap.observe(&cancelled, 50_000_000));
            assert!(!tap.observe(&up, 100_000_000));
        }
        assert!(!tap.observe(&down, 0));
        assert!(!tap.observe(&up, 181_000_000));
        assert!(!tap.observe(&down, 0));
        tap.suppress();
        assert!(!tap.observe(&up, 1));
    }
}
