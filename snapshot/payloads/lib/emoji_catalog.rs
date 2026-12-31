//! Unicode 17 presentation forms and stable IDs for the bundled artwork.
#![allow(dead_code)] // Consumers use the catalog, matching, or streaming interface.

#[path = "../../vendor/noto-emoji/catalog.rs"]
#[rustfmt::skip]
mod data;

pub(crate) const HEADER: [u8; 16] = data::HEADER;
pub(crate) const MAX_FORM_BYTES: usize = data::MAX_FORM_BYTES;
pub(crate) const SIZE: usize = data::SIZE;

/// An artwork ID is one-based. Zero is the text fallback.
pub(crate) fn entry(id: u16) -> Option<(&'static str, &'static str)> {
    data::ENTRIES.get(usize::from(id.checked_sub(1)?)).copied()
}

pub(crate) fn entries() -> impl Iterator<Item = (u16, &'static str)> {
    data::ENTRIES
        .iter()
        .enumerate()
        .map(|(i, &(_, name))| ((i + 1) as u16, name))
}

pub(crate) const fn count() -> usize {
    data::ENTRIES.len()
}

fn form(text: &str) -> Option<(&'static str, u16)> {
    data::FORMS
        .get(data::FORMS.partition_point(|&(form, _)| form < text))
        .copied()
}

pub(crate) fn exact(text: &str) -> u16 {
    form(text)
        .filter(|(form, _)| *form == text)
        .map_or(0, |(_, id)| id)
}

pub(crate) fn across(parts: [&[u8]; 2]) -> u16 {
    let mut bytes = [0; MAX_FORM_BYTES];
    let split = parts[0].len();
    let end = split + parts[1].len();
    if end <= 1 || end > bytes.len() {
        return 0;
    }
    bytes[..split].copy_from_slice(parts[0]);
    bytes[split..end].copy_from_slice(parts[1]);
    core::str::from_utf8(&bytes[..end]).map_or(0, exact)
}

#[derive(Clone, Copy)]
pub(crate) struct Candidate {
    bytes: [u8; MAX_FORM_BYTES],
    len: usize,
}

impl Default for Candidate {
    fn default() -> Self {
        Self {
            bytes: [0; MAX_FORM_BYTES],
            len: 0,
        }
    }
}

impl Candidate {
    pub(crate) fn clear(&mut self) {
        self.len = 0;
    }

    pub(crate) fn active(&self) -> bool {
        self.len != 0
    }

    /// A valid prefix returns an optional artwork ID, with zero for an
    /// incomplete form. A rejected scalar leaves the candidate unchanged.
    pub(crate) fn extend(&mut self, ch: char) -> Option<u16> {
        if self.len == 0 && ch.is_ascii() && !matches!(ch, '#' | '*' | '0'..='9') {
            return None;
        }
        let end = self.len + ch.len_utf8();
        if end > self.bytes.len() {
            return None;
        }
        ch.encode_utf8(&mut self.bytes[self.len..end]);
        let text = core::str::from_utf8(&self.bytes[..end]).ok()?;
        let (form, id) = form(text).filter(|(form, _)| form.starts_with(text))?;
        self.len = end;
        Some(if form == text { id } else { 0 })
    }
}
