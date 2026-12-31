//! Independent bounded refusal ring. Only the committed cursor makes a span
//! visible. Eviction commits the discarded prefix and its overflow summary
//! together, before either the old header or the old payload is overwritten.

use super::{
    Result, p,
    runas_audit::{CELL_BYTES, Cell, EventTime, Refusal, RefusalCursor, checksum},
    status,
};

const CAPACITY: u64 = p::RUNAS_DENIAL_SLOT_COUNT - 1;

fn read(endpoint: u64, slot: u64) -> Result<Cell> {
    let mut cell = [0; CELL_BYTES];
    match status(p::runas_denial_read(endpoint, slot, &mut cell))? {
        0 | 512 => Ok(cell),
        _ => Err(-74),
    }
}

fn slot(head: u64, offset: u64) -> u64 {
    1 + (head + offset) % CAPACITY
}

pub(super) fn record(
    endpoint: u64,
    refusal: &Refusal,
    bytes: &[u8],
    persistent: bool,
) -> Result<()> {
    let span = refusal.cells().ok_or(-22)?;
    if refusal.name_bytes.checked_add(refusal.path_bytes) != Some(bytes.len() as u64)
        || checksum(bytes) != refusal.checksum
        || bytes.contains(&0)
    {
        return Err(-22);
    }
    let header = refusal.encode().ok_or(-22)?;
    status(p::runas_audit_reserve(endpoint))?;
    let mut cursor = RefusalCursor::decode(&read(endpoint, 0)?, CAPACITY).map_err(|_| -74)?;
    let store = if persistent {
        p::runas_denial_write
    } else {
        p::runas_denial_buffer
    };
    let write = |slot, cell: &Cell| match status(store(endpoint, slot, cell))? {
        512 => Ok(()),
        _ => Err(-5),
    };
    let commit = |cursor: RefusalCursor| write(0, &cursor.encode(CAPACITY).ok_or(-74)?);
    if span > CAPACITY {
        cursor.rotate(EventTime {
            boot: refusal.id.boot,
            ns: refusal.event_ns,
        });
        return commit(cursor);
    }
    let mut removed = 0;
    while CAPACITY - cursor.ring.used + removed < span {
        let old = Refusal::decode(&read(endpoint, slot(cursor.ring.head, removed))?).ok_or(-74)?;
        let remaining = old.cells().ok_or(-74)?;
        if remaining > cursor.ring.used - removed {
            return Err(-74);
        }
        removed += remaining;
        cursor.rotate(EventTime {
            boot: old.id.boot,
            ns: old.event_ns,
        });
    }
    if removed != 0 {
        cursor.ring.head = (cursor.ring.head + removed) % CAPACITY;
        cursor.ring.used -= removed;
        commit(cursor)?;
    }
    let start = cursor.ring.used;
    for (index, chunk) in bytes.chunks(CELL_BYTES).enumerate() {
        let mut cell = [0; CELL_BYTES];
        cell[..chunk.len()].copy_from_slice(chunk);
        write(slot(cursor.ring.head, start + 1 + index as u64), &cell)?;
    }
    write(slot(cursor.ring.head, start), &header)?;
    cursor.ring.used += span;
    commit(cursor)
}
