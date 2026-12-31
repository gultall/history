//! Userspace file associations. Clients retain the selected path and the
//! chooser snapshot until confirmation. The compositor has no association
//! policy and the launched application receives only ordinary session lookup.
use crate::{
    associations::{self, App, FileType, Key, Preference, Registry},
    buffer::Buffer,
    desktop::{Result, spawn_application},
    fs,
    launcher_descriptor::{bytes, valid_type},
};
use gultall_syscall as p;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Action {
    Open,
    FolderActions,
    RunFolder(usize),
    OpenWith,
    Run,
    TerminalHere,
    OpenContaining,
    Properties,
    Copy,
    Move,
    Rename,
    Delete,
    Trash,
    RestoreTrash,
    DeleteTrash,
    CopyPath,
    ClipboardCopy,
    ClipboardCut,
    FolderNew,
    FolderPaste,
}

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "Open",
            Self::FolderActions => "Actions  ›",
            Self::RunFolder(_) => "",
            Self::Run => "Run",
            Self::OpenWith => "Open With...",
            Self::TerminalHere => "Open Terminal Here",
            Self::OpenContaining => "Open Containing Folder",
            Self::Properties => "Properties...",
            Self::Copy => "Copy To...",
            Self::Move => "Move To...",
            Self::Rename => "Rename...",
            Self::Delete => "Delete Permanently...",
            Self::Trash => "Move to Trash",
            Self::RestoreTrash => "Restore",
            Self::DeleteTrash => "Delete",
            Self::CopyPath => "Copy Path",
            Self::ClipboardCopy => "Copy",
            Self::FolderNew => "New Folder...",
            Self::FolderPaste => "Paste",
            Self::ClipboardCut => "Cut",
        }
    }
}

/// The clients display the same actions in the same order where applicable.
/// File Manager's mutation commands operate on its directory entry selection.
pub(super) fn menu(kind: u64, find: bool) -> impl Iterator<Item = Action> {
    use Action::*;
    let transferable = matches!(kind, p::FS_DIRECTORY_KIND | p::FS_FILE_KIND);
    [
        (Open, matches!(kind, p::FS_DIRECTORY_KIND | p::FS_FILE_KIND)),
        (OpenWith, kind == p::FS_FILE_KIND),
        (
            TerminalHere,
            matches!(kind, p::FS_DIRECTORY_KIND | p::FS_FILE_KIND),
        ),
        (OpenContaining, find),
        (ClipboardCut, transferable),
        (ClipboardCopy, transferable),
        (CopyPath, transferable),
        (
            Copy,
            !find && matches!(kind, p::FS_DIRECTORY_KIND | p::FS_FILE_KIND),
        ),
        (Move, !find),
        (Rename, !find),
        (
            Trash,
            !find
                && matches!(
                    kind,
                    p::FS_DIRECTORY_KIND | p::FS_FILE_KIND | p::FS_SYMLINK_KIND
                ),
        ),
        (Delete, !find),
        (Properties, true),
    ]
    .into_iter()
    .filter_map(|(action, enabled)| enabled.then_some(action))
}

pub(super) fn basename(path: &[u8]) -> &[u8] {
    let path = without_trailing_slashes(path);
    if path == b"/" {
        path
    } else {
        path.rsplit(|&b| b == b'/').next().unwrap()
    }
}

pub(super) fn without_trailing_slashes(path: &[u8]) -> &[u8] {
    let end = path.iter().rposition(|&b| b != b'/').map_or(1, |at| at + 1);
    &path[..end.min(path.len())]
}

pub(super) fn parent(path: &[u8]) -> &[u8] {
    let path = without_trailing_slashes(path);
    let slash = path.iter().rposition(|&b| b == b'/').unwrap_or(0);
    without_trailing_slashes(&path[..slash.max(1).min(path.len())])
}

pub(super) fn extension(path: &[u8]) -> Option<&[u8]> {
    let name = basename(path);
    let dot = name.iter().rposition(|&b| b == b'.')?;
    (dot > 0 && valid_type(&name[dot + 1..])).then_some(&name[dot + 1..])
}

fn arg(bytes: &[u8]) -> p::Arg {
    p::Arg {
        address: bytes.as_ptr() as u64,
        bytes: bytes.len() as u64,
    }
}

fn spawn(
    executable: &[u8],
    arguments: &[p::Arg],
    session: u64,
    env: &p::Environment,
) -> Result<()> {
    spawn_application(
        executable,
        arguments,
        &[p::Attachment {
            handle: session,
            rights: p::LOOKUP,
        }],
        env,
    )
}

pub(super) fn launch(
    executable: &[u8],
    operand: &[u8],
    session: u64,
    env: &p::Environment,
) -> Result<()> {
    spawn(
        executable,
        &[arg(basename(executable)), arg(operand)],
        session,
        env,
    )
}

#[allow(dead_code)] // Only Find opens Properties in another process.
pub(super) fn launch_properties(path: &[u8], session: u64, env: &p::Environment) -> Result<()> {
    spawn(
        b"/bin/file-manager",
        &[arg(b"file-manager"), arg(b"--properties"), arg(path)],
        session,
        env,
    )
}

pub(super) struct Chooser {
    path: Buffer<u8>,
    apps: Buffer<App>,
    registry: Registry,
    current: Option<usize>,
    extension_exception: bool,
    pub selected: usize,
}

impl Chooser {
    pub fn path(&self) -> &[u8] {
        &self.path
    }
    pub fn len(&self) -> usize {
        self.apps.len()
    }
    pub fn label(&self, at: usize) -> &[u8] {
        self.apps[at].descriptor.label()
    }
    pub fn file_type(&self) -> Option<&FileType> {
        self.extension().and_then(|ext| self.registry.classify(ext))
    }
    pub fn extension(&self) -> Option<&[u8]> {
        extension(&self.path)
    }
    pub fn saves_extension_exception(&self) -> bool {
        self.extension_exception
    }
    fn preference_key(&self) -> Option<Key<'_>> {
        if !self.extension_exception
            && let Some(kind) = self.file_type()
        {
            return Some(Key::Type(&kind.mime));
        }
        self.extension().map(Key::Extension)
    }
    pub fn stock_artwork(&self, at: usize) -> Option<usize> {
        [
            b"/usr/launcher/editor.jsonc".as_slice(),
            b"/usr/launcher/font-viewer.jsonc",
            b"/usr/launcher/image-viewer.jsonc",
            b"/usr/launcher/json-editor.jsonc",
            b"/usr/launcher/hex-editor.jsonc",
            b"/usr/launcher/pdf-viewer.jsonc",
        ]
        .iter()
        .position(|id| *id == &*self.apps[at].id)
    }
    pub fn current(&self) -> Option<&[u8]> {
        self.current.map(|at| self.label(at))
    }
    pub fn can_save(&self, env: &p::Environment) -> bool {
        self.preference_key().is_some() && env.get(b"HOME").is_ok_and(|home| home.is_some())
    }

    /// The inner result reports preference publication after a successful
    /// spawn. A caller can report a save failure without retrying the launch.
    pub fn open(&self, save: bool, session: u64, env: &p::Environment) -> Result<Result<()>> {
        self.open_using(save, env, |app, path| {
            launch_handler(&app.descriptor, path, session, env)
        })
    }

    pub fn open_using(
        &self,
        save: bool,
        env: &p::Environment,
        launch: impl FnOnce(&App, &[u8]) -> Result<()>,
    ) -> Result<Result<()>> {
        let app = self.apps.get(self.selected).ok_or(-2)?;
        let profile = if save {
            let key = self.preference_key().ok_or(-22)?;
            let home = env.get(b"HOME")?.ok_or(-2)?;
            Some((key, home))
        } else {
            None
        };
        launch(app, &self.path)?;
        Ok(profile.map_or(Ok(()), |(key, home)| associations::set(home, key, &app.id)))
    }
}

pub(super) fn launch_handler(
    descriptor: &crate::launcher_descriptor::Descriptor,
    path: &[u8],
    session: u64,
    env: &p::Environment,
) -> Result<()> {
    let mut arguments = descriptor.argv()?;
    arguments.reserve_additional(1)?;
    arguments.push(arg(path));
    spawn(
        descriptor.executable().ok_or(-22)?,
        &arguments,
        session,
        env,
    )
}

/// The hint selects the default action. The loader still checks access,
/// quarantine and image format when spawning the selected program.
pub(super) fn check_file(path: &[u8]) -> Result<bool> {
    if !path.starts_with(b"/") || path.contains(&0) {
        return Err(-22);
    }
    let file = fs::open(path, p::FS_REGULAR | p::FS_NOFOLLOW, p::FS_METADATA, None)?;
    Ok(fs::timed_stat(&file)?.base.flags & p::FS_EXECUTABLE_HINT != 0)
}

fn interpreter(path: &[u8]) -> Option<&'static [u8]> {
    let ext = extension(path)?;
    [
        (b"lua".as_slice(), b"/bin/lua".as_slice()),
        (b"py", b"/bin/micropython"),
        (b"js", b"/bin/qjs"),
        (b"mjs", b"/bin/qjs"),
    ]
    .into_iter()
    .find_map(|(suffix, program)| ext.eq_ignore_ascii_case(suffix).then_some(program))
}

pub(super) fn runnable(path: &[u8], kind: u64) -> bool {
    kind == p::FS_FILE_KIND && (interpreter(path).is_some() || check_file(path) == Ok(true))
}

fn terminal(path: &[u8], program: Option<&[u8]>, session: u64, env: &p::Environment) -> Result<()> {
    let args = [
        arg(b"terminal"),
        arg(b"--run"),
        arg(parent(path)),
        arg(program.unwrap_or(path)),
        arg(path),
    ];
    spawn(
        b"/bin/terminal",
        &args[..if program.is_some() { 5 } else { 4 }],
        session,
        env,
    )
}

/// Only choose presentation here. The kernel parses the original directive,
/// checks the script and interpreter, and builds the actual argument vector.
fn shebang_target(header: &[u8]) -> Option<&[u8]> {
    let name = header
        .strip_prefix(b"#!")?
        .split(|b| *b == b'\n')
        .next()?
        .trim_ascii_start()
        .split(u8::is_ascii_whitespace)
        .next()?;
    name.starts_with(b"/").then_some(name)
}

fn spawn_program(path: &[u8], session: u64, env: &p::Environment) -> Result<()> {
    let file = fs::open(path, p::FS_REGULAR | p::FS_NOFOLLOW, p::FS_READ, None)?;
    let mut header = [0; 256];
    let len = fs::read(&file, 0, &mut header)?;
    let header = &header[..len];
    let console = if header.starts_with(b"\x7fELF") {
        !crate::program_icon::gui(&file)
    } else if header.starts_with(b"#!") {
        !shebang_target(header)
            .and_then(|target| fs::open(target, p::FS_REGULAR, p::FS_READ, None).ok())
            .is_some_and(|interpreter| crate::program_icon::gui(&interpreter))
    } else {
        // Registered binary packages retain native dispatch and the session grant.
        false
    };
    if console {
        terminal(path, None, session, env)
    } else {
        spawn(path, &[arg(basename(path))], session, env)
    }
}

/// Explicit Run can invoke an interpreter on an ordinary source document.
/// Never retry an executable via a suffix after native launch fails.
pub(super) fn run(path: &[u8], session: u64, env: &p::Environment) -> Result<()> {
    if check_file(path)? {
        return spawn_program(path, session, env);
    }
    let program = interpreter(path).ok_or(-13)?;
    let file = fs::open(
        path,
        p::FS_REGULAR | p::FS_NOFOLLOW,
        p::FS_METADATA | p::FS_READ,
        None,
    )?;
    match fs::quarantine_query_handle(&file) {
        Ok(false) | Err(-95) => terminal(path, Some(program), session, env),
        Ok(true) => Err(-13),
        Err(code) => Err(code),
    }
}

#[allow(dead_code)] // Only the open command dispatches across a process boundary.
pub(super) fn launch_program(path: &[u8], session: u64, env: &p::Environment) -> Result<()> {
    if !check_file(path)? {
        return Err(-13);
    }
    spawn_program(path, session, env)
}

/// Open a regular file, or return a chooser if a handler must be selected.
/// The path is absolute and counted, with no shell interpolation or PATH search.
pub(super) fn open(
    path: &[u8],
    force: bool,
    session: u64,
    env: &p::Environment,
) -> Result<Option<Chooser>> {
    open_using(
        path,
        force,
        env,
        |app, path| launch_handler(&app.descriptor, path, session, env),
        |path| spawn_program(path, session, env),
    )
}

pub(super) fn open_using(
    path: &[u8],
    force: bool,
    env: &p::Environment,
    launch: impl FnOnce(&App, &[u8]) -> Result<()>,
    run: impl FnOnce(&[u8]) -> Result<()>,
) -> Result<Option<Chooser>> {
    if check_file(path)? && !force {
        run(path)?;
        return Ok(None);
    }
    let apps = associations::discover()?;
    let home = env.get(b"HOME")?;
    let registry = Registry::load(home)?;
    let mut extension_exception = false;
    let current = if let Some(ext) = extension(path) {
        let extension = Key::Extension(ext);
        let legacy = associations::preference(&registry, home, extension)?;
        if let Some(kind) = registry.classify(ext) {
            let key = Key::Type(&kind.mime);
            if matches!(legacy, Preference::Missing) {
                associations::resolve(
                    &registry,
                    &apps,
                    key,
                    &associations::preference(&registry, home, key)?,
                )
            } else {
                extension_exception = true;
                associations::resolve(&registry, &apps, key, &legacy)
            }
        } else {
            associations::resolve(&registry, &apps, extension, &legacy)
        }
    } else {
        None
    };
    let mut chooser = Chooser {
        path: bytes(&[path])?,
        apps,
        registry,
        current,
        extension_exception,
        selected: current.unwrap_or(0),
    };
    if !force && let Some(index) = current {
        match launch(&chooser.apps[index], &chooser.path) {
            Ok(()) => return Ok(None),
            Err(-2 | -8 | -13 | -20) => {
                chooser.current = None;
            }
            Err(error) => return Err(error),
        }
    }
    Ok(Some(chooser))
}

#[cfg(test)]
#[test]
fn type_keys_and_shipped_defaults_are_case_insensitive() {
    assert_eq!(extension(b"/data/a.b/Hello.JPG"), Some(b"JPG".as_slice()));
    assert_eq!(extension(b"/data/.profile"), None);
    assert_eq!(extension(b"/data/x."), None);
    assert_eq!(extension(b"/data/x.bad key"), None);
    assert_eq!(extension(b"/data/.hidden.txt"), Some(b"txt".as_slice()));
}

fn uri_unreserved(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"-._~".contains(&byte)
}

fn uri_list(path: &[u8]) -> Result<Buffer<u8>> {
    let mut uri = Buffer::new();
    uri.append(b"file://")?;
    let hex = b"0123456789ABCDEF";
    for &byte in path {
        if byte == b'/' || uri_unreserved(byte) {
            uri.append(&[byte])?;
        } else {
            uri.append(&[b'%', hex[(byte >> 4) as usize], hex[(byte & 15) as usize]])?;
        }
    }
    uri.append(b"\r\n")?;
    Ok(uri)
}

pub(super) fn clipboard_item(path: &[u8], kind: u64, action: Action) -> Result<Buffer<u8>> {
    use crate::{clipboard_client::append_representation, clipboard_wire as wire};
    if !path.starts_with(b"/") || path.contains(&0) {
        return Err(-22);
    }
    let mut item = Buffer::new();
    match action {
        Action::ClipboardCut | Action::ClipboardCopy => {
            let intent = if action == Action::ClipboardCut {
                2u32
            } else {
                1u32
            };
            let length = u32::try_from(path.len()).map_err(|_| -36)?;
            let kind = match kind {
                p::FS_FILE_KIND | p::FS_DIRECTORY_KIND => kind as u32,
                _ => return Err(-95),
            };
            let mut native = Buffer::new();
            for word in [1, intent, kind, length] {
                native.append(&word.to_le_bytes())?;
            }
            native.append(path)?;
            append_representation(&mut item, wire::FILE_TRANSFER, &native)?;
        }
        Action::CopyPath => (),
        _ => return Err(-22),
    }
    if core::str::from_utf8(path).is_ok() {
        append_representation(&mut item, wire::TEXT, path)?;
        append_representation(&mut item, wire::URI_LIST, &uri_list(path)?)?;
    } else if action == Action::CopyPath {
        return Err(-84);
    }
    Ok(item)
}

pub(super) struct ClipboardEntry {
    pub path: Buffer<u8>,
    pub kind: Option<u64>,
}

#[allow(dead_code)] // Find publishes single items; File Manager supports multi-selection.
pub(super) fn clipboard_items(items: &[(&[u8], u64)], action: Action) -> Result<Buffer<u8>> {
    use crate::{clipboard_client::append_representation, clipboard_wire as wire};
    if items.is_empty() {
        return Err(-22);
    }
    if items.len() == 1 {
        return clipboard_item(items[0].0, items[0].1, action);
    }
    for &(path, _) in items {
        if !path.starts_with(b"/") || path.contains(&0) {
            return Err(-22);
        }
    }
    let mut out = Buffer::new();
    match action {
        Action::ClipboardCut | Action::ClipboardCopy => {
            let intent = if action == Action::ClipboardCut {
                2u32
            } else {
                1u32
            };
            let count = u32::try_from(items.len()).map_err(|_| -36)?;
            let mut native = Buffer::new();
            for word in [2u32, intent, count] {
                native.append(&word.to_le_bytes())?;
            }
            for &(path, kind) in items {
                let kind = match kind {
                    p::FS_FILE_KIND | p::FS_DIRECTORY_KIND => kind as u32,
                    _ => return Err(-95),
                };
                let length = u32::try_from(path.len()).map_err(|_| -36)?;
                native.append(&kind.to_le_bytes())?;
                native.append(&length.to_le_bytes())?;
                native.append(path)?;
            }
            append_representation(&mut out, wire::FILE_TRANSFER, &native)?;
        }
        Action::CopyPath => (),
        _ => return Err(-22),
    }
    if items
        .iter()
        .all(|&(path, _)| core::str::from_utf8(path).is_ok())
    {
        let mut text = Buffer::new();
        let mut uris = Buffer::new();
        for (i, &(path, _)) in items.iter().enumerate() {
            if i != 0 {
                text.append(b"\n")?;
            }
            text.append(path)?;
            uris.append(&uri_list(path)?)?;
        }
        append_representation(&mut out, wire::TEXT, &text)?;
        append_representation(&mut out, wire::URI_LIST, &uris)?;
    } else if action == Action::CopyPath {
        return Err(-84);
    }
    Ok(out)
}

fn decode_file_uri(uri: &[u8]) -> Result<Buffer<u8>> {
    let mut suffix = uri
        .strip_prefix(b"file://")
        .filter(|tail| tail.starts_with(b"/"))
        .ok_or(-22)?;
    let hex = |byte: u8| {
        char::from(byte)
            .to_digit(16)
            .map(|digit| digit as u8)
            .ok_or(-22)
    };
    let mut path = Buffer::new();
    while let Some((&byte, tail)) = suffix.split_first() {
        suffix = tail;
        let byte = match byte {
            b'%' => {
                let [first, second, rest @ ..] = suffix else {
                    return Err(-22);
                };
                suffix = rest;
                let decoded = (hex(*first)? << 4) | hex(*second)?;
                if matches!(decoded, 0 | b'/') {
                    return Err(-22);
                }
                decoded
            }
            b'/' => byte,
            value if uri_unreserved(value) => value,
            _ => return Err(-22),
        };
        path.append(&[byte])?;
    }
    Ok(path)
}

#[allow(dead_code)] // Find publishes offers; File Manager consumes single and multi-item offers.
pub(super) fn clipboard_sources(
    selection: &crate::clipboard_client::Selection,
) -> Result<(Buffer<ClipboardEntry>, bool)> {
    use crate::clipboard_wire as wire;
    let input = &selection.data;
    let mut entries = Buffer::new();
    if selection.mime == wire::FILE_TRANSFER {
        let fields = input.as_chunks::<4>().0;
        let field = |at| fields.get(at).copied().map(u32::from_le_bytes).ok_or(-22);
        let version = field(0)?;
        let intent = field(1)?;
        if !matches!(intent, 1 | 2) {
            return Err(-22);
        }
        let moving = intent == 2;
        if version == 1 {
            let kind = u64::from(field(2)?);
            let len = field(3)? as usize;
            if !matches!(kind, p::FS_FILE_KIND | p::FS_DIRECTORY_KIND) || input.len() - 16 != len {
                return Err(-22);
            }
            let source = &input[16..];
            if !source.starts_with(b"/") || source.contains(&0) {
                return Err(-22);
            }
            let mut path = Buffer::new();
            path.append(source)?;
            entries.reserve_additional(1)?;
            entries.push(ClipboardEntry {
                path,
                kind: Some(kind),
            });
            return Ok((entries, moving));
        }
        if version == 2 {
            let count = field(2)? as usize;
            if count == 0 {
                return Err(-22);
            }
            let mut at = 12usize;
            for _ in 0..count {
                if input.len().saturating_sub(at) < 8 {
                    return Err(-22);
                }
                let kind = u64::from(u32::from_le_bytes(input[at..at + 4].try_into().unwrap()));
                let len = u32::from_le_bytes(input[at + 4..at + 8].try_into().unwrap()) as usize;
                at += 8;
                if !matches!(kind, p::FS_FILE_KIND | p::FS_DIRECTORY_KIND)
                    || input.len().saturating_sub(at) < len
                {
                    return Err(-22);
                }
                let source = &input[at..at + len];
                at += len;
                if !source.starts_with(b"/") || source.contains(&0) {
                    return Err(-22);
                }
                let mut path = Buffer::new();
                path.append(source)?;
                entries.reserve_additional(1)?;
                entries.push(ClipboardEntry {
                    path,
                    kind: Some(kind),
                });
            }
            if at != input.len() {
                return Err(-22);
            }
            return Ok((entries, moving));
        }
        return Err(-22);
    }
    if selection.mime != wire::URI_LIST {
        return Err(-95);
    }
    for raw_line in input.split(|&b| b == b'\n') {
        let line = raw_line.strip_suffix(b"\r").unwrap_or(raw_line);
        if line.is_empty() || line.starts_with(b"#") {
            continue;
        }
        let path = decode_file_uri(line)?;
        entries.reserve_additional(1)?;
        entries.push(ClipboardEntry { path, kind: None });
    }
    if entries.is_empty() {
        return Err(-22);
    }
    Ok((entries, false))
}

#[allow(dead_code)] // Find publishes offers; File Manager consumes them.
pub(super) fn clipboard_source(
    selection: &crate::clipboard_client::Selection,
) -> Result<(Buffer<u8>, Option<u64>, bool)> {
    let (mut entries, moving) = clipboard_sources(selection)?;
    if entries.len() != 1 {
        return Err(-22);
    }
    let entry = entries.pop().unwrap();
    Ok((entry.path, entry.kind, moving))
}
