//! Counted paths, directory snapshots, and ordinary VFS transfers.
use super::work::{ChoiceOnConflict, Conflicts};
use crate::{
    buffer::Buffer,
    desktop::{Handle, Result, status},
    file_actions::{basename, parent, without_trailing_slashes},
    fs,
    launcher_descriptor::bytes,
};
use core::{
    ops::Range,
    sync::atomic::{AtomicBool, AtomicU32, Ordering},
};
use gultall_syscall as p;

pub(super) fn component(name: &[u8]) -> bool {
    !matches!(name, b"" | b"." | b"..")
        && name.len() <= 255
        && !name.contains(&b'/')
        && !name.contains(&0)
}

pub(super) fn child(dir: &[u8], name: &[u8]) -> Result<Buffer<u8>> {
    bytes(&[dir, if dir.ends_with(b"/") { b"" } else { b"/" }, name])
}

pub(super) fn cwd() -> Result<Buffer<u8>> {
    fs::current_directory()
}

pub(super) fn absolute(input: &[u8], base: &[u8], home: &[u8]) -> Result<Buffer<u8>> {
    let path = match input {
        b"" => return Err(-22),
        b"~" => bytes(&[home])?,
        path if path.contains(&0) => return Err(-22),
        path if path.starts_with(b"~/") => child(home, &path[2..])?,
        path if path.starts_with(b"/") => bytes(&[path])?,
        path => child(base, path)?,
    };
    if !path.starts_with(b"/") {
        return Err(-22);
    }
    bytes(&[without_trailing_slashes(&path)])
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Key {
    #[default]
    Name,
    Size,
    Date,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Order {
    pub folders: bool,
    pub key: Key,
    pub descending: bool,
}
impl Default for Order {
    fn default() -> Self {
        Self {
            folders: true,
            key: Key::Name,
            descending: false,
        }
    }
}

pub(super) struct Row {
    name: Range<usize>,
    pub kind: u64,
    pub inode: Option<u64>,
    metadata: Option<i128>,
}

pub(super) struct Listing {
    names: Buffer<u8>,
    pub rows: Buffer<Row>,
}

impl Listing {
    pub fn empty() -> Self {
        Self {
            names: Buffer::new(),
            rows: Buffer::new(),
        }
    }

    pub fn name(&self, index: usize) -> &[u8] {
        &self.names[self.rows[index].name.clone()]
    }

    pub fn append(&mut self, name: &[u8], kind: u64) -> Result<()> {
        self.rows.reserve_additional(1)?;
        let start = self.names.len();
        self.names.append(name)?;
        self.rows.push(Row {
            name: start..self.names.len(),
            kind,
            inode: None,
            metadata: None,
        });
        Ok(())
    }

    pub fn read(path: &[u8], hidden: bool, stop: &AtomicBool) -> Result<Self> {
        Self::read_kind(path, hidden, false, stop)
    }

    pub fn read_resolved(
        path: &[u8],
        hidden: bool,
        displayed: bool,
        order: Order,
        stop: &AtomicBool,
    ) -> Result<(Buffer<u8>, Self, Option<super::watch::Subscription>)> {
        let (dir, with_metadata) = match fs::open(
            path,
            p::FS_DIRECTORY,
            p::FS_ENUMERATE | p::FS_METADATA,
            None,
        ) {
            Ok(dir) => (dir, true),
            Err(-13) => (
                fs::open(path, p::FS_DIRECTORY, p::FS_ENUMERATE, None)?,
                false,
            ),
            Err(error) => return Err(error),
        };
        // Sample first, so changes during enumeration trigger a new scan.
        let generation = match super::watch::generation(dir.0, 0) {
            Ok(generation) => Some(generation),
            Err(-95 | -75) => None,
            Err(error) => return Err(error),
        };
        let mut listing = Self::scan(&dir, hidden, false, stop)?;
        checkpoint(stop)?;
        let resolved = if with_metadata {
            fs::directory_path(&dir)?
        } else if displayed {
            // A background scan already has the visible absolute path. It
            // must not borrow process cwd while a navigation is resolving.
            bytes(&[path])?
        } else {
            resolve_directory(path)?
        };
        // Only displayed lists need optional metadata. Keep these lookups on
        // the listing worker, and never follow a symlink to obtain a sort key.
        if order.key != Key::Name {
            for i in 0..listing.rows.len() {
                checkpoint(stop)?;
                let path = child(&resolved, listing.name(i))?;
                let row = &mut listing.rows[i];
                if let Ok(stat) = timed_metadata(&path, row.kind)
                    && Some(stat.base.base.inode) == row.inode
                    && stat.base.base.kind == row.kind
                {
                    row.metadata = match order.key {
                        Key::Size => Some(i128::from(stat.base.base.bytes)),
                        Key::Date if stat.modified != i64::MIN => Some(i128::from(stat.modified)),
                        _ => None,
                    };
                }
            }
        }
        if order != Order::default() {
            listing.sort(order);
        }
        let watch = generation.map(|generation| super::watch::Subscription { dir, generation });
        Ok((resolved, listing, watch))
    }

    pub fn same_row(&self, index: usize, other: &Self, candidate: usize) -> bool {
        self.rows[index].kind == other.rows[candidate].kind
            && self.rows[index].inode == other.rows[candidate].inode
            && self.name(index) == other.name(candidate)
    }

    pub fn same_entries(&self, other: &Self) -> bool {
        self.rows.len() == other.rows.len()
            && (0..self.rows.len()).all(|index| self.same_row(index, other, index))
    }

    pub fn same_directories(&self, other: &Self) -> bool {
        let mut a = (0..self.rows.len()).filter(|&i| self.rows[i].kind == p::FS_DIRECTORY_KIND);
        let mut b = (0..other.rows.len()).filter(|&i| other.rows[i].kind == p::FS_DIRECTORY_KIND);
        loop {
            match (a.next(), b.next()) {
                (Some(i), Some(j)) if self.same_row(i, other, j) => {}
                (None, None) => return true,
                _ => return false,
            }
        }
    }

    pub fn directories(path: &[u8], hidden: bool, stop: &AtomicBool) -> Result<Self> {
        Self::read_kind(path, hidden, true, stop)
    }

    fn read_kind(
        path: &[u8],
        hidden: bool,
        directories_only: bool,
        stop: &AtomicBool,
    ) -> Result<Self> {
        let dir = fs::open(path, p::FS_DIRECTORY, p::FS_ENUMERATE, None)?;
        Self::scan(&dir, hidden, directories_only, stop)
    }

    fn scan(dir: &Handle, hidden: bool, directories_only: bool, stop: &AtomicBool) -> Result<Self> {
        let mut listing = Self::empty();
        let mut name = [0; 255];
        let mut cookie = 0;
        while let Some(entry) = fs::enumerate(dir, cookie, &mut name)? {
            checkpoint(stop)?;
            cookie = entry.next_cookie;
            let name = &name[..entry.name_bytes as usize];
            if !component(name)
                || !hidden && name.starts_with(b".")
                || directories_only && entry.kind != p::FS_DIRECTORY_KIND
            {
                continue;
            }
            listing.append(name, entry.kind)?;
            listing.rows.last_mut().unwrap().inode = Some(entry.inode);
        }
        listing.sort(Order::default());
        Ok(listing)
    }

    fn sort(&mut self, order: Order) {
        let names = &self.names;
        self.rows.sort_unstable_by(|a, b| {
            let folder = |row: &Row| order.folders && row.kind == p::FS_DIRECTORY_KIND;
            let direction =
                |cmp: core::cmp::Ordering| if order.descending { cmp.reverse() } else { cmp };
            let name = || {
                let left = &names[a.name.clone()];
                let right = &names[b.name.clone()];
                left.iter()
                    .map(u8::to_ascii_lowercase)
                    .cmp(right.iter().map(u8::to_ascii_lowercase))
                    .then_with(|| left.cmp(right))
            };
            folder(b).cmp(&folder(a)).then_with(|| {
                if order.key == Key::Name {
                    return direction(name());
                }
                b.metadata
                    .is_some()
                    .cmp(&a.metadata.is_some())
                    .then_with(|| direction(a.metadata.cmp(&b.metadata)))
                    .then_with(name)
            })
        });
    }
}

fn entry(path: &[u8], flags: u64) -> p::FsPathDesc {
    p::FsPathDesc {
        size: size_of::<p::FsPathDesc>() as u64,
        version: 1,
        flags,
        path: path.as_ptr() as u64,
        path_bytes: path.len() as u64,
    }
}

pub(super) fn mkdir(path: &[u8]) -> Result<()> {
    let d = entry(path, 0);
    // SAFETY: immutable descriptor and counted path are resident through mkdir.
    status(unsafe { p::fs_mkdir(&d as *const _ as u64) }).map(drop)
}

// Without metadata rights directory resolution falls back to chdir/getcwd.
// Other tabs can be listing at the same time. Serialize the process-wide
// operation, including the chdir used when releasing removable media.
fn with_cwd<T>(operation: impl FnOnce() -> Result<T>) -> Result<T> {
    static BUSY: AtomicU32 = AtomicU32::new(0);
    while BUSY
        .compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        match p::futex_wait(&BUSY, 1, None) {
            0 | -11 => continue,
            error => return Err(error),
        }
    }
    let result = operation();
    BUSY.store(0, Ordering::Release);
    p::futex_wake(&BUSY, 1);
    result
}

pub(super) fn chdir(path: &[u8]) -> Result<()> {
    with_cwd(|| change_directory(path))
}

fn change_directory(path: &[u8]) -> Result<()> {
    let d = entry(path, 0);
    // SAFETY: immutable descriptor and counted path are resident through chdir.
    status(unsafe { p::fs_chdir(&d as *const _ as u64) }).map(drop)
}

/// Resolve a directory pathname through the VFS so parent navigation and tree
/// selection operate on the actual physical directory rather than entered
/// `.`, `..`, or symlink spellings.
pub(super) fn resolve_directory(path: &[u8]) -> Result<Buffer<u8>> {
    with_cwd(|| match change_directory(path) {
        Ok(()) => cwd(),
        Err(-13) => {
            let name = basename(path);
            if path != b"/" && component(name) && change_directory(parent(path)).is_ok() {
                return child(&cwd()?, name);
            }
            bytes(&[path])
        }
        Err(-12) => Err(-12),
        Err(_) => bytes(&[path]),
    })
}

pub(super) fn remove(path: &[u8], directory: bool) -> Result<()> {
    let d = entry(path, if directory { p::FS_REMOVE_DIRECTORY } else { 0 });
    // SAFETY: immutable descriptor and counted path are resident through remove.
    status(unsafe { p::fs_remove(&d as *const _ as u64) }).map(drop)
}

pub(super) use crate::fs::remove_expected;

pub(super) fn rename(source: &[u8], target: &[u8], directory: bool) -> Result<()> {
    let d = p::FsRenameDesc {
        size: size_of::<p::FsRenameDesc>() as u64,
        version: 1,
        flags: if directory {
            p::FS_RENAME_SOURCE_DIRECTORY
        } else {
            0
        },
        old_path: source.as_ptr() as u64,
        old_path_bytes: source.len() as u64,
        new_path: target.as_ptr() as u64,
        new_path_bytes: target.len() as u64,
    };
    // SAFETY: the descriptor and both immutable counted paths are resident.
    status(unsafe { p::fs_rename(&d as *const _ as u64) }).map(drop)
}

pub(super) fn metadata_handle(path: &[u8], kind: u64) -> Result<crate::desktop::Handle> {
    let flags = p::FS_NOFOLLOW
        | if kind == p::FS_DIRECTORY_KIND {
            p::FS_DIRECTORY
        } else {
            0
        };
    fs::open(path, flags, p::FS_METADATA, None)
}

pub(super) fn metadata(path: &[u8], kind: u64) -> Result<p::FsMetadata> {
    fs::stat(&metadata_handle(path, kind)?)
}

pub(super) fn timed_metadata(path: &[u8], kind: u64) -> Result<p::FsMetadataV3> {
    fs::timed_stat(&metadata_handle(path, kind)?)
}

pub(super) fn kind(path: &[u8]) -> Result<u64> {
    match metadata(path, p::FS_FILE_KIND) {
        Ok(info) => Ok(info.kind),
        Err(-21) => Ok(p::FS_DIRECTORY_KIND),
        Err(error) => Err(error),
    }
}

pub(super) fn follow(mut path: Buffer<u8>) -> Result<(Buffer<u8>, u64)> {
    for _ in 0..=40 {
        let kind = kind(&path)?;
        if kind != p::FS_SYMLINK_KIND {
            return Ok((path, kind));
        }
        let handle = metadata_handle(&path, kind)?;
        let target = fs::read_link(&handle)?;
        path = if target.starts_with(b"/") {
            target
        } else {
            child(parent(&path), &target)?
        };
    }
    Err(-40)
}

pub(super) use crate::fs::write;

pub(super) fn identity(meta: &p::FsMetadata) -> (u64, u64) {
    (meta.instance, meta.inode)
}

pub(super) fn checkpoint(stop: &AtomicBool) -> Result<()> {
    if stop.load(Ordering::Relaxed) {
        Err(-125)
    } else {
        Ok(())
    }
}

pub(super) fn source_quarantined(handle: &Handle) -> Result<bool> {
    match fs::quarantine_query_handle(handle) {
        Ok(marked) => Ok(marked),
        Err(-95) => Ok(false),
        Err(code) => Err(code),
    }
}

pub(super) fn rename_exclusive(source: &[u8], target: &[u8], witness: &Handle) -> Result<()> {
    rename_retained(source, target, witness, false)
}

fn rename_retained(source: &[u8], target: &[u8], witness: &Handle, directory: bool) -> Result<()> {
    rename_checked(source, target, witness, directory, None)
}

fn rename_checked(
    source: &[u8],
    target: &[u8],
    witness: &Handle,
    directory: bool,
    replace: Option<(u64, u64)>,
) -> Result<()> {
    let (instance, inode) = identity(&fs::stat(witness)?);
    let d = p::FsRenameExpectedDesc {
        size: size_of::<p::FsRenameExpectedDesc>() as u64,
        version: 2,
        flags: if replace.is_some() {
            p::FS_RENAME_MATCH_DEST
        } else {
            p::FS_RENAME_NO_REPLACE
        } | p::FS_RENAME_MATCH_SOURCE
            | if directory {
                p::FS_RENAME_SOURCE_DIRECTORY
            } else {
                0
            },
        old_path: source.as_ptr() as u64,
        old_path_bytes: source.len() as u64,
        new_path: target.as_ptr() as u64,
        new_path_bytes: target.len() as u64,
        expected_source_instance: instance,
        expected_source_inode: inode,
        expected_dest_instance: replace.unwrap_or_default().0,
        expected_dest_inode: replace.unwrap_or_default().1,
    };
    // SAFETY: descriptor and counted paths remain readable and the witness pins its inode.
    status(unsafe { p::fs_rename(&d as *const _ as u64) }).map(drop)
}

enum Policy<'a> {
    Exclusive,
    Ask(&'a Conflicts<'a>),
    Approved(&'a Handle),
}

fn approve(source: &[u8], target: &[u8], conflicts: &Conflicts<'_>) -> Result<Option<Handle>> {
    let witness = metadata_handle(target, p::FS_FILE_KIND)?;
    if fs::stat(&witness)?.kind != p::FS_FILE_KIND {
        return Err(-17);
    }
    Ok(match conflicts.choose(source, target)? {
        ChoiceOnConflict::Skip => None,
        ChoiceOnConflict::Overwrite => Some(witness),
    })
}

fn overwrite(target: &[u8], input: &Handle, witness: &Handle, quarantined: bool) -> Result<Handle> {
    let expected = identity(&fs::stat(witness)?);
    if expected == identity(&fs::stat(input)?) {
        return Err(-22);
    }
    let output = fs::open(
        target,
        p::FS_REGULAR | p::FS_NOFOLLOW,
        p::FS_WRITE | p::FS_TRUNCATE | p::FS_METADATA,
        None,
    )?;
    if identity(&fs::stat(&output)?) != expected {
        return Err(-116);
    }
    if quarantined {
        mark(&output)?;
    }
    let desc = p::FsTruncateDesc {
        size: size_of::<p::FsTruncateDesc>() as u64,
        version: 1,
        flags: 0,
        handle: output.0,
        bytes: 0,
    };
    // SAFETY: the descriptor is resident, and only the checked handle is truncated.
    status(unsafe { p::fs_truncate(&desc as *const _ as u64) })?;
    Ok(output)
}

type CopyResult = (Handle, Option<(u64, u64)>);

fn copy_file(
    source: &[u8],
    target: &[u8],
    verify: bool,
    expected: Option<(u64, u64)>,
    stop: &AtomicBool,
    policy: Policy<'_>,
) -> Result<Option<CopyResult>> {
    let input = fs::open(
        source,
        p::FS_REGULAR | p::FS_NOFOLLOW,
        p::FS_READ | p::FS_METADATA,
        None,
    )?;
    let original = (verify || expected.is_some())
        .then(|| fs::stat(&input).map(|m| identity(&m)))
        .transpose()?;
    if expected.is_some() && original != expected {
        return Err(-116);
    }
    let quarantined = source_quarantined(&input)?;
    let rights = p::FS_WRITE | if verify { p::FS_METADATA } else { 0 };
    let flags = p::FS_CREATE | if quarantined { p::FS_QUARANTINE } else { 0 };
    let output = match policy {
        Policy::Approved(witness) => overwrite(target, &input, witness, quarantined)?,
        _ => match fs::open(target, flags, rights, None) {
            Err(-17) => {
                let Policy::Ask(conflicts) = policy else {
                    return Err(-17);
                };
                let Some(witness) = approve(source, target, conflicts)? else {
                    return Ok(None);
                };
                checkpoint(stop)?;
                overwrite(target, &input, &witness, quarantined)?
            }
            other => other?,
        },
    };
    let mut heap = Buffer::new();
    let mut fallback = [0u8; 4096];
    let data: &mut [u8] = if heap.reserve(32768).is_ok() {
        for _ in 0..32768 {
            heap.push(0);
        }
        &mut heap
    } else {
        &mut fallback
    };
    let mut offset = 0usize;
    loop {
        checkpoint(stop)?;
        let count = fs::read(&input, offset, data)?;
        if count == 0 {
            if verify
                && identity(&fs::stat(&output)?) != identity(&metadata(target, p::FS_FILE_KIND)?)
            {
                return Err(-116);
            }
            return Ok(Some((input, original)));
        }
        write(&output, offset, &data[..count])?;
        offset = offset.checked_add(count).ok_or(-75)?;
    }
}

struct Level {
    source: Buffer<u8>,
    target: Buffer<u8>,
    directory: Handle,
    cookie: u64,
}

struct CopiedItem {
    path: Buffer<u8>,
    witness: Handle,
    saved: p::FsMetadataV3,
}

impl CopiedItem {
    fn new(path: &[u8], kind: u64) -> Result<Self> {
        let witness = metadata_handle(path, kind)?;
        let saved = fs::timed_stat(&witness)?;
        Ok(Self {
            path: bytes(&[path])?,
            witness,
            saved,
        })
    }

    fn check(&self, check_modified: bool) -> Result<()> {
        let saved = &self.saved.base.base;
        let live = timed_metadata(&self.path, saved.kind)?;
        let meta = &live.base.base;
        if identity(meta) != identity(saved)
            || meta.kind != saved.kind
            || check_modified && (meta.bytes != saved.bytes || live.modified != self.saved.modified)
        {
            return Err(-116);
        }
        Ok(())
    }
}

/// The postorder removal list contains only entries copied by this operation.
/// Held handles disallow inode reuse until a conditional deletion completes.
pub(super) struct Copied(Buffer<CopiedItem>);

impl Copied {
    fn add(&mut self, item: CopiedItem) -> Result<()> {
        self.0.reserve_additional(1)?;
        self.0.push(item);
        Ok(())
    }

    pub fn revalidate(&self) -> Result<()> {
        for item in self.0.iter() {
            item.check(true)?;
        }
        Ok(())
    }

    pub fn remove(self, stop: &AtomicBool) -> Result<()> {
        for item in self.0.iter() {
            checkpoint(stop)?;
            let meta = &item.saved.base.base;
            let directory = meta.kind == p::FS_DIRECTORY_KIND;
            // Earlier child removals can change the directory timestamp.
            item.check(!directory)?;
            let pinned = identity(&fs::stat(&item.witness)?);
            remove_expected(&item.path, directory, pinned)?;
        }
        Ok(())
    }
}

fn target_folder(
    path: &[u8],
    quarantined: bool,
    merge: bool,
    source: (u64, u64),
) -> Result<Handle> {
    let flags = p::FS_CREATE | p::FS_DIRECTORY | if quarantined { p::FS_QUARANTINE } else { 0 };
    match fs::open(path, flags, p::FS_METADATA, None) {
        Err(-17) if merge => {
            let directory = metadata_handle(path, p::FS_DIRECTORY_KIND)?;
            let meta = fs::stat(&directory)?;
            if meta.kind != p::FS_DIRECTORY_KIND || identity(&meta) == source {
                return Err(-22);
            }
            if quarantined {
                mark(&directory)?;
            }
            Ok(directory)
        }
        result => result,
    }
}

fn copy_tree(
    source: &[u8],
    target: &[u8],
    destination: &[u8],
    stop: &AtomicBool,
    mut copied: Option<&mut Copied>,
    conflicts: Option<&Conflicts<'_>>,
    expected: Option<(u64, u64)>,
) -> Result<()> {
    let directory = fs::open(
        source,
        p::FS_DIRECTORY | p::FS_NOFOLLOW,
        p::FS_ENUMERATE | p::FS_METADATA,
        None,
    )?;
    let source_id = identity(&fs::stat(&directory)?);
    if expected.is_some_and(|id| id != source_id) {
        return Err(-116);
    }
    let root_quarantined = source_quarantined(&directory)?;
    // Walk actual VFS parents, including through a symlink alias to a
    // descendant. Lexical path prefix checks would miss that case.
    let mut ancestor = bytes(&[destination])?;
    let mut last = None;
    loop {
        checkpoint(stop)?;
        let id = identity(&fs::stat(&fs::open(
            &ancestor,
            p::FS_DIRECTORY,
            p::FS_METADATA,
            None,
        )?)?);
        if id == source_id {
            return Err(-22);
        }
        if Some(id) == last {
            break;
        }
        last = Some(id);
        ancestor.append(b"/..")?;
    }

    let target_directory = target_folder(target, root_quarantined, conflicts.is_some(), source_id)?;
    let target_id = identity(&fs::stat(&target_directory)?);
    let mut stack = Buffer::new();
    stack.reserve(1)?;
    stack.push(Level {
        source: bytes(&[source])?,
        target: bytes(&[target])?,
        directory,
        cookie: 0,
    });
    let mut name = [0; 255];
    while let Some(level) = stack.last_mut() {
        checkpoint(stop)?;
        let Some(entry) = fs::enumerate(&level.directory, level.cookie, &mut name)? else {
            let completed = stack.pop().unwrap();
            if let Some(proof) = &mut copied {
                preserve_acl(&completed.source, &completed.target, p::FS_DIRECTORY_KIND)?;
                let saved = fs::timed_stat(&completed.directory)?;
                proof.add(CopiedItem {
                    path: completed.source,
                    witness: completed.directory,
                    saved,
                })?;
            }
            continue;
        };
        level.cookie = entry.next_cookie;
        let name = &name[..entry.name_bytes as usize];
        if !component(name) {
            continue;
        }
        let source = child(&level.source, name)?;
        let target = child(&level.target, name)?;
        if copied.is_some() {
            let metadata = metadata(&source, entry.kind)?;
            if metadata.instance != source_id.0 {
                return Err(-16);
            }
            if metadata.inode != entry.inode {
                return Err(-116);
            }
        }
        match entry.kind {
            p::FS_FILE_KIND => {
                if let Some(proof) = &mut copied {
                    proof.add(copy_regular_for_restore(&source, &target, stop)?)?;
                } else {
                    copy_file(
                        &source,
                        &target,
                        false,
                        None,
                        stop,
                        Policy::Ask(conflicts.ok_or(-17)?),
                    )?;
                }
            }
            p::FS_DIRECTORY_KIND => {
                let directory = fs::open(
                    &source,
                    p::FS_DIRECTORY | p::FS_NOFOLLOW,
                    p::FS_ENUMERATE | p::FS_METADATA,
                    None,
                )?;
                if identity(&fs::stat(&directory)?) == target_id {
                    return Err(-22);
                }
                target_folder(
                    &target,
                    source_quarantined(&directory)?,
                    conflicts.is_some(),
                    identity(&fs::stat(&directory)?),
                )?;
                stack.reserve_additional(1)?;
                stack.push(Level {
                    source,
                    target,
                    directory,
                    cookie: 0,
                });
            }
            p::FS_SYMLINK_KIND if copied.is_some() => {
                copied.as_mut().unwrap().add(copy_link(&source, &target)?)?;
            }
            _ => return Err(-95),
        }
    }
    Ok(())
}

fn mark(output: &Handle) -> Result<()> {
    let desc = p::FsQuarantineDesc {
        size: size_of::<p::FsQuarantineDesc>() as u64,
        version: 1,
        flags: p::QUARANTINE_HANDLE,
        operation: p::QUARANTINE_SET,
        target: output.0,
        target_bytes: 0,
    };
    // SAFETY: the descriptor is live and handle mode has no user pointers.
    status(unsafe { p::fs_quarantine(&desc) })?;
    Ok(())
}

fn copy_link(source: &[u8], target: &[u8]) -> Result<CopiedItem> {
    let item = CopiedItem::new(source, p::FS_SYMLINK_KIND)?;
    fs::symlink(&fs::read_link(&item.witness)?, target)?;
    if source_quarantined(&item.witness)? {
        let output = metadata_handle(target, p::FS_SYMLINK_KIND)?;
        mark(&output)?;
    }
    preserve_acl(source, target, p::FS_SYMLINK_KIND)?;
    Ok(item)
}

fn copy_regular_for_restore(source: &[u8], target: &[u8], stop: &AtomicBool) -> Result<CopiedItem> {
    let item = CopiedItem::new(source, p::FS_FILE_KIND)?;
    let (input, _) = copy_file(source, target, true, None, stop, Policy::Exclusive)?.ok_or(-17)?;
    if identity(&fs::stat(&input)?) != identity(&item.saved.base.base) {
        return Err(-116);
    }
    preserve_acl(source, target, p::FS_FILE_KIND)?;
    Ok(item)
}

fn acl_desc(path: &[u8], operation: u64, buffer: u64, len: usize) -> p::FsAclDesc {
    p::FsAclDesc {
        size: size_of::<p::FsAclDesc>() as u64,
        version: 1,
        flags: p::ACL_NOFOLLOW | p::ACL_TYPED,
        operation,
        path: path.as_ptr() as u64,
        path_bytes: path.len() as u64,
        buffer,
        bytes: len as u64,
    }
}

fn inspect_acl(path: &[u8], output: &mut [u8]) -> Result<usize> {
    let d = acl_desc(
        path,
        p::ACL_INSPECT,
        output.as_mut_ptr() as u64,
        output.len(),
    );
    // SAFETY: lookup input and exclusive output buffers are disjoint and live.
    status(unsafe { p::fs_acl(&d) }).map(|size| size as usize)
}

fn set_acl(path: &[u8], operation: u64, policy: &[u8]) -> Result<()> {
    let d = acl_desc(path, operation, policy.as_ptr() as u64, policy.len());
    // SAFETY: path and policy are live immutable counted input buffers.
    status(unsafe { p::fs_acl(&d) }).map(drop)
}

fn split_policy(bytes: &[u8]) -> Result<(&[u8], &[u8])> {
    let header = bytes.get(..4).ok_or(-74)?;
    let rules = usize::from(u16::from_le_bytes([header[2], header[3]]));
    bytes.split_at_checked(4 + rules * 20).ok_or(-74)
}

fn preserve_acl(source: &[u8], target: &[u8], kind: u64) -> Result<()> {
    let mut original = [0; p::ACL_MAX_BYTES];
    let mut created = [0; p::ACL_MAX_BYTES];
    let len = inspect_acl(source, &mut original)?;
    let target_len = inspect_acl(target, &mut created)?;
    if len < 20 || target_len < 20 || original[4..20] != created[4..20] {
        return Err(-13);
    }
    let (access, defaults) = split_policy(&original[20..len])?;
    if kind == p::FS_DIRECTORY_KIND {
        let (files, directories) = split_policy(defaults)?;
        set_acl(target, p::ACL_SET_DEFAULT_FILE, files)?;
        set_acl(target, p::ACL_SET_DEFAULT_DIRECTORY, directories)?;
    }
    set_acl(target, p::ACL_SET_ACCESS, access)
}

pub(super) fn copy_for_restore(
    source: &[u8],
    target: &[u8],
    destination: &[u8],
    kind: u64,
    stop: &AtomicBool,
) -> Result<Copied> {
    let mut proof = Copied(Buffer::new());
    match kind {
        p::FS_DIRECTORY_KIND => copy_tree(
            source,
            target,
            destination,
            stop,
            Some(&mut proof),
            None,
            None,
        )?,
        p::FS_FILE_KIND => proof.add(copy_regular_for_restore(source, target, stop)?)?,
        p::FS_SYMLINK_KIND => proof.add(copy_link(source, target)?)?,
        _ => return Err(-95),
    };
    Ok(proof)
}

/// Retain the dragged source until the ordinary transfer finishes. The drop's
/// directory identity is checked under the source process's own VFS authority.
pub(super) struct TransferGuard {
    pub source: Handle,
    pub destination: Handle,
}

pub(super) fn transfer(
    source: &[u8],
    destination: &[u8],
    kind: u64,
    moving: bool,
    guard: Option<&TransferGuard>,
    stop: &AtomicBool,
    conflicts: &Conflicts<'_>,
) -> Result<()> {
    checkpoint(stop)?;
    let target = child(destination, basename(source))?;
    let is_dir = kind == p::FS_DIRECTORY_KIND;
    let expected = if let Some(guard) = guard {
        let current = metadata(destination, p::FS_DIRECTORY_KIND)?;
        if identity(&current) != identity(&fs::stat(&guard.destination)?) {
            return Err(-116);
        }
        if source == &*target {
            return Err(-22);
        }
        Some(identity(&fs::stat(&guard.source)?))
    } else {
        None
    };
    if moving {
        let pinned;
        let witness = match guard {
            Some(guard) => &guard.source,
            None => {
                pinned = metadata_handle(source, kind)?;
                &pinned
            }
        };
        let original = identity(&fs::stat(witness)?);
        let replacement;
        let policy = match rename_retained(source, &target, witness, is_dir) {
            Err(-18) if !is_dir => Policy::Ask(conflicts),
            Err(-17) if !is_dir => {
                let Some(existing) = approve(source, &target, conflicts)? else {
                    return Ok(());
                };
                checkpoint(stop)?;
                let id = identity(&fs::stat(&existing)?);
                if id == original {
                    return Err(-22);
                }
                // Native moves preserve the inode. FAT has no MATCH_DEST,
                // so overwrite the checked open file before conditional removal.
                match rename_checked(source, &target, witness, false, Some(id)) {
                    Err(-95) => {
                        replacement = existing;
                        Policy::Approved(&replacement)
                    }
                    other => return other,
                }
            }
            result => return result,
        };
        let Some((input, _)) = copy_file(source, &target, true, Some(original), stop, policy)?
        else {
            return Ok(());
        };
        checkpoint(stop)?;
        drop(input);
        // The metadata witness pins the source through conditional deletion.
        return remove_expected(source, false, original);
    }
    match kind {
        p::FS_DIRECTORY_KIND => copy_tree(
            source,
            &target,
            destination,
            stop,
            None,
            Some(conflicts),
            expected,
        ),
        p::FS_FILE_KIND => copy_file(
            source,
            &target,
            false,
            expected,
            stop,
            Policy::Ask(conflicts),
        )
        .map(drop),
        _ => Err(-95),
    }
}

#[cfg(test)]
#[test]
fn grouping_direction_missing_values_and_ties() {
    let mut list = Listing::empty();
    for (name, kind, metric) in [
        (b"d", p::FS_DIRECTORY_KIND, Some(2)),
        (b"a", p::FS_FILE_KIND, Some(3)),
        (b"b", p::FS_FILE_KIND, Some(2)),
        (b"c", p::FS_FILE_KIND, None),
    ] {
        list.append(name, kind).unwrap();
        list.rows.last_mut().unwrap().metadata = metric;
    }
    for (key, descending, mixed, grouped) in [
        (Key::Name, false, b"abcd", b"dabc"),
        (Key::Name, true, b"dcba", b"dcba"),
        (Key::Size, false, b"bdac", b"dbac"),
        (Key::Size, true, b"abdc", b"dabc"),
        (Key::Date, false, b"bdac", b"dbac"),
        (Key::Date, true, b"abdc", b"dabc"),
    ] {
        for (folders, expected) in [(false, mixed), (true, grouped)] {
            list.sort(Order {
                key,
                descending,
                folders,
            });
            for (i, &byte) in expected.iter().enumerate() {
                assert_eq!(list.name(i), [byte]);
            }
        }
    }
}
