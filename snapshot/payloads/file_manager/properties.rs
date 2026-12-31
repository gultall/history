//! Properties keeps a local ACL draft. Only Apply edits the active policy.
use super::{
    dialogs::Keys,
    icons::{self, Choice, Thumb},
    model,
    names::{ACCOUNT_NAME, Names, TAG_NAME},
    permissions::{self, Acl, Principal, Scope},
};
use crate::{
    buffer::Buffer,
    desktop::{
        PixelRect, Result, WINDOW_BUTTON, WINDOW_CONFIGURE, WINDOW_KEY, WINDOW_RESET, WINDOW_WHEEL,
    },
    file_actions::{basename, parent},
    file_ui::{
        self, BLUE, FACE, INK, INSET, Input, Line, MUTED, Paint, contains, modal::Dialog, rect,
    },
    path_field::Field,
};
use core::fmt::Write;
use gultall_syscall as p;

#[path = "../../core/src/civil.rs"]
#[allow(dead_code)]
mod civil;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    BrowseIcon,
    Error(i64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    General,
    Permissions,
    Icon,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Button {
    Tab(Tab),
    Close,
    Scope(Scope),
    Mask(usize, u8),
    Rule(usize, bool, u8),
    Add(bool),
    Remove(usize),
    Apply,
    ApplyClose,
    ChangeOwner,
    TransferOwner,
    CancelOwner,
    Local,
    Gallery,
    Default,
    IconRow(usize),
    UseIcon,
}

const TAB_LABELS: [(Tab, &str); 3] = [
    (Tab::General, "General"),
    (Tab::Permissions, "Permissions"),
    (Tab::Icon, "Change Icon"),
];

pub(super) struct Properties {
    path: Buffer<u8>,
    kind: u64,
    metadata: Result<p::FsMetadataV3>,
    file: Result<crate::desktop::Handle>,
    names: Result<Names>,
    principals: Buffer<(Principal, Option<Buffer<u8>>)>,
    owner_name: Result<Buffer<u8>>,
    title: crate::desktop::WindowTitle,
    keys: Keys,
    baseline: Result<Acl>,
    draft: Result<Acl>,
    tab: Tab,
    scope: Scope,
    rules_top: usize,
    principal_input: Option<(bool, Field)>,
    owner_input: Option<Field>,
    transferred_to: Option<Buffer<u8>>,
    icons: Buffer<Buffer<u8>>,
    gallery: bool,
    icons_top: usize,
    icon_selection: Option<usize>,
    preview: Option<Thumb>,
    armed: Option<Button>,
    error: Option<i64>,
    permissions_error: Option<i64>,
    updated: bool,
    browse: bool,
}

impl Properties {
    pub fn new(path: Buffer<u8>, kind: u64, session: u64) -> Self {
        let file = model::metadata_handle(&path, kind).or_else(|error| {
            if error != -13 {
                return Err(error);
            }
            let flags = p::FS_NOFOLLOW
                | if kind == p::FS_DIRECTORY_KIND {
                    p::FS_DIRECTORY
                } else {
                    0
                };
            super::fs::open(&path, flags, 0, None)
        });
        let metadata = file
            .as_ref()
            .map_err(|error| *error)
            .and_then(super::fs::timed_stat);
        let baseline = file
            .as_ref()
            .map_err(|error| *error)
            .and_then(Acl::read_handle);
        let draft = baseline
            .as_ref()
            .map_err(|error| *error)
            .and_then(Acl::copy);
        let names = Names::new(session);
        let owner_name = Self::owner_label(&names, &baseline);
        let title = crate::desktop::WindowTitle::with_prefix("Properties — ", basename(&path));
        Self {
            path,
            kind,
            metadata,
            file,
            names,
            principals: Buffer::new(),
            owner_name,
            title,
            keys: Keys::default(),
            baseline,
            draft,
            tab: Tab::General,
            scope: Scope::Access,
            rules_top: 0,
            principal_input: None,
            owner_input: None,
            transferred_to: None,
            icons: Buffer::new(),
            gallery: false,
            icons_top: 0,
            icon_selection: None,
            preview: None,
            armed: None,
            error: None,
            permissions_error: None,
            updated: false,
            browse: false,
        }
    }

    pub fn take_updated(&mut self) -> bool {
        core::mem::take(&mut self.updated)
    }

    fn owner_label(names: &Result<Names>, acl: &Result<Acl>) -> Result<Buffer<u8>> {
        let owner = acl.as_ref().map_err(|error| *error)?.owner;
        if owner == [0; 16] {
            return Ok(Buffer::new());
        }
        let deadline = p::monotonic_time().saturating_add(1_500_000_000);
        names
            .as_ref()
            .map_err(|error| *error)?
            .label(ACCOUNT_NAME, &owner, deadline)
    }

    fn directory(&self) -> bool {
        self.kind == p::FS_DIRECTORY_KIND
    }

    fn local(r: PixelRect, x: usize, y: usize, w: usize, h: usize) -> PixelRect {
        rect(
            r.x + x,
            r.y + y,
            w.min(r.width.saturating_sub(x)),
            h.min(r.height.saturating_sub(y)),
        )
    }

    fn defaults_top(&self, area: PixelRect) -> usize {
        area.height
            .saturating_sub(if self.directory() { 100 } else { 52 })
    }

    fn rule_count(&self, area: PixelRect) -> usize {
        self.defaults_top(area).saturating_sub(239) / 26
    }
    fn icon_count(area: PixelRect) -> usize {
        area.height.saturating_sub(190) / 27
    }

    fn controls(&self, area: PixelRect, mut visit: impl FnMut(Button, PixelRect, &'static str)) {
        let mut control = |id, x, y, w, h, label| visit(id, Self::local(area, x, y, w, h), label);
        for (i, (tab, label)) in TAB_LABELS.into_iter().enumerate() {
            if tab != Tab::Icon || self.directory() {
                control(Button::Tab(tab), 12 + 112 * i, 12, 108, 25, label);
            }
        }
        let bottom = area.height.saturating_sub(36);
        control(
            Button::Close,
            area.width.saturating_sub(88),
            bottom,
            76,
            25,
            if self.tab == Tab::Permissions {
                "Cancel"
            } else {
                "Close"
            },
        );
        if self.tab == Tab::General && self.baseline.is_ok() {
            if self.owner_input.is_some() {
                control(Button::TransferOwner, 368, 363, 123, 25, "Transfer");
                control(Button::CancelOwner, 497, 363, 97, 25, "Cancel");
            } else {
                control(
                    Button::ChangeOwner,
                    area.width.saturating_sub(169),
                    326,
                    134,
                    25,
                    "Change Owner…",
                );
            }
        }
        if self.tab == Tab::Permissions
            && let Ok(acl) = &self.draft
        {
            for (i, (scope, label)) in [
                (Scope::Access, "This item"),
                (Scope::DefaultFile, "New files"),
                (Scope::DefaultDirectory, "New folders"),
            ]
            .into_iter()
            .enumerate()
            {
                if acl.directory {
                    control(
                        Button::Scope(scope),
                        22 + 112 * i,
                        self.defaults_top(area) + 17,
                        108,
                        23,
                        label,
                    );
                }
            }
            let dir_rights = match self.scope {
                Scope::Access => acl.directory,
                Scope::DefaultFile => false,
                Scope::DefaultDirectory => true,
            };
            let labels = if dir_rights {
                ["List", "Modify", "Search", "Metadata"]
            } else {
                ["Read", "Write", "Execute", "Metadata"]
            };
            for (i, label) in labels.into_iter().enumerate() {
                let bit = 1 << i;
                control(Button::Mask(0, bit), 135 + 112 * i, 127, 104, 24, label);
                control(Button::Mask(1, bit), 135 + 112 * i, 153, 104, 24, label);
            }
            let policy = acl.get(self.scope);
            let top = self
                .rules_top
                .min(policy.rules.len().saturating_sub(self.rule_count(area)));
            let base = rights_x(area);
            for (i, index) in (top..policy.rules.len())
                .take(self.rule_count(area))
                .enumerate()
            {
                for (j, label) in labels.into_iter().enumerate() {
                    control(
                        Button::Rule(index, true, 1 << j),
                        base + 23 * j,
                        239 + 26 * i,
                        21,
                        23,
                        label,
                    );
                    control(
                        Button::Rule(index, false, 1 << j),
                        base + 95 + 23 * j,
                        239 + 26 * i,
                        21,
                        23,
                        label,
                    );
                }
                control(
                    Button::Remove(index),
                    base + 194,
                    239 + 26 * i,
                    70,
                    23,
                    "Remove",
                );
            }
            for (user, label, offset) in [(false, "Add Tag…", 243), (true, "Add User…", 133)] {
                control(
                    Button::Add(user),
                    area.width.saturating_sub(offset),
                    186,
                    108,
                    23,
                    label,
                );
            }
            control(
                Button::ApplyClose,
                area.width.saturating_sub(256),
                bottom,
                78,
                25,
                "OK",
            );
            control(
                Button::Apply,
                area.width.saturating_sub(172),
                bottom,
                78,
                25,
                "Apply",
            );
        }
        if self.tab == Tab::Icon {
            control(Button::Local, 32, 94, 132, 25, "Browse Images…");
            control(Button::Gallery, 172, 94, 128, 25, "Shipped Icons");
            control(Button::Default, 308, 94, 108, 25, "Use Default");
            let list = area.width.saturating_sub(200);
            let top = self
                .icons_top
                .min(self.icons.len().saturating_sub(Self::icon_count(area)));
            for (i, index) in (top..self.icons.len())
                .take(Self::icon_count(area))
                .enumerate()
            {
                control(Button::IconRow(index), 32, 139 + 27 * i, list, 25, "");
            }
            control(
                Button::UseIcon,
                area.width.saturating_sub(254),
                bottom,
                154,
                25,
                if self.gallery {
                    "Use Shipped Icon"
                } else {
                    "Use Selected Image"
                },
            );
        }
    }

    pub fn browse_icon(
        &mut self,
        parent: &crate::desktop_client::Client<super::Window>,
        font: &mut gultall_text::Font,
    ) -> Result<()> {
        use crate::ui_dialogs;
        let picker = ui_dialogs::Picker::in_folder(
            "Choose Folder Image",
            &self.path,
            ui_dialogs::lease(parent),
        )?;
        if let Some((selected, ())) = ui_dialogs::pick_prepared(parent, font, picker, |_| Ok(()))? {
            let name = basename(selected.path());
            let preview = icons::local(&self.path, name)?;
            let mut entries = Buffer::new();
            entries.reserve(1)?;
            entries.push(crate::launcher_descriptor::bytes(&[name])?);
            self.icons = entries;
            self.gallery = false;
            self.icons_top = 0;
            self.icon_selection = Some(0);
            self.preview = Some(preview);
            self.error = None;
        }
        Ok(())
    }

    pub fn show_error(
        &self,
        parent: &crate::desktop_client::Client<super::Window>,
        font: &mut gultall_text::Font,
        error: i64,
    ) -> Result<()> {
        use crate::ui_dialogs::{self, Buttons, Choice, Icon, Message};
        let mut fallback = Line::new();
        let (title, lines): (&str, [&str; 2]) = match (self.owner_input.is_some(), error) {
            (true, -2) => (
                "Change Owner",
                ["The account or selected item", "no longer exists."],
            ),
            (true, -13) => (
                "Change Owner",
                [
                    "You cannot transfer this item,",
                    "or the account is disabled.",
                ],
            ),
            (true, -22) => (
                "Change Owner",
                ["Enter the name of an ordinary", "local account."],
            ),
            (true, -30) => ("Change Owner", ["The volume is read-only.", ""]),
            (true, -95) => (
                "Change Owner",
                [
                    "This filesystem or session does not",
                    "support ownership transfer.",
                ],
            ),
            (true, -116) => (
                "Change Owner",
                ["The item changed. Reopen Properties", "and try again."],
            ),
            (true, -11 | -16) => ("Change Owner", ["The account store is busy.", "Try again."]),
            (true, -5) => (
                "Change Owner",
                [
                    "Storage error. Reopen Properties to",
                    "check the current owner.",
                ],
            ),
            (owner_transfer, _) => {
                let _ = write!(fallback, "Operation failed ({error}).");
                (
                    if owner_transfer {
                        "Change Owner"
                    } else {
                        "Properties"
                    },
                    [fallback.text(), ""],
                )
            }
        };
        let count = if lines[1].is_empty() { 1 } else { 2 };
        ui_dialogs::message(
            parent,
            font,
            Message::new(title, &lines[..count], Icon::Error, Buttons::Ok, Choice::Ok)?,
        )
        .map(drop)
    }

    fn load_gallery(&mut self) -> Result<()> {
        self.icons = icons::gallery()?;
        self.gallery = true;
        self.icons_top = 0;
        self.icon_selection = None;
        self.preview = None;
        Ok(())
    }

    fn resolve_visible_principals(&mut self, area: PixelRect) {
        if self.tab != Tab::Permissions {
            return;
        }
        let (Ok(names), Ok(acl)) = (&self.names, &self.draft) else {
            return;
        };
        let rules = &acl.get(self.scope).rules;
        let page = self.rule_count(area);
        let first = self.rules_top.min(rules.len().saturating_sub(page));
        let deadline = p::monotonic_time().saturating_add(1_500_000_000);
        for rule in rules.iter().skip(first).take(page) {
            if self.principals.iter().any(|(id, _)| *id == rule.principal) {
                continue;
            }
            let name = match names.label(
                if rule.principal.user {
                    ACCOUNT_NAME
                } else {
                    TAG_NAME
                },
                &rule.principal.uuid,
                deadline,
            ) {
                Ok(name) => Some(name),
                Err(-2) => None,
                Err(_) => continue,
            };
            if self.principals.reserve_additional(1).is_err() {
                break;
            }
            self.principals.push((rule.principal, name));
        }
    }

    fn add_principal(&mut self) -> Result<()> {
        let (user, field) = self.principal_input.as_ref().ok_or(-22)?;
        let name = &field.bytes;
        let id = Principal {
            uuid: self
                .names
                .as_ref()
                .map_err(|error| *error)?
                .uuid(name, *user)?,
            user: *user,
        };
        let missing = !self.principals.iter().any(|(known, _)| *known == id);
        let saved = missing.then(|| super::bytes(&[name])).transpose()?;
        if saved.is_some() {
            self.principals.reserve_additional(1)?;
        }
        self.draft
            .as_mut()
            .map_err(|e| *e)?
            .get_mut(self.scope)
            .add(id)?;
        if let Some(name) = saved {
            self.principals.push((id, Some(name)));
        }
        self.principal_input = None;
        if let Ok(acl) = &self.draft {
            self.rules_top = acl
                .get(self.scope)
                .rules
                .iter()
                .position(|rule| rule.principal == id)
                .unwrap();
        }
        Ok(())
    }

    fn action(&mut self, id: Button) -> Result<()> {
        match id {
            Button::Tab(tab) => {
                if tab == Tab::Permissions && self.tab != tab {
                    self.permissions_error = self.draft.as_ref().err().copied();
                }
                self.tab = tab;
                self.principal_input = None;
                self.owner_input = None;
            }
            Button::ChangeOwner => self.owner_input = Some(Field::new(b"")?),
            Button::CancelOwner => self.owner_input = None,
            Button::TransferOwner => {
                let name = &self.owner_input.as_ref().ok_or(-22)?.bytes;
                let file = self.file.as_ref().map_err(|error| *error)?;
                let expected = self.baseline.as_ref().map_err(|error| *error)?.owner;
                permissions::transfer_owner(file, expected, name)?;
                let name = self.owner_input.take().unwrap().bytes;
                self.baseline = Acl::read_handle(file);
                self.draft = self
                    .baseline
                    .as_ref()
                    .map_err(|error| *error)
                    .and_then(Acl::copy);
                self.owner_name = Self::owner_label(&self.names, &self.baseline);
                self.transferred_to = self.baseline.is_err().then_some(name);
            }
            Button::Scope(scope) => {
                self.scope = scope;
                self.rules_top = 0;
            }
            Button::Mask(which, bit) => {
                let policy = self.draft.as_mut().map_err(|e| *e)?.get_mut(self.scope);
                if which == 0 {
                    policy.owner ^= bit;
                } else {
                    policy.world ^= bit;
                }
            }
            Button::Rule(index, allow, bit) => {
                let policy = self.draft.as_mut().map_err(|e| *e)?.get_mut(self.scope);
                let rule = &mut policy.rules[index];
                if allow {
                    rule.allow ^= bit;
                    rule.deny &= !bit;
                } else {
                    rule.deny ^= bit;
                    rule.allow &= !bit;
                }
            }
            Button::Add(user) => {
                if self
                    .principal_input
                    .as_ref()
                    .is_some_and(|(kind, _)| *kind == user)
                {
                    self.add_principal()?;
                } else {
                    self.principal_input = Some((user, Field::new(b"")?));
                }
            }
            Button::Remove(index) => self
                .draft
                .as_mut()
                .map_err(|e| *e)?
                .get_mut(self.scope)
                .remove(index),
            Button::Apply => {
                let file = self.file.as_ref().map_err(|error| *error)?;
                let old = self.baseline.as_ref().map_err(|e| *e)?.get(self.scope);
                let edited = self.draft.as_ref().map_err(|e| *e)?.get(self.scope);
                permissions::apply(file, self.scope, old, edited)?;
                let current = Acl::read_handle(file)?;
                self.baseline
                    .as_mut()
                    .map_err(|e| *e)?
                    .refresh_scope(self.scope, &current)?;
                self.draft
                    .as_mut()
                    .map_err(|e| *e)?
                    .refresh_scope(self.scope, &current)?;
            }
            Button::Local => self.browse = true,
            Button::Gallery => self.load_gallery()?,
            Button::Default => {
                icons::save(&self.path, &Choice::Default)?;
                self.updated = true;
            }
            Button::IconRow(index) => {
                self.icon_selection = Some(index);
                self.preview = None;
                let selected = &self.icons[index];
                self.preview = Some(if self.gallery {
                    icons::global(selected)?
                } else {
                    icons::local(&self.path, selected)?
                });
            }
            Button::UseIcon => {
                let name = self.icons.get(self.icon_selection.ok_or(-22)?).ok_or(-22)?;
                let name = crate::launcher_descriptor::bytes(&[name])?;
                let choice = if self.gallery {
                    Choice::Global(name)
                } else {
                    Choice::Local(name)
                };
                icons::save(&self.path, &choice)?;
                self.updated = true;
            }
            Button::ApplyClose => self.action(Button::Apply)?,
            Button::Close => {}
        }
        Ok(())
    }

    fn edit_rect(&self, area: PixelRect) -> Option<PixelRect> {
        if self.owner_input.is_some() {
            Some(Self::local(area, 146, 363, 211, 25))
        } else {
            self.principal_input
                .as_ref()
                .map(|_| Self::local(area, 165, 186, area.width.saturating_sub(415), 23))
        }
    }

    fn edit_field(&mut self) -> Option<&mut Field> {
        self.owner_input
            .as_mut()
            .or_else(|| self.principal_input.as_mut().map(|(_, field)| field))
    }

    pub fn event(
        &mut self,
        size: (usize, usize),
        op: u64,
        a: u64,
        b: u64,
        (shift, ctrl, locks): (bool, bool, u64),
    ) -> bool {
        let area = rect(0, 0, size.0, size.1);
        if let Some(bounds) = self.edit_rect(area)
            && let Some(field) = self.edit_field()
            && field.pointer_event(bounds, 4, shift, (op, a, b))
        {
            return false;
        }
        match (op, a, b) {
            (WINDOW_KEY, 1, 1) if self.owner_input.is_some() => {
                self.owner_input = None;
                self.error = None;
            }
            (WINDOW_KEY, 28, 1) if self.owner_input.is_some() => {
                self.error = self.action(Button::TransferOwner).err();
            }
            (WINDOW_KEY, 1, 1) if self.principal_input.is_some() => {
                self.principal_input = None;
                self.error = None;
            }
            (WINDOW_KEY, 1, 1) => return true,
            (WINDOW_KEY, 28, 1) if self.principal_input.is_some() => {
                self.error = self.add_principal().err()
            }
            (WINDOW_KEY, code, 1 | 2) => {
                if let Some(field) = &mut self.owner_input {
                    self.error = field
                        .key_limited(code, shift, ctrl, locks, p::ACL_OWNER_NAME_MAX)
                        .err();
                } else if let Some((_, field)) = &mut self.principal_input {
                    self.error = field.key(code, shift, ctrl, locks).err();
                } else if code == 15 {
                    let n = if self.directory() { 3 } else { 2 };
                    let at = TAB_LABELS
                        .iter()
                        .position(|(tab, _)| *tab == self.tab)
                        .unwrap();
                    let tab = TAB_LABELS[(at + if shift { n - 1 } else { 1 }) % n].0;
                    self.error = self.action(Button::Tab(tab)).err();
                    self.resolve_visible_principals(area);
                }
            }
            (WINDOW_WHEEL, _, _) if b as u32 == u32::from(p::REL_WHEEL) => {
                let delta = -((b >> 32) as i32 as isize);
                if self.tab == Tab::Permissions
                    && let Ok(acl) = &self.draft
                {
                    let end = acl
                        .get(self.scope)
                        .rules
                        .len()
                        .saturating_sub(self.rule_count(area));
                    self.rules_top = self
                        .rules_top
                        .min(end)
                        .saturating_add_signed(delta)
                        .min(end);
                    self.resolve_visible_principals(area);
                } else if self.tab == Tab::Icon {
                    let end = self.icons.len().saturating_sub(Self::icon_count(area));
                    self.icons_top = self
                        .icons_top
                        .min(end)
                        .saturating_add_signed(delta)
                        .min(end);
                }
            }
            (WINDOW_BUTTON, _, _) if b as u32 == u32::from(p::BTN_LEFT) => {
                let mut hit = None;
                if let Some((x, y)) = file_ui::point(a) {
                    self.controls(area, |button, r, _| {
                        if contains(r, x, y) {
                            hit = Some(button);
                        }
                    });
                }
                if b >> 32 == 1 {
                    self.armed = hit;
                } else if hit == self.armed.take()
                    && let Some(button) = hit
                {
                    if button == Button::Close {
                        return true;
                    }
                    self.error = self.action(button).err();
                    self.resolve_visible_principals(area);
                    if button == Button::ApplyClose && self.error.is_none() {
                        return true;
                    }
                }
            }
            _ => {}
        }
        false
    }

    pub fn draw(&self, paint: &mut Paint<'_>) -> Result<()> {
        let area = rect(0, 0, paint.size.0, paint.size.1);
        let local = |x, y, w, h| Self::local(area, x, y, w, h);
        let full = |y, h| local(12, y, area.width.saturating_sub(24), h);
        paint.fill(area, FACE);
        paint.panel(full(37, area.height.saturating_sub(86)), 0x182432);
        match self.tab {
            Tab::General => self.draw_general(paint, area)?,
            Tab::Permissions => {
                if let Ok(acl) = &self.draft {
                    let group = |y, h| local(21, y, area.width.saturating_sub(42), h);
                    paint.panel(group(54, 47), 0x192738);
                    paint.text(local(31, 56, 91, 20), "Owner", INK)?;
                    paint.panel(local(126, 65, area.width.saturating_sub(160), 26), INSET);
                    self.draw_owner(
                        paint,
                        local(133, 65, area.width.saturating_sub(173), 26),
                        acl,
                    )?;
                    paint.panel(group(108, 73), 0x192738);
                    paint.text(local(31, 108, 120, 19), "Access rights", INK)?;
                    paint.text(local(31, 127, 103, 24), "Owner", MUTED)?;
                    paint.text(local(31, 153, 103, 24), "Everyone", MUTED)?;
                    let bottom = self.defaults_top(area);
                    paint.panel(group(184, bottom.saturating_sub(188)), 0x192738);
                    paint.text(local(31, 185, 164, 24), "User and tag rules", INK)?;
                    paint.fill(group(212, 26), 0x25364b);
                    let base = rights_x(area);
                    paint.text(local(31, 214, 124, 21), "Principal", MUTED)?;
                    paint.text(local(base, 211, 94, 13), "Allow", 0x81dfa0)?;
                    paint.text(local(base + 95, 211, 94, 13), "Deny", 0xffaeae)?;
                    let labels = if self.scope == Scope::DefaultDirectory
                        || self.scope == Scope::Access && acl.directory
                    {
                        ['L', 'M', 'S', 'M']
                    } else {
                        ['R', 'W', 'X', 'M']
                    };
                    for (index, ch) in labels.into_iter().enumerate() {
                        for x in [base, base + 95] {
                            paint.chars(
                                local(x + index * 23 + 7, 224, 15, 13),
                                core::iter::once(ch),
                                MUTED,
                            )?;
                        }
                    }
                    if self.directory() {
                        paint.panel(group(bottom, 43), 0x192738);
                        paint.text(local(31, bottom, 330, 17), "Defaults for new children", INK)?;
                    }
                    let rules = &acl.get(self.scope).rules;
                    let top = self
                        .rules_top
                        .min(rules.len().saturating_sub(self.rule_count(area)));
                    for (slot, rule) in rules
                        .iter()
                        .skip(top)
                        .take(self.rule_count(area))
                        .enumerate()
                    {
                        paint.text(
                            local(31, 239 + slot * 26, 47, 24),
                            if rule.principal.user { "User" } else { "Tag" },
                            MUTED,
                        )?;
                        paint.path(
                            local(82, 239 + slot * 26, base.saturating_sub(90), 24),
                            match self.principals.iter().find(|(id, _)| *id == rule.principal) {
                                Some((_, Some(name))) => name,
                                Some((_, None)) => b"Unregistered",
                                None => b"Name unavailable",
                            },
                            INK,
                        )?;
                    }
                }
            }
            Tab::Icon => {
                let inside = area.width.saturating_sub(64);
                paint.path(local(32, 56, inside, 25), &self.path, MUTED)?;
                let preview_x = area.width.saturating_sub(148);
                paint.fill(local(32, 129, inside, 1), 0x516580);
                paint.text(local(preview_x, 140, 116, 25), "Preview", MUTED)?;
                if let Some(preview) = &self.preview {
                    super::view::thumb(paint, (preview_x + area.x, area.y + 173), preview);
                }
                if self.icons.is_empty() {
                    paint.text(
                        local(32, 140, inside.saturating_sub(136), 25),
                        "No images available.",
                        MUTED,
                    )?;
                }
            }
        }
        let mut result = Ok(());
        self.controls(area, |button, r, label| {
            if result.is_err() {
                return;
            }
            result = match button {
                Button::IconRow(index) => {
                    paint.panel(
                        r,
                        if self.icon_selection == Some(index) {
                            BLUE
                        } else {
                            INSET
                        },
                    );
                    paint.path(
                        Self::local(r, 7, 0, r.width.saturating_sub(14), r.height),
                        &self.icons[index],
                        INK,
                    )
                }
                Button::Mask(which, bit) => {
                    let policy = self
                        .draft
                        .as_ref()
                        .unwrap_or_else(|_| unreachable!())
                        .get(self.scope);
                    let set = if which == 0 {
                        policy.owner
                    } else {
                        policy.world
                    };
                    checkbox(paint, r, set & bit != 0, label)
                }
                Button::Rule(index, allow, bit) => {
                    let rule = self
                        .draft
                        .as_ref()
                        .unwrap_or_else(|_| unreachable!())
                        .get(self.scope)
                        .rules[index];
                    let set = if allow { rule.allow } else { rule.deny };
                    checkbox(paint, r, set & bit != 0, "")
                }
                Button::Tab(tab) => paint.tab(r, label, tab == self.tab, false),
                Button::Scope(scope) => paint.button(r, label, scope == self.scope),
                Button::Add(user)
                    if self
                        .principal_input
                        .as_ref()
                        .is_some_and(|(kind, _)| *kind == user) =>
                {
                    paint.button(r, "Add", true)
                }
                Button::UseIcon => paint.button(r, label, self.preview.is_some()),
                _ => paint.button(r, label, true),
            };
        });
        result?;
        if let Some((_, field)) = &self.principal_input {
            super::view::field(paint, self.edit_rect(area).unwrap(), field, true)?;
        }
        Ok(())
    }

    fn draw_general(&self, paint: &mut Paint<'_>, area: PixelRect) -> Result<()> {
        let at = |x, y, w, h| Self::local(area, x, y, w, h);
        let body = area.width.saturating_sub(64);
        let value = area.width.saturating_sub(186);
        if self.directory() {
            super::view::small_folder(paint, area.x + 41, area.y + 71);
        } else {
            file_ui::document(paint, area.x + 42, area.y + 63, 3);
        }
        paint.path(
            at(100, 62, area.width.saturating_sub(138), 35),
            basename(&self.path),
            INK,
        )?;
        for y in [116, 219, 316] {
            paint.fill(at(32, y, body, 1), 0x516580);
        }
        for (y, label) in [
            (128, "Type"),
            (154, "Location"),
            (180, "Size"),
            (231, "Created"),
            (257, "Modified"),
            (283, "Accessed"),
            (328, "Owner"),
        ] {
            paint.text(at(32, y, 105, 24), label, MUTED)?;
        }
        paint.text(
            at(146, 128, value, 24),
            super::view::kind_name(self.kind),
            INK,
        )?;
        paint.path(at(146, 154, value, 24), parent(&self.path), INK)?;
        let mut line = Line::new();
        if let Ok(metadata) = &self.metadata
            && !self.directory()
        {
            let _ = write!(line, "{} bytes", metadata.base.base.bytes);
        }
        paint.text(
            at(146, 180, value, 24),
            if line.text().is_empty() {
                "Unavailable"
            } else {
                line.text()
            },
            INK,
        )?;
        let timestamps = self
            .metadata
            .as_ref()
            .map_or([i64::MIN; 3], |m| [m.created, m.modified, m.accessed]);
        for (y, timestamp) in [231, 257, 283].into_iter().zip(timestamps) {
            let mut text = Line::new();
            if let Some((year, month, day, hour, minute, second)) = civil::utc_parts(timestamp) {
                let _ = write!(
                    text,
                    "{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02} UTC"
                );
            }
            paint.text(
                at(146, y, value, 24),
                if text.text().is_empty() {
                    "Unavailable"
                } else {
                    text.text()
                },
                INK,
            )?;
        }
        let owner = at(146, 328, value.min(area.width.saturating_sub(321)), 24);
        if let Some(name) = &self.transferred_to {
            paint.path(owner, name, INK)?;
        } else if let Ok(acl) = &self.baseline {
            self.draw_owner(paint, owner, acl)?;
        } else {
            paint.text(at(146, 328, value, 24), "Unavailable", MUTED)?;
        }
        if let Some(field) = &self.owner_input {
            paint.text(at(32, 363, 105, 25), "New owner", MUTED)?;
            super::view::field(paint, self.edit_rect(area).unwrap(), field, true)?;
        }
        Ok(())
    }

    fn draw_owner(&self, paint: &mut Paint<'_>, r: PixelRect, acl: &Acl) -> Result<()> {
        if acl.owner == [0; 16] {
            paint.text(r, "System", INK)
        } else {
            match &self.owner_name {
                Ok(name) => paint.path(r, name, INK),
                Err(-2) => paint.text(r, "Unregistered owner", MUTED),
                Err(_) => paint.text(r, "Owner name unavailable", MUTED),
            }
        }
    }
}

fn rights_x(area: PixelRect) -> usize {
    area.width.saturating_sub(304).max(178)
}

pub(super) fn checkbox(
    paint: &mut Paint<'_>,
    r: PixelRect,
    checked: bool,
    label: &str,
) -> Result<()> {
    if r.height < 15 || r.width < 15 {
        return Ok(());
    }
    let y = r.y + (r.height - 14) / 2;
    let x = r.x + 2;
    paint.panel(rect(x, y, 14, 14), if checked { BLUE } else { INSET });
    if checked {
        for (dx, dy) in [
            (3, 7),
            (4, 8),
            (5, 9),
            (6, 8),
            (7, 7),
            (8, 6),
            (9, 5),
            (10, 4),
        ] {
            paint.fill(rect(x + dx, y + dy, 1, 2), INK);
        }
    }
    paint.text(
        rect(r.x + 22, r.y, r.width.saturating_sub(22), r.height),
        label,
        INK,
    )
}

impl Dialog for Properties {
    type Action = Action;

    fn size(&self) -> (usize, usize) {
        (672, 452)
    }
    fn title(&self) -> &[u8] {
        self.title.text()
    }
    fn draw(&self, paint: &mut Paint<'_>) -> Result<()> {
        Properties::draw(self, paint)
    }
    fn error(&mut self, error: i64) {
        self.error = Some(error);
    }
    fn text_selection(&self) -> Option<(&[u8], usize)> {
        let (field, limit) = if let Some(owner) = &self.owner_input {
            (owner, p::ACL_OWNER_NAME_MAX)
        } else {
            (&self.principal_input.as_ref()?.1, usize::MAX)
        };
        Some((&field.bytes[field.selection()], limit))
    }

    fn text_focus_at(&mut self, (w, h): (usize, usize), cursor: u64) -> bool {
        self.edit_rect(rect(0, 0, w, h)).is_some_and(|bounds| {
            crate::file_ui::point(cursor).is_some_and(|(x, y)| contains(bounds, x, y))
        })
    }

    fn text_select_all(&mut self) {
        if let Some(field) = self.edit_field() {
            field.select_all();
        }
    }

    fn text_replace(&mut self, text: &[u8]) -> Result<()> {
        let (_, limit) = self.text_selection().ok_or(-22)?;
        self.edit_field().ok_or(-22)?.apply_clipboard(text, limit)
    }

    fn take_error(&mut self) -> Option<(&'static str, &'static str)> {
        self.permissions_error.take().map(|error| {
            let detail = match error {
                -1 | -13 => "You do not have permission to inspect this item's permissions.",
                -2 => "The item no longer exists. Reopen Properties to try again.",
                -95 => "This filesystem does not expose native file permissions.",
                _ => "Could not inspect permissions. Reopen Properties to try again.",
            };
            ("Properties", detail)
        })
    }

    fn input(&mut self, size: (usize, usize), op: u64, a: u64, b: u64) -> Input<Action> {
        if matches!(op, WINDOW_CONFIGURE | WINDOW_RESET) {
            self.armed = None;
        }
        if op == WINDOW_CONFIGURE {
            self.resolve_visible_principals(rect(0, 0, size.0, size.1));
        }
        if self.keys.event(op, a, b) {
            return Input::None;
        }
        if self.event(size, op, a, b, self.keys.values()) {
            Input::Cancel
        } else if core::mem::take(&mut self.browse) {
            Input::Choose(Action::BrowseIcon)
        } else if let Some(error) = self.error.take() {
            Input::Choose(Action::Error(error))
        } else {
            Input::None
        }
    }
}
