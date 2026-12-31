// Exercise the production parser against the M45d fixture's configuration.
mod xhci {
    #[derive(Clone, Copy)]
    pub(super) struct Endpoint {
        pub(super) dci: u8,
        pub(super) packet: u16,
        pub(super) burst: u8,
    }
}
#[path = "../kernel/src/usb/uas.rs"]
mod uas;

const JMICRON: [u8; 121] = [
    9, 2, 121, 0, 1, 1, 0, 0x80, 0x70, 9, 4, 0, 0, 2, 8, 6, 0x50, 0, 7, 5, 0x81, 2, 0, 4, 0, 6,
    0x30, 15, 0, 0, 0, 7, 5, 0x02, 2, 0, 4, 0, 6, 0x30, 15, 0, 0, 0, 9, 4, 0, 1, 4, 8, 6, 0x62, 0,
    7, 5, 0x01, 2, 0, 4, 0, 6, 0x30, 0, 0, 0, 0, 4, 0x24, 1, 0, 7, 5, 0x82, 2, 0, 4, 0, 6, 0x30, 0,
    5, 0, 0, 4, 0x24, 2, 0, 7, 5, 0x83, 2, 0, 4, 0, 6, 0x30, 14, 5, 0, 0, 4, 0x24, 3, 0, 7, 5,
    0x04, 2, 0, 4, 0, 6, 0x30, 7, 5, 0, 0, 4, 0x24, 4, 0,
];

#[test]
fn selects_uas_alternate_and_identifies_all_pipes() {
    let interface = uas::interface(&JMICRON).unwrap();
    assert_eq!(
        (
            interface.configuration,
            interface.number,
            interface.alternate
        ),
        (1, 0, 1)
    );
    assert_eq!(interface.pipes.map(|pipe| pipe.dci), [2, 5, 7, 8]);
    assert_eq!(
        interface.pipes.map(|pipe| (pipe.packet, pipe.burst)),
        [(1024, 0), (1024, 0), (1024, 14), (1024, 7)]
    );
}

#[test]
fn rejects_wrong_directions_duplicate_pipes_and_missing_streams() {
    for (at, value) in [(72, 0x02), (106, 0x84), (85, 1), (97, 0), (78, 0x31)] {
        let mut config = JMICRON;
        config[at] = value;
        assert!(uas::interface(&config).is_none(), "offset {at}");
    }
    assert!(uas::interface(&JMICRON[..119]).is_none());
}

#[test]
fn iu_carries_tag_and_validates_returned_tag_and_sense_length() {
    assert!(uas::STREAM_CONTEXTS > uas::DEPTH);
    let command = uas::command(2, &[0x28; 10]).unwrap();
    assert_eq!(&command[..4], &[1, 0, 0, 2]);
    assert_eq!(&command[16..26], &[0x28; 10]);
    let mut status = [0; uas::STATUS_BYTES];
    status[..4].copy_from_slice(&[3, 0, 0, 2]);
    assert_eq!(uas::status(&status[..16], 2).unwrap(), (true, &[][..]));
    status[6] = 2;
    status[15] = 1;
    status[16] = 0x70;
    assert_eq!(uas::status(&status[..17], 2).unwrap(), (false, &[0x70][..]));
    assert!(uas::status(&status[..16], 2).is_err());
    assert!(uas::status(&status[..17], 1).is_err());
}
