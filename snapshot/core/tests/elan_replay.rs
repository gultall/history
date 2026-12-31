use gultall_core::elan::{InputReport, Motion, TOUCHPAD_INPUT_BYTES, input_report};

#[test]
#[ignore = "requires the Fedora trackpad-raw.txt capture"]
fn fedora_trackpad() {
    let path = std::env::var_os("GULTALL_ELAN_CAPTURE").expect("path to trackpad-raw.txt");
    let transcript = std::fs::read_to_string(path).unwrap();
    let mut count = 0;
    let mut presses = 0;
    let mut releases = 0;
    let mut previous_button = false;
    let mut motion = Motion::default();
    let mut motion_samples = 0;
    let mut two_finger_samples = 0;
    let mut lift_samples = 0;
    for line in transcript.lines().filter(|line| line.starts_with("E: ")) {
        let mut fields = line.split_ascii_whitespace().skip(2);
        let length = fields.next().unwrap().parse::<usize>().unwrap() + 2;
        assert_eq!(length, TOUCHPAD_INPUT_BYTES);
        let mut frame = [0u8; TOUCHPAD_INPUT_BYTES];
        frame[..2].copy_from_slice(&(length as u16).to_le_bytes());
        for byte in &mut frame[2..] {
            *byte = u8::from_str_radix(fields.next().unwrap(), 16).unwrap();
        }
        assert!(fields.next().is_none());
        let InputReport::Touchpad(report) = input_report(&frame).unwrap() else {
            panic!("non-touchpad frame at {count}");
        };
        let fingers = report.fingers.iter().flatten().count();
        let movement = motion.track(&report);
        count += 1;
        presses += usize::from(report.clicked && !previous_button);
        releases += usize::from(!report.clicked && previous_button);
        motion_samples += usize::from(movement.is_some_and(|delta| delta != (0, 0)));
        two_finger_samples += usize::from(fingers == 2);
        lift_samples += usize::from(fingers == 0);
        previous_button = report.clicked;
    }
    assert_eq!(count, 572);
    assert!(presses > 0 && presses == releases && !previous_button);
    assert!(motion_samples > 0 && two_finger_samples > 0 && lift_samples > 0);
    eprintln!(
        "{count} reports, {presses} clicks, {motion_samples} moving samples, {two_finger_samples} two-finger samples, {lift_samples} lifts"
    );
}
