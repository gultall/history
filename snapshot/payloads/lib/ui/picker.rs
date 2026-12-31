use crate::desktop::{DEFAULT_DOUBLE_CLICK_NS, WINDOW_CLICK_INTERVAL};
use core::{cell::OnceCell, ops::Range};

use crate::{
    Buttons, Choice, DeviceKey, EjectOutcome, Icon, Input, Message, Mode, RemovableDevices, Result,
    buffer::Buffer,
    desktop::{
        PixelRect, WINDOW_BUTTON, WINDOW_CONFIGURE, WINDOW_KEY, WINDOW_LOCK_STATE, WINDOW_RESET,
        WINDOW_WHEEL,
    },
    dialog_paint::{contains, point, rect},
    eject_device, fs,
    path_field::{Field, Pointer},
    reconcile_eject_outcome,
};
use gultall_syscall as p;

#[path = "picker/view.rs"]
mod view;

const ROW: usize = 23;
const TOP: usize = 65;
const SIDE: usize = 144;
const DEVICE_HEADER: usize = 20;
const DEVICE_ROW: usize = 22;
const EJECT_WIDTH: usize = 18;
const PATH_LIMIT: usize = 4096; // Native counted VFS pathname limit.

impl Mode<'_> {
    fn is_directory(self) -> bool {
        matches!(self, Self::Directory)
    }

    fn filter_count(self) -> usize {
        match self {
            Self::OpenFiltered(filters) => filters.len(),
            #[cfg(ui_shared)]
            Self::AbiFilters(filters) => filters.len(),
            _ => 0,
        }
    }

    fn label(&self, index: usize) -> Option<&str> {
        let index = index.checked_sub(1)?;
        match self {
            Self::OpenFiltered(filters) => filters.get(index).map(|filter| filter.label),
            #[cfg(ui_shared)]
            Self::AbiFilters(filters) => {
                // SAFETY: picker creation validates and borrows the filter records.
                unsafe { filters.get(index)?.label.utf8() }.ok()
            }
            _ => None,
        }
    }

    fn matches(self, index: usize, name: &[u8]) -> bool {
        let Some(index) = index.checked_sub(1) else {
            return true;
        };
        match self {
            Self::OpenFiltered(filters) => filters
                .get(index)
                .is_none_or(|filter| matches_filter(name, filter)),
            #[cfg(ui_shared)]
            Self::AbiFilters(filters) => {
                let Some(filter) = filters.get(index) else {
                    return true;
                };
                // SAFETY: picker creation validates and borrows the filter records.
                let extensions = unsafe { filter.extensions.get() }.unwrap_or_default();
                extension(name).is_some_and(|ext| {
                    extensions.iter().any(|bytes| {
                        // SAFETY: each extension was validated during picker creation.
                        unsafe { bytes.get() }.is_ok_and(|known| ext.eq_ignore_ascii_case(known))
                    })
                })
            }
            _ => true,
        }
    }

    fn open_label(self) -> &'static str {
        match self {
            Self::Directory => "Select",
            Self::Save(..) => "Save",
            _ => "Open",
        }
    }
}

/// An owned counted pathname and the user's explicit overwrite intent.
/// The application must enforce create-only behavior when overwrite is
/// false. The path can change after selection and carries no authority.
pub struct Selection {
    path: Buffer<u8>,
    overwrite: bool,
}

impl Selection {
    pub fn path(&self) -> &[u8] {
        &self.path
    }

    pub fn overwrite(&self) -> bool {
        self.overwrite
    }
}

fn copy(bytes: &[u8]) -> Result<Buffer<u8>> {
    let mut result = Buffer::new();
    result.append(bytes)?;
    Ok(result)
}

fn parent(path: &[u8]) -> &[u8] {
    let end = path.iter().rposition(|&b| b != b'/').map_or(0, |i| i + 1);
    let prefix = &path[..end];
    let slash = prefix.iter().rposition(|&b| b == b'/').unwrap_or(0);
    &path[..slash.max(1)]
}

fn extension(name: &[u8]) -> Option<&[u8]> {
    let dot = name.iter().rposition(|&byte| byte == b'.')?;
    (dot > 0 && dot + 1 < name.len()).then_some(&name[dot + 1..])
}

fn matches_filter(name: &[u8], filter: &crate::Filter) -> bool {
    extension(name).is_some_and(|ext| {
        filter
            .extensions
            .iter()
            .any(|known| ext.eq_ignore_ascii_case(known))
    })
}

fn save_path(mut path: Buffer<u8>, default_extension: &str) -> Result<Buffer<u8>> {
    let name = path.rsplit(|&byte| byte == b'/').next().unwrap();
    if !name.is_empty() && extension(name).is_none() && !matches!(name, b"." | b"..") {
        let dot = if name.ends_with(b".") {
            &b""[..]
        } else {
            &b"."[..]
        };
        if path.len() + dot.len() + default_extension.len() > PATH_LIMIT {
            return Err(-36);
        }
        path.append(dot)?;
        path.append(default_extension.as_bytes())?;
    }
    Ok(path)
}

fn child(directory: &[u8], name: &[u8]) -> Result<Buffer<u8>> {
    let mut path = copy(directory)?;
    if !directory.ends_with(b"/") {
        path.append(b"/")?;
    }
    path.append(name)?;
    if path.len() > PATH_LIMIT {
        return Err(-36);
    }
    Ok(path)
}

fn resolve(base: &[u8], home: Option<&[u8]>, input: &[u8]) -> Result<Buffer<u8>> {
    let (base, tail) = if input == b"~" {
        (home.ok_or(-2)?, &b""[..])
    } else if let Some(tail) = input.strip_prefix(b"~/") {
        (home.ok_or(-2)?, tail)
    } else if input.starts_with(b"/") {
        (&b""[..], input)
    } else {
        (base, input)
    };
    let mut path = copy(base)?;
    if !tail.is_empty() {
        if !base.is_empty() && !base.ends_with(b"/") {
            path.append(b"/")?;
        }
        path.append(tail)?;
    }
    if path.len() > PATH_LIMIT {
        return Err(-36);
    }
    if !path.starts_with(b"/") || path.contains(&0) {
        return Err(-22);
    }
    Ok(path)
}

struct Entry {
    name: Range<usize>,
    kind: u64,
    inode: u64,
    details: OnceCell<Option<(u64, i64)>>,
}

struct Listing {
    entries: Buffer<Entry>,
    names: Buffer<u8>,
}

impl Listing {
    fn read(
        path: &[u8],
        mode: Mode<'_>,
        filter: usize,
        progress: &mut impl FnMut() -> Result<()>,
    ) -> Result<Self> {
        let dir = fs::open(path, p::FS_DIRECTORY, p::FS_ENUMERATE, None)?;
        let mut entries = Buffer::new();
        let mut names = Buffer::new();
        let mut cookie = 0;
        let mut name = [0; 255]; // Native directory component limit.
        while let Some(entry) = fs::enumerate(&dir, cookie, &mut name)? {
            progress()?;
            cookie = entry.next_cookie;
            let name = &name[..entry.name_bytes as usize];
            if name.is_empty()
                || matches!(name, b"." | b"..")
                || name.contains(&b'/')
                || name.contains(&0)
            {
                continue;
            }
            if mode.is_directory()
                && !matches!(entry.kind, p::FS_DIRECTORY_KIND | p::FS_SYMLINK_KIND)
            {
                continue;
            }
            if entry.kind != p::FS_DIRECTORY_KIND && !mode.matches(filter, name) {
                if entry.kind != p::FS_SYMLINK_KIND {
                    continue;
                }
                match fs::open(&child(path, name)?, p::FS_DIRECTORY, 0, None) {
                    Ok(_) => {}
                    Err(error @ (-12 | -24)) => return Err(error),
                    Err(_) => continue,
                }
            }
            let start = names.len();
            names.reserve_additional(name.len())?;
            names.append(name)?;
            entries.reserve_additional(1)?;
            entries.push(Entry {
                name: start..names.len(),
                kind: entry.kind,
                inode: entry.inode,
                details: OnceCell::new(),
            });
        }
        entries.sort_unstable_by(|a, b| {
            let folder = |item: &Entry| item.kind == p::FS_DIRECTORY_KIND;
            folder(b)
                .cmp(&folder(a))
                .then_with(|| names[a.name.clone()].cmp(&names[b.name.clone()]))
        });
        Ok(Self { entries, names })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum Action {
    Back,
    Forward,
    Root,
    Home,
    Up,
    Location,
    Name,
    List,
    Row(usize),
    Ancestor(usize),
    DeviceOpen(DeviceKey),
    DeviceEject(DeviceKey),
    DevicesPrev,
    DevicesNext,
    Accept,
    Cancel,
    Replace,
    Filter,
    FilterOption(usize),
}

/// File picker state. Paths and directory entries are private, fallibly
/// allocated copies. Initial directory failure falls back to Home and then
/// the VFS root. Each browsing operation uses ordinary current-user rights.
pub struct Picker<'a> {
    title: &'a str,
    mode: Mode<'a>,
    home: Option<&'a [u8]>,
    types: Option<crate::association_config::Registry>,
    directory: Buffer<u8>,
    fixed_directory: bool,
    filter: usize,
    filter_menu: Option<usize>,
    back: Buffer<Buffer<u8>>,
    forward: Buffer<Buffer<u8>>,
    location: Field,
    location_header: Pointer,
    name: Field,
    list: Listing,
    focus: Action,
    selected: Option<usize>,
    offset: usize,
    pressed: Option<Action>,
    double_click_ns: u64,
    last_click: Option<(usize, u64)>,
    replace: Option<(Buffer<u8>, Message<'static>)>,
    modifiers: u8,
    locks: u64,
    error: Option<Message<'static>>,
    hint: Option<&'a str>,
    devices: RemovableDevices,
    devices_offset: usize,
    next_devices_poll: u64,
    device_status: Option<(&'static str, bool)>,
}

impl<'a> Picker<'a> {
    /// Start in the supplied directory, or at the user's home. In Save mode
    /// `name` optionally supplies the initial filename. `progress` runs
    /// between directory entries and can abort enumeration on failure.
    pub fn new(
        title: &'a str,
        mode: Mode<'a>,
        home: Option<&'a [u8]>,
        initial: Option<&[u8]>,
        name: &[u8],
        mut progress: impl FnMut() -> Result<()>,
    ) -> Result<Self> {
        if title.len() > crate::desktop::WINDOW_TITLE_MAX || name.len() > PATH_LIMIT {
            return Err(-22);
        }
        let home = home.filter(|path| path.starts_with(b"/") && !path.contains(&0));
        let (directory, list) = initial
            .map(|path| resolve(home.unwrap_or(b"/"), home, path))
            .transpose()?
            .into_iter()
            .map(Ok)
            .chain(home.into_iter().map(copy))
            .chain(core::iter::once_with(|| copy(b"/")))
            .find_map(|result| match result {
                Ok(path) => match Listing::read(&path, mode, 0, &mut progress) {
                    Ok(list) => Some(Ok((path, list))),
                    Err(error @ (-12 | -32 | -110 | -125)) => Some(Err(error)),
                    Err(_) => None,
                },
                Err(error) => Some(Err(error)),
            })
            .ok_or(-13)??;
        let mut name = Field::new(name)?;
        if matches!(mode, Mode::Save(..)) {
            name.select_all();
        }
        Ok(Self {
            title,
            mode,
            home,
            // Classification is optional. Keep I/O and parsing out of the paint path.
            types: crate::association_config::Registry::load(home).ok(),
            location: Field::new(&directory)?,
            location_header: Pointer::default(),
            directory,
            fixed_directory: false,
            filter: 0,
            filter_menu: None,
            back: Buffer::new(),
            forward: Buffer::new(),
            name,
            list,
            focus: if matches!(mode, Mode::Save(..)) {
                Action::Name
            } else {
                Action::List
            },
            selected: None,
            offset: 0,
            pressed: None,
            double_click_ns: DEFAULT_DOUBLE_CLICK_NS,
            last_click: None,
            replace: None,
            modifiers: 0,
            locks: 0,
            error: None,
            hint: None,
            devices: RemovableDevices::scan().unwrap_or_else(|_| RemovableDevices::empty()),
            devices_offset: 0,
            next_devices_poll: 0,
            device_status: None,
        })
    }

    /// Restrict Open to regular files immediately inside this directory.
    /// Symlinks and directory navigation are disabled. The caller must still
    /// validate the returned component on the file handle it consumes.
    pub fn in_folder(
        title: &'a str,
        folder: &[u8],
        mut progress: impl FnMut() -> Result<()>,
    ) -> Result<Self> {
        let mut picker = Self::new(title, Mode::Open, None, Some(folder), b"", &mut progress)?;
        if &*picker.directory != folder {
            return Err(-13);
        }
        picker.fixed_directory = true;
        let mut files = Buffer::new();
        for entry in picker
            .list
            .entries
            .iter()
            .filter(|entry| entry.kind == p::FS_FILE_KIND)
        {
            progress()?;
            files.reserve_additional(1)?;
            files.push(Entry {
                name: entry.name.clone(),
                kind: entry.kind,
                inode: entry.inode,
                details: OnceCell::new(),
            });
        }
        picker.list.entries = files;
        Ok(picker)
    }

    /// Add a short operation-specific instruction in the status area.
    pub fn with_hint(mut self, hint: &'a str) -> Self {
        self.set_hint(hint);
        self
    }

    pub(super) fn set_hint(&mut self, hint: &'a str) {
        self.hint = Some(hint);
    }

    pub fn title(&self) -> &[u8] {
        self.title.as_bytes()
    }

    pub fn icon(&self) -> &'static [u8] {
        crate::model::picker_icon(self.mode.is_directory())
    }

    pub fn size(&self) -> (usize, usize) {
        if self.mode.is_directory() {
            (520, 360)
        } else {
            (650, 390)
        }
    }

    fn rows(&self, height: usize) -> usize {
        let footer = if self.mode.is_directory() { 86 } else { 105 };
        (height.saturating_sub(self.rows_top() + footer) / ROW).max(1)
    }

    fn rows_top(&self) -> usize {
        TOP
    }

    fn folder_places_top(&self) -> usize {
        TOP + ROW * (1 + usize::from(self.home.is_some()))
    }

    fn sidebar_bottom(&self, height: usize) -> usize {
        43 + self.rows(height) * ROW + ROW + 2
    }

    fn devices_rows(&self, height: usize) -> usize {
        let bottom = self.sidebar_bottom(height);
        let available = bottom.saturating_sub(self.folder_places_top() + DEVICE_HEADER + 4);
        let max_rows = (available / DEVICE_ROW).clamp(1, 4);
        self.devices.len().max(1).min(max_rows)
    }

    fn devices_top(&self, height: usize) -> usize {
        let section = DEVICE_HEADER + self.devices_rows(height) * DEVICE_ROW + 3;
        self.sidebar_bottom(height)
            .saturating_sub(section)
            .max(self.folder_places_top())
    }

    fn devices_max_offset(&self, height: usize) -> usize {
        self.devices.len().saturating_sub(self.devices_rows(height))
    }

    fn devices_offset(&self, height: usize) -> usize {
        self.devices_offset.min(self.devices_max_offset(height))
    }

    fn devices_scrollable(&self, height: usize) -> bool {
        self.devices.len() > self.devices_rows(height)
    }

    fn devices_prev_rect(&self, height: usize) -> PixelRect {
        let top = self.devices_top(height);
        let right = SIDE.saturating_sub(8);
        rect(
            right.saturating_sub(34),
            top + 2,
            16,
            DEVICE_HEADER.saturating_sub(4),
        )
    }

    fn devices_next_rect(&self, height: usize) -> PixelRect {
        let top = self.devices_top(height);
        let right = SIDE.saturating_sub(8);
        rect(
            right.saturating_sub(16),
            top + 2,
            16,
            DEVICE_HEADER.saturating_sub(4),
        )
    }

    fn devices_eject_x(&self, height: usize) -> usize {
        let right = SIDE.saturating_sub(8);
        let bar = if self.devices_scrollable(height) {
            3
        } else {
            0
        };
        right.saturating_sub(EJECT_WIDTH + bar)
    }

    fn ancestors(&self) -> [Option<(usize, &[u8])>; 3] {
        let directory: &[u8] = &self.directory;
        let base = self
            .home
            .filter(|home| {
                directory == *home
                    || directory
                        .strip_prefix(*home)
                        .is_some_and(|rest| rest.starts_with(b"/"))
            })
            .map_or(0, <[u8]>::len);
        let mut end = directory.len();
        let mut parents = [None; 3];
        for slot in parents.iter_mut().rev() {
            while end > base && directory[end - 1] == b'/' {
                end -= 1;
            }
            if end <= base {
                break;
            }
            let start = directory[base..end]
                .iter()
                .rposition(|&byte| byte == b'/')
                .map_or(base, |index| base + index + 1);
            *slot = Some((end, &directory[start..end]));
            end = start;
        }
        parents
    }

    fn visible_ancestors(&self, height: usize) -> impl Iterator<Item = (usize, &[u8])> {
        let ancestors = self.ancestors();
        let count = ancestors.iter().flatten().count();
        let visible = self
            .devices_top(height)
            .saturating_sub(self.folder_places_top())
            / ROW;
        ancestors
            .into_iter()
            .flatten()
            .skip(count.saturating_sub(visible))
    }

    fn navigate_preserving_name(
        &mut self,
        target: &[u8],
        progress: &mut impl FnMut() -> Result<()>,
    ) {
        let Ok(path) = copy(target) else {
            return;
        };
        let Ok(list) = Listing::read(&path, self.mode, self.filter, progress) else {
            return;
        };
        let Ok(location) = Field::new(&path) else {
            return;
        };
        self.directory = path;
        self.location = location;
        self.location_header = Pointer::default();
        self.list = list;
        self.selected = None;
        self.offset = 0;
        self.last_click = None;
        self.filter_menu = None;
    }

    fn apply_scanned_devices(
        &mut self,
        scanned: RemovableDevices,
        progress: &mut impl FnMut() -> Result<()>,
    ) -> bool {
        if self.devices.same_as(&scanned) {
            return false;
        }
        let was_on_device = self.devices.active_index(&self.directory).is_some();
        let still_on_device = scanned.active_index(&self.directory).is_some();
        self.devices = scanned;
        self.devices_offset = self
            .devices_offset
            .min(self.devices.len().saturating_sub(1));
        self.device_status = None;
        if matches!(
            self.pressed,
            Some(
                Action::DeviceOpen(_)
                    | Action::DeviceEject(_)
                    | Action::DevicesPrev
                    | Action::DevicesNext
            )
        ) {
            self.pressed = None;
        }
        if was_on_device && !still_on_device {
            self.navigate_preserving_name(self.home.unwrap_or(b"/"), progress);
        }
        true
    }

    fn handle_device_scan_failure(&mut self) -> bool {
        self.device_status.take().is_some()
    }

    fn finish_eject(
        &mut self,
        key: DeviceKey,
        on_target: bool,
        outcome: EjectOutcome,
        scanned: Result<RemovableDevices>,
        progress: &mut impl FnMut() -> Result<()>,
    ) {
        self.next_devices_poll = 0;
        let outcome = reconcile_eject_outcome(outcome, key, scanned.as_ref().map_err(|&e| e));
        if let Ok(scanned) = scanned {
            self.devices = scanned;
            self.devices_offset = self
                .devices_offset
                .min(self.devices.len().saturating_sub(1));
        }
        match outcome {
            EjectOutcome::SafeToRemove => {
                self.error = None;
                if on_target {
                    self.navigate_preserving_name(self.home.unwrap_or(b"/"), progress);
                }
                self.device_status = Some(("Safe to remove drive.", false));
            }
            EjectOutcome::UnmountedMoreRemaining => {
                self.error = None;
                if on_target {
                    self.navigate_preserving_name(self.home.unwrap_or(b"/"), progress);
                }
                self.device_status = Some(("Unmounted. Other volumes remain mounted.", false));
            }
            EjectOutcome::UnmountedStatusUnknown => {
                self.error = None;
                if on_target {
                    self.navigate_preserving_name(self.home.unwrap_or(b"/"), progress);
                }
                self.device_status =
                    Some(("Unmounted. Could not confirm remaining volumes.", false));
            }
            EjectOutcome::Removed => {
                self.error = None;
                if on_target {
                    self.navigate_preserving_name(self.home.unwrap_or(b"/"), progress);
                }
                self.device_status = Some(("Device is no longer present.", true));
            }
            EjectOutcome::Busy => {
                self.error = None;
                self.device_status = Some(("Volume is busy. Close open files.", true));
            }
            EjectOutcome::Denied => {
                self.error = None;
                self.device_status = Some(("Permission denied to eject volume.", true));
            }
            EjectOutcome::Failed(code) => {
                self.device_status = None;
                self.error(code);
            }
        }
        if let Some((note, true)) = self.device_status {
            self.alert(note);
        }
    }

    /// Refresh the Devices sidebar without flashing, losing unrelated
    /// selection, or clearing a typed filename.
    pub fn tick(&mut self, now: u64, progress: &mut impl FnMut() -> Result<()>) -> bool {
        const DEVICE_POLL_NS: u64 = 500_000_000;
        if now < self.next_devices_poll {
            return false;
        }
        self.next_devices_poll = now.saturating_add(DEVICE_POLL_NS);
        let scanned = match RemovableDevices::scan() {
            Ok(scanned) => scanned,
            Err(_) => return self.handle_device_scan_failure(),
        };
        self.apply_scanned_devices(scanned, progress)
    }

    pub fn error(&mut self, errno: i64) {
        self.alert(match errno {
            -2 => "File or folder could not be found.",
            -12 => "There is not enough memory.",
            -13 | -1 => "Permission denied.",
            -20 => "The location is not a folder.",
            -36 => "The path is too long.",
            _ => "The selected path cannot be used.",
        });
    }

    fn alert(&mut self, detail: &'static str) {
        self.pressed = None;
        self.filter_menu = None;
        self.last_click = None;
        self.error = Some(
            Message::new(
                "File selection",
                &[detail],
                Icon::Error,
                Buttons::Ok,
                Choice::Ok,
            )
            .expect("one static line and a valid default"),
        );
    }

    fn navigate(
        &mut self,
        path: Buffer<u8>,
        progress: &mut impl FnMut() -> Result<()>,
    ) -> Result<()> {
        let list = Listing::read(&path, self.mode, self.filter, progress)?;
        let location = Field::new(&path)?;
        if path.as_ref() != self.directory.as_ref() {
            self.back.reserve_additional(1)?;
            self.back
                .push(core::mem::replace(&mut self.directory, path));
            self.forward.clear();
        }
        self.replace_listing(list, location);
        Ok(())
    }

    fn history(&mut self, back: bool, progress: &mut impl FnMut() -> Result<()>) -> Result<()> {
        let (from, to) = if back {
            (&mut self.back, &mut self.forward)
        } else {
            (&mut self.forward, &mut self.back)
        };
        let path = from.last().ok_or(-22)?;
        let list = Listing::read(path, self.mode, self.filter, progress)?;
        let location = Field::new(path)?;
        to.reserve_additional(1)?;
        to.push(core::mem::replace(&mut self.directory, from.pop().unwrap()));
        self.replace_listing(list, location);
        Ok(())
    }

    fn replace_listing(&mut self, list: Listing, location: Field) {
        self.location = location;
        self.location_header = Pointer::default();
        self.list = list;
        self.focus = Action::List;
        self.selected = None;
        self.offset = 0;
        self.last_click = None;
        self.filter_menu = None;
        if !matches!(self.mode, Mode::Save(..)) {
            self.name.clear();
        }
    }

    fn choose(
        &mut self,
        path: Buffer<u8>,
        progress: &mut impl FnMut() -> Result<()>,
    ) -> Result<Option<Selection>> {
        if self.fixed_directory {
            fs::open(&path, p::FS_REGULAR | p::FS_NOFOLLOW, p::FS_READ, None)?;
        } else if self.mode.is_directory() {
            fs::open(&path, p::FS_DIRECTORY, 0, None)?;
        } else if let Ok(directory) = fs::open(&path, p::FS_DIRECTORY, 0, None) {
            drop(directory);
            self.navigate(path, progress)?;
            return Ok(None);
        } else if let Mode::Save(_, default_extension) = self.mode {
            let path = save_path(path, default_extension)?;
            // Ask only about the name and kind. Existing write-only files
            // should still be selectable under their ordinary VFS policy.
            match fs::open(&path, p::FS_REGULAR, 0, None) {
                Ok(_) => {
                    let message = Message::new(
                        "Confirm Overwrite",
                        &["A file with that name already exists.", "Replace it?"],
                        Icon::Warning,
                        Buttons::YesNo,
                        Choice::No,
                    )?;
                    self.pressed = None;
                    self.replace = Some((path, message));
                    return Ok(None);
                }
                Err(-2) => match fs::open(&path, p::FS_NOFOLLOW, 0, None) {
                    Err(-2) => {}
                    Ok(_) => return Err(-22), // Dangling last symlink.
                    Err(error) => return Err(error),
                },
                Err(error) => return Err(error),
            }
            return Ok(Some(Selection {
                path,
                overwrite: false,
            }));
        } else {
            fs::open(&path, p::FS_REGULAR, p::FS_READ, None)?;
        }
        Ok(Some(Selection {
            path,
            overwrite: false,
        }))
    }

    /// Path awaiting overwrite confirmation, borrowed only while the picker
    /// retains it. A document app can snapshot the destination before consent.
    pub fn replacement_path(&self) -> Option<&[u8]> {
        self.replace.as_ref().map(|(path, _)| &**path)
    }

    /// Drop the unconfirmed selection when destination preparation fails.
    pub fn reject_replacement(&mut self) {
        self.replace = None;
        self.pressed = None;
    }

    /// Resolve an action outside the receive callback. Directory enumeration
    /// and VFS validation may fail. On error the adapter can call `error`
    /// and repaint, preserving the current directory and edited field.
    pub fn activate(
        &mut self,
        action: Action,
        mut progress: impl FnMut() -> Result<()>,
    ) -> Result<Option<Selection>> {
        if !self.enabled(action) {
            return Err(-22);
        }
        self.error = None;
        self.device_status = None;
        let home = self.home;
        let directory = &self.directory;
        match action {
            Action::Back => self.history(true, &mut progress)?,
            Action::Forward => self.history(false, &mut progress)?,
            Action::Root => self.navigate(copy(b"/")?, &mut progress)?,
            Action::Home => self.navigate(copy(home.ok_or(-2)?)?, &mut progress)?,
            Action::Up => self.navigate(copy(parent(directory))?, &mut progress)?,
            Action::Location => self.navigate(
                resolve(directory, home, &self.location.bytes)?,
                &mut progress,
            )?,
            Action::Accept
                if !self.mode.is_directory()
                    && self
                        .selected
                        .and_then(|i| self.list.entries.get(i))
                        .is_some_and(|row| row.kind == p::FS_DIRECTORY_KIND) =>
            {
                let row = &self.list.entries[self.selected.unwrap()];
                self.navigate(
                    child(directory, &self.list.names[row.name.clone()])?,
                    &mut progress,
                )?;
            }
            Action::Name | Action::Accept => {
                let path = if self.mode.is_directory() {
                    resolve(directory, home, &self.location.bytes)?
                } else if self.name.bytes.is_empty() {
                    return Err(-22);
                } else {
                    let name = &self.name.bytes;
                    if self.fixed_directory {
                        if name.contains(&b'/')
                            || name.contains(&0)
                            || matches!(&**name, b"." | b"..")
                        {
                            return Err(-22);
                        }
                        child(directory, name)?
                    } else if self
                        .selected
                        .and_then(|i| self.list.entries.get(i))
                        .is_some_and(|row| name.as_ref() == &self.list.names[row.name.clone()])
                    {
                        child(directory, name)?
                    } else {
                        resolve(directory, home, name)?
                    }
                };
                return self.choose(path, &mut progress);
            }
            Action::Row(index) => {
                if let Some(entry) = self.list.entries.get(index) {
                    let path = child(directory, &self.list.names[entry.name.clone()])?;
                    if self.mode.is_directory() || entry.kind == p::FS_DIRECTORY_KIND {
                        self.navigate(path, &mut progress)?;
                    } else {
                        return self.choose(path, &mut progress);
                    }
                }
            }
            Action::FilterOption(index) => {
                if index != self.filter {
                    let list = Listing::read(directory, self.mode, index, &mut progress)?;
                    let location = Field::new(directory)?;
                    self.filter = index;
                    self.replace_listing(list, location);
                }
                self.focus = Action::Filter;
            }
            Action::Ancestor(end) => {
                let path = directory.get(..end).ok_or(-22)?;
                self.navigate(copy(path)?, &mut progress)?;
            }
            Action::DeviceOpen(key) => {
                let Some(item) = self.devices.find_by_key(key) else {
                    return Ok(None);
                };
                let path = copy(item.mount_path())?;
                self.navigate(path, &mut progress)?;
            }
            Action::DeviceEject(key) => {
                let Some(item) = self.devices.find_by_key(key) else {
                    return Ok(None);
                };
                let on_target = item.matches_path(&self.directory);
                let device = copy(item.device())?;
                let disk = copy(item.disk())?;
                let outcome = eject_device(key, &device, &disk)?;
                let scanned = RemovableDevices::scan();
                self.finish_eject(key, on_target, outcome, scanned, &mut progress);
            }
            Action::Replace => {
                let (path, _) = self.replace.take().ok_or(-22)?;
                return Ok(Some(Selection {
                    path,
                    overwrite: true,
                }));
            }
            _ => {}
        }
        Ok(None)
    }

    fn dismiss_message(&mut self) {
        if self.error.take().is_none() {
            self.replace = None;
        } else if matches!(self.device_status, Some((_, true))) {
            self.device_status = None;
        }
    }

    fn confirmation_area((width, height): (usize, usize)) -> PixelRect {
        let w = width.saturating_sub(16).min(466);
        let h = height.saturating_sub(35).min(139);
        rect((width - w) / 2, (height - h) / 2, w, h)
    }

    fn list_start(&self) -> usize {
        SIDE
    }

    fn enabled(&self, action: Action) -> bool {
        match action {
            Action::Back => !self.back.is_empty(),
            Action::Forward => !self.forward.is_empty(),
            Action::Location | Action::Root => !self.fixed_directory,
            Action::Up => !self.fixed_directory && self.directory.as_ref() != b"/",
            Action::Home => self.home.is_some(),
            Action::Name => !self.mode.is_directory(),
            Action::Ancestor(_) | Action::DeviceOpen(_) => !self.fixed_directory,
            Action::DeviceEject(_) | Action::DevicesPrev | Action::DevicesNext => true,
            Action::Filter => self.mode.filter_count() != 0,
            Action::FilterOption(index) => index <= self.mode.filter_count(),
            _ => true,
        }
    }

    fn hit(&self, (w, h): (usize, usize), x: usize, y: usize) -> Option<Action> {
        let (place_x, place_w) = (12, SIDE - 22);
        let controls = [
            (Action::Back, rect(8, 8, 33, 28)),
            (Action::Forward, rect(46, 8, 33, 28)),
            (Action::Up, rect(84, 8, 33, 28)),
            (Action::Location, rect(124, 8, w.saturating_sub(132), 28)),
            (Action::Root, rect(place_x, TOP, place_w, ROW)),
            (Action::Filter, Self::filter_bounds((w, h))),
            (
                Action::Location,
                rect(
                    96,
                    h.saturating_sub(70),
                    w.saturating_sub(106),
                    if self.mode.is_directory() { 24 } else { 0 },
                ),
            ),
            (
                Action::Home,
                rect(
                    place_x,
                    TOP + ROW,
                    place_w,
                    if self.home.is_some() { ROW } else { 0 },
                ),
            ),
            (
                Action::Name,
                rect(
                    100,
                    h.saturating_sub(91),
                    w.saturating_sub(110),
                    if self.mode.is_directory() { 0 } else { 26 },
                ),
            ),
            (
                Action::Accept,
                rect(w.saturating_sub(202), h.saturating_sub(38), 92, 28),
            ),
            (
                Action::Cancel,
                rect(w.saturating_sub(102), h.saturating_sub(38), 92, 28),
            ),
        ];
        controls
            .into_iter()
            .filter(|(control, _)| self.enabled(*control))
            .find_map(|(control, r)| contains(r, x, y).then_some(control))
            .or_else(|| {
                let devices_top = self.devices_top(h);
                if self.devices_scrollable(h) {
                    if contains(self.devices_prev_rect(h), x, y) {
                        return Some(Action::DevicesPrev);
                    }
                    if contains(self.devices_next_rect(h), x, y) {
                        return Some(Action::DevicesNext);
                    }
                }
                if (8..SIDE.saturating_sub(6)).contains(&x)
                    && y >= devices_top + DEVICE_HEADER
                    && y < self.sidebar_bottom(h)
                {
                    let slot = (y - (devices_top + DEVICE_HEADER)) / DEVICE_ROW;
                    let index = self.devices_offset(h) + slot;
                    if slot < self.devices_rows(h)
                        && let Some(item) = self.devices.items().get(index)
                    {
                        let eject_x = self.devices_eject_x(h);
                        let eject_right = eject_x + EJECT_WIDTH;
                        return if x >= eject_x && x < eject_right {
                            Some(Action::DeviceEject(item.key()))
                        } else if !self.fixed_directory {
                            Some(Action::DeviceOpen(item.key()))
                        } else {
                            None
                        };
                    }
                    return None;
                }
                if (place_x..place_x + place_w).contains(&x)
                    && y >= self.folder_places_top()
                    && y < devices_top
                    && !self.fixed_directory
                    && let Some((end, _)) = self
                        .visible_ancestors(h)
                        .nth((y - self.folder_places_top()) / ROW)
                {
                    return Some(Action::Ancestor(end));
                }
                if x < self.list_start() || x >= w.saturating_sub(18) || y < self.rows_top() {
                    return None;
                }
                let row = (y - self.rows_top()) / ROW;
                let index = self.offset + row;
                (row < self.rows(h) && index < self.list.entries.len())
                    .then_some(Action::Row(index))
            })
    }

    fn select_row(&mut self, index: usize, rows: usize) {
        self.selected = Some(index);
        self.offset = self
            .offset
            .clamp(index.saturating_add(1).saturating_sub(rows), index);
        let name = &self.list.names[self.list.entries[index].name.clone()];
        if self.mode.is_directory() {
            match child(&self.directory, name).and_then(|path| Field::new(&path)) {
                Ok(field) => {
                    self.location = field;
                    self.location_header = Pointer::default();
                }
                Err(error) => self.error(error),
            }
        } else if self.list.entries[index].kind != p::FS_DIRECTORY_KIND {
            match Field::new(name) {
                Ok(name) => self.name = name,
                Err(error) => self.error(error),
            }
        }
    }

    fn click(&mut self, action: Action, size: (usize, usize)) -> Input<Action> {
        let rows = self.rows(size.1);
        match action {
            Action::Cancel => Input::Dismiss,
            Action::DevicesPrev => {
                self.devices_offset = self.devices_offset(size.1).saturating_sub(1);
                Input::Stay
            }
            Action::DevicesNext => {
                self.devices_offset = self
                    .devices_offset(size.1)
                    .saturating_add(1)
                    .min(self.devices_max_offset(size.1));
                Input::Stay
            }
            Action::Filter => {
                self.focus = action;
                self.filter_menu = Some(self.filter);
                Input::Stay
            }
            Action::Location | Action::Name => {
                if action == Action::Location {
                    self.location.select_all();
                } else {
                    self.name.select_all();
                    self.selected = None;
                }
                self.focus = action;
                Input::Stay
            }
            Action::Row(index) => {
                self.focus = Action::List;
                self.select_row(index, rows);
                let now = p::monotonic_time();
                if self
                    .last_click
                    .replace((index, now))
                    .is_some_and(|(previous, then)| {
                        previous == index && now.saturating_sub(then) <= self.double_click_ns
                    })
                {
                    self.last_click = None;
                    Input::Select(action)
                } else {
                    Input::Stay
                }
            }
            _ => Input::Select(action),
        }
    }

    fn update_modifier(&mut self, code: u64, value: u64) -> bool {
        let modifier = match code {
            42 => 1,
            54 => 2,
            29 => 4,
            97 => 8,
            56 => 16,
            100 => 32,
            _ => return false,
        };
        if value == 0 {
            self.modifiers &= !modifier;
        } else {
            self.modifiers |= modifier;
        }
        true
    }

    /// Clipboard access is limited to the focused field while the picker
    /// owns input. Native filename bytes remain private until UTF-8 validation.
    pub fn text_selection(&self) -> Option<(&[u8], usize)> {
        let field = match self.focus {
            Action::Location if self.replace.is_none() && self.error.is_none() => &self.location,
            Action::Name if self.replace.is_none() && self.error.is_none() => &self.name,
            _ => return None,
        };
        Some((&field.bytes[field.selection()], PATH_LIMIT))
    }

    pub fn text_select_all(&mut self) {
        if self.replace.is_some() || self.error.is_some() {
            return;
        }
        match self.focus {
            Action::Location => self.location.select_all(),
            Action::Name => self.name.select_all(),
            _ => {}
        }
    }

    pub fn text_focus_at(&mut self, size: (usize, usize), cursor: u64) -> bool {
        if self.replace.is_some() || self.error.is_some() {
            return false;
        }
        let Some(target @ (Action::Location | Action::Name)) =
            point(cursor).and_then(|(x, y)| self.hit(size, x, y))
        else {
            return false;
        };
        self.focus = target;
        if target == Action::Name {
            self.selected = None;
        }
        true
    }

    pub fn text_replace(&mut self, text: &[u8]) -> Result<()> {
        let field = match self.focus {
            Action::Location if self.replace.is_none() && self.error.is_none() => {
                &mut self.location
            }
            Action::Name if self.replace.is_none() && self.error.is_none() => &mut self.name,
            _ => return Ok(()),
        };
        field.apply_clipboard(text, PATH_LIMIT)?;
        if self.focus == Action::Location {
            self.location_header.clear();
        }
        self.error = None;
        Ok(())
    }

    fn key(&mut self, code: u64, value: u64, rows: usize) -> Input<Action> {
        if self.update_modifier(code, value) {
            return Input::Stay;
        }
        if value == 0 {
            return Input::Stay;
        }
        match code {
            1 => return Input::Dismiss,
            103 if self.modifiers & 48 != 0 && self.enabled(Action::Up) => {
                return Input::Select(Action::Up);
            }
            15 if value == 1 => {
                let controls = [
                    Action::Back,
                    Action::Forward,
                    Action::Up,
                    Action::Location,
                    Action::Root,
                    Action::Home,
                    Action::List,
                    Action::Name,
                    Action::Filter,
                    Action::Accept,
                    Action::Cancel,
                ];
                let mut index = controls
                    .iter()
                    .position(|&control| control == self.focus)
                    .unwrap_or(0);
                loop {
                    index = (index
                        + if self.modifiers & 3 == 0 {
                            1
                        } else {
                            controls.len() - 1
                        })
                        % controls.len();
                    self.focus = controls[index];
                    if self.enabled(self.focus) {
                        break;
                    }
                }
                if self.focus == Action::Location {
                    self.location.select_all();
                }
                if self.focus == Action::Name {
                    self.name.select_all();
                    self.selected = None;
                }
                return Input::Stay;
            }
            28 | 96 if value == 1 => {
                return match self.focus {
                    Action::Cancel => Input::Dismiss,
                    Action::Filter => self.click(Action::Filter, (0, 0)),
                    Action::List => {
                        Input::Select(self.selected.map_or(Action::Accept, Action::Row))
                    }
                    other => Input::Select(other),
                };
            }
            103 | 108 | 104 | 109
                if self.focus == Action::List && !self.list.entries.is_empty() =>
            {
                let index = self.selected.unwrap_or(self.offset);
                let next = match code {
                    103 => index.saturating_sub(1),
                    104 => index.saturating_sub(rows),
                    109 => index.saturating_add(rows),
                    _ => index.saturating_add(usize::from(self.selected.is_some())),
                }
                .min(self.list.entries.len() - 1);
                self.select_row(next, rows);
                return Input::Stay;
            }
            _ => {}
        }
        let field = match self.focus {
            Action::Location => &mut self.location,
            Action::Name => &mut self.name,
            _ => return Input::Stay,
        };
        if self.modifiers & 48 == 0 {
            if self.focus == Action::Location {
                self.location_header.clear();
            }

            if let Err(error) = field.key_limited(
                code,
                self.modifiers & 3 != 0,
                self.modifiers & 12 != 0,
                self.locks,
                PATH_LIMIT,
            ) {
                self.error(error);
            }
        }
        Input::Stay
    }

    fn filter_bounds((w, h): (usize, usize)) -> PixelRect {
        rect(100, h.saturating_sub(63), w.saturating_sub(110), 20)
    }

    fn filter_label(&self, index: usize) -> &str {
        self.mode.label(index).unwrap_or("All Files (*.*)")
    }

    fn filter_popup(&self, size: (usize, usize), cursor: usize) -> (PixelRect, usize) {
        let field = Self::filter_bounds(size);
        let rows = (field.y / 20).min(self.mode.filter_count() + 1);
        let start = cursor.saturating_add(1).saturating_sub(rows);
        (
            rect(
                field.x,
                field.y.saturating_sub(rows * 20),
                field.width,
                rows * 20,
            ),
            start,
        )
    }

    fn filter_event(
        &mut self,
        size: (usize, usize),
        op: u64,
        a: u64,
        b: u64,
        cursor: usize,
    ) -> Input<Action> {
        let count = self.mode.filter_count() + 1;
        match op {
            WINDOW_KEY if b != 0 => {
                self.filter_menu = match a {
                    1 | 15 => None,
                    103 => Some(cursor.saturating_sub(1)),
                    108 => Some((cursor + 1).min(count - 1)),
                    102 => Some(0),
                    107 => Some(count - 1),
                    28 | 57 | 96 if b == 1 => return self.choose_filter(cursor),
                    _ => Some(cursor),
                };
            }
            WINDOW_WHEEL if b as u32 == u32::from(p::REL_WHEEL) => {
                let next = cursor.saturating_add_signed(-((b >> 32) as i32 as isize));
                self.filter_menu = Some(next.min(count - 1));
            }
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) => {
                let (area, start) = self.filter_popup(size, cursor);
                let row = point(a)
                    .filter(|(x, y)| contains(area, *x, *y))
                    .map(|(_, y)| Action::FilterOption(start + (y - area.y) / 20));
                if b >> 32 == 1 {
                    self.pressed = row;
                    if row.is_none() {
                        self.filter_menu = None;
                    }
                } else if let Some(Action::FilterOption(index)) = self.pressed.take()
                    && row == Some(Action::FilterOption(index))
                {
                    return self.choose_filter(index);
                }
            }
            _ => {}
        }
        Input::Stay
    }

    fn choose_filter(&mut self, index: usize) -> Input<Action> {
        self.filter_menu = None;
        Input::Select(Action::FilterOption(index))
    }

    pub fn event(&mut self, size: (usize, usize), op: u64, a: u64, b: u64) -> Input<Action> {
        if op == WINDOW_CLICK_INTERVAL {
            if self.double_click_ns != a {
                self.last_click = None;
                self.double_click_ns = a;
            }
            return Input::Stay;
        }
        match op {
            WINDOW_RESET => {
                if a == 1 {
                    self.locks = b;
                }
                self.modifiers = 0;
                self.pressed = None;
                self.last_click = None;
                self.filter_menu = None;
            }
            WINDOW_CONFIGURE => {
                self.pressed = None;
                self.filter_menu = None;
            }
            WINDOW_LOCK_STATE => {
                self.locks = a;
                return Input::Stay;
            }
            WINDOW_KEY if self.update_modifier(a, b) => return Input::Stay,
            _ => {}
        }
        if self.error.is_some() || self.replace.is_some() {
            let message = self
                .error
                .as_mut()
                .or_else(|| self.replace.as_mut().map(|(_, message)| message))
                .unwrap();
            let area = Self::confirmation_area(size);
            if op == WINDOW_BUTTON && b as u32 == u32::from(p::BTN_LEFT) {
                let close =
                    point(a).is_some_and(|(x, y)| contains(Self::confirmation_close(area), x, y));
                if b >> 32 == 1 {
                    self.pressed = close.then_some(Action::Cancel);
                } else if self.pressed.take() == Some(Action::Cancel) && close {
                    self.dismiss_message();
                    return Input::Stay;
                }
            }
            let content = Self::confirmation_content(area);
            return match message.event_in(content, op, a, b) {
                Input::Select(Choice::Yes) => Input::Select(Action::Replace),
                Input::Dismiss | Input::Select(_) => {
                    self.dismiss_message();
                    self.pressed = None;
                    Input::Stay
                }
                Input::Stay => Input::Stay,
            };
        }
        if let Some(cursor) = self.filter_menu {
            return self.filter_event(size, op, a, b, cursor);
        }
        let (w, h) = size;
        let location = rect(151, 9, w.saturating_sub(160), 26);
        let shift = self.modifiers & 3 != 0;
        let extend = shift && self.focus == Action::Location;
        let location_hit = if self.mode.is_directory() {
            self.location_header
                .event(&mut self.location.cursor, location, 5, extend, (op, a, b))
                || self.location.pointer_event(
                    rect(96, h.saturating_sub(70), w.saturating_sub(106), 24),
                    5,
                    extend,
                    (op, a, b),
                )
        } else {
            self.location.pointer_event(location, 5, extend, (op, a, b))
        };
        if location_hit {
            self.focus = Action::Location;
            self.pressed = None;
            return Input::Stay;
        }
        if !self.mode.is_directory()
            && self.name.pointer_event(
                rect(100, h.saturating_sub(91), w.saturating_sub(110), 26),
                5,
                shift && self.focus == Action::Name,
                (op, a, b),
            )
        {
            self.focus = Action::Name;
            self.selected = None;
            self.pressed = None;
            return Input::Stay;
        }

        let rows = self.rows(size.1);
        match op {
            WINDOW_WHEEL if b as u32 == u32::from(p::REL_WHEEL) => {
                let delta = -((b >> 32) as i32 as isize);
                if point(a).is_some_and(|(x, y)| {
                    (8..SIDE.saturating_sub(6)).contains(&x)
                        && y >= self.devices_top(h)
                        && y < self.sidebar_bottom(h)
                }) {
                    self.devices_offset = self
                        .devices_offset(h)
                        .saturating_add_signed(delta)
                        .min(self.devices_max_offset(h));
                } else {
                    self.offset = self
                        .offset
                        .saturating_add_signed(delta)
                        .min(self.list.entries.len().saturating_sub(rows));
                }
            }
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) => {
                let hit = point(a).and_then(|(x, y)| self.hit(size, x, y));
                if b >> 32 == 1 {
                    self.pressed = hit;
                } else if let Some(pressed) = self.pressed.take()
                    && Some(pressed) == hit
                {
                    return self.click(pressed, size);
                }
            }
            WINDOW_KEY => return self.key(a, b, rows),
            _ => {}
        }
        Input::Stay
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_picker<'a>(
        mode: Mode<'a>,
        home: Option<&'a [u8]>,
        directory: &[u8],
        entries_spec: &[(&[u8], u64)],
    ) -> Picker<'a> {
        let mut entries = Buffer::new();
        let mut names = Buffer::new();
        for (i, &(entry_name, kind)) in entries_spec.iter().enumerate() {
            let start = names.len();
            names.append(entry_name).unwrap();
            entries.reserve_additional(1).unwrap();
            entries.push(Entry {
                name: start..names.len(),
                kind,
                inode: (i + 1) as u64,
                details: OnceCell::new(),
            });
        }
        let mut name = Field::new(b"retained.txt").unwrap();
        if matches!(mode, Mode::Save(..)) {
            name.select_all();
        }
        Picker {
            title: "Test",
            types: None,
            mode,
            home,
            directory: copy(directory).unwrap(),
            fixed_directory: false,
            filter: 0,
            filter_menu: None,
            back: Buffer::new(),
            forward: Buffer::new(),
            location: Field::new(directory).unwrap(),
            location_header: Pointer::default(),
            name,
            list: Listing { entries, names },
            focus: if matches!(mode, Mode::Save(..)) {
                Action::Name
            } else {
                Action::List
            },
            selected: None,
            offset: 0,
            pressed: None,
            double_click_ns: DEFAULT_DOUBLE_CLICK_NS,
            last_click: None,
            replace: None,
            modifiers: 0,
            locks: 0,
            error: None,
            hint: None,
            devices: RemovableDevices::empty(),
            devices_offset: 0,
            next_devices_poll: 0,
            device_status: None,
        }
    }

    #[test]
    fn resolves_home_relative_and_literal_paths_without_rewriting_components() {
        let home = Some(&b"/home/test user"[..]);
        assert_eq!(
            &*resolve(b"/tmp", home, b"~/note").unwrap(),
            b"/home/test user/note"
        );
        assert_eq!(
            &*resolve(b"/tmp", home, b"link/../note").unwrap(),
            b"/tmp/link/../note"
        );
        assert_eq!(
            &*resolve(b"/tmp", home, b"/absolute").unwrap(),
            b"/absolute"
        );
        assert_eq!(resolve(b"/tmp", None, b"~/note").err(), Some(-2));
        assert_eq!(parent(b"/home/test///"), b"/home");
        assert_eq!(&*child(b"/home/test", b"~").unwrap(), b"/home/test/~");
    }

    #[test]
    fn directory_tree_hit_testing_matches_rendered_rows_across_width_depth_and_scroll() {
        let mut picker = test_picker(
            Mode::Directory,
            Some(b"/home/alice"),
            b"/home/alice/m39a/records",
            &[
                (b"alpha", p::FS_DIRECTORY_KIND),
                (b"beta", p::FS_DIRECTORY_KIND),
                (b"gamma", p::FS_DIRECTORY_KIND),
                (b"delta", p::FS_DIRECTORY_KIND),
                (b"epsilon", p::FS_DIRECTORY_KIND),
                (b"zeta", p::FS_DIRECTORY_KIND),
                (b"eta", p::FS_DIRECTORY_KIND),
                (b"theta", p::FS_DIRECTORY_KIND),
                (b"iota", p::FS_DIRECTORY_KIND),
                (b"kappa", p::FS_DIRECTORY_KIND),
            ],
        );
        let size = picker.size();
        let places_top = picker.folder_places_top();
        let rows_top = picker.rows_top();
        assert_eq!(places_top, TOP + 2 * ROW);
        assert_eq!(rows_top, TOP);

        // Clicking inside the left sidebar hits ancestors.
        for x in [20, 70] {
            assert_eq!(
                picker.hit(size, x, places_top + 10),
                Some(Action::Ancestor(b"/home/alice/m39a".len()))
            );
            assert_eq!(
                picker.hit(size, x, places_top + ROW + 10),
                Some(Action::Ancestor(b"/home/alice/m39a/records".len()))
            );
        }

        // Clicking inside the right folder list hits child rows.
        for x in [SIDE + 10, SIDE + 120] {
            assert_eq!(picker.hit(size, x, rows_top + 10), Some(Action::Row(0)));
            assert_eq!(
                picker.hit(size, x, rows_top + ROW + 10),
                Some(Action::Row(1))
            );
        }

        // Scrolling via wheel shifts child row hit testing across the list.
        let wheel_down = (u64::from((-2i32) as u32) << 32) | u64::from(p::REL_WHEEL);
        picker.event(size, WINDOW_WHEEL, 0, wheel_down);
        assert!(picker.offset > 0);
        let expected = picker.offset;
        for x in [SIDE + 10, SIDE + 120] {
            assert_eq!(
                picker.hit(size, x, rows_top + 10),
                Some(Action::Row(expected))
            );
        }

        let no_home = test_picker(
            Mode::Directory,
            None,
            b"/",
            &[(b"home", p::FS_DIRECTORY_KIND)],
        );
        assert_eq!(no_home.folder_places_top(), TOP + ROW);
        assert_eq!(no_home.rows_top(), TOP);
        assert_eq!(
            no_home.hit(size, SIDE + 20, no_home.rows_top() + 10),
            Some(Action::Row(0))
        );
    }

    #[test]
    fn file_mode_sidebar_points_to_ancestors_inside_and_outside_home() {
        for mode in [Mode::Open, Mode::Save("Text", "txt")] {
            for base in [b"/home/alice".as_slice(), b"/data"] {
                let directory = child(base, b"a/b/c").unwrap();
                let picker = test_picker(mode, Some(b"/home/alice"), &directory, &[]);
                for index in 0..3 {
                    let end = base.len() + 2 * (index + 1);
                    assert_eq!(
                        picker.hit(picker.size(), 60, TOP + ROW * (2 + index) + 10),
                        Some(Action::Ancestor(end)),
                    );
                }
            }
        }
    }

    #[test]
    fn filters_and_save_extensions_use_the_final_basename() {
        let filter = crate::Filter {
            label: "Images",
            extensions: &[b"jpg", b"jpeg"],
        };
        assert!(matches_filter(b"file.JpEg", &filter));
        assert!(!matches_filter(b"jpeg", &filter));
        assert!(!matches_filter(b".jpg", &filter));
        for (input, expected) in [
            (b"/a.b/note".as_slice(), b"/a.b/note.txt".as_slice()),
            (b"/a/note.CUSTOM", b"/a/note.CUSTOM"),
            (b"/a/note.", b"/a/note.txt"),
            (b"/a/.note", b"/a/.note.txt"),
        ] {
            assert_eq!(&*save_path(copy(input).unwrap(), "txt").unwrap(), expected);
        }
    }

    #[test]
    fn error_dismissal_preserves_the_draft_and_blocks_clipboard_changes() {
        let mut picker = test_picker(Mode::Save("Text", "txt"), None, b"/", &[]);
        picker.focus = Action::Name;
        picker.text_replace(b"cedar").unwrap();
        picker.error(-13);
        assert!(picker.text_selection().is_none());
        picker.text_select_all();
        picker.text_replace(b"wrong").unwrap();
        assert!(matches!(
            picker.event(picker.size(), WINDOW_KEY, 1, 1),
            Input::Stay
        ));
        assert!(picker.error.is_none());
        assert!(picker.text_selection().unwrap().0.is_empty());
        assert_eq!(&*picker.name.bytes, b"cedar");
    }

    #[test]
    fn overwrite_confirmation_preserves_modifier_lock_and_reset_bookkeeping() {
        let mut picker = test_picker(
            Mode::Save("Text Documents (*.txt)", "txt"),
            Some(b"/home/alice"),
            b"/home/alice/m39b",
            &[(b"retained.txt", p::FS_FILE_KIND)],
        );
        let size = picker.size();

        // Hold Left Shift before overwrite confirmation opens.
        picker.event(size, WINDOW_KEY, 42, 1);
        assert_eq!(picker.modifiers, 1);

        let message = Message::new(
            "Confirm Overwrite",
            &["A file with that name already exists.", "Replace it?"],
            Icon::Warning,
            Buttons::YesNo,
            Choice::No,
        )
        .unwrap();
        picker.replace = Some((copy(b"/home/alice/m39b/retained.txt").unwrap(), message));

        // Release Shift while overwrite confirmation is visible, then dismiss with Escape.
        picker.event(size, WINDOW_KEY, 42, 0);
        assert_eq!(picker.modifiers, 0);
        picker.event(size, WINDOW_KEY, 1, 1);
        assert!(picker.replace.is_none());

        // Typing "lower.txt" after dismissal must not retain Shift ("LOWER>TXT").
        // Linux evdev scancodes: l=38, o=24, w=17, e=18, r=19, .=52, t=20, x=45, t=20.
        for code in [38u64, 24, 17, 18, 19, 52, 20, 45, 20] {
            picker.event(size, WINDOW_KEY, code, 1);
            picker.event(size, WINDOW_KEY, code, 0);
        }
        assert_eq!(&*picker.name.bytes, b"lower.txt");

        // Reopen overwrite confirmation and verify WINDOW_LOCK_STATE and WINDOW_RESET.
        let message = Message::new(
            "Confirm Overwrite",
            &["A file with that name already exists.", "Replace it?"],
            Icon::Warning,
            Buttons::YesNo,
            Choice::No,
        )
        .unwrap();
        picker.replace = Some((copy(b"/home/alice/m39b/retained.txt").unwrap(), message));
        // Hold Right Shift and toggle Caps Lock while confirmation is visible.
        picker.event(size, WINDOW_KEY, 54, 1);
        picker.event(size, WINDOW_LOCK_STATE, 1, 0);
        assert_eq!(picker.modifiers, 2);
        assert_eq!(picker.locks, 1);

        // WINDOW_RESET clears modifiers and applies reported lock state.
        picker.event(size, WINDOW_RESET, 1, 0);
        assert_eq!(picker.modifiers, 0);
        assert_eq!(picker.locks, 0);
        picker.event(size, WINDOW_KEY, 1, 1);
        assert!(picker.replace.is_none());
    }

    fn five_duplicate_devices() -> RemovableDevices {
        let mut items = Buffer::new();
        items.reserve(5).unwrap();
        for (i, (dev, mount)) in [
            (b"usb2p1".as_slice(), b"/mnt/usb2p1".as_slice()),
            (b"usb2p2", b"/mnt/usb2p2"),
            (b"usb2p3", b"/mnt/usb2p3"),
            (b"usb2p4", b"/mnt/usb2p4"),
            (b"usb2p5", b"/mnt/usb2p5"),
        ]
        .into_iter()
        .enumerate()
        {
            items.push(crate::devices::test_device(
                100 + i as u64,
                10,
                dev,
                b"usb2",
                mount,
                b"ARCHIVE2026",
            ));
        }
        RemovableDevices::from_items(items)
    }

    #[test]
    fn devices_sidebar_scrolls_and_aligns_hit_targets_for_five_volumes() {
        for mode in [
            Mode::Open,
            Mode::Save("Text Documents (*.txt)", "txt"),
            Mode::Directory,
        ] {
            let mut picker = test_picker(mode, Some(b"/home/alice"), b"/home/alice", &[]);
            picker.devices = five_duplicate_devices();
            let size = picker.size();
            let h = size.1;
            assert!(picker.devices_scrollable(h));
            let page = picker.devices_rows(h);
            assert!(page < 5);

            // Initially row 0 hits usb2p1; click next button until usb2p5 is visible.
            let rows_top = picker.devices_top(h) + DEVICE_HEADER;
            let eject_x = picker.devices_eject_x(h) + 4;
            let first_key = picker.devices.items()[0].key();
            let last_key = picker.devices.items()[4].key();
            assert_eq!(
                picker.hit(size, 40, rows_top + 6),
                Some(Action::DeviceOpen(first_key))
            );
            assert_eq!(
                picker.hit(size, eject_x, rows_top + 6),
                Some(Action::DeviceEject(first_key))
            );

            // Click the next paging control to reach the fifth volume.
            let next = picker.devices_next_rect(h);
            let next_pt = (next.x as u64 + 4) | ((next.y as u64 + 4) << 32);
            let press = (1u64 << 32) | u64::from(p::BTN_LEFT);
            let release = u64::from(p::BTN_LEFT);
            for _ in 0..(5 - page) {
                picker.event(size, WINDOW_BUTTON, next_pt, press);
                picker.event(size, WINDOW_BUTTON, next_pt, release);
            }
            assert_eq!(picker.devices_offset(h), 5 - page);

            let last_slot_y = rows_top + (page - 1) * DEVICE_ROW + 6;
            assert_eq!(
                picker.hit(size, 40, last_slot_y),
                Some(Action::DeviceOpen(last_key))
            );
            assert_eq!(
                picker.hit(size, eject_x, last_slot_y),
                Some(Action::DeviceEject(last_key))
            );

            // Wheel up over Devices returns to offset 0 without scrolling file list.
            let wheel_up = (u64::from(10i32 as u32) << 32) | u64::from(p::REL_WHEEL);
            let over_devices = 40u64 | ((rows_top as u64 + 6) << 32);
            picker.event(size, WINDOW_WHEEL, over_devices, wheel_up);
            assert_eq!(picker.devices_offset(h), 0);
        }
    }

    #[test]
    fn queued_device_action_cancels_when_first_volume_disappears() {
        let mut picker = test_picker(Mode::Open, Some(b"/home/alice"), b"/home/alice", &[]);
        let mut initial = Buffer::new();
        initial.reserve(2).unwrap();
        initial.push(crate::devices::test_device(
            100,
            10,
            b"usb2p1",
            b"usb2",
            b"/mnt/usb2p1",
            b"FIRST",
        ));
        initial.push(crate::devices::test_device(
            101,
            10,
            b"usb2p2",
            b"usb2",
            b"/mnt/usb2p2",
            b"SECOND",
        ));
        picker.devices = RemovableDevices::from_items(initial);
        let size = picker.size();
        let rows_top = picker.devices_top(size.1) + DEVICE_HEADER;
        let eject_x = picker.devices_eject_x(size.1) + 4;
        let vol1_key = picker.devices.items()[0].key();

        // User clicks row 0 eject -> queues Action::DeviceEject(vol1_key).
        let eject_pt = (eject_x as u64) | ((rows_top as u64 + 6) << 32);
        let press = (1u64 << 32) | u64::from(p::BTN_LEFT);
        let release = u64::from(p::BTN_LEFT);
        picker.event(size, WINDOW_BUTTON, eject_pt, press);
        let queued = picker.event(size, WINDOW_BUTTON, eject_pt, release);
        assert!(matches!(queued, Input::Select(Action::DeviceEject(k)) if k == vol1_key));

        // Before activate runs, poll refreshes and vol1 disappears, leaving vol2 at row 0.
        picker.device_status = Some(("Safe to remove drive.", false));
        let mut updated = Buffer::new();
        updated.reserve(1).unwrap();
        updated.push(crate::devices::test_device(
            101,
            10,
            b"usb2p2",
            b"usb2",
            b"/mnt/usb2p2",
            b"SECOND",
        ));
        assert!(
            picker.apply_scanned_devices(RemovableDevices::from_items(updated), &mut || Ok(()))
        );
        // Topology change also invalidates stale safe-removal advice on unrelated directory.
        assert!(picker.device_status.is_none());

        // Dispatching the stale queued actions for vol1 must cancel without touching vol2.
        assert!(
            picker
                .activate(Action::DeviceEject(vol1_key), || Ok(()))
                .unwrap()
                .is_none()
        );
        assert!(
            picker
                .activate(Action::DeviceOpen(vol1_key), || Ok(()))
                .unwrap()
                .is_none()
        );
        assert_eq!(&*picker.directory, b"/home/alice");
        assert_eq!(picker.devices.len(), 1);
        assert_eq!(picker.devices.items()[0].device(), b"usb2p2");
    }

    #[test]
    fn finish_eject_suppresses_safe_advice_when_concurrent_mount_or_scan_failure_occurs() {
        let mut picker = test_picker(Mode::Open, Some(b"/home/alice"), b"/home/alice", &[]);
        let key = DeviceKey::for_test((1, 100), (1, 10));
        let mut initial = Buffer::new();
        initial.reserve(1).unwrap();
        initial.push(crate::devices::test_device(
            100,
            10,
            b"usb2p1",
            b"usb2",
            b"/mnt/usb2p1",
            b"FIRST",
        ));
        picker.devices = RemovableDevices::from_items(initial);

        // Concurrent mount of sibling partition usb2p2 on the same disk (disk_node (1, 10))
        // completes after eject's empty check and before the post-eject scan.
        let mut with_sibling = Buffer::new();
        with_sibling.reserve(1).unwrap();
        with_sibling.push(crate::devices::test_device(
            101,
            10,
            b"usb2p2",
            b"usb2",
            b"/mnt/usb2p2",
            b"SECOND",
        ));
        picker.finish_eject(
            key,
            false,
            EjectOutcome::SafeToRemove,
            Ok(RemovableDevices::from_items(with_sibling)),
            &mut || Ok(()),
        );
        assert_eq!(picker.devices.len(), 1);
        assert_eq!(picker.devices.items()[0].device(), b"usb2p2");
        assert_eq!(
            picker.device_status,
            Some(("Unmounted. Other volumes remain mounted.", false))
        );

        // Inconclusive post-eject scan must downgrade SafeToRemove.
        picker.finish_eject(key, false, EjectOutcome::SafeToRemove, Err(-5), &mut || {
            Ok(())
        });
        assert_eq!(
            picker.device_status,
            Some(("Unmounted. Could not confirm remaining volumes.", false))
        );

        // Clean empty scan allows SafeToRemove, and a later scan failure or
        // hidden busy transition on the same disk clears it.
        picker.finish_eject(
            key,
            false,
            EjectOutcome::SafeToRemove,
            Ok(RemovableDevices::empty()),
            &mut || Ok(()),
        );
        assert_eq!(picker.device_status, Some(("Safe to remove drive.", false)));
        assert!(picker.handle_device_scan_failure());
        assert!(picker.device_status.is_none());

        picker.device_status = Some(("Safe to remove drive.", false));
        let hidden_busy = RemovableDevices::from_items_and_busy(Buffer::new(), &[(1, 10)]);
        assert!(picker.apply_scanned_devices(hidden_busy, &mut || Ok(())));
        assert!(picker.device_status.is_none());
    }
}
