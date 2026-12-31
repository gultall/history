//! Modal account actions and the shared User Manager visual controls.

use super::{
    Action, BACK, ICON, STRIP, Window,
    buffer::Buffer,
    desktop::{
        self, PixelRect, Result, WINDOW_BUTTON, WINDOW_KEY, WINDOW_LOCK_STATE, WINDOW_RESET,
        WINDOW_WHEEL, WindowTitle,
    },
    desktop_client::Client,
    path_field::Field,
    service::{Id, Service, Snapshot, Tag, User},
    ui_dialogs::{
        self,
        dialog_paint::{BLUE, INK, INSET, Input, MUTED, Paint, contains, point, rect},
        modal::{self, Dialog},
    },
    wire::*,
};
use core::fmt::{self, Write};
use gultall_syscall as p;
use gultall_text::Font;

pub(super) struct Text<const N: usize> {
    bytes: [u8; N],
    used: usize,
}

impl<const N: usize> Text<N> {
    pub fn new() -> Self {
        Self {
            bytes: [0; N],
            used: 0,
        }
    }
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.used]).unwrap()
    }
}

impl<const N: usize> Write for Text<N> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.used + text.len();
        self.bytes
            .get_mut(self.used..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(text.as_bytes());
        self.used = end;
        Ok(())
    }
}

pub(super) fn error_text(error: i64) -> &'static str {
    match error {
        -2 => "The account or tag is no longer available.",
        -5 => "A storage error occurred. Refresh to check the saved state.",
        -12 => "There is insufficient memory.",
        -13 => "The credentials or account permissions were rejected.",
        -16 => "This account is currently in use.",
        -17 => "That name is already reserved.",
        -22 => "Check the name and both password fields.",
        -28 => "There is insufficient space to save this change.",
        -110 => "The account service did not respond. Refresh to check the saved state.",
        -125 => "The operation was canceled.",
        _ => "The account service could not complete the operation.",
    }
}

pub(super) fn home(paint: &mut Paint<'_>, area: PixelRect, user: &User) -> Result<()> {
    if user.has(HOME) {
        paint.chars(
            area,
            "/home/"
                .chars()
                .chain(desktop::path_chars(user.name(), true)),
            INK,
        )
    } else {
        paint.text(area, "Not provisioned", MUTED)
    }
}

pub(super) fn button(
    paint: &mut Paint<'_>,
    r: PixelRect,
    label: &str,
    enabled: bool,
) -> Result<()> {
    paint.action(r, label, label == "OK", false, enabled)
}

// Draw badges and action symbols on the same 256-unit grid as the portrait.
// Average sixteen coverage samples for each destination pixel.
fn artwork(paint: &mut Paint<'_>, x: usize, y: usize, size: usize, kind: usize) {
    for row in 0..size.min(paint.size.1.saturating_sub(y)) {
        for col in 0..size.min(paint.size.0.saturating_sub(x)) {
            let at = (y + row) * paint.size.0 + x + col;
            let background = paint.pixels[at];
            let mut rgb = [0u32; 3];
            for sy in 0..4 {
                for sx in 0..4 {
                    let u = ((col * 8 + sx * 2 + 1) * 32 / size) as i32 - 128;
                    let v = ((row * 8 + sy * 2 + 1) * 32 / size) as i32;
                    let color = sample(u + 128, v, kind).unwrap_or(background);
                    for (i, sum) in rgb.iter_mut().enumerate() {
                        *sum += (color >> (8 * i)) & 255;
                    }
                }
            }
            paint.pixels[at] = (rgb[0] / 16) | ((rgb[1] / 16) << 8) | ((rgb[2] / 16) << 16);
        }
    }
}

fn sample(x: i32, y: i32, kind: usize) -> Option<u32> {
    let circle = |cx: i32, cy: i32| (x - cx).pow(2) + (y - cy).pow(2);
    let color = match kind {
        // Add and retire use different silhouettes as well as different hues.
        0 | 1 if circle(193, 192) <= 61 * 61 => {
            let (u, v) = ((x - 193).abs(), (y - 192).abs());
            if circle(193, 192) > 55 * 55 {
                0xe8f2ff
            } else if (u < 36 && v < 10) || (kind == 0 && u < 10 && v < 36) {
                0xffffff
            } else if kind == 0 {
                if y < 187 { 0x1cb571 } else { 0x008549 }
            } else if y < 187 {
                0xe65357
            } else {
                0xb82a3a
            }
        }
        2 => {
            let ring = circle(173, 79);
            if circle(186, 66) < 21 * 21 {
                return None;
            }
            if ring < 64 * 64 {
                if ring > 54 * 54 {
                    0xbf761c
                } else if x + y < 250 {
                    0xffed92
                } else {
                    0xffbf38
                }
            } else if (28..158).contains(&x) && (x + y - 251).abs() < 23 && y <= 235
                || (31..62).contains(&x) && (205..235).contains(&y)
                || (76..104).contains(&x) && (165..207).contains(&y)
            {
                if x + y < 246 { 0xffe57a } else { 0xe39b22 }
            } else {
                return None;
            }
        }
        3 => {
            if (42..214).contains(&x) && (17..239).contains(&y) && x - y < 154 {
                if !(50..206).contains(&x) || !(25..231).contains(&y) {
                    0x7698be
                } else if x >= 164 && y < 68 {
                    0x8fb2d4
                } else if (72..177).contains(&x) && (85..199).contains(&y) && (y - 85) % 43 < 13 {
                    0x3e668b
                } else {
                    0xe7f3ff
                }
            } else {
                return None;
            }
        }
        5 => {
            if x + y < 110 || x + y > 341 || (x - y).abs() > 120 || x < 25 || y < 25 {
                return None;
            }
            if circle(76, 76) < 18 * 18 {
                return None;
            }
            if x + y > 328 || (x - y).abs() > 109 || x < 34 || y < 34 {
                0x3676ad
            } else if y < x {
                0xaddcff
            } else {
                0x65b3ee
            }
        }
        6 => {
            if !(17..=232).contains(&y) || (x - 128).abs() * 2 > y {
                return None;
            }
            if (x - 128).abs() < 12 && (87..164).contains(&y) || circle(128, 199) < 14 * 14 {
                0x493618
            } else if y > 218 || (x - 128).abs() * 2 > y - 19 {
                0xdd8f16
            } else {
                0xffda57
            }
        }
        _ => {
            let head = circle(128, 66);
            let body = circle(128, 234);
            if head <= 62 * 62 {
                if head > 56 * 56 {
                    0x975a29
                } else if x + y < 188 {
                    0xffdea0
                } else {
                    0xeeb36c
                }
            } else if body < 113 * 113 && y < 246 {
                if body > 106 * 106 || y > 238 {
                    0x164780
                } else if (x - 128).abs() + y < 177 {
                    0xd6eaff
                } else if y < 192 {
                    0x449ded
                } else {
                    0x2474c2
                }
            } else {
                return None;
            }
        }
    };
    Some(color)
}

pub(super) fn symbol(paint: &mut Paint<'_>, x: usize, y: usize, n: usize, kind: usize) {
    if kind == 7 {
        artwork(paint, x + n * 5 / 11, y + n / 6, n * 6 / 11, 4);
        artwork(paint, x, y, n * 3 / 4, 4);
    } else {
        artwork(paint, x, y, n, kind);
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Page {
    New,
    InitialTags,
    Password,
    Retire,
    General,
    Identity,
    PropertiesTags,
    Tags,
}
#[derive(Clone, Copy)]
enum Activate {
    Commit,
    Apply,
    AddTag,
    RemoveTag,
    CreateTag,
    OpenTags,
}

struct Secret {
    bytes: [u8; 128],
    count: usize,
}
impl Secret {
    fn new() -> Self {
        Self {
            bytes: [0; 128],
            count: 0,
        }
    }
    fn as_slice(&self) -> &[u8] {
        &self.bytes[..self.count]
    }
    fn clear(&mut self) {
        crate::secret::erase(&mut self.bytes);
        self.count = 0;
    }
    fn key(&mut self, key: u64, shift: bool, locks: u64) -> Result<()> {
        if key == 14 && self.count != 0 {
            self.count -= 1;
            crate::secret::erase(&mut self.bytes[self.count..self.count + 1]);
        } else if let Some(ch) = desktop::printable_with_locks(key, shift, locks) {
            *self.bytes.get_mut(self.count).ok_or(-22)? = ch;
            self.count += 1;
        }
        Ok(())
    }
}
impl Drop for Secret {
    fn drop(&mut self) {
        self.clear();
    }
}

struct Form {
    page: Page,
    title: WindowTitle,
    user: Option<User>,
    own: bool,
    ask_current: bool,
    snapshot: Snapshot,
    name: Field,
    search: Field,
    current: Secret,
    password: Secret,
    confirm: Secret,
    initial: Buffer<Id>,
    available: Option<Id>,
    assigned: Option<Id>,
    top: usize,
    assigned_top: usize,
    focus: usize,
    modifiers: u8,
    locks: u64,
    force: bool,
    automatic: bool,
    open_tags: bool,
    enrolled: bool,
    error: Option<i64>,
}

impl Form {
    fn new(page: Page, user: Option<User>, account: u32, snapshot: Snapshot) -> Result<Self> {
        let own = user.is_some_and(|user| user.ordinal() == account);
        let title = match page {
            Page::New => WindowTitle::with_prefix("New User", b""),
            Page::Password => WindowTitle::with_prefix("Change Password", b""),
            Page::Retire => WindowTitle::with_prefix("Retire User", b""),
            Page::Tags => WindowTitle::with_prefix("Add Tags", b""),
            _ => WindowTitle::with_suffix(
                user.as_ref().ok_or(-22)?.name(),
                " Properties",
                "Properties",
            ),
        };
        Ok(Self {
            title,
            page,
            user,
            own,
            ask_current: own || account != 1,
            snapshot,
            name: Field::new(user.as_ref().map_or(&[][..], User::full_name))?,
            search: Field::new(b"")?,
            current: Secret::new(),
            password: Secret::new(),
            confirm: Secret::new(),
            initial: Buffer::new(),
            available: None,
            assigned: None,
            top: 0,
            assigned_top: 0,
            focus: if page == Page::Password && !own && account == 1 {
                1
            } else {
                0
            },
            modifiers: 0,
            locks: 0,
            force: false,
            automatic: user.is_some_and(|user| user.has(AUTOMATIC)),
            open_tags: false,
            enrolled: false,
            error: None,
        })
    }

    fn clear_secrets(&mut self) {
        self.current.clear();
        self.password.clear();
        self.confirm.clear();
    }

    fn ready(&self) -> bool {
        self.password.count != 0 && self.password.as_slice() == self.confirm.as_slice()
    }

    fn editable(&self) -> bool {
        self.snapshot.manage
            && self
                .user
                .is_some_and(|user| user.has(ENABLED) && !user.has(ADMIN))
    }

    fn tags(&self) -> bool {
        matches!(self.page, Page::Tags | Page::InitialTags)
    }
    fn properties(&self) -> bool {
        matches!(
            self.page,
            Page::General | Page::Identity | Page::PropertiesTags
        )
    }

    fn matches(&self, tag: &Tag) -> bool {
        let query = &self.search.bytes[..];
        query.is_empty()
            || tag
                .name()
                .windows(query.len())
                .any(|window| window.eq_ignore_ascii_case(query))
    }

    fn is_assigned(&self, tag: Id) -> bool {
        self.user
            .as_ref()
            .map_or(self.initial.contains(&tag), |user| {
                self.snapshot.assigned(user.id(), tag)
            })
    }

    fn update(
        &mut self,
        service: &Service,
        progress: &mut dyn FnMut() -> Result<()>,
    ) -> Result<()> {
        let updated = service.snapshot(progress)?;
        if let Some(user) = self.user {
            self.user = updated
                .users
                .iter()
                .find(|entry| entry.id() == user.id())
                .copied();
        }
        self.snapshot = updated;
        Ok(())
    }

    fn activate(
        &mut self,
        action: Activate,
        service: &Service,
        progress: &mut dyn FnMut() -> Result<()>,
    ) -> Result<bool> {
        self.error = None;
        match action {
            Activate::OpenTags => {
                self.open_tags = true;
                return Ok(true);
            }
            Activate::CreateTag => {
                service.change(4, &self.search.bytes, &[], &[], progress)?;
                self.update(service, progress)?;
                self.available = self
                    .snapshot
                    .tags
                    .iter()
                    .find(|tag| tag.name() == &self.search.bytes[..])
                    .map(Tag::id);
                return Ok(false);
            }
            Activate::AddTag | Activate::RemoveTag => {
                let add = matches!(action, Activate::AddTag);
                let tag = if add { self.available } else { self.assigned }.ok_or(-22)?;
                if let Some(user) = self.user {
                    service.membership(user.id(), tag, add, progress)?;
                    self.update(service, progress)?;
                } else if add {
                    if !self.initial.contains(&tag) {
                        self.initial.reserve_additional(1)?;
                        self.initial.push(tag);
                    }
                } else if let Some(index) = self.initial.iter().position(|id| *id == tag) {
                    self.initial.swap_remove(index);
                }
                if !add {
                    self.assigned = None;
                }
                return Ok(false);
            }
            Activate::Commit | Activate::Apply => {}
        }
        match self.page {
            Page::New => {
                if !self.enrolled {
                    if !self.ready() || self.name.bytes.is_empty() {
                        return Err(-22);
                    }
                    let result = service.change(
                        2,
                        &self.name.bytes,
                        &[],
                        self.password.as_slice(),
                        progress,
                    );
                    self.clear_secrets();
                    result?;
                    self.enrolled = true;
                }
                if !self.initial.is_empty() {
                    let snapshot = service.snapshot(progress)?;
                    let id = snapshot
                        .users
                        .iter()
                        .find(|user| user.name() == &self.name.bytes[..])
                        .ok_or(-2)?
                        .id();
                    while let Some(&tag) = self.initial.last() {
                        service.membership(id, tag, true, progress)?;
                        self.initial.pop();
                    }
                }
            }
            Page::Password => {
                if !self.ready() || self.ask_current && self.current.count == 0 {
                    return Err(-22);
                }
                let user = self.user.as_ref().ok_or(-2)?;
                let (operation, name) = if self.own {
                    (1, &[][..])
                } else {
                    (
                        if self.force {
                            REQUIRE_PASSWORD_CHANGE
                        } else {
                            RESET_PASSWORD
                        },
                        user.name(),
                    )
                };
                let result = service.change(
                    operation,
                    name,
                    self.current.as_slice(),
                    self.password.as_slice(),
                    progress,
                );
                self.clear_secrets();
                result?;
            }
            Page::Retire => {
                service.change(3, self.user.as_ref().ok_or(-2)?.name(), &[], &[], progress)?;
            }
            Page::General | Page::Identity | Page::PropertiesTags if self.editable() => {
                let user = self.user.ok_or(-2)?;
                if self.name.bytes[..] != *user.full_name() {
                    service.change(SET_FULL_NAME, &user.id(), &[], &self.name.bytes, progress)?;
                    self.update(service, progress)?;
                }
                if self.automatic != user.has(AUTOMATIC) {
                    service.automatic(user.name(), self.automatic, progress)?;
                    self.update(service, progress)?;
                }
            }
            _ => {}
        }
        Ok(matches!(action, Activate::Commit))
    }

    fn selected_list(&self, assigned: bool) -> impl Iterator<Item = &Tag> {
        self.snapshot.tags.iter().filter(move |tag| {
            if assigned {
                self.is_assigned(tag.id())
            } else {
                self.matches(tag)
            }
        })
    }

    fn edit_area(&self) -> Option<PixelRect> {
        match self.page {
            Page::New if !self.enrolled => Some(rect(193, 94, 275, 27)),
            Page::Tags | Page::InitialTags => Some(rect(20, 43, 322, 30)),
            Page::General if self.editable() => Some(rect(171, 61, 287, 27)),
            _ => None,
        }
    }

    fn secret(
        &self,
        paint: &mut Paint<'_>,
        y: usize,
        label: &str,
        secret: &Secret,
        focus: usize,
    ) -> Result<()> {
        paint.text(rect(22, y, 165, 27), label, MUTED)?;
        let field = rect(193, y, 275, 27);
        paint.panel(field, if self.focus == focus { 0x203552 } else { INSET });
        paint.chars(
            rect(201, y, 259, 27),
            core::iter::repeat_n('•', secret.count.min(27)),
            INK,
        )
    }

    fn draw_list(
        &self,
        paint: &mut Paint<'_>,
        r: PixelRect,
        top: usize,
        selected: Option<Id>,
        tags: impl Iterator<Item = Tag>,
    ) -> Result<()> {
        paint.panel(r, INSET);
        for (index, tag) in tags
            .skip(top)
            .take(r.height.saturating_sub(2) / 24)
            .enumerate()
        {
            let yy = r.y + 1 + index * 24;
            if Some(tag.id()) == selected {
                paint.fill(rect(r.x + 1, yy, r.width - 2, 24), BLUE);
            }
            symbol(paint, r.x + 10, yy + 4, 16, 5);
            paint.path(rect(r.x + 36, yy, r.width - 42, 24), tag.name(), INK)?;
        }
        Ok(())
    }

    fn prominent(
        &self,
        paint: &mut Paint<'_>,
        title: &str,
        subtitle: &str,
        kind: usize,
    ) -> Result<()> {
        symbol(paint, 23, 16, 45, kind);
        paint.chars_at(rect(80, 12, 388, 30), title.chars(), INK, 21)?;
        paint.text(rect(80, 43, 388, 25), subtitle, MUTED)?;
        paint.fill(rect(16, 78, 455, 1), 0x8396ae);
        Ok(())
    }

    fn footer(&self, paint: &mut Paint<'_>, label: &str, apply: bool) -> Result<()> {
        let height = self.size().1;
        paint.fill(rect(1, height - 45, 488, 44), STRIP);
        let left = if apply { 220 } else { 239 };
        button(
            paint,
            rect(left, height - 37, if apply { 74 } else { 142 }, 30),
            label,
            true,
        )?;
        button(
            paint,
            rect(if apply { 299 } else { 387 }, height - 37, 82, 30),
            "Cancel",
            true,
        )?;
        if apply {
            button(
                paint,
                rect(387, height - 37, 82, 30),
                "Apply",
                self.editable(),
            )?;
        }
        Ok(())
    }

    fn tag_event(&mut self, x: usize, y: usize) -> Input<Activate> {
        if contains(rect(20, 43, 322, 30), x, y) {
            self.focus = 0;
        }
        if (20..342).contains(&x) {
            if (87..207).contains(&y) {
                let selected = self
                    .selected_list(false)
                    .nth(self.top + (y - 87) / 24)
                    .map(Tag::id);
                self.available = selected;
            } else if (242..314).contains(&y) {
                let selected = self
                    .selected_list(true)
                    .nth(self.assigned_top + (y - 242) / 24)
                    .map(Tag::id);
                self.assigned = selected;
            }
        } else if (355..469).contains(&x) {
            match y {
                85..115 if self.available.is_some() => return Input::Choose(Activate::AddTag),
                125..155 if self.assigned.is_some() => return Input::Choose(Activate::RemoveTag),
                165..195 => return self.close_tags(),
                205..235
                    if !self.search.bytes.is_empty()
                        && self.selected_list(false).next().is_none() =>
                {
                    return Input::Choose(Activate::CreateTag);
                }
                _ => {}
            }
        }
        Input::None
    }

    fn close_tags(&mut self) -> Input<Activate> {
        if self.page == Page::InitialTags {
            self.page = Page::New;
            self.focus = 0;
            self.assigned_top = 0;
            self.assigned = None;
            Input::None
        } else {
            Input::Cancel
        }
    }
}

impl Dialog for Form {
    type Action = Activate;
    fn size(&self) -> (usize, usize) {
        (
            490,
            match self.page {
                Page::Retire => 205,
                Page::Password => 334,
                Page::New | Page::InitialTags => 382,
                Page::Tags => 353,
                _ => 344,
            },
        )
    }
    fn title(&self) -> &[u8] {
        self.title.text()
    }
    fn icon(&self) -> &'static [u8] {
        ICON
    }
    fn take_error(&mut self) -> Option<(&'static str, &'static str)> {
        self.error.take().map(|error| {
            (
                "User Manager",
                if self.enrolled {
                    "Account created. Retry to finish assigning tags."
                } else {
                    error_text(error)
                },
            )
        })
    }

    fn error(&mut self, error: i64) {
        self.error = Some(error);
    }

    fn draw(&self, paint: &mut Paint<'_>) -> Result<()> {
        let (w, h) = self.size();
        paint.fill(rect(0, 0, w, h), BACK);
        let mut title = Text::<120>::new();
        let name = self
            .user
            .as_ref()
            .map_or("", |user| core::str::from_utf8(user.name()).unwrap_or(""));
        match self.page {
            Page::New => {
                self.prominent(
                    paint,
                    "Create a new local account",
                    "Enter the account details below.",
                    4,
                )?;
                paint.text(rect(22, 94, 163, 27), "Username", MUTED)?;
                super::text_field::draw(
                    paint,
                    &self.name,
                    rect(193, 94, 275, 27),
                    self.focus == 0 && !self.enrolled,
                )?;
                self.secret(paint, 126, "Password", &self.password, 1)?;
                self.secret(paint, 158, "Confirm password", &self.confirm, 2)?;
                paint.text(rect(22, 193, 125, 25), "Initial tags", INK)?;
                let tags = self.selected_list(true);
                if self.initial.is_empty() {
                    paint.panel(rect(22, 220, 320, 73), INSET);
                    paint.text(rect(31, 224, 300, 24), "No tags assigned", MUTED)?;
                } else {
                    self.draw_list(
                        paint,
                        rect(22, 220, 320, 74),
                        self.assigned_top,
                        self.assigned,
                        tags.copied(),
                    )?;
                }
                button(paint, rect(355, 220, 113, 30), "Add…", true)?;
                button(
                    paint,
                    rect(355, 260, 113, 30),
                    "Remove",
                    self.assigned.is_some(),
                )?;
                if self.error.is_none() {
                    paint.text(
                        rect(22, 304, 447, 24),
                        "A private home directory will be provisioned.",
                        MUTED,
                    )?;
                }
                self.footer(
                    paint,
                    if self.enrolled { "Finish" } else { "Create" },
                    false,
                )?;
            }
            Page::Tags | Page::InitialTags => {
                let _ = write!(
                    title,
                    "Assign tags to {}.",
                    if name.is_empty() {
                        "the new user"
                    } else {
                        name
                    }
                );
                paint.text(rect(20, 10, 452, 28), title.as_str(), INK)?;
                super::text_field::draw(paint, &self.search, rect(20, 43, 322, 30), true)?;
                if self.search.bytes.is_empty() {
                    paint.text(rect(33, 43, 301, 30), "Search tags…", MUTED)?;
                }
                self.draw_list(
                    paint,
                    rect(20, 86, 322, 122),
                    self.top,
                    self.available,
                    self.selected_list(false).copied(),
                )?;
                button(
                    paint,
                    rect(355, 85, 114, 30),
                    "Add",
                    self.available.is_some(),
                )?;
                button(
                    paint,
                    rect(355, 125, 114, 30),
                    "Remove",
                    self.assigned.is_some(),
                )?;
                button(paint, rect(355, 165, 114, 30), "Close", true)?;
                if self.selected_list(false).next().is_none() && !self.search.bytes.is_empty() {
                    button(paint, rect(355, 205, 114, 30), "Create Tag", true)?;
                }
                let mut assigned = Text::<80>::new();
                let _ = write!(
                    assigned,
                    "Assigned to {}",
                    if name.is_empty() { "new user" } else { name }
                );
                paint.text(rect(20, 212, 322, 27), assigned.as_str(), INK)?;
                self.draw_list(
                    paint,
                    rect(20, 241, 322, 74),
                    self.assigned_top,
                    self.assigned,
                    self.selected_list(true).copied(),
                )?;
            }
            Page::Password => {
                let _ = write!(title, "Change password for {name}");
                self.prominent(paint, title.as_str(), "", 2)?;
                if self.ask_current {
                    self.secret(
                        paint,
                        91,
                        if self.own {
                            "Current password"
                        } else {
                            "Your password"
                        },
                        &self.current,
                        0,
                    )?;
                }
                self.secret(paint, 127, "New password", &self.password, 1)?;
                self.secret(paint, 163, "Confirm password", &self.confirm, 2)?;
                if !self.own {
                    checkbox(
                        paint,
                        208,
                        "User must change password at next login",
                        self.force,
                        true,
                    )?;
                }
                if self.error.is_none() {
                    paint.text(
                        rect(22, 259, 447, 25),
                        "Administrative authorization may be required.",
                        MUTED,
                    )?;
                }
                self.footer(paint, "Change Password", false)?;
            }
            Page::Retire => {
                let _ = write!(title, "Retire the account \"{name}\"?");
                self.prominent(
                    paint,
                    title.as_str(),
                    "This account will no longer be able to sign in.",
                    6,
                )?;
                paint.text(
                    rect(22, 87, 447, 28),
                    "Existing files and ownership information will be preserved.",
                    INK,
                )?;
                self.footer(paint, "Retire User", false)?;
            }
            Page::General | Page::Identity | Page::PropertiesTags => {
                for (i, (tab, label)) in [
                    (Page::General, "General"),
                    (Page::Identity, "Identity"),
                    (Page::PropertiesTags, "Tags"),
                ]
                .into_iter()
                .enumerate()
                {
                    let r = rect(14 + 115 * i, 10, 111, 33);
                    paint.tab(r, label, self.page == tab, false)?;
                }
                paint.panel(rect(12, 43, 466, 225), BACK);
                let user = self.user.as_ref().ok_or(-2)?;
                match self.page {
                    Page::General => {
                        paint.text(rect(27, 61, 144, 27), "Full name", MUTED)?;
                        super::text_field::draw(
                            paint,
                            &self.name,
                            rect(171, 61, 287, 27),
                            self.editable(),
                        )?;
                        if self.name.bytes.is_empty() {
                            paint.text(rect(184, 61, 265, 27), "No display name set", MUTED)?;
                        }
                        paint.text(rect(27, 99, 144, 27), "Status", MUTED)?;
                        paint.text(rect(171, 99, 287, 27), user.status(), INK)?;
                        checkbox(paint, 135, "Account is active", user.has(ENABLED), false)?;
                        checkbox(
                            paint,
                            169,
                            "Allow automatic login",
                            self.automatic,
                            self.editable(),
                        )?;
                        paint.fill(rect(26, 210, 431, 1), 0x8493a9);
                        paint.text(rect(27, 222, 144, 27), "Home directory", MUTED)?;
                        home(paint, rect(171, 222, 287, 27), user)?;
                    }
                    Page::Identity => {
                        let _ = write!(title, "{}", user.ordinal());
                        paint.text(rect(27, 65, 145, 25), "Username", MUTED)?;
                        paint.path(rect(171, 65, 287, 25), user.name(), INK)?;
                        paint.text(rect(27, 105, 145, 25), "Account number", MUTED)?;
                        paint.text(rect(171, 105, 287, 25), title.as_str(), INK)?;
                        let mut uuid = Text::<36>::new();
                        for (index, byte) in user.id().iter().enumerate() {
                            if matches!(index, 4 | 6 | 8 | 10) {
                                let _ = write!(uuid, "-");
                            }
                            let _ = write!(uuid, "{byte:02x}");
                        }
                        paint.text(rect(27, 145, 145, 25), "Account UUID", MUTED)?;
                        paint.text(rect(171, 145, 287, 25), uuid.as_str(), INK)?;
                        paint.text(
                            rect(27, 188, 425, 25),
                            if user.has(OWNER) {
                                "Machine owner"
                            } else {
                                "Local account"
                            },
                            INK,
                        )?;
                    }
                    _ => {
                        paint.text(rect(27, 58, 310, 26), "Assigned tags", INK)?;
                        self.draw_list(
                            paint,
                            rect(26, 88, 306, 151),
                            self.assigned_top,
                            None,
                            self.selected_list(true).copied(),
                        )?;
                        button(paint, rect(345, 88, 113, 30), "Edit Tags…", self.editable())?;
                    }
                }
                self.footer(paint, "OK", true)?;
            }
        }
        Ok(())
    }

    fn text_selection(&self) -> Option<(&[u8], usize)> {
        let field = match self.page {
            Page::Tags | Page::InitialTags => &self.search,
            Page::New if self.focus == 0 && !self.enrolled => &self.name,
            Page::General if self.editable() => &self.name,
            _ => return None,
        };
        let limit = if self.page == Page::General {
            FULL_NAME_BYTES
        } else {
            32
        };
        Some((&field.bytes[field.selection()], limit))
    }

    fn text_focus_at(&mut self, _: (usize, usize), cursor: u64) -> bool {
        if let Some(area) = self.edit_area()
            && point(cursor).is_some_and(|(x, y)| contains(area, x, y))
        {
            if self.page == Page::New {
                self.focus = 0;
            }
            return true;
        }
        false
    }

    fn text_replace(&mut self, bytes: &[u8]) -> Result<()> {
        match self.page {
            Page::Tags | Page::InitialTags => {
                self.search.apply_clipboard(bytes, 32)?;
                self.top = 0;
                self.available = None;
                Ok(())
            }
            Page::New if self.focus == 0 && !self.enrolled => self.name.apply_clipboard(bytes, 32),
            Page::General if self.editable() => self.name.apply_clipboard(bytes, FULL_NAME_BYTES),
            _ => Err(-13),
        }
    }

    fn text_select_all(&mut self) {
        match self.page {
            Page::Tags | Page::InitialTags => self.search.select_all(),
            Page::New if self.focus == 0 && !self.enrolled => self.name.select_all(),
            Page::General if self.editable() => self.name.select_all(),
            _ => {}
        }
    }

    fn input(&mut self, _: (usize, usize), op: u64, a: u64, b: u64) -> Input<Activate> {
        if let Some(area) = self.edit_area() {
            let field = if self.tags() {
                &mut self.search
            } else {
                &mut self.name
            };
            if field.pointer_event(area, 7, self.modifiers & 3 != 0, (op, a, b)) {
                if self.page == Page::New {
                    self.focus = 0;
                }
                return Input::None;
            }
        }
        if op == WINDOW_RESET {
            self.modifiers = 0;
            self.locks = if a == 1 { b & 3 } else { 0 };
            if a == 0 {
                self.clear_secrets();
            }
            return Input::None;
        }
        if op == WINDOW_LOCK_STATE {
            if a <= 3 && b == 0 {
                self.locks = a;
            }
            return Input::None;
        }
        if op == WINDOW_BUTTON && b == (1 << 32) | u64::from(p::BTN_LEFT) {
            let Some((x, y)) = point(a) else {
                return Input::None;
            };
            if self.tags() {
                return self.tag_event(x, y);
            }
            let bottom = self.size().1 - 37;
            if (bottom..bottom + 30).contains(&y) {
                return match (self.properties(), x) {
                    (true, 220..294) | (false, 239..381) => Input::Choose(Activate::Commit),
                    (true, 299..381) | (false, 387..469) => Input::Cancel,
                    (true, 387..469) if self.editable() => Input::Choose(Activate::Apply),
                    _ => Input::None,
                };
            }
            if self.properties() && (10..43).contains(&y) && (14..355).contains(&x) {
                self.page = [Page::General, Page::Identity, Page::PropertiesTags][(x - 14) / 115];
            }
            match self.page {
                Page::General if self.editable() && (169..198).contains(&y) => {
                    self.automatic = !self.automatic
                }
                Page::PropertiesTags
                    if self.editable() && contains(rect(345, 88, 113, 30), x, y) =>
                {
                    return Input::Choose(Activate::OpenTags);
                }
                Page::New if x >= 193 && (94..185).contains(&y) => self.focus = (y - 94) / 32,
                Page::New if contains(rect(355, 220, 113, 30), x, y) => {
                    self.page = Page::InitialTags;
                    self.top = 0;
                }
                Page::New if contains(rect(355, 260, 113, 30), x, y) && self.assigned.is_some() => {
                    return Input::Choose(Activate::RemoveTag);
                }
                Page::New if contains(rect(22, 221, 320, 72), x, y) => {
                    let selected = self
                        .selected_list(true)
                        .nth(self.assigned_top + (y - 221) / 24)
                        .map(Tag::id);
                    self.assigned = selected;
                }
                Page::Password if self.ask_current && contains(rect(193, 91, 275, 27), x, y) => {
                    self.focus = 0
                }
                Page::Password if contains(rect(193, 127, 275, 27), x, y) => self.focus = 1,
                Page::Password if contains(rect(193, 163, 275, 27), x, y) => self.focus = 2,
                Page::Password if !self.own && (208..236).contains(&y) => self.force = !self.force,
                _ => {}
            }
            return Input::None;
        }
        if op == WINDOW_WHEEL && b as u32 == u32::from(p::REL_WHEEL) {
            let delta = -((b >> 32) as i32 as isize);
            if self.tags() && point(a).is_some_and(|(_, y)| y < 210) {
                self.top = self
                    .top
                    .saturating_add_signed(delta)
                    .min(self.selected_list(false).count().saturating_sub(5));
            } else {
                self.assigned_top = self
                    .assigned_top
                    .saturating_add_signed(delta)
                    .min(self.selected_list(true).count().saturating_sub(3));
            }
            return Input::None;
        }
        if op != WINDOW_KEY {
            return Input::None;
        }
        let mask = match a {
            42 => 1,
            54 => 2,
            29 => 4,
            97 => 8,
            _ => 0,
        };
        if mask != 0 {
            if b == 0 {
                self.modifiers &= !mask;
            } else {
                self.modifiers |= mask;
            }
            return Input::None;
        }
        if !matches!(b, 1 | 2) {
            return Input::None;
        }
        if matches!(a, 58 | 69) {
            self.locks ^= if a == 58 { p::LED_CAPS } else { p::LED_NUM };
            return Input::None;
        }
        let shift = self.modifiers & 3 != 0;
        let ctrl = self.modifiers & 12 != 0;
        if a == 1 {
            return if self.tags() {
                self.close_tags()
            } else {
                Input::Cancel
            };
        }
        if a == 28 {
            if self.tags() {
                if self.available.is_some() {
                    return Input::Choose(Activate::AddTag);
                }
                return Input::None;
            }
            if matches!(self.page, Page::New | Page::Password) && self.focus < 2 {
                self.focus += 1;
                return Input::None;
            }
            return Input::Choose(Activate::Commit);
        }
        if a == 15 {
            if matches!(self.page, Page::New | Page::Password) {
                self.focus = if self.page == Page::Password && !self.ask_current {
                    if self.focus == 1 { 2 } else { 1 }
                } else {
                    (self.focus + if shift { 2 } else { 1 }) % 3
                };
            }
            return Input::None;
        }
        if self.tags() && matches!(a, 103 | 108) {
            let current = self
                .selected_list(false)
                .position(|tag| Some(tag.id()) == self.available);
            let next = current
                .map_or(0, |i| {
                    i.saturating_add_signed(if a == 103 { -1 } else { 1 })
                })
                .min(self.selected_list(false).count().saturating_sub(1));
            let selected = self.selected_list(false).nth(next).map(Tag::id);
            self.available = selected;
            self.top = self.top.min(next).max((next + 1).saturating_sub(5));
            return Input::None;
        }
        self.error = match self.page {
            Page::Tags | Page::InitialTags => {
                self.top = 0;
                self.available = None;
                self.search
                    .key_limited(a, shift, ctrl, self.locks, 32)
                    .err()
            }
            Page::New if self.focus == 0 && !self.enrolled => {
                self.name.key_limited(a, shift, ctrl, self.locks, 32).err()
            }
            Page::General if self.editable() => self
                .name
                .key_limited(a, shift, ctrl, self.locks, FULL_NAME_BYTES)
                .err(),
            Page::New | Page::Password if !self.enrolled && !ctrl => {
                let secret = match self.focus {
                    0 => &mut self.current,
                    1 => &mut self.password,
                    _ => &mut self.confirm,
                };
                secret.key(a, shift, self.locks).err()
            }
            _ => self.error,
        };
        Input::None
    }
}

fn checkbox(
    paint: &mut Paint<'_>,
    y: usize,
    text: &str,
    checked: bool,
    enabled: bool,
) -> Result<()> {
    paint.panel(
        rect(26, y + 5, 17, 17),
        if checked && enabled { BLUE } else { INSET },
    );
    if checked {
        paint.text(rect(28, y + 4, 15, 19), "✓", INK)?;
    }
    paint.text(
        rect(52, y, 415, 27),
        text,
        if enabled { INK } else { MUTED },
    )
}

pub(super) fn show(
    client: &Client<Window>,
    font: &mut Font,
    service: &Service,
    action: Action,
) -> Result<()> {
    let (user, account) = {
        let window = client.state.borrow();
        (window.selected().copied(), window.account)
    };
    let page = match action {
        Action::New => Page::New,
        Action::Password => Page::Password,
        Action::Retire => Page::Retire,
        Action::Properties => Page::General,
        Action::Tags => Page::Tags,
        _ => return Ok(()),
    };
    let snapshot = service.snapshot(&mut ui_dialogs::lease(client))?;
    let user = if page == Page::New { None } else { user };
    let mut form = Form::new(page, user, account, snapshot)?;
    let properties_title = form.title;
    loop {
        modal::run_with(client, &mut form, font, |form, action, progress| {
            form.activate(action, service, progress)
        })?;
        if !form.open_tags {
            break;
        }
        form.open_tags = false;
        form.page = Page::Tags;
        form.title = WindowTitle::with_prefix("Add Tags", b"");
        form.search = Field::new(b"")?;
        form.top = 0;
        form.assigned_top = 0;
        form.available = None;
        form.assigned = None;
        form.error = None;
        modal::run_with(client, &mut form, font, |form, action, progress| {
            form.activate(action, service, progress)
        })?;
        if client.state.borrow().closed {
            break;
        }
        form.page = Page::PropertiesTags;
        form.title = properties_title;
        form.top = 0;
        form.assigned_top = 0;
        form.available = None;
        form.assigned = None;
        form.error = None;
    }
    if form.enrolled {
        let snapshot = service.snapshot(&mut ui_dialogs::lease(client))?;
        let id = snapshot
            .users
            .iter()
            .find(|user| user.name() == &form.name.bytes[..])
            .map(User::id);
        let mut window = client.state.borrow_mut();
        window.update(snapshot);
        window.select(id);
    }
    Ok(())
}
