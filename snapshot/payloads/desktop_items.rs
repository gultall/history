//! Persistent desktop entries and their per-account placement records.
use crate::desktop_geometry::Point;
use crate::{
    buffer::Buffer, desktop::Result, desktop_geometry::Rect, fs, launcher_descriptor::bytes,
};
use core::fmt::{self, Write};
use gultall_settings::Settings;
use gultall_syscall as p;

pub(super) const SUFFIX: &[u8] = b".gultall-shortcut.jsonc";
const WIDTH: i32 = 104;
const HEIGHT: i32 = 70;
const POSITION_DIR: &[u8] = b"/etc/desktop-positions";

pub(super) const BUILTINS: [&[u8]; 3] = [b"Trash", b"Home", b"Filesystem"];

pub(super) enum Target {
    Builtin(usize),
    Native,
    #[cfg(desktop_shell_payload)]
    Volume(gultall_ui::DeviceKey),
    Application(Buffer<u8>),
    Action(u64),
    Invalid,
}

impl PartialEq for Target {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Builtin(a), Self::Builtin(b)) => a == b,
            #[cfg(desktop_shell_payload)]
            (Self::Volume(a), Self::Volume(b)) => a == b,
            (Self::Action(a), Self::Action(b)) => a == b,
            (Self::Application(a), Self::Application(b)) => **a == **b,
            (Self::Native, Self::Native) | (Self::Invalid, Self::Invalid) => true,
            _ => false,
        }
    }
}

pub(super) struct Item {
    pub name: Buffer<u8>,
    pub label: Buffer<u8>,
    pub inode: u64,
    pub kind: u64,
    pub directory: bool,
    pub target: Target,
    pub position: Option<(i32, i32)>,
    pub selected: bool,
}

impl Item {
    pub fn same_key(&self, previous: &Self) -> bool {
        #[cfg(desktop_shell_payload)]
        if matches!(self.target, Target::Volume(_)) || matches!(previous.target, Target::Volume(_))
        {
            return self.target == previous.target;
        }
        self.inode == previous.inode && *self.name == *previous.name
    }
    pub fn same_item(&self, previous: &Self) -> bool {
        self.same_key(previous)
            && self.target == previous.target
            && *self.label == *previous.label
            && self.position == previous.position
            && self.directory == previous.directory
            && self.kind == previous.kind
    }

    /// Returns whether this item's position is remembered only by the running
    /// shell (removable volumes) rather than saved for the account, so it
    /// yields to saved icon positions on conflict.
    pub fn has_session_position(&self) -> bool {
        match self.target {
            #[cfg(desktop_shell_payload)]
            Target::Volume(_) => true,
            _ => false,
        }
    }
}

fn mkdir(path: &[u8]) -> Result<()> {
    match fs::open(path, p::FS_CREATE | p::FS_DIRECTORY, 0, None) {
        Ok(_) => Ok(()),
        Err(-17) => {
            fs::open(path, p::FS_DIRECTORY | p::FS_NOFOLLOW, p::FS_METADATA, None).map(drop)
        }
        Err(error) => Err(error),
    }
}

pub(super) fn directory(home: &[u8]) -> Result<Buffer<u8>> {
    let path = bytes(&[home, b"/Desktop"])?;
    mkdir(&path)?;
    Ok(path)
}

pub(super) fn create_folder(home: &[u8]) -> Result<()> {
    let path = directory(home)?;
    for index in 1..=u64::MAX {
        let mut label = Text::new();
        write!(label, "New Folder").map_err(|_| -12)?;
        if index != 1 {
            write!(label, " ({index})").map_err(|_| -12)?;
        }
        let folder = bytes(&[&path, b"/", &label.0])?;
        match fs::open(&folder, p::FS_CREATE | p::FS_DIRECTORY, 0, None) {
            Ok(_) => return Ok(()),
            Err(-17) => {}
            Err(error) => return Err(error),
        }
    }
    Err(-28)
}

#[cfg(not(desktop_shell_payload))]
pub(super) fn add_link(
    home: &[u8],
    source: &[u8],
    name: &[u8],
    point: Point,
    extent: Point,
) -> Result<()> {
    if !source.starts_with(b"/")
        || name.is_empty()
        || name.contains(&b'/')
        || matches!(name, b"." | b"..")
    {
        return Err(-22);
    }
    let icons = load(home)?;
    let visible = crate::appearance_settings::read(Some(home))
        .or_else(|_| crate::appearance_settings::read(None))
        .unwrap_or_default()
        .desktop_icons;
    if geometry(&icons, extent.x, extent.y, &visible)?
        .iter()
        .any(|(index, cell)| {
            // File Manager does not own shell font metrics. Allow at most the
            // label's clipped line plus the artwork to occupy the drop target.
            let label = &icons[index].label;
            let count =
                core::str::from_utf8(label).map_or(label.len(), |text| text.chars().count());
            let width = (count.min(WIDTH as usize) as i32 * 8).min(cell.w);
            is_icon_hit(cell, label_bounds(cell, width), point)
        })
    {
        return Ok(());
    }
    let path = bytes(&[&directory(home)?, b"/", name])?;
    fs::symlink(source, &path)?;
    let file = fs::open(&path, p::FS_NOFOLLOW, p::FS_METADATA, None)?;
    let m = fs::stat(&file)?;
    if m.kind != p::FS_SYMLINK_KIND {
        return Err(-116);
    }
    save_position(home, name, m.inode, (point.x, point.y))
}

pub(super) fn add_application(home: &[u8], name: &[u8], id: &[u8]) -> Result<()> {
    let mut content = Text::new();
    write!(content, "{{\"application\":\"").map_err(|_| -12)?;
    hex(&mut content.0, id)?;
    content.0.append(b"\"}")?;
    add_shortcut(home, name, &content.0)
}

pub(super) fn add_action(home: &[u8], name: &[u8], action: u64) -> Result<()> {
    let mut content = Text::new();
    write!(content, "{{\"action\":\"{action}\"}}").map_err(|_| -12)?;
    add_shortcut(home, name, &content.0)
}

fn add_shortcut(home: &[u8], name: &[u8], doc: &[u8]) -> Result<()> {
    let name = bytes(&[name, SUFFIX])?;
    gultall_settings::create_document_exclusive(
        &directory(home)?,
        &name,
        &Settings::from_jsonc(doc)?.json()?,
    )
}

fn position_name(inode: u64) -> Result<Buffer<u8>> {
    let mut name = Text::new();
    write!(name, "{inode:016x}.jsonc").map_err(|_| -12)?;
    Ok(name.0)
}

pub(super) fn save_position(
    home: &[u8],
    name: &[u8],
    inode: u64,
    (x, y): (i32, i32),
) -> Result<()> {
    let path = bytes(&[home, POSITION_DIR])?;
    mkdir(&path)?;
    let mut doc = Text::new();
    write!(doc, "{{\"name\":\"").map_err(|_| -12)?;
    hex(&mut doc.0, name)?;
    write!(doc, "\",\"x\":\"{x}\",\"y\":\"{y}\"}}").map_err(|_| -12)?;
    gultall_settings::replace_document(
        &path,
        &position_name(inode)?,
        &Settings::from_jsonc(&doc.0)?.json()?,
    )
}

fn read_position(home: &[u8], name: &[u8], inode: u64) -> Option<(i32, i32)> {
    let path = bytes(&[home, POSITION_DIR, b"/", &position_name(inode).ok()?]).ok()?;
    let s = Settings::from_jsonc(&fs::read_regular(&path).ok()?).ok()?;
    let decoded = dehex(s.string("name").ok()??).ok()?;
    if &*decoded != name {
        return None;
    }
    let coordinate = |key| {
        core::str::from_utf8(s.string(key).ok()??)
            .ok()?
            .parse::<i32>()
            .ok()
    };
    Some((coordinate("x")?, coordinate("y")?))
}

fn read_shortcut(path: &[u8]) -> Result<Target> {
    let s = Settings::from_jsonc(&fs::read_regular(path)?)?;
    match (s.string("application")?, s.string("action")?) {
        (Some(application), None) => dehex(application).map(Target::Application),
        (None, Some(action)) => core::str::from_utf8(action)
            .map_err(|_| -22)?
            .parse()
            .map(Target::Action)
            .map_err(|_| -22),
        _ => Err(-22),
    }
}

pub(super) fn load(home: &[u8]) -> Result<Buffer<Item>> {
    let mut items = Buffer::new();
    items.reserve(BUILTINS.len())?;
    for (index, name) in BUILTINS.into_iter().enumerate() {
        let inode = u64::MAX - index as u64;
        items.push(Item {
            name: bytes(&[name])?,
            label: bytes(&[name])?,
            inode,
            kind: p::FS_DIRECTORY_KIND,
            directory: true,
            target: Target::Builtin(index),
            position: read_position(home, name, inode),
            selected: false,
        });
    }
    let path = directory(home)?;
    let dir = fs::open(
        &path,
        p::FS_DIRECTORY | p::FS_NOFOLLOW,
        p::FS_ENUMERATE,
        None,
    )?;
    let mut buffer = [0; 255];
    let mut cookie = 0;
    while let Some(entry) = fs::enumerate(&dir, cookie, &mut buffer)? {
        cookie = entry.next_cookie;
        let name = &buffer[..entry.name_bytes as usize];
        if matches!(name, b"." | b"..") || name.starts_with(b".gultall-settings-") {
            continue;
        }
        let (label, target) = if let Some(label) = name
            .strip_suffix(SUFFIX)
            .filter(|_| entry.kind == p::FS_FILE_KIND)
        {
            (
                label,
                read_shortcut(&bytes(&[&path, b"/", name])?).unwrap_or(Target::Invalid),
            )
        } else {
            (name, Target::Native)
        };
        let is_directory = entry.kind == p::FS_DIRECTORY_KIND
            || entry.kind == p::FS_SYMLINK_KIND
                && fs::open(
                    &bytes(&[&path, b"/", name])?,
                    p::FS_DIRECTORY,
                    p::FS_METADATA,
                    None,
                )
                .is_ok();
        items.reserve_additional(1)?;
        items.push(Item {
            name: bytes(&[name])?,
            label: display_label(label)?,
            inode: entry.inode,
            kind: entry.kind,
            directory: is_directory,
            target,
            position: read_position(home, name, entry.inode),
            selected: false,
        });
    }
    items[BUILTINS.len()..].sort_unstable_by(|a, b| a.name.cmp(&b.name));
    Ok(items)
}

fn display_label(name: &[u8]) -> Result<Buffer<u8>> {
    let mut label = Buffer::new();
    for ch in crate::desktop::path_chars(name, false) {
        label.append(ch.encode_utf8(&mut [0; 4]).as_bytes())?;
    }
    Ok(label)
}

/// Eagerly computed desktop icon rectangles, indexed like the source `items`
/// slice (`None` marks a hidden item).
pub(super) struct Layout(Buffer<Option<Rect>>);

impl Layout {
    pub fn iter(&self) -> impl Iterator<Item = (usize, Rect)> + '_ {
        self.0
            .iter()
            .enumerate()
            .filter_map(|(index, rect)| rect.map(|rect| (index, rect)))
    }
}

/// Compute icon placement in three precedence passes:
/// 1. Visible items with saved (non-session) positions keep their saved bounds.
/// 2. Visible items with session-only positions (removable volumes) keep their
///    cached bounds only when they do not intersect any already-placed item.
/// 3. Remaining visible items take their natural grid cell if unoccupied,
///    otherwise the first unoccupied cell in the grid extent.
///
/// Fails only on allocation error.
pub(super) fn geometry(
    items: &[Item],
    width: i32,
    top: i32,
    visible: &[bool; 3],
) -> Result<Layout> {
    let rows = ((top - 16) / HEIGHT).max(1) as usize;
    let cols = if width >= WIDTH + 10 {
        ((width - WIDTH - 10) / WIDTH) as usize + 1
    } else {
        1
    };
    // A placed WIDTH x HEIGHT rect intersects at most 4 grid cells, and each
    // assigned unpositioned icon fills 1. Therefore a free cell always exists
    // among the first 4*n + 1 cells (and every natural cell index is < n), so
    // bounding the bitmap to the grid extent capped at 4*n + 1 is exact without
    // an arbitrary fixed cell ceiling.
    let cells = rows
        .saturating_mul(cols)
        .min(items.len().saturating_mul(4).saturating_add(1));
    let words = cells.div_ceil(64);
    let mut occupied = Buffer::new();
    occupied.reserve(words)?;
    for _ in 0..words {
        occupied.push(0u64);
    }
    let mut rects = Buffer::new();
    rects.reserve(items.len())?;
    for _ in 0..items.len() {
        rects.push(None);
    }
    let mark = |occupied: &mut [u64], rect: Rect| {
        for ordinal in 0..cells {
            if !bounds(grid(ordinal, top), width, top)
                .intersection(rect)
                .empty()
            {
                occupied[ordinal / 64] |= 1u64 << (ordinal % 64);
            }
        }
    };

    for (index, item) in items.iter().enumerate() {
        if is_visible(item, visible)
            && !item.has_session_position()
            && let Some(point) = item.position
        {
            let rect = bounds(point, width, top);
            rects[index] = Some(rect);
            mark(&mut occupied, rect);
        }
    }
    for (index, item) in items.iter().enumerate() {
        if is_visible(item, visible)
            && item.has_session_position()
            && let Some(point) = item.position
        {
            let rect = bounds(point, width, top);
            if !rects
                .iter()
                .flatten()
                .any(|other| !other.intersection(rect).empty())
            {
                rects[index] = Some(rect);
                mark(&mut occupied, rect);
            }
        }
    }
    for (index, item) in items.iter().enumerate() {
        if !is_visible(item, visible) || rects[index].is_some() {
            continue;
        }
        let chosen = if index < cells && (occupied[index / 64] & (1u64 << (index % 64))) == 0 {
            Some(index)
        } else {
            (0..cells).find(|&o| (occupied[o / 64] & (1u64 << (o % 64))) == 0)
        };
        let rect = if let Some(ordinal) = chosen {
            let rect = bounds(grid(ordinal, top), width, top);
            mark(&mut occupied, rect);
            rect
        } else {
            // Grid is full; fall back to the item's natural grid cell.
            bounds(grid(index, top), width, top)
        };
        rects[index] = Some(rect);
    }
    Ok(Layout(rects))
}

pub(super) fn artwork_bounds(cell: Rect) -> Rect {
    Rect::new(cell.x + (cell.w - 44) / 2, cell.y + 4, 44, 44)
}

pub(super) fn label_bounds(cell: Rect, text_width: i32) -> Rect {
    let width = (text_width + 6).min(cell.w);
    Rect::new(cell.x + (cell.w - width) / 2, cell.y + 49, width, 18)
}

pub(super) fn is_icon_hit(cell: Rect, label: Rect, point: Point) -> bool {
    artwork_bounds(cell).contains(point) || label.contains(point)
}

pub(super) fn is_visible(item: &Item, visible: &[bool; 3]) -> bool {
    match item.target {
        Target::Builtin(index) => visible[index],
        _ => true,
    }
}

pub(super) fn grid(ordinal: usize, top: i32) -> (i32, i32) {
    let rows = ((top - 16) / HEIGHT).max(1) as usize;
    let x = 10i32.saturating_add(
        (ordinal / rows)
            .try_into()
            .unwrap_or(i32::MAX)
            .saturating_mul(WIDTH),
    );
    (x, 10 + (ordinal % rows) as i32 * HEIGHT)
}

pub(super) fn bounds((x, y): (i32, i32), width: i32, top: i32) -> Rect {
    Rect::new(
        x.clamp(0, (width - WIDTH).max(0)),
        y.clamp(0, (top - HEIGHT).max(0)),
        WIDTH,
        HEIGHT,
    )
}

struct Text(Buffer<u8>);
impl Text {
    fn new() -> Self {
        Self(Buffer::new())
    }
}
impl Write for Text {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.0.append(text.as_bytes()).map_err(|_| fmt::Error)
    }
}

fn hex(out: &mut Buffer<u8>, bytes: &[u8]) -> Result<()> {
    let digits = b"0123456789abcdef";
    out.reserve_additional(bytes.len().checked_mul(2).ok_or(-75)?)?;
    for &byte in bytes {
        out.push(digits[(byte >> 4) as usize]);
        out.push(digits[(byte & 15) as usize]);
    }
    Ok(())
}

pub(super) fn dehex(bytes: &[u8]) -> Result<Buffer<u8>> {
    let (pairs, rest) = bytes.as_chunks::<2>();
    if !rest.is_empty() {
        return Err(-22);
    }
    let nibble = |byte| match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        _ => Err(-22),
    };
    let mut out = Buffer::new();
    out.reserve(pairs.len())?;
    for &[hi, lo] in pairs {
        out.push(nibble(hi)? << 4 | nibble(lo)?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &[u8], target: Target, position: Option<(i32, i32)>) -> Item {
        Item {
            name: bytes(&[name]).unwrap(),
            label: bytes(&[name]).unwrap(),
            inode: 0,
            kind: p::FS_DIRECTORY_KIND,
            directory: true,
            target,
            position,
            selected: false,
        }
    }

    #[test]
    fn unpositioned_icons_skip_cells_occupied_by_positioned_icons() {
        let top = 564;
        let width = 800;
        let fourth = grid(3, top);
        let items = [
            item(b"Trash", Target::Builtin(0), None),
            item(b"Home", Target::Builtin(1), Some(fourth)),
            item(b"Filesystem", Target::Builtin(2), None),
            item(b"Volume", Target::Native, None),
            item(b"Volume2", Target::Native, None),
        ];
        let rects: Vec<(usize, Rect)> = geometry(&items, width, top, &[true; 3])
            .unwrap()
            .iter()
            .collect();
        assert_eq!(rects.len(), 5);
        // Home stays at its saved fourth cell; Filesystem stays at its natural third cell.
        assert_eq!(rects[1].1, bounds(fourth, width, top));
        assert_eq!(rects[2].1, bounds(grid(2, top), width, top));
        // No pair of icons may overlap.
        for (i, (_, a)) in rects.iter().enumerate() {
            for (_, b) in &rects[i + 1..] {
                assert!(
                    a.intersection(*b).empty(),
                    "icons overlapped: {a:?} vs {b:?}"
                );
            }
        }
    }

    #[test]
    fn hidden_builtins_do_not_block_cells() {
        let top = 564;
        let width = 800;
        let items = [
            item(b"Trash", Target::Builtin(0), Some(grid(0, top))),
            item(b"Home", Target::Builtin(1), None),
            item(b"Filesystem", Target::Builtin(2), None),
        ];
        let rects: Vec<(usize, Rect)> = geometry(&items, width, top, &[false, true, true])
            .unwrap()
            .iter()
            .collect();
        assert_eq!(rects.len(), 2);
        assert_eq!(rects[0].1, bounds(grid(1, top), width, top));
        assert_eq!(rects[1].1, bounds(grid(2, top), width, top));
    }

    #[test]
    fn large_grid_finds_free_cell_beyond_512() {
        let top = 16 + HEIGHT * 30;
        let width = 10 + WIDTH * 30;
        let mut items = Vec::with_capacity(601);
        items.push(item(b"Unpositioned", Target::Native, None));
        for ordinal in 0..600 {
            items.push(item(b"Pinned", Target::Native, Some(grid(ordinal, top))));
        }
        let rects: Vec<(usize, Rect)> = geometry(&items, width, top, &[true; 3])
            .unwrap()
            .iter()
            .collect();
        assert_eq!(rects.len(), 601);
        assert_eq!(rects[0].1, bounds(grid(600, top), width, top));
        for (i, (_, a)) in rects.iter().enumerate() {
            for (_, b) in &rects[i + 1..] {
                assert!(
                    a.intersection(*b).empty(),
                    "icons overlapped: {a:?} vs {b:?}"
                );
            }
        }
    }
}
