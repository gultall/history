//! Opt-in ELAN capture. The input worker owns the trace and appends only
//! after publishing the corresponding input events. VFS failure stops the
//! capture with no effect on input delivery.
use crate::{
    filesystem,
    vfs::{AccessContext, FsError, FsResult, Kind, Location},
};
use core::fmt::{self, Write};
use gultall_core::elan::TouchpadReport;

const WINDOW_NS: u64 = 8_000_000_000;
const ARM_NS: u64 = 200_000_000;
const SAMPLE_NS: u64 = 250_000_000;
// A burst of changing reports can otherwise fill many screens in one second.
const MAX_ROWS: u8 = 64;
// Each wire tag has a four-bit contact ID.
const CONTACT_IDS: usize = 16;

pub struct Trace {
    file: Location,
    offset: u64,
    remaining: u8,
    pressed_at: Option<u64>,
    start: Option<u64>,
    last_at: u64,
    last: Option<State>,
    contacts: ContactMotion,
    pointer: u32,
}

pub struct Sample<'a> {
    pub now: u64,
    pub wire: &'a [u8],
    pub report: &'a TouchpadReport,
    pub down: bool,
    pub primary: Option<u8>,
    pub delta: (i32, i32),
    pub boundary_changed: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct State {
    clicked: bool,
    down: bool,
    tags: [u8; 5],
    primary: Option<u8>,
}

#[derive(Default)]
struct ContactMotion {
    positions: [Option<(u16, u16)>; CONTACT_IDS],
    travel: [u32; CONTACT_IDS],
}

impl ContactMotion {
    fn observe(&mut self, records: &[[u8; 5]]) {
        let mut positions = [None; CONTACT_IDS];
        for &[tag, xl, xh, yl, yh] in records {
            if tag & 2 == 0 {
                continue;
            }
            let id = usize::from(tag >> 4);
            let x = u16::from_le_bytes([xl, xh]);
            let y = u16::from_le_bytes([yl, yh]);
            positions[id] = Some((x, y));
        }
        for ((current, previous), units) in
            positions.iter().zip(self.positions).zip(&mut self.travel)
        {
            if let (Some((x, y)), Some((last_x, last_y))) = (current, previous) {
                let step = u32::from(x.abs_diff(last_x)) + u32::from(y.abs_diff(last_y));
                *units = units.saturating_add(step);
            }
        }
        self.positions = positions;
    }
}

impl Trace {
    pub fn create() -> Option<Self> {
        Self::open()
            .inspect_err(|e| crate::log!("ELAN trace setup failed: {:?}\n", e))
            .ok()
    }

    fn open() -> FsResult<Self> {
        let ctx = filesystem::context().map_err(|_| FsError::NoMemory)?;
        let root = ctx.snapshot();
        let data = match ctx
            .namespace
            .resolve(&AccessContext::Kernel, &root, b"/data")
        {
            Err(FsError::NotFound) => {
                ctx.namespace
                    .create(&AccessContext::Kernel, &root, b"data", Kind::Directory)?
            }
            result => result?,
        };
        let file = ctx.namespace.create(
            &AccessContext::Kernel,
            &data,
            b"trackpad-handoff.txt",
            Kind::File,
        )?;
        let mut trace = Self {
            file,
            offset: 0,
            remaining: MAX_ROWS,
            pressed_at: None,
            start: None,
            last_at: 0,
            last: None,
            contacts: ContactMotion::default(),
            pointer: 0,
        };
        trace.append(
            b"ELAN handoff v2: first click held 200 ms\n\
              ms raw/down tags primary out reset | id=move\n\
              tags: hex ID + flags (2=tip, 1=confident)\n\
              out: pointer pixels; move: sensor units\n\
              Both sum absolute X/Y steps since last row.\n\
              -=none, reset=seat boundary\n",
        )?;
        Ok(trace)
    }

    fn append(&mut self, text: &[u8]) -> FsResult<()> {
        let written = self.file.write(&AccessContext::Kernel, self.offset, text)?;
        self.offset += written as u64;
        if written != text.len() {
            return Err(FsError::NoMemory);
        }
        Ok(())
    }

    fn row(&mut self, text: &[u8]) {
        if self.remaining == 0 {
            return;
        }
        self.remaining -= 1;
        if let Err(error) = self.append(text) {
            self.remaining = 0;
            crate::log!("ELAN trace write stopped: {:?}\n", error);
        } else if self.remaining == 0 {
            let _ = self.append(b"Row limit reached.\n");
        }
    }

    pub fn observe(&mut self, sample: Sample<'_>) {
        if self.remaining == 0 {
            return;
        }
        let start = match self.start {
            Some(start) => start,
            None if sample.report.clicked => {
                let pressed_at = *self.pressed_at.get_or_insert(sample.now);
                if sample.now.saturating_sub(pressed_at) < ARM_NS {
                    return;
                }
                *self.start.insert(sample.now)
            }
            None => {
                self.pressed_at = None;
                return;
            }
        };
        let elapsed = sample.now.saturating_sub(start);
        if elapsed >= WINDOW_NS {
            self.row(b"Capture complete.\n");
            self.remaining = 0;
            return;
        }
        // The decoder verified the ELAN descriptor, length and record count.
        // Keep the raw tags here, including contacts it filtered from motion.
        let count = usize::from(sample.wire[3] >> 4);
        let (records, _) =
            sample.wire[6..gultall_core::elan::TOUCHPAD_INPUT_BYTES].as_chunks::<5>();
        let records = &records[..count];
        self.contacts.observe(records);
        self.pointer = self
            .pointer
            .saturating_add(sample.delta.0.unsigned_abs())
            .saturating_add(sample.delta.1.unsigned_abs());
        let mut tags = [0xff; 5];
        for (tag, record) in tags.iter_mut().zip(records) {
            *tag = record[0];
        }
        let state = State {
            clicked: sample.report.clicked,
            down: sample.down,
            tags,
            primary: sample.primary,
        };
        if self.last == Some(state)
            && !sample.boundary_changed
            && elapsed - self.last_at < SAMPLE_NS
        {
            return;
        }
        self.last = Some(state);
        self.last_at = elapsed;
        let line = self.format_row(elapsed, state, count, sample.boundary_changed);
        self.contacts.travel.fill(0);
        self.pointer = 0;
        self.row(&line.bytes[..line.len]);
    }

    fn format_row(&self, elapsed: u64, state: State, count: usize, boundary_changed: bool) -> Line {
        let mut line = Line {
            bytes: [0; 256],
            len: 0,
        };
        let primary = state
            .primary
            .map_or('-', |id| char::from(b"0123456789abcdef"[id as usize]));
        // A row fits the buffer even if all 16 IDs had u32::MAX travel.
        let _ = write!(
            line,
            "{} {}/{} ",
            elapsed / 1_000_000,
            u8::from(state.clicked),
            u8::from(state.down)
        );
        if count == 0 {
            let _ = line.write_char('-');
        }
        for tag in &state.tags[..count] {
            let _ = write!(line, "{tag:02x}");
        }
        let _ = write!(
            line,
            " {primary} {} {} |",
            self.pointer,
            u8::from(boundary_changed)
        );
        for (id, units) in self.contacts.travel.iter().enumerate() {
            if *units != 0 || self.contacts.positions[id].is_some() {
                let _ = write!(line, " {id:x}={units}");
            }
        }
        let _ = line.write_char('\n');
        line
    }
}

pub fn note(trace: &mut Option<Trace>, text: &str) {
    if let Some(trace) = trace {
        trace.contacts.positions.fill(None);
        trace.row(text.as_bytes());
    }
}

struct Line {
    bytes: [u8; 256],
    len: usize,
}

impl Write for Line {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len + text.len();
        self.bytes
            .get_mut(self.len..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}
