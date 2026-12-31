//! Layout and input for the Appearance window.
use crate::{
    appearance_settings::{Edit, FIELD_LIMITS, FIELDS, Mode, Options, Text},
    color_picker::{Outcome, Picker},
    desktop::Result,
    desktop_geometry::{Point, Rect},
};

pub const BUTTONS: [&str; 4] = ["Restore tab", "OK", "Cancel", "Apply"];
pub const TABS: [&str; 4] = ["Background", "Launcher", "Fonts", "Desktop"];
const FIELD_KEYS: [usize; 5] = [0, 1, 2, 5, 6];
pub const MODES: [Mode; 3] = [Mode::Stretch, Mode::Center, Mode::Tile];
pub const FONTS: [(&str, &[u8]); 4] = [
    ("Source Sans 3", b"/usr/fonts/SourceSans3-Regular.ttf"),
    ("Inter", b"/usr/fonts/Inter-Regular.ttf"),
    ("Noto Sans", b"/usr/fonts/NotoSans-Regular.ttf"),
    ("Liberation Sans", b"/usr/fonts/LiberationSans-Regular.ttf"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Popup {
    Layout,
    Font,
}

impl Popup {
    pub fn len(self) -> usize {
        match self {
            Self::Layout => MODES.len(),
            Self::Font => FONTS.len(),
        }
    }

    pub fn label(self, index: usize) -> &'static str {
        match self {
            Self::Layout => MODES[index].label(),
            Self::Font => FONTS[index].0,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Control {
    Field(usize),
    Browse(usize),
    Background,
    Color,
    Wallpaper,
    Select(Popup),
    Option(Popup, usize),
    DesktopIcon(usize),
    Button(usize),
    Tab(usize),
    InheritFont(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub width: usize,
    pub height: usize,
}

impl Layout {
    const MARGIN: i32 = 14;

    fn step(self) -> i32 {
        ((self.height as i32 - 150) / 5).clamp(18, 32)
    }

    pub fn fits(self) -> bool {
        self.width >= 310 && self.height >= 244
    }

    fn row(self, n: i32) -> Rect {
        let step = self.step();
        Rect::new(26, 56 + n * step, self.width as i32 - 52, step - 3)
    }

    pub fn tab(self, index: usize) -> Rect {
        let width = (self.width as i32 - 28) / TABS.len() as i32;
        Rect::new(14 + width * index as i32, 10, width - 2, 29)
    }

    pub fn inherit_font(self, index: usize) -> Rect {
        let r = self.row(1 + 2 * index as i32);
        Rect::new(r.right() - 74, r.y, 74, r.h)
    }

    pub fn preview_font(self, index: usize) -> Rect {
        let r = self.row(1 + 2 * index as i32);
        Rect::new(r.x, r.y, r.w - 82, r.h)
    }

    pub fn radio(self, wallpaper: bool) -> Rect {
        let row = self.row(if wallpaper { 1 } else { 0 });
        Rect::new(
            row.x,
            row.y,
            row.w.min(if wallpaper { 150 } else { self.label_width() }),
            row.h,
        )
    }

    pub fn field(self, index: usize) -> Rect {
        let row = self.row([0, 1, 2, 0, 2][index]);
        let label = if index == 2 { 0 } else { self.label_width() };
        let reserved = match index {
            2 if self.desktop_preview().is_some() => 126,
            3 => 27,
            _ => 0,
        };
        let width = row.w - label - reserved - if index == 0 { 0 } else { 78 };
        let left = if index == 2 { 20 } else { label };
        Rect::new(row.x + left, row.y, width - (left - label), row.h)
    }

    pub fn browse(self, index: usize) -> Rect {
        let field = self.field(index);
        let x = field.right() + if index == 3 { 31 } else { 4 };
        Rect::new(x, field.y, 74, field.h)
    }

    fn label_width(self) -> i32 {
        (self.width as i32 / 3).min(152)
    }

    pub fn field_label(self, index: usize) -> Rect {
        let field = self.field(index);
        Rect::new(26, field.y, field.x - 30, field.h)
    }

    pub fn swatch(self) -> Rect {
        let row = self.row(0);
        Rect::new(
            row.x + self.label_width(),
            row.y,
            106.min(row.w - self.label_width()),
            row.h,
        )
    }

    pub fn desktop_preview(self) -> Option<Rect> {
        (self.width >= 500 && self.step() >= 20).then(|| {
            let row = self.row(0);
            Rect::new(row.right() - 108, row.y + 17, 108, 62)
        })
    }

    pub fn bounds(self) -> Rect {
        Rect::new(0, 0, self.width as i32, self.height as i32)
    }

    pub fn selector(self, popup: Popup) -> Rect {
        match popup {
            Popup::Layout => {
                let row = self.row(3);
                Rect::new(
                    row.x + self.label_width(),
                    row.y,
                    (row.w - self.label_width()).min(192),
                    row.h,
                )
            }
            Popup::Font => {
                let field = self.field(3);
                Rect::new(field.right(), field.y, 27, field.h)
            }
        }
    }

    pub fn choice(self, popup: Popup, index: usize) -> Rect {
        let selector = self.selector(popup);
        let (left, top) = match popup {
            Popup::Layout => (selector.x, selector.bottom()),
            Popup::Font => (self.field(3).x, selector.bottom()),
        };
        Rect::new(
            left,
            top + self.step() * index as i32,
            selector.right() - left,
            self.step(),
        )
    }

    pub fn status(self) -> Rect {
        Rect::new(17, self.height as i32 - 53, self.width as i32 - 34, 14)
    }

    pub fn desktop_icon(self, index: usize) -> Rect {
        self.row(index as i32)
    }

    pub fn button(self, index: usize) -> Rect {
        let count = BUTTONS.len() as i32;
        let available = self.width as i32 - 2 * Self::MARGIN;
        let width = ((available - 18) / count).clamp(0, 115);
        let x = self.width as i32 - Self::MARGIN - (count - index as i32) * (width + 6) + 6;
        Rect::new(x, self.height as i32 - 32, width, 25)
    }

    fn hit(self, point: Point, popup: Option<(Popup, usize)>, tab: usize) -> Option<Control> {
        if self.fits() {
            if let Some((popup, _)) = popup {
                for index in 0..popup.len() {
                    if self.choice(popup, index).contains(point) {
                        return Some(Control::Option(popup, index));
                    }
                }
            }
            for i in 0..TABS.len() {
                if self.tab(i).contains(point) {
                    return Some(Control::Tab(i));
                }
            }
            for &index in tab_fields(tab) {
                if index != 0 && self.browse(index).contains(point) {
                    return Some(Control::Browse(index));
                }
                if self.field(index).contains(point) {
                    return Some(Control::Field(index));
                }
            }
            match tab {
                0 => {
                    if self.swatch().contains(point) {
                        return Some(Control::Color);
                    }
                    for (wallpaper, control) in
                        [(false, Control::Background), (true, Control::Wallpaper)]
                    {
                        if self.radio(wallpaper).contains(point) {
                            return Some(control);
                        }
                    }
                    if self.selector(Popup::Layout).contains(point) {
                        return Some(Control::Select(Popup::Layout));
                    }
                }
                2 => {
                    if self.selector(Popup::Font).contains(point) {
                        return Some(Control::Select(Popup::Font));
                    }
                    for i in 0..2 {
                        if self.inherit_font(i).contains(point) {
                            return Some(Control::InheritFont(i));
                        }
                    }
                }
                3 => {
                    for i in 0..4 {
                        if self.desktop_icon(i).contains(point) {
                            return Some(Control::DesktopIcon(i));
                        }
                    }
                }
                _ => {}
            }
        }
        (0..BUTTONS.len())
            .filter(|&i| self.fits() || i == 2)
            .find(|&i| self.button(i).contains(point))
            .map(Control::Button)
    }
}

pub fn tab_fields(tab: usize) -> &'static [usize] {
    [&[2][..], &[0, 1], &[3, 4], &[]][tab]
}

#[derive(Clone, Copy)]
pub enum Action {
    Apply(bool),
    Browse(usize),
    Restore(Option<usize>),
    Close,
}

pub struct Editor {
    pub draft: Options,
    pub focus: Control,
    pub cursor: crate::text_edit::Cursor,
    pub pointers: [crate::text_edit::Pointer; 5],
    pub tab: usize,
    pub edits: [Edit; FIELDS.len()],
    pub status: &'static str,
    pub error: Option<&'static str>,
    pub wallpaper_layout: Mode,
    pub popup: Option<(Popup, usize)>,
    pub picker: Option<Picker>,
    pressed: Option<Control>,
}

impl Editor {
    pub fn new(options: &Options) -> Result<Self> {
        let draft = options.edit()?;
        let mut cursor = crate::text_edit::Cursor::default();
        cursor.place(draft.label.bytes().len(), false);
        let wallpaper_layout = if draft.mode == Mode::Solid {
            Mode::Stretch
        } else {
            draft.mode
        };
        Ok(Self {
            draft,
            focus: Control::Background,
            tab: 0,
            edits: [Edit::Keep; FIELDS.len()],
            cursor,
            pointers: Default::default(),
            status: "",
            error: None,
            wallpaper_layout,
            popup: None,
            picker: None,
            pressed: None,
        })
    }

    pub fn field(&self, index: usize) -> &Text {
        [
            &self.draft.label,
            &self.draft.icon,
            &self.draft.wallpaper,
            &self.draft.ui_font,
            &self.draft.mono_font,
        ][index]
    }

    pub fn set_path(&mut self, index: usize, path: &[u8]) -> Result<()> {
        if path.len() > FIELD_LIMITS[index] {
            return Err(-36);
        }
        core::str::from_utf8(path).map_err(|_| -22)?;
        let field = match index {
            1 => &mut self.draft.icon,
            2 => &mut self.draft.wallpaper,
            3 => &mut self.draft.ui_font,
            4 => &mut self.draft.mono_font,
            _ => return Err(-22),
        };
        field.set(path)?;
        self.edits[FIELD_KEYS[index]] = Edit::Set;
        self.pointers[index].clear();
        self.focus(Control::Field(index));
        self.status = "";
        Ok(())
    }

    fn focus(&mut self, control: Control) {
        self.focus = control;
        if let Control::Field(index) = control {
            self.cursor.place(self.field(index).bytes().len(), false);
        }
    }

    fn activate(&mut self, control: Control) -> Option<Action> {
        let popup = self.popup.take();
        match control {
            Control::Field(_) => self.focus(control),
            Control::Browse(index) => {
                self.focus(control);
                return Some(Action::Browse(index));
            }
            Control::Color => {
                self.focus(control);
                self.picker = Some(Picker::new(self.draft.color()));
            }
            Control::Background | Control::Wallpaper => {
                self.edits[3] = Edit::Set;
                self.draft.mode = if control == Control::Background {
                    Mode::Solid
                } else {
                    self.wallpaper_layout
                };
                self.focus(control);
            }
            Control::Select(kind) => {
                self.focus(control);
                if !popup.is_some_and(|(open, _)| open == kind) {
                    let selected = match kind {
                        Popup::Layout => {
                            MODES.iter().position(|&mode| mode == self.wallpaper_layout)
                        }
                        Popup::Font => FONTS
                            .iter()
                            .position(|&(_, path)| path == self.field(3).bytes()),
                    };
                    self.popup = Some((kind, selected.unwrap_or(0)));
                }
            }
            Control::Option(kind, index) => match kind {
                Popup::Layout => {
                    self.wallpaper_layout = MODES[index];
                    if self.draft.mode != Mode::Solid {
                        self.draft.mode = self.wallpaper_layout;
                        self.edits[3] = Edit::Set;
                    }
                    self.focus(Control::Select(kind));
                }
                Popup::Font => {
                    if self.draft.ui_font.set(FONTS[index].1).is_err() {
                        self.error = Some("Out of memory.");
                    }
                    self.edits[5] = Edit::Set;
                    self.focus(Control::Select(kind));
                }
            },
            Control::DesktopIcon(index) => {
                if index < 3 {
                    self.draft.desktop_icons[index] = !self.draft.desktop_icons[index];
                } else {
                    self.draft.removable_icons = !self.draft.removable_icons;
                }
                self.edits[index + 7] = Edit::Set;
                self.focus(control);
            }
            Control::Tab(index) => self.select_tab(index),
            Control::InheritFont(index) => return Some(Action::Restore(Some(index))),
            Control::Button(0) => return Some(Action::Restore(None)),
            Control::Button(1) => return Some(Action::Apply(true)),
            Control::Button(2) => return Some(Action::Close),
            Control::Button(_) => return Some(Action::Apply(false)),
        }
        None
    }

    fn select_tab(&mut self, index: usize) {
        self.tab = index;
        self.popup = None;
        self.focus(Control::Tab(index));
    }

    pub fn restore(&mut self, inherited: &Options, font: Option<usize>) -> Result<()> {
        match (self.tab, font) {
            (0, None) => {
                self.draft.mode = inherited.mode;
                self.wallpaper_layout = if inherited.mode == Mode::Solid {
                    Mode::Stretch
                } else {
                    inherited.mode
                };
                self.draft.wallpaper.set(inherited.wallpaper.bytes())?;
                self.draft.set_color(inherited.color())?;
                self.edits[2..=4].fill(Edit::Inherit);
            }
            (1, None) => {
                self.draft.label.set(inherited.label())?;
                self.draft.icon.set(inherited.icon.bytes())?;
                self.edits[..=1].fill(Edit::Inherit);
            }
            (2, font) => {
                if font.is_none_or(|index| index == 0) {
                    self.draft.ui_font.set(inherited.ui_font.bytes())?;
                    self.edits[5] = Edit::Inherit;
                }
                if font.is_none_or(|index| index == 1) {
                    self.draft.mono_font.set(inherited.mono_font.bytes())?;
                    self.edits[6] = Edit::Inherit;
                }
            }
            (3, None) => {
                self.draft.desktop_icons = inherited.desktop_icons;
                self.draft.removable_icons = inherited.removable_icons;
                self.edits[7..].fill(Edit::Inherit);
            }
            _ => return Err(-22),
        }
        self.focus(Control::Tab(self.tab));
        self.reset_pointer();
        Ok(())
    }

    fn picker_result(&mut self, result: Outcome) {
        if result == Outcome::Pending {
            return;
        }
        self.picker = None;
        if let Outcome::Accepted(color) = result {
            match self.draft.set_color(color) {
                Ok(()) => self.edits[4] = Edit::Set,
                Err(_) => self.error = Some("Could not set the background color."),
            }
        }
    }

    pub fn reset_pointer(&mut self) {
        self.pressed = None;
        self.popup = None;
        for pointer in &mut self.pointers {
            pointer.cancel();
        }
        if let Some(picker) = &mut self.picker {
            picker.reset_pointer();
        }
    }

    pub fn text_pointer(&mut self, layout: Layout, shift: bool, event: (u64, u64, u64)) -> bool {
        if !layout.fits() || self.picker.is_some() || self.popup.is_some() {
            return false;
        }
        for &index in tab_fields(self.tab) {
            let r = layout.field(index);
            let area = crate::desktop::PixelRect {
                x: r.x as usize,
                y: r.y as usize,
                width: r.w as usize,
                height: r.h as usize,
            };
            let focus = Control::Field(index);
            let mut cursor = self.cursor;
            if self.focus != focus {
                cursor.place(self.field(index).bytes().len(), false);
            }
            if self.pointers[index].event(&mut cursor, area, 6, shift && self.focus == focus, event)
            {
                self.focus = focus;
                self.cursor = cursor;
                self.pressed = None;
                return true;
            }
        }
        false
    }

    pub fn pointer(
        &mut self,
        layout: Layout,
        point: Point,
        down: bool,
        now: u64,
    ) -> Option<Action> {
        if let Some(picker) = &mut self.picker {
            if layout.fits() {
                let result = picker.pointer(layout.bounds(), point, down, now);
                self.picker_result(result);
            }
            return None;
        }
        let hit = layout.hit(point, self.popup, self.tab);
        if down {
            self.pressed = hit;
            return None;
        }
        if let Some(control) = self.pressed.take()
            && hit == Some(control)
        {
            return self.activate(control);
        }
        self.popup = None;
        None
    }

    pub fn key(
        &mut self,
        code: u16,
        shift: bool,
        ctrl: bool,
        alt: bool,
        locks: u64,
    ) -> Option<Action> {
        if let Some(picker) = &mut self.picker {
            if !alt {
                let result = picker.key(code, shift, ctrl, locks);
                self.picker_result(result);
            }
            return None;
        }
        if let Some((popup, index)) = self.popup {
            match code {
                1 => self.popup = None,
                28 => return self.activate(Control::Option(popup, index)),
                103 => self.popup = Some((popup, (index + popup.len() - 1) % popup.len())),
                108 => self.popup = Some((popup, (index + 1) % popup.len())),
                15 => self.popup = None,
                _ => {}
            }
            if code != 15 {
                return None;
            }
        }
        if code == 1 {
            return Some(Action::Close);
        }
        if ctrl && code == 15 {
            self.select_tab((self.tab + if shift { TABS.len() - 1 } else { 1 }) % TABS.len());
        } else if code == 15 {
            let local = match self.tab {
                0 => &[
                    Control::Background,
                    Control::Color,
                    Control::Wallpaper,
                    Control::Field(2),
                    Control::Browse(2),
                    Control::Select(Popup::Layout),
                ][..],
                1 => &[Control::Field(0), Control::Field(1), Control::Browse(1)],
                2 => &[
                    Control::Field(3),
                    Control::Select(Popup::Font),
                    Control::Browse(3),
                    Control::InheritFont(0),
                    Control::Field(4),
                    Control::Browse(4),
                    Control::InheritFont(1),
                ],
                _ => &[
                    Control::DesktopIcon(0),
                    Control::DesktopIcon(1),
                    Control::DesktopIcon(2),
                    Control::DesktopIcon(3),
                ],
            };
            let tab = [Control::Tab(self.tab)];
            let buttons = [
                Control::Button(0),
                Control::Button(1),
                Control::Button(2),
                Control::Button(3),
            ];
            let controls = || tab.iter().chain(local).chain(&buttons).copied();
            let count = controls().count();
            let index = controls().position(|item| item == self.focus).unwrap_or(0);
            self.focus(
                controls()
                    .nth((index + if shift { count - 1 } else { 1 }) % count)
                    .unwrap(),
            );
        } else if matches!(self.focus, Control::Tab(_)) && matches!(code, 105 | 106) {
            self.select_tab((self.tab + if code == 105 { TABS.len() - 1 } else { 1 }) % TABS.len());
        } else if code == 28 || code == 57 && !matches!(self.focus, Control::Field(_)) {
            return if matches!(self.focus, Control::Field(_)) {
                Some(Action::Apply(true))
            } else {
                self.activate(self.focus)
            };
        } else if let Control::Field(index) = self.focus {
            if !alt && self.edit(index, code, shift, ctrl, locks).is_err() {
                self.error = Some("Could not edit field.");
            }
        } else if matches!(code, 103 | 108) && matches!(self.focus, Control::Select(_)) {
            return self.activate(self.focus);
        }
        None
    }

    pub fn text_selection(&self) -> Option<(&[u8], usize)> {
        let Control::Field(index) = self.focus else {
            return None;
        };
        if self.picker.is_some() || self.popup.is_some() {
            return None;
        }
        Some((
            &self.field(index).bytes()[self.cursor.selection()],
            FIELD_LIMITS[index],
        ))
    }

    pub fn text_replace(&mut self, text: &[u8]) -> Result<()> {
        let Control::Field(index) = self.focus else {
            return Ok(());
        };
        crate::text_edit::validate_paste(text)?;
        self.replace(index, self.cursor.selection(), text)
    }

    fn replace(
        &mut self,
        index: usize,
        range: core::ops::Range<usize>,
        bytes: &[u8],
    ) -> Result<()> {
        let field = &mut [
            &mut self.draft.label,
            &mut self.draft.icon,
            &mut self.draft.wallpaper,
            &mut self.draft.ui_font,
            &mut self.draft.mono_font,
        ][index];
        if bytes.len() > FIELD_LIMITS[index].saturating_sub(field.bytes().len() - range.len()) {
            return Err(-36);
        }
        let caret = range.start + bytes.len();
        field.replace(range, bytes)?;
        self.edits[FIELD_KEYS[index]] = Edit::Set;
        self.pointers[index].clear();
        self.cursor.place(caret, false);
        Ok(())
    }

    fn edit(&mut self, index: usize, code: u16, shift: bool, ctrl: bool, locks: u64) -> Result<()> {
        let mut cursor = self.cursor;
        if let Some((range, byte)) = cursor.key(
            self.field(index).bytes(),
            u64::from(code),
            shift,
            ctrl,
            locks,
        ) {
            self.replace(index, range, byte.as_slice())
        } else {
            self.cursor = cursor;
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn center(rect: Rect) -> Point {
        Point {
            x: rect.x + rect.w / 2,
            y: rect.y + rect.h / 2,
        }
    }

    #[test]
    fn fields_and_buttons_fit_in_default_and_compact_sizes() {
        for (width, height) in [(522, 352), (310, 244), (790, 522)] {
            let layout = Layout { width, height };
            assert!(layout.fits());
            for tab in 0..TABS.len() {
                for &index in tab_fields(tab) {
                    assert!(
                        layout.hit(center(layout.field(index)), None, tab)
                            == Some(Control::Field(index))
                    );
                }
            }
            for index in 0..BUTTONS.len() {
                assert!(
                    layout.hit(center(layout.button(index)), None, 0)
                        == Some(Control::Button(index))
                );
            }
        }
    }

    #[test]
    fn layout_selection_works_with_keyboard_and_survives_switching_background_type() {
        let mut editor = Editor::new(&Options::default()).unwrap();
        editor.activate(Control::Select(Popup::Layout));
        editor.key(108, false, false, false, 0);
        editor.key(28, false, false, false, 0);
        assert!(editor.draft.mode == Mode::Solid);
        editor.activate(Control::Wallpaper);
        assert!(editor.draft.mode == Mode::Center);
        editor.activate(Control::Background);
        editor.activate(Control::Wallpaper);
        assert!(editor.draft.mode == Mode::Center);
    }

    #[test]
    fn desktop_tab_removable_volumes_supports_pointer_keyboard_and_restore() {
        for (width, height) in [(522, 352), (310, 244), (790, 522)] {
            let layout = Layout { width, height };
            for i in 0..4 {
                assert!(
                    layout.hit(center(layout.desktop_icon(i)), None, 3)
                        == Some(Control::DesktopIcon(i))
                );
            }
        }
        let mut editor = Editor::new(&Options::default()).unwrap();
        let layout = Layout {
            width: 522,
            height: 352,
        };
        editor.activate(Control::Tab(3));
        assert!(!editor.draft.removable_icons);

        // Pointer toggle
        let point = center(layout.desktop_icon(3));
        assert!(editor.pointer(layout, point, true, 0).is_none());
        assert!(editor.pointer(layout, point, false, 1).is_none());
        assert!(editor.draft.removable_icons);
        assert!(editor.edits[10] == Edit::Set);

        // Keyboard focus cycle and Space toggle
        editor.focus(Control::Tab(3));
        for _ in 0..4 {
            editor.key(15, false, false, false, 0);
        }
        assert!(editor.focus == Control::DesktopIcon(3));
        editor.key(57, false, false, false, 0);
        assert!(!editor.draft.removable_icons);

        // Restore tab resets to inherited settings and marks Inherit
        let mut inherited = Options::default();
        inherited.removable_icons = true;
        editor.restore(&inherited, None).unwrap();
        assert!(editor.draft.removable_icons);
        assert!(editor.edits[10] == Edit::Inherit);
    }
}
