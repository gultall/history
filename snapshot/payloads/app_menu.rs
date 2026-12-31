//! Per-window menu input and rendering. Dispatch returned actions through the
//! application's normal command handlers. Window geometry includes the bar;
//! callers reserve BAR_HEIGHT above their document and paint this overlay last.
use crate::desktop::{
    Result, WINDOW_BUTTON, WINDOW_CLOSE, WINDOW_CONFIGURE, WINDOW_KEY, WINDOW_MENU_DISMISS,
    WINDOW_MOTION, WINDOW_RESET, WINDOW_WHEEL, printable,
};
use gultall_syscall::{BTN_LEFT, REL_WHEEL};
use gultall_text::{Font, Surface};

#[path = "lib/ui/about.rs"]
mod about;
pub(crate) use crate::desktop::menu_icon::MenuIcon;
use crate::ui_font::chrome;
pub(crate) use about::AboutInfo;

pub(crate) const BAR_HEIGHT: usize = 24;
const ROW_HEIGHT: usize = 25;
const SCROLL_WIDTH: usize = 20;
const FONT_SIZE: u32 = 14;
const FACE: u32 = 0x001c293b;
const BORDER: u32 = 0x00657995;
const SELECT: u32 = 0x0032548a;
const INK: u32 = 0x00edf1f5;

#[derive(Clone, Copy)]
pub(crate) struct Shortcut<'a> {
    chord: Option<(Modifier, u64, bool)>,
    label: &'a str,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Modifier {
    Ctrl,
    Alt,
}

impl<'a> Shortcut<'a> {
    pub(crate) const WINDOW_CLOSE: Self = Self {
        chord: None,
        label: "Alt+F4",
    };

    #[allow(dead_code)] // Some menus only display the compositor close chord.
    pub(crate) const fn ctrl(code: u64, shift: bool, label: &'a str) -> Self {
        Self {
            chord: Some((Modifier::Ctrl, code, shift)),
            label,
        }
    }

    #[allow(dead_code)] // Only some applications bind Alt shortcuts.
    pub(crate) const fn alt(code: u64, shift: bool, label: &'a str) -> Self {
        Self {
            chord: Some((Modifier::Alt, code, shift)),
            label,
        }
    }
}

pub(crate) struct Item<'a, C> {
    pub(crate) icon: MenuIcon<'a>,
    pub(crate) label: &'a str,
    pub(crate) action: Option<C>,
    pub(crate) shortcut: Option<Shortcut<'a>>,
}

impl<C> Item<'_, C> {
    #[allow(dead_code)]
    pub(crate) const ABOUT: Self = Self {
        label: "About…",
        icon: MenuIcon::Information,
        action: None,
        shortcut: None,
    };
    fn enabled(&self, test: impl Fn(&C) -> bool) -> bool {
        self.action.as_ref().is_none_or(test)
    }
}

/// The caller selects an asset at compile time. Host tests need no generated artwork.
#[allow(unused_macros)]
macro_rules! metadata {
    ($description:literal, $asset:literal) => {
        $crate::app_menu::AboutInfo {
            description: $description,
            #[cfg(not(test))]
            icon: include_bytes!($asset),
            #[cfg(test)]
            icon: $crate::app_menu::AboutInfo::DEFAULT.icon,
        }
    };
}
#[allow(unused_imports)]
pub(crate) use metadata;

/// Default application menu. Supply any settings commands before Exit.
/// A client with a custom About dialog may build a plain Menu instead.
#[allow(unused_macros)]
macro_rules! application {
    ($name:expr, $info:expr, $exit:expr $(, $item:expr)* $(,)?) => {
        $crate::app_menu::Menu {
            label:$name,
            about:Some($info),
            parent:None,
            mnemonic:b'a',
            items:&[$crate::app_menu::Item::ABOUT, $($item,)* $crate::app_menu::Item{
                label:"Exit",
                icon:$crate::app_menu::MenuIcon::Exit,
                action:Some($exit),
                shortcut:Some($crate::app_menu::Shortcut::WINDOW_CLOSE)
            }],
        }
    };
}
#[allow(unused_imports)]
pub(crate) use application;

#[allow(dead_code)]
pub(crate) type Menu<C> = MenuView<'static, C>;

pub(crate) struct MenuView<'a, C> {
    pub(crate) about: Option<AboutInfo<'a>>,
    pub(crate) label: &'a str,
    // Roots come first. A child points at an earlier menu and its row.
    // This makes the open leaf sufficient to reconstruct every ancestor.
    pub(crate) parent: Option<(usize, usize)>,
    pub(crate) mnemonic: u8,
    pub(crate) items: &'a [Item<'a, C>],
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum Mark {
    None,
    Check(bool),
    Radio(bool),
}

pub(crate) enum Input<C> {
    Pass,
    Consumed,
    Action(C),
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Click {
    Header,
    Item(usize, usize),
    Scroll(usize, i8),
    Outside,
}

struct Dropdown {
    left: usize,
    top: usize,
    width: usize,
    rows: usize,
    last_start: usize,
}

impl Dropdown {
    fn bottom(&self) -> usize {
        self.top + self.rows * ROW_HEIGHT
    }

    fn item_width(&self) -> usize {
        self.width.saturating_sub(if self.last_start == 0 {
            0
        } else {
            SCROLL_WIDTH
        })
    }

    fn scroll_split(&self) -> usize {
        self.top + self.rows * ROW_HEIGHT / 2
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct MenuBar {
    about: bool,
    open: Option<usize>,
    selection: Option<usize>,
    first_row: usize,
    pointer: Option<Click>,
    submenu_origin: Option<(usize, usize)>,
    other_buttons: u8,
    modifiers: u8,
    consumed: [u8; 96],
}

impl MenuBar {
    #[allow(dead_code)]
    pub(crate) fn ctrl_only(&self) -> bool {
        matches!(self.modifiers, 4 | 8 | 12)
    }
    pub(crate) const fn new() -> Self {
        Self {
            about: false,
            open: None,
            selection: None,
            first_row: 0,
            pointer: None,
            submenu_origin: None,
            other_buttons: 0,
            modifiers: 0,
            consumed: [0; 96],
        }
    }

    pub(crate) fn same_view(&self, other: &Self) -> bool {
        self.about == other.about
            && (!self.about || self.pointer == other.pointer)
            && (self.open, self.selection, self.first_row)
                == (other.open, other.selection, other.first_row)
    }

    pub(crate) fn is_open(&self) -> bool {
        self.about || self.open.is_some()
    }

    #[allow(dead_code)] // Terminal gates its clipboard shortcut on About.
    pub(crate) fn is_modal(&self) -> bool {
        self.about
    }

    #[allow(dead_code)] // Retained-pixel clients use this damage bound.
    pub(crate) fn overlay<C>(
        &self,
        menus: &[MenuView<'_, C>],
        width: usize,
        height: usize,
    ) -> crate::desktop::PixelRect {
        let mut bottom = if self.about { height } else { BAR_HEIGHT };
        self.cascade(menus, width, height, |_, area, _, _| {
            bottom = bottom.max(area.bottom() + 1)
        });
        crate::desktop::PixelRect {
            x: 0,
            y: 0,
            width,
            height: bottom.min(height),
        }
    }

    fn activate<C>(&mut self, action: Option<C>) -> Input<C> {
        self.close();
        match action {
            Some(command) => Input::Action(command),
            None => {
                self.about = true;
                Input::Consumed
            }
        }
    }

    fn close(&mut self) {
        self.open = None;
        self.selection = None;
        self.first_row = 0;
        self.submenu_origin = None;
    }

    fn show(&mut self, index: usize, selection: Option<usize>) {
        self.open = Some(index);
        self.selection = selection;
        self.first_row = 0;
        self.submenu_origin = None;
    }

    fn header_width(label: &str) -> usize {
        20 + 9 * label.chars().count()
    }

    fn roots<C>(menus: &[MenuView<'_, C>]) -> usize {
        menus.iter().take_while(|m| m.parent.is_none()).count()
    }

    fn child<C>(menus: &[MenuView<'_, C>], index: usize, row: usize) -> Option<usize> {
        menus
            .iter()
            .enumerate()
            .skip(index + 1)
            .find_map(|(i, m)| (m.parent == Some((index, row))).then_some(i))
    }

    fn path<C>(
        menus: &[MenuView<'_, C>],
        leaf: usize,
    ) -> impl Iterator<Item = (usize, Option<usize>)> {
        core::iter::successors(Some((leaf, None)), move |&(i, _)| {
            let (parent, row) = menus[i].parent?;
            (parent < i).then_some((parent, Some(row)))
        })
    }

    fn headers<C>(menus: &[MenuView<'_, C>], width: usize) -> impl Iterator<Item = (usize, usize)> {
        let menus = &menus[..Self::roots(menus)];
        let natural: usize = menus
            .iter()
            .map(|menu| Self::header_width(menu.label))
            .sum();
        let span = width.min(natural);
        menus.iter().scan(0, move |offset, menu| {
            let left = *offset * span / natural;
            *offset += Self::header_width(menu.label);
            Some((left, *offset * span / natural - left))
        })
    }

    fn dropdown<C>(
        menus: &[MenuView<'_, C>],
        index: usize,
        width: usize,
        height: usize,
    ) -> Dropdown {
        let items = menus[index].items;
        // At minimum window height, place a whole row over the bar.
        let top = if height >= BAR_HEIGHT + ROW_HEIGHT {
            BAR_HEIGHT
        } else {
            0
        };
        let rows = (height.saturating_sub(top) / ROW_HEIGHT).min(items.len());
        let last_start = items.len() - rows;
        let left = Self::headers(menus, width).nth(index).map_or(0, |h| h.0);
        let size = items
            .iter()
            .map(|item| {
                24 + 9
                    * (item.label.chars().count() + item.shortcut.map_or(0, |key| key.label.len()))
            })
            .max()
            .unwrap_or(0)
            + if menus[index].parent.is_some()
                || menus
                    .iter()
                    .any(|m| m.parent.is_some_and(|(i, _)| i == index))
            {
                32
            } else {
                0
            }
            + if last_start == 0 { 0 } else { SCROLL_WIDTH };
        let size = size.min(width);
        Dropdown {
            left: left.min(width - size),
            top,
            width: size,
            rows,
            last_start,
        }
    }

    // Reconstruct the cascade in declaration order. Place children beside
    // their parent row, flip at the right edge and clamp on tiny surfaces.
    fn cascade<C>(
        &self,
        menus: &[MenuView<'_, C>],
        width: usize,
        height: usize,
        mut visit: impl FnMut(usize, Dropdown, usize, Option<usize>),
    ) {
        let Some(leaf) = self.open else { return };
        let mut anchor: Option<(usize, usize, usize)> = None;
        for index in 0..=leaf {
            let Some((_, parent_row)) = Self::path(menus, leaf).find(|&(i, _)| i == index) else {
                continue;
            };
            let mut area = Self::dropdown(menus, index, width, height);
            if let Some((left, right, y)) = anchor {
                area.left = if right + area.width <= width {
                    right
                } else if left >= area.width {
                    left - area.width
                } else {
                    width - area.width
                };
                area.top = y.min(height.saturating_sub(area.rows * ROW_HEIGHT));
            }
            let first = parent_row
                .map_or(self.first_row, |row| {
                    (row + 1).saturating_sub(area.rows.max(1))
                })
                .min(area.last_start);
            if let Some(row) = parent_row {
                anchor = Some((
                    area.left,
                    area.left + area.width,
                    area.top + (row - first) * ROW_HEIGHT,
                ));
            }
            visit(index, area, first, parent_row.or(self.selection));
        }
    }

    fn target<C>(
        &self,
        menus: &[MenuView<'_, C>],
        width: usize,
        height: usize,
        x: usize,
        y: usize,
    ) -> Click {
        let mut hit = Click::Outside;
        self.cascade(menus, width, height, |index, area, first, _| {
            if (area.top..area.bottom()).contains(&y)
                && (area.left..area.left + area.width).contains(&x)
            {
                hit = if x - area.left >= area.item_width() {
                    Click::Scroll(index, if y < area.scroll_split() { -1 } else { 1 })
                } else {
                    Click::Item(index, first + (y - area.top) / ROW_HEIGHT)
                };
            }
        });
        hit
    }

    fn hover<C>(
        &mut self,
        menus: &[MenuView<'_, C>],
        (index, row): (usize, usize),
        position: (usize, usize),
        enabled: &impl Fn(&C) -> bool,
    ) {
        if let Some(child) = Self::child(menus, index, row)
            && menus[index].items[row].enabled(enabled)
        {
            if self.open != Some(child) {
                self.show(child, None);
                // A clamped child can cover the row that just opened it.
                // A stationary press still belongs to the parent.
                self.submenu_origin = Some(position);
            }
            return;
        }
        if self.open != Some(index) {
            self.show(index, None);
        }
        self.selection = menus[index].items[row].enabled(enabled).then_some(row);
    }

    fn header<C>(menus: &[MenuView<'_, C>], width: usize, x: usize) -> Option<usize> {
        Self::headers(menus, width).position(|(left, size)| (left..left + size).contains(&x))
    }

    fn reveal_selection(&mut self, area: &Dropdown) {
        self.first_row = self.first_row.min(area.last_start);
        if let Some(row) = self.selection {
            let first = (row + 1).saturating_sub(area.rows.max(1));
            self.first_row = self.first_row.clamp(first, row).min(area.last_start);
        }
    }

    fn scroll<C>(&mut self, menus: &[MenuView<'_, C>], width: usize, height: usize, delta: isize) {
        let area = Self::dropdown(menus, self.open.unwrap(), width, height);
        let first = self
            .first_row
            .saturating_add_signed(delta)
            .min(area.last_start);
        if first != self.first_row {
            self.first_row = first;
            self.selection = None;
        }
    }

    fn first_enabled<C>(items: &[Item<'_, C>], enabled: &impl Fn(&C) -> bool) -> Option<usize> {
        items.iter().position(|item| item.enabled(enabled))
    }

    fn step_enabled<C>(
        items: &[Item<'_, C>],
        current: Option<usize>,
        delta: isize,
        enabled: &impl Fn(&C) -> bool,
    ) -> Option<usize> {
        let count = items.len();
        if count == 0 {
            return None;
        }
        let start = match current {
            Some(row) => (row as isize + delta).rem_euclid(count as isize) as usize,
            None if delta < 0 => count - 1,
            None => 0,
        };
        for offset in 0..count {
            let row =
                (start as isize + delta * offset as isize).rem_euclid(count as isize) as usize;
            if items[row].enabled(enabled) {
                return Some(row);
            }
        }
        None
    }

    #[allow(dead_code)] // Clients with disabled items use event_with_items.
    pub(crate) fn event<C: Copy>(
        &mut self,
        menus: &[MenuView<'_, C>],
        size: (usize, usize),
        operation: u64,
        a: u64,
        b: u64,
    ) -> Input<C> {
        self.event_with_items(menus, size, operation, a, b, |_| true)
    }

    pub(crate) fn event_with_items<C: Copy>(
        &mut self,
        menus: &[MenuView<'_, C>],
        (width, height): (usize, usize),
        operation: u64,
        a: u64,
        b: u64,
        enabled: impl Fn(&C) -> bool,
    ) -> Input<C> {
        if self.about {
            match operation {
                WINDOW_CLOSE | WINDOW_MENU_DISMISS => self.about = false,
                WINDOW_KEY => {
                    if self.update_modifier(a, b) {
                        return Input::Pass;
                    }
                    // The key which opened About can be released while
                    // the overlay owns input. Retire its menu capture here.
                    if b == 0 {
                        self.track_suppressed_key(a, b);
                    } else if b == 1 && matches!(a, 1 | 28 | 57 | 96) {
                        self.about = false;
                        self.consumed[a as usize / 8] |= 1 << (a % 8);
                    }
                }
                WINDOW_BUTTON if b as u32 == u32::from(BTN_LEFT) => {
                    let ok = point(a).is_some_and(|p| about::Layout::new(width, height).hit(p));
                    if b >> 32 == 1 {
                        self.pointer = ok.then_some(Click::Header);
                    } else if self.pointer.take().is_some() && ok {
                        self.about = false;
                    }
                }
                WINDOW_BUTTON | WINDOW_MOTION | WINDOW_WHEEL => {}
                WINDOW_RESET => {
                    *self = Self::new();
                    self.about = true;
                    return Input::Pass;
                }
                _ => return Input::Pass,
            }
            return Input::Consumed;
        }
        match operation {
            WINDOW_CONFIGURE if let Some(index) = self.open => {
                self.reveal_selection(&Self::dropdown(menus, index, a as usize, b as usize));
                // A release belongs to its original gesture even if rows moved.
                self.pointer = self.pointer.map(|_| Click::Outside);
                Input::Pass
            }
            WINDOW_RESET => {
                *self = Self::new();
                Input::Pass
            }
            WINDOW_CLOSE => {
                self.close();
                Input::Pass
            }
            WINDOW_MENU_DISMISS => {
                self.close();
                self.pointer = None;
                Input::Consumed
            }
            WINDOW_KEY => {
                let input = self.key(menus, a, b, &enabled);
                if let Some(index) = self.open {
                    self.reveal_selection(&Self::dropdown(menus, index, width, height));
                }
                input
            }
            WINDOW_MOTION if self.open.is_some() => {
                if let Some((x, y)) = point(a)
                    && !self.at_submenu_origin(Some((x, y)))
                {
                    match self.target(menus, width, height, x, y) {
                        Click::Item(index, row) => {
                            self.hover(menus, (index, row), (x, y), &enabled);
                        }
                        Click::Outside if y < BAR_HEIGHT => {
                            if let Some(index) = Self::header(menus, width, x)
                                && self.open != Some(index)
                            {
                                self.show(index, None);
                            }
                        }
                        _ => self.selection = None,
                    }
                }
                Input::Consumed
            }
            WINDOW_BUTTON if b as u32 == u32::from(BTN_LEFT) => {
                self.button(menus, (width, height), point(a), b >> 32 == 1, &enabled)
            }
            WINDOW_BUTTON
                if (u32::from(BTN_LEFT) + 1..=u32::from(BTN_LEFT) + 2).contains(&(b as u32)) =>
            {
                let bit = 1 << (b as u32 - u32::from(BTN_LEFT));
                if b >> 32 == 1 && self.open.is_some() {
                    self.other_buttons |= bit;
                    self.close();
                    Input::Consumed
                } else if b >> 32 == 0 && self.other_buttons & bit != 0 {
                    self.other_buttons &= !bit;
                    Input::Consumed
                } else {
                    Input::Pass
                }
            }
            WINDOW_WHEEL if self.open.is_some() => {
                if b as u32 == u32::from(REL_WHEEL) {
                    self.scroll(menus, width, height, -(b as i64 >> 32) as isize);
                }
                Input::Consumed
            }
            _ => Input::Pass,
        }
    }

    fn at_submenu_origin(&mut self, position: Option<(usize, usize)>) -> bool {
        if position.is_some() && position == self.submenu_origin {
            return true;
        }
        self.submenu_origin = None;
        false
    }

    fn button<C: Copy>(
        &mut self,
        menus: &[MenuView<'_, C>],
        (width, height): (usize, usize),
        position: Option<(usize, usize)>,
        down: bool,
        enabled: &impl Fn(&C) -> bool,
    ) -> Input<C> {
        if self.at_submenu_origin(position) {
            self.pointer = down.then_some(Click::Header);
            return Input::Consumed;
        }
        let target = position.map_or(Click::Outside, |(x, y)| {
            self.target(menus, width, height, x, y)
        });
        if down {
            if let Click::Item(index, row) = target {
                if menus[index].items[row].enabled(enabled) {
                    self.hover(menus, (index, row), position.unwrap(), enabled);
                    self.pointer = Some(if Self::child(menus, index, row).is_some() {
                        Click::Header
                    } else {
                        target
                    });
                } else {
                    self.selection = None;
                    self.pointer = Some(Click::Header);
                }
            } else if matches!(target, Click::Scroll(..)) {
                self.pointer = Some(target);
            } else if let Some(index) = position
                .filter(|&(_, y)| y < BAR_HEIGHT)
                .and_then(|(x, _)| Self::header(menus, width, x))
            {
                if self.open == Some(index) {
                    self.close();
                } else {
                    self.show(index, None);
                }
                self.pointer = Some(Click::Header);
            } else if self.open.is_some() || position.is_some_and(|(_, y)| y < BAR_HEIGHT) {
                self.close();
                self.pointer = Some(Click::Outside);
            } else {
                return Input::Pass;
            }
            return Input::Consumed;
        }
        match self.pointer.take() {
            Some(Click::Item(menu, pressed)) if target == Click::Item(menu, pressed) => {
                let action = menus[menu].items[pressed].action;
                if action.as_ref().is_none_or(enabled) {
                    self.activate(action)
                } else {
                    self.selection = None;
                    Input::Consumed
                }
            }
            Some(Click::Scroll(menu, direction)) if target == Click::Scroll(menu, direction) => {
                if self.open != Some(menu) {
                    self.show(menu, None);
                }
                self.scroll(menus, width, height, isize::from(direction));
                Input::Consumed
            }
            Some(_) => Input::Consumed,
            None if self.open.is_some() => Input::Consumed,
            None => Input::Pass,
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
            125 => 64,
            126 => 128,
            _ => 0,
        };
        if modifier != 0 {
            if value == 0 {
                self.modifiers &= !modifier;
            } else {
                self.modifiers |= modifier;
            }
        }
        modifier != 0
    }

    /// Retire key state when a client temporarily suppresses command input.
    #[allow(dead_code)] // Used by games during asynchronous turns and dialogs.
    pub(crate) fn track_suppressed_key(&mut self, code: u64, value: u64) {
        if !self.update_modifier(code, value)
            && value == 0
            && let Some(seen) = self.consumed.get_mut((code / 8) as usize)
        {
            *seen &= !(1 << (code % 8));
        }
    }

    fn key<C: Copy>(
        &mut self,
        menus: &[MenuView<'_, C>],
        code: u64,
        value: u64,
        enabled: &impl Fn(&C) -> bool,
    ) -> Input<C> {
        if self.update_modifier(code, value) {
            return Input::Pass;
        }
        let index = (code / 8) as usize;
        let Some(&seen) = self.consumed.get(index) else {
            return Input::Pass;
        };
        let bit = 1 << (code % 8);
        if value == 0 {
            self.consumed[index] &= !bit;
            return if seen & bit != 0 {
                Input::Consumed
            } else {
                Input::Pass
            };
        }
        let shift = self.modifiers & 3 != 0;
        let modifier = match self.modifiers & !3 {
            4 | 8 | 12 => Some(Modifier::Ctrl),
            16 | 32 | 48 => Some(Modifier::Alt),
            _ => None,
        };
        let mut result = Input::Pass;
        if value == 1
            && let Some(modifier) = modifier
            && let Some(item) = menus.iter().flat_map(|menu| menu.items).find(|item| {
                item.shortcut
                    .is_some_and(|key| key.chord == Some((modifier, code, shift)))
            })
        {
            if item.enabled(enabled) {
                result = self.activate(item.action);
            } else {
                result = Input::Consumed;
            }
        }
        if matches!(result, Input::Pass) {
            if value == 1
                && modifier == Some(Modifier::Alt)
                && let Some(mnemonic) = printable(code, false, false)
                && let Some(index) = menus[..Self::roots(menus)]
                    .iter()
                    .position(|menu| menu.mnemonic == mnemonic)
            {
                self.show(index, Self::first_enabled(menus[index].items, enabled));
                result = Input::Consumed;
            }
            if matches!(result, Input::Pass)
                && let Some(index) = self.open
            {
                let items = menus[index].items;
                match (code, value) {
                    (1, 1) | (105, _) if menus[index].parent.is_some() => {
                        let (parent, row) = menus[index].parent.unwrap();
                        self.show(parent, Some(row));
                    }
                    (106, _) | (28 | 96, 1)
                        if let Some(row) = self.selection
                            && let Some(child) = Self::child(menus, index, row)
                            && items[row].enabled(enabled) =>
                    {
                        self.show(child, Self::first_enabled(menus[child].items, enabled));
                    }
                    (1, 1) => self.close(),
                    (105, _) => {
                        let next = (index + Self::roots(menus) - 1) % Self::roots(menus);
                        self.show(next, Self::first_enabled(menus[next].items, enabled));
                    }
                    (106, _) => {
                        let root = Self::path(menus, index).last().unwrap().0;
                        let next = (root + 1) % Self::roots(menus);
                        self.show(next, Self::first_enabled(menus[next].items, enabled));
                    }
                    (103, _) => {
                        self.selection = Self::step_enabled(items, self.selection, -1, enabled);
                    }
                    (108, _) => {
                        self.selection = Self::step_enabled(items, self.selection, 1, enabled);
                    }
                    (28 | 96, 1) => {
                        if let Some(row) = self.selection
                            && items[row].enabled(enabled)
                        {
                            result = self.activate(items[row].action);
                        }
                    }
                    _ => {}
                }
                if matches!(result, Input::Pass) {
                    result = Input::Consumed;
                }
            }
        }
        if !matches!(result, Input::Pass) {
            self.consumed[index] |= bit;
        } else if seen & bit != 0 {
            result = Input::Consumed;
        }
        result
    }

    #[allow(dead_code)] // Clients with disabled items use paint_with_items.
    pub(crate) fn paint<C>(
        &self,
        menus: &[MenuView<'_, C>],
        pixels: &mut [u32],
        width: usize,
        height: usize,
        font: &mut Font,
    ) -> Result<()> {
        self.paint_with_items(menus, pixels, width, height, font, |_| true)
    }

    pub(crate) fn paint_with_items<C>(
        &self,
        menus: &[MenuView<'_, C>],
        pixels: &mut [u32],
        width: usize,
        height: usize,
        font: &mut Font,
        enabled: impl Fn(&C) -> bool,
    ) -> Result<()> {
        self.paint_marked(menus, pixels, (width, height), font, enabled, |_| {
            Mark::None
        })
    }

    pub(crate) fn paint_marked<C>(
        &self,
        menus: &[MenuView<'_, C>],
        pixels: &mut [u32],
        (width, height): (usize, usize),
        font: &mut Font,
        enabled: impl Fn(&C) -> bool,
        mark: impl Fn(&C) -> Mark,
    ) -> Result<()> {
        gradient(
            pixels,
            width,
            (0, 0, width, BAR_HEIGHT),
            chrome::INACTIVE,
            false,
        );
        fill(pixels, width, (0, BAR_HEIGHT - 1, width, 1), BORDER);
        for (index, (menu, (left, size))) in
            menus.iter().zip(Self::headers(menus, width)).enumerate()
        {
            let pad = if size < Self::header_width(menu.label) {
                2
            } else {
                8
            };
            let (px, _) = fit_text(font, size.saturating_sub(2 * pad), menu.label, None)?;
            if self
                .open
                .is_some_and(|leaf| Self::path(menus, leaf).any(|(i, _)| i == index))
            {
                gradient(
                    pixels,
                    width,
                    (left, 0, size, BAR_HEIGHT - 1),
                    chrome::ACTIVE,
                    true,
                );
            }
            let mut surface = Surface::new(pixels, width, height, width)?;
            surface.draw_line(font, px, ((left + pad) as i64, 17), menu.label, INK)?;
            let mut position = left + pad;
            for ch in menu.label.chars() {
                let length = ((font.advance(px, ch)?.max(0) as usize + 32) / 64).max(1);
                if ch.is_ascii() && ch.to_ascii_lowercase() as u8 == menu.mnemonic {
                    fill(pixels, width, (position, 18, length, 1), INK);
                    break;
                }
                position += length;
            }
        }
        if self.about {
            return about::draw(
                pixels,
                (width, height),
                font,
                menus[0].label,
                menus[0].about.unwrap_or(AboutInfo::DEFAULT),
                self.pointer == Some(Click::Header),
            );
        }
        let mut result = Ok(());
        self.cascade(menus, width, height, |index, area, first, selection| {
            if result.is_err() {
                return;
            }
            result = (|| {
                let left = area.left;
                fill(
                    pixels,
                    width,
                    (left, area.top, area.width, area.rows * ROW_HEIGHT + 1),
                    BORDER,
                );

                let size = area.item_width();
                for (offset, item) in menus[index].items[first..first + area.rows]
                    .iter()
                    .enumerate()
                {
                    let enabled = item.enabled(&enabled);
                    let ink = if enabled { INK } else { 0x00767a82 };
                    let y = area.top + offset * ROW_HEIGHT;
                    fill(
                        pixels,
                        width,
                        (left + 1, y, size.saturating_sub(2), ROW_HEIGHT),
                        if enabled && selection == Some(first + offset) {
                            SELECT
                        } else {
                            FACE
                        },
                    );
                    let child = Self::child(menus, index, first + offset).is_some();
                    let marked = item.action.as_ref().map_or(Mark::None, &mark);
                    let gutter = if size >= 40 { 16 } else { 0 };
                    if gutter > 0 {
                        match marked {
                            Mark::None => crate::desktop::menu_icon::draw(
                                item.icon,
                                enabled,
                                |x, dy, w, h, c| {
                                    fill(pixels, width, (left + 4 + x, y + 5 + dy, w, h), c)
                                },
                            ),
                            Mark::Check(true) => {
                                for i in 0..4 {
                                    fill(pixels, width, (left + 4 + i, y + 12 + i, 2, 2), ink);
                                }
                                for i in 0..8 {
                                    fill(pixels, width, (left + 7 + i, y + 15 - i, 2, 2), ink);
                                }
                            }
                            Mark::Radio(true) => {
                                for i in 0..7 {
                                    let half = [1, 2, 3, 3, 3, 2, 1][i];
                                    fill(
                                        pixels,
                                        width,
                                        (left + 10 - half, y + 9 + i, 2 * half + 1, 1),
                                        ink,
                                    );
                                }
                            }
                            _ => {}
                        }
                    }
                    if child && size >= 16 {
                        for i in 0..5 {
                            fill(
                                pixels,
                                width,
                                (left + size - 11 + i, y + 8 + i, 1, 9 - 2 * i),
                                ink,
                            );
                        }
                    }
                    let shortcut = item.shortcut.map(|key| key.label);
                    let pad = if size
                        < 24 + 9 * (item.label.chars().count() + shortcut.map_or(0, str::len))
                    {
                        3
                    } else {
                        9
                    };
                    let (px, shortcut_width) = fit_text(
                        font,
                        size.saturating_sub(2 * pad + gutter + if child { 14 } else { 0 }),
                        item.label,
                        shortcut,
                    )?;
                    let mut surface = Surface::new(pixels, width, height, width)?;
                    surface.draw_line(
                        font,
                        px,
                        ((left + pad + gutter) as i64, (y + 17) as i64),
                        item.label,
                        ink,
                    )?;
                    if let Some(key) = shortcut {
                        let right = size.saturating_sub(shortcut_width + pad);
                        surface.draw_line(
                            font,
                            px,
                            ((left + right) as i64, (y + 17) as i64),
                            key,
                            ink,
                        )?;
                    }
                }
                if area.last_start != 0 && area.rows != 0 {
                    let x = left + size;
                    let mid = area.scroll_split();
                    for (top, bottom, down, enabled) in [
                        (area.top, mid, false, first > 0),
                        (mid, area.bottom(), true, first < area.last_start),
                    ] {
                        let w = area.width - size;
                        fill(
                            pixels,
                            width,
                            (x + 1, top, w.saturating_sub(2), bottom - top - 1),
                            FACE,
                        );
                        let center = x + w / 2;
                        let y = (top + bottom) / 2 - 2;
                        for step in 0..5 {
                            let half = if down { 4 - step } else { step };
                            fill(
                                pixels,
                                width,
                                (center.saturating_sub(half), y + step, 2 * half + 1, 1),
                                if enabled { INK } else { BORDER },
                            );
                        }
                    }
                }
                Ok(())
            })();
        });
        result
    }
}

fn gradient(
    pixels: &mut [u32],
    width: usize,
    (x, y, w, h): (usize, usize, usize, usize),
    (top, base): (u32, u32),
    round: bool,
) {
    let span = h.saturating_sub(1).max(1);
    for dy in 0..h {
        let channel = |shift| {
            let a = ((top >> shift) & 255u32) as usize;
            let b = ((base >> shift) & 255u32) as usize;
            (((a * (span - dy) + b * dy) / span) as u32) << shift
        };
        let inset = if round {
            match dy.min(h - 1 - dy) {
                0 => 3,
                1 => 1,
                _ => 0,
            }
        } else {
            0
        };
        fill(
            pixels,
            width,
            (x + inset, y + dy, w.saturating_sub(2 * inset), 1),
            channel(0) | channel(8) | channel(16),
        );
    }
}

fn fit_text(
    font: &mut Font,
    width: usize,
    label: &str,
    shortcut: Option<&str>,
) -> Result<(u32, usize)> {
    for px in (1..=FONT_SIZE).rev() {
        let label_width = (font.measure(px, label)?.max(0) as usize).div_ceil(64);
        let shortcut_width = if let Some(key) = shortcut {
            (font.measure(px, key)?.max(0) as usize).div_ceil(64)
        } else {
            0
        };
        let gap = if shortcut.is_some() { 4 } else { 0 };
        if label_width + shortcut_width + gap <= width || px == 1 {
            return Ok((px, shortcut_width));
        }
    }
    unreachable!()
}

pub(crate) fn point(packed: u64) -> Option<(usize, usize)> {
    let x = packed as u32 as i32;
    let y = (packed >> 32) as i32;
    Some((usize::try_from(x).ok()?, usize::try_from(y).ok()?))
}

/// Translate a client pointer position into the viewport under the bar.
#[allow(dead_code)] // Clients without a document use surface coordinates.
pub(crate) fn document_position(operation: u64, packed: u64) -> u64 {
    if matches!(operation, WINDOW_BUTTON | WINDOW_MOTION | WINDOW_WHEEL) {
        let y = ((packed >> 32) as i32).saturating_sub(BAR_HEIGHT as i32);
        u64::from(packed as u32) | (u64::from(y as u32) << 32)
    } else {
        packed
    }
}

pub(crate) fn fill(
    pixels: &mut [u32],
    width: usize,
    rect: (usize, usize, usize, usize),
    color: u32,
) {
    let (x, y, w, h) = rect;
    if width == 0 || x >= width {
        return;
    }
    let end_x = x.saturating_add(w).min(width);
    let end_y = y.saturating_add(h).min(pixels.len() / width);
    for row in y..end_y {
        pixels[row * width + x..row * width + end_x].fill(color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MENUS: &[Menu<u8>] = &[
        Menu {
            about: None,
            label: "App",
            parent: None,
            mnemonic: b'a',
            items: &[Item {
                icon: crate::app_menu::MenuIcon::Exit,
                label: "Exit",
                action: Some(1),
                shortcut: Some(Shortcut::WINDOW_CLOSE),
            }],
        },
        Menu {
            about: None,
            label: "File",
            parent: None,
            mnemonic: b'f',
            items: &[
                Item {
                    icon: crate::app_menu::MenuIcon::New,
                    label: "New",
                    action: Some(2),
                    shortcut: Some(Shortcut::ctrl(49, false, "Ctrl+N")),
                },
                Item {
                    icon: crate::app_menu::MenuIcon::Save,
                    label: "Save",
                    action: Some(3),
                    shortcut: None,
                },
            ],
        },
    ];

    fn pointer(x: u32, y: u32) -> u64 {
        u64::from(x) | u64::from(y) << 32
    }

    #[test]
    fn application_about_is_modal_and_plain_menus_can_opt_out() {
        const APP: &[Menu<u8>] = &[application!("Example", AboutInfo::DEFAULT, 4)];
        let mut bar = MenuBar::new();
        let size = (400, 240);
        bar.event(APP, size, WINDOW_KEY, 56, 1);
        bar.event(APP, size, WINDOW_KEY, 30, 1);
        bar.event(APP, size, WINDOW_KEY, 56, 0);
        assert!(matches!(
            bar.event(APP, size, WINDOW_KEY, 28, 1),
            Input::Consumed
        ));
        assert!(bar.about);
        bar.event(APP, size, WINDOW_KEY, 28, 0);
        assert!(matches!(
            bar.event(APP, size, WINDOW_CLOSE, 0, 0),
            Input::Consumed
        ));
        assert!(!bar.is_open());
        assert!(matches!(
            bar.event(APP, size, WINDOW_KEY, 28, 1),
            Input::Pass
        ));
        bar.event(APP, size, WINDOW_KEY, 28, 0);
        for (x, y) in [(12, 10), (32, 36), (331, 183)] {
            for down in [1u64, 0] {
                bar.event(
                    APP,
                    size,
                    WINDOW_BUTTON,
                    pointer(x, y),
                    u64::from(BTN_LEFT) | (down << 32),
                );
            }
            assert_eq!(bar.about, y == 36);
        }
        assert!(MENUS[0].items.iter().all(|item| item.action.is_some()));
    }

    #[test]
    fn nested_pointer_keyboard_and_closed_shortcuts() {
        const TREE: &[Menu<u8>] = &[
            Menu {
                about: None,
                label: "View",
                mnemonic: b'v',
                parent: None,
                items: &[Item {
                    icon: crate::app_menu::MenuIcon::Generic,
                    label: "Color",
                    action: Some(0),
                    shortcut: None,
                }],
            },
            Menu {
                about: None,
                label: "Color",
                mnemonic: 0,
                parent: Some((0, 0)),
                items: &[Item {
                    icon: crate::app_menu::MenuIcon::Generic,
                    label: "Tone",
                    action: Some(1),
                    shortcut: None,
                }],
            },
            Menu {
                about: None,
                label: "Tone",
                mnemonic: 0,
                parent: Some((1, 0)),
                items: &[Item {
                    icon: crate::app_menu::MenuIcon::Generic,
                    label: "Dark",
                    action: Some(2),
                    shortcut: Some(Shortcut::ctrl(32, false, "Ctrl+D")),
                }],
            },
        ];
        let mut bar = MenuBar::new();
        let size = (540, 150);
        for (key, expected) in [
            (56, None),
            (47, Some(0)),
            (106, Some(1)),
            (106, Some(2)),
            (105, Some(1)),
            (1, Some(0)),
            (1, None),
        ] {
            bar.event(TREE, size, WINDOW_KEY, key, 1);
            bar.event(TREE, size, WINDOW_KEY, key, 0);
            if key == 56 {
                bar.event(TREE, size, WINDOW_KEY, key, 1);
            }
            if key == 47 {
                bar.event(TREE, size, WINDOW_KEY, 56, 0);
            }
            assert_eq!(bar.open, expected);
        }
        bar.event(TREE, size, WINDOW_KEY, 29, 1);
        assert!(matches!(
            bar.event(TREE, size, WINDOW_KEY, 32, 1),
            Input::Action(2)
        ));
        bar.show(0, None);
        for x in [10, 100, 115, 182] {
            bar.event(TREE, size, WINDOW_MOTION, pointer(x, 34), 0);
        }
        assert_eq!(bar.open, Some(2));
        let left = u64::from(BTN_LEFT);
        bar.event(
            TREE,
            size,
            WINDOW_BUTTON,
            pointer(210, 34),
            left | (1 << 32),
        );
        assert!(matches!(
            bar.event(TREE, size, WINDOW_BUTTON, pointer(210, 34), left),
            Input::Action(2)
        ));
        // Both children cover their parent in this surface. Stationary
        // motion and a click remain at the opening level of each cascade.
        let compact = (90, 52);
        for (x, child) in [(44, 1), (46, 2)] {
            if child == 1 {
                bar.show(0, None);
            }
            for _ in 0..2 {
                bar.event(TREE, compact, WINDOW_MOTION, pointer(x, 34), 0);
            }
            assert_eq!(bar.open, Some(child));
            for down in [1u64, 0] {
                assert!(matches!(
                    bar.event(
                        TREE,
                        compact,
                        WINDOW_BUTTON,
                        pointer(x, 34),
                        left | down << 32
                    ),
                    Input::Consumed
                ));
            }
            assert_eq!(bar.open, Some(child));
            assert_eq!(bar.selection, None);
        }
        bar.event(TREE, compact, WINDOW_MOTION, pointer(48, 34), 0);
        bar.event(
            TREE,
            compact,
            WINDOW_BUTTON,
            pointer(48, 34),
            left | 1 << 32,
        );
        assert!(matches!(
            bar.event(TREE, compact, WINDOW_BUTTON, pointer(48, 34), left),
            Input::Action(2)
        ));
        bar.show(2, Some(0));
        for (w, h) in [(90, 52), (90, 24), (500, 110)] {
            bar.cascade(TREE, w, h, |_, area, _, _| {
                assert!(area.left + area.width <= w);
                assert!(area.bottom() <= h);
            });
        }
    }

    #[test]
    fn keyboard_navigation_and_shortcuts_share_the_same_action() {
        let mut menu = MenuBar::new();
        for (code, value) in [(56, 1), (33, 1), (33, 0), (56, 0)] {
            menu.event(MENUS, (400, 200), WINDOW_KEY, code, value);
        }
        assert!(menu.is_open());
        assert!(matches!(
            menu.event(MENUS, (400, 200), WINDOW_KEY, 28, 1),
            Input::Action(2)
        ));
        assert!(matches!(
            menu.event(MENUS, (400, 200), WINDOW_KEY, 28, 2),
            Input::Consumed
        ));
        assert!(matches!(
            menu.event(MENUS, (400, 200), WINDOW_KEY, 28, 0),
            Input::Consumed
        ));
        assert!(!menu.is_open());
        menu.event(MENUS, (400, 200), WINDOW_KEY, 29, 1);
        assert!(matches!(
            menu.event(MENUS, (400, 200), WINDOW_KEY, 49, 1),
            Input::Action(2)
        ));
    }

    #[test]
    fn outside_click_and_focus_reset_end_menu_capture() {
        let mut menu = MenuBar::new();
        let left = u64::from(BTN_LEFT);
        let down = left | 1 << 32;
        menu.event(MENUS, (400, 200), WINDOW_BUTTON, pointer(62, 12), down);
        menu.event(MENUS, (400, 200), WINDOW_BUTTON, pointer(62, 12), left);
        assert!(menu.is_open());
        assert!(matches!(
            menu.event(MENUS, (400, 200), WINDOW_BUTTON, pointer(370, 145), down),
            Input::Consumed
        ));
        assert!(matches!(
            menu.event(MENUS, (400, 200), WINDOW_BUTTON, pointer(370, 145), left),
            Input::Consumed
        ));
        assert!(!menu.is_open());
        menu.event(MENUS, (400, 200), WINDOW_BUTTON, pointer(62, 12), down);
        menu.event(MENUS, (400, 200), WINDOW_RESET, 0, 0);
        assert!(!menu.is_open());
    }

    #[test]
    fn suppressed_keys_update_state_without_dispatching_commands() {
        let mut menu = MenuBar::new();
        menu.event(MENUS, (400, 200), WINDOW_KEY, 29, 1);
        assert!(matches!(
            menu.event(MENUS, (400, 200), WINDOW_KEY, 49, 1),
            Input::Action(2)
        ));
        menu.track_suppressed_key(49, 0);
        menu.track_suppressed_key(29, 0);
        assert!(matches!(
            menu.event(MENUS, (400, 200), WINDOW_KEY, 49, 1),
            Input::Pass
        ));

        menu.track_suppressed_key(56, 1);
        menu.track_suppressed_key(33, 1);
        assert!(!menu.is_open());
        assert!(matches!(
            menu.event(MENUS, (400, 200), WINDOW_KEY, 33, 1),
            Input::Consumed
        ));
        assert!(menu.is_open());
    }

    fn click(menu: &mut MenuBar, size: (usize, usize), x: u32, y: u32) -> Input<u8> {
        let left = u64::from(BTN_LEFT);
        assert!(matches!(
            menu.event(MENUS, size, WINDOW_BUTTON, pointer(x, y), left | 1 << 32),
            Input::Consumed
        ));
        menu.event(MENUS, size, WINDOW_BUTTON, pointer(x, y), left)
    }

    #[test]
    fn compact_menu_scrolls_to_every_row_with_only_left_clicks() {
        for (size, header, item, scroll, prev, next) in [
            ((400, 60), 62, 62, 155, 29, 42),
            ((94, 30), 62, 20, 84, 6, 19),
        ] {
            let mut menu = MenuBar::new();
            assert!(matches!(
                click(&mut menu, size, header, 12),
                Input::Consumed
            ));
            let previous = menu;
            assert!(matches!(
                click(&mut menu, size, scroll, next),
                Input::Consumed
            ));
            assert!(!menu.same_view(&previous));
            assert!(matches!(
                click(&mut menu, size, scroll, next),
                Input::Consumed
            ));
            assert!(matches!(
                click(&mut menu, size, item, next),
                Input::Action(3)
            ));

            click(&mut menu, size, header, 12);
            click(&mut menu, size, scroll, next);
            click(&mut menu, size, scroll, prev);
            assert!(matches!(
                click(&mut menu, size, item, next),
                Input::Action(2)
            ));
        }
    }

    #[test]
    fn keyboard_and_wheel_reveal_rows_and_resize_retires_a_pending_click() {
        let mut menu = MenuBar::new();
        let size = (400, 60);
        for (code, value) in [(56, 1), (33, 1), (33, 0), (56, 0), (108, 1)] {
            menu.event(MENUS, size, WINDOW_KEY, code, value);
        }
        assert_eq!(menu.first_row, 1);
        assert!(matches!(
            menu.event(MENUS, size, WINDOW_KEY, 28, 1),
            Input::Action(3)
        ));

        click(&mut menu, size, 62, 12);
        let wheel = u64::from(REL_WHEEL) | (u64::from(u32::MAX) << 32);
        assert!(matches!(
            menu.event(MENUS, size, WINDOW_WHEEL, pointer(62, 42), wheel),
            Input::Consumed
        ));
        assert_eq!(menu.first_row, 1);

        let left = u64::from(BTN_LEFT);
        menu.event(MENUS, size, WINDOW_BUTTON, pointer(62, 42), left | 1 << 32);
        let expanded = (400, 100);
        assert!(matches!(
            menu.event(MENUS, size, WINDOW_CONFIGURE, 400, 100),
            Input::Pass
        ));
        assert_eq!(menu.first_row, 0);
        assert!(matches!(
            menu.event(MENUS, expanded, WINDOW_BUTTON, pointer(62, 67), left),
            Input::Consumed
        ));
        assert!(menu.is_open());
        assert!(matches!(
            click(&mut menu, expanded, 62, 67),
            Input::Action(3)
        ));
    }

    #[test]
    fn disabled_items_reject_pointer_keyboard_and_shortcut_activation() {
        let mut menu = MenuBar::new();
        let size = (400, 200);
        let enabled = |action: &u8| *action != 2;

        // Disabled Ctrl+N shortcut is consumed without dispatching.
        menu.event_with_items(MENUS, size, WINDOW_KEY, 29, 1, enabled);
        assert!(matches!(
            menu.event_with_items(MENUS, size, WINDOW_KEY, 49, 1, enabled),
            Input::Consumed
        ));
        assert!(matches!(
            menu.event_with_items(MENUS, size, WINDOW_KEY, 49, 0, enabled),
            Input::Consumed
        ));
        menu.event_with_items(MENUS, size, WINDOW_KEY, 29, 0, enabled);

        // Alt+F skips disabled row 0 (New) and selects enabled row 1 (Save).
        for (code, value) in [(56, 1), (33, 1), (33, 0), (56, 0)] {
            menu.event_with_items(MENUS, size, WINDOW_KEY, code, value, enabled);
        }
        assert!(menu.is_open());
        assert_eq!(menu.selection, Some(1));
        assert!(matches!(
            menu.event_with_items(MENUS, size, WINDOW_KEY, 108, 1, enabled),
            Input::Consumed
        ));
        assert_eq!(menu.selection, Some(1));

        // Pointer click on disabled row 0 does not close or dispatch.
        let left = u64::from(BTN_LEFT);
        assert!(matches!(
            menu.event_with_items(
                MENUS,
                size,
                WINDOW_BUTTON,
                pointer(62, 30),
                left | 1 << 32,
                enabled
            ),
            Input::Consumed
        ));
        assert_eq!(menu.selection, None);
        assert!(matches!(
            menu.event_with_items(MENUS, size, WINDOW_BUTTON, pointer(62, 30), left, enabled),
            Input::Consumed
        ));
        assert!(menu.is_open());

        // Enter with no enabled selection (when all items disabled) does not dispatch.
        let none_enabled = |_: &u8| false;
        assert!(matches!(
            menu.event_with_items(MENUS, size, WINDOW_KEY, 28, 1, none_enabled),
            Input::Consumed
        ));
        assert!(menu.is_open());

        // Enter on enabled row 1 dispatches Save.
        menu.event_with_items(MENUS, size, WINDOW_KEY, 108, 1, enabled);
        assert!(matches!(
            menu.event_with_items(MENUS, size, WINDOW_KEY, 28, 1, enabled),
            Input::Action(3)
        ));
        assert!(!menu.is_open());
    }
}
