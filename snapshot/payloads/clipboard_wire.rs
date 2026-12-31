//! Session clipboard transport. Wire integers are little-endian. Item MIME
//! names are canonical and strictly increasing, allowing linear validation
//! and exact matching without building a second descriptor table.
#![allow(dead_code)]
use crate::desktop::{HEADER, decode, header};

pub(crate) const CONNECT: u64 = 33;
pub(crate) const PACKET: usize = 64 * 1024;
pub(crate) const TEXT: &[u8] = b"text/plain;charset=utf-8";
pub(crate) const URI_LIST: &[u8] = b"text/uri-list";
pub(crate) const PNG: &[u8] = b"image/png";
pub(crate) const FILE_TRANSFER: &[u8] = b"application/x-gultall-file-transfer";
pub(crate) const BEGIN: u64 = 1;
pub(crate) const APPEND: u64 = 2;
pub(crate) const COMMIT: u64 = 3;
pub(crate) const QUERY: u64 = 4;
pub(crate) const READ: u64 = 5;
pub(crate) const LIST: u64 = 6;
pub(crate) const DROP: u64 = 7;
pub(crate) const CLEAR: u64 = 8;
pub(crate) const CLAIM_MOVE: u64 = 9;
pub(crate) const SETTINGS: u64 = 10;
pub(crate) const RESIZE: u64 = 11;
pub(crate) const SET_BREAKS: u64 = 12;

pub(crate) fn reply(request: u64, status: i64, packet: &mut [u8]) {
    packet[..HEADER].copy_from_slice(&header(request, status as u64, 0));
}

pub(crate) fn request(packet: &[u8]) -> Option<(u64, u64, u64, &[u8])> {
    let (operation, id, argument) = decode(packet)?;
    (id != 0).then_some((operation, id, argument, &packet[HEADER..]))
}

pub(crate) fn word(bytes: &[u8], index: usize) -> Option<u64> {
    Some(u64::from_le_bytes(*bytes.as_chunks::<8>().0.get(index)?))
}

pub(crate) fn put(packet: &mut [u8], index: usize, value: u64) {
    packet.as_chunks_mut::<8>().0[index] = value.to_le_bytes();
}

pub(crate) struct Representation<'a> {
    pub(crate) mime: &'a [u8],
    pub(crate) bytes: &'a [u8],
}

fn representation(raw: &mut &[u8]) -> Option<(usize, usize)> {
    let name = usize::try_from(word(raw, 0)?).ok()?;
    let content = usize::try_from(word(raw, 1)?).ok()?;
    let all = 16usize.checked_add(name)?.checked_add(content)?;
    if raw.len() < all {
        return None;
    }
    *raw = &raw[all..];
    Some((name, content))
}

pub(crate) fn representations(mut bytes: &[u8]) -> impl Iterator<Item = Representation<'_>> {
    core::iter::from_fn(move || {
        let original = bytes;
        let (name, content) = representation(&mut bytes)?;
        Some(Representation {
            mime: &original[16..16 + name],
            bytes: &original[16 + name..16 + name + content],
        })
    })
}

fn token(name: &[u8]) -> bool {
    !name.is_empty()
        && name
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"!#$%&'*+-.^_`|~".contains(b))
}

fn canonical(mime: &[u8]) -> bool {
    let mut parts = mime.split(|&b| b == b';');
    let Some(media) = parts.next() else {
        return false;
    };
    let Some(separator) = media.iter().position(|&b| b == b'/') else {
        return false;
    };
    if !token(&media[..separator]) || !token(&media[separator + 1..]) {
        return false;
    }
    let mut previous: &[u8] = b"";
    for parameter in parts {
        let Some(separator) = parameter.iter().position(|&b| b == b'=') else {
            return false;
        };
        let name = &parameter[..separator];
        if !token(name) || !token(&parameter[separator + 1..]) || name <= previous {
            return false;
        }
        previous = name;
    }
    true
}

pub(crate) fn valid_item(mut raw: &[u8]) -> bool {
    let mut previous: &[u8] = b"";
    while !raw.is_empty() {
        let original = raw;
        let Some((name, _)) = representation(&mut raw) else {
            return false;
        };
        let mime = &original[16..16 + name];
        if mime.len() > PACKET - HEADER - 64 || mime <= previous || !canonical(mime) {
            return false;
        }
        previous = mime;
    }
    !previous.is_empty()
}
