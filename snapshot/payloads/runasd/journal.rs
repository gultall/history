//! Ordered admission and outcome I/O. In persistent mode the cursor is
//! durable before launch. A retained admission with no outcome is indeterminate.

use crate::{
    Result,
    crc32c::crc32c,
    p,
    runas_audit::{Admission, CELL_BYTES, Cell, Cursor, Outcome, RequestId, checksum},
    status,
};

const EMPTY: Cell = [0; CELL_BYTES];
const _: () = assert!(CELL_BYTES == p::RUNAS_AUDIT_SLOT_BYTES);

/// The caller owns this extent and serializes admission and outcome writes.
pub(super) struct Journal {
    endpoint: u64,
    base: u64,
    circular: bool,
    persistent: bool,
}

impl Journal {
    pub(super) const fn new(endpoint: u64, base: u64, persistent: bool) -> Self {
        Self {
            endpoint,
            base,
            circular: false,
            persistent,
        }
    }

    const fn ring(endpoint: u64, base: u64, persistent: bool) -> Self {
        Self {
            endpoint,
            base,
            circular: true,
            persistent,
        }
    }

    fn slot(&self, offset: u64) -> u64 {
        if self.circular {
            1 + (self.base - 1 + offset) % CAPACITY
        } else {
            self.base + offset
        }
    }

    fn read_slot(&self, slot: u64) -> Result<Cell> {
        let mut bytes = EMPTY;
        match status(p::runas_audit_read(self.endpoint, slot, &mut bytes))? {
            0 | 512 => Ok(bytes),
            _ => Err(-74),
        }
    }

    fn write_slot(&self, slot: u64, cell: &Cell) -> Result<()> {
        let write = if self.persistent {
            p::runas_audit_write
        } else {
            p::runas_audit_buffer
        };
        match status(write(self.endpoint, slot, cell))? {
            512 => Ok(()),
            _ => Err(-5),
        }
    }

    fn read(&self, offset: u64) -> Result<Cell> {
        self.read_slot(self.slot(offset))
    }

    fn write(&self, offset: u64, cell: &Cell) -> Result<()> {
        self.write_slot(self.slot(offset), cell)
    }

    fn span(&self, admission: &Admission) -> Result<u64> {
        let cells = admission.path_cells().checked_add(2).ok_or(-28)?;
        let capacity = if self.circular {
            CAPACITY
        } else {
            p::RUNAS_AUDIT_SLOT_COUNT - self.base
        };
        (cells <= capacity).then_some(cells).ok_or(-28)
    }

    pub(super) fn admit(&self, admission: &Admission, path: &[u8]) -> Result<Cell> {
        if path.len() as u64 != admission.path_bytes
            || path.contains(&0)
            || checksum(path) != admission.path_checksum
        {
            return Err(-22);
        }
        self.span(admission)?;
        let header = admission.encode().ok_or(-22)?;
        if !self.circular {
            status(p::runas_audit_reserve(self.endpoint))?;
        }
        if self.read(0)? != EMPTY || self.read(1)? != EMPTY {
            return Err(-16);
        }
        for (index, chunk) in path.chunks(CELL_BYTES).enumerate() {
            let mut cell = EMPTY;
            cell[..chunk.len()].copy_from_slice(chunk);
            self.write(2 + index as u64, &cell)?;
        }
        self.write(0, &header)?;
        Ok(header)
    }

    pub(super) fn finish(&self, admission: &Cell, outcome: Outcome) -> Result<()> {
        let cell = outcome.encode(admission, p::monotonic_time()).ok_or(-22)?;
        if self.read(0)? != *admission {
            return Err(-116);
        }
        let previous = self.read(1)?;
        match Outcome::recover(admission, &previous).map_err(|_| -74)? {
            None => self.write(1, &cell),
            Some(known) if known == outcome => Ok(()),
            Some(_) => Err(-16),
        }
    }

    pub(super) fn finish_id(&self, id: RequestId, seal: [u8; 4], outcome: Outcome) -> Result<()> {
        let header = self.read(0)?;
        let record = Admission::decode(&header).ok_or(-74)?;
        if record.id != id || header[CELL_BYTES - 4..] != seal {
            return Err(-116);
        }
        self.finish(&header, outcome)
    }

    pub(super) fn recover(&self) -> Result<(Admission, Option<Outcome>)> {
        let header = self.read(0)?;
        if header == EMPTY {
            return Err(-2);
        }
        let admission = Admission::decode(&header).ok_or(-74)?;
        let end = self.span(&admission).map_err(|_| -74)?;
        let mut remaining = admission.path_bytes;
        let mut crc = u32::MAX;
        for slot in 2..end {
            let cell = self.read(slot)?;
            let used = remaining.min(CELL_BYTES as u64) as usize;
            if cell[..used].contains(&0) || cell[used..].iter().any(|&byte| byte != 0) {
                return Err(-74);
            }
            crc = crc32c(crc, &cell[..used]);
            remaining -= used as u64;
        }
        if !crc != admission.path_checksum {
            return Err(-74);
        }
        let outcome = Outcome::recover(&header, &self.read(1)?).map_err(|_| -74)?;
        Ok((admission, outcome))
    }
}

#[cfg(not(m37a_runas_small_ring_test))]
const CAPACITY: u64 = p::RUNAS_AUDIT_SLOT_COUNT - 1;
#[cfg(m37a_runas_small_ring_test)]
const CAPACITY: u64 = 12;

/// The broker's single owner serializes allocation with outcome writes. A
/// publication can precede the outcome cell, but never the cursor commit
/// that exposes its admission. Cursor transactions retire both record cells
/// and the path before reuse. Recovery traverses only committed extents.
pub(super) struct Ring {
    root: Journal,
    cursor: Cursor,
}

impl Ring {
    pub(super) fn open(endpoint: u64, persistent: bool) -> Result<Self> {
        let root = Journal::new(endpoint, 0, persistent);
        let cursor = Cursor::decode(&root.read(0)?, CAPACITY).map_err(|_| -74)?;
        Ok(Self { root, cursor })
    }

    fn commit(&mut self, cursor: Cursor) -> Result<()> {
        self.root.write(0, &cursor.encode(CAPACITY).ok_or(-74)?)?;
        self.cursor = cursor;
        Ok(())
    }

    fn extent(&self, offset: u64) -> Journal {
        Journal::ring(
            self.root.endpoint,
            1 + (self.cursor.head + offset) % CAPACITY,
            self.root.persistent,
        )
    }

    fn record(&self, offset: u64) -> Result<(Admission, Option<Outcome>, u64)> {
        let extent = self.extent(offset);
        let (admission, outcome) = extent
            .recover()
            .map_err(|e| if e == -2 { -74 } else { e })?;
        let span = extent.span(&admission)?;
        if span > self.cursor.used - offset {
            return Err(-74);
        }
        Ok((admission, outcome, span))
    }

    pub(super) fn admit(&mut self, record: &Admission, path: &[u8]) -> Result<(Journal, Cell)> {
        let needed = self.extent(0).span(record)?;
        status(p::runas_audit_reserve(self.root.endpoint))?;
        let mut removed = 0;
        while CAPACITY - self.cursor.used + removed < needed {
            let (old, outcome, span) = self.record(removed)?;
            if outcome.is_none()
                && (old.id.boot, old.id.broker) == (record.id.boot, record.id.broker)
            {
                return Err(-28);
            }
            removed += span;
        }
        if removed != 0 {
            self.commit(Cursor {
                head: (self.cursor.head + removed) % CAPACITY,
                used: self.cursor.used - removed,
            })?;
        }
        let extent = self.extent(self.cursor.used);
        extent.write(0, &EMPTY)?;
        extent.write(1, &EMPTY)?;
        let header = extent.admit(record, path)?;
        self.commit(Cursor {
            used: self.cursor.used + needed,
            ..self.cursor
        })?;
        Ok((extent, header))
    }

    pub(super) fn find(&self, id: RequestId) -> Result<(Admission, Option<Outcome>)> {
        let mut offset = 0;
        while offset < self.cursor.used {
            let extent = self.extent(offset);
            let admission = Admission::decode(&extent.read(0)?).ok_or(-74)?;
            let span = extent.span(&admission)?;
            if span > self.cursor.used - offset {
                return Err(-74);
            }
            if admission.id == id {
                return extent.recover();
            }
            offset += span;
        }
        Err(-2)
    }
}
