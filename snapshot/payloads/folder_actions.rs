//! Shared folder-action parsing, expansion, and guarded native launch.
use crate::{
    buffer::Buffer,
    desktop::{Handle, Result, status},
    fs,
    launcher_descriptor::{append, bytes, read_bounded},
};
use core::{mem::size_of, ops::Range};
use gultall_settings::{Personal, Settings, Value};
use gultall_syscall as p;

const MANIFEST: &[u8] = b".folder.jsonc";
const MAX_MANIFEST: usize = 64 * 1024; // The M39a folder manifest budget.
const SETTINGS: &[u8] = b"file-manager.jsonc";
const PREFERENCE: &str = "folder_actions_on_double_click";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Preference {
    Never,
    Fixed,
    Ask,
    Always,
}

pub(super) fn preference(home: Option<&[u8]>) -> Result<Preference> {
    let Some(home) = home else {
        return Ok(Preference::Never);
    };
    let record = match Settings::load(
        SETTINGS,
        Some(Personal {
            home,
            keys: &[PREFERENCE],
        }),
    ) {
        Ok(record) => record,
        Err(-2) => return Ok(Preference::Never),
        Err(error) => return Err(error),
    };
    match record.string(PREFERENCE)? {
        None | Some(b"never") => Ok(Preference::Never),
        Some(b"fixed") => Ok(Preference::Fixed),
        Some(b"ask") => Ok(Preference::Ask),
        Some(b"always") => Ok(Preference::Always),
        _ => Err(-22),
    }
}

#[derive(Clone, Copy)]
pub(super) struct Action<'a> {
    pub name: &'a [u8],
    pub command: &'a [u8],
    pub default: bool,
    args: Value<'a>,
}

#[derive(Clone, Copy)]
enum Argument<'a> {
    Literal(&'a [u8]),
    File(&'a [u8]),
    Folder,
    Files,
}

fn component(name: &[u8]) -> bool {
    !matches!(name, b"" | b"." | b"..")
        && name.len() <= 255
        && !name.contains(&b'/')
        && !name.contains(&0)
}

fn argument(value: Value<'_>) -> Result<Argument<'_>> {
    if let Some(text) = value.string().filter(|text| !text.contains(&0)) {
        return Ok(Argument::Literal(text));
    }
    if value.member_count()? != 1 {
        return Err(-22);
    }
    if let Some(file) = value
        .member("file")?
        .and_then(Value::string)
        .filter(|name| component(name))
    {
        return Ok(Argument::File(file));
    }
    if value.member("folder")?.map(Value::boolean).transpose()? == Some(true) {
        return Ok(Argument::Folder);
    }
    if value.member("files")?.map(Value::boolean).transpose()? == Some(true) {
        return Ok(Argument::Files);
    }
    Err(-22)
}

impl<'a> Action<'a> {
    fn parse(record: Value<'a>) -> Result<Self> {
        let name = record
            .member("name")?
            .and_then(Value::string)
            .filter(|name| !name.is_empty() && !name.contains(&0))
            .ok_or(-22)?;
        let command = record
            .member("command")?
            .and_then(Value::string)
            .filter(|command| {
                component(command) || command.starts_with(b"/") && !command.contains(&0)
            })
            .ok_or(-22)?;
        let args = record.member("args")?.ok_or(-22)?;
        let default = record
            .member("default")?
            .map(Value::boolean)
            .transpose()?
            .unwrap_or(false);
        Ok(Self {
            name,
            command,
            default,
            args,
        })
    }
}

struct Manifest {
    bytes: Buffer<u8>,
    record: Settings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Quarantine {
    Clear,
    Marked,
    Unsupported,
}

pub(super) struct Folder {
    directory: Handle,
    pub path: Buffer<u8>,
    manifest: Option<Manifest>,
}

fn directories(path: &[u8]) -> Result<Handle> {
    match fs::open(
        path,
        p::FS_DIRECTORY,
        p::FS_METADATA | p::FS_ENUMERATE,
        None,
    ) {
        Err(-13) => fs::open(path, p::FS_DIRECTORY, p::FS_METADATA, None),
        result => result,
    }
}

fn open_child(directory: &Handle, path: &[u8], rights: u64) -> Result<Handle> {
    let desc = p::FsOpenChildDesc {
        base: p::FsOpenDesc {
            size: size_of::<p::FsOpenChildDesc>() as u64,
            version: 4,
            flags: p::FS_REGULAR | p::FS_NOFOLLOW,
            path: path.as_ptr() as u64,
            path_bytes: path.len() as u64,
            rights,
        },
        directory: directory.0,
    };
    // SAFETY: descriptor and path remain resident throughout the call.
    Handle::new(unsafe { p::fs_open(&desc as *const _ as u64) })
}

fn absolute(directory: &Handle) -> Result<Buffer<u8>> {
    let mut buffer = Buffer::new();
    let mut capacity = 4096usize;
    loop {
        buffer.reserve(capacity)?;
        while buffer.len() < capacity {
            buffer.push(0);
        }
        let desc = p::FsDirectoryPathDesc {
            base: p::FsBufferDesc {
                size: size_of::<p::FsDirectoryPathDesc>() as u64,
                version: 2,
                flags: 0,
                buffer: buffer.as_mut_ptr() as u64,
                capacity: capacity as u64,
            },
            directory: directory.0,
        };
        // SAFETY: the descriptor and the exclusive resident buffer do not overlap.
        match status(unsafe { p::fs_getcwd(&desc as *const _ as u64) }) {
            Ok(count) if count <= capacity as u64 => return bytes(&[&buffer[..count as usize]]),
            Err(-34) => capacity = capacity.checked_mul(2).ok_or(-12)?,
            Err(error) => return Err(error),
            Ok(_) => return Err(-5),
        }
    }
}

fn validate_table(record: &Settings) -> Result<()> {
    let Some(table) = record.value("actions") else {
        return Ok(());
    };
    let mut names = Buffer::new();
    let mut default = false;
    for value in table.array()? {
        let action = Action::parse(value)?;
        for value in action.args.array()? {
            argument(value)?;
        }
        if action.default && core::mem::replace(&mut default, true) {
            return Err(-22);
        }
        append(&mut names, action.name)?;
    }
    names.sort_unstable();
    if names.windows(2).any(|names| names[0] == names[1]) {
        return Err(-22);
    }
    Ok(())
}

/// Errors from reading or validating `.folder.jsonc` that mean the directory
/// has no usable action manifest (missing, unreadable, directory, symlink or
/// other nonregular entry, malformed JSONC/table, or oversized), distinct from
/// directory-open, quarantine-query, allocation, or I/O failures.
fn ineligible_manifest(error: i64) -> bool {
    matches!(error, -2 | -13 | -21 | -22 | -27)
}

fn load_manifest(directory: &Handle) -> Result<Option<Manifest>> {
    let file = match open_child(directory, MANIFEST, p::FS_READ) {
        Ok(file) => file,
        Err(-2) => return Ok(None),
        Err(error) => return Err(error),
    };
    let bytes = read_bounded(&file, MAX_MANIFEST)?;
    let record = Settings::from_jsonc(&bytes)?;
    validate_table(&record)?;
    Ok(Some(Manifest { bytes, record }))
}

impl Folder {
    #[allow(dead_code)] // Used by folder-action CLI; File Manager uses open_for_browsing.
    pub fn open(path: &[u8]) -> Result<Self> {
        Self::open_with(path, false)
    }

    pub fn open_for_browsing(path: &[u8]) -> Result<Self> {
        Self::open_with(path, true)
    }

    fn open_with(path: &[u8], ignore_ineligible: bool) -> Result<Self> {
        let directory = directories(path)?;
        let manifest = match load_manifest(&directory) {
            Ok(manifest) => manifest,
            Err(error) if ignore_ineligible && ineligible_manifest(error) => None,
            Err(error) => return Err(error),
        };
        let path = absolute(&directory)?;
        Ok(Self {
            directory,
            path,
            manifest,
        })
    }

    pub fn actions(&self) -> impl Iterator<Item = Action<'_>> {
        self.manifest
            .iter()
            .filter_map(|manifest| manifest.record.value("actions"))
            .flat_map(|table| table.array().expect("validated table"))
            .map(|record| Action::parse(record).expect("validated action"))
    }

    pub fn quarantine(&self) -> Result<Quarantine> {
        match fs::quarantine_query_handle(&self.directory) {
            Ok(true) => Ok(Quarantine::Marked),
            Ok(false) => Ok(Quarantine::Clear),
            Err(-95) => Ok(Quarantine::Unsupported),
            Err(error) => Err(error),
        }
    }

    pub fn fixed_media(&self) -> Result<bool> {
        let mut media = p::MEDIA_UNKNOWN;
        let desc = p::StorageDesc {
            size: size_of::<p::StorageDesc>() as u64,
            version: 1,
            flags: p::STORAGE_MEDIA,
            handle: self.directory.0,
            result: &mut media as *mut _ as u64,
            mount_path: 0,
            capacity: 0,
        };
        // SAFETY: the fixed descriptor and resident output do not overlap.
        status(unsafe { p::storage(&desc as *const _ as u64) })?;
        Ok(media == p::MEDIA_FIXED)
    }

    pub fn command_path(&self, action: Action<'_>) -> Result<Buffer<u8>> {
        if action.command.starts_with(b"/") {
            return bytes(&[action.command]);
        }
        drop(open_child(&self.directory, action.command, 0)?);
        bytes(&[&self.path, self.separator(), action.command])
    }

    fn separator(&self) -> &'static [u8] {
        if self.path.ends_with(b"/") { b"" } else { b"/" }
    }

    fn unchanged(&self) -> Result<()> {
        let manifest = self.manifest.as_ref().ok_or(-2)?;
        let file = open_child(&self.directory, MANIFEST, p::FS_READ)?;
        if *read_bounded(&file, MAX_MANIFEST)? != *manifest.bytes
            || *absolute(&self.directory)? != *self.path
        {
            return Err(-116);
        }
        Ok(())
    }

    /// Expand ordered arguments and verify that a retained selection did not
    /// change before requesting launch. The kernel checks quarantine again at
    /// the shared acceptance checkpoint, including for a shebang interpreter.
    pub fn launch(&self, action: Action<'_>, environment: &p::Environment) -> Result<Handle> {
        if self.quarantine()? == Quarantine::Marked {
            return Err(-13);
        }
        let command = self.command_path(action)?;
        let mut packed = Packed::new();
        packed.push(&[&command])?;
        let mut files = None;
        for value in action.args.array()? {
            match argument(value)? {
                Argument::Literal(text) => packed.push(&[text])?,
                Argument::Folder => packed.push(&[&self.path])?,
                Argument::File(name) => {
                    drop(open_child(&self.directory, name, 0)?);
                    packed.push(&[&self.path, self.separator(), name])?;
                }
                Argument::Files => {
                    if files.is_none() {
                        files = Some(self.files()?);
                    }
                    let (names, ranges) = files.as_ref().unwrap();
                    for name in ranges.iter().map(|range| &names[range.clone()]) {
                        packed.push(&[&self.path, self.separator(), name])?;
                    }
                }
            }
        }
        let args = packed.descriptors()?;
        self.unchanged()?;
        environment.with_spawn_args(|environment| {
            let desc = p::SpawnFolderDesc {
                base: p::SpawnEnvironmentDesc {
                    size: size_of::<p::SpawnFolderDesc>() as u64,
                    version: 7,
                    flags: 0,
                    path: action.command.as_ptr() as u64,
                    path_bytes: action.command.len() as u64,
                    arguments: args.as_ptr() as u64,
                    argument_count: args.len() as u64,
                    grants: 0,
                    grant_count: 0,
                    environment: environment.as_ptr() as u64,
                    environment_count: environment.len() as u64,
                },
                directory: self.directory.0,
            };
            // SAFETY: the argument, environment and descriptor storage stays
            // resident and intact until the kernel completes the call.
            Handle::new(unsafe { p::process_spawn(&desc as *const _ as u64) })
        })
    }

    fn files(&self) -> Result<(Buffer<u8>, Buffer<Range<usize>>)> {
        let mut cookie = 0;
        let mut name = [0; 255];
        let mut packed = Packed::new();
        while let Some(entry) = fs::enumerate(&self.directory, cookie, &mut name)? {
            let end = usize::try_from(entry.name_bytes).map_err(|_| -5)?;
            let name = name.get(..end).ok_or(-5)?;
            if entry.kind == p::FS_FILE_KIND && component(name) && !name.starts_with(b".") {
                packed.push(&[name])?;
            }
            cookie = entry.next_cookie;
        }
        packed
            .ranges
            .sort_unstable_by(|a, b| packed.data[a.clone()].cmp(&packed.data[b.clone()]));
        Ok((packed.data, packed.ranges))
    }
}

struct Packed {
    data: Buffer<u8>,
    ranges: Buffer<Range<usize>>,
}

impl Packed {
    fn new() -> Self {
        Self {
            data: Buffer::new(),
            ranges: Buffer::new(),
        }
    }

    fn push(&mut self, parts: &[&[u8]]) -> Result<()> {
        let start = self.data.len();
        for part in parts {
            self.data.reserve_additional(part.len())?;
            self.data.append(part)?;
        }
        append(&mut self.ranges, start..self.data.len())
    }

    fn descriptors(&self) -> Result<Buffer<p::Arg>> {
        let mut args = Buffer::new();
        args.reserve(self.ranges.len())?;
        for range in self.ranges.iter() {
            let bytes = &self.data[range.clone()];
            args.push(p::Arg {
                address: bytes.as_ptr() as u64,
                bytes: bytes.len() as u64,
            });
        }
        Ok(args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counted_expansion_storage_preserves_empty_and_non_utf8_arguments() {
        let mut packed = Packed::new();
        packed.push(&[b"command"]).unwrap();
        packed.push(&[b""]).unwrap();
        packed.push(&[b"/album/", b"pic \xff"]).unwrap();
        let views = packed.descriptors().unwrap();
        assert_eq!(views[1].bytes, 0);
        assert_eq!(views[2].bytes, 12);
        assert_eq!(&packed.data[packed.ranges[2].clone()], b"/album/pic \xff");
    }

    #[test]
    fn ineligible_manifest_classification_distinguishes_metadata_from_io_and_oom() {
        for error in [-2, -13, -21, -22, -27] {
            assert!(ineligible_manifest(error), "expected ineligible: {error}");
        }
        for error in [-5, -12, -14, -95, -116, -125] {
            assert!(
                !ineligible_manifest(error),
                "expected real failure to surface: {error}"
            );
        }
    }
}
