//! Native runas launch journal format. The admission cell commits previously
//! stored path cells. A separate outcome cell binds to that exact admission.
//! All-zero headers and outcome cells represent unused and pending cells.

use crate::crc32c::crc32c;

pub const CELL_BYTES: usize = 512;
pub type Cell = [u8; CELL_BYTES];
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Corrupt;
const SEAL: usize = CELL_BYTES - 4;
const ADMISSION: &[u8; 8] = b"PNGRNA01";
const OUTCOME: &[u8; 8] = b"PNGRNO01";
const RING: &[u8; 8] = b"PNGRNR01";

/// The ordered allocation of committed launch records. Cell zero contains
/// this cursor, and the remaining cells form a circular extent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cursor {
    pub head: u64,
    pub used: u64,
}

impl Cursor {
    pub fn encode(self, capacity: u64) -> Option<Cell> {
        if self.head >= capacity || self.used > capacity {
            return None;
        }
        let mut cell = [0; CELL_BYTES];
        cell[..8].copy_from_slice(RING);
        put(&mut cell, 8, self.head);
        put(&mut cell, 16, self.used);
        seal(&mut cell);
        Some(cell)
    }

    pub fn decode(cell: &Cell, capacity: u64) -> Result<Self, Corrupt> {
        if cell == &[0; CELL_BYTES] {
            return Ok(Self::default());
        }
        let value = Self {
            head: get(cell, 8),
            used: get(cell, 16),
        };
        if &cell[..8] != RING
            || !sealed(cell)
            || value.head >= capacity
            || value.used > capacity
            || cell[24..SEAL].iter().any(|&byte| byte != 0)
        {
            return Err(Corrupt);
        }
        Ok(value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RequestId {
    pub boot: [u8; 16],
    pub broker: u64,
    pub sequence: u64,
}

impl RequestId {
    pub fn to_bytes(self) -> [u8; 32] {
        let mut bytes = [0; 32];
        self.write(&mut bytes);
        bytes
    }

    pub fn from_bytes(bytes: &[u8; 32]) -> Option<Self> {
        Self::read(bytes)
    }

    fn valid(self) -> bool {
        self.boot != [0; 16] && self.broker != 0 && self.sequence != 0
    }

    fn write(self, dst: &mut [u8]) {
        dst[..16].copy_from_slice(&self.boot);
        put(dst, 16, self.broker);
        put(dst, 24, self.sequence);
    }

    fn read(src: &[u8]) -> Option<Self> {
        let id = Self {
            boot: src[..16].try_into().ok()?,
            broker: get(src, 16),
            sequence: get(src, 24),
        };
        id.valid().then_some(id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u64)]
pub enum Verification {
    Waived = 1,
    Fresh = 2,
    Cached = 3,
}

/// A boot-relative clock is always present. UTC seconds are optional when
/// the hardware clock is unavailable. The path cells store exact raw bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Admission {
    pub id: RequestId,
    pub parent: Option<RequestId>,
    pub session: u64,
    pub terminal: u64,
    pub client: u64,
    pub event_ns: u64,
    pub utc_seconds: Option<i64>,
    pub policy: u64,
    pub verification: Verification,
    pub origin: [u8; 16],
    pub caller: [u8; 16],
    pub target: [u8; 16],
    pub path_bytes: u64,
    pub path_checksum: u32,
}

impl Admission {
    fn valid(&self) -> bool {
        self.id.valid()
            && self.parent.is_none_or(|parent| {
                parent.valid() && parent != self.id && parent.boot == self.id.boot
            })
            && self.session != 0
            && self.client != 0
            && self.policy != 0
            && self.origin != [0; 16]
            && self.caller != [0; 16]
            && self.target != [0; 16]
            && self.path_bytes != 0
            && self.utc_seconds != Some(i64::MIN)
    }

    /// Path cells immediately follow the outcome cell. Only the counted
    /// prefix of the last path cell is significant and its padding is zero.
    pub fn path_cells(&self) -> u64 {
        self.path_bytes.div_ceil(CELL_BYTES as u64)
    }

    pub fn encode(&self) -> Option<Cell> {
        if !self.valid() {
            return None;
        }
        let mut cell = [0; CELL_BYTES];
        cell[..8].copy_from_slice(ADMISSION);
        self.id.write(&mut cell[8..40]);
        if let Some(parent) = self.parent {
            parent.write(&mut cell[40..72]);
        }
        for (word, value) in [
            self.session,
            self.terminal,
            self.client,
            self.event_ns,
            self.utc_seconds.unwrap_or(i64::MIN) as u64,
            self.policy,
            self.verification as u64,
        ]
        .into_iter()
        .enumerate()
        {
            put(&mut cell, 72 + word * 8, value);
        }
        cell[128..144].copy_from_slice(&self.origin);
        cell[144..160].copy_from_slice(&self.caller);
        cell[160..176].copy_from_slice(&self.target);
        put(&mut cell, 176, self.path_bytes);
        cell[184..188].copy_from_slice(&self.path_checksum.to_le_bytes());
        seal(&mut cell);
        Some(cell)
    }

    pub fn decode(cell: &Cell) -> Option<Self> {
        if &cell[..8] != ADMISSION || !sealed(cell) || cell[188..SEAL].iter().any(|&b| b != 0) {
            return None;
        }
        let utc = get(cell, 104) as i64;
        let record = Self {
            id: RequestId::read(&cell[8..40])?,
            parent: if cell[40..72] == [0; 32] {
                None
            } else {
                Some(RequestId::read(&cell[40..72])?)
            },
            session: get(cell, 72),
            terminal: get(cell, 80),
            client: get(cell, 88),
            event_ns: get(cell, 96),
            utc_seconds: (utc != i64::MIN).then_some(utc),
            policy: get(cell, 112),
            verification: match get(cell, 120) {
                1 => Verification::Waived,
                2 => Verification::Fresh,
                3 => Verification::Cached,
                _ => return None,
            },
            origin: cell[128..144].try_into().ok()?,
            caller: cell[144..160].try_into().ok()?,
            target: cell[160..176].try_into().ok()?,
            path_bytes: get(cell, 176),
            path_checksum: dword(cell, 184),
        };
        record.valid().then_some(record)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Launched(u64),
    NotLaunched(i64),
}

impl Outcome {
    pub fn encode(self, admission: &Cell, event_ns: u64) -> Option<Cell> {
        let record = Admission::decode(admission)?;
        let (kind, value) = match self {
            Self::Launched(pid) if pid != 0 && pid <= i64::MAX as u64 => (1u32, pid),
            Self::NotLaunched(errno) if (-4095..=-1).contains(&errno) => (2, errno as u64),
            _ => return None,
        };
        let mut cell = [0; CELL_BYTES];
        cell[..8].copy_from_slice(OUTCOME);
        record.id.write(&mut cell[8..40]);
        cell[40..44].copy_from_slice(&admission[SEAL..]);
        cell[44..48].copy_from_slice(&kind.to_le_bytes());
        put(&mut cell, 48, value);
        put(&mut cell, 56, event_ns);
        seal(&mut cell);
        Some(cell)
    }

    /// An empty outcome is a durable admission with indeterminate result.
    /// A malformed or unrelated nonempty outcome is a storage error.
    pub fn recover(admission: &Cell, outcome: &Cell) -> Result<Option<Self>, Corrupt> {
        let record = Admission::decode(admission).ok_or(Corrupt)?;
        if outcome == &[0; CELL_BYTES] {
            return Ok(None);
        }
        if &outcome[..8] != OUTCOME
            || !sealed(outcome)
            || RequestId::read(&outcome[8..40]) != Some(record.id)
            || outcome[40..44] != admission[SEAL..]
            || outcome[64..SEAL].iter().any(|&b| b != 0)
        {
            return Err(Corrupt);
        }
        let value = get(outcome, 48);
        match (dword(outcome, 44), value as i64) {
            (1, 1..) => Ok(Some(Self::Launched(value))),
            (2, errno @ -4095..=-1) => Ok(Some(Self::NotLaunched(errno))),
            _ => Err(Corrupt),
        }
    }
}

pub fn checksum(bytes: &[u8]) -> u32 {
    !crc32c(u32::MAX, bytes)
}

fn get(src: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(src[at..at + 8].try_into().unwrap())
}

fn put(dst: &mut [u8], at: usize, word: u64) {
    dst[at..at + 8].copy_from_slice(&word.to_le_bytes());
}

fn dword(src: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(src[at..at + 4].try_into().unwrap())
}

fn seal(cell: &mut Cell) {
    let crc = checksum(&cell[..SEAL]);
    cell[SEAL..].copy_from_slice(&crc.to_le_bytes());
}

fn sealed(cell: &Cell) -> bool {
    checksum(&cell[..SEAL]) == dword(cell, SEAL)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_validates_zero_full_wrap_and_checksum() {
        const CAPACITY: u64 = 17;
        let wrapped = Cursor {
            head: 16,
            used: CAPACITY,
        };
        let mut cell = wrapped.encode(CAPACITY).unwrap();
        assert_eq!(Cursor::decode(&cell, CAPACITY), Ok(wrapped));
        assert_eq!(
            Cursor::decode(&[0; CELL_BYTES], CAPACITY),
            Ok(Cursor::default())
        );
        cell[36] ^= 1;
        assert_eq!(Cursor::decode(&cell, CAPACITY), Err(Corrupt));
        assert!(
            Cursor {
                head: CAPACITY,
                ..wrapped
            }
            .encode(CAPACITY)
            .is_none()
        );
        assert!(
            Cursor {
                used: CAPACITY + 1,
                ..wrapped
            }
            .encode(CAPACITY)
            .is_none()
        );
    }

    fn admission() -> Admission {
        let id = RequestId {
            boot: [7; 16],
            broker: 42,
            sequence: 2,
        };
        Admission {
            id,
            parent: Some(RequestId { sequence: 1, ..id }),
            session: 10,
            terminal: 11,
            client: 12,
            event_ns: 13,
            utc_seconds: None,
            policy: 14,
            verification: Verification::Fresh,
            origin: [1; 16],
            caller: [2; 16],
            target: [3; 16],
            path_bytes: 513,
            path_checksum: checksum(&[5; 513]),
        }
    }

    #[test]
    fn validates_portable_records_and_distinguishes_missing_outcomes() {
        let record = admission();
        let cell = record.encode().unwrap();
        assert_eq!(record.path_cells(), 2);
        assert_eq!(Admission::decode(&cell), Some(record));
        assert_eq!(Outcome::recover(&cell, &[0; CELL_BYTES]), Ok(None));
        for outcome in [Outcome::Launched(15), Outcome::NotLaunched(-110)] {
            let result = outcome.encode(&cell, 20).unwrap();
            assert_eq!(Outcome::recover(&cell, &result), Ok(Some(outcome)));
        }
    }

    #[test]
    fn rejects_corruption_and_outcomes_from_another_admission() {
        let mut record = admission();
        let mut cell = record.encode().unwrap();
        let mut result = Outcome::Launched(15).encode(&cell, 20).unwrap();
        record.policy += 1;
        assert_eq!(
            Outcome::recover(&record.encode().unwrap(), &result),
            Err(Corrupt)
        );
        result[60] ^= 1;
        assert_eq!(Outcome::recover(&cell, &result), Err(Corrupt));
        cell[10] ^= 1;
        assert_eq!(Outcome::recover(&cell, &[0; CELL_BYTES]), Err(Corrupt));
        record.parent = Some(record.id);
        assert_eq!(record.encode(), None);
    }
}

const REFUSAL: &[u8; 8] = b"PNGRND01";
const REFUSAL_RING: &[u8; 8] = b"PNGRNF01";

#[derive(Clone, Copy)]
pub struct Refusal {
    pub id: RequestId,
    pub parent: Option<RequestId>,
    pub session: u64,
    pub terminal: u64,
    pub client: u64,
    pub origin: [u8; 16],
    pub caller: [u8; 16],
    pub event_ns: u64,
    pub utc_seconds: Option<i64>,
    pub policy: u64,
    pub name_bytes: u64,
    pub path_bytes: u64,
    pub checksum: u32,
    /// 1 policy or target denial, 2 credential failure or cancellation.
    pub kind: u32,
    pub error: i64,
}

impl Refusal {
    pub fn cells(&self) -> Option<u64> {
        Some(
            1 + self
                .name_bytes
                .checked_add(self.path_bytes)?
                .div_ceil(CELL_BYTES as u64),
        )
    }

    pub fn encode(&self) -> Option<Cell> {
        if !self.id.valid()
            || self
                .parent
                .is_some_and(|id| !id.valid() || id.boot != self.id.boot || id == self.id)
            || self.session == 0
            || self.client == 0
            || self.origin == [0; 16]
            || self.caller == [0; 16]
            || self.name_bytes == 0
            || self.path_bytes == 0
            || self.utc_seconds == Some(i64::MIN)
            || !(1..=2).contains(&self.kind)
            || !(-4095..=-1).contains(&self.error)
            || self.cells().is_none()
        {
            return None;
        }
        let mut cell = [0; CELL_BYTES];
        cell[..8].copy_from_slice(REFUSAL);
        self.id.write(&mut cell[8..40]);
        if let Some(parent) = self.parent {
            parent.write(&mut cell[40..72]);
        }
        cell[72..88].copy_from_slice(&self.origin);
        cell[88..104].copy_from_slice(&self.caller);
        for (index, value) in [
            self.session,
            self.terminal,
            self.client,
            self.event_ns,
            self.utc_seconds.unwrap_or(i64::MIN) as u64,
            self.policy,
            self.name_bytes,
            self.path_bytes,
            self.error as u64,
        ]
        .into_iter()
        .enumerate()
        {
            put(&mut cell, 104 + index * 8, value);
        }
        cell[176..180].copy_from_slice(&self.kind.to_le_bytes());
        cell[180..184].copy_from_slice(&self.checksum.to_le_bytes());
        seal(&mut cell);
        Some(cell)
    }

    pub fn decode(cell: &Cell) -> Option<Self> {
        if &cell[..8] != REFUSAL || !sealed(cell) || cell[184..SEAL].iter().any(|&byte| byte != 0) {
            return None;
        }
        let utc = get(cell, 136) as i64;
        let record = Self {
            id: RequestId::read(&cell[8..40])?,
            parent: if cell[40..72] == [0; 32] {
                None
            } else {
                Some(RequestId::read(&cell[40..72])?)
            },
            origin: cell[72..88].try_into().ok()?,
            caller: cell[88..104].try_into().ok()?,
            session: get(cell, 104),
            terminal: get(cell, 112),
            client: get(cell, 120),
            event_ns: get(cell, 128),
            utc_seconds: (utc != i64::MIN).then_some(utc),
            policy: get(cell, 144),
            name_bytes: get(cell, 152),
            path_bytes: get(cell, 160),
            error: get(cell, 168) as i64,
            kind: dword(cell, 176),
            checksum: dword(cell, 180),
        };
        record.encode().map(|_| record)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EventTime {
    pub boot: [u8; 16],
    pub ns: u64,
}

/// Overflow describes the discarded prefix in eviction order. Boot IDs
/// disambiguate monotonic times across boots. A saturated count stays full.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RefusalCursor {
    pub ring: Cursor,
    pub dropped: u64,
    pub first: EventTime,
    pub last: EventTime,
}

impl RefusalCursor {
    pub fn rotate(&mut self, time: EventTime) {
        if self.dropped == 0 {
            self.first = time;
        }
        self.dropped = self.dropped.saturating_add(1);
        self.last = time;
    }

    pub fn encode(self, capacity: u64) -> Option<Cell> {
        let mut cell = self.ring.encode(capacity)?;
        cell[..8].copy_from_slice(REFUSAL_RING);
        put(&mut cell, 24, self.dropped);
        cell[32..48].copy_from_slice(&self.first.boot);
        put(&mut cell, 48, self.first.ns);
        cell[56..72].copy_from_slice(&self.last.boot);
        put(&mut cell, 72, self.last.ns);
        seal(&mut cell);
        Some(cell)
    }

    pub fn decode(cell: &Cell, capacity: u64) -> Result<Self, Corrupt> {
        if cell == &[0; CELL_BYTES] {
            return Ok(Self::default());
        }
        if &cell[..8] != REFUSAL_RING
            || !sealed(cell)
            || cell[80..SEAL].iter().any(|&byte| byte != 0)
        {
            return Err(Corrupt);
        }
        let cursor = Self {
            ring: Cursor {
                head: get(cell, 8),
                used: get(cell, 16),
            },
            dropped: get(cell, 24),
            first: EventTime {
                boot: cell[32..48].try_into().unwrap(),
                ns: get(cell, 48),
            },
            last: EventTime {
                boot: cell[56..72].try_into().unwrap(),
                ns: get(cell, 72),
            },
        };
        if cursor.ring.encode(capacity).is_none()
            || if cursor.dropped == 0 {
                cursor.first != EventTime::default() || cursor.last != EventTime::default()
            } else {
                cursor.first.boot == [0; 16] || cursor.last.boot == [0; 16]
            }
        {
            return Err(Corrupt);
        }
        Ok(cursor)
    }
}
