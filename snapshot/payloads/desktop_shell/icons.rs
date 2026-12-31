//! Shell-owned desktop selection, placement, and context menus.
use super::{
    BTN_RIGHT, Buffer, CatalogRef, Point, Rect, Request, Ui, desktop, desktop_items, desktop_shell,
    p, paint,
};
use crate::Image;
use crate::launcher_descriptor::bytes;
use desktop::Result;
use desktop_items::{Item as Icon, Target, bounds, geometry, grid, is_icon_hit, is_visible};

const MENU_WIDTH: i32 = 235;
const ROW: i32 = 26;

pub(super) struct Placement {
    pub name: Buffer<u8>,
    pub inode: u64,
    pub point: (i32, i32),
}

pub(super) enum Job {
    Place(Buffer<Placement>),
    NewFolder,
    Application(Buffer<u8>, Buffer<u8>),
    ShellAction(&'static [u8], u64),
    Builtin(usize),
    SystemProperties,
    Entry(Buffer<u8>, &'static [u8]),
    ToggleVolumes(bool),
    Volume(VolumeJob),
}

impl Job {
    pub fn run(
        self,
        home: Option<&[u8]>,
        directory: u64,
        env: &p::Environment,
    ) -> Result<Option<Buffer<Icon>>> {
        let home = home.ok_or(-13)?;
        let file_manager =
            |args| desktop_shell::launch_builtin_args(directory, b"/bin/file-manager", args, env);
        match self {
            Self::Place(placements) => {
                for item in placements.iter() {
                    desktop_items::save_position(home, &item.name, item.inode, item.point)?;
                }
            }
            Self::NewFolder => desktop_items::create_folder(home)?,
            Self::Application(name, id) => desktop_items::add_application(home, &name, &id)?,
            Self::ShellAction(name, action) => desktop_items::add_action(home, name, action)?,
            Self::SystemProperties => {
                desktop_shell::launch_builtin(directory, b"/bin/system-properties", env)?;
                return Ok(None);
            }
            Self::Builtin(index) => {
                match index {
                    0 => file_manager(&[b"--trash"]),
                    1 => file_manager(&[b"--", home]),
                    2 => file_manager(&[b"--", b"/"]),
                    _ => Err(-22),
                }?;
                return Ok(None);
            }
            Self::ToggleVolumes(visible) => {
                crate::appearance_settings::set_removable_icons(home, visible)?;
                return Ok(None);
            }
            Self::Volume(_) => unreachable!("volume jobs report their own errors"),
            Self::Entry(name, action) => {
                let path = bytes(&[&desktop_items::directory(home)?, b"/", &name])?;
                if action == b"--activate" {
                    let item =
                        crate::fs::open(&path, 0, p::FS_METADATA, None).or_else(|error| {
                            if error == -21 {
                                crate::fs::open(&path, p::FS_DIRECTORY, p::FS_METADATA, None)
                            } else {
                                Err(error)
                            }
                        })?;
                    if !matches!(
                        crate::fs::stat(&item)?.kind,
                        p::FS_DIRECTORY_KIND | p::FS_FILE_KIND
                    ) {
                        return Err(-95);
                    }
                }
                file_manager(&[action, &path])?;
                return Ok(None);
            }
        }
        desktop_items::load(home).map(Some)
    }
}

#[derive(Clone, Copy)]
enum VolumeAction {
    Open,
    Terminal,
    Unmount,
}

pub(super) struct VolumeJob {
    key: gultall_ui::DeviceKey,
    action: VolumeAction,
    pub label: Buffer<u8>,
}

impl VolumeJob {
    pub fn run(&self, directory: u64, env: &p::Environment) -> Result<()> {
        use gultall_ui::EjectOutcome;
        let devices = gultall_ui::RemovableDevices::scan()?;
        let device = devices.find_by_key(self.key).ok_or(-19)?;
        let path = device.mount_path();
        match self.action {
            VolumeAction::Open => desktop_shell::launch_builtin_args(
                directory,
                b"/bin/file-manager",
                &[b"--", path],
                env,
            ),
            VolumeAction::Terminal => {
                desktop_shell::launch_builtin_args(directory, b"/bin/terminal", &[b"--", path], env)
            }
            VolumeAction::Unmount => match devices.eject(self.key)? {
                EjectOutcome::SafeToRemove
                | EjectOutcome::UnmountedMoreRemaining
                | EjectOutcome::UnmountedStatusUnknown => Ok(()),
                EjectOutcome::Busy => Err(-16),
                EjectOutcome::Removed => Err(-19),
                EjectOutcome::Denied => Err(-13),
                EjectOutcome::Failed(error) => Err(error),
            },
        }
    }

    pub fn error_message(&self, error: i64) -> &'static [u8] {
        match (self.action, error) {
            (_, -19) => b"The volume was removed.",
            (VolumeAction::Unmount, -16) => b"The volume is busy. Close files and retry.",
            (VolumeAction::Unmount, -13) => b"Permission to unmount was denied.",
            (VolumeAction::Unmount, _) => b"The volume could not be unmounted.",
            (VolumeAction::Terminal, _) => b"Terminal could not be opened here.",
            (VolumeAction::Open, _) => b"The volume could not be opened.",
        }
    }
}

pub(super) fn load(home: &[u8], removable: bool) -> Result<Buffer<Icon>> {
    let mut icons = desktop_items::load(home)?;
    if removable {
        let devices = gultall_ui::RemovableDevices::scan()?;
        icons.reserve_additional(devices.len())?;
        for device in devices.items() {
            icons.push(Icon {
                name: bytes(&[device.device()])?,
                label: bytes(&[device.display()])?,
                inode: 0,
                kind: p::FS_DIRECTORY_KIND,
                directory: true,
                target: Target::Volume(device.key()),
                position: None,
                selected: false,
            });
        }
    }
    Ok(icons)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Context {
    Empty(bool),
    Volume(usize),
    NewAction,
    Filesystem(usize),
    Entry(usize, bool, bool),
    Application(usize),
    Programs(usize, bool),
}

impl Context {
    fn rows(self) -> &'static [(&'static [u8], desktop::menu_icon::MenuIcon<'static>)] {
        use desktop::menu_icon::MenuIcon::*;
        match self {
            Self::Empty(false) => &[
                (b"Arrange Icons by Name", Generic),
                (b"New Folder", New),
                (b"New Shell Action Shortcut...", New),
                (b"Configure Desktop...", Settings),
                (b"Show Removable Volumes", Generic),
            ],
            Self::Empty(true) => &[
                (b"Arrange Icons by Name", Generic),
                (b"New Folder", New),
                (b"New Shell Action Shortcut...", New),
                (b"Configure Desktop...", Settings),
                (b"Hide Removable Volumes", Generic),
            ],
            Self::Volume(_) => &[
                (b"Open", Folder),
                (b"Open Terminal Here", Folder),
                (b"Unmount", Generic),
            ],
            Self::NewAction => &[(b"Shutdown", Generic), (b"Restart", Generic)],
            Self::Filesystem(_) => &[(b"Open", Folder), (b"Properties", Information)],
            Self::Entry(_, _, true) => &[(b"Open", Folder)],
            Self::Entry(_, true, false) => &[
                (b"Open", Folder),
                (b"Open Contents", Folder),
                (b"Move to Trash", Trash),
                (b"Delete Permanently...", Trash),
            ],
            Self::Entry(_, false, false) => &[
                (b"Open", Folder),
                (b"Move to Trash", Trash),
                (b"Delete Permanently...", Trash),
            ],
            Self::Application(_) => &[
                (b"Open", Folder),
                (b"Move to Trash", Trash),
                (b"Delete Permanently...", Trash),
                (b"Run As...", Generic),
            ],
            Self::Programs(_, true) => &[
                (b"Add to Desktop", Generic),
                (b"Add to Quick Launch", Generic),
                (b"Run As...", Generic),
            ],
            Self::Programs(_, false) => &[
                (b"Add to Desktop", Generic),
                (b"Add to Quick Launch", Generic),
            ],
        }
    }
}

struct Popup {
    kind: Context,
    origin: Point,
    pressed: Option<usize>,
}

impl Popup {
    fn area(&self, width: i32, top: i32) -> Rect {
        let height = self.kind.rows().len() as i32 * ROW + 4;
        Rect::new(
            self.origin.x.min((width - MENU_WIDTH).max(0)).max(0),
            self.origin.y.min((top - height).max(0)).max(0),
            MENU_WIDTH.min(width),
            height,
        )
    }
    fn hit(&self, point: Point, width: i32, top: i32) -> Option<usize> {
        let area = self.area(width, top);
        if !area.contains(point) || point.y < area.y + 2 {
            return None;
        }
        let index = ((point.y - area.y - 2) / ROW) as usize;
        (index < self.kind.rows().len()).then_some(index)
    }
}

const STOCK: [&[u8]; 9] = [
    include_bytes!("../../config/icons/desktop-trash.png"),
    include_bytes!("../../config/icons/desktop-home.png"),
    include_bytes!("../../config/icons/desktop-filesystem.png"),
    include_bytes!("../../config/icons/folder.png"),
    include_bytes!("../../config/icons/text-file.png"),
    include_bytes!("../../config/icons/image-viewer.png"),
    include_bytes!("../../config/icons/json-editor.png"),
    include_bytes!("../../config/icons/program.png"),
    include_bytes!("../../config/icons/large/storage.png"),
];

pub(super) struct Desktop {
    items: Buffer<Icon>,
    volume_positions: Buffer<(gultall_ui::DeviceKey, (i32, i32))>,
    stock: [Option<Image>; STOCK.len()],
    queue: Buffer<Job>,
    popup: Option<Popup>,
    press: Option<(Option<usize>, Point, u16)>,
    click: Option<(usize, u64)>,
}

impl Desktop {
    pub const fn new() -> Self {
        Self {
            items: Buffer::new(),
            volume_positions: Buffer::new(),
            stock: [const { None }; STOCK.len()],
            queue: Buffer::new(),
            popup: None,
            press: None,
            click: None,
        }
    }

    fn set_volume_position(&mut self, key: gultall_ui::DeviceKey, point: (i32, i32)) -> Result<()> {
        if let Some(entry) = self.volume_positions.iter_mut().find(|(k, _)| *k == key) {
            entry.1 = point;
            return Ok(());
        }
        if self.volume_positions.len() >= 64 {
            let mut i = 0;
            while i < self.volume_positions.len() {
                let candidate = self.volume_positions[i].0;
                if self
                    .items
                    .iter()
                    .any(|item| matches!(item.target, Target::Volume(k) if k == candidate))
                {
                    i += 1;
                } else {
                    self.volume_positions.swap_remove(i);
                }
            }
        }
        self.volume_positions.reserve_additional(1)?;
        self.volume_positions.push((key, point));
        Ok(())
    }

    pub fn has_context(&self) -> bool {
        self.popup.is_some()
    }
    pub fn close_context(&mut self) {
        self.popup = None;
    }
    pub fn close_program_context(&mut self) {
        if matches!(
            self.popup.as_ref().map(|p| p.kind),
            Some(Context::Programs(..))
        ) {
            self.close_context();
        }
    }
    pub fn clear_click(&mut self) {
        self.click = None;
    }

    pub fn reset(&mut self) {
        self.close_context();
        self.press = None;
        self.click = None;
    }

    pub fn cancel_buttons(&mut self, dropped: u8) {
        if self
            .press
            .is_some_and(|(_, _, code)| dropped & (1 << (code - p::BTN_LEFT)) != 0)
        {
            self.press = None;
        }
        if dropped & 1 != 0
            && let Some(popup) = self.popup.as_mut()
        {
            popup.pressed = None;
        }
    }

    pub fn program_context(&mut self, point: Point, index: usize, can_run_as: bool) {
        self.popup = Some(Popup {
            kind: Context::Programs(index, can_run_as),
            origin: point,
            pressed: None,
        });
    }

    pub fn replace(&mut self, mut items: Buffer<Icon>) -> bool {
        for item in items.iter_mut() {
            if let Target::Volume(key) = item.target
                && let Some(&(_, point)) = self.volume_positions.iter().find(|&&(k, _)| k == key)
            {
                item.position = Some(point);
            }
        }
        if self.items.len() == items.len()
            && self
                .items
                .iter()
                .zip(items.iter())
                .all(|(a, b)| a.same_item(b))
        {
            return false;
        }
        for item in items.iter_mut() {
            item.selected = self
                .items
                .iter()
                .any(|previous| previous.selected && item.same_key(previous));
        }
        self.items = items;
        if self.popup.as_ref().is_some_and(|p| {
            matches!(
                p.kind,
                Context::Entry(..) | Context::Application(_) | Context::Volume(_)
            )
        }) {
            self.close_context();
        }
        self.press = None;
        self.click = None;
        true
    }

    pub fn take_work(&mut self) -> Option<Job> {
        if self.queue.is_empty() {
            return None;
        }
        self.queue.rotate_left(1);
        self.queue.pop()
    }
    fn queue(&mut self, job: Job) -> Result<()> {
        self.queue.reserve_additional(1)?;
        self.queue.push(job);
        Ok(())
    }
    pub fn has_visible(&self, visible: &[bool; 3]) -> bool {
        self.items.iter().any(|item| is_visible(item, visible))
    }

    fn geometry(&self, width: i32, top: i32, visible: &[bool; 3]) -> Result<desktop_items::Layout> {
        geometry(&self.items, width, top, visible)
    }

    /// Clear cached session positions for any volume displaced from its
    /// remembered coordinates by a saved icon or earlier volume, so the
    /// displaced volume stays in its assigned free cell and does not jump back
    /// later. The rendered layout is identical before and after because
    /// displaced items were already laid out as unpositioned.
    pub fn forget_displaced_volumes(
        &mut self,
        width: i32,
        top: i32,
        visible: &[bool; 3],
    ) -> Result<()> {
        let layout = self.geometry(width, top, visible)?;
        for (index, rect) in layout.iter() {
            if let Target::Volume(key) = self.items[index].target
                && let Some(point) = self.items[index].position
                && bounds(point, width, top) != rect
            {
                self.items[index].position = None;
                if let Some(pos) = self.volume_positions.iter().position(|&(k, _)| k == key) {
                    self.volume_positions.swap_remove(pos);
                }
            }
        }
        Ok(())
    }

    #[cfg(not(test))]
    pub fn load_artwork(&mut self) {
        self.stock = STOCK.map(|bytes| Image::first_frame_bounded(bytes, 64).ok());
    }

    fn artwork<'a>(
        &'a self,
        item: &'a Icon,
        catalog: Option<&'a CatalogRef>,
    ) -> paint::DesktopArtwork<'a> {
        use paint::DesktopArtwork;
        let index = match &item.target {
            Target::Builtin(index) => *index,
            Target::Action(action) => return DesktopArtwork::Action(*action),
            Target::Application(id) => {
                return catalog
                    .and_then(|catalog| {
                        let app = catalog.apps.iter().find(|app| *app.id == **id)?;
                        Some(app.icon.as_ref().unwrap_or(&catalog.generic))
                    })
                    .map_or(DesktopArtwork::Missing, DesktopArtwork::Application);
            }
            Target::Invalid => return DesktopArtwork::Missing,
            Target::Volume(_) => 8,
            Target::Native if item.directory => 3,
            Target::Native => {
                let extension = item
                    .name
                    .rsplit(|&byte| byte == b'.')
                    .next()
                    .unwrap_or_default();
                let is = |candidate: &[u8]| extension.eq_ignore_ascii_case(candidate);
                if [b"png".as_slice(), b"jpg", b"jpeg", b"bmp", b"gif", b"webp"]
                    .into_iter()
                    .any(is)
                {
                    5
                } else if is(b"json") || is(b"jsonc") {
                    6
                } else if is(b"elf") {
                    7
                } else {
                    4
                }
            }
        };
        self.stock
            .get(index)
            .and_then(Option::as_ref)
            .map_or(DesktopArtwork::Missing, DesktopArtwork::Stock)
    }

    pub fn paint(
        &self,
        canvas: &mut paint::Canvas<'_>,
        width: i32,
        top: i32,
        visible: &[bool; 3],
        catalog: Option<&CatalogRef>,
    ) {
        // Omit desktop icons from this frame if the layout cannot be allocated.
        let Ok(layout) = self.geometry(width, top, visible) else {
            return;
        };
        for (index, rect) in layout.iter() {
            let item = &self.items[index];
            canvas.desktop_icon(
                rect,
                &item.label,
                self.artwork(item, catalog),
                item.selected,
                item.kind == p::FS_SYMLINK_KIND
                    || matches!(item.target, Target::Application(_) | Target::Action(_)),
            );
        }
    }

    pub fn paint_context(&self, canvas: &mut paint::Canvas<'_>, width: i32, top: i32) {
        if let Some(popup) = &self.popup {
            canvas.desktop_popup(popup.area(width, top), popup.kind.rows(), popup.pressed);
        }
    }
}

fn label_and_id(catalog: Option<&CatalogRef>, index: usize) -> Result<(Buffer<u8>, Buffer<u8>)> {
    let app = catalog
        .and_then(|catalog| catalog.apps.get(index))
        .ok_or(-2)?;
    let label = app.descriptor.label();
    let mut name = Buffer::new();
    name.reserve(label.len())?;
    for &byte in label {
        name.push(if matches!(byte, 0 | b'/') { b'_' } else { byte });
    }
    if name.starts_with(b".") {
        name[0] = b'_';
    }
    Ok((name, bytes(&[&app.id])?))
}

impl Ui {
    fn application_index(&self, id: &[u8]) -> Option<usize> {
        self.catalog
            .as_ref()?
            .apps
            .iter()
            .position(|app| &*app.id == id)
    }

    pub(super) fn can_run_as(&self, index: usize) -> bool {
        desktop_shell::authenticated()
            && self.catalog.as_ref().is_some_and(|catalog| {
                catalog
                    .apps
                    .get(index)
                    .is_some_and(|app| !app.descriptor.is_screenshot())
            })
    }

    fn entry_action(&mut self, index: usize, action: &'static [u8]) -> Result<()> {
        let item = self.desktop.items.get(index).ok_or(-2)?;
        self.desktop
            .queue(Job::Entry(bytes(&[&item.name])?, action))
    }

    fn open_icon(&mut self, index: usize) -> Result<()> {
        let item = self.desktop.items.get(index).ok_or(-2)?;
        match &item.target {
            Target::Builtin(index) => self.desktop.queue(Job::Builtin(*index)),
            Target::Native => self.entry_action(index, b"--activate"),
            Target::Volume(_) => self.volume_action(index, VolumeAction::Open),
            Target::Application(id) => {
                let index = self.application_index(id).ok_or(-2)?;
                self.shell
                    .request(Request::Launch(index), self.catalog.as_ref());
                Ok(())
            }
            Target::Action(action @ (p::POWER_SHUTDOWN | p::POWER_REBOOT)) => {
                let index = desktop_shell::actions()
                    .iter()
                    .position(|entry| entry.1 == *action)
                    .ok_or(-13)?;
                self.shell
                    .request(Request::Action(index), self.catalog.as_ref());
                Ok(())
            }
            _ => Err(-22),
        }
    }

    fn volume_action(&mut self, index: usize, action: VolumeAction) -> Result<()> {
        let item = self.desktop.items.get(index).ok_or(-2)?;
        let Target::Volume(key) = item.target else {
            return Err(-2);
        };
        self.desktop.queue(Job::Volume(VolumeJob {
            key,
            action,
            label: bytes(&[&item.label])?,
        }))
    }

    pub(super) fn settle_desktop(&mut self) {
        let visible = self.appearance.options.desktop_icons;
        let top = self.top();
        let result = self
            .desktop
            .forget_displaced_volumes(self.width, top, &visible);
        self.desktop_result(result);
    }

    fn save_layout(&mut self, delta: Option<(i32, i32)>) -> Result<()> {
        let visible = &self.appearance.options.desktop_icons;
        let mut indices = Buffer::new();
        for (index, rect) in self
            .desktop
            .geometry(self.width, self.top(), visible)?
            .iter()
        {
            let item = &self.desktop.items[index];
            if delta.is_none() || item.selected {
                indices.reserve_additional(1)?;
                indices.push((index, rect));
            }
        }
        if delta.is_none() {
            indices.sort_unstable_by(|(a, _), (b, _)| {
                let a = &self.desktop.items[*a].label;
                let b = &self.desktop.items[*b].label;
                a.iter()
                    .map(u8::to_ascii_lowercase)
                    .cmp(b.iter().map(u8::to_ascii_lowercase))
                    .then_with(|| a.cmp(b))
            });
        }
        let mut placements = Buffer::new();
        let mut moved_volume = false;
        for (ordinal, (index, old)) in indices.iter().copied().enumerate() {
            let point = delta.map_or_else(
                || grid(ordinal, self.top()),
                |(x, y)| (old.x + x, old.y + y),
            );
            let rect = bounds(point, self.width, self.top());
            let item = &mut self.desktop.items[index];
            if let Target::Volume(key) = item.target {
                item.position = Some((rect.x, rect.y));
                self.desktop.set_volume_position(key, (rect.x, rect.y))?;
                self.wallpaper_dirty = true;
                moved_volume = true;
            } else {
                placements.reserve_additional(1)?;
                placements.push(Placement {
                    name: bytes(&[&item.name])?,
                    inode: item.inode,
                    point: (rect.x, rect.y),
                });
            }
        }
        if moved_volume {
            self.settle_desktop();
        }
        if !placements.is_empty() {
            self.desktop.queue(Job::Place(placements))?;
        }
        Ok(())
    }

    fn context_action(&mut self, popup: Popup, row: usize) -> Result<()> {
        match popup.kind {
            Context::Empty(visible) => match row {
                0 => self.save_layout(None),
                1 => self.desktop.queue(Job::NewFolder),
                2 => {
                    self.desktop.popup = Some(Popup {
                        kind: Context::NewAction,
                        ..popup
                    });
                    Ok(())
                }
                3 => {
                    self.shell
                        .request(Request::Appearance, self.catalog.as_ref());
                    Ok(())
                }
                _ => self.desktop.queue(Job::ToggleVolumes(!visible)),
            },
            Context::Volume(index) => self.volume_action(
                index,
                match row {
                    0 => VolumeAction::Open,
                    1 => VolumeAction::Terminal,
                    _ => VolumeAction::Unmount,
                },
            ),
            Context::Filesystem(index) if row == 0 => self.open_icon(index),
            Context::Filesystem(_) => self.desktop.queue(Job::SystemProperties),
            Context::NewAction => {
                let (label, action) = if row == 0 {
                    (b"Shutdown".as_slice(), p::POWER_SHUTDOWN)
                } else {
                    (b"Restart".as_slice(), p::POWER_REBOOT)
                };
                self.desktop.queue(Job::ShellAction(label, action))
            }
            Context::Programs(index, _) => {
                self.shell.open(false);
                if row == 0 {
                    let (name, id) = label_and_id(self.catalog.as_ref(), index)?;
                    self.desktop.queue(Job::Application(name, id))
                } else if row == 1 {
                    self.shell.request(
                        Request::SetPin {
                            index,
                            pinned: true,
                        },
                        self.catalog.as_ref(),
                    );
                    Ok(())
                } else {
                    self.choose_run_as(index);
                    Ok(())
                }
            }
            Context::Application(index) if row == 3 => {
                let Some(Icon {
                    target: Target::Application(id),
                    ..
                }) = self.desktop.items.get(index)
                else {
                    return Err(-2);
                };
                let index = self.application_index(id).ok_or(-2)?;
                self.choose_run_as(index);
                Ok(())
            }
            Context::Entry(index, ..) | Context::Application(index) => match (row, popup.kind) {
                (0, _) => self.open_icon(index),
                (1, Context::Entry(_, true, _)) => self.entry_action(index, b"--"),
                (1, _) | (2, Context::Entry(_, true, _)) => {
                    self.entry_action(index, b"--desktop-trash")
                }
                _ => self.entry_action(index, b"--desktop-delete"),
            },
        }
    }

    fn select_desktop_icon(&mut self, hit: Option<usize>, toggle: bool) {
        for (index, icon) in self.desktop.items.iter_mut().enumerate() {
            let next = if toggle {
                icon.selected ^ (hit == Some(index))
            } else {
                hit == Some(index)
            };
            self.wallpaper_dirty |= icon.selected != next;
            icon.selected = next;
        }
    }

    pub fn desktop_button(
        &mut self,
        point: Point,
        code: u16,
        down: bool,
        ctrl: bool,
        font: &mut paint::ChromeFont,
    ) -> bool {
        let top = self.top();
        if let Some(popup) = &mut self.desktop.popup {
            let hit = popup.hit(point, self.width, top);
            if down && code == p::BTN_LEFT {
                popup.pressed = hit;
            } else if !down && code == p::BTN_LEFT {
                let popup = self.desktop.popup.take().unwrap();
                if let Some(row) = hit.filter(|index| Some(*index) == popup.pressed) {
                    let result = self.context_action(popup, row);
                    self.desktop_result(result);
                }
            }
            return true;
        }
        if self.shell.menu.open
            || self.grab.is_some()
            || !desktop_shell::authenticated()
            || !matches!(code, p::BTN_LEFT | BTN_RIGHT)
            || point.y >= self.top() && self.desktop.press.is_none()
        {
            return false;
        }
        let layout =
            match self
                .desktop
                .geometry(self.width, top, &self.appearance.options.desktop_icons)
            {
                Ok(layout) => layout,
                Err(error) => {
                    self.desktop.press = None;
                    self.desktop_result(Err(error));
                    return true;
                }
            };
        let hit = layout
            .iter()
            .filter_map(|(index, cell)| {
                let (label, _, _) = font.desktop_label(cell, &self.desktop.items[index].label);
                is_icon_hit(cell, label, point).then_some(index)
            })
            .last();
        if down {
            if self.desktop.press.is_some() {
                return true;
            }
            self.desktop.press = Some((hit, point, code));
            if ctrl || hit.is_none() || code == BTN_RIGHT {
                self.desktop.click = None;
            }
            let was_selected = hit.is_some_and(|index| self.desktop.items[index].selected);
            match code {
                p::BTN_LEFT if !was_selected || ctrl => self.select_desktop_icon(hit, ctrl),
                BTN_RIGHT if hit.is_some() && !was_selected => self.select_desktop_icon(hit, false),
                _ => {}
            }
        } else if let Some((source, from, button)) =
            self.desktop.press.filter(|entry| entry.2 == code)
        {
            self.desktop.press = None;
            let moved = from.x.abs_diff(point.x) > 5 || from.y.abs_diff(point.y) > 5;
            if button == BTN_RIGHT && hit == source && !moved {
                let kind = source.map_or(
                    Context::Empty(self.appearance.options.removable_icons),
                    |index| {
                        let item = &self.desktop.items[index];
                        if let Target::Application(id) = &item.target
                            && self
                                .application_index(id)
                                .is_some_and(|app| self.can_run_as(app))
                        {
                            return Context::Application(index);
                        }
                        if matches!(item.target, Target::Volume(_)) {
                            return Context::Volume(index);
                        }
                        if matches!(item.target, Target::Builtin(2)) {
                            return Context::Filesystem(index);
                        }
                        Context::Entry(
                            index,
                            item.directory && matches!(item.target, Target::Native),
                            matches!(item.target, Target::Builtin(_)),
                        )
                    },
                );
                self.desktop.popup = Some(Popup {
                    kind,
                    origin: point,
                    pressed: None,
                });
            } else if button == p::BTN_LEFT && moved && source.is_some() {
                self.desktop.click = None;
                let result = self.save_layout(Some((point.x - from.x, point.y - from.y)));
                self.desktop_result(result);
            } else if button == p::BTN_LEFT
                && hit == source
                && let Some(index) = hit
            {
                if !ctrl {
                    self.select_desktop_icon(Some(index), false);
                }
                let now = p::monotonic_time();
                if !ctrl
                    && self.desktop.click.take().is_some_and(|(previous, time)| {
                        previous == index && now.saturating_sub(time) <= self.double_click_ns
                    })
                {
                    let result = self.open_icon(index);
                    self.desktop_result(result);
                } else if !ctrl {
                    self.desktop.click = Some((index, now));
                }
            }
        }
        true
    }

    fn desktop_result(&mut self, result: Result<()>) {
        if let Err(error) = result {
            self.shell
                .show_error(b"Desktop", b"Operation failed", error, p::monotonic_time());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gultall_ui::DeviceKey;

    fn volume(key: DeviceKey, name: &[u8], label: &[u8]) -> Icon {
        Icon {
            name: bytes(&[name]).unwrap(),
            label: bytes(&[label]).unwrap(),
            inode: 0,
            kind: p::FS_DIRECTORY_KIND,
            directory: true,
            target: Target::Volume(key),
            position: None,
            selected: false,
        }
    }

    fn builtin(index: usize, name: &[u8], position: Option<(i32, i32)>) -> Icon {
        Icon {
            name: bytes(&[name]).unwrap(),
            label: bytes(&[name]).unwrap(),
            inode: u64::MAX - index as u64,
            kind: p::FS_DIRECTORY_KIND,
            directory: true,
            target: Target::Builtin(index),
            position,
            selected: false,
        }
    }

    #[test]
    fn volume_position_persists_across_refresh_and_duplicate_rename_and_resets_on_reconnect() {
        let mut desktop = Desktop::new();
        let key_a = DeviceKey::from_nodes((1, 10), (1, 1));
        let key_b = DeviceKey::from_nodes((1, 20), (1, 2));
        let key_a_reconnected = DeviceKey::from_nodes((2, 10), (2, 1));

        let mut initial = Buffer::new();
        initial.reserve(4).unwrap();
        initial.push(builtin(0, b"Trash", None));
        initial.push(builtin(1, b"Home", Some(grid(3, 564))));
        initial.push(builtin(2, b"Filesystem", None));
        initial.push(volume(key_a, b"usb1p1", b"SHARED"));
        assert!(desktop.replace(initial));

        // Dragging volume A records its position independently of Home.
        desktop.set_volume_position(key_a, (320, 140)).unwrap();

        // Refresh after a duplicate-label volume B attaches: volume A's label changes,
        // but its DeviceKey is unchanged so its dragged position survives and B gets an unoccupied cell.
        let mut duplicate = Buffer::new();
        duplicate.reserve(5).unwrap();
        duplicate.push(builtin(0, b"Trash", None));
        duplicate.push(builtin(1, b"Home", Some(grid(3, 564))));
        duplicate.push(builtin(2, b"Filesystem", None));
        duplicate.push(volume(key_a, b"usb1p1", b"SHARED (usb1p1)"));
        duplicate.push(volume(key_b, b"usb2p1", b"SHARED (usb2p1)"));
        assert!(desktop.replace(duplicate));
        assert_eq!(desktop.items[3].position, Some((320, 140)));
        assert_eq!(desktop.items[4].position, None);

        let rects: Vec<(usize, Rect)> = desktop
            .geometry(800, 564, &[true; 3])
            .unwrap()
            .iter()
            .collect();
        for (i, (_, a)) in rects.iter().enumerate() {
            for (_, b) in &rects[i + 1..] {
                assert!(a.intersection(*b).empty(), "overlap: {a:?} vs {b:?}");
            }
        }

        // Reconnecting volume A produces a new DeviceKey; it receives an unoccupied position
        // without obscuring Home at grid(3).
        let mut reconnected = Buffer::new();
        reconnected.reserve(4).unwrap();
        reconnected.push(builtin(0, b"Trash", None));
        reconnected.push(builtin(1, b"Home", Some(grid(3, 564))));
        reconnected.push(builtin(2, b"Filesystem", None));
        reconnected.push(volume(key_a_reconnected, b"usb1p1", b"SHARED"));
        assert!(desktop.replace(reconnected));
        assert_eq!(desktop.items[3].position, None);
        let rects: Vec<(usize, Rect)> = desktop
            .geometry(800, 564, &[true; 3])
            .unwrap()
            .iter()
            .collect();
        for (i, (_, a)) in rects.iter().enumerate() {
            for (_, b) in &rects[i + 1..] {
                assert!(a.intersection(*b).empty(), "overlap: {a:?} vs {b:?}");
            }
        }
    }

    #[test]
    fn restored_volume_yields_to_home_moved_while_hidden() {
        let mut desktop = Desktop::new();
        let key = DeviceKey::from_nodes((1, 10), (1, 1));
        let width = 800;
        let top = 564;
        let spot = (209, 94);

        let mut initial = Buffer::new();
        initial.reserve(4).unwrap();
        initial.push(builtin(0, b"Trash", None));
        initial.push(builtin(1, b"Home", None));
        initial.push(builtin(2, b"Filesystem", None));
        initial.push(volume(key, b"usb1p1", b"USATEST"));
        assert!(desktop.replace(initial));
        desktop.set_volume_position(key, spot).unwrap();

        // Hide volumes and move Home into the spot previously occupied by the volume.
        let mut hidden = Buffer::new();
        hidden.reserve(3).unwrap();
        hidden.push(builtin(0, b"Trash", None));
        hidden.push(builtin(1, b"Home", Some(spot)));
        hidden.push(builtin(2, b"Filesystem", None));
        assert!(desktop.replace(hidden));

        // Show volumes again: Home must keep `spot` and the volume must take a free cell.
        let mut shown = Buffer::new();
        shown.reserve(4).unwrap();
        shown.push(builtin(0, b"Trash", None));
        shown.push(builtin(1, b"Home", Some(spot)));
        shown.push(builtin(2, b"Filesystem", None));
        shown.push(volume(key, b"usb1p1", b"USATEST"));
        assert!(desktop.replace(shown));

        let rects: Vec<(usize, Rect)> = desktop
            .geometry(width, top, &[true; 3])
            .unwrap()
            .iter()
            .collect();
        assert_eq!(rects[1].1, bounds(spot, width, top));
        assert_ne!(rects[3].1, bounds(spot, width, top));
        for (i, (_, a)) in rects.iter().enumerate() {
            for (_, b) in &rects[i + 1..] {
                assert!(a.intersection(*b).empty(), "overlap: {a:?} vs {b:?}");
            }
        }

        // Hit testing at Home's artwork centre hits only Home (index 1).
        let home_art = desktop_items::artwork_bounds(rects[1].1);
        let centre = Point {
            x: home_art.x + home_art.w / 2,
            y: home_art.y + home_art.h / 2,
        };
        let hits: Vec<usize> = rects
            .iter()
            .filter_map(|&(index, cell)| {
                desktop_items::artwork_bounds(cell)
                    .contains(centre)
                    .then_some(index)
            })
            .collect();
        assert_eq!(hits, vec![1]);

        desktop
            .forget_displaced_volumes(width, top, &[true; 3])
            .unwrap();
        assert_eq!(desktop.items[3].position, None);
        assert!(desktop.volume_positions.is_empty());

        // Subsequent identical refresh is a no-op and preserves the layout.
        let mut refresh = Buffer::new();
        refresh.reserve(4).unwrap();
        refresh.push(builtin(0, b"Trash", None));
        refresh.push(builtin(1, b"Home", Some(spot)));
        refresh.push(builtin(2, b"Filesystem", None));
        refresh.push(volume(key, b"usb1p1", b"USATEST"));
        assert!(!desktop.replace(refresh));
        let refreshed: Vec<(usize, Rect)> = desktop
            .geometry(width, top, &[true; 3])
            .unwrap()
            .iter()
            .collect();
        assert_eq!(refreshed, rects);

        // Moving Home away must not cause the volume to jump back to `spot`.
        let mut moved_home = Buffer::new();
        moved_home.reserve(4).unwrap();
        moved_home.push(builtin(0, b"Trash", None));
        moved_home.push(builtin(1, b"Home", Some(grid(5, top))));
        moved_home.push(builtin(2, b"Filesystem", None));
        moved_home.push(volume(key, b"usb1p1", b"USATEST"));
        assert!(desktop.replace(moved_home));
        let after: Vec<(usize, Rect)> = desktop
            .geometry(width, top, &[true; 3])
            .unwrap()
            .iter()
            .collect();
        assert_ne!(after[3].1, bounds(spot, width, top));
    }

    #[test]
    fn conflicting_cached_volumes_yield_to_saved_and_earlier_volumes() {
        let mut desktop = Desktop::new();
        let key_a = DeviceKey::from_nodes((1, 10), (1, 1));
        let key_b = DeviceKey::from_nodes((1, 20), (1, 2));
        let key_c = DeviceKey::from_nodes((1, 30), (1, 3));
        let width = 800;
        let top = 564;
        let home_spot = (209, 94);
        let free_spot = (360, 140);

        desktop.set_volume_position(key_a, home_spot).unwrap();
        desktop.set_volume_position(key_b, free_spot).unwrap();
        desktop.set_volume_position(key_c, free_spot).unwrap();

        let mut items = Buffer::new();
        items.reserve(6).unwrap();
        items.push(builtin(0, b"Trash", None));
        items.push(builtin(1, b"Home", Some(home_spot)));
        items.push(builtin(2, b"Filesystem", None));
        items.push(volume(key_a, b"usb1p1", b"VOLA"));
        items.push(volume(key_b, b"usb2p1", b"VOLB"));
        items.push(volume(key_c, b"usb3p1", b"VOLC"));
        assert!(desktop.replace(items));

        let rects: Vec<(usize, Rect)> = desktop
            .geometry(width, top, &[true; 3])
            .unwrap()
            .iter()
            .collect();
        assert_eq!(rects[1].1, bounds(home_spot, width, top));
        assert_eq!(rects[4].1, bounds(free_spot, width, top));
        assert_ne!(rects[3].1, bounds(home_spot, width, top));
        assert_ne!(rects[5].1, bounds(free_spot, width, top));
        for (i, (_, a)) in rects.iter().enumerate() {
            for (_, b) in &rects[i + 1..] {
                assert!(a.intersection(*b).empty(), "overlap: {a:?} vs {b:?}");
            }
        }
    }
}
