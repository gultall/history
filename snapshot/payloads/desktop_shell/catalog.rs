//! Launcher snapshots and preferences. All VFS access and decoding run on the
//! launcher worker; input and rendering borrow immutable published snapshots.
pub(super) use crate::launcher_descriptor::Descriptor;
use crate::launcher_descriptor::{DIRECTORIES, append, bytes, read_blob, valid_id};
use crate::{
    desktop::{Mapping, Result},
    native_fs as fs,
    storage::Buffer,
};
use core::{
    mem,
    ops::Deref,
    ptr::NonNull,
    sync::atomic::{AtomicUsize, Ordering},
};
use gultall_settings::{Personal, Settings};
use gultall_syscall as p;

pub(super) use crate::shell_protocol::ICON_SIDE;

pub(super) struct Icon(pub [u32; ICON_SIDE * ICON_SIDE]);

impl Icon {
    fn decode(bytes: &[u8]) -> Result<Self> {
        let mut icon = Self([0; ICON_SIDE * ICON_SIDE]);
        crate::desktop_icon::decode_into(bytes, &mut icon.0)?;
        Ok(icon)
    }
}
use crate::program_icon::MAX_IMAGE;
const PREF_FILE: &[u8] = b"launcher.jsonc";
const PREF_KEY: &str = "quick_launch";

fn embedded_icon(path: &[u8]) -> Result<Buffer<u8>> {
    crate::program_icon::read(&fs::open(path, p::FS_REGULAR, p::FS_READ, None)?)
}

pub(super) struct App {
    pub id: Buffer<u8>,
    pub descriptor: Descriptor,
    pub icon: Option<Icon>,
}

pub(super) struct Catalog {
    pub apps: Buffer<App>,
    pub generic: Icon,
    pub pins: Buffer<usize>,
}

impl Catalog {
    pub fn load(home: Option<&[u8]>) -> Result<(Self, Option<i64>)> {
        let generic = Icon::decode(include_bytes!("../../config/icons/generic.png"))?;
        let mut apps = Buffer::new();
        for prefix in DIRECTORIES {
            match Self::scan(prefix, &mut apps) {
                Ok(()) | Err(-2 | -13) => (),
                Err(error) => return Err(error),
            }
        }
        apps.sort_unstable_by(|a, b| {
            a.descriptor
                .label()
                .iter()
                .map(u8::to_ascii_lowercase)
                .cmp(b.descriptor.label().iter().map(u8::to_ascii_lowercase))
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(Self::with_preferences(apps, generic, load_pins(home)))
    }

    fn with_preferences(
        apps: Buffer<App>,
        generic: Icon,
        preferences: Result<Buffer<Buffer<u8>>>,
    ) -> (Self, Option<i64>) {
        let (pins, error) = match preferences.and_then(|ids| Self::resolve_pins(&apps, &ids)) {
            Ok(pins) => (pins, None),
            Err(error) => (Buffer::new(), Some(error)),
        };
        (
            Self {
                apps,
                generic,
                pins,
            },
            error,
        )
    }

    fn scan(prefix: &[u8], apps: &mut Buffer<App>) -> Result<()> {
        let directory = fs::open(prefix, p::FS_DIRECTORY, p::FS_ENUMERATE, None)?;
        let mut name = [0; 255];
        let mut cookie = 0;
        while let Some(entry) = fs::enumerate(&directory, cookie, &mut name)? {
            cookie = entry.next_cookie;
            let name = &name[..entry.name_bytes as usize];
            if !name.ends_with(b".jsonc") {
                continue;
            }
            let id = bytes(&[prefix, name])?;
            if !valid_id(&id) {
                continue;
            }
            match Descriptor::read(&id) {
                Ok(descriptor) => {
                    if let Some(path) = descriptor.executable() {
                        match fs::open(path, p::FS_REGULAR, 0, None) {
                            Ok(_) => {}
                            Err(-12) => return Err(-12),
                            Err(_) => continue,
                        }
                    } else if !crate::desktop_shell::authenticated() {
                        continue;
                    }
                    let icon = descriptor
                        .icon_path()
                        .and_then(|path| Icon::decode(&read_blob(path, MAX_IMAGE).ok()?).ok())
                        .or_else(|| {
                            Icon::decode(&embedded_icon(descriptor.executable()?).ok()?).ok()
                        });
                    append(
                        apps,
                        App {
                            id,
                            descriptor,
                            icon,
                        },
                    )?;
                }
                Err(-12) => return Err(-12),
                Err(_) => (),
            }
        }
        Ok(())
    }

    fn resolve_pins(apps: &[App], ids: &[Buffer<u8>]) -> Result<Buffer<usize>> {
        let mut pins = Buffer::new();
        for id in ids {
            if let Some(index) = apps.iter().position(|app| *app.id == **id)
                && !pins.contains(&index)
            {
                append(&mut pins, index)?;
            }
        }
        Ok(pins)
    }

    /// Apply the queued membership without reordering an existing shortcut.
    /// Only this session's launcher worker writes this setting.
    pub fn set_pin(home: &[u8], id: &[u8], pinned: bool) -> Result<()> {
        let preferences = load_pins(Some(home))?;
        if preferences.iter().any(|item| **item == *id) == pinned {
            return Ok(());
        }
        let mut value = Buffer::new();
        append(&mut value, b'[')?;
        let mut first = true;
        for existing in preferences
            .iter()
            .map(|item| &**item)
            .filter(|item| *item != id)
            .chain(pinned.then_some(id))
        {
            if !first {
                append(&mut value, b',')?;
            }
            first = false;
            append(&mut value, b'"')?;
            for &byte in existing.iter() {
                if matches!(byte, b'"' | b'\\') {
                    append(&mut value, b'\\')?;
                }
                append(&mut value, byte)?;
            }
            append(&mut value, b'"')?;
        }
        append(&mut value, b']')?;
        gultall_settings::save_override(PREF_FILE, personal(home), PREF_KEY, Some(&value))
    }
}

fn personal(home: &[u8]) -> Personal<'_> {
    Personal {
        home,
        keys: &[PREF_KEY],
    }
}

fn load_pins(home: Option<&[u8]>) -> Result<Buffer<Buffer<u8>>> {
    let mut pins = Buffer::new();
    let Some(home) = home else { return Ok(pins) };
    // Settings treats ENOENT as an absent layer. A dangling final symlink is
    // an existing preference entry and must survive a failed pin mutation.
    let path = bytes(&[home, b"/etc/", PREF_FILE])?;
    if let Err(-2) = fs::open(&path, p::FS_REGULAR, 0, None) {
        match fs::open(&path, p::FS_NOFOLLOW, 0, None) {
            Err(-2) => {}
            Ok(_) => return Err(-2),
            Err(error) => return Err(error),
        }
    }
    let settings = match Settings::load(PREF_FILE, Some(personal(home))) {
        Ok(settings) => settings,
        Err(-2) => return Ok(pins),
        Err(error) => return Err(error),
    };
    if let Some(entries) = settings.strings(PREF_KEY)? {
        for id in entries.filter(|id| valid_id(id)) {
            append(&mut pins, bytes(&[id])?)?;
        }
    }
    Ok(pins)
}

struct SharedCatalog {
    refs: AtomicUsize,
    size: usize,
    catalog: Catalog,
}

/// A publication and its renderer snapshots share immutable catalog data.
/// The last owner releases the mapping and all nested allocations.
pub(super) struct CatalogRef(NonNull<SharedCatalog>);

// SAFETY: the pointee is immutable after construction, and final reclamation
// is coordinated by the atomic reference count.
unsafe impl Send for CatalogRef {}

impl CatalogRef {
    pub fn new(catalog: Catalog) -> Result<Self> {
        let storage = Mapping::new(mem::size_of::<SharedCatalog>())?;
        let ptr = storage.ptr.cast::<SharedCatalog>();
        // SAFETY: private aligned storage fits the initialized object.
        unsafe {
            ptr.as_ptr().write(SharedCatalog {
                refs: AtomicUsize::new(1),
                size: storage.size,
                catalog,
            })
        };
        mem::forget(storage);
        Ok(Self(ptr))
    }

    fn shared(&self) -> &SharedCatalog {
        // SAFETY: this owner holds a live reference.
        unsafe { self.0.as_ref() }
    }
}

impl Deref for CatalogRef {
    type Target = Catalog;
    fn deref(&self) -> &Catalog {
        &self.shared().catalog
    }
}

impl Clone for CatalogRef {
    fn clone(&self) -> Self {
        // Each reference occupies funded scene, queue, worker or render storage.
        self.shared().refs.fetch_add(1, Ordering::Relaxed);
        Self(self.0)
    }
}

impl Drop for CatalogRef {
    fn drop(&mut self) {
        if self.shared().refs.fetch_sub(1, Ordering::AcqRel) == 1 {
            let size = self.shared().size;
            // SAFETY: this was the final reference and holds release authority.
            unsafe { self.0.as_ptr().drop_in_place() };
            drop(Mapping {
                ptr: self.0.cast(),
                size,
            });
        }
    }
}

#[cfg(test)]
pub(super) fn test_catalog(count: usize, pins: &[usize]) -> CatalogRef {
    test_catalog_range(0..count, pins)
}

#[cfg(test)]
pub(super) fn test_catalog_range(indices: core::ops::Range<usize>, pins: &[usize]) -> CatalogRef {
    let (mut catalog, _) = test_catalog_with_preferences(indices, Ok(Buffer::new()));
    for &pin in pins {
        append(&mut catalog.pins, pin).unwrap();
    }
    CatalogRef::new(catalog).unwrap()
}

#[cfg(test)]
fn test_catalog_with_preferences(
    indices: core::ops::Range<usize>,
    preferences: Result<Buffer<Buffer<u8>>>,
) -> (Catalog, Option<i64>) {
    let mut apps = Buffer::new();
    for index in indices {
        let id = std::format!("/usr/launcher/demo-{index:02}.jsonc");
        let json = std::format!(r#"{{"name":"Demo {index:02}","executable":"/bin/demo"}}"#);
        let descriptor = Descriptor::parse(bytes(&[json.as_bytes()]).unwrap()).unwrap();
        append(
            &mut apps,
            App {
                id: bytes(&[id.as_bytes()]).unwrap(),
                descriptor,
                icon: None,
            },
        )
        .unwrap();
    }
    Catalog::with_preferences(
        apps,
        Icon::decode(include_bytes!("../../config/icons/generic.png")).unwrap(),
        preferences,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_exclude_control_panel_and_all_applets_but_search_keeps_them() {
        use crate::{
            control_panel_entries::{CONTROL_PANEL, ENTRIES},
            desktop_shell::Shell,
        };

        let (mut catalog, _) = test_catalog_with_preferences(0..0, Ok(Buffer::new()));
        let paths = [CONTROL_PANEL]
            .into_iter()
            .chain(ENTRIES.iter().map(|entry| entry.path));
        for (index, path) in paths.chain([b"/bin/welcome".as_slice()]).enumerate() {
            let path = core::str::from_utf8(path).unwrap();
            let json = std::format!(r#"{{"name":"Fixture {index}","executable":"{path}"}}"#);
            append(
                &mut catalog.apps,
                App {
                    id: bytes(&[path.as_bytes()]).unwrap(),
                    descriptor: Descriptor::parse(bytes(&[json.as_bytes()]).unwrap()).unwrap(),
                    icon: None,
                },
            )
            .unwrap();
        }
        let mut menu = Shell::new().menu;
        assert_eq!(menu.apps(Some(&catalog)).count(), ENTRIES.len() + 2);
        menu.programs = true;
        assert_eq!(
            menu.apps(Some(&catalog)).collect::<std::vec::Vec<_>>(),
            [ENTRIES.len() + 1]
        );
    }

    #[test]
    fn unreadable_or_invalid_preferences_leave_discovered_programs_intact() {
        for error in [-13, -22, -40, -12] {
            let (catalog, failure) = test_catalog_with_preferences(0..2, Err(error));
            assert_eq!(failure, Some(error));
            assert_eq!(catalog.apps[0].descriptor.label(), b"Demo 00");
            assert_eq!(catalog.apps[1].descriptor.label(), b"Demo 01");
            assert!(catalog.pins.is_empty());
        }
    }

    #[test]
    fn descriptor_decodes_counted_launch_arguments_and_optional_icon() {
        let input = b"{ /* package */ \"name\": \"A\\u0020Demo\", \"executable\": \"/bin/demo\", \"arguments\": [\"one two\", \"three\"], \"icon\": \"/demo.png\", }";
        let descriptor = Descriptor::parse(bytes(&[input]).unwrap()).ok().unwrap();
        assert_eq!(descriptor.label(), b"A Demo");
        let args = descriptor.argv().ok().unwrap();
        assert_eq!(
            args.iter().map(|arg| arg.bytes).collect::<Vec<_>>(),
            [4, 7, 5]
        );
    }

    #[test]
    fn invalid_descriptors_do_not_become_programs() {
        for input in [
            &b"{\"name\":\"app\",\"executable\":\"bin/app\"}"[..],
            b"{\"name\":\"app\",\"executable\":\"/bin/app\",\"name\":\"duplicate\"}",
            b"{\"name\":\"app\",\"executable\":\"/bin/app\",\"arguments\":[\"bad\\u0000arg\"]}",
        ] {
            assert!(Descriptor::parse(bytes(&[input]).unwrap()).is_err());
        }
    }

    #[test]
    fn native_decoder_keeps_distinct_art_and_rejects_damaged_png() {
        let terminal = include_bytes!("../../config/icons/terminal.png");
        let editor = include_bytes!("../../config/icons/editor.png");
        assert_ne!(
            Icon::decode(terminal).unwrap().0,
            Icon::decode(editor).unwrap().0
        );
        assert!(Icon::decode(&terminal[..terminal.len() / 2]).is_err());
    }
}
