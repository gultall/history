//! Plain text application commands on one top-level window. Each request
//! replaces the entire list. The empty body clears the list.
use super::{Result, WINDOW_TITLE_MAX, WindowTitle, is_title_char};

pub const MAX: usize = 3;
const ENTRY: usize = 9; // u64 ID, u8 label length, followed by the UTF-8 bytes
pub const MAX_BYTES: usize = MAX * (ENTRY + WINDOW_TITLE_MAX);

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Item {
    pub id: u64,
    pub label: WindowTitle,
}

/// Validated, bounded storage shared by the compositor and shell snapshots.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Actions {
    entries: [Option<Item>; MAX],
    len: usize,
}

impl Actions {
    /// Reject malformed or ambiguous rows before publishing any of them.
    pub fn add(&mut self, id: u64, label: &[u8]) -> Result<()> {
        let text = core::str::from_utf8(label).map_err(|_| -22)?;
        if id == 0
            || text.trim().is_empty()
            || text.trim() != text
            || label.len() > WINDOW_TITLE_MAX
            || !text.chars().all(is_title_char)
            || ["Restore", "Minimize", "Maximize", "Close"]
                .iter()
                .any(|cmd| text.eq_ignore_ascii_case(cmd))
            || self
                .items()
                .any(|item| item.id == id || item.label.text().eq_ignore_ascii_case(label))
        {
            return Err(-22);
        }
        let mut title = WindowTitle {
            bytes: [0; WINDOW_TITLE_MAX],
            len: label.len(),
        };
        title.bytes[..label.len()].copy_from_slice(label);
        *self.entries.get_mut(self.len).ok_or(-22)? = Some(Item { id, label: title });
        self.len += 1;
        Ok(())
    }

    pub fn items(&self) -> impl ExactSizeIterator<Item = &Item> {
        self.entries[..self.len]
            .iter()
            .map(|entry| entry.as_ref().unwrap())
    }

    pub fn decode(mut bytes: &[u8]) -> Result<Self> {
        let mut list = Self::default();
        while !bytes.is_empty() {
            let (fields, rest) = bytes.split_first_chunk::<ENTRY>().ok_or(-22)?;
            let id = u64::from_le_bytes(fields[..8].try_into().unwrap());
            let (label, rest) = rest.split_at_checked(fields[8] as usize).ok_or(-22)?;
            list.add(id, label)?;
            bytes = rest;
        }
        Ok(list)
    }

    /// Caller supplies space for MAX_BYTES. Returns the number written.
    pub fn encode(&self, bytes: &mut [u8]) -> usize {
        let mut end = 0;
        for item in self.items() {
            let label = item.label.text();
            bytes[end..end + 8].copy_from_slice(&item.id.to_le_bytes());
            bytes[end + 8] = label.len() as u8;
            end += ENTRY;
            bytes[end..end + label.len()].copy_from_slice(label);
            end += label.len();
        }
        end
    }
}

#[derive(Clone, Copy, Default)]
pub struct Registration {
    pub revision: u64,
    pub actions: Actions,
}

impl Registration {
    /// Advance under the scene lock. Even an empty list retires the old revision.
    pub fn replace(&mut self, revision: u64, actions: Actions) -> Result<()> {
        if revision <= self.revision {
            return Err(-22);
        }
        *self = Self { revision, actions };
        Ok(())
    }

    pub fn permits(&self, revision: u64, id: u64) -> bool {
        self.revision == revision && self.actions.items().any(|item| item.id == id)
    }
}

#[test]
fn clear_and_replacement_retire_even_reused_action_ids() {
    let mut published = Registration::default();
    let mut list = Actions::default();
    list.add(1, b"New Tab").unwrap();
    assert_eq!(published.replace(0, list), Err(-22));
    published.replace(1, list).unwrap();
    assert!(published.permits(1, 1));
    assert!(!published.permits(1, 2));
    let mut replacement = Actions::default();
    replacement.add(1, b"New Window").unwrap();
    assert_eq!(published.replace(1, replacement), Err(-22));
    published.replace(2, replacement).unwrap();
    assert!(!published.permits(1, 1));
    assert!(published.permits(2, 1));
    published.replace(3, Actions::default()).unwrap();
    assert!(!published.permits(2, 1));
    assert!(!published.permits(3, 1));
}

#[test]
fn action_wire_rejects_malformed_and_ambiguous_rows() {
    let mut actions = Actions::default();
    assert!(Actions::decode(&[]).unwrap().items().len() == 0);
    for label in [
        b"".as_slice(),
        b"\xff",
        b"Foo\nBar",
        b" ",
        b" Close",
        b"mInimize",
        "a\u{202e}".as_bytes(),
        &[b'x'; WINDOW_TITLE_MAX + 1],
    ] {
        assert_eq!(actions.add(1, label), Err(-22));
    }
    assert_eq!(actions.add(0, b"Tab"), Err(-22));
    for id in 1..=MAX {
        actions
            .add(id as u64, &[b'a' + id as u8; WINDOW_TITLE_MAX])
            .unwrap();
    }
    let mut bytes = [0; MAX_BYTES + ENTRY + 1];
    assert_eq!(actions.encode(&mut bytes), MAX_BYTES);
    assert!(Actions::decode(&bytes[..MAX_BYTES]).unwrap() == actions);
    assert!(Actions::decode(&bytes[..MAX_BYTES - 1]).is_err());
    bytes[MAX_BYTES] = 4;
    bytes[MAX_BYTES + 8] = 1;
    bytes[MAX_BYTES + ENTRY] = b'z';
    assert!(Actions::decode(&bytes).is_err());
    bytes[ENTRY + WINDOW_TITLE_MAX] = 1;
    assert!(Actions::decode(&bytes[..MAX_BYTES]).is_err());
}
