#![cfg_attr(not(any(test, gultall_host_test)), no_std)]

//! Layered JSONC settings, owned by the calling process. Only objects merge.
//! Application policy admits named top-level personal keys (and their subtrees).
//! There is no shared cache or background writer.

#[path = "buffer.rs"]
mod buffer;
#[path = "../desktop.rs"]
mod desktop;
#[path = "settings_edit.rs"]
mod edit;
#[path = "settings_fs.rs"]
mod fs;
pub mod input_preferences;
#[path = "../../core/src/jsonc.rs"]
pub mod jsonc;
#[path = "fs.rs"]
#[allow(dead_code)] // Settings only reads whole files from this interface.
mod native_fs;
pub mod power_preferences;
pub mod timezone;
#[path = "settings_watch.rs"]
mod watch;
pub use watch::FileChanges;
#[path = "settings_tree.rs"]
mod tree;

use buffer::Buffer;
use desktop::Result;
use tree::Tree;

/// Owned bytes of a serialized JSON object. Borrowed views expire with the owner.
pub struct Json(Buffer<u8>);

/// Selection of a machine init record against its optional shipped base.
pub enum MachineService {
    Effective(Json),
    UseSystem,
    MissingBase,
}

#[cfg(test)]
#[test]
fn document_edits_preserve_unfamiliar_values() {
    let original = br#"{"other":{"value":[1,true,null]},"icon":"cover.png"}"#;
    let parsed = Settings::from_jsonc(original).unwrap();
    let updated = parsed
        .with_key("icon", Some(br#"{"global":"program"}"#))
        .unwrap();
    assert_eq!(
        updated.as_bytes(),
        br#"{"other":{"value":[1,true,null]},"icon":{"global":"program"}}"#
    );
    let restored = Settings::from_jsonc(updated.as_bytes())
        .unwrap()
        .with_key("icon", None)
        .unwrap();
    assert_eq!(restored.as_bytes(), br#"{"other":{"value":[1,true,null]}}"#);
}

#[cfg(test)]
#[test]
fn machine_service_requires_explicit_override() {
    let system = br#"{"version":2,"grants":[1,2],"enabled":true}"#;
    for machine in [
        &br#"{"enabled":false}"#[..],
        &br#"{"override":false,"enabled":false}"#[..],
    ] {
        assert!(matches!(
            Settings::machine_service(Some(system), machine),
            Ok(MachineService::UseSystem)
        ));
    }
    let effective = |system, machine| {
        let Ok(MachineService::Effective(file)) = Settings::machine_service(system, machine) else {
            panic!("expected effective service");
        };
        file
    };
    assert!(matches!(
        Settings::machine_service(None, br#"{"override":true}"#),
        Ok(MachineService::MissingBase)
    ));
    assert_eq!(
        effective(None, br#"{"override":false,"version":1}"#).as_bytes(),
        br#"{"version":1}"#
    );
    assert_eq!(
        effective(Some(system), br#"{"\u006fverride":true,"enabled":false}"#).as_bytes(),
        br#"{"version":2,"grants":[1,2],"enabled":false}"#
    );
    assert_eq!(
        effective(Some(system), br#"{"override":true,"grants":[3]}"#).as_bytes(),
        br#"{"version":2,"enabled":true,"grants":[3]}"#
    );
    for machine in [
        &br#"{"override":"true"}"#[..],
        &br#"{"override":false,"override":true}"#[..],
    ] {
        assert!(Settings::machine_service(Some(system), machine).is_err());
    }
}

const PROTECTED_POLICY: [u8; 4] = [11, 0, 0, 0]; // owner read/write/metadata

/// Replace a regular file in an existing protected directory through the
/// caller's existing VFS access. Temporary names are exclusively created.
pub fn replace_machine_file(directory: &[u8], name: &[u8], bytes: &[u8]) -> Result<()> {
    let destination = machine_path(directory, name)?;
    fs::atomic_replace(
        directory,
        &destination,
        bytes,
        Some(&PROTECTED_POLICY),
        None,
        fs::rename,
    )
}

/// Replace protected state using one fixed staging name owned by the caller.
/// The caller must exclusively own both names. A stale staging file is
/// removed before retry and no additional staging name is allocated.
pub fn replace_reserved_machine_file(
    directory: &[u8],
    name: &[u8],
    staging: &[u8],
    bytes: &[u8],
) -> Result<()> {
    if name == staging {
        return Err(-22);
    }
    let destination = machine_path(directory, name)?;
    let staging = machine_path(directory, staging)?;
    fs::atomic_replace(
        directory,
        &destination,
        bytes,
        Some(&PROTECTED_POLICY),
        Some(&staging),
        fs::rename,
    )
}

/// Like `replace_reserved_machine_file`, with a publication callback that
/// receives the fully staged rename descriptor. Its borrowed paths remain
/// resident through the callback. Invoke the rename synchronously and return
/// success only once replacement is durable. Staging cleanup stays here.
pub fn replace_reserved_machine_file_with(
    directory: &[u8],
    name: &[u8],
    staging: &[u8],
    bytes: &[u8],
    publish: impl FnOnce(&gultall_syscall::FsRenameDesc) -> Result<()>,
) -> Result<()> {
    if name == staging {
        return Err(-22);
    }
    let destination = machine_path(directory, name)?;
    let staging = machine_path(directory, staging)?;
    fs::atomic_replace(
        directory,
        &destination,
        bytes,
        Some(&PROTECTED_POLICY),
        Some(&staging),
        |descriptor, _| publish(descriptor),
    )
}

fn machine_path(directory: &[u8], name: &[u8]) -> Result<Buffer<u8>> {
    fs::validate_home(directory)?;
    if name.is_empty() || matches!(name, b"." | b"..") || name.contains(&b'/') || name.contains(&0)
    {
        return Err(-22);
    }
    fs::path(directory, b"/", name)
}

impl Json {
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// Obtain the writable bytes for a schema parser that decodes in place.
    pub fn as_mut_bytes(&mut self) -> &mut [u8] {
        &mut self.0
    }
}

fn push<T>(buffer: &mut Buffer<T>, value: T) -> Result<()> {
    let count = buffer.len().checked_add(1).ok_or(-12)?;
    if count > buffer.capacity() {
        buffer.reserve(count.max(buffer.capacity().saturating_mul(2)))?;
    }
    buffer.push(value);
    Ok(())
}

fn extend(buffer: &mut Buffer<u8>, bytes: &[u8]) -> Result<()> {
    let count = buffer.len().checked_add(bytes.len()).ok_or(-12)?;
    if count > buffer.capacity() {
        buffer.reserve(count.max(buffer.capacity().saturating_mul(2)))?;
    }
    for &byte in bytes {
        buffer.push(byte);
    }
    Ok(())
}

/// A user layer is opt-in. HOME must be a non-root absolute path with ordinary
/// components. Keys are matched after JSON string decoding. An empty allowlist admits no personal values.
#[derive(Clone, Copy)]
pub struct Personal<'a> {
    pub home: &'a [u8],
    pub keys: &'a [&'a str],
}

impl Personal<'_> {
    fn admits(self, key: &[u8]) -> bool {
        self.keys.iter().any(|name| name.as_bytes() == key)
    }
}

/// Effective settings for a single application or service definition.
pub struct Settings(Tree);

/// Borrowed view of a top-level settings object.
pub struct Object<'a> {
    tree: &'a Tree,
    node: usize,
}

/// Borrowed JSONC value used by callers that validate a nested schema.
#[derive(Clone, Copy)]
pub struct Value<'a> {
    tree: &'a Tree,
    node: usize,
}

impl<'a> Value<'a> {
    /// Borrow the decoded bytes if this value is a string.
    pub fn string(self) -> Option<&'a [u8]> {
        self.tree.value_string(self.node)
    }

    /// Return the Boolean value, or EINVAL for a different JSON type.
    pub fn boolean(self) -> Result<bool> {
        self.tree.boolean_node(self.node)?.ok_or(-22)
    }

    /// Iterate array elements in document order, or return EINVAL.
    pub fn array(self) -> Result<impl Iterator<Item = Value<'a>>> {
        if !self.tree.is_array(self.node) {
            return Err(-22);
        }
        Ok(self
            .tree
            .members(self.node)
            .map(move |node| Self { node, ..self }))
    }

    /// Return a member of an object, or EINVAL for a different JSON type.
    pub fn member(self, key: &str) -> Result<Option<Self>> {
        if !self.tree.is_object(self.node) {
            return Err(-22);
        }
        Ok(self
            .tree
            .member(self.node, key.as_bytes())
            .map(|node| Self { node, ..self }))
    }

    /// Iterate decoded keys and values, or return EINVAL for a different JSON type.
    pub fn members(self) -> Result<impl Iterator<Item = (&'a [u8], Self)>> {
        if !self.tree.is_object(self.node) {
            return Err(-22);
        }
        Ok(self
            .tree
            .members(self.node)
            .map(move |node| (self.tree.member_key(node), Self { node, ..self })))
    }

    /// Whether this value is the JSON null literal.
    pub fn is_null(self) -> bool {
        self.tree.is_null(self.node)
    }

    /// Count the members of an object, or return EINVAL.
    pub fn member_count(self) -> Result<usize> {
        if !self.tree.is_object(self.node) {
            return Err(-22);
        }
        Ok(self.tree.members(self.node).count())
    }
}

impl<'a> Object<'a> {
    /// Whether the personal layer supplied this member of the object.
    pub fn is_overridden(&self, key: &str) -> bool {
        self.tree.is_overridden(self.node, key.as_bytes())
    }

    /// Borrow a decoded string member. Missing members return None.
    /// A present value of a different type returns EINVAL.
    pub fn string(&self, key: &str) -> Result<Option<&'a [u8]>> {
        self.tree.string_in(self.node, key.as_bytes())
    }

    pub fn boolean(&self, key: &str) -> Result<Option<bool>> {
        self.tree
            .member(self.node, key.as_bytes())
            .map(|node| {
                Value {
                    tree: self.tree,
                    node,
                }
                .boolean()
            })
            .transpose()
    }
}

impl Settings {
    /// Borrow a top-level value for nested schema validation.
    pub fn value(&self, key: &str) -> Option<Value<'_>> {
        self.0.member(0, key.as_bytes()).map(|node| Value {
            tree: &self.0,
            node,
        })
    }

    /// Parse one complete JSONC object without consulting configuration layers.
    pub fn from_jsonc(bytes: &[u8]) -> Result<Self> {
        let mut tree = Tree::new()?;
        let parsed = tree.parse(bytes)?;
        tree.overlay(parsed, None)?;
        Ok(Self(tree))
    }

    /// Encode this object with one top-level key set or removed. Other keys
    /// retain their values. The input value must be a complete JSONC value.
    pub fn with_key(mut self, key: &str, value: Option<&[u8]>) -> Result<Json> {
        self.0.set(key.as_bytes(), value)?;
        self.json()
    }

    /// Resolve a relative path including its .jsonc suffix under the system,
    /// machine and optional home settings directories. Missing layers are
    /// skipped. Other I/O or parse failures are returned without partial
    /// results. At least one file must exist (ENOENT otherwise).
    pub fn load(name: &[u8], personal: Option<Personal<'_>>) -> Result<Self> {
        fs::validate_name(name)?;
        let mut tree = Tree::new()?;
        let mut found = false;
        let mut read_layer = |prefix, middle, personal| -> Result<()> {
            if let Some(file) = fs::read(&fs::path(prefix, middle, name)?)? {
                let layer = tree.parse(&file)?;
                tree.overlay(layer, personal)?;
                found = true;
            }
            Ok(())
        };
        read_layer(b"/etc/" as &[u8], b"" as &[u8], None)?;
        read_layer(b"/data/etc/", b"", None)?;
        if let Some(policy) = personal.filter(|policy| !policy.keys.is_empty()) {
            fs::validate_home(policy.home)?;
            read_layer(policy.home, b"/etc/", Some(policy))?;
        }
        if found { Ok(Self(tree)) } else { Err(-2) }
    }

    /// Resolve a machine init record. The top-level boolean override marker
    /// selects a merge and is consumed before service schema validation.
    /// An unmarked collision needs no parse or merge of the shipped bytes.
    pub fn machine_service(system: Option<&[u8]>, machine: &[u8]) -> Result<MachineService> {
        let mut tree = Tree::new()?;
        let upper = tree.parse(machine)?;
        let override_system = tree.take_boolean(upper, b"override")?.unwrap_or(false);
        match (system, override_system) {
            (Some(_), false) => return Ok(MachineService::UseSystem),
            (None, true) => return Ok(MachineService::MissingBase),
            (Some(system), true) => {
                let lower = tree.parse(system)?;
                tree.overlay(lower, None)?;
            }
            (None, false) => {}
        }
        tree.overlay(upper, None)?;
        Ok(MachineService::Effective(Json(tree.encode(0)?)))
    }

    /// Return a top-level unsigned integer. Missing keys return None.
    /// A present value of another type or an out-of-range number returns EINVAL.
    pub fn unsigned(&self, key: &str) -> Result<Option<u64>> {
        self.0.unsigned(key.as_bytes())
    }

    /// Return a top-level boolean. Missing keys return None, and other
    /// value types return EINVAL.
    pub fn boolean(&self, key: &str) -> Result<Option<bool>> {
        self.0.boolean(key.as_bytes())
    }

    /// Borrow a decoded top-level string. Missing keys return None.
    /// Other value types return EINVAL.
    pub fn string(&self, key: &str) -> Result<Option<&[u8]>> {
        self.0.string(key.as_bytes())
    }

    /// Borrow a top-level object. Missing keys return None.
    /// A present value of a different type returns EINVAL.
    pub fn object(&self, key: &str) -> Result<Option<Object<'_>>> {
        Ok(self.0.object(key.as_bytes())?.map(|node| Object {
            tree: &self.0,
            node,
        }))
    }

    /// Borrow the string items of a top-level array. Missing keys return None.
    /// Any other value or element type returns EINVAL before iteration.
    pub fn strings(&self, key: &str) -> Result<Option<impl Iterator<Item = &[u8]>>> {
        self.0.strings(key.as_bytes())
    }

    /// Whether the personal file explicitly supplied this admitted top-level
    /// key, regardless of whether it changed the effective value.
    pub fn is_overridden(&self, key: &str) -> bool {
        self.0.is_overridden(0, key.as_bytes())
    }

    /// Serialize the effective object for a caller-owned schema parser.
    pub fn json(&self) -> Result<Json> {
        Ok(Json(self.0.encode(0)?))
    }
}

/// Set an explicit top-level personal key, or remove it to inherit.
pub fn save_override(
    name: &[u8],
    personal: Personal<'_>,
    key: &str,
    value: Option<&[u8]>,
) -> Result<()> {
    update_overrides(name, personal, |_, edit| edit(key, value))
}

/// Read and update one personal file, publishing all edits in one replacement.
/// The callback may run again after another settings writer wins publication.
/// It must calculate its edits from the supplied personal snapshot. Independent
/// changes compose across cooperating writers. Direct in-place file writes
/// require external coordination. On contention exhaustion returns EAGAIN.
pub fn update_overrides(
    name: &[u8],
    personal: Personal<'_>,
    mut update: impl FnMut(&Settings, &mut dyn FnMut(&str, Option<&[u8]>) -> Result<()>) -> Result<()>,
) -> Result<()> {
    update_personal(name, personal, |input| {
        let settings = Settings::from_jsonc(input)?;
        let mut output = None::<Buffer<u8>>;
        update(&settings, &mut |key, value| {
            if !personal.admits(key.as_bytes()) {
                return Err(-22);
            }
            if let Some(value) = value {
                // Parse the raw replacement as exactly one value.
                let _ = Settings::from_jsonc(b"{}")?.with_key(key, Some(value))?;
            }
            let current = output.as_deref().unwrap_or(input);
            output = Some(edit::edit(current, key, value)?);
            Ok(())
        })?;
        Ok(output)
    })
}

/// Replace a top-level value in a caller-supplied JSONC object while
/// preserving the surrounding text. The caller owns publication.
pub fn edit_document(input: &[u8], key: &str, value: &[u8]) -> Result<Json> {
    Settings::from_jsonc(input)?;
    let _ = Settings::from_jsonc(b"{}")?.with_key(key, Some(value))?;
    Ok(Json(edit::edit(input, key, Some(value))?))
}

/// Edit specific members of a personal object override. Missing or omitted
/// patch values remove the named members. Drop the parent override when no
/// members remain. Other members retain their text.
pub fn patch_object_override(
    name: &[u8],
    personal: Personal<'_>,
    key: &str,
    fields: &[&str],
    patch: Option<&[u8]>,
) -> Result<()> {
    if !personal.admits(key.as_bytes()) {
        return Err(-22);
    }
    if let Some(patch) = patch {
        Settings::from_jsonc(patch)?;
    }
    update_personal(name, personal, |input| {
        Settings::from_jsonc(input)?;
        let original = edit::member(input, key)?;
        if original.is_none() && patch.is_none() {
            return Ok(None);
        }
        let original = original.unwrap_or(b"{}");
        Settings::from_jsonc(original)?;
        let mut object = None::<Buffer<u8>>;
        for field in fields {
            let value = match patch {
                Some(data) => edit::member(data, field)?,
                None => None,
            };
            object = Some(edit::edit(
                object.as_deref().unwrap_or(original),
                field,
                value,
            )?);
        }
        let object = object.as_deref().unwrap_or(original);
        let settings = Settings::from_jsonc(object)?;
        let remains = settings.0.members(0).next().is_some();
        Ok(Some(edit::edit(input, key, remains.then_some(object))?))
    })
}

fn update_personal(
    name: &[u8],
    personal: Personal<'_>,
    mut update: impl FnMut(&[u8]) -> Result<Option<Buffer<u8>>>,
) -> Result<()> {
    fs::validate_name(name)?;
    fs::validate_home(personal.home)?;
    if name.contains(&b'/') {
        return Err(-22);
    }
    let path = fs::path(personal.home, b"/etc/", name)?;
    for _ in 0..8 {
        let original = fs::snapshot(&path)?;
        let input = original
            .as_ref()
            .map_or(&b"{}\n"[..], |(_, _, bytes)| &bytes[..]);
        let output = update(input)?;
        if let Some(output) = output.filter(|output| &output[..] != input) {
            match fs::replace(
                personal.home,
                &path,
                &output,
                original.as_ref().map(|(_, id, _)| *id),
            ) {
                Err(-17 | -116 | -2) => continue,
                result => return result,
            }
        }
        return Ok(());
    }
    Err(-11)
}

/// Publish a complete document under its single filename in an existing
/// directory. The caller authorizes any replacement and coordinates concurrent
/// updates. Namespace permissions and durability are enforced by the VFS.
pub fn replace_document(directory: &[u8], name: &[u8], bytes: &Json) -> Result<()> {
    replace_document_internal(directory, name, bytes, None, fs::rename)
}

/// Like `replace_document`, failing with `EEXIST` if the destination already
/// exists so a concurrent creator's file and ACL are never overwritten.
pub fn create_document_exclusive(directory: &[u8], name: &[u8], bytes: &Json) -> Result<()> {
    replace_document_internal(directory, name, bytes, None, fs::rename_no_replace)
}

/// Like `replace_document`, staging the replacement with a private owner-only
/// access policy (`PROTECTED_POLICY`) and atomically binding publication to
/// both the staged inode and `expected_dest` while copying `expected_dest`'s
/// current effective native ACL inside the rename transaction
/// (`FS_RENAME_MATCH_SOURCE | FS_RENAME_MATCH_DEST | FS_RENAME_PRESERVE_DEST_ACL`).
/// Callers must keep an open handle to `expected_dest` through this call so
/// ext4 cannot reclaim and reuse its inode number in the interim.
pub fn replace_document_preserving_acl(
    directory: &[u8],
    name: &[u8],
    bytes: &Json,
    expected_dest: (u64, u64),
) -> Result<()> {
    replace_document_internal(
        directory,
        name,
        bytes,
        Some(&PROTECTED_POLICY),
        fs::rename_preserve_dest_acl(expected_dest),
    )
}

fn replace_document_internal(
    directory: &[u8],
    name: &[u8],
    bytes: &Json,
    policy: Option<&[u8]>,
    publish: impl FnOnce(&gultall_syscall::FsRenameDesc, (u64, u64)) -> Result<()>,
) -> Result<()> {
    fs::validate_name(name)?;
    if name.contains(&b'/') || !directory.starts_with(b"/") {
        return Err(-22);
    }
    let separator = if directory.ends_with(b"/") {
        &b""[..]
    } else {
        b"/"
    };
    let destination = fs::path(directory, separator, name)?;
    fs::atomic_replace(
        directory,
        &destination,
        bytes.as_bytes(),
        policy,
        None,
        publish,
    )
}

#[cfg(settings_c)]
#[path = "settings_c.rs"]
mod c;

#[cfg(test)]
#[test]
fn nested_value_iteration_keeps_types_order_and_other_fields() {
    let record = Settings::from_jsonc(
        br#"{"icon":"cover.png","actions":[{"default":true,"args":["",{"folder":true}]}]}"#,
    )
    .unwrap();
    let action = record
        .value("actions")
        .unwrap()
        .array()
        .unwrap()
        .next()
        .unwrap();
    assert_eq!(
        action.member("default").unwrap().unwrap().boolean(),
        Ok(true)
    );
    let mut args = action.member("args").unwrap().unwrap().array().unwrap();
    assert_eq!(args.next().unwrap().string(), Some(&b""[..]));
    let folder = args.next().unwrap();
    assert_eq!(folder.member_count(), Ok(1));
    assert_eq!(
        folder.member("folder").unwrap().unwrap().boolean(),
        Ok(true)
    );
    assert_eq!(record.string("icon"), Ok(Some(&b"cover.png"[..])));
}
