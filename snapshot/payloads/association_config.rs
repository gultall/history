//! Separate extension, MIME name and application-default maps, with a sparse
//! personal layer. All consumers resolve against their own immutable snapshot.
use crate::{
    buffer::Buffer,
    desktop::{Handle, Result},
    fs,
    launcher_descriptor::{append, bytes, valid_id, valid_mime, valid_type},
};
use gultall_settings::{Json, Settings};
use gultall_syscall as p;

pub(crate) const FILE: &[u8] = b"file-associations.jsonc";
pub(crate) const ASK: &[u8] = b"ask";

pub(super) fn settings_directory(home: &[u8]) -> Result<Buffer<u8>> {
    if !home.starts_with(b"/") || home == b"/" || home.contains(&0) {
        return Err(-22);
    }
    bytes(&[home, b"/etc"])
}

pub(super) fn path_desc(path: &[u8]) -> p::FsPathDesc {
    p::FsPathDesc {
        size: size_of::<p::FsPathDesc>() as u64,
        version: 1,
        flags: 0,
        path: path.as_ptr() as u64,
        path_bytes: path.len() as u64,
    }
}

pub(super) fn ensure_settings_directory(home: &[u8]) -> Result<Buffer<u8>> {
    let directory = settings_directory(home)?;
    let desc = path_desc(&directory);
    // SAFETY: descriptor and the counted directory path remain resident.
    match unsafe { p::fs_mkdir(&desc as *const _ as u64) } {
        0 | -17 => Ok(directory),
        error => Err(error),
    }
}

struct Entry {
    key: Buffer<u8>,
    value: Option<Buffer<u8>>,
}

struct Map(Buffer<Entry>);

impl Default for Map {
    fn default() -> Self {
        Self(Buffer::new())
    }
}

impl Map {
    pub fn get(&self, key: &[u8]) -> Option<Option<&[u8]>> {
        self.0
            .iter()
            .find(|entry| entry.key.eq_ignore_ascii_case(key))
            .map(|entry| entry.value.as_deref())
    }

    fn set(&mut self, key: &[u8], value: Option<&[u8]>) -> Result<()> {
        let value = value.map(|value| bytes(&[value])).transpose()?;
        if let Some(entry) = self
            .0
            .iter_mut()
            .find(|entry| entry.key.eq_ignore_ascii_case(key))
        {
            entry.value = value;
        } else {
            let mut key = bytes(&[key])?;
            key.make_ascii_lowercase();
            append(&mut self.0, Entry { key, value })?;
        }
        Ok(())
    }

    fn parse(
        settings: &Settings,
        name: &str,
        valid_key: impl Fn(&[u8]) -> bool,
        valid_value: impl Fn(&[u8]) -> bool,
    ) -> Result<Self> {
        let mut map = Self::default();
        if let Some(object) = settings.value(name) {
            for (key, value) in object.members()? {
                if !valid_key(key) || map.get(key).is_some() {
                    return Err(-22);
                }
                let value = if value.is_null() {
                    None
                } else {
                    Some(
                        value
                            .string()
                            .filter(|value| valid_value(value))
                            .ok_or(-22)?,
                    )
                };
                map.set(key, value)?;
            }
        }
        Ok(map)
    }

    fn encode(&self, out: &mut Buffer<u8>) -> Result<()> {
        out.append(b"{")?;
        for (index, entry) in self.0.iter().enumerate() {
            if index != 0 {
                out.append(b",")?;
            }
            quote(out, &entry.key)?;
            out.append(b":")?;
            match &entry.value {
                Some(value) => quote(out, value)?,
                None => out.append(b"null")?,
            }
        }
        out.append(b"}")
    }
}

fn quote(out: &mut Buffer<u8>, text: &[u8]) -> Result<()> {
    out.append(b"\"")?;
    for &byte in text {
        if matches!(byte, b'"' | b'\\') {
            out.append(b"\\")?;
        }
        out.append(&[byte])?;
    }
    out.append(b"\"")
}

pub(crate) fn valid_name(label: &[u8]) -> bool {
    core::str::from_utf8(label).is_ok_and(|text| {
        !text.trim().is_empty() && text.chars().all(crate::desktop::is_title_char)
    })
}

pub(crate) fn valid_icon(name: &[u8]) -> bool {
    name.len() <= 255 - b".png".len()
        && name.first().is_some_and(u8::is_ascii_lowercase)
        && name.last().is_some_and(|c| *c != b'-')
        && name
            .iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

#[derive(Default)]
struct Layer {
    types: Map,
    extensions: Map,
    icons: Map,
    defaults: Map,
}

impl Layer {
    fn parse(raw: &[u8]) -> Result<Self> {
        let settings = Settings::from_jsonc(raw)?;
        Ok(Self {
            types: Map::parse(&settings, "types", valid_mime, valid_name)?,
            extensions: Map::parse(&settings, "extensions", valid_type, valid_mime)?,
            icons: Map::parse(&settings, "icons", valid_mime, valid_icon)?,
            defaults: Map::parse(&settings, "defaults", valid_mime, |id| {
                id == ASK || valid_id(id)
            })?,
        })
    }

    fn document(&self) -> Result<Json> {
        let mut out = bytes(&[b"{\"types\":"])?;
        self.types.encode(&mut out)?;
        out.append(b",\"extensions\":")?;
        self.extensions.encode(&mut out)?;
        out.append(b",\"icons\":")?;
        self.icons.encode(&mut out)?;
        out.append(b",\"defaults\":")?;
        self.defaults.encode(&mut out)?;
        out.append(b"}")?;
        Settings::from_jsonc(&out)?.json()
    }
}

fn read(path: &[u8]) -> Result<(Layer, Option<Handle>)> {
    let file = match fs::open(
        path,
        p::FS_REGULAR | p::FS_NOFOLLOW,
        p::FS_READ | p::FS_METADATA,
        None,
    ) {
        Ok(file) => file,
        Err(-2) => return Ok((Layer::default(), None)),
        Err(error) => return Err(error),
    };
    Ok((Layer::parse(&fs::read_regular_bytes(&file)?)?, Some(file)))
}

fn merged<'a>(lower: &'a Map, upper: &'a Map) -> impl Iterator<Item = (&'a [u8], &'a [u8])> {
    upper
        .0
        .iter()
        .chain(
            lower
                .0
                .iter()
                .filter(|entry| upper.get(&entry.key).is_none()),
        )
        .filter_map(|entry| Some((entry.key.as_ref(), entry.value.as_deref()?)))
}

pub(crate) struct FileType {
    pub mime: Buffer<u8>,
    pub name: Buffer<u8>,
}

pub(crate) struct Registry {
    shipped: Layer,
    personal: Layer,
    pub types: Buffer<FileType>,
    pub invalid_profile: bool,
}

impl Registry {
    fn from_layers(shipped: Layer, personal: Layer) -> Result<Self> {
        let mut types = Buffer::new();
        for (mime, name) in merged(&shipped.types, &personal.types) {
            append(
                &mut types,
                FileType {
                    mime: bytes(&[mime])?,
                    name: bytes(&[name])?,
                },
            )?;
        }
        types.sort_unstable_by(|a, b| a.name.cmp(&b.name).then_with(|| a.mime.cmp(&b.mime)));
        Ok(Self {
            shipped,
            personal,
            types,
            invalid_profile: false,
        })
    }

    pub fn load(home: Option<&[u8]>) -> Result<Self> {
        let (shipped, _) = read(b"/etc/file-associations.jsonc")?;
        let personal = home
            .map(|home| read(&bytes(&[&settings_directory(home)?, b"/", FILE])?))
            .transpose();
        match personal {
            Ok(personal) => Self::from_layers(
                shipped,
                personal.map_or_else(Layer::default, |(layer, _)| layer),
            ),
            Err(-22 | -74 | -84) => {
                let mut registry = Self::from_layers(shipped, Layer::default())?;
                registry.invalid_profile = true;
                Ok(registry)
            }
            Err(error) => Err(error),
        }
    }

    pub fn classify(&self, extension: &[u8]) -> Option<&FileType> {
        let mime = self
            .personal
            .extensions
            .get(extension)
            .or_else(|| self.shipped.extensions.get(extension))??;
        self.types
            .iter()
            .find(|kind| kind.mime.eq_ignore_ascii_case(mime))
    }

    pub fn aliases<'a>(&'a self, mime: &'a [u8]) -> impl Iterator<Item = &'a [u8]> {
        merged(&self.shipped.extensions, &self.personal.extensions)
            .filter_map(move |(ext, target)| target.eq_ignore_ascii_case(mime).then_some(ext))
    }

    #[allow(dead_code)] // Only File Manager displays MIME artwork.
    pub fn icon(&self, mime: &[u8]) -> Option<&[u8]> {
        self.personal
            .icons
            .get(mime)
            .or_else(|| self.shipped.icons.get(mime))
            .flatten()
    }

    pub fn default_override(&self, mime: &[u8]) -> Option<Option<&[u8]>> {
        self.personal.defaults.get(mime)
    }

    pub fn shipped_default(&self, mime: &[u8]) -> Option<&[u8]> {
        self.shipped.defaults.get(mime).flatten()
    }
}

#[allow(dead_code)] // The settings window is the GUI writer.
pub(crate) struct Baseline {
    initial_name: Option<Buffer<u8>>,
    initial_aliases: Buffer<Buffer<u8>>,
    expected_name: Option<Buffer<u8>>,
    expected_extensions: Map,
}

#[allow(dead_code)] // The settings window is the GUI writer.
impl Baseline {
    pub fn from_registry(kind: Option<&FileType>, registry: &Registry) -> Result<Self> {
        let initial_name = kind.map(|kind| bytes(&[&kind.name])).transpose()?;
        let expected_name = kind.map(|kind| bytes(&[&kind.name])).transpose()?;
        let mut initial_aliases = Buffer::new();
        if let Some(kind) = kind {
            for ext in registry.aliases(&kind.mime) {
                append(&mut initial_aliases, bytes(&[ext])?)?;
            }
        }
        let expected_extensions = effective_extensions(&registry.shipped, &registry.personal)?;
        Ok(Self {
            initial_name,
            initial_aliases,
            expected_name,
            expected_extensions,
        })
    }

    pub fn acknowledge(&mut self, mime: &[u8], registry: &Registry) -> Result<()> {
        self.expected_name = registry
            .types
            .iter()
            .find(|kind| kind.mime.eq_ignore_ascii_case(mime))
            .map(|kind| bytes(&[&kind.name]))
            .transpose()?;
        self.expected_extensions = effective_extensions(&registry.shipped, &registry.personal)?;
        Ok(())
    }
}

fn effective_extensions(shipped: &Layer, personal: &Layer) -> Result<Map> {
    let mut map = Map::default();
    for (ext, mime) in merged(&shipped.extensions, &personal.extensions) {
        map.set(ext, Some(mime))?;
    }
    Ok(map)
}

fn effective_owner<'a>(shipped: &'a Layer, layer: &'a Layer, ext: &[u8]) -> Option<&'a [u8]> {
    layer
        .extensions
        .get(ext)
        .or_else(|| shipped.extensions.get(ext))
        .flatten()
}

fn same_mime(left: Option<&[u8]>, right: Option<&[u8]>) -> bool {
    match (left, right) {
        (Some(left), Some(right)) => left.eq_ignore_ascii_case(right),
        (None, None) => true,
        _ => false,
    }
}

/// Reopen on every edit. A competing publication reports a conflict, so a
/// subsequent Save can retry against the replacement inode. Keep the old
/// inode pinned through conditional rename.
fn update(home: &[u8], edit: impl Fn(&Layer, &mut Layer) -> Result<bool>) -> Result<()> {
    let directory = ensure_settings_directory(home)?;
    let path = bytes(&[&directory, b"/", FILE])?;
    let (shipped, _) = read(b"/etc/file-associations.jsonc")?;
    let (mut personal, current) = read(&path)?;
    if !edit(&shipped, &mut personal)? {
        return Ok(());
    }
    let document = personal.document()?;
    if let Some(current) = current {
        let info = fs::stat(&current)?;
        gultall_settings::replace_document_preserving_acl(
            &directory,
            FILE,
            &document,
            (info.instance, info.inode),
        )
    } else {
        match gultall_settings::create_document_exclusive(&directory, FILE, &document) {
            Err(-17) => Err(-116),
            other => other,
        }
    }
}

pub(crate) fn set_default(home: &[u8], mime: &[u8], id: Option<&[u8]>) -> Result<()> {
    if !valid_mime(mime) || id.is_some_and(|id| id != ASK && !valid_id(id)) {
        return Err(-22);
    }
    update(home, |_, layer| {
        layer.defaults.set(mime, id)?;
        Ok(true)
    })
}

fn apply_type_edit(
    shipped: &Layer,
    layer: &mut Layer,
    mime: &[u8],
    label: Option<&[u8]>,
    aliases: &[&[u8]],
    adding: bool,
    baseline: &Baseline,
) -> Result<bool> {
    if !valid_mime(mime)
        || (adding && label.is_none())
        || label.is_some_and(|label| !valid_name(label))
        || aliases.iter().any(|ext| !valid_type(ext))
    {
        return Err(-22);
    }
    let current_name = layer
        .types
        .get(mime)
        .or_else(|| shipped.types.get(mime))
        .flatten();
    match (adding, current_name.is_some()) {
        (true, true) => return Err(-17),
        (false, false) => return Err(-2),
        _ => {}
    }
    let Some(label) = label else {
        if current_name != baseline.expected_name.as_deref() {
            return Err(-116);
        }
        let mut remove = Buffer::new();
        for (ext, target) in merged(&shipped.extensions, &layer.extensions) {
            if target.eq_ignore_ascii_case(mime) {
                if !same_mime(baseline.expected_extensions.get(ext).flatten(), Some(mime)) {
                    return Err(-116);
                }
                append(&mut remove, bytes(&[ext])?)?;
            }
        }
        for ext in remove.iter() {
            layer.extensions.set(ext, None)?;
        }
        layer.types.set(mime, None)?;
        return Ok(true);
    };
    if adding {
        for &ext in aliases {
            let current_owner = effective_owner(shipped, layer, ext);
            let expected_owner = baseline.expected_extensions.get(ext).flatten();
            if !same_mime(current_owner, expected_owner) && !same_mime(current_owner, Some(mime)) {
                return Err(-116);
            }
        }
        for &ext in aliases {
            layer.extensions.set(ext, Some(mime))?;
        }
        layer.types.set(mime, Some(label))?;
        return Ok(true);
    }
    let name_changed = baseline.initial_name.as_deref() != Some(label);
    let mut added = Buffer::new();
    for &ext in aliases {
        if !baseline
            .initial_aliases
            .iter()
            .any(|base| base.eq_ignore_ascii_case(ext))
            && !added
                .iter()
                .any(|seen: &Buffer<u8>| seen.eq_ignore_ascii_case(ext))
        {
            append(&mut added, bytes(&[ext])?)?;
        }
    }
    let mut removed = Buffer::new();
    for base in baseline.initial_aliases.iter() {
        if !aliases.iter().any(|ext| base.eq_ignore_ascii_case(ext)) {
            append(&mut removed, bytes(&[base])?)?;
        }
    }
    if name_changed
        && current_name != baseline.expected_name.as_deref()
        && current_name != Some(label)
    {
        return Err(-116);
    }
    for ext in added.iter() {
        let current_owner = effective_owner(shipped, layer, ext);
        let expected_owner = baseline.expected_extensions.get(ext).flatten();
        if !same_mime(current_owner, expected_owner) && !same_mime(current_owner, Some(mime)) {
            return Err(-116);
        }
    }
    let mut changed = false;
    for ext in removed.iter() {
        if same_mime(effective_owner(shipped, layer, ext), Some(mime)) {
            layer.extensions.set(ext, None)?;
            changed = true;
        }
    }
    for ext in added.iter() {
        layer.extensions.set(ext, Some(mime))?;
        changed = true;
    }
    if name_changed {
        layer.types.set(mime, Some(label))?;
        changed = true;
    }
    Ok(changed)
}

#[allow(dead_code)] // The settings window is the GUI writer.
pub(crate) fn edit_type(
    home: &[u8],
    mime: &[u8],
    label: Option<&[u8]>,
    aliases: &[&[u8]],
    adding: bool,
    baseline: &Baseline,
) -> Result<()> {
    if !valid_mime(mime)
        || (adding && label.is_none())
        || label.is_some_and(|label| !valid_name(label))
        || aliases.iter().any(|ext| !valid_type(ext))
    {
        return Err(-22);
    }
    update(home, |shipped, layer| {
        apply_type_edit(shipped, layer, mime, label, aliases, adding, baseline)
    })
}

#[cfg(test)]
pub(crate) fn test_registry() -> Registry {
    // SDK JSON allocations run in the native guest. Build a small host
    // fixture directly for policy tests that exercise the same registry.
    let mut shipped = Layer::default();
    shipped
        .types
        .set(b"image/jpeg", Some(b"JPEG image"))
        .unwrap();
    for ext in [b"jpg".as_slice(), b"jpeg"] {
        shipped.extensions.set(ext, Some(b"image/jpeg")).unwrap();
    }
    shipped
        .defaults
        .set(b"image/jpeg", Some(b"/usr/launcher/image-viewer.jsonc"))
        .unwrap();
    shipped.types.set(b"image/png", Some(b"PNG image")).unwrap();
    shipped.extensions.set(b"png", Some(b"image/png")).unwrap();
    shipped.types.set(b"image/bmp", Some(b"BMP image")).unwrap();
    shipped.extensions.set(b"bmp", Some(b"image/bmp")).unwrap();
    Registry::from_layers(shipped, Layer::default()).unwrap()
}

#[cfg(test)]
fn clone_map(map: &Map) -> Map {
    let mut copy = Map::default();
    for entry in map.0.iter() {
        copy.set(&entry.key, entry.value.as_deref()).unwrap();
    }
    copy
}

#[cfg(test)]
fn clone_layer(layer: &Layer) -> Layer {
    Layer {
        types: clone_map(&layer.types),
        extensions: clone_map(&layer.extensions),
        icons: clone_map(&layer.icons),
        defaults: clone_map(&layer.defaults),
    }
}

#[cfg(test)]
fn registry_with(shipped: &Layer, personal: &Layer) -> Registry {
    Registry::from_layers(clone_layer(shipped), clone_layer(personal)).unwrap()
}

#[cfg(test)]
fn kind_for<'a>(registry: &'a Registry, mime: &[u8]) -> &'a FileType {
    registry
        .types
        .iter()
        .find(|kind| kind.mime.eq_ignore_ascii_case(mime))
        .unwrap()
}

#[cfg(test)]
#[test]
fn mime_artwork_follows_aliases_overrides_and_tombstones() {
    let mut shipped = test_registry().shipped;
    shipped.icons.set(b"image/jpeg", Some(b"picture")).unwrap();
    let mut profile = Layer::default();
    profile
        .extensions
        .set(b"photo", Some(b"image/jpeg"))
        .unwrap();
    for (replacement, expected) in [
        (None, Some(b"picture".as_slice())),
        (Some(Some(b"custom".as_slice())), Some(b"custom".as_slice())),
        (Some(None), None),
    ] {
        if let Some(id) = replacement {
            profile.icons.set(b"IMAGE/JPEG", id).unwrap();
        }
        let registry = registry_with(&shipped, &profile);
        for ext in [b"JPG".as_slice(), b"jpeg", b"Photo"] {
            assert_eq!(
                registry.icon(&registry.classify(ext).unwrap().mime),
                expected
            );
        }
    }
}

#[cfg(test)]
#[test]
fn personal_alias_moves_and_tombstones_are_independent_of_defaults() {
    let original = test_registry();
    let mut profile = Layer::default();
    profile
        .types
        .set(b"text/x-note", Some(b"Notebook"))
        .unwrap();
    profile
        .extensions
        .set(b"JPG", Some(b"TEXT/X-NOTE"))
        .unwrap();
    profile.extensions.set(b"JPEG", None).unwrap();
    profile.defaults.set(b"image/jpeg", Some(ASK)).unwrap();
    let registry = Registry::from_layers(original.shipped, profile).unwrap();
    assert_eq!(
        registry.classify(b"JpG").unwrap().mime.as_ref(),
        b"text/x-note"
    );
    assert!(registry.classify(b"JPEG").is_none());
    assert_eq!(registry.default_override(b"IMAGE/JPEG"), Some(Some(ASK)));
    assert!(registry.aliases(b"image/jpeg").next().is_none());
}

#[cfg(test)]
#[test]
fn disjoint_display_name_edit_preserves_other_windows_extension_reassignment() {
    let initial = test_registry();
    let shipped = clone_layer(&initial.shipped);
    let mut personal = Layer::default();

    let first_baseline =
        Baseline::from_registry(Some(kind_for(&initial, b"image/jpeg")), &initial).unwrap();
    let second_baseline =
        Baseline::from_registry(Some(kind_for(&initial, b"image/png")), &initial).unwrap();

    // Second window reassigns `jpeg` to PNG and saves first.
    assert!(
        apply_type_edit(
            &shipped,
            &mut personal,
            b"image/png",
            Some(b"PNG image"),
            &[b"png", b"jpeg"],
            false,
            &second_baseline,
        )
        .unwrap()
    );
    // First window saves only its JPEG display-name edit with its stale alias list.
    assert!(
        apply_type_edit(
            &shipped,
            &mut personal,
            b"image/jpeg",
            Some(b"Reviewer JPEG"),
            &[b"jpg", b"jpeg"],
            false,
            &first_baseline,
        )
        .unwrap()
    );

    let after = registry_with(&shipped, &personal);
    assert_eq!(after.classify(b"jpeg").unwrap().mime.as_ref(), b"image/png");
    let jpeg = after.classify(b"jpg").unwrap();
    assert_eq!(jpeg.mime.as_ref(), b"image/jpeg");
    assert_eq!(jpeg.name.as_ref(), b"Reviewer JPEG");
}

#[cfg(test)]
#[test]
fn disjoint_edits_to_same_type_both_survive() {
    let initial = test_registry();
    let shipped = clone_layer(&initial.shipped);
    let mut personal = Layer::default();

    let first_baseline =
        Baseline::from_registry(Some(kind_for(&initial, b"image/jpeg")), &initial).unwrap();
    let second_baseline =
        Baseline::from_registry(Some(kind_for(&initial, b"image/jpeg")), &initial).unwrap();

    assert!(
        apply_type_edit(
            &shipped,
            &mut personal,
            b"image/jpeg",
            Some(b"JPEG image"),
            &[b"jpg", b"jpeg", b"jpe"],
            false,
            &second_baseline,
        )
        .unwrap()
    );
    assert!(
        apply_type_edit(
            &shipped,
            &mut personal,
            b"image/jpeg",
            Some(b"Photos"),
            &[b"jpg", b"jpeg"],
            false,
            &first_baseline,
        )
        .unwrap()
    );

    let after = registry_with(&shipped, &personal);
    assert_eq!(after.classify(b"jpe").unwrap().name.as_ref(), b"Photos");
    assert_eq!(after.classify(b"jpg").unwrap().name.as_ref(), b"Photos");
}

#[cfg(test)]
#[test]
fn same_name_conflict_reports_estale_and_preserves_disjoint_alias_on_retry() {
    let initial = test_registry();
    let shipped = clone_layer(&initial.shipped);
    let mut personal = Layer::default();

    let mut first_baseline =
        Baseline::from_registry(Some(kind_for(&initial, b"image/jpeg")), &initial).unwrap();
    let second_jpeg =
        Baseline::from_registry(Some(kind_for(&initial, b"image/jpeg")), &initial).unwrap();
    let second_png =
        Baseline::from_registry(Some(kind_for(&initial, b"image/png")), &initial).unwrap();

    // Another window renames JPEG and reassigns `jpeg` to PNG.
    assert!(
        apply_type_edit(
            &shipped,
            &mut personal,
            b"image/jpeg",
            Some(b"Window Two JPEG"),
            &[b"jpg", b"jpeg"],
            false,
            &second_jpeg,
        )
        .unwrap()
    );
    assert!(
        apply_type_edit(
            &shipped,
            &mut personal,
            b"image/png",
            Some(b"PNG image"),
            &[b"png", b"jpeg"],
            false,
            &second_png,
        )
        .unwrap()
    );

    // First window's competing display-name edit conflicts without overwriting.
    assert_eq!(
        apply_type_edit(
            &shipped,
            &mut personal,
            b"image/jpeg",
            Some(b"Window One JPEG"),
            &[b"jpg", b"jpeg"],
            false,
            &first_baseline,
        ),
        Err(-116)
    );
    let mid = registry_with(&shipped, &personal);
    assert_eq!(
        mid.classify(b"jpg").unwrap().name.as_ref(),
        b"Window Two JPEG"
    );
    assert_eq!(mid.classify(b"jpeg").unwrap().mime.as_ref(), b"image/png");

    // After acknowledging the conflict, resubmission applies the name edit
    // while still preserving the disjoint `jpeg -> image/png` reassignment.
    first_baseline.acknowledge(b"image/jpeg", &mid).unwrap();
    assert!(
        apply_type_edit(
            &shipped,
            &mut personal,
            b"image/jpeg",
            Some(b"Window One JPEG"),
            &[b"jpg", b"jpeg"],
            false,
            &first_baseline,
        )
        .unwrap()
    );
    let after = registry_with(&shipped, &personal);
    assert_eq!(
        after.classify(b"jpg").unwrap().name.as_ref(),
        b"Window One JPEG"
    );
    assert_eq!(after.classify(b"jpeg").unwrap().mime.as_ref(), b"image/png");
}

#[cfg(test)]
#[test]
fn same_extension_conflict_reports_estale_and_applies_after_acknowledge() {
    let initial = test_registry();
    let shipped = clone_layer(&initial.shipped);
    let mut personal = Layer::default();

    let mut bmp_baseline =
        Baseline::from_registry(Some(kind_for(&initial, b"image/bmp")), &initial).unwrap();
    let png_baseline =
        Baseline::from_registry(Some(kind_for(&initial, b"image/png")), &initial).unwrap();

    assert!(
        apply_type_edit(
            &shipped,
            &mut personal,
            b"image/png",
            Some(b"PNG image"),
            &[b"png", b"jpeg"],
            false,
            &png_baseline,
        )
        .unwrap()
    );
    assert_eq!(
        apply_type_edit(
            &shipped,
            &mut personal,
            b"image/bmp",
            Some(b"BMP image"),
            &[b"bmp", b"jpeg"],
            false,
            &bmp_baseline,
        ),
        Err(-116)
    );
    let mid = registry_with(&shipped, &personal);
    assert_eq!(mid.classify(b"jpeg").unwrap().mime.as_ref(), b"image/png");

    bmp_baseline.acknowledge(b"image/bmp", &mid).unwrap();
    assert!(
        apply_type_edit(
            &shipped,
            &mut personal,
            b"image/bmp",
            Some(b"BMP image"),
            &[b"bmp", b"jpeg"],
            false,
            &bmp_baseline,
        )
        .unwrap()
    );
    let after = registry_with(&shipped, &personal);
    assert_eq!(after.classify(b"jpeg").unwrap().mime.as_ref(), b"image/bmp");
}

#[cfg(test)]
#[test]
fn remove_type_checks_baseline_and_preserves_reassigned_alias() {
    let initial = test_registry();
    let shipped = clone_layer(&initial.shipped);
    let mut personal = Layer::default();

    let mut remove_baseline =
        Baseline::from_registry(Some(kind_for(&initial, b"image/jpeg")), &initial).unwrap();
    let rename_baseline =
        Baseline::from_registry(Some(kind_for(&initial, b"image/jpeg")), &initial).unwrap();
    let png_baseline =
        Baseline::from_registry(Some(kind_for(&initial, b"image/png")), &initial).unwrap();

    assert!(
        apply_type_edit(
            &shipped,
            &mut personal,
            b"image/jpeg",
            Some(b"Updated JPEG"),
            &[b"jpg", b"jpeg"],
            false,
            &rename_baseline,
        )
        .unwrap()
    );
    assert!(
        apply_type_edit(
            &shipped,
            &mut personal,
            b"image/png",
            Some(b"PNG image"),
            &[b"png", b"jpeg"],
            false,
            &png_baseline,
        )
        .unwrap()
    );

    assert_eq!(
        apply_type_edit(
            &shipped,
            &mut personal,
            b"image/jpeg",
            None,
            &[],
            false,
            &remove_baseline,
        ),
        Err(-116)
    );
    let mid = registry_with(&shipped, &personal);
    assert!(mid.classify(b"jpg").is_some());

    remove_baseline.acknowledge(b"image/jpeg", &mid).unwrap();
    assert!(
        apply_type_edit(
            &shipped,
            &mut personal,
            b"image/jpeg",
            None,
            &[],
            false,
            &remove_baseline,
        )
        .unwrap()
    );
    let after = registry_with(&shipped, &personal);
    assert!(after.classify(b"jpg").is_none());
    assert_eq!(after.classify(b"jpeg").unwrap().mime.as_ref(), b"image/png");
}

#[cfg(test)]
#[test]
fn removing_already_reassigned_alias_does_not_clobber_new_owner() {
    let initial = test_registry();
    let shipped = clone_layer(&initial.shipped);
    let mut personal = Layer::default();

    let jpeg_baseline =
        Baseline::from_registry(Some(kind_for(&initial, b"image/jpeg")), &initial).unwrap();
    let png_baseline =
        Baseline::from_registry(Some(kind_for(&initial, b"image/png")), &initial).unwrap();

    assert!(
        apply_type_edit(
            &shipped,
            &mut personal,
            b"image/png",
            Some(b"PNG image"),
            &[b"png", b"jpeg"],
            false,
            &png_baseline,
        )
        .unwrap()
    );
    // Removing `jpeg` from JPEG after PNG already claimed it is a no-op.
    assert!(
        !apply_type_edit(
            &shipped,
            &mut personal,
            b"image/jpeg",
            Some(b"JPEG image"),
            &[b"jpg"],
            false,
            &jpeg_baseline,
        )
        .unwrap()
    );
    let after = registry_with(&shipped, &personal);
    assert_eq!(after.classify(b"jpeg").unwrap().mime.as_ref(), b"image/png");
    assert_eq!(after.classify(b"jpg").unwrap().mime.as_ref(), b"image/jpeg");
}
