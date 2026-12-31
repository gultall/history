//! Wire-level tests for the production USB bulk-only SCSI command path.
#[allow(dead_code)] // This harness exercises storage commands without xHCI.
#[path = "../kernel/src/usb/bot.rs"]
mod bot;

#[allow(dead_code)]
mod xhci {
    // The descriptor parser shares these types with the native controller.
    #[derive(Clone, Copy)]
    pub(super) struct Endpoint {
        pub dci: u8,
        pub packet: u16,
        pub burst: u8,
    }

    pub(super) struct Interface {
        pub configuration: u8,
        pub out: Endpoint,
        pub read: Endpoint,
    }
}

macro_rules! log {
    ($($value:tt)*) => { let _ = format_args!($($value)*); };
}
pub(crate) use log;
mod klog {
    pub(crate) use crate::log as public;
}

use bot::{Bulk, CommandError, Disk, Probe};
use gultall_core::Error;

struct Reply {
    opcode: u8,
    data: Option<Vec<u8>>,
    failed: bool,
}

struct Pipe {
    replies: std::collections::VecDeque<Reply>,
    active: Option<Reply>,
    tag: [u8; 4],
    residue: u32,
}

impl Bulk for Pipe {
    fn send(&mut self, bytes: &[u8]) -> Result<(), Error> {
        assert!(self.active.is_none());
        assert_eq!(&bytes[..4], b"USBC");
        let reply = self.replies.pop_front().expect("unexpected command");
        assert_eq!(bytes[15], reply.opcode);
        if reply.opcode == 0x1b {
            assert_eq!(bytes[14], 6);
            assert_eq!(&bytes[15..21], &[0x1b, 1, 0, 0, 1, 0]);
        }
        if matches!(reply.opcode, 0x35 | 0x91) {
            let len = if reply.opcode == 0x35 { 10 } else { 16 };
            assert_eq!(bytes[14], len);
            assert!(bytes[16..].iter().all(|byte| *byte == 0));
        }
        if reply.opcode == 0x1a {
            assert_eq!(bytes[14], 6);
            assert_eq!(&bytes[15..19], &[0x1a, 0, 0x08, 0]);
            assert_eq!(u32::from(bytes[19]).to_le_bytes(), bytes[8..12]);
            assert_eq!(bytes[20], 0);
        }
        let next_tag = u32::from_le_bytes(self.tag).wrapping_add(1);
        assert_eq!(bytes[4..8], next_tag.to_le_bytes());
        self.tag = next_tag.to_le_bytes();
        self.residue = 0;
        self.active = Some(reply);
        Ok(())
    }

    fn receive(&mut self, bytes: &mut [u8]) -> Result<(), Error> {
        if let Some(data) = self.active.as_mut().unwrap().data.take() {
            bytes.copy_from_slice(&data);
        } else {
            let reply = self.active.take().unwrap();
            assert_eq!(bytes.len(), 13);
            bytes.fill(0);
            bytes[..4].copy_from_slice(b"USBS");
            bytes[4..8].copy_from_slice(&self.tag);
            bytes[8..12].copy_from_slice(&self.residue.to_le_bytes());
            bytes[12] = u8::from(reply.failed);
        }
        Ok(())
    }

    fn receive_short(&mut self, bytes: &mut [u8]) -> Result<usize, Error> {
        let data = self.active.as_mut().unwrap().data.take().unwrap();
        self.residue = (bytes.len() - data.len()) as u32;
        bytes[..data.len()].copy_from_slice(&data);
        Ok(data.len())
    }
}

fn command(opcode: u8, failed: bool) -> Reply {
    Reply {
        opcode,
        failed,
        data: None,
    }
}

fn sense(key: u8, asc: u8, ascq: u8) -> Reply {
    let mut bytes = vec![0; 18];
    bytes[0] = 0x70;
    bytes[2] = key;
    bytes[7] = 10;
    bytes[12] = asc;
    bytes[13] = ascq;
    Reply {
        opcode: 0x03,
        failed: false,
        data: Some(bytes),
    }
}

fn capacity() -> Reply {
    Reply {
        opcode: 0x25,
        failed: false,
        data: Some(vec![0, 0, 0, 127, 0, 0, 2, 0]),
    }
}

fn pipe(replies: impl IntoIterator<Item = Reply>) -> Pipe {
    Pipe {
        replies: replies.into_iter().collect(),
        active: None,
        tag: [0; 4],
        residue: 0,
    }
}

fn disk(replies: impl IntoIterator<Item = Reply>) -> (Disk, Pipe) {
    let mut pipe = pipe(std::iter::once(capacity()).chain(replies));
    (Disk::probe(&mut pipe).unwrap(), pipe)
}

#[test]
fn hotplug_starts_the_disk_once_and_reads_capacity_when_ready() {
    let mut pipe = pipe([
        command(0x00, true),
        sense(6, 0x29, 0),
        command(0x00, true),
        sense(2, 0x04, 2),
        command(0x1b, false),
        command(0x00, true),
        sense(2, 0x04, 2),
        command(0x00, true),
        sense(2, 0x04, 1),
        command(0x00, false),
        capacity(),
        command(0x35, false),
    ]);
    let mut probe = Probe::default();
    for _ in 0..4 {
        assert!(probe.poll(&mut pipe).unwrap().is_none());
    }
    let mut disk = probe.poll(&mut pipe).unwrap().unwrap();
    assert_eq!(disk.geometry().blocks, 128);
    disk.flush(&mut pipe).unwrap();
    assert!(pipe.replies.is_empty());
}

#[test]
fn hotplug_stops_probing_if_no_medium_is_present() {
    let mut pipe = pipe([command(0x00, true), sense(2, 0x3a, 0)]);
    assert!(matches!(
        Probe::default().poll(&mut pipe),
        Err(Error::Unsupported)
    ));
    assert!(pipe.replies.is_empty());
}

#[test]
fn accepted_ten_byte_flush_needs_no_fallback() {
    let (mut disk, mut pipe) = disk([command(0x35, false)]);
    disk.flush(&mut pipe).unwrap();
    assert!(pipe.replies.is_empty());
}

#[test]
fn unsupported_opcode_uses_and_remembers_a_successful_sixteen_byte_flush() {
    let (mut disk, mut pipe) = disk([
        command(0x35, true),
        sense(5, 0x20, 0),
        command(0x91, false),
        command(0x91, false),
    ]);
    disk.flush(&mut pipe).unwrap();
    disk.flush(&mut pipe).unwrap();
    assert!(pipe.replies.is_empty());
}

#[test]
fn reported_write_through_needs_no_flush_on_the_same_attachment() {
    let (mut disk, mut pipe) = disk(unsupported_flushes().into_iter().chain(cache_mode(0, 32)));
    disk.flush(&mut pipe).unwrap();
    disk.flush(&mut pipe).unwrap();
    assert!(pipe.replies.is_empty());
}

#[test]
fn kingston_header_only_response_defaults_to_write_through() {
    let header = Reply {
        opcode: 0x1a,
        data: Some(vec![3, 0, 0, 0]),
        failed: false,
    };
    let (mut disk, mut pipe) = disk(unsupported_flushes().into_iter().chain([header]));
    disk.flush(&mut pipe).unwrap();
    disk.flush(&mut pipe).unwrap();
    assert!(pipe.replies.is_empty());
}

fn unsupported_flushes() -> [Reply; 4] {
    [
        command(0x35, true),
        sense(5, 0x20, 0),
        command(0x91, true),
        sense(5, 0x20, 0),
    ]
}

fn cache_mode(flags: u8, returned: usize) -> [Reply; 2] {
    let mut bytes = vec![0; 32];
    bytes[0] = 31;
    bytes[3] = 8;
    bytes[12..15].copy_from_slice(&[0x08, 18, flags]);
    [
        Reply {
            opcode: 0x1a,
            data: Some(bytes[..4].to_vec()),
            failed: false,
        },
        Reply {
            opcode: 0x1a,
            data: Some(bytes[..returned].to_vec()),
            failed: false,
        },
    ]
}

#[test]
fn enabled_or_unverified_write_cache_retains_the_flush_error() {
    let rejected = Reply {
        opcode: 0x1a,
        data: Some(Vec::new()),
        failed: true,
    };
    for replies in [
        cache_mode(0x04, 32).into(),
        cache_mode(0, 15).into(),
        vec![Reply {
            opcode: 0x1a,
            data: Some(vec![3, 0, 0, 8]),
            failed: false,
        }],
        vec![Reply {
            opcode: 0x1a,
            data: Some(vec![3, 0, 0]),
            failed: false,
        }],
        vec![rejected],
    ] {
        let (mut disk, mut pipe) = disk(unsupported_flushes().into_iter().chain(replies));
        assert!(matches!(
            disk.flush(&mut pipe),
            Err(CommandError::FlushRejected { cdb_bytes: 16, .. })
        ));
        assert!(pipe.replies.is_empty());
    }
}

#[test]
fn hardware_error_does_not_retry_with_another_opcode() {
    let (mut disk, mut pipe) = disk([command(0x35, true), sense(4, 0x44, 0)]);
    assert!(matches!(
        disk.flush(&mut pipe),
        Err(CommandError::FlushRejected { cdb_bytes: 10, .. })
    ));
    assert!(pipe.replies.is_empty());
}

#[test]
fn short_descriptor_sense_is_validated_before_the_fallback() {
    let descriptor = Reply {
        opcode: 0x03,
        data: Some(vec![0x72, 5, 0x20, 0, 0, 0, 0, 0]),
        failed: false,
    };
    let (mut disk, mut pipe) = disk([command(0x35, true), descriptor, command(0x91, false)]);
    disk.flush(&mut pipe).unwrap();
    assert!(pipe.replies.is_empty());
}

#[test]
fn deferred_sense_does_not_authorize_switching_the_flush_command() {
    let mut reply = sense(5, 0x20, 0);
    reply.data.as_mut().unwrap()[0] = 0x71;
    let (mut disk, mut pipe) = disk([command(0x35, true), reply]);
    assert!(matches!(
        disk.flush(&mut pipe),
        Err(CommandError::FlushRejected { cdb_bytes: 10, .. })
    ));
    assert!(pipe.replies.is_empty());
}
