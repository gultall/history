//! One boot-wide consumer of the kernel's crash notifications.
#![cfg_attr(not(test), no_std)]

#[cfg(not(test))]
mod desktop;

use core::fmt::{self, Write};
use gultall_settings::jsonc::{Lexer, Token, unsigned};
#[cfg(m38c_lifecycle_test)]
#[path = "qualification/boot_reporting.rs"]
mod boot_reporting;
use gultall_syscall as p;

const PREFIX: &str = "{\"version\":1,\"sequence\":\"";
#[cfg(not(test))]
const POLL_NS: u64 = 250_000_000;
#[cfg(not(test))]
const RETRY_NS: u64 = 1_000_000_000;

#[derive(Clone, Copy, Default)]
struct Header {
    sequence: u64,
    boot: u64,
    event: u64,
}

impl Header {
    fn slot(self) -> u64 {
        (self.sequence - 1) % p::CRASH_SLOTS
    }

    // Keep only the IDs after validating the complete version-1 record.
    // The lexer decodes strings in the daemon's scratch slot.
    fn parse(line: &mut [u8; p::CRASH_SLOT_BYTES]) -> Option<Self> {
        let (last, body) = line.split_last_mut()?;
        if *last != b'\n'
            || !body.starts_with(b"{")
            || body.iter().any(|b| matches!(b, b'\r' | b'\n'))
        {
            return None;
        }
        let mut record = Record(Lexer::with_comments(body, false));
        record.advance()?;
        record.punctuation(b'{')?;
        record.key("version")?;
        if record.number()? != 1 {
            return None;
        }
        let sequence = record.id("sequence")?;
        let boot = record.id("boot_id")?;
        let event = record.id("event_id")?;
        if boot > sequence {
            return None;
        }
        record.field("monotonic_ns")?;
        record.number()?;
        record.field("utc_seconds")?;
        if record.0.token == Token::Null {
            record.advance()?;
        } else {
            record.number()?;
        }
        for field in ["pid", "tid"] {
            record.field(field)?;
            record.number()?;
        }
        record.field("reason")?;
        if !matches!(
            record.string()?,
            "exception" | "demand-exhaustion" | "invalid-return"
        ) {
            return None;
        }
        record.field("vector")?;
        u8::try_from(record.number()?).ok()?;
        record.field("instruction")?;
        is_lower_hex(record.string()?, 16).then_some(())?;
        // M38b slots predate the load bias. Preserve their sequence and
        // retention across upgrades, without assuming they used a zero bias.
        record.punctuation(b',')?;
        match record.string()? {
            "load_bias" => {
                record.punctuation(b':')?;
                is_lower_hex(record.string()?, 16).then_some(())?;
                record.punctuation(b',')?;
                match record.string()? {
                    "module_bias" => {
                        record.punctuation(b':')?;
                        is_lower_hex(record.string()?, 16).then_some(())?;
                        record.field("module_sha256")?;
                        is_lower_hex(record.string()?, 64).then_some(())?;
                        record.field("dropped")?;
                    }
                    "dropped" => record.punctuation(b':')?,
                    _ => return None,
                }
            }
            "dropped" => record.punctuation(b':')?,
            _ => return None,
        }
        record.number()?;
        record.field("storage_failures")?;
        record.number()?;
        record.field("sha256")?;
        is_lower_hex(record.string()?, 64).then_some(())?;
        record.field("path_truncated")?;
        let Token::Boolean(truncated) = record.0.token else {
            return None;
        };
        record.advance()?;
        record.field("path_encoding")?;
        let byte_path = match record.string()? {
            "bytes" => true,
            "utf-8" => false,
            _ => return None,
        };
        record.field("image_path")?;
        let path = record.string()?;
        let len = if byte_path {
            let mut raw = [0; p::CRASH_PATH_BYTES];
            let mut len = 0;
            for scalar in path.chars() {
                *raw.get_mut(len)? = u8::try_from(scalar as u32).ok()?;
                len += 1;
            }
            if core::str::from_utf8(&raw[..len]).is_ok() {
                return None;
            }
            len
        } else {
            path.len()
        };
        if len > p::CRASH_PATH_BYTES || (truncated && len != p::CRASH_PATH_BYTES) {
            return None;
        }
        (record.0.token == Token::Punctuation(b'}')
            && record.0.bytes[record.0.span().end..]
                .iter()
                .all(|&b| b == b' '))
        .then_some(Self {
            sequence,
            boot,
            event,
        })
    }
}

fn is_lower_hex(value: &str, width: usize) -> bool {
    value.len() == width
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

struct Record<'a>(Lexer<'a>);

impl Record<'_> {
    fn advance(&mut self) -> Option<()> {
        self.0.advance().ok()
    }

    fn punctuation(&mut self, expected: u8) -> Option<()> {
        (self.0.token == Token::Punctuation(expected)).then_some(())?;
        self.advance()
    }

    fn string(&mut self) -> Option<&str> {
        let Token::String(range) = &self.0.token else {
            return None;
        };
        let range = range.clone();
        self.advance()?;
        core::str::from_utf8(&self.0.bytes[range]).ok()
    }

    fn key(&mut self, name: &str) -> Option<()> {
        (self.string()? == name).then_some(())?;
        self.punctuation(b':')
    }

    fn field(&mut self, name: &str) -> Option<()> {
        self.punctuation(b',')?;
        self.key(name)
    }

    fn number(&mut self) -> Option<u64> {
        let Token::Number(range) = &self.0.token else {
            return None;
        };
        let number = unsigned(&self.0.bytes[range.clone()])?;
        self.advance()?;
        Some(number)
    }

    fn id(&mut self, name: &str) -> Option<u64> {
        self.field(name)?;
        let digits = self.string()?;
        is_lower_hex(digits, 16).then_some(())?;
        let number = u64::from_str_radix(digits, 16).ok()?;
        (number != 0 && number <= i64::MAX as u64).then_some(number)
    }
}

struct Line<'a>(&'a mut [u8]);

impl Write for Line<'_> {
    fn write_str(&mut self, value: &str) -> fmt::Result {
        let (target, rest) = core::mem::take(&mut self.0)
            .split_at_mut_checked(value.len())
            .ok_or(fmt::Error)?;
        target.copy_from_slice(value.as_bytes());
        self.0 = rest;
        Ok(())
    }
}

fn json_path(out: &mut Line<'_>, path: &[u8]) -> fmt::Result {
    if let Ok(text) = core::str::from_utf8(path) {
        for character in text.chars() {
            match character {
                '"' => out.write_str("\\\"")?,
                '\\' => out.write_str("\\\\")?,
                c if c.is_control() => write!(out, "\\u{:04x}", c as u32)?,
                c => out.write_char(c)?,
            }
        }
    } else {
        for byte in path {
            write!(out, "\\u00{byte:02x}")?;
        }
    }
    Ok(())
}

fn encode(
    line: &mut [u8; p::CRASH_SLOT_BYTES],
    header: Header,
    event: &p::CrashEvent,
) -> fmt::Result {
    line.fill(b' ');
    let (last, body) = line.split_last_mut().unwrap();
    *last = b'\n';
    let mut out = Line(body);
    let Header {
        sequence,
        boot,
        event: id,
    } = header;
    let reason = match event.reason {
        p::CRASH_EXCEPTION => "exception",
        p::CRASH_DEMAND_EXHAUSTION => "demand-exhaustion",
        p::CRASH_INVALID_RETURN => "invalid-return",
        _ => return Err(fmt::Error),
    };
    out.write_str(PREFIX)?;
    write!(
        out,
        "{sequence:016x}\",\"boot_id\":\"{boot:016x}\",\"event_id\":\"{id:016x}\",\"monotonic_ns\":{},\"utc_seconds\":",
        event.monotonic_ns,
    )?;
    if event.utc_seconds == 0 {
        out.write_str("null")?;
    } else {
        write!(out, "{}", event.utc_seconds)?;
    }
    write!(
        out,
        ",\"pid\":{},\"tid\":{},\"reason\":\"{reason}\",\"vector\":{},\"instruction\":\"{:016x}\",\"load_bias\":\"{:016x}\"",
        event.process, event.thread, event.vector, event.instruction, event.load_bias,
    )?;
    if event.module_sha256 != [0; 32] {
        write!(
            out,
            ",\"module_bias\":\"{:016x}\",\"module_sha256\":\"",
            event.module_bias
        )?;
        for byte in event.module_sha256 {
            write!(out, "{byte:02x}")?;
        }
        out.write_str("\"")?;
    }
    write!(
        out,
        ",\"dropped\":{},\"storage_failures\":{},\"sha256\":\"",
        event.dropped, event.storage_failures,
    )?;
    for byte in event.sha256 {
        write!(out, "{byte:02x}")?;
    }
    let path = event
        .path
        .get(..event.path_len as usize)
        .ok_or(fmt::Error)?;
    write!(
        out,
        "\",\"path_truncated\":{},\"path_encoding\":\"{}\",\"image_path\":\"",
        event.path_truncated != 0,
        if core::str::from_utf8(path).is_ok() {
            "utf-8"
        } else {
            "bytes"
        },
    )?;
    json_path(&mut out, path)?;
    out.write_str("\"}")
}

#[cfg(not(test))]
fn scan(bytes: &mut [u8; p::CRASH_SLOT_BYTES]) -> Result<Header, i64> {
    let mut last = Header::default();
    for slot in 0..p::CRASH_SLOTS {
        match p::crash_read_slot(slot, bytes) {
            0 => break,
            n if n == p::CRASH_SLOT_BYTES as i64 => {
                let header = Header::parse(bytes)
                    .filter(|header| header.slot() == slot)
                    .ok_or(-74)?;
                if header.sequence > last.sequence {
                    last = header;
                }
            }
            error => return Err(error),
        }
    }
    Ok(last)
}

#[cfg(not(test))]
fn persist(
    bytes: &mut [u8; p::CRASH_SLOT_BYTES],
    latest: &mut Option<Header>,
    event: &p::CrashEvent,
) -> Result<(), i64> {
    let last = match *latest {
        Some(last) => last,
        None => scan(bytes)?,
    };
    // A previous instance may have written this event before being retired.
    if event.boot != 0 && (event.boot, event.id) == (last.boot, last.event) {
        *latest = Some(last);
        return desktop::status(p::crash_ack(event.id)).map(drop);
    }
    let next = last
        .sequence
        .checked_add(1)
        .filter(|n| *n <= i64::MAX as u64)
        .ok_or(-75)?;
    let boot = desktop::status(p::crash_bind_boot(next))?;
    let header = Header {
        sequence: next,
        boot,
        event: event.id,
    };
    encode(bytes, header, event).map_err(|_| -75)?;
    let count = desktop::status(p::crash_write_slot(header.slot(), bytes))?;
    if count != p::CRASH_SLOT_BYTES as u64 {
        return Err(-5);
    }
    #[cfg(m38c_crash_replacement_test)]
    if header.sequence == 1 {
        // Exit only for the first newly persisted event. A replacement
        // takes the already-durable path above and acknowledges that head.
        p::exit_status(77);
    }
    *latest = Some(header);
    desktop::status(p::crash_ack(event.id)).map(drop)
}

#[cfg(not(test))]
desktop::entry!(crash_worker_entry, crash_worker);

#[cfg(m39d_paging_test)]
fn verify_legacy_peek(event: &p::CrashEvent) {
    // SAFETY: CrashEvent's C layout has no padding and the record is live.
    let full = unsafe { core::slice::from_raw_parts(core::ptr::from_ref(event).cast::<u8>(), 376) };
    for size in [328, 336, 335] {
        let mut buffer = [0xa5; 376];
        // SAFETY: buffer covers the synchronous copyout for each requested size.
        let result = unsafe { p::raw(58, 0, buffer.as_mut_ptr() as u64, size as u64) };
        if size == 335 {
            assert_eq!(result, -22);
            assert_eq!(buffer, [0xa5; 376]);
        } else {
            assert_eq!(result, 1);
            // The two live counters can change between peeks.
            assert_eq!(buffer[..72], full[..72]);
            assert_eq!(buffer[88..size], full[88..size]);
            assert!(buffer[size..].iter().all(|&byte| byte == 0xa5));
        }
    }
}

#[cfg(not(test))]
extern "C" fn crash_worker() -> ! {
    let mut event = p::CrashEvent::default();
    let mut bytes = [0; p::CRASH_SLOT_BYTES];
    let mut latest = None;
    loop {
        let delay = match p::crash_peek(&mut event) {
            0 => POLL_NS,
            1 => {
                #[cfg(m39d_paging_test)]
                verify_legacy_peek(&event);
                match persist(&mut bytes, &mut latest, &event) {
                    Ok(()) => continue,
                    Err(_) => {
                        p::crash_storage_failed();
                        // The write could be durable even if the device reported
                        // failure. Rescan before retrying the still-queued event.
                        latest = None;
                        RETRY_NS
                    }
                }
            }
            _ => p::exit_status(1),
        };
        if desktop::sleep(delay).is_err() {
            p::exit_status(1);
        }
    }
}

#[cfg(not(test))]
#[unsafe(no_mangle)]
extern "C" fn payload_main(_startup: &p::Startup) -> i32 {
    #[cfg(m38c_lifecycle_test)]
    boot_reporting::assert_denied(b"M38C crashd boot report denied\n");
    match desktop::thread_with_stack(crash_worker_entry, 0, 16 * 1024) {
        // SAFETY: the thread handle stays live through join.
        Ok(thread) => unsafe { p::thread_join(thread.0) as i32 },
        Err(_) => 1,
    }
}

#[cfg(not(test))]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    p::exit_status(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: Header = Header {
        sequence: 1,
        boot: 1,
        event: 1,
    };

    #[test]
    fn rejects_interior_damage_with_intact_header_and_tail() {
        let mut bytes = [0; p::CRASH_SLOT_BYTES];
        encode(
            &mut bytes,
            FIRST,
            &p::CrashEvent {
                reason: p::CRASH_EXCEPTION,
                ..Default::default()
            },
        )
        .unwrap();
        let key = b"\"monotonic_ns\"";
        let delimiter = bytes
            .windows(key.len())
            .position(|part| part == key)
            .unwrap()
            + key.len();
        assert_eq!(bytes[delimiter], b':');
        bytes[delimiter] = b'!';
        assert!(Header::parse(&mut bytes).is_none());
    }

    #[test]
    fn validates_field_types_path_encoding_and_padding() {
        let mut bytes = [0; p::CRASH_SLOT_BYTES];
        let path = "/\\\"\n日本";
        let mut event = p::CrashEvent {
            path_len: path.len() as u64,
            reason: p::CRASH_INVALID_RETURN,
            vector: 13,
            ..Default::default()
        };
        event.path[..path.len()].copy_from_slice(path.as_bytes());
        encode(&mut bytes, FIRST, &event).unwrap();
        let text = core::str::from_utf8(&bytes).unwrap().trim_end();
        assert!(Header::parse(&mut bytes.clone()).is_some());
        for (old, new) in [
            (
                "\"monotonic_ns\":0,",
                "\"monotonic_ns\":18446744073709551616,",
            ),
            ("\"utc_seconds\":null,", ""),
            ("\"pid\":0,", "\"pid\":0,\"pid\":0,"),
            ("\"vector\":13,", "\"vector\":256,"),
            ("\"invalid-return\"", "\"unknown\""),
            ("\"path_truncated\":false", "\"path_truncated\":0"),
            ("\"utf-8\"", "\"bytes\""),
            ("\\u000a", "\\uD800"),
            ("}", "}\t"),
        ] {
            assert!(text.contains(old), "{old}");
            let changed = text.replacen(old, new, 1);
            let mut damaged = [b' '; p::CRASH_SLOT_BYTES];
            damaged[..changed.len()].copy_from_slice(changed.as_bytes());
            damaged[p::CRASH_SLOT_BYTES - 1] = b'\n';
            assert!(Header::parse(&mut damaged).is_none(), "{new}");
        }
    }

    #[test]
    fn worst_case_path_and_counters_fit_one_slot() {
        let mut bytes = [0; p::CRASH_SLOT_BYTES];
        let header = Header {
            sequence: 65,
            boot: 1,
            event: 47,
        };
        let event = p::CrashEvent {
            reason: p::CRASH_DEMAND_EXHAUSTION,
            path_len: p::CRASH_PATH_BYTES as u64,
            path: [0xff; p::CRASH_PATH_BYTES],
            path_truncated: 1,
            module_bias: u64::MAX,
            module_sha256: [0xfa; 32],
            monotonic_ns: u64::MAX,
            utc_seconds: u64::MAX,
            process: u64::MAX,
            thread: u64::MAX,
            dropped: u64::MAX,
            storage_failures: u64::MAX,
            ..Default::default()
        };
        encode(&mut bytes, header, &event).unwrap();
        let back = Header::parse(&mut bytes.clone()).unwrap();
        assert_eq!(
            (back.sequence, back.boot, back.event, back.slot()),
            (65, 1, 47, 0)
        );
        let text = core::str::from_utf8(&bytes).unwrap();
        assert!(text.contains("\\u00ff"));
        assert_eq!(text.lines().count(), 1);
        bytes[p::CRASH_SLOT_BYTES - 1] = 0;
        assert!(Header::parse(&mut bytes).is_none());
    }
}
