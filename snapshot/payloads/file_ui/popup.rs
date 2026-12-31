//! The context popup keeps drawing, separators and hit testing in the same
//! visible row order. A short parent window can scroll the available actions.
use super::{
    INK, Input, OUTLINE, OVERLAY, Paint, SELECTED, bevel, contains, document, point, rect, shadow,
};
use crate::{
    desktop::{PixelRect, Result, WINDOW_BUTTON, WINDOW_KEY, WINDOW_MOTION, WINDOW_WHEEL},
    file_actions::{Action, menu},
};
use gultall_syscall as p;

const ROW: usize = 24;
const GAP: usize = 5;
const PAD: usize = 4;

pub(in crate::file_ui) fn folder(paint: &mut Paint<'_>, x: usize, y: usize) {
    paint.fill(rect(x, y, 6, 4), 0xf4cf77);
    paint.fill(rect(x, y + 3, 13, 9), 0xdca544);
    paint.fill(rect(x + 1, y + 4, 11, 7), 0xf1c468);
}

fn artwork(paint: &mut Paint<'_>, action: Action, x: usize, y: usize) {
    use crate::desktop::menu_icon::{MenuIcon, draw};
    use Action::*;
    let mut icon = |kind| {
        draw(kind, true, |dx, dy, w, h, c| {
            paint.fill(rect(x + dx, y + dy, w, h), c)
        })
    };
    match action {
        Open | OpenContaining | RestoreTrash | FolderNew => folder(paint, x, y),
        FolderActions | RunFolder(_) => {
            document(paint, x, y, 1);
        }
        Run | TerminalHere => {
            paint.panel(rect(x, y, 14, 12), 0x0b121c);
            for (dx, dy) in [(3, 3), (4, 4), (5, 5), (4, 6), (3, 7)] {
                paint.fill(rect(x + dx, y + dy, 1, 1), INK);
            }
            paint.fill(rect(x + 7, y + 7, 4, 1), INK);
        }
        ClipboardCopy => icon(MenuIcon::Copy),
        ClipboardCut => icon(MenuIcon::Cut),
        FolderPaste => icon(MenuIcon::Paste),
        Delete | Trash | DeleteTrash => icon(MenuIcon::Trash),
        Properties => icon(MenuIcon::Information),
        Copy | CopyPath => {
            document(paint, x, y, 1);
            document(paint, x + 4, y + 2, 1);
        }
        Move => {
            folder(paint, x, y);
            paint.fill(rect(x + 5, y + 7, 9, 2), INK);
            paint.fill(rect(x + 11, y + 6, 2, 4), INK);
        }
        Rename => {
            for n in 0..9 {
                paint.fill(rect(x + 2 + n, y + 10 - n, 3, 2), 0xf1c468);
            }
            paint.fill(rect(x + 2, y + 11, 2, 2), 0x9dabbc);
        }
        OpenWith => {
            paint.panel(rect(x, y, 14, 12), 0x273e58);
            paint.fill(rect(x + 1, y + 1, 12, 2), 0x6f97c1);
            paint.fill(rect(x + 7, y + 5, 4, 1), INK);
            paint.fill(rect(x + 8, y + 4, 1, 3), INK);
        }
    }
}

fn section(action: Action) -> u8 {
    use Action::*;
    match action {
        Open | Run | OpenWith | TerminalHere | OpenContaining | FolderActions | RunFolder(_) => 0,
        Copy | Move | CopyPath | ClipboardCopy | ClipboardCut => 1,
        Rename | Delete | Trash => 2,
        RestoreTrash | DeleteTrash | FolderNew | FolderPaste => 0,
        Properties => 3,
    }
}

pub(crate) struct Popup {
    origin: (usize, usize),
    kind: u64,
    find: bool,
    runnable: bool,
    folder_actions: usize,
    submenu: bool,
    trash: bool,
    folder: Option<(u64, bool)>,
    selected: usize,
    top: usize,
    pressed: Option<usize>,
}

impl Popup {
    pub fn new(origin: (usize, usize), kind: u64, find: bool) -> Self {
        Self {
            origin,
            kind,
            find,
            runnable: false,
            folder_actions: 0,
            submenu: false,
            trash: false,
            folder: None,
            selected: 0,
            top: 0,
            pressed: None,
        }
    }

    #[allow(dead_code)] // Used by the Trash view in File Manager.
    pub fn trash(origin: (usize, usize)) -> Self {
        Self {
            trash: true,
            ..Self::new(origin, 0, false)
        }
    }

    #[allow(dead_code)] // Only File Manager has a folder background.
    pub fn folder_background(origin: (usize, usize), request: u64) -> Self {
        Self {
            folder: Some((request, false)),
            ..Self::new(origin, 0, false)
        }
    }

    #[allow(dead_code)]
    pub fn allow_folder_paste(&mut self, request: u64) -> bool {
        if self.folder == Some((request, false)) {
            self.folder = Some((request, true));
            true
        } else {
            false
        }
    }

    pub fn for_entry(origin: (usize, usize), path: &[u8], kind: u64, find: bool) -> Self {
        Self {
            runnable: crate::file_actions::runnable(path, kind),
            ..Self::new(origin, kind, find)
        }
    }

    fn actions(&self) -> impl Iterator<Item = Action> + use<> {
        let mut ordinary = menu(self.kind, self.find);
        let first = if self.submenu || self.trash || self.folder.is_some() {
            None
        } else {
            ordinary.next()
        };
        let more = (!self.submenu && self.folder_actions != 0).then_some(Action::FolderActions);
        let count = if self.submenu { self.folder_actions } else { 0 };
        self.trash
            .then_some(Action::RestoreTrash)
            .into_iter()
            .chain(self.trash.then_some(Action::DeleteTrash))
            .chain(self.folder.is_some().then_some(Action::FolderNew))
            .chain(
                self.folder
                    .is_some_and(|(_, paste)| paste)
                    .then_some(Action::FolderPaste),
            )
            .chain(first)
            .chain(self.runnable.then_some(Action::Run))
            .chain(more)
            .chain(
                ordinary.take(if self.submenu || self.trash || self.folder.is_some() {
                    0
                } else {
                    usize::MAX
                }),
            )
            .chain((0..count).map(Action::RunFolder))
    }

    #[allow(dead_code)] // Find uses the ordinary context menu.
    pub fn with_folder_actions(mut self, count: usize) -> Self {
        self.folder_actions = count;
        self
    }

    #[allow(dead_code)] // Find uses the ordinary context menu.
    pub fn submenu(&self, size: (usize, usize)) -> Self {
        let (area, _, _) = self.layout(size);
        let y = self
            .rows(size)
            .find(|(_, action, _, _)| *action == Action::FolderActions)
            .map_or(area.y, |(_, _, row, _)| row.y);
        let right = area.x + area.width;
        let x = if size.0.saturating_sub(right) >= area.width {
            right
        } else {
            area.x.saturating_sub(area.width)
        };
        Self {
            submenu: true,
            ..Self::new((x, y), self.kind, self.find).with_folder_actions(self.folder_actions)
        }
    }

    fn layout(&self, (width, height): (usize, usize)) -> (PixelRect, bool, usize) {
        let mut last = None;
        let mut total = 2 * PAD;
        let mut count = 0;
        for action in self.actions() {
            let group = section(action);
            total += ROW + usize::from(last.is_some_and(|prev| prev != group)) * GAP;
            last = Some(group);
            count += 1;
        }
        let grouped = total <= height;
        let page = if grouped {
            count
        } else {
            ((height.saturating_sub(2 * PAD)) / ROW).max(1)
        };
        let w = width.min(230);
        let h = (if grouped { total } else { 2 * PAD + page * ROW }).min(height);
        let x = self.origin.0.min(width - w);
        let anchor = if self.folder.is_some() {
            (2 * PAD + 2 * ROW).min(height)
        } else {
            h
        };
        let y = self.origin.1.min(height - anchor);
        (rect(x, y, w, h), grouped, page)
    }

    fn rows(
        &self,
        size: (usize, usize),
    ) -> impl Iterator<Item = (usize, Action, PixelRect, bool)> + use<> {
        let (area, grouped, page) = self.layout(size);
        let top = self.top.min(self.actions().count().saturating_sub(page));
        let mut y = area.y + PAD;
        let mut previous = None;
        self.actions()
            .enumerate()
            .skip(top)
            .take(page)
            .map(move |(index, action)| {
                let group = section(action);
                let separator = grouped && previous.is_some_and(|last| last != group);
                if separator {
                    y += GAP;
                }
                previous = Some(group);
                let row = rect(
                    area.x + PAD,
                    y,
                    area.width.saturating_sub(2 * PAD),
                    ROW.min((area.y + area.height).saturating_sub(y + PAD)),
                );
                y += ROW;
                (index, action, row, separator)
            })
    }

    pub fn draw(&self, paint: &mut Paint<'_>) -> Result<()> {
        self.draw_with(paint, |_| None)
    }

    pub fn draw_with<'a>(
        &self,
        paint: &mut Paint<'_>,
        mut label: impl FnMut(usize) -> Option<&'a [u8]>,
    ) -> Result<()> {
        let (area, grouped, page) = self.layout(paint.size);
        shadow(paint, area);
        bevel(paint, area, OUTLINE, OVERLAY, 0x2c3e54);
        for (index, action, row, separator) in self.rows(paint.size) {
            if separator {
                paint.fill(
                    rect(row.x + 5, row.y - 3, row.width.saturating_sub(10), 1),
                    0x4a5b70,
                );
            }
            if index == self.selected {
                bevel(paint, row, 0x386ca9, SELECTED, 0x245996);
            }
            if row.width >= 25 && row.height >= 20 {
                artwork(paint, action, row.x + 7, row.y + 5);
            }
            let shortcut = match action {
                Action::Rename => "F2",
                Action::Trash | Action::DeleteTrash => "Del",
                Action::Delete => "Shift+Del",
                _ => "",
            };
            let key_width = match shortcut {
                "Shift+Del" if row.width >= 215 => 62,
                "F2" | "Del" if row.width >= 160 => 33,
                _ => 0,
            };
            let text = rect(
                row.x + 31,
                row.y,
                row.width.saturating_sub(35 + key_width),
                row.height,
            );
            match action {
                Action::RunFolder(index) => {
                    if let Some(name) = label(index) {
                        paint.path(text, name, INK)?;
                    }
                }
                Action::Open if !self.find && self.kind == p::FS_DIRECTORY_KIND => {
                    paint.text(text, "Open Contents", INK)?;
                }
                _ => paint.text(text, action.label(), INK)?,
            }
            if key_width != 0 {
                paint.text(
                    rect(row.x + row.width - key_width, row.y, key_width, row.height),
                    shortcut,
                    super::MUTED,
                )?;
            }
        }
        if !grouped && self.actions().count() > page && area.width > 7 && area.height > 16 {
            let x = area.x + area.width - 5;
            let y = area.y + area.height - 8;
            for n in 0..3 {
                paint.fill(rect(x + n, y + n, 5 - 2 * n, 1), OUTLINE);
            }
        }
        Ok(())
    }

    fn step(&mut self, size: (usize, usize), amount: isize) {
        let (_, _, page) = self.layout(size);
        self.selected = self
            .selected
            .saturating_add_signed(amount)
            .min(self.actions().count() - 1);
        self.top = self
            .top
            .clamp((self.selected + 1).saturating_sub(page), self.selected);
    }

    pub fn event(&mut self, size: (usize, usize), op: u64, a: u64, b: u64) -> Input<Action> {
        let at_pointer = || {
            let (x, y) = point(a)?;
            self.rows(size)
                .find(|&(_, _, row, _)| contains(row, x, y))
                .map(|(index, ..)| index)
        };
        let mut choose = None;
        match (op, a, b) {
            (WINDOW_KEY, 1, 1) => return Input::Cancel,
            (WINDOW_KEY, 103, 1 | 2) => self.step(size, -1),
            (WINDOW_KEY, 108, 1 | 2) => self.step(size, 1),
            (WINDOW_KEY, 28, 1) => choose = Some(self.selected),
            (WINDOW_KEY, 105, 1) if self.submenu => return Input::Cancel,
            (WINDOW_KEY, 106, 1)
                if self.actions().nth(self.selected) == Some(Action::FolderActions) =>
            {
                choose = Some(self.selected);
            }
            (WINDOW_MOTION, _, _) => {
                if let Some(index) = at_pointer() {
                    self.selected = index;
                }
            }
            (WINDOW_WHEEL, _, _) if b as u32 == u32::from(p::REL_WHEEL) => {
                self.step(size, -((b >> 32) as i32 as isize));
            }
            (WINDOW_BUTTON, _, _) if b as u32 == u32::from(p::BTN_LEFT) => {
                let at = at_pointer();
                if b >> 32 == 1 {
                    self.pressed = at;
                    if let Some(index) = at {
                        self.selected = index;
                    } else if !point(a).is_some_and(|(x, y)| contains(self.layout(size).0, x, y)) {
                        return Input::Cancel;
                    }
                } else if at == self.pressed.take() {
                    choose = at;
                }
            }
            _ => {}
        }
        choose
            .and_then(|at| self.actions().nth(at))
            .map_or(Input::None, Input::Choose)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_background_only_accepts_matching_clipboard_result() {
        let mut menu = Popup::folder_background((110, 395), 3);
        let anchored = menu.layout((704, 424)).0.y;
        assert_eq!(menu.actions().collect::<Vec<_>>(), [Action::FolderNew]);
        assert!(!menu.allow_folder_paste(2));
        assert!(menu.allow_folder_paste(3));
        assert_eq!(
            menu.actions().collect::<Vec<_>>(),
            [Action::FolderNew, Action::FolderPaste]
        );
        assert_eq!(anchored, menu.layout((704, 424)).0.y);
    }

    #[test]
    fn trash_menu_exposes_only_restore_and_permanent_delete() {
        let popup = Popup::trash((8, 10));
        assert!(
            popup
                .actions()
                .eq([Action::RestoreTrash, Action::DeleteTrash])
        );
    }

    #[test]
    fn separators_do_not_select_and_keyboard_reaches_clipped_commands() {
        let mut popup = Popup::new((28, 34), p::FS_FILE_KIND, false);
        let size = (290, 360);
        let (_, _, copy, separator) = popup.rows(size).nth(3).unwrap();
        assert!(separator);
        let gap = (copy.x + 10) as u64 | (((copy.y - 2) as u64) << 32);
        let left = u64::from(p::BTN_LEFT);
        assert!(matches!(
            popup.event(size, WINDOW_BUTTON, gap, left | (1 << 32)),
            Input::None
        ));
        assert!(matches!(
            popup.event(size, WINDOW_BUTTON, gap, left),
            Input::None
        ));

        let compact = (104, 64);
        for _ in 1..popup.actions().count() {
            popup.event(compact, WINDOW_KEY, 108, 1);
        }
        assert!(popup.rows(compact).any(|(index, action, _, _)| {
            index == popup.selected && action == Action::Properties
        }));
        assert!(matches!(
            popup.event(compact, WINDOW_KEY, 28, 1),
            Input::Choose(Action::Properties)
        ));
    }
}
