//! Owner-only presentation of the protected broker rings. Stage the report
//! before handing it off so a paused consumer never holds the account worker.

use super::{
    Budget, Result, Storage, login, p,
    runas_audit::{
        self, Admission, CELL_BYTES, Cell, Cursor, Outcome, Refusal, RefusalCursor, RequestId,
    },
    status,
};
use core::fmt::{self, Write};

struct Report {
    bytes: Storage<u8>,
    budget: Budget,
}

impl Write for Report {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.bytes
            .extend(text.as_bytes(), &mut self.budget)
            .map_err(|_| fmt::Error)
    }
}

struct Uuid([u8; 16]);

impl fmt::Display for Uuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, byte) in self.0.iter().enumerate() {
            if matches!(index, 4 | 6 | 8 | 10) {
                f.write_char('-')?;
            }
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

struct Id(RequestId);

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}/{}/{}",
            Uuid(self.0.boot),
            self.0.broker,
            self.0.sequence
        )
    }
}

struct Escaped<'a>(&'a [u8]);

impl fmt::Display for Escaped<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_char('"')?;
        for &byte in self.0 {
            if byte.is_ascii_graphic() && !matches!(byte, b'\\' | b'"') || byte == b' ' {
                f.write_char(char::from(byte))?;
            } else {
                write!(f, "\\x{byte:02x}")?;
            }
        }
        f.write_char('"')
    }
}

fn slot(session: u64, denial: bool, index: u64) -> Result<Cell> {
    let mut cell = [0; CELL_BYTES];
    let count = status(if denial {
        p::runas_denial_read(session, index, &mut cell)
    } else {
        p::runas_audit_read(session, index, &mut cell)
    })?;
    if count != 0 && count != CELL_BYTES as u64 {
        return Err(-74);
    }
    Ok(cell)
}

fn retained(
    session: u64,
    denial: bool,
    before: &Cell,
    cursor: Cursor,
    capacity: u64,
) -> Result<Storage<u8>> {
    let mut data = Storage::new();
    if cursor.used != 0 {
        let path: &[u8] = if denial {
            b"/data/log/runas/denials"
        } else {
            b"/data/log/runas/launches"
        };
        let first = slot(session, denial, cursor.head + 1)?;
        let (file, _) = login::private_file(path)?;
        data.resize(cursor.used as usize * CELL_BYTES, &mut Budget::default())?;
        let split = cursor.used.min(capacity - cursor.head) as usize * CELL_BYTES;
        login::read_exact(
            &file,
            (cursor.head as usize + 1) * CELL_BYTES,
            &mut data[..split],
        )?;
        login::read_exact(&file, CELL_BYTES, &mut data[split..])?;
        // A whole-ring advance can restore the numeric cursor. Confirm the
        // head's request cell before accepting the snapshot.
        if data[..CELL_BYTES] != first || slot(session, denial, cursor.head + 1)? != first {
            return Err(-116);
        }
    }
    if slot(session, denial, 0)? != *before {
        return Err(-116);
    }
    Ok(data)
}

fn counted(bytes: &[u8], length: u64, sum: u32) -> Result<&[u8]> {
    let (text, padding) = bytes
        .split_at_checked(usize::try_from(length).map_err(|_| -74)?)
        .ok_or(-74)?;
    if padding.iter().any(|&byte| byte != 0) || runas_audit::checksum(text) != sum {
        return Err(-74);
    }
    Ok(text)
}

fn launch(report: &mut Report, data: &[Cell]) -> Result<usize> {
    let mut data = data.iter();
    let header = data.next().ok_or(-74)?;
    let entry = Admission::decode(header).ok_or(-74)?;
    let outcome = Outcome::recover(header, data.next().ok_or(-74)?).map_err(|_| -74)?;
    let extent = usize::try_from(entry.path_cells()).map_err(|_| -74)?;
    let path = data.as_slice().get(..extent).ok_or(-74)?.as_flattened();
    let path = Escaped(counted(path, entry.path_bytes, entry.path_checksum)?);
    writeln!(
        report,
        "Launch {}/{}\n  Boot {}\n  executable {path}",
        entry.id.broker,
        entry.id.sequence,
        Uuid(entry.id.boot),
    )
    .map_err(|_| -12)?;
    writeln!(
        report,
        "  Origin {}\n  Caller {}\n  Target {}",
        Uuid(entry.origin),
        Uuid(entry.caller),
        Uuid(entry.target)
    )
    .map_err(|_| -12)?;
    write!(
        report,
        "  Verification {:?}\n  outcome ",
        entry.verification
    )
    .map_err(|_| -12)?;
    match outcome {
        Some(Outcome::Launched(pid)) => writeln!(report, "started process {pid}"),
        Some(Outcome::NotLaunched(error)) => {
            writeln!(report, "failed before launch (errno {})", -error)
        }
        None => writeln!(report, "indeterminate"),
    }
    .map_err(|_| -12)?;
    details(
        report,
        entry.parent,
        entry.session,
        entry.terminal,
        entry.client,
        entry.policy,
        (entry.utc_seconds, entry.event_ns),
    )?;
    Ok(2 + extent)
}

fn denial(report: &mut Report, data: &[Cell]) -> Result<usize> {
    let entry = Refusal::decode(data.first().ok_or(-74)?).ok_or(-74)?;
    let extent = usize::try_from(entry.cells().ok_or(-74)?).map_err(|_| -74)?;
    let payload = data.get(1..extent).ok_or(-74)?.as_flattened();
    let payload = counted(
        payload,
        entry.name_bytes.checked_add(entry.path_bytes).ok_or(-74)?,
        entry.checksum,
    )?;
    let (target, path) = payload.split_at(entry.name_bytes as usize);
    writeln!(
        report,
        "Denial {}/{}\n  Boot {}\n  executable {}",
        entry.id.broker,
        entry.id.sequence,
        Uuid(entry.id.boot),
        Escaped(path)
    )
    .map_err(|_| -12)?;
    writeln!(
        report,
        "  Origin {}\n  Caller {}\n  Requested target {}",
        Uuid(entry.origin),
        Uuid(entry.caller),
        Escaped(target)
    )
    .map_err(|_| -12)?;
    let reason = if entry.kind == 1 {
        "policy, target or executable refusal"
    } else {
        "verification rejected or canceled"
    };
    writeln!(report, "  {reason} (errno {})", -entry.error).map_err(|_| -12)?;
    details(
        report,
        entry.parent,
        entry.session,
        entry.terminal,
        entry.client,
        entry.policy,
        (entry.utc_seconds, entry.event_ns),
    )?;
    Ok(extent)
}

fn details(
    report: &mut Report,
    parent: Option<RequestId>,
    session: u64,
    terminal: u64,
    client: u64,
    policy: u64,
    clock: (Option<i64>, u64),
) -> Result<()> {
    writeln!(
        report,
        "  Session {session}  terminal {terminal}  client {client}\n  Policy generation {policy}"
    )
    .map_err(|_| -12)?;
    writeln!(report, "  Boot time {} ns", clock.1).map_err(|_| -12)?;
    if let Some(utc) = clock.0 {
        writeln!(report, "  UTC {utc} Unix seconds").map_err(|_| -12)?;
    }
    if let Some(parent) = parent {
        writeln!(report, "  Parent {}", Id(parent)).map_err(|_| -12)?;
    }
    writeln!(report).map_err(|_| -12)
}

pub(super) fn audit(session: u64) -> Result<Storage<u8>> {
    let mut report = Report {
        bytes: Storage::new(),
        budget: Budget::default(),
    };
    let capacity = if cfg!(m37a_runas_small_ring_test) {
        12
    } else {
        p::RUNAS_AUDIT_SLOT_COUNT - 1
    };
    let before = slot(session, false, 0)?;
    let cursor = Cursor::decode(&before, capacity).map_err(|_| -74)?;
    let data = retained(session, false, &before, cursor, capacity)?;
    writeln!(report, "Runas launches (oldest first)\n").map_err(|_| -12)?;
    let mut cells = data.as_chunks::<CELL_BYTES>().0;
    if cells.is_empty() {
        writeln!(report, "  No retained launches.\n").map_err(|_| -12)?;
    }
    while !cells.is_empty() {
        cells = &cells[launch(&mut report, cells)?..];
    }
    drop(data);
    let capacity = p::RUNAS_DENIAL_SLOT_COUNT - 1;
    let before = slot(session, true, 0)?;
    let cursor = RefusalCursor::decode(&before, capacity).map_err(|_| -74)?;
    let data = retained(session, true, &before, cursor.ring, capacity)?;
    writeln!(report, "Runas denials (oldest first)\n").map_err(|_| -12)?;
    if cursor.dropped != 0 {
        writeln!(
            report,
            "  Discarded events {}  first {}/{} ns  last {}/{} ns\n",
            cursor.dropped,
            Uuid(cursor.first.boot),
            cursor.first.ns,
            Uuid(cursor.last.boot),
            cursor.last.ns
        )
        .map_err(|_| -12)?;
    }
    let mut cells = data.as_chunks::<CELL_BYTES>().0;
    if cells.is_empty() {
        writeln!(report, "  No retained denials.").map_err(|_| -12)?;
    }
    while !cells.is_empty() {
        cells = &cells[denial(&mut report, cells)?..];
    }
    Ok(report.bytes)
}
