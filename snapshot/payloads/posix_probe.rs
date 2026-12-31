#![no_std]
#![no_main]

use core::panic::PanicInfo;
use gultall_posix::{Arg, Child, File, Mode, Output, Streams, getcwd, stat, stdin, write_stream};
use gultall_syscall::exit_status;

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    let _ = write_stream(Output::Stderr, b"M31F Rust POSIX FAIL\n");
    exit_status(1)
}

#[unsafe(no_mangle)]
pub extern "C" fn payload_main() -> i32 {
    let mut bytes = [0; 16];
    assert_eq!(getcwd(&mut bytes).unwrap(), c"/tmp");
    assert_eq!(stat(c".").unwrap().kind, 2);
    assert!(matches!(File::open(c"missing", Mode::Read), Err(-2)));
    assert_eq!(stdin(&mut bytes[..2]).unwrap(), 2);
    assert_eq!(&bytes[..2], b"ab");

    let mut file = File::open(c"input", Mode::Read).unwrap();
    assert_eq!(file.read(&mut bytes[..2]).unwrap(), 2);
    assert_eq!(&bytes[..2], b"ab");
    assert_eq!(file.read(&mut bytes[..2]).unwrap(), 1);
    assert_eq!(bytes[0], b'\n');
    assert_eq!(file.read(&mut bytes).unwrap(), 0);

    let output = File::open(c"rust-output", Mode::Write).unwrap();
    let args = [Arg::from(c"printenv"), Arg::from(c"VALUE")];
    let env = [Arg::from(c"VALUE=two words")];
    let child = Child::spawn(
        c"/bin/printenv",
        &args,
        &env,
        Streams {
            output: Some(&output),
            ..Streams::default()
        },
    )
    .unwrap();
    drop(output);
    let result = child.wait().unwrap();
    assert_eq!((result.kind, result.status), (1, 0));
    assert!(matches!(
        Child::spawn(c"missing", &[], &[], Streams::default()),
        Err(-2)
    ));

    let marker = b"M31F Rust POSIX PASS\n";
    assert_eq!(write_stream(Output::Stdout, marker).unwrap(), marker.len());
    0
}
