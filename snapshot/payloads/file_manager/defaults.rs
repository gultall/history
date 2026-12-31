//! Persistent account defaults and the window-owned settings dialog.
use super::{
    ICON, Window,
    model::{Key, Order},
};
use crate::thumbnail::{Mode, Policy};
use crate::{
    desktop::{Result, WINDOW_BUTTON, WINDOW_CLOSE, WINDOW_CONFIGURE, WINDOW_KEY, WINDOW_RESET},
    desktop_client::Client,
    file_ui::{
        FACE, INK, Input, MUTED, Paint, PixelRect, contains,
        modal::{self, Dialog},
        point, rect,
    },
};
use gultall_settings::{Personal, Settings, update_overrides};
use gultall_syscall as p;
use gultall_text::Font;
const MODE: &str = "thumbnails";
const LIMIT: &str = "thumbnail_limit_mib";
const CACHE: &str = "thumbnail_cache_mib";

pub(super) const FILE: &[u8] = b"file-manager.jsonc";
const FOLDERS: &str = "folders_first";
const KEY: &str = "sort_key";
const DESC: &str = "descending";
const HIDDEN: &str = "show_hidden_files";
const ICONS: &str = "icon_view";

fn personal(home: &[u8]) -> Personal<'_> {
    Personal {
        home,
        keys: &[HIDDEN, ICONS, FOLDERS, KEY, DESC, MODE, LIMIT, CACHE],
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Defaults {
    pub previews: Policy,
    pub icons: bool,
    pub hidden: bool,
    pub order: Order,
}

impl Defaults {
    pub fn load(home: &[u8]) -> Result<Self> {
        match Settings::load(FILE, Some(personal(home))) {
            Ok(settings) => Self::parse(&settings),
            Err(-2) => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    fn parse(settings: &Settings) -> Result<Self> {
        Ok(Self {
            previews: Policy {
                mode: match settings.string(MODE)? {
                    None | Some(b"local") => Mode::Local,
                    Some(b"always") => Mode::Always,
                    Some(b"never") => Mode::Never,
                    _ => return Err(-22),
                },
                max_mib: match settings.unsigned(LIMIT)? {
                    None => 16,
                    Some(n @ (4 | 16 | 32)) => n as usize,
                    _ => return Err(-22),
                },
                cache_mib: match settings.unsigned(CACHE)? {
                    None => 16,
                    Some(n @ (0 | 4 | 16 | 64)) => n as usize,
                    _ => return Err(-22),
                },
            },
            icons: settings.boolean(ICONS)?.unwrap_or(false),
            hidden: settings.boolean(HIDDEN)?.unwrap_or(false),
            order: Order {
                folders: settings.boolean(FOLDERS)?.unwrap_or(true),
                descending: settings.boolean(DESC)?.unwrap_or(false),
                key: match settings.string(KEY)? {
                    None | Some(b"name") => Key::Name,
                    Some(b"size") => Key::Size,
                    Some(b"date") => Key::Date,
                    _ => return Err(-22),
                },
            },
        })
    }

    fn save(self, home: &[u8], prior: Self) -> Result<()> {
        if self == prior {
            return Ok(());
        }
        update_overrides(FILE, personal(home), |_, edit| {
            for (key, old, new) in [
                (ICONS, prior.icons, self.icons),
                (FOLDERS, prior.order.folders, self.order.folders),
                (DESC, prior.order.descending, self.order.descending),
                (HIDDEN, prior.hidden, self.hidden),
            ] {
                if old != new {
                    edit(key, Some(if new { b"true" } else { b"false" }))?;
                }
            }
            if prior.previews.mode != self.previews.mode {
                edit(
                    MODE,
                    Some(match self.previews.mode {
                        Mode::Always => br#""always""#,
                        Mode::Local => br#""local""#,
                        Mode::Never => br#""never""#,
                    }),
                )?;
            }
            for (key, old, new) in [
                (LIMIT, prior.previews.max_mib, self.previews.max_mib),
                (CACHE, prior.previews.cache_mib, self.previews.cache_mib),
            ] {
                if old != new {
                    edit(
                        key,
                        Some(match new {
                            0 => b"0",
                            4 => b"4",
                            16 => b"16",
                            32 => b"32",
                            64 => b"64",
                            _ => return Err(-22),
                        }),
                    )?;
                }
            }
            if prior.order.key != self.order.key {
                edit(
                    KEY,
                    Some(match self.order.key {
                        Key::Name => br#""name""#,
                        Key::Size => br#""size""#,
                        Key::Date => br#""date""#,
                    }),
                )?;
            }
            Ok(())
        })
    }
}

const CLEAR: PixelRect = rect(22, 250, 336, 32);
struct Preferences {
    value: Defaults,
    thumbnails: bool,
    clear: bool,
    focus: usize,
    pressed: Option<usize>,
    failed: bool,
}
impl Preferences {
    fn areas(&self) -> [PixelRect; 13] {
        if self.thumbnails {
            return [
                rect(22, 56, 106, 32),
                rect(136, 56, 106, 32),
                rect(250, 56, 108, 32),
                rect(22, 126, 106, 32),
                rect(136, 126, 106, 32),
                rect(250, 126, 108, 32),
                rect(22, 196, 78, 32),
                rect(108, 196, 78, 32),
                rect(194, 196, 78, 32),
                rect(280, 196, 78, 32),
                rect(174, 356, 88, 30),
                rect(270, 356, 88, 30),
                rect(22, 356, 140, 30),
            ];
        }
        [
            rect(22, 56, 164, 32),
            rect(194, 56, 164, 32),
            rect(22, 126, 164, 32),
            rect(194, 126, 164, 32),
            rect(22, 170, 336, 26),
            rect(22, 230, 106, 32),
            rect(136, 230, 106, 32),
            rect(250, 230, 108, 32),
            rect(22, 272, 164, 32),
            rect(194, 272, 164, 32),
            rect(174, 356, 88, 30),
            rect(270, 356, 88, 30),
            rect(22, 356, 140, 30),
        ]
    }
    fn choose(&mut self, i: usize) -> Input<()> {
        if i == 13 {
            self.focus = i;
            self.clear = !self.clear;
            return Input::None;
        }
        if i == 12 {
            self.thumbnails = !self.thumbnails;
            self.focus = 0;
            return Input::None;
        }
        self.focus = i;
        if self.thumbnails && i < 10 {
            let policy = &mut self.value.previews;
            match i {
                0..=2 => policy.mode = [Mode::Always, Mode::Local, Mode::Never][i],
                3..=5 => policy.max_mib = [4, 16, 32][i - 3],
                _ => policy.cache_mib = [0, 4, 16, 64][i - 6],
            }
            return Input::None;
        }
        match i {
            0 | 1 => self.value.icons = i == 1,
            2 | 3 => self.value.hidden = i == 3,
            4 => self.value.order.folders = !self.value.order.folders,
            5..=7 => self.value.order.key = [Key::Name, Key::Size, Key::Date][i - 5],
            8 | 9 => self.value.order.descending = i == 9,
            10 => return Input::Choose(()),
            _ => return Input::Cancel,
        }
        Input::None
    }
}
impl Dialog for Preferences {
    type Action = ();
    fn size(&self) -> (usize, usize) {
        (380, 402)
    }
    fn title(&self) -> &[u8] {
        b"File Manager Settings"
    }
    fn icon(&self) -> &'static [u8] {
        ICON
    }
    fn error(&mut self, _: i64) {
        self.failed = true;
    }
    fn take_error(&mut self) -> Option<(&'static str, &'static str)> {
        core::mem::take(&mut self.failed)
            .then_some(("File Manager Settings", "Could not save your defaults."))
    }
    fn draw(&self, paint: &mut Paint<'_>) -> Result<()> {
        paint.fill(rect(0, 0, paint.size.0, paint.size.1), FACE);
        if self.thumbnails {
            let policy = self.value.previews;
            for (y, label) in [
                (24, "Show thumbnails"),
                (94, "Maximum file size (MiB)"),
                (164, "Disk cache size (MiB)"),
                (304, "Changes take effect when you choose OK."),
            ] {
                paint.text(rect(22, y, 340, 24), label, INK)?;
            }
            let labels = [
                "Always",
                "Local only",
                "Never",
                "4",
                "16",
                "32",
                "Off",
                "4",
                "16",
                "64",
                "OK",
                "Cancel",
                "Folders",
            ];
            let selected = [
                policy.mode == Mode::Always,
                policy.mode == Mode::Local,
                policy.mode == Mode::Never,
                policy.max_mib == 4,
                policy.max_mib == 16,
                policy.max_mib == 32,
                policy.cache_mib == 0,
                policy.cache_mib == 4,
                policy.cache_mib == 16,
                policy.cache_mib == 64,
                true,
                false,
                false,
            ];
            for (i, r) in self.areas().into_iter().enumerate() {
                paint.action(r, labels[i], selected[i], self.focus == i, true)?;
            }
            paint.action(
                CLEAR,
                "Clear cached thumbnails on OK",
                self.clear,
                self.focus == 13,
                true,
            )?;
            return Ok(());
        }
        paint.text(rect(22, 24, 340, 24), "Default folder view", INK)?;
        paint.text(rect(22, 94, 340, 24), "Hidden files", INK)?;
        paint.text(
            rect(22, 313, 340, 24),
            "Use View to override defaults in one window.",
            MUTED,
        )?;
        paint.text(
            rect(22, 200, 340, 24),
            "Sort by (Date uses last modification time)",
            INK,
        )?;
        let labels = [
            "List",
            "Icons",
            "Hide",
            "Show",
            "Show folders first",
            "Name",
            "Size",
            "Date",
            "Ascending",
            "Descending",
            "OK",
            "Cancel",
            "Thumbnails",
        ];
        let selected = [
            !self.value.icons,
            self.value.icons,
            !self.value.hidden,
            self.value.hidden,
            self.value.order.folders,
            self.value.order.key == Key::Name,
            self.value.order.key == Key::Size,
            self.value.order.key == Key::Date,
            !self.value.order.descending,
            self.value.order.descending,
            true,
            false,
            false,
        ];
        for (i, r) in self.areas().into_iter().enumerate() {
            if i == 4 {
                crate::checkbox::draw(r.x + 3, r.y + 6, selected[i], |area, tint| {
                    paint.fill(area, tint)
                });
                paint.text(rect(r.x + 23, r.y, r.width - 23, r.height), labels[i], INK)?;
                if self.focus == i {
                    paint.fill(rect(r.x, r.y + r.height - 1, 132, 1), INK);
                }
            } else {
                paint.action(r, labels[i], selected[i], self.focus == i, true)?;
            }
        }
        Ok(())
    }
    fn input(&mut self, _: (usize, usize), op: u64, a: u64, b: u64) -> Input<()> {
        match op {
            WINDOW_CLOSE => return Input::Cancel,
            WINDOW_RESET | WINDOW_CONFIGURE => self.pressed = None,
            WINDOW_KEY if b == 1 => {
                self.pressed = None;
                match a {
                    1 => return Input::Cancel,
                    28 | 96 if self.focus >= 12 => return self.choose(self.focus),
                    28 | 96 if self.focus == 11 => return Input::Cancel,
                    28 | 96 => return Input::Choose(()),
                    57 => return self.choose(self.focus),
                    15 => self.focus = (self.focus + 1) % if self.thumbnails { 14 } else { 13 },
                    103 | 108 if self.thumbnails => {
                        self.focus = if a == 103 {
                            [12, 10, 11, 0, 1, 2, 3, 4, 4, 5, 13, 13, 13, 6]
                        } else {
                            [3, 4, 5, 6, 7, 9, 13, 13, 13, 13, 1, 2, 0, 10]
                        }[self.focus]
                    }
                    103 | 108 if self.focus == 12 => self.focus = 0,
                    103 => self.focus = [10, 11, 0, 1, 2, 4, 4, 4, 5, 7, 8, 9][self.focus],
                    108 => self.focus = [2, 3, 4, 4, 5, 8, 8, 9, 10, 11, 0, 1][self.focus],
                    105 | 106 => return self.choose_pair(a == 106),
                    _ => {}
                }
            }
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) => {
                let hit = point(a).and_then(|(x, y)| {
                    if self.thumbnails && contains(CLEAR, x, y) {
                        Some(13)
                    } else {
                        self.areas().into_iter().position(|r| contains(r, x, y))
                    }
                });
                if b >> 32 == 1 {
                    self.pressed = hit;
                } else if let Some(i) = self.pressed.take()
                    && hit == Some(i)
                {
                    return self.choose(i);
                }
            }
            _ => {}
        }
        Input::None
    }
}
impl Preferences {
    fn choose_pair(&mut self, right: bool) -> Input<()> {
        if self.thumbnails && self.focus < 10 {
            let (min, max) = match self.focus {
                0..=2 => (0, 2),
                3..=5 => (3, 5),
                _ => (6, 9),
            };
            return self.choose(
                self.focus
                    .saturating_add_signed(if right { 1 } else { -1 })
                    .clamp(min, max),
            );
        }
        if self.focus >= 12 {
            return Input::None;
        }
        self.focus = match self.focus {
            4 => return Input::None,
            5..=7 => self
                .focus
                .saturating_add_signed(if right { 1 } else { -1 })
                .clamp(5, 7),
            _ => (self.focus & !1) + usize::from(right),
        };
        if self.focus < 10 {
            self.choose(self.focus)
        } else {
            Input::None
        }
    }
}

pub(super) fn show(client: &Client<Window>, font: &mut Font) -> Result<()> {
    let prior = Defaults::load(&client.state.borrow().home)?;
    let mut dialog = Preferences {
        value: prior,
        thumbnails: false,
        clear: false,
        focus: usize::from(prior.icons),
        pressed: None,
        failed: false,
    };
    modal::run(client, &mut dialog, font, |dialog, ()| {
        let mut window = client.state.borrow_mut();
        dialog.value.save(&window.home, prior)?;
        window.previews.apply(dialog.value.previews);
        if dialog.clear {
            window.previews.clear();
        }
        window.overrides = Defaults::default();
        window.preference_file.retry();
        window.next_devices_poll = 0;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_hidden_preference_does_not_change_initial_view() {
        let settings = Settings::from_jsonc(br#"{"show_hidden_files":true}"#).unwrap();
        let defaults = Defaults::parse(&settings).unwrap();
        assert!(defaults.hidden && !defaults.icons);
        assert!(
            defaults.order.folders && defaults.order.key == Key::Name && !defaults.order.descending
        );
        let json =
            Settings::from_jsonc(br#"{"folders_first":false,"sort_key":"date","descending":true}"#)
                .unwrap();
        let order = Defaults::parse(&json).unwrap().order;
        assert!(!order.folders && order.descending && order.key == Key::Date);
        let mut dialog = Preferences {
            value: defaults,
            clear: false,
            thumbnails: false,
            focus: 0,
            pressed: None,
            failed: false,
        };
        dialog.input(dialog.size(), WINDOW_KEY, 106, 1);
        dialog.input(dialog.size(), WINDOW_KEY, 108, 1);
        dialog.input(dialog.size(), WINDOW_KEY, 105, 1);
        assert!(dialog.value.icons && !dialog.value.hidden);
        assert!(matches!(
            dialog.input(dialog.size(), WINDOW_KEY, 1, 1),
            Input::Cancel
        ));
    }
}
