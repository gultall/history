//! File type registry, launcher discovery and per-user preferences.
use crate::{
    buffer::Buffer,
    desktop::{Result, status},
    fs,
    launcher_descriptor::{
        DIRECTORIES, Descriptor, append, bytes, read_blob, valid_id, valid_type,
    },
};
use gultall_settings::Settings;
use gultall_syscall as p;

const KEY: &str = "handler";
const LEGACY: &[u8] = b"file-association-";
const SUFFIX: &[u8] = b".jsonc";
#[path = "association_config.rs"]
mod config;
pub(super) use config::{ASK, FileType, Registry};
#[allow(unused_imports)] // Only the settings window edits the type registry.
pub(super) use config::{Baseline, edit_type, valid_icon};
use config::{ensure_settings_directory, path_desc, settings_directory};

#[derive(Clone, Copy)]
pub(super) enum Key<'a> {
    Type(&'a [u8]),
    Extension(&'a [u8]),
}

impl Key<'_> {
    fn filename(self) -> Result<Buffer<u8>> {
        match self {
            Self::Type(mime) => {
                let slash = mime.iter().position(|&byte| byte == b'/').ok_or(-22)?;
                let (major, minor) = (&mime[..slash], &mime[slash + 1..]);
                bytes(&[b"mime-association-", major, b"=", minor, SUFFIX])
            }
            Self::Extension(ext) => {
                if !valid_type(ext) {
                    return Err(-22);
                }
                let mut lower = [0; 64];
                for (output, input) in lower.iter_mut().zip(ext) {
                    *output = input.to_ascii_lowercase();
                }
                bytes(&[LEGACY, &lower[..ext.len()], SUFFIX])
            }
        }
    }

    fn registered(self, registry: &Registry, descriptor: &Descriptor) -> bool {
        match self {
            Self::Type(mime) => {
                descriptor.handles_mime(mime)
                    || registry
                        .aliases(mime)
                        .any(|ext| descriptor.handles_type(ext))
            }
            Self::Extension(ext) => descriptor.handles_type(ext),
        }
    }
}

pub(super) enum Preference {
    Missing,
    Saved(Buffer<u8>),
    InvalidProfile,
    Unreadable,
    Ask,
}

fn read_preference(home: &[u8], key: Key<'_>) -> Result<Preference> {
    let filename = key.filename()?;
    if filename.len() > 255 {
        return Ok(Preference::Missing);
    }
    let path = bytes(&[&settings_directory(home)?, b"/", &filename])?;
    let input = match read_blob(&path, 64 * 1024) {
        Ok(input) => input,
        Err(-2) => return Ok(Preference::Missing),
        Err(error) => return Err(error),
    };
    let settings = Settings::from_jsonc(&input)?;
    match settings.string(KEY)? {
        Some(id) if id == ASK => Ok(Preference::Ask),
        Some(id) if valid_id(id) => Ok(Preference::Saved(bytes(&[id])?)),
        None if settings.value(KEY).is_none() => Ok(Preference::Missing),
        _ => Err(-22),
    }
}

/// Reads a caller-owned preference for the key. A malformed MIME profile
/// and an unreadable individual entry both trigger the chooser.
pub(super) fn preference(
    registry: &Registry,
    home: Option<&[u8]>,
    key: Key<'_>,
) -> Result<Preference> {
    if matches!(key, Key::Type(_)) && registry.invalid_profile {
        return Ok(Preference::InvalidProfile);
    }
    if let Key::Type(mime) = key
        && let Some(value) = registry.default_override(mime)
    {
        return match value {
            Some(id) if id == ASK => Ok(Preference::Ask),
            Some(id) => Ok(Preference::Saved(bytes(&[id])?)),
            None => Ok(Preference::Missing),
        };
    }
    match home.map(|home| read_preference(home, key)) {
        Some(Err(-12)) => Err(-12),
        Some(Err(_)) => Ok(Preference::Unreadable),
        Some(Ok(saved)) => Ok(saved),
        None => Ok(Preference::Missing),
    }
}

pub(super) struct App {
    pub id: Buffer<u8>,
    pub descriptor: Descriptor,
}

pub(super) fn discover() -> Result<Buffer<App>> {
    let mut apps = Buffer::new();
    for root in DIRECTORIES {
        let directory = match fs::open(root, p::FS_DIRECTORY, p::FS_ENUMERATE, None) {
            Ok(directory) => directory,
            Err(-2 | -13 | -20) => continue,
            Err(error) => return Err(error),
        };
        let mut name = [0; 255]; // Native VFS component limit.
        let mut cookie = 0;
        while let Some(entry) = fs::enumerate(&directory, cookie, &mut name)? {
            cookie = entry.next_cookie;
            let name = &name[..entry.name_bytes as usize];
            if !name.ends_with(SUFFIX) {
                continue;
            }
            let id = bytes(&[root, name])?;
            if !valid_id(&id) {
                continue;
            }
            let descriptor = match Descriptor::read(&id) {
                Ok(descriptor) if descriptor.handles_files() => descriptor,
                Err(-12) => return Err(-12),
                _ => continue,
            };
            let Some(exe) = descriptor.executable() else {
                continue;
            };
            match fs::open(exe, p::FS_REGULAR, 0, None) {
                Ok(_) => append(&mut apps, App { id, descriptor })?,
                Err(-12) => return Err(-12),
                Err(_) => {}
            }
        }
    }
    apps.sort_unstable_by(|left, right| {
        left.descriptor
            .label()
            .iter()
            .map(u8::to_ascii_lowercase)
            .cmp(right.descriptor.label().iter().map(u8::to_ascii_lowercase))
            .then_with(|| left.id.cmp(&right.id))
    });
    Ok(apps)
}

pub(super) fn resolve(
    registry: &Registry,
    apps: &[App],
    key: Key<'_>,
    preference: &Preference,
) -> Option<usize> {
    let installed = |id: &[u8]| apps.iter().position(|app| app.id.as_ref() == id);
    match preference {
        Preference::Saved(id) => installed(id),
        Preference::InvalidProfile | Preference::Unreadable | Preference::Ask => None,
        Preference::Missing => {
            if let Key::Type(mime) = key
                && let Some(id) = registry.shipped_default(mime)
            {
                if id == ASK {
                    return None;
                }
                if let Some(index) = installed(id) {
                    return Some(index);
                }
            }
            let mut registered = apps
                .iter()
                .enumerate()
                .filter(|(_, app)| key.registered(registry, &app.descriptor));
            let (index, _) = registered.next()?;
            registered.next().is_none().then_some(index)
        }
    }
}

/// Publish a MIME default by conditionally replacing the profile. Writes to
/// an extension exception's separate file take publication order.
pub(super) fn set(home: &[u8], key: Key<'_>, id: &[u8]) -> Result<()> {
    if let Key::Type(mime) = key {
        return config::set_default(home, mime, Some(id));
    }
    if id != ASK && !valid_id(id) {
        return Err(-22);
    }
    let mut value = Buffer::new();
    value.reserve(id.len() * 2 + 2)?;
    value.push(b'"');
    for byte in id.iter().copied() {
        if matches!(byte, b'"' | b'\\') {
            value.push(b'\\');
        }
        value.push(byte);
    }
    value.push(b'"');
    let document = Settings::from_jsonc(b"{}")?.with_key(KEY, Some(&value))?;
    let directory = ensure_settings_directory(home)?;
    gultall_settings::replace_document(&directory, &key.filename()?, &document)
}

#[allow(dead_code)] // Only the settings window removes overrides.
pub(super) fn reset(home: &[u8], key: Key<'_>) -> Result<()> {
    if let Key::Type(mime) = key {
        return config::set_default(home, mime, None);
    }
    let path = bytes(&[&settings_directory(home)?, b"/", &key.filename()?])?;
    let desc = path_desc(&path);
    // SAFETY: descriptor and the counted pathname remain resident.
    match unsafe { p::fs_remove(&desc as *const _ as u64) } {
        -2 => Ok(()),
        code => status(code).map(drop),
    }
}

#[allow(dead_code)] // Only the settings window lists overrides.
pub(super) fn exceptions(home: &[u8]) -> Result<Buffer<Buffer<u8>>> {
    let directory = match fs::open(
        &settings_directory(home)?,
        p::FS_DIRECTORY,
        p::FS_ENUMERATE,
        None,
    ) {
        Ok(directory) => directory,
        Err(-2) => return Ok(Buffer::new()),
        Err(error) => return Err(error),
    };
    let mut exceptions = Buffer::new();
    let mut name = [0; 255];
    let mut cookie = 0;
    while let Some(entry) = fs::enumerate(&directory, cookie, &mut name)? {
        cookie = entry.next_cookie;
        if !matches!(entry.kind, p::FS_FILE_KIND | p::FS_SYMLINK_KIND) {
            continue;
        }
        let Some(ext) = name[..entry.name_bytes as usize]
            .strip_prefix(LEGACY)
            .and_then(|name| name.strip_suffix(SUFFIX))
        else {
            continue;
        };
        if valid_type(ext) && !ext.iter().any(u8::is_ascii_uppercase) {
            append(&mut exceptions, bytes(&[ext])?)?;
        }
    }
    exceptions.sort_unstable_by(|left, right| left.as_ref().cmp(right.as_ref()));
    Ok(exceptions)
}

#[cfg(test)]
mod tests {
    use super::*;

    const IMAGE: &[u8] = b"/usr/launcher/image-viewer.jsonc";

    fn app(id: &[u8], body: &[u8]) -> App {
        App {
            id: bytes(&[id]).unwrap(),
            descriptor: Descriptor::parse(bytes(&[body]).unwrap()).unwrap(),
        }
    }

    #[test]
    fn mime_aliases_share_one_key_and_legacy_registration_matches_either_alias() {
        let registry = config::test_registry();
        let kind = registry.classify(b"JpEg").unwrap();
        assert!(core::ptr::eq(registry.classify(b"JPG").unwrap(), kind));
        let key = Key::Type(&kind.mime);
        assert_eq!(
            key.filename().unwrap().as_ref(),
            b"mime-association-image=jpeg.jsonc"
        );
        assert_eq!(
            Key::Extension(b"JPG").filename().unwrap().as_ref(),
            b"file-association-jpg.jsonc"
        );
        let legacy = app(
            b"/usr/local/launcher/legacy.jsonc",
            br#"{"name":"Legacy","executable":"/bin/editor","file_types":["jpg","custom"]}"#,
        );
        let mime = app(
            b"/usr/local/launcher/mime.jsonc",
            br#"{"name":"MIME","executable":"/bin/editor","mime_types":["Image/JPEG"]}"#,
        );
        assert_eq!(
            resolve(
                &registry,
                core::slice::from_ref(&legacy),
                key,
                &Preference::Missing
            ),
            Some(0)
        );
        assert_eq!(
            resolve(
                &registry,
                core::slice::from_ref(&mime),
                key,
                &Preference::Missing
            ),
            Some(0)
        );
        let apps = [legacy, mime];
        assert_eq!(resolve(&registry, &apps, key, &Preference::Missing), None);
        assert_eq!(
            resolve(
                &registry,
                &apps,
                Key::Extension(b"CUSTOM"),
                &Preference::Missing
            ),
            Some(0)
        );
    }

    #[test]
    fn saved_unavailable_handler_does_not_fall_back_to_shipped_default() {
        let apps = [app(
            IMAGE,
            br#"{"name":"Image Viewer","executable":"/bin/image-viewer","file_types":["jpeg"]}"#,
        )];
        let registry = config::test_registry();
        let key = Key::Type(&registry.classify(b"jpg").unwrap().mime);
        assert_eq!(
            resolve(&registry, &apps, key, &Preference::Missing),
            Some(0)
        );
        assert_eq!(
            resolve(&registry, &apps, key, &Preference::Unreadable),
            None
        );
        assert_eq!(
            resolve(
                &registry,
                &apps,
                key,
                &Preference::Saved(bytes(&[b"/usr/launcher/missing.jsonc"]).unwrap())
            ),
            None
        );
        assert_eq!(
            resolve(
                &registry,
                &apps,
                key,
                &Preference::Saved(bytes(&[IMAGE]).unwrap())
            ),
            Some(0)
        );
    }

    #[test]
    fn launcher_mime_declarations_reject_parameters_and_wildcards() {
        for body in [
            br#"{"name":"Wildcard","executable":"/bin/editor","mime_types":["image/*"]}"#.as_slice(),
            br#"{"name":"Parameters","executable":"/bin/editor","mime_types":["text/plain; charset=utf-8"]}"#,
            br#"{"name":"Capture","action":"screenshot","mime_types":["image/png"]}"#,
        ] {
            assert_eq!(Descriptor::parse(bytes(&[body]).unwrap()).err(), Some(-22));
        }
    }
}
