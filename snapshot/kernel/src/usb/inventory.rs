//! Observed identities keyed by controller and topology.
use super::xhci::Path;
use crate::{heap::Owned, sync::Lock};

// USB string descriptors carry at most 126 UTF-16 code units. Allow three
// UTF-8 bytes per unit, including replacement for unpaired surrogates.
#[derive(Clone, Copy)]
pub(crate) struct Name {
    bytes: [u8; 378],
    len: usize,
}

impl Name {
    pub(super) fn decode(bytes: &[u8]) -> Option<Self> {
        let (&size, tail) = bytes.split_first()?;
        if usize::from(size) != bytes.len() || tail.first() != Some(&3) {
            return None;
        }
        let (words, remainder) = tail[1..].as_chunks::<2>();
        if !remainder.is_empty() || words.len() > 126 {
            return None;
        }
        let mut name = Self {
            bytes: [0; 378],
            len: 0,
        };
        for c in char::decode_utf16(words.iter().copied().map(u16::from_le_bytes)) {
            let c = c.unwrap_or(char::REPLACEMENT_CHARACTER);
            let c = if c.is_control() { ' ' } else { c };
            let mut storage = [0; 4];
            let text = c.encode_utf8(&mut storage);
            let end = name.len + text.len();
            name.bytes[name.len..end].copy_from_slice(text.as_bytes());
            name.len = end;
        }
        Some(name)
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Device {
    pub controller: u32,
    pub vendor: u16,
    pub product: u16,
    pub manufacturer: Option<Name>,
    pub name: Option<Name>,
    pub speed: &'static str,
    pub kind: &'static str,
    pub transport: Option<&'static str>,
}

struct Entry {
    path: Path,
    device: Device,
    next: Option<Owned<Entry>>,
}

static DEVICES: Lock<Option<Owned<Entry>>> = Lock::new(None);

pub(super) fn set(path: Path, device: Device) -> Result<(), gultall_core::Error> {
    {
        let mut devices = DEVICES.lock();
        let mut at = &mut *devices;
        while let Some(entry) = at.as_mut() {
            if entry.device.controller == device.controller && entry.path == path {
                entry.device = device;
                return Ok(());
            }
            at = &mut entry.next;
        }
    }
    // Each controller owner is the only writer for its paths. Allocate
    // outside the inventory lock so readers never wait on the allocator.
    let mut entry = Owned::new(Entry {
        path,
        device,
        next: None,
    })?;
    let mut devices = DEVICES.lock();
    entry.next = devices.take();
    *devices = Some(entry);
    Ok(())
}

pub(super) fn remove(controller: u32, subtree: Option<Path>) {
    loop {
        let removed = {
            let mut devices = DEVICES.lock();
            let mut at = &mut *devices;
            while at.as_ref().is_some_and(|entry| {
                entry.device.controller != controller
                    || subtree.is_some_and(|path| !path.contains(entry.path))
            }) {
                at = &mut at.as_mut().unwrap().next;
            }
            let Some(mut removed) = at.take() else { return };
            *at = removed.next.take();
            removed
        };
        drop(removed);
    }
}

// Encode the segment-zero requester and path in the cursor so changes to
// earlier rows cannot shift later rows.
pub(crate) fn next(after: usize) -> Option<(usize, Path, Device)> {
    let devices = DEVICES.lock();
    core::iter::successors(devices.as_deref(), |entry| entry.next.as_deref())
        .map(|entry| {
            (
                ((entry.device.controller as usize) << 20)
                    | (usize::from(entry.path.root) << 20)
                    | entry.path.route as usize,
                entry.path,
                entry.device,
            )
        })
        .filter(|&(key, _, _)| key > after)
        .min_by_key(|&(key, _, _)| key)
}
