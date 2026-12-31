//! File Manager layout, hit targets and managed-surface rendering.
use super::{
    Button, Visual, Window,
    icons::{SIDE, Thumb},
    layout::{LINE_HEIGHT, LINES},
};
use crate::{
    desktop::{
        IDLE_DEADLINE, Mapping, PixelRect, Result, STALE_CONFIGURE, frame_damage, path_chars,
    },
    desktop_client::{Client, UploadError, Watchdog},
    file_ui::{BLUE, FACE, INK, INSET, Line, MUTED, Paint, contains, rect},
    path_field::Field,
};
use core::fmt::Write;
use gultall_syscall as p;
use gultall_text::{Font, Surface};
use gultall_ui::{COMPUTER_ICON_WIDTH, computer, eject_icon};

pub(super) const TOP: usize = 103 + crate::tabs::HEIGHT;
impl Window {
    pub(super) fn tab_top(&self) -> usize {
        if self.compact_icons()
            && (self.icon_pane().y <= crate::app_menu::BAR_HEIGHT
                || self.page.editing
                || self.address_list.is_some())
        {
            self.size.1
        } else if self.page.trash.is_some() || self.compact_icons() {
            crate::app_menu::BAR_HEIGHT
        } else {
            75
        }
    }
}
pub(super) const ROW: usize = 35;
pub(super) const STATUS: usize = 31;
const TREE_TOP: usize = 79 + crate::tabs::HEIGHT;
const TREE_ROW: usize = 22;
const TREE_INDENT: usize = 13;
const DEVICE_HEADER: usize = 22;
const DEVICE_ROW: usize = 22;
const EJECT_WIDTH: usize = 18;

fn devices_rows(size: (usize, usize), count: usize) -> usize {
    let sidebar = size.1.saturating_sub(TREE_TOP + STATUS);
    let max_rows = (sidebar.saturating_sub(4 * TREE_ROW + DEVICE_HEADER + 6) / DEVICE_ROW).max(1);
    count.max(1).min(max_rows)
}

pub(super) fn devices_top(size: (usize, usize), count: usize) -> usize {
    let height = DEVICE_HEADER + devices_rows(size, count) * DEVICE_ROW + 4;
    size.1.saturating_sub(STATUS + height).max(TREE_TOP)
}

pub(super) fn devices_page(size: (usize, usize), count: usize) -> usize {
    devices_rows(size, count)
}

fn devices_prev_rect(size: (usize, usize), count: usize) -> PixelRect {
    let top = devices_top(size, count);
    let right = side(size).saturating_sub(6);
    rect(
        right.saturating_sub(34),
        top + 2,
        16,
        DEVICE_HEADER.saturating_sub(4),
    )
}

fn devices_next_rect(size: (usize, usize), count: usize) -> PixelRect {
    let top = devices_top(size, count);
    let right = side(size).saturating_sub(6);
    rect(
        right.saturating_sub(16),
        top + 2,
        16,
        DEVICE_HEADER.saturating_sub(4),
    )
}

fn devices_eject_x(size: (usize, usize), count: usize) -> usize {
    let right = side(size).saturating_sub(6);
    let bar = if count > devices_page(size, count) {
        3
    } else {
        0
    };
    right.saturating_sub(EJECT_WIDTH + bar)
}

pub(super) fn devices_contains(size: (usize, usize), count: usize, x: usize, y: usize) -> bool {
    x >= 5 && x < side(size) && y >= devices_top(size, count) && y < size.1.saturating_sub(STATUS)
}

pub(super) fn tree_page(size: (usize, usize), device_count: usize) -> usize {
    devices_top(size, device_count).saturating_sub(TREE_TOP + 2) / TREE_ROW
}

pub(super) fn tree_contains(size: (usize, usize), device_count: usize, x: usize, y: usize) -> bool {
    x >= 5 && x < side(size) && y >= TREE_TOP - 4 && y < devices_top(size, device_count)
}

fn tree_item_x(size: (usize, usize), depth: usize) -> usize {
    (8 + depth.saturating_mul(TREE_INDENT)).min(side(size).saturating_sub(42))
}

pub(super) fn side(size: (usize, usize)) -> usize {
    (size.0 / 5).clamp(116, 145)
}
fn list_top(trash: bool) -> usize {
    if trash {
        crate::app_menu::BAR_HEIGHT + 32 + crate::tabs::HEIGHT
    } else {
        TOP
    }
}

pub(super) fn rows(size: (usize, usize), trash: bool) -> usize {
    size.1.saturating_sub(list_top(trash) + STATUS) / ROW
}

const HISTORY_ROW: usize = 24;

struct Toolbar {
    nav: [PixelRect; 3],
    address: PixelRect,
    list: PixelRect,
}

impl Toolbar {
    fn new((width, height): (usize, usize)) -> Self {
        let y = if height >= 66 {
            34
        } else {
            crate::app_menu::BAR_HEIGHT
        };
        let button = (width.saturating_sub(16) / 5).clamp(10, 32);
        let nav = core::array::from_fn(|i| rect(8 + (button + 4) * i, y, button, 25));
        let start = 12 + 3 * (button + 4);
        let span = width.saturating_sub(start + 8);
        let drop = (span / 3).min(24);
        let address = rect(start, y, span - drop, 25);
        let list = rect(start + address.width, y, drop, 25);
        Self { nav, address, list }
    }
}

pub(super) fn address_field(size: (usize, usize)) -> (PixelRect, usize) {
    let address = Toolbar::new(size).address;
    (address, if address.width >= 32 { 23 } else { 5 })
}

pub(super) fn history_page(size: (usize, usize)) -> usize {
    let bar = Toolbar::new(size);
    (size
        .1
        .saturating_sub(bar.address.y + bar.address.height + 2)
        / HISTORY_ROW)
        .min(8)
}

fn history_bounds(window: &Window) -> PixelRect {
    let bar = Toolbar::new(window.size);
    rect(
        bar.address.x,
        bar.address.y + bar.address.height + 1,
        bar.address.width + bar.list.width,
        history_page(window.size).min(window.page.history.len()) * HISTORY_ROW + 2,
    )
}

fn nav_buttons(window: &Window) -> [(Button, bool); 3] {
    [
        (Button::Back, window.page.current > 0),
        (
            Button::Forward,
            window.page.current + 1 < window.page.history.len(),
        ),
        (Button::Up, window.directory() != b"/"),
    ]
}

fn row_rect(window: &Window, visible: usize) -> PixelRect {
    let left = if window.page.trash.is_some() {
        6
    } else {
        side(window.size)
    };
    rect(
        left,
        list_top(window.page.trash.is_some()) + visible * ROW,
        window.size.0.saturating_sub(left + 7),
        ROW,
    )
}

pub(super) fn selection_pane(window: &Window) -> PixelRect {
    if window.page.layout.enabled {
        return window.icon_pane();
    }
    let first = row_rect(window, 0);
    // Keep the margin at the right available to start a band in a full list.
    rect(
        first.x,
        first.y,
        window.size.0.saturating_sub(first.x),
        window.size.1.saturating_sub(first.y + STATUS),
    )
}

fn intersects(a: PixelRect, b: PixelRect) -> bool {
    a.x.max(b.x) < (a.x + a.width).min(b.x + b.width)
        && a.y.max(b.y) < (a.y + a.height).min(b.y + b.height)
}

// A compact tile may only have space for the filename.
fn icon_parts(tile: PixelRect) -> (Option<PixelRect>, PixelRect) {
    if tile.height < SIDE + 4 + LINE_HEIGHT || tile.width < SIDE {
        return (None, tile);
    }
    (
        Some(rect(
            tile.x + (tile.width - SIDE) / 2,
            tile.y + 1,
            SIDE,
            SIDE,
        )),
        rect(
            tile.x,
            tile.y + SIDE + 3,
            tile.width,
            tile.height - SIDE - 3,
        ),
    )
}

pub(super) const GLYPH_SIDE: u8 = 32;

fn icon_thumbnail(window: &Window, index: usize) -> Option<&Thumb> {
    let stock = if window.page.listing.rows[index].kind == p::FS_DIRECTORY_KIND {
        window.stock.as_ref()
    } else {
        window.text.as_ref()
    };
    let custom = match window.page.visuals.get(index) {
        Some(Visual::Global(key)) => window.page.global_icons[*key].thumbnail.as_ref(),
        Some(Visual::Local(key)) => window.page.local_icons.get(*key),
        _ => None,
    };
    window
        .previews
        .get(index)
        .or(custom)
        .or_else(|| window.mime_icon(index))
        .or(stock)
}

fn art_side(thumbnail: Option<&Thumb>) -> u8 {
    if thumbnail.is_some() {
        SIDE as u8
    } else {
        GLYPH_SIDE
    }
}

fn image_side(window: &Window, index: usize) -> u8 {
    art_side(icon_thumbnail(window, index))
}

fn centered_image(slot: PixelRect, side: u8) -> PixelRect {
    let side = usize::from(side);
    let pad = (slot.width - side) / 2;
    rect(slot.x + pad, slot.y + pad, side, side)
}

fn icon_hit(tile: PixelRect, widths: [u8; LINES], side: u8, area: PixelRect) -> bool {
    if !intersects(tile, area) {
        return false;
    }
    let (image, label) = icon_parts(tile);
    image.is_some_and(|r| intersects(centered_image(r, side), area))
        || widths.into_iter().enumerate().any(|(line, width)| {
            let w = usize::from(width).min(label.width);
            let x = label.x + (label.width - w) / 2;
            let y = label.y + line * LINE_HEIGHT;
            intersects(rect(x, y, w, LINE_HEIGHT.min(label.height)), area)
        })
}

/// The band and item bounds are in scrollable content coordinates.
pub(super) fn selection_hit(window: &Window, index: usize, area: PixelRect) -> bool {
    // Only complete items are painted. Include items scrolled past during
    // the gesture, but exclude the blank strip where the next row won't fit.
    let reachable = |item: PixelRect, top: usize, height: usize| {
        let start = window.band.as_ref().map_or(top, |band| band.start_scroll);
        item.y >= top.min(start) && item.y + item.height <= top.max(start) + height
    };
    if window.page.layout.enabled {
        window.content_tile(index).is_some_and(|tile| {
            reachable(tile, window.page.layout.scroll, window.icon_pane().height)
                && icon_hit(
                    tile,
                    window.page.layout.positions[index].label_widths(),
                    window.page.layout.positions[index].image_side.get(),
                    area,
                )
        })
    } else {
        let row = rect(0, index * ROW, row_rect(window, 0).width, ROW);
        reachable(row, window.page.top * ROW, selection_pane(window).height)
            && intersects(row, area)
    }
}

pub(super) fn files_pane(window: &Window, x: usize, y: usize) -> bool {
    if window.page.layout.enabled {
        if window.compact_icons() && window.page.editing {
            let bar = Toolbar::new(window.size);
            if contains(bar.address, x, y)
                || contains(bar.list, x, y)
                || bar.nav.into_iter().any(|area| contains(area, x, y))
            {
                return false;
            }
        }
        return contains(window.icon_pane(), x, y);
    }
    window.page.trash.is_none()
        && x >= side(window.size)
        && x < window.size.0.saturating_sub(8)
        && y >= TOP
        && y < window.size.1.saturating_sub(STATUS + 4)
}

pub(super) fn hit(window: &Window, x: usize, y: usize) -> Option<Button> {
    if window.page.trash.is_some() {
        let slot = y.checked_sub(list_top(true))? / ROW;
        let index = window.page.top + slot;
        return (slot < rows(window.size, window.page.trash.is_some())
            && index < window.page.listing.rows.len()
            && contains(row_rect(window, slot), x, y))
        .then_some(Button::Row(index));
    }
    let bar = Toolbar::new(window.size);
    if window.page.layout.enabled && window.address_list.is_none() && files_pane(window, x, y) {
        return (0..window.page.listing.rows.len())
            .find(|&i| {
                window.tile(i).is_some_and(|tile| {
                    icon_hit(
                        tile,
                        window.page.layout.positions[i].label_widths(),
                        window.page.layout.positions[i].image_side.get(),
                        rect(x, y, 1, 1),
                    )
                })
            })
            .map(Button::Row);
    }
    if contains(bar.list, x, y) && !window.page.history.is_empty() {
        return Some(Button::AddressList);
    }
    if let Some(list) = &window.address_list {
        let bounds = history_bounds(window);
        let row = y.checked_sub(bounds.y + 1)? / HISTORY_ROW;
        let slot = list.top + row;
        return (contains(bounds, x, y)
            && row < history_page(window.size)
            && slot < window.page.history.len())
        .then_some(Button::AddressEntry(slot));
    }
    if contains(bar.address, x, y) {
        return Some(Button::Address);
    }
    if let Some((button, _)) =
        nav_buttons(window)
            .into_iter()
            .zip(bar.nav)
            .find_map(|((button, enabled), area)| {
                (enabled && contains(area, x, y)).then_some((button, area))
            })
    {
        return Some(button);
    }
    if window.compact_icons() {
        return None;
    }
    let device_count = window.devices.len();
    if devices_contains(window.size, device_count, x, y) {
        let page = devices_page(window.size, device_count);
        if device_count > page {
            if contains(devices_prev_rect(window.size, device_count), x, y) {
                return Some(Button::DevicesPrev);
            }
            if contains(devices_next_rect(window.size, device_count), x, y) {
                return Some(Button::DevicesNext);
            }
        }
        let rows_top = devices_top(window.size, device_count) + DEVICE_HEADER;
        let slot = y.checked_sub(rows_top)? / DEVICE_ROW;
        if slot >= page {
            return None;
        }
        let index = window.page.devices_top + slot;
        let item = window.devices.items().get(index)?;
        let eject_x = devices_eject_x(window.size, device_count);
        let eject_right = eject_x + EJECT_WIDTH;
        return if x >= eject_x && x < eject_right {
            Some(Button::DeviceEject(item.key()))
        } else {
            Some(Button::DeviceOpen(item.key()))
        };
    }
    if tree_contains(window.size, device_count, x, y) {
        let slot = y.checked_sub(TREE_TOP)? / TREE_ROW;
        if slot >= tree_page(window.size, device_count) {
            return None;
        }
        let row = window.page.tree.rows.get(window.page.tree.top + slot)?;
        let start = tree_item_x(window.size, row.depth);
        if row.item == super::tree::Item::Computer || (start..start + 13).contains(&x) {
            return window
                .page
                .tree
                .disclosure(row)
                .map(|_| Button::TreeToggle(row.item));
        }
        return (x >= start + 13).then_some(Button::TreeOpen(row.item));
    }
    if window.page.layout.enabled {
        return None;
    }
    let slot = y.checked_sub(TOP)? / ROW;
    let index = window.page.top + slot;
    (slot < rows(window.size, window.page.trash.is_some())
        && index < window.page.listing.rows.len()
        && contains(row_rect(window, slot), x, y))
    .then_some(Button::Row(index))
}

pub(super) fn kind_name(kind: u64) -> &'static str {
    match kind {
        p::FS_DIRECTORY_KIND => "Folder",
        p::FS_FILE_KIND => "File",
        p::FS_SYMLINK_KIND => "Symbolic link",
        p::FS_DEVICE_KIND => "Device",
        _ => "Other",
    }
}

pub(super) fn thumb(paint: &mut Paint<'_>, (x, y): (usize, usize), icon: &Thumb) {
    draw_thumb(paint, (x, y), icon, 32);
}

fn draw_thumb(paint: &mut Paint<'_>, (x, y): (usize, usize), icon: &Thumb, side: usize) {
    let pixels = if side == SIDE {
        &icon.large
    } else {
        &icon.small
    };
    let stride = paint.size.0;
    for py in 0..side.min(paint.size.1.saturating_sub(y)) {
        for px in 0..side.min(stride.saturating_sub(x)) {
            let source = pixels[py * side + px];
            let destination = &mut paint.pixels[(y + py) * stride + x + px];
            let inv = 255 - (source >> 24);
            let channel = |shift: u32| {
                let front = (source >> shift) & 255_u32;
                let back = (*destination >> shift) & 255_u32;
                (front + (inv * back + 127) / 255).min(255) << shift
            };
            *destination = channel(16) | channel(8) | channel(0);
        }
    }
}

// Measure with the same 26.6 advances as draw_clipped. Prefer a separator
// when that fills at least half the line, otherwise split a long word.
fn label_line(
    chars: impl Iterator<Item = char>,
    limit: usize,
    last: bool,
    mut advance: impl FnMut(char) -> Result<usize>,
) -> Result<(usize, usize, bool)> {
    let dots = if last { advance('.')? * 3 } else { 0 };
    let mut fit = (0, 0);
    let mut shortened = (0, dots);
    let mut split = None;
    let mut lower = false;
    for ch in chars {
        if (ch == '.' || (lower && ch.is_uppercase())) && fit.1 >= limit / 2 {
            split = Some(fit);
        }
        lower = ch.is_lowercase();
        let width = fit.1 + advance(ch)?;
        if width > limit {
            if last {
                return Ok((shortened.0, shortened.1, true));
            }
            let (count, width) = split.unwrap_or(fit);
            return Ok((count, width, false));
        }
        fit = (fit.0 + 1, width);
        if width + dots <= limit {
            shortened = (fit.0, width + dots);
        }
        if (ch.is_whitespace() || matches!(ch, '-' | '_')) && width >= limit / 2 {
            split = Some(fit);
        }
    }
    Ok((fit.0, fit.1, false))
}

fn measure_label(
    r: PixelRect,
    name: &[u8],
    mut advance: impl FnMut(char) -> Result<usize>,
) -> Result<[(usize, u8, bool); LINES]> {
    let mut measured = [(0, 0, false); LINES];
    let lines = (r.height / LINE_HEIGHT).clamp(1, LINES);
    let mut start = 0;
    for (row, line) in measured.iter_mut().enumerate().take(lines) {
        let (count, width, dots) = label_line(
            path_chars(name, true).skip(start),
            r.width.saturating_sub(6) * 64,
            row + 1 == lines,
            &mut advance,
        )?;
        if count == 0 && !dots {
            break;
        }
        // The tile is at most 100 pixels wide.
        *line = (count, width.div_ceil(64).min(r.width) as u8, dots);
        start += count;
    }
    Ok(measured)
}

fn icon_label(paint: &mut Paint<'_>, r: PixelRect, window: &Window, index: usize) -> Result<()> {
    let name = window.page.listing.name(index);
    let lines = measure_label(
        r,
        name,
        |ch| Ok(paint.font.advance(15, ch)?.max(0) as usize),
    )?;
    let mut start = 0;
    for (row, (count, width, dots)) in lines.into_iter().enumerate() {
        if count == 0 && !dots {
            break;
        }
        let pad = (r.width - usize::from(width)) / 2;
        let text = path_chars(name, true)
            .skip(start)
            .take(count)
            .chain(if dots { "..." } else { "" }.chars());
        paint.chars(
            rect(
                r.x + pad,
                r.y + row * LINE_HEIGHT,
                r.width - pad,
                LINE_HEIGHT.min(r.height),
            ),
            text,
            INK,
        )?;
        start += count;
    }
    window.page.layout.positions[index]
        .label_widths
        .set(Some(lines.map(|line| line.1)));
    Ok(())
}

// Auto-scroll can reveal unmeasured labels, and artwork can finish loading
// under a stationary pointer. Update hit bounds before painting highlights.
fn prepare_band(window: &mut Window, mut advance: impl FnMut(char) -> Result<usize>) -> Result<()> {
    if !window.page.layout.enabled || window.band_rect().is_none() {
        return Ok(());
    }
    let mut changed = window.advance_band_wheel();
    for (index, position) in window.page.layout.positions.iter().enumerate() {
        let Some(tile) = window.tile(index) else {
            continue;
        };
        let (image, label) = icon_parts(tile);
        if image.is_some() {
            let side = image_side(window, index);
            changed |= position.image_side.replace(side) != side;
        }
        if position.label_widths.get().is_none() {
            let lines = measure_label(label, window.page.listing.name(index), &mut advance)?;
            position.label_widths.set(Some(lines.map(|line| line.1)));
            changed = true;
        }
    }
    if changed {
        window.recompute_band();
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn stationary_band_uses_newly_exposed_label_before_painting_highlights() {
    use crate::desktop::{WINDOW_FILE_PRESS, WINDOW_MOTION};
    use crate::desktop_client::WindowEvents;

    let mut window = super::tests::test_window();
    for i in 0..10 {
        window
            .page
            .listing
            .append(&[b'a' + i], p::FS_FILE_KIND)
            .unwrap();
    }
    window
        .page
        .listing
        .append(b"abcdefghijk", p::FS_FILE_KIND)
        .unwrap();
    window.page.layout.enabled = true;
    window.arrange();
    let pane = window.icon_pane();
    // A vertical band outside the thumbnail but inside the long first line.
    let x = window.tile(0).unwrap().x + 10;
    let at = |y: usize| x as u64 | (y as u64) << 32;
    window.event(WINDOW_FILE_PRESS, at(pane.y + 1), 1).unwrap();
    window
        .event(WINDOW_MOTION, at(pane.y + pane.height - 1), 0)
        .unwrap();
    prepare_band(&mut window, |_| Ok(8 * 64)).unwrap();
    assert!(window.tile(10).is_none());
    window.band_tick(u64::MAX);
    assert!(window.tile(10).is_some());
    assert!(window.page.selection.is_empty());
    window.dirty = false;
    prepare_band(&mut window, |_| Ok(8 * 64)).unwrap();
    assert_eq!(&*window.page.selection, &[10]);
    assert!(!window.dirty);
}

#[cfg(test)]
#[test]
fn wheel_burst_and_release_only_commit_measured_rows() {
    use crate::desktop::{WINDOW_BUTTON, WINDOW_FILE_PRESS, WINDOW_MOTION, WINDOW_WHEEL};
    use crate::desktop_client::WindowEvents;
    let mut window = super::tests::test_window();
    for i in 0..25 {
        window
            .page
            .listing
            .append(format!("long-name-{i}").as_bytes(), p::FS_FILE_KIND)
            .unwrap();
    }
    window.page.layout.enabled = true;
    window.arrange();
    let pane = window.icon_pane();
    let x = window.tile(0).unwrap().x + 10;
    let at = |y: usize| x as u64 | (y as u64) << 32;
    let bottom = at(pane.y + pane.height - 1);
    let wheel = u64::from(p::REL_WHEEL) | (u64::from(u32::MAX) << 32);
    window.event(WINDOW_FILE_PRESS, at(pane.y + 1), 1).unwrap();
    window.event(WINDOW_MOTION, bottom, 0).unwrap();
    prepare_band(&mut window, |_| Ok(8 * 64)).unwrap();
    assert_eq!(&*window.page.selection, &[0, 5]);
    for _ in 0..2 {
        window.event(WINDOW_WHEEL, bottom, wheel).unwrap();
    }
    window.dirty = false;
    prepare_band(&mut window, |_| Ok(8 * 64)).unwrap();
    assert!(window.dirty);
    assert_eq!(&*window.page.selection, &[0, 5, 10]);
    prepare_band(&mut window, |_| Ok(8 * 64)).unwrap();
    assert_eq!(&*window.page.selection, &[0, 5, 10, 15]);
    let scroll = window.page.layout.scroll;
    window.event(WINDOW_WHEEL, bottom, wheel).unwrap();
    window
        .event(WINDOW_BUTTON, bottom, u64::from(p::BTN_LEFT))
        .unwrap();
    prepare_band(&mut window, |_| Ok(8 * 64)).unwrap();
    assert_eq!(window.page.layout.scroll, scroll);
    assert_eq!(&*window.page.selection, &[0, 5, 10, 15]);
}

#[cfg(test)]
#[test]
fn icon_targets_follow_the_thumbnail_and_each_wrapped_line() {
    let tile = rect(120, 90, super::layout::WIDTH, super::layout::HEIGHT);
    let widths = [80, 20, 0];
    let point = |x, y| icon_hit(tile, widths, SIDE as u8, rect(tile.x + x, tile.y + y, 1, 1));
    let image_left = (tile.width - SIDE) / 2;
    assert!(!point(image_left - 1, 3));
    assert!(point(image_left, 3));
    assert!(!point(image_left + SIDE, 3));
    let label_top = SIDE + 3;
    assert!(!point(12, label_top - 1));
    assert!(point(12, label_top));
    assert!(!point(12, label_top + LINE_HEIGHT));
    assert!(point(50, label_top + LINE_HEIGHT));
    assert!(!point(50, label_top + 2 * LINE_HEIGHT));
    // A single pixel of overlap with a line is enough, touching edges is not.
    assert!(!icon_hit(
        tile,
        widths,
        SIDE as u8,
        rect(110, tile.y + label_top, 20, 8)
    ));
    assert!(icon_hit(
        tile,
        widths,
        SIDE as u8,
        rect(110, tile.y + label_top, 21, 8)
    ));
    let compact = rect(0, 0, 40, 16);
    assert!(icon_hit(compact, [16, 0, 0], GLYPH_SIDE, rect(20, 2, 1, 1)));
    assert!(!icon_hit(compact, [16, 0, 0], GLYPH_SIDE, rect(5, 2, 1, 1)));
}

#[cfg(test)]
#[test]
fn fallback_padding_is_background_until_artwork_arrives() {
    let mut window = super::tests::test_window();
    window.page.listing.append(b"a", p::FS_FILE_KIND).unwrap();
    window.page.layout.enabled = true;
    window.arrange();
    let slot = icon_parts(window.tile(0).unwrap()).0.unwrap();
    let (x, y) = (slot.x, slot.y + SIDE / 2);
    assert!(hit(&window, x + 7, y).is_none());
    assert!(matches!(hit(&window, x + 8, y), Some(Button::Row(0))));
    assert!(matches!(hit(&window, x + 39, y), Some(Button::Row(0))));
    assert!(hit(&window, x + 40, y).is_none());

    window.start_band(x, y);
    let point = (x + 7) as u64 | ((y + 8) as u64) << 32;
    window.band_event(crate::desktop::WINDOW_MOTION, point, 0);
    prepare_band(&mut window, |_| Ok(8 * 64)).unwrap();
    assert!(window.band_rect().is_some());
    assert!(!window.is_selected(0));

    // No pointer movement. The new artwork now occupies the outer eight pixels.
    window.text = Some(Thumb {
        large: super::Buffer::new(),
        small: super::Buffer::new(),
    });
    prepare_band(&mut window, |_| Ok(8 * 64)).unwrap();
    assert!(window.is_selected(0));
    assert!(matches!(hit(&window, x, y), Some(Button::Row(0))));
}

#[cfg(test)]
#[test]
fn list_margin_is_background_and_row_hits_use_content_coordinates() {
    let mut window = super::tests::test_window();
    for name in [b"a", b"b"] {
        window.page.listing.append(name, p::FS_FILE_KIND).unwrap();
    }
    window.page.top = 1;
    let pane = selection_pane(&window);
    let margin = pane.width - 1;
    assert!(hit(&window, pane.x + margin, pane.y).is_none());
    assert!(!selection_hit(&window, 1, rect(margin, ROW, 1, ROW)));
    assert!(matches!(hit(&window, pane.x, pane.y), Some(Button::Row(1))));
    assert!(selection_hit(&window, 1, rect(0, ROW, 1, ROW)));
    assert!(!selection_hit(&window, 0, rect(0, ROW, 1, ROW)));
}

#[cfg(test)]
#[test]
fn hidden_partial_items_do_not_count_until_scrolled_into_view() {
    let mut window = super::tests::test_window();
    for i in 0..30 {
        window
            .page
            .listing
            .append(format!("item-{i}").as_bytes(), p::FS_FILE_KIND)
            .unwrap();
    }
    for icons in [false, true] {
        window.page.layout.enabled = icons;
        window.arrange();
        let pane = selection_pane(&window);
        let visible = rect(0, 0, pane.width, pane.height);
        let next = if icons {
            (0..30).find(|&i| window.tile(i).is_none()).unwrap()
        } else {
            rows(window.size, false)
        };
        assert!(selection_hit(&window, next - 1, visible));
        assert!(!selection_hit(&window, next, visible));
        window.scroll_files(1);
        let top = if icons {
            window.page.layout.scroll
        } else {
            window.page.top * ROW
        };
        assert!(selection_hit(
            &window,
            next,
            rect(0, top, pane.width, pane.height)
        ));
    }
}

#[cfg(test)]
#[test]
fn label_breaks_use_measured_width_and_only_ellipsize_overflow() {
    let line = |name: &str, last| {
        label_line(name.chars(), 12, last, |c| Ok(if c == 'W' { 3 } else { 1 })).unwrap()
    };
    assert_eq!(line("C.tmLanguage.json", false), (12, 12, false));
    assert_eq!(line(".json", true), (5, 5, false));
    assert_eq!(line("JSON.tmLanguage.json", false), (7, 7, false));
    assert_eq!(line("a longer filename", false), (9, 9, false));
    assert_eq!(line("WWWW", true), (4, 12, false));
    assert_eq!(line("WWWWW", true), (3, 12, true));
    assert_eq!(line("abcdeféghijkl", false), (12, 12, false));
}

fn glyph(paint: &mut Paint<'_>, x: usize, y: usize, directory: bool) {
    if directory {
        paint.fill(rect(x + 3, y + 6, 13, 6), 0xecc16a);
        paint.fill(rect(x + 3, y + 10, 26, 16), 0xe4a938);
        paint.fill(rect(x + 5, y + 12, 22, 12), 0xf2c264);
    } else {
        paint.fill(rect(x + 7, y + 4, 19, 24), 0xaac3db);
        paint.fill(rect(x + 10, y + 7, 13, 18), 0xdce8f4);
        for offset in [12, 16, 20] {
            paint.fill(rect(x + 12, y + offset, 9, 1), 0x657d97);
        }
    }
}

pub(super) fn field(
    paint: &mut Paint<'_>,
    r: PixelRect,
    field: &Field,
    editing: bool,
) -> Result<()> {
    paint.panel(r, INSET);
    field_text(paint, r, field, editing)
}

fn field_text(paint: &mut Paint<'_>, r: PixelRect, field: &Field, editing: bool) -> Result<()> {
    let width = r
        .width
        .min(paint.size.0.saturating_sub(r.x))
        .saturating_sub(8);
    let height = r
        .height
        .min(paint.size.1.saturating_sub(r.y))
        .saturating_sub(4);
    if width < 8 || height < 12 {
        return Ok(());
    }
    let stride = paint.size.0;
    let (skip, caret) = if editing {
        crate::ui_font::path_caret(paint.font, 15, &field.bytes[..field.cursor.caret], width)
            .map_err(i64::from)?
    } else {
        (0, 0)
    };
    let _ = field
        .pointer
        .refresh(paint.font, 15, &field.bytes, skip, width);
    if editing {
        let (start, end) = crate::ui_font::path_selection(
            paint.font,
            15,
            &field.bytes,
            skip,
            field.selection(),
            width,
        )?;
        paint.fill(rect(r.x + 4 + start, r.y + 2, end - start, height), BLUE);
    }
    let mut surface = Surface::new(
        &mut paint.pixels[(r.y + 2) * stride + r.x + 4..],
        width,
        height,
        stride,
    )?;
    crate::ui_font::draw_clipped(
        &mut surface,
        paint.font,
        15,
        (height + 15) as i64 / 2 - 2,
        width,
        path_chars(&field.bytes, false).skip(skip),
        INK,
    )
    .map_err(i64::from)?;
    if editing && field.selection().is_empty() {
        paint.fill(
            rect(r.x + 4 + caret, r.y + 4, 1, height.saturating_sub(4)),
            INK,
        );
    }
    Ok(())
}

fn beveled_button(paint: &mut Paint<'_>, r: PixelRect, pressed: bool, enabled: bool) {
    if r.width < 3 || r.height < 3 {
        return;
    }
    let (top, bottom, face) = if pressed {
        (0x17202e, 0x64778f, 0x273a54)
    } else if enabled {
        (0x7387a1, 0x0e1622, 0x354a64)
    } else {
        (0x455365, 0x161f2b, 0x263341)
    };
    paint.fill(r, bottom);
    paint.fill(rect(r.x + 1, r.y + 1, r.width - 2, r.height - 2), face);
    paint.fill(rect(r.x + 1, r.y + 1, r.width - 2, 1), top);
    paint.fill(rect(r.x + 1, r.y + 2, 1, r.height - 3), top);
    if enabled && !pressed {
        paint.fill(
            rect(
                r.x + 2,
                r.y + 2,
                r.width.saturating_sub(4),
                r.height.saturating_sub(4) / 2,
            ),
            0x40556e,
        );
    }
}

fn arrow(paint: &mut Paint<'_>, r: PixelRect, direction: Button, color: u32) {
    if r.width < 11 || r.height < 12 {
        return;
    }
    let (x, y) = (r.x + r.width / 2, r.y + r.height / 2);
    for i in 0..5 {
        let span = 2 * i + 1;
        let point = match direction {
            Button::Back => rect(x - 5 + i, y - i, 1, span),
            Button::Forward => rect(x + 4 - i, y - i, 1, span),
            Button::Up => rect(x - i, y - 5 + i, span, 1),
            _ => unreachable!(),
        };
        paint.fill(point, color);
    }
    let shaft = match direction {
        Button::Back => rect(x - 1, y - 1, 6, 3),
        Button::Forward => rect(x - 5, y - 1, 6, 3),
        Button::Up => rect(x - 1, y - 1, 3, 6),
        _ => unreachable!(),
    };
    paint.fill(shaft, color);
}

pub(super) fn small_folder(paint: &mut Paint<'_>, x: usize, y: usize) {
    paint.fill(rect(x + 1, y + 5, 7, 4), 0xecc16a);
    paint.fill(rect(x + 1, y + 8, 13, 9), 0xe4a938);
    paint.fill(rect(x + 2, y + 9, 11, 6), 0xf2c264);
}

fn draw_toolbar(window: &Window, paint: &mut Paint<'_>) -> Result<()> {
    let bar = Toolbar::new(window.size);
    for ((button, enabled), r) in nav_buttons(window).into_iter().zip(bar.nav) {
        beveled_button(paint, r, window.pressed == Some(button), enabled);
        arrow(paint, r, button, if enabled { INK } else { 0x748398 });
    }
    let address = rect(
        bar.address.x,
        bar.address.y,
        bar.address.width + bar.list.width,
        bar.address.height,
    );
    paint.panel(address, 0x121b2a);
    let padded = bar.address.width >= 32;
    let offset = if padded { 19 } else { 1 };
    if padded {
        small_folder(paint, address.x + 4, address.y + 2);
    }
    let contents = rect(
        address.x + offset,
        address.y + 1,
        bar.address.width.saturating_sub(offset + 1),
        address.height - 2,
    );
    field_text(paint, contents, &window.page.address, window.page.editing)?;
    beveled_button(
        paint,
        bar.list,
        window.address_list.is_some() || window.pressed == Some(Button::AddressList),
        !window.page.history.is_empty(),
    );
    if bar.list.width >= 9 {
        let x = bar.list.x + bar.list.width / 2;
        let y = bar.list.y + bar.list.height / 2;
        for i in 0..3 {
            paint.fill(rect(x - 2 + i, y - 1 + i, 5 - 2 * i, 1), INK);
        }
    }
    Ok(())
}

fn draw_history(window: &Window, paint: &mut Paint<'_>) -> Result<()> {
    let Some(list) = &window.address_list else {
        return Ok(());
    };
    let area = history_bounds(window);
    paint.panel(area, INSET);
    for (row, slot) in (list.top..window.page.history.len())
        .take(history_page(window.size))
        .enumerate()
    {
        let path = &window.page.history[window.page.history.len() - slot - 1];
        let r = rect(
            area.x + 1,
            area.y + 1 + HISTORY_ROW * row,
            area.width.saturating_sub(2),
            HISTORY_ROW,
        );
        if slot == list.selected {
            paint.fill(r, BLUE);
        }
        paint.path(r, path, INK)?;
    }
    Ok(())
}

fn draw_tree(window: &Window, paint: &mut Paint<'_>) -> Result<()> {
    use super::tree::Item;

    const BRANCH: u32 = 0x66788f;
    let tree = &window.page.tree;
    let page = tree_page(window.size, window.devices.len());
    let right = side(window.size).saturating_sub(8);
    for (slot, row) in tree.rows.iter().skip(tree.top).take(page).enumerate() {
        let index = tree.top + slot;
        let y = TREE_TOP + slot * TREE_ROW;
        let x = tree_item_x(window.size, row.depth);
        let middle = y + TREE_ROW / 2;
        if row.depth != 0 {
            paint.fill(
                rect(
                    x + 5,
                    y,
                    1,
                    if row.last { TREE_ROW / 2 + 1 } else { TREE_ROW },
                ),
                BRANCH,
            );
            paint.fill(rect(x + 5, middle, 8, 1), BRANCH);
            let mut ancestor = row.parent;
            while ancestor != 0 {
                let parent = &tree.rows[ancestor];
                let line = tree_item_x(window.size, parent.depth);
                if !parent.last && line < x {
                    paint.fill(rect(line + 5, y, 1, TREE_ROW), BRANCH);
                }
                ancestor = parent.parent;
            }
        }
        if let Some(expanded) = tree.disclosure(row) {
            paint.panel(rect(x + 1, middle - 4, 9, 9), INSET);
            paint.fill(rect(x + 3, middle, 5, 1), INK);
            if !expanded {
                paint.fill(rect(x + 5, middle - 2, 1, 5), INK);
            }
        }
        if tree.selected == Some(index) {
            paint.fill(
                rect(x + 13, y + 1, right.saturating_sub(x + 13), TREE_ROW - 2),
                BLUE,
            );
        }
        let icon = x + 13;
        let text = match row.item {
            Item::Computer => {
                computer(icon, y + 2, |x, y, w, h, color| {
                    paint.fill(rect(x, y, w, h), color);
                });
                icon + COMPUTER_ICON_WIDTH + 4
            }
            Item::Root(1 | 2) => {
                paint.panel(rect(icon, y + 8, 14, 9), 0x899cb0);
                paint.fill(rect(icon + 3, y + 13, 2, 1), 0x245f39);
                icon + 16
            }
            _ => {
                small_folder(paint, icon, y);
                icon + 16
            }
        };
        paint.path(
            rect(text, y, right.saturating_sub(text), TREE_ROW),
            tree.label(row.item),
            INK,
        )?;
    }
    if page != 0 && tree.rows.len() > page {
        let track = page * TREE_ROW;
        let thumb = (track * page / tree.rows.len()).max(10);
        let offset = (track - thumb) * tree.top / (tree.rows.len() - page);
        paint.fill(rect(right, TREE_TOP + offset, 3, thumb), BRANCH);
    }
    Ok(())
}

fn draw_devices(window: &Window, paint: &mut Paint<'_>) -> Result<()> {
    const DIVIDER: u32 = 0x455870;
    let count = window.devices.len();
    let page = devices_page(window.size, count);
    let scrollable = count > page;
    let top = devices_top(window.size, count);
    let left = 6;
    let right = side(window.size).saturating_sub(6);
    paint.fill(rect(left, top, right.saturating_sub(left), 1), DIVIDER);
    let title_width = if scrollable {
        right.saturating_sub(left + 40)
    } else {
        right.saturating_sub(left + 8)
    };
    paint.text(
        rect(left + 4, top + 2, title_width, DEVICE_HEADER - 2),
        "Devices",
        MUTED,
    )?;
    if scrollable {
        let prev = devices_prev_rect(window.size, count);
        let next = devices_next_rect(window.size, count);
        let max_top = count.saturating_sub(page);
        paint.panel(prev, INSET);
        paint.text(
            rect(
                prev.x + 3,
                prev.y,
                prev.width.saturating_sub(4),
                prev.height,
            ),
            "▲",
            if window.page.devices_top > 0 {
                INK
            } else {
                MUTED
            },
        )?;
        paint.panel(next, INSET);
        paint.text(
            rect(
                next.x + 3,
                next.y,
                next.width.saturating_sub(4),
                next.height,
            ),
            "▼",
            if window.page.devices_top < max_top {
                INK
            } else {
                MUTED
            },
        )?;
    }
    let rows_top = top + DEVICE_HEADER;
    if count == 0 {
        paint.text(
            rect(
                left + 6,
                rows_top,
                right.saturating_sub(left + 10),
                DEVICE_ROW,
            ),
            "No devices",
            MUTED,
        )?;
        return Ok(());
    }
    let active = window.devices.active_index(window.directory());
    let eject_x = devices_eject_x(window.size, count);
    let row_right = eject_x + EJECT_WIDTH;
    for (slot, item) in window
        .devices
        .items()
        .iter()
        .skip(window.page.devices_top)
        .take(page)
        .enumerate()
    {
        let index = window.page.devices_top + slot;
        let y = rows_top + slot * DEVICE_ROW;
        if active == Some(index) {
            paint.fill(
                rect(
                    left + 1,
                    y + 1,
                    row_right.saturating_sub(left + 2),
                    DEVICE_ROW - 2,
                ),
                BLUE,
            );
        }
        paint.panel(rect(left + 4, y + 7, 12, 8), 0x899cb0);
        paint.fill(rect(left + 7, y + 11, 2, 1), 0x245f39);
        let label_x = left + 20;
        let label_width = eject_x.saturating_sub(label_x + 2);
        let label_rect = rect(label_x, y, label_width, DEVICE_ROW);
        let mut fitted = crate::buffer::Buffer::new();
        item.with_fitted_display(paint.font, 15, label_width, |bytes| fitted.append(bytes))?;
        paint.path(label_rect, &fitted, INK)?;
        eject_icon(eject_x + 3, y + 5, INK, |rx, ry, rw, rh, color| {
            paint.fill(rect(rx, ry, rw, rh), color);
        });
    }
    if scrollable && page != 0 {
        let track = page * DEVICE_ROW;
        let thumb = (track * page / count).max(8);
        let offset = (track - thumb) * window.page.devices_top / (count - page);
        paint.fill(
            rect(right.saturating_sub(2), rows_top + offset, 2, thumb),
            DIVIDER,
        );
    }
    Ok(())
}

fn draw(window: &Window, paint: &mut Paint<'_>) -> Result<()> {
    let (width, height) = window.size;
    paint.fill(rect(0, 0, width, height), FACE);
    if window.page.trash.is_none() && !window.compact_icons() {
        paint.panel(
            rect(
                5,
                TREE_TOP - 4,
                side(window.size).saturating_sub(6),
                height.saturating_sub(TREE_TOP - 4 + STATUS),
            ),
            INSET,
        );
        draw_tree(window, paint)?;
        draw_devices(window, paint)?;
        draw_toolbar(window, paint)?;
    }
    let list_x = row_rect(window, 0).x;
    let right = width.saturating_sub(list_x + 7);
    let header = list_top(window.page.trash.is_some()) - 28;
    if !window.page.layout.enabled || window.icon_pane().y == TOP {
        paint.panel(rect(list_x, header, right, 28), INSET);
    }
    if window.page.layout.enabled {
        let pane = window.icon_pane();
        if pane.y == TOP {
            paint.text(
                rect(list_x + 6, header + 1, right.saturating_sub(12), 25),
                "Icons",
                INK,
            )?;
        }
        paint.fill(pane, INSET);
    } else {
        paint.text(
            rect(list_x + 6, header + 1, right.saturating_sub(116), 25),
            "Name",
            INK,
        )?;
        paint.text(
            rect(width.saturating_sub(107), header + 1, 96, 25),
            "Kind",
            INK,
        )?;
    }
    let range = if window.page.layout.enabled {
        0..window.page.listing.rows.len()
    } else {
        window.page.top
            ..(window.page.top + rows(window.size, window.page.trash.is_some()))
                .min(window.page.listing.rows.len())
    };
    for index in range {
        let r = if window.page.layout.enabled {
            let Some(tile) = window.tile(index) else {
                continue;
            };
            tile
        } else {
            row_rect(window, index - window.page.top)
        };
        let entry = &window.page.listing.rows[index];
        let dir = entry.kind == p::FS_DIRECTORY_KIND;
        let color = if window
            .drag
            .hover
            .as_ref()
            .is_some_and(|hover| hover.row == Some(index))
        {
            0x275f66
        } else if window.is_selected(index) {
            BLUE
        } else if window.page.layout.enabled || index % 2 == 0 {
            INSET
        } else {
            0x192433
        };
        paint.fill(r, color);
        let (image, label) = if window.page.layout.enabled {
            let (image, label) = icon_parts(r);
            let Some(image) = image else {
                icon_label(paint, label, window, index)?;
                continue;
            };
            (image, label)
        } else {
            (
                rect(r.x + 4, r.y + 1, 32, 32),
                rect(r.x + 40, r.y, r.width.saturating_sub(142), ROW),
            )
        };
        let thumbnail = icon_thumbnail(window, index);
        if window.page.layout.enabled {
            window.page.layout.positions[index]
                .image_side
                .set(art_side(thumbnail));
        }
        if let Some(thumb) = thumbnail {
            draw_thumb(paint, (image.x, image.y), thumb, image.width);
        } else {
            let bounds = centered_image(image, GLYPH_SIDE);
            glyph(paint, bounds.x, bounds.y, dir);
        }
        if window.page.layout.enabled {
            icon_label(paint, label, window, index)?;
            continue;
        }
        paint.path(label, window.page.listing.name(index), INK)?;
        paint.text(
            rect(width.saturating_sub(107), r.y, 96, ROW),
            kind_name(entry.kind),
            MUTED,
        )?;
    }
    if let Some(area) = window.band_rect() {
        super::band_paint::draw(paint.pixels, paint.size, area);
    }
    if !window.compact_icons() {
        draw_status(window, paint)?;
    } else if window.page.editing || window.address_list.is_some() {
        draw_toolbar(window, paint)?;
    }
    if window.size.1 >= window.tab_top() + crate::tabs::HEIGHT {
        crate::tabs::draw(
            paint.pixels,
            (width, height),
            window.tab_top(),
            paint.font,
            window.pages.position(),
            |i| (window.pages.other(i).unwrap_or(&window.page).label(), false),
        )?;
    }
    if !window.hide_icon_menu_bar() || window.menu.is_open() {
        window.menu.paint_marked(
            window.menus(),
            paint.pixels,
            (width, height),
            paint.font,
            |item| *item != Button::EmptyTrash || window.can_empty_trash(),
            |item| {
                if matches!(item, Button::Icons | Button::List) {
                    crate::app_menu::Mark::Radio(
                        (*item == Button::Icons) == window.page.layout.enabled,
                    )
                } else if *item == Button::Hidden {
                    crate::app_menu::Mark::Check(window.page.hidden)
                } else {
                    crate::app_menu::Mark::None
                }
            },
        )?;
    }
    if window.page.trash.is_none() {
        draw_history(window, paint)?;
    }
    if let Some(popup) = &window.popup {
        popup.draw(paint)?;
    }
    if let Some(submenu) = &window.action_menu {
        let folder = window
            .action_folder
            .as_ref()
            .expect("submenu owns selection");
        submenu.draw_with(paint, |index| {
            folder.actions().nth(index).map(|action| action.name)
        })?;
    }
    Ok(())
}

fn draw_status(window: &Window, paint: &mut Paint<'_>) -> Result<()> {
    let (width, height) = window.size;
    let status = rect(
        6,
        height.saturating_sub(STATUS - 3),
        width.saturating_sub(12),
        STATUS - 6,
    );
    paint.panel(status, INSET);
    let mut line = Line::new();
    if let Some(hover) = &window.drag.hover {
        let verb = if hover.moving { "Move to" } else { "Copy to" };
        let label = rect(status.x + 5, status.y, 76, status.height);
        paint.text(label, verb, INK)?;
        paint.path(
            rect(
                label.x + label.width,
                status.y,
                status.width.saturating_sub(81),
                status.height,
            ),
            &hover.path,
            INK,
        )?;
        let hint_width = if hover.row.is_some() { 82 } else { 225 }.min(width);
        let (x, y) = hover.point;
        let hint = rect(
            (x + 14).min(width - hint_width),
            y.saturating_sub(26),
            hint_width,
            24,
        );
        paint.panel(hint, BLUE);
        paint.text(rect(hint.x + 5, hint.y, 76, hint.height), verb, INK)?;
        if hover.row.is_none() {
            paint.path(
                rect(
                    hint.x + 76,
                    hint.y,
                    hint.width.saturating_sub(76),
                    hint.height,
                ),
                &hover.path,
                INK,
            )?;
        }
    } else if let Some((message, false)) = window.device_status {
        paint.text(status, message, INK)?;
    } else if let Some(note) = window.page.note {
        paint.text(status, note, INK)?;
    } else if window.page.selection.len() > 1 {
        let _ = write!(line, "{} items selected", window.page.selection.len());
        paint.text(status, line.text(), INK)?;
    } else if let Some(index) = window.page.selected {
        paint.path(status, window.page.listing.name(index), INK)?;
    } else {
        let count = window.page.listing.rows.len();
        let _ = write!(
            line,
            "{count} {}",
            if count == 1 { "item" } else { "items" }
        );
        paint.text(status, line.text(), MUTED)?;
    }
    Ok(())
}

struct Frame {
    size: (usize, usize),
    serial: Option<u64>,
    next: Mapping,
    previous: Mapping,
    valid: bool,
}

impl Frame {
    fn new(size: (usize, usize), serial: Option<u64>) -> Result<Self> {
        let bytes = size.0 * size.1 * size_of::<u32>();
        Ok(Self {
            size,
            serial,
            next: Mapping::new(bytes)?,
            previous: Mapping::new(bytes)?,
            valid: false,
        })
    }

    fn present(
        &mut self,
        client: &Client<Window>,
        font: &mut Font,
    ) -> core::result::Result<(), UploadError> {
        let (width, height) = self.size;
        let count = width * height;
        let next = pixels(&mut self.next, count);
        let mut paint = Paint {
            pixels: next,
            size: self.size,
            font,
        };
        let preview = {
            let mut state = client.state.borrow_mut();
            prepare_band(&mut state, |ch| {
                Ok(paint.font.advance(15, ch)?.max(0) as usize)
            })
            .map_err(UploadError::Local)?;
            draw(&state, &mut paint).map_err(UploadError::Local)?;
            state
                .textbox
                .draw(next, self.size, font)
                .map_err(UploadError::Local)?;
            state.drag.preview_revision()
        };
        if self.valid {
            if let Some(area) = frame_damage(pixels(&mut self.previous, count), next, width) {
                client.publish_patch(area, |i| {
                    next[(area.y + i / area.width) * width + area.x + i % area.width]
                })?;
            }
        } else {
            client.publish_image(width, height, |i| next[i])?;
            self.valid = true;
        }
        core::mem::swap(&mut self.next, &mut self.previous);
        client.state.borrow_mut().drag.presented(preview);
        Ok(())
    }
}

fn pixels(mapping: &mut Mapping, count: usize) -> &mut [u32] {
    // SAFETY: Frame owns an aligned private mapping for exactly this extent.
    unsafe { core::slice::from_raw_parts_mut(mapping.ptr.as_ptr().cast(), count) }
}

fn take_error(window: &mut Window) -> Option<&'static str> {
    if let Some((message, true)) = window.device_status {
        window.device_status = None;
        return Some(message);
    }
    let error = window.error.take()?;
    let message = match error {
        -2 => "Item or destination does not exist",
        -12 => "Out of memory",
        -13 => "Permission denied",
        -16 => "Another file operation is in progress",
        -17 => "An item with that name already exists",
        -18 => "This item cannot be moved across volumes",
        -20 => "A component is not a folder",
        -22 => "Invalid path or operation",
        -28 => "No space available",
        -30 => "Read-only volume",
        -39 => "Folder is not empty",
        -84 => "Path cannot be copied as UTF-8 text",
        -95 => "Operation is unsupported for this item or volume",
        -116 => "The selected entry changed",
        -117 => "Restore couldn't finish. Check the destination and Trash",
        _ => "Operation failed",
    };
    Some(message)
}

pub(super) fn run(client: &Client<Window>, watchdog: &Watchdog, font: &mut Font) -> Result<()> {
    let mut next_keepalive = 0;
    let mut next_trash_watch = 0;
    let mut frame = None;
    let mut published_menu = false;
    let mut pending_error = None;
    let mut clipboard = None;
    let mut textbox = None;
    loop {
        watchdog.check()?;
        let now = p::monotonic_time();
        if now >= next_keepalive {
            client.keepalive(now)?;
            next_keepalive = now.saturating_add(IDLE_DEADLINE / 3);
        }
        super::drag::step(client, font, now)?;
        super::textbox::step(client, &mut textbox);
        super::clipboard_step(client, font, &mut clipboard)?;
        super::folder_prompt(client, font);
        let serial = client.configure_serial();
        let (size, dirty, menu) = {
            let mut state = client.state.borrow_mut();
            if state.closed {
                return Ok(());
            }
            // A failed mutation starts a refresh. Keep its error across
            // frame uploads even when the listing completes immediately.
            pending_error = pending_error.or_else(|| take_error(&mut state));
            state.collect();
            state.band_tick(now);
            pending_error = pending_error.or_else(|| take_error(&mut state));
            state.watch_directory(now);
            state.poll_devices(now);
            if now >= next_trash_watch {
                state.watch_trash();
                next_trash_watch = now.saturating_add(2_000_000_000);
            }
            let menu = state.menu.is_open() || state.address_list.is_some();
            (state.size, core::mem::take(&mut state.dirty), menu)
        };
        if menu != published_menu {
            if let Err(error) = client.set_menu_state(menu) {
                return if client.state.borrow().closed {
                    Ok(())
                } else {
                    Err(error)
                };
            }
            published_menu = menu;
            client.state.borrow_mut().dirty = true;
            continue;
        }
        let new_frame = frame
            .as_ref()
            .is_none_or(|frame: &Frame| frame.size != size || frame.serial != serial);
        if dirty || new_frame {
            if new_frame {
                drop(frame.take());
                match Frame::new(size, serial) {
                    Ok(next) => frame = Some(next),
                    Err(-12) => {
                        client.wait_event()?;
                        continue;
                    }
                    Err(error) => return Err(error),
                }
            }
            match frame.as_mut().unwrap().present(client, font) {
                Ok(()) => {}
                Err(_) if client.state.borrow().closed => return Ok(()),
                Err(UploadError::Rejected(STALE_CONFIGURE)) => {
                    // Resize can invalidate an upload before its new geometry
                    // reaches this client. Retry a full image for the new serial.
                    frame = None;
                    if client.configure_serial() == serial {
                        client.wait_event()?;
                    }
                }
                Err(UploadError::Rejected(-22)) if client.configure_serial() != serial => {
                    frame = None;
                }
                Err(UploadError::Rejected(-12) | UploadError::Local(-12)) => {
                    frame = None;
                    client.wait_event()?;
                }
                Err(error) => return Err(error.errno()),
            }
            continue;
        }
        if let Some(detail) = pending_error.take() {
            crate::ui_dialogs::error_message(client, font, "File Manager", detail)?;
            continue;
        }
        if super::dialogs::pending(client, font) {
            continue;
        }
        if super::trash_prompt(client, font)? {
            continue;
        }
        client.wait_event()?;
    }
}
