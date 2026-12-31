//! Folder-local selection and the shipped gallery. Inputs are opened without
//! following the final component and thumbnails never retain decoder canvases.
use super::model::{Listing, child, component};
use crate::{
    buffer::Buffer,
    desktop::Result,
    fs,
    launcher_descriptor::{bytes, read_bounded},
    thumbnail::thumbnail,
};
use core::sync::atomic::AtomicBool;
use gultall_settings::Settings;
use gultall_syscall as p;

const MANIFEST: &[u8] = b".folder.jsonc";
pub(super) const GLOBAL: &[u8] = b"/usr/icons";
const MAX_MANIFEST: usize = 64 * 1024;
const MAX_ENCODED: usize = 4 * 1024 * 1024;
pub(super) use crate::thumbnail::{SIDE, Thumb};

pub(super) enum Choice {
    Local(Buffer<u8>),
    Global(Buffer<u8>),
    Default,
}

use crate::associations::valid_icon as global_id;

fn manifest(folder: &[u8]) -> Result<Option<Settings>> {
    let path = child(folder, MANIFEST)?;
    let file = match fs::open(&path, p::FS_REGULAR | p::FS_NOFOLLOW, p::FS_READ, None) {
        Ok(file) => file,
        Err(-2) => return Ok(None),
        Err(error) => return Err(error),
    };
    Settings::from_jsonc(&read_bounded(&file, MAX_MANIFEST)?).map(Some)
}

pub(super) fn choice(folder: &[u8]) -> Result<Choice> {
    let Some(record) = manifest(folder)? else {
        return Ok(Choice::Default);
    };
    if let Ok(Some(name)) = record.string("icon") {
        return if component(name) {
            Ok(Choice::Local(bytes(&[name])?))
        } else {
            Err(-22)
        };
    }
    if let Some(global) = record.object("icon")? {
        let id = global
            .string("global")?
            .filter(|id| global_id(id))
            .ok_or(-22)?;
        return Ok(Choice::Global(bytes(&[id])?));
    }
    Ok(Choice::Default)
}

fn quote(name: &[u8], data: &mut Buffer<u8>) -> Result<()> {
    core::str::from_utf8(name).map_err(|_| -22)?;
    data.append(b"\"")?;
    for b in name.iter().copied() {
        match b {
            b'"' | b'\\' => data.append(&[b'\\', b])?,
            0..=31 => {
                let hex = b"0123456789abcdef";
                data.append(&[
                    b'\\',
                    b'u',
                    b'0',
                    b'0',
                    hex[usize::from(b >> 4)],
                    hex[usize::from(b & 15)],
                ])?;
            }
            _ => data.append(&[b])?,
        }
    }
    data.append(b"\"")
}

pub(super) fn save(folder: &[u8], selection: &Choice) -> Result<()> {
    let mut encoded = Buffer::new();
    match selection {
        Choice::Local(name) => {
            local(folder, name)?;
            quote(name, &mut encoded)?;
        }
        Choice::Global(id) => {
            global(id)?;
            encoded.append(b"{\"global\":")?;
            quote(id, &mut encoded)?;
            encoded.append(b"}")?;
        }
        Choice::Default => {}
    }
    let path = child(folder, MANIFEST)?;
    let existing = match fs::open(
        &path,
        p::FS_REGULAR | p::FS_NOFOLLOW,
        p::FS_READ | p::FS_WRITE | p::FS_METADATA,
        None,
    ) {
        Ok(file) => {
            let meta = fs::stat(&file)?;
            let expected = (meta.instance, meta.inode);
            let record = Settings::from_jsonc(&read_bounded(&file, MAX_MANIFEST)?)?;
            Some((file, expected, record))
        }
        Err(-2) => None,
        Err(error) => return Err(error),
    };
    let (pinned, record) = match existing {
        Some((file, expected, record)) => (Some((file, expected)), record),
        None if matches!(selection, Choice::Default) => return Ok(()),
        None => (None, Settings::from_jsonc(b"{}")?),
    };
    let value = (!encoded.is_empty()).then_some(&*encoded);
    let replacement = record.with_key("icon", value)?;
    if replacement.as_bytes().len() > MAX_MANIFEST {
        return Err(-27);
    }
    if let Some((file, expected)) = pinned {
        let result = gultall_settings::replace_document_preserving_acl(
            folder,
            MANIFEST,
            &replacement,
            expected,
        );
        // Keep the original manifest pinned through conditional rename so ext4
        // cannot reclaim and reuse its inode number before publication.
        drop(file);
        result
    } else {
        gultall_settings::create_document_exclusive(folder, MANIFEST, &replacement)
    }
}

fn decode(path: &[u8], png: bool) -> Result<Thumb> {
    let file = fs::open(path, p::FS_REGULAR | p::FS_NOFOLLOW, p::FS_READ, None)?;
    let data = read_bounded(&file, MAX_ENCODED)?;
    thumbnail(&data, png)
}

pub(super) fn artwork<'a>(
    registry: Option<&'a crate::associations::Registry>,
    path: &[u8],
) -> Option<&'a [u8]> {
    let db = registry?;
    db.icon(&db.classify(crate::file_actions::extension(path)?)?.mime)
}

pub(super) fn file(path: &[u8], fallback: Option<&[u8]>) -> Result<super::Output> {
    use super::Output;
    let application = crate::launcher_descriptor::valid_id(path)
        || path.ends_with(crate::desktop_items::SUFFIX)
        || crate::file_actions::check_file(path).unwrap_or(false);
    if application && let Ok(icon) = program(path) {
        return Ok(Output::Icon(icon));
    }
    let id = fallback
        .or_else(|| application.then_some(b"program".as_slice()))
        .ok_or(-2)?;
    Ok(Output::Choice(Choice::Global(bytes(&[id])?)))
}

// Use only launcher registrations or executable metadata, never a launch.
fn program(path: &[u8]) -> Result<Thumb> {
    use crate::launcher_descriptor::{Descriptor, valid_id};
    let descriptor = if valid_id(path) {
        Some(Descriptor::read(path)?)
    } else if path.ends_with(crate::desktop_items::SUFFIX) {
        let file = fs::open(path, p::FS_REGULAR | p::FS_NOFOLLOW, p::FS_READ, None)?;
        let doc = Settings::from_jsonc(&read_bounded(&file, MAX_MANIFEST)?)?;
        let id = crate::desktop_items::dehex(doc.string("application")?.ok_or(-22)?)?;
        if !valid_id(&id) {
            return Err(-22);
        }
        Some(Descriptor::read(&id)?)
    } else {
        None
    };
    if let Some(icon) = descriptor.as_ref().and_then(Descriptor::icon_path)
        && let Ok(image) = decode(icon, true)
    {
        return Ok(image);
    }
    let executable = descriptor
        .as_ref()
        .and_then(Descriptor::executable)
        .unwrap_or(path);
    fs::open(executable, p::FS_REGULAR | p::FS_NOFOLLOW, p::FS_READ, None)
        .and_then(|file| crate::program_icon::read(&file))
        .and_then(|data| thumbnail(&data, true))
}

pub(super) fn local(folder: &[u8], name: &[u8]) -> Result<Thumb> {
    if !component(name) {
        return Err(-22);
    }
    decode(&child(folder, name)?, false)
}

pub(super) fn global(id: &[u8]) -> Result<Thumb> {
    if !global_id(id) {
        return Err(-22);
    }
    let name = bytes(&[id, b".png"])?;
    decode(&child(GLOBAL, &name)?, true)
}

pub(super) fn gallery() -> Result<Buffer<Buffer<u8>>> {
    let entries = Listing::read(GLOBAL, false, &AtomicBool::new(false))?;
    let mut list = Buffer::new();
    for (index, entry) in entries.rows.iter().enumerate() {
        if entry.kind != p::FS_FILE_KIND {
            continue;
        }
        let Some(id) = entries
            .name(index)
            .strip_suffix(b".png")
            .filter(|id| global_id(id))
        else {
            continue;
        };
        list.reserve_additional(1)?;
        list.push(bytes(&[id])?);
    }
    Ok(list)
}

#[cfg(test)]
#[test]
fn gallery_uses_exact_ascii_ids() {
    for allow in [b"folder".as_slice(), b"text-file", b"a2", b"program"] {
        assert!(global_id(allow));
    }
    for deny in [
        b"".as_slice(),
        b"A",
        b"2a",
        b"-bad",
        b"bad-",
        b"a/b",
        b"a.png",
    ] {
        assert!(!global_id(deny));
    }
}
