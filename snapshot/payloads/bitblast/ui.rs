//! Native Bitblast controls. Rendering and pointer hit testing share rectangles.

use core::fmt::Write;
use gultall_text::{Font, Surface};

use super::{
    Activity, Disk, Function, PartitionEdit, Plan, Result, Setup, Stage, Text,
    accounts::Form,
    disk, role_at,
    size::{SizeInput, Unit},
    storage::Buffer,
    string,
};

pub(super) const BG: u32 = 0x07172d;
const PANEL: u32 = 0x10253e;
const BORDER: u32 = 0x42607f;
const INK: u32 = 0xeef4fb;
const DIM: u32 = 0xaac0d4;
const SELECTED: u32 = 0x124689;
const ACCENT: u32 = 0x0954c6;
const DARK_INK: u32 = 0xffffff;
const WARNING: u32 = 0xffe59c;
const DESTRUCTIVE: u32 = 0xecb441;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Key(u16),
    Slot(usize),
    PickDisk(usize),
    Disk(usize),
    Unit(Unit),
    AccountField(usize),
    AccountRow(usize),
    ScrollAccounts(bool),
    AddAccount,
    DeleteAccount,
    TogglePassword(usize),
    ToggleAutomatic,
    ChooseAutomatic,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Step {
    Welcome,
    Storage,
    Accounts,
    Review,
    Install,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AccountStep {
    Pending,
    Complete,
    Retain,
}

const RAIL: usize = 132;

pub(super) fn content_width(window: usize) -> usize {
    window - if window >= 800 { RAIL } else { 0 }
}

#[derive(Clone, Copy)]
pub(super) struct Rect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

impl Rect {
    pub const fn new(x: usize, y: usize, w: usize, h: usize) -> Self {
        Self { x, y, w, h }
    }

    pub(super) fn contains(self, x: usize, y: usize) -> bool {
        x >= self.x && x - self.x < self.w && y >= self.y && y - self.y < self.h
    }
}

pub(super) type Controls = Buffer<(Rect, Action)>;

#[derive(Clone, Copy)]
pub(super) enum Style {
    Normal,
    Primary,
    Selected,
}

pub(super) struct Frame<'a> {
    pub font: &'a mut Font,
    pub pixels: &'a mut [u32],
    pub width: usize,
    pub origin: usize,
    pub height: usize,
    pub controls: &'a mut Controls,
    pub focus: Option<usize>,
}

impl Frame<'_> {
    pub fn fill(&mut self, rect: Rect, color: u32) {
        let stride = self.width + self.origin;
        let right = rect.x.saturating_add(rect.w).min(self.width);
        if rect.x >= right {
            return;
        }
        for y in rect.y..rect.y.saturating_add(rect.h).min(self.height) {
            self.pixels[y * stride + self.origin + rect.x..y * stride + self.origin + right]
                .fill(color);
        }
    }

    pub fn text(
        &mut self,
        x: usize,
        y: usize,
        max: usize,
        px: u32,
        text: &str,
        color: u32,
    ) -> Result<()> {
        if x >= self.width || y > self.height {
            return Ok(());
        }
        let max = max.min(self.width - x) as i64;
        let mut surface = Surface::new(
            self.pixels,
            self.width + self.origin,
            self.height,
            self.width + self.origin,
        )?;
        let text = if (self.font.measure(px, text)? + 63) / 64 <= max {
            text
        } else {
            let mut width = 0;
            let mut end = 0;
            for (i, c) in text.char_indices() {
                width += i64::from(self.font.advance(px, c)?);
                if (width + 63) / 64 > max {
                    break;
                }
                end = i + c.len_utf8();
            }
            &text[..end]
        };
        surface.draw_line(
            self.font,
            px,
            ((x + self.origin) as i64, y as i64),
            text,
            color,
        )?;
        Ok(())
    }

    fn formatted(
        &mut self,
        x: usize,
        y: usize,
        max: usize,
        value: core::fmt::Arguments<'_>,
        color: u32,
    ) -> Result<()> {
        let mut text = Text::<240>::new();
        text.write_fmt(value).map_err(|_| -75)?;
        self.text(x, y, max, 15, text.text(), color)
    }

    pub fn header(&mut self, step: &str, title: &str) -> Result<()> {
        self.text(20, 31, self.width.saturating_sub(40), 23, title, INK)?;
        self.text(21, 54, self.width.saturating_sub(42), 14, step, DIM)?;
        self.fill(Rect::new(16, 68, self.width.saturating_sub(32), 1), BORDER);
        Ok(())
    }

    fn art(&mut self, x: usize, y: usize, width: usize, bytes: &[u8]) {
        let stride = self.width + self.origin;
        for (row, data) in bytes
            .chunks_exact(width * 3)
            .enumerate()
            .take(self.height.saturating_sub(y))
        {
            for (col, rgb) in data
                .as_chunks::<3>()
                .0
                .iter()
                .enumerate()
                .take(self.width.saturating_sub(x))
            {
                self.pixels[(y + row) * stride + self.origin + x + col] =
                    u32::from_be_bytes([0, rgb[0], rgb[1], rgb[2]]);
            }
        }
    }

    pub fn rail(&mut self, active: Step, accounts: AccountStep) -> Result<()> {
        let content = content_width(self.width);
        if content == self.width {
            return Ok(());
        }
        let w = RAIL;
        self.fill(Rect::new(0, 0, w, self.height), 0x0b2141);
        self.art(
            0,
            self.height.saturating_sub(121),
            w,
            include_bytes!("art/mountains.rgb"),
        );
        for (i, (step, label)) in [
            (Step::Welcome, "1. Install options"),
            (Step::Storage, "2. Storage layout"),
            (
                Step::Accounts,
                if accounts == AccountStep::Retain {
                    "3. Keep accounts"
                } else {
                    "3. User accounts"
                },
            ),
            (Step::Review, "4. Review & confirm"),
            (Step::Install, "5. Install"),
        ]
        .iter()
        .enumerate()
        {
            let y = 12 + 40 * i;
            let skipped = *step == Step::Accounts && accounts == AccountStep::Retain;
            let completed =
                *step < active && (*step != Step::Accounts || accounts == AccountStep::Complete);
            if *step == active {
                self.fill(Rect::new(3, y, 126, 32), ACCENT);
            }
            if skipped {
                self.fill(Rect::new(10, y + 16, 10, 2), DIM);
            } else {
                self.step_icon(9, y + 10, completed, *step == active);
            }
            self.text(25, y + 21, 103, 11, label, if skipped { DIM } else { INK })?;
        }
        self.fill(Rect::new(w - 1, 0, 1, self.height), BORDER);
        self.origin = w;
        self.width -= w;
        Ok(())
    }

    // The bundled font has no check-mark glyph. Draw the same status lamp in
    // the navigation rail and worker checklist, including its checked shape.
    fn step_icon(&mut self, x: usize, y: usize, checked: bool, active: bool) {
        let color = if checked {
            0x48bb42
        } else if active {
            0x81baff
        } else {
            DIM
        };
        for dy in 0..13i32 {
            for dx in 0..13i32 {
                let r = (dx - 6) * (dx - 6) + (dy - 6) * (dy - 6);
                if r <= 36 && (checked || r >= 22 || (active && r <= 4)) {
                    self.fill(Rect::new(x + dx as usize, y + dy as usize, 1, 1), color);
                }
            }
        }
        if checked {
            for (dx, dy) in [(3, 6), (4, 7), (5, 8), (6, 7), (7, 6), (8, 5), (9, 4)] {
                self.fill(Rect::new(x + dx, y + dy, 1, 2), INK);
            }
        }
    }

    fn card(&mut self, rect: Rect, title: &str, lines: &[&str], warning: bool) -> Result<()> {
        self.panel(rect);
        self.fill(
            Rect::new(rect.x + 1, rect.y + 1, rect.w - 2, 29),
            if warning { 0x57441b } else { 0x1c3858 },
        );
        let ink = if warning { WARNING } else { INK };
        self.text(rect.x + 12, rect.y + 21, rect.w - 24, 16, title, ink)?;
        for (i, line) in lines.iter().enumerate() {
            self.text(
                rect.x + 12,
                rect.y + 53 + i * 22,
                rect.w - 24,
                14,
                line,
                INK,
            )?;
        }
        Ok(())
    }

    pub fn footer(&mut self) -> usize {
        let y = self.height.saturating_sub(54);
        self.fill(Rect::new(0, y, self.width, 54), PANEL);
        self.fill(Rect::new(0, y, self.width, 1), BORDER);
        y + 10
    }

    fn panel(&mut self, rect: Rect) {
        self.fill(rect, BORDER);
        self.fill(
            Rect::new(
                rect.x + 1,
                rect.y + 1,
                rect.w.saturating_sub(2),
                rect.h.saturating_sub(2),
            ),
            PANEL,
        );
    }

    pub fn target(&mut self, rect: Rect, action: Action) -> Result<()> {
        if self.focus == Some(self.controls.len()) {
            self.fill(Rect::new(rect.x, rect.y, rect.w, 2), ACCENT);
            self.fill(
                Rect::new(rect.x, rect.y + rect.h.saturating_sub(2), rect.w, 2),
                ACCENT,
            );
        }
        self.controls
            .reserve(self.controls.len().checked_add(1).ok_or(-12)?)?;
        self.controls.push((
            Rect {
                x: rect.x + self.origin,
                ..rect
            },
            action,
        ));
        Ok(())
    }

    pub fn button(
        &mut self,
        rect: Rect,
        label: &str,
        action: Option<Action>,
        style: Style,
    ) -> Result<()> {
        let (color, ink) = match (action.is_some(), style) {
            (false, _) => (BG, DIM),
            (_, Style::Normal) => (PANEL, INK),
            (_, Style::Primary) => (ACCENT, DARK_INK),
            (_, Style::Selected) => (SELECTED, INK),
        };
        self.fill(rect, BORDER);
        self.fill(
            Rect::new(
                rect.x + 1,
                rect.y + 1,
                rect.w.saturating_sub(2),
                rect.h.saturating_sub(2),
            ),
            color,
        );
        if action.is_some() {
            self.fill(
                Rect::new(rect.x + 1, rect.y + 1, rect.w.saturating_sub(2), 2),
                if matches!(style, Style::Primary) {
                    0x5599ff
                } else {
                    BORDER
                },
            );
        }
        let label_width = ((self.font.measure(15, label)?.max(0) + 63) / 64) as usize;
        let x = rect.x + (rect.w.saturating_sub(label_width) / 2).max(6);
        self.text(
            x,
            rect.y + rect.h / 2 + 5,
            rect.w.saturating_sub(x - rect.x + 4),
            15,
            label,
            ink,
        )?;
        if let Some(action) = action {
            self.target(rect, action)?;
        }
        Ok(())
    }

    pub fn key(
        &mut self,
        x: usize,
        y: usize,
        w: usize,
        label: &str,
        key: u16,
        style: Style,
    ) -> Result<()> {
        self.button(Rect::new(x, y, w, 34), label, Some(Action::Key(key)), style)
    }

    pub fn warning(&mut self, y: usize, text: &str) -> Result<()> {
        self.fill(
            Rect::new(24, y, self.width.saturating_sub(48), 29),
            0x392e18,
        );
        self.fill(Rect::new(24, y, 3, 29), DESTRUCTIVE);
        self.text(35, y + 19, self.width.saturating_sub(70), 15, text, WARNING)
    }

    pub fn rows(&mut self, lines: &[Text<200>], scroll: usize, top: usize) -> Result<usize> {
        self.rows_until(lines, scroll, top, self.height.saturating_sub(64))
    }

    fn rows_until(
        &mut self,
        lines: &[Text<200>],
        scroll: usize,
        top: usize,
        bottom: usize,
    ) -> Result<usize> {
        let rows = bottom.saturating_sub(top) / 25;
        for (i, row) in lines.iter().skip(scroll).take(rows).enumerate() {
            let y = top + i * 25;
            if i % 2 == 0 {
                self.fill(Rect::new(24, y, self.width.saturating_sub(48), 25), PANEL);
            }
            let text = row.text();
            let color = if text.contains("delete partition") || text.contains("failed capacity") {
                WARNING
            } else {
                INK
            };
            self.text(34, y + 17, self.width.saturating_sub(68), 15, text, color)?;
        }
        Ok(rows)
    }

    pub fn page_buttons(
        &mut self,
        y: usize,
        scroll: usize,
        rows: usize,
        total: usize,
    ) -> Result<()> {
        for (x, label, enabled, key) in [
            (124, "Up", scroll > 0, 103),
            (182, "Down", scroll + rows < total, 108),
        ] {
            self.button(
                Rect::new(x, y, 54, 34),
                label,
                enabled.then_some(Action::Key(key)),
                Style::Normal,
            )?;
        }
        Ok(())
    }
}

pub(super) fn capacity(sectors: u64) -> Text<36> {
    let bytes = u128::from(sectors) * 512;
    let (scale, label) = if bytes >= 1_000_000_000 {
        (1_000_000_000, "GB")
    } else {
        (1_000_000, "MB")
    };
    let mut label_text = Text::new();
    let _ = write!(
        label_text,
        "{}.{:02} {label}",
        bytes / scale,
        bytes % scale * 100 / scale
    );
    label_text
}

pub(super) fn welcome(frame: &mut Frame<'_>) -> Result<()> {
    frame.header(
        "Install Gultall or replace an existing installation.",
        "Welcome to the Gultall Installer",
    )?;
    if frame.width >= 680 {
        frame.art(frame.width - 232, 0, 226, include_bytes!("art/banner.rgb"));
    }
    let col = (frame.width - 58) / 2;
    let right = 34 + col;
    frame.card(
        Rect::new(24, 84, col, 106),
        "What this program does",
        &[
            "Prepare partitions, install Gultall,",
            "and configure the system to boot.",
        ],
        false,
    )?;
    frame.card(
        Rect::new(24, 200, col, 116),
        "Installation options",
        &[
            "Create a fresh installation, or replace",
            "an existing Gultall system and keep",
            "its dedicated data partition.",
        ],
        false,
    )?;
    frame.card(
        Rect::new(right, 84, col, 164),
        "This can be destructive",
        &[
            "The installer can replace a partition map,",
            "format filesystems and overwrite an OS.",
            "Back up important files before continuing.",
        ],
        true,
    )?;
    frame.card(
        Rect::new(right, 258, col, 100),
        "Before you install",
        &[
            "Check the model and size of each target.",
            "Review every change before installing.",
        ],
        false,
    )?;
    if frame.height >= 504 {
        frame.card(
            Rect::new(24, 326, col, 116),
            "How to use it",
            &[
                "1   Choose disks and partition roles.",
                "2   Add accounts for a fresh install.",
                "3   Review, confirm and install Gultall.",
            ],
            false,
        )?;
    }
    let y = frame.footer();
    frame.key(frame.width - 266, y, 100, "Cancel", 1, Style::Normal)?;
    frame.key(frame.width - 154, y, 130, "Continue  →", 28, Style::Primary)
}

pub(super) fn setup(
    frame: &mut Frame<'_>,
    setup: &Setup,
    disks: &[Disk],
    problem: Option<&str>,
    suggested: Option<&Plan>,
    required: &super::Required,
) -> Result<()> {
    frame.header(
        "Select target disks and set partition sizes.",
        "Install Gultall — Storage and Partitions",
    )?;
    let left = ((frame.width - 60) * 34 / 100).max(217);
    let x = left + 34;
    let w = frame.width - x - 24;
    let bottom = frame.height - 67;
    let card_height = (bottom - 84) / 2;
    for (role, index, title) in [
        (0, setup.boot, "System disk  ·  EFI and /"),
        (1, setup.data, "Data disk  ·  /data"),
    ] {
        let disk = &disks[index];
        let y = 84 + role * card_height;
        frame.panel(Rect::new(24, y, left, card_height - 6));
        frame.fill(Rect::new(25, y + 1, left - 2, 27), 0x1c3858);
        frame.text(36, y + 20, left - 24, 15, title, INK)?;
        frame.formatted(
            36,
            y + 50,
            left - 24,
            format_args!(
                "/dev/{}    {}",
                string(disk.name()),
                capacity(disk.info.blocks).text()
            ),
            INK,
        )?;
        if card_height >= 178 {
            frame.formatted(
                36,
                y + 71,
                left - 24,
                format_args!(
                    "{}   PCI {}",
                    string(&disk.info.model),
                    Function(disk.info.function)
                ),
                DIM,
            )?;
        }
        let bw = left - 24;
        let cy = y + card_height - 87;
        frame.button(
            Rect::new(36, cy, bw, 31),
            "Choose disk…",
            (disks.len() > 1).then_some(Action::PickDisk(role)),
            Style::Normal,
        )?;
        if role == 1 && setup.data == setup.boot {
            frame.text(36, cy + 56, bw, 14, "On the system disk", DIM)?;
        } else {
            let erase = setup.erase[role];
            frame.button(
                Rect::new(36, cy + 37, bw, 31),
                if erase {
                    "Replace partitions"
                } else {
                    "Use free space"
                },
                Some(Action::Key(if role == 0 { 18 } else { 20 })),
                if erase {
                    Style::Selected
                } else {
                    Style::Normal
                },
            )?;
        }
    }
    frame.panel(Rect::new(x, 84, w, bottom - 84));
    frame.fill(Rect::new(x + 1, 85, w - 2, 27), 0x1c3858);
    frame.text(x + 12, 104, w - 24, 16, "Suggested partition layout", INK)?;
    let mut y = 121;
    if let Some(plan) = suggested {
        for draft in plan.drafts() {
            map(frame, x + 12, y, w - 24, draft, &disks[draft.disk])?;
            y += 52;
        }
        frame.fill(Rect::new(x + 12, y, w - 24, 25), 0x1c3858);
        for (offset, label) in [(0, "Mount"), (w / 3, "File system"), (2 * w / 3, "Size")] {
            frame.text(x + 20 + offset, y + 18, w / 3 - 20, 14, label, DIM)?;
        }
        y += 27;
        for draft in plan.drafts() {
            for (slot, e) in draft.table.iter().enumerate() {
                if let Some(role) = role_at(draft, slot) {
                    for (offset, label) in [
                        (0, role),
                        (w / 3, if role == "EFI" { "FAT32" } else { "ext4" }),
                        (2 * w / 3, capacity(e.last - e.first + 1).text()),
                    ] {
                        frame.text(x + 20 + offset, y + 16, w / 3 - 20, 14, label, INK)?;
                    }
                    y += 21;
                }
            }
        }
        if y + 64 <= bottom - 50 && problem.is_none() {
            frame.fill(Rect::new(x + 12, y + 8, w - 24, 24), 0x1c3858);
            frame.text(x + 20, y + 25, w - 40, 14, "Release requirements", INK)?;
            frame.formatted(
                x + 20,
                y + 51,
                w - 40,
                format_args!(
                    "EFI {}   ·   Root {} blocks   ·   Data {} blocks",
                    capacity(required.esp / 512).text(),
                    required.root.blocks,
                    required.data.blocks
                ),
                DIM,
            )?;
            if y + 83 <= bottom - 50
                && let Some(draft) = plan.drafts().find(|d| d.needs_replacement(&disks[d.disk]))
            {
                frame.formatted(
                    x + 20,
                    y + 77,
                    w - 40,
                    format_args!(
                        "/dev/{} needs an explicit partition map replacement.",
                        string(disks[draft.disk].name())
                    ),
                    WARNING,
                )?;
            }
        }
    } else {
        frame.text(
            x + 12,
            y + 16,
            w - 24,
            14,
            "The suggested partitions do not fit.",
            WARNING,
        )?;
    }
    let bw = (w - 34) / 2;
    for (i, role, key) in [(0, "Root", 19), (1, "Data", 33)] {
        let mut label = Text::<64>::new();
        write!(label, "{role}   {}…", capacity(setup.size[i] / 512).text()).map_err(|_| -75)?;
        frame.key(
            x + 12 + i * (bw + 10),
            bottom - 45,
            bw,
            label.text(),
            key,
            Style::Normal,
        )?;
    }
    if let Some(reason) = problem {
        frame.warning(bottom - 80, reason)?;
    }
    let y = frame.footer();
    frame.key(24, y, 72, "Back", 1, Style::Normal)?;
    frame.key(104, y, 160, "Custom partitioning", 25, Style::Normal)?;
    frame.key(272, y, 158, "Find existing Gultall", 37, Style::Normal)?;
    frame.key(
        frame.width.saturating_sub(187),
        y,
        163,
        "Set up accounts",
        28,
        Style::Primary,
    )
}

fn map(
    frame: &mut Frame<'_>,
    x: usize,
    y: usize,
    span: usize,
    draft: &disk::Draft,
    disk: &Disk,
) -> Result<()> {
    frame.formatted(
        x,
        y + 16,
        span,
        format_args!(
            "Partition layout — /dev/{}    {}    {}",
            string(disk.name()),
            capacity(disk.info.blocks).text(),
            string(&disk.info.model)
        ),
        INK,
    )?;
    frame.fill(Rect::new(x, y + 23, span, 22), 0x48576c);
    let point = |sector: u64| {
        (u128::from(sector) * span as u128 / u128::from(disk.info.blocks.max(1))).min(span as u128)
            as usize
    };
    for (slot, e) in draft
        .table
        .iter()
        .enumerate()
        .filter(|(_, e)| e.kind != [0; 16])
    {
        let left = point(e.first);
        let w = point(e.last.saturating_add(1)).saturating_sub(left).max(1);
        let role = role_at(draft, slot).unwrap_or("Retained");
        let color = match role {
            "EFI" => 0x298739,
            "/" => 0x095bc8,
            "/data" | "/data retained" => 0x873cb2,
            _ => 0x516882,
        };
        frame.fill(
            Rect::new(x + left, y + 23, w.saturating_sub(1).max(1), 22),
            color,
        );
        if w >= 30 {
            frame.text(x + 4 + left, y + 39, w - 8, 13, role, INK)?;
        }
    }
    Ok(())
}

pub(super) fn disk_picker(
    frame: &mut Frame<'_>,
    setup: &Setup,
    disks: &[Disk],
    role: usize,
    top: usize,
) -> Result<usize> {
    let current = if role == 0 { setup.boot } else { setup.data };
    frame.header(
        "Storage setup",
        if role == 0 {
            "Select the system disk"
        } else {
            "Select the data disk"
        },
    )?;
    let span = frame.width.saturating_sub(48);
    let rows = frame.height.saturating_sub(146).div_euclid(54).max(1);
    for (index, disk) in disks.iter().enumerate().skip(top).take(rows) {
        let y = 84 + (index - top) * 54;
        let rect = Rect::new(24, y, span, 50);
        frame.fill(rect, if index == current { SELECTED } else { PANEL });
        frame.formatted(
            36,
            y + 19,
            span.saturating_sub(24),
            format_args!(
                "/dev/{}   {}   {}",
                string(disk.name()),
                capacity(disk.info.blocks).text(),
                string(&disk.info.model)
            ),
            INK,
        )?;
        frame.formatted(
            36,
            y + 38,
            span.saturating_sub(24),
            format_args!(
                "PCI {}   Serial {}{}",
                Function(disk.info.function),
                string(&disk.info.serial),
                if role == 1 && index == setup.boot {
                    "   Same as system disk"
                } else {
                    ""
                },
            ),
            DIM,
        )?;
        frame.target(rect, Action::Disk(index))?;
    }
    let y = frame.footer();
    frame.key(24, y, 86, "Cancel", 1, Style::Normal)?;
    frame.page_buttons(y, top, rows, disks.len())?;
    Ok(rows)
}

pub(super) fn size_dialog(frame: &mut Frame<'_>, title: &str, input: &SizeInput) -> Result<()> {
    frame.header("Partition size", title)?;
    frame.panel(Rect::new(24, 91, frame.width.saturating_sub(48), 125));
    frame.text(
        38,
        116,
        360,
        15,
        "Enter a size, for example 64 GB or 1.5 GiB",
        DIM,
    )?;
    frame.fill(Rect::new(38, 129, frame.width.saturating_sub(76), 44), BG);
    frame.fill(
        Rect::new(38, 171, frame.width.saturating_sub(76), 2),
        ACCENT,
    );
    if input.selected {
        let extent = ((frame.font.measure(24, input.text.text())?.max(0) + 63) / 64) as usize;
        frame.fill(Rect::new(46, 137, extent + 6, 30), SELECTED);
    }
    frame.text(
        49,
        160,
        frame.width.saturating_sub(98),
        24,
        input.text.text(),
        INK,
    )?;
    if let Some(bytes) = input.bytes() {
        frame.formatted(
            38,
            198,
            frame.width.saturating_sub(76),
            format_args!("{} bytes · {} sectors", bytes, bytes / 512),
            DIM,
        )?;
    }
    for (i, unit) in Unit::ALL.into_iter().enumerate() {
        frame.button(
            Rect::new(24 + i * 95, 235, 84, 34),
            unit.label(),
            Some(Action::Unit(unit)),
            if Some(unit) == input.displayed_unit() {
                Style::Selected
            } else {
                Style::Normal
            },
        )?;
    }
    let y = frame.footer();
    frame.key(24, y, 92, "Cancel", 1, Style::Normal)?;
    frame.button(
        Rect::new(frame.width.saturating_sub(142), y, 118, 34),
        "Apply size",
        input.bytes().map(|_| Action::Key(28)),
        Style::Primary,
    )
}

pub(super) fn partition_slots(
    table: &disk::Table,
) -> ([usize; gultall_syscall::GPT_ENTRIES], usize) {
    let mut slots = [0usize; gultall_syscall::GPT_ENTRIES];
    let mut count = 0;
    for (i, entry) in table.iter().enumerate().filter(|(_, e)| e.kind != [0; 16]) {
        let at = slots[..count].partition_point(|&slot| table[slot].first < entry.first);
        slots.copy_within(at..count, at + 1);
        slots[at] = i;
        count += 1;
    }
    if let Some(empty) = table.iter().position(|e| e.kind == [0; 16]) {
        slots[count] = empty;
        count += 1;
    }
    (slots, count)
}

pub(super) fn partitions(
    frame: &mut Frame<'_>,
    edit: &PartitionEdit,
    plan: &Plan,
    disks: &[Disk],
    accounts_approved: bool,
) -> Result<()> {
    frame.header("Storage setup", "Custom partitioning")?;
    let draft = if edit.second {
        plan.second.as_ref().unwrap()
    } else {
        &plan.boot
    };
    let disk = &disks[draft.disk];
    let mut label = Text::<80>::new();
    write!(
        label,
        "System disk  /dev/{}",
        string(disks[plan.boot.disk].name())
    )
    .map_err(|_| -75)?;
    frame.button(
        Rect::new(24, 84, 190, 32),
        label.text(),
        edit.second.then_some(Action::Key(105)),
        Style::Selected,
    )?;
    if let Some(second) = &plan.second {
        let mut label = Text::<80>::new();
        write!(
            label,
            "Data disk  /dev/{}",
            string(disks[second.disk].name())
        )
        .map_err(|_| -75)?;
        frame.button(
            Rect::new(226, 84, 190, 32),
            label.text(),
            (!edit.second).then_some(Action::Key(106)),
            Style::Selected,
        )?;
    }
    let span = frame.width.saturating_sub(48);
    let extent = u128::from(disk.bounds.last.saturating_add(1)).max(1);
    frame.fill(Rect::new(24, 130, span, 13), BORDER);
    for (slot, entry) in draft
        .table
        .iter()
        .enumerate()
        .filter(|(_, e)| e.kind != [0; 16])
    {
        let point = |sector| ((u128::from(sector) * span as u128 / extent) as usize).min(span);
        let start = point(entry.first);
        let end = point(entry.last.saturating_add(1));
        let width = end
            .saturating_sub(start)
            .max(1)
            .min(span.saturating_sub(start));
        let rect = Rect::new(24 + start, 130, width, 13);
        frame.fill(
            rect,
            if slot == edit.slot {
                ACCENT
            } else if entry.id == [0; 16] {
                0x3264a0
            } else {
                0x536a82
            },
        );
    }
    frame.formatted(
        24,
        164,
        span,
        format_args!(
            "{}   {}   PCI {}",
            string(&disk.info.model),
            capacity(disk.info.blocks).text(),
            Function(disk.info.function)
        ),
        DIM,
    )?;
    frame.fill(Rect::new(24, 174, span, 28), PANEL);
    let columns = [35, 180, 330, 486];
    for (x, label) in columns
        .into_iter()
        .zip(["Partition", "Size", "Type", "Use for"])
    {
        frame.text(x, 193, 130, 14, label, DIM)?;
    }
    let (slots, count) = partition_slots(&draft.table);
    let rows = frame.height.saturating_sub(376).div_euclid(25).max(2);
    let free = draft
        .table
        .iter()
        .filter(|entry| entry.kind != [0; 16])
        .fold(
            disk.bounds.last.saturating_sub(disk.bounds.first) + 1,
            |free, entry| free.saturating_sub(entry.last.saturating_sub(entry.first) + 1),
        );
    let active = slots[..count].iter().position(|&slot| slot == edit.slot);
    let top = active.map_or(0, |index| index.saturating_sub(rows - 1));
    for (row, &slot) in slots[..count].iter().skip(top).take(rows).enumerate() {
        let y = 204 + row * 25;
        let entry = &draft.table[slot];
        let rect = Rect::new(24, y, span, 24);
        if slot == edit.slot || row % 2 == 0 {
            frame.fill(rect, if slot == edit.slot { SELECTED } else { PANEL });
        }
        if entry.kind == [0; 16] {
            frame.text(35, y + 17, 140, 15, "Unallocated space", DIM)?;
            frame.text(180, y + 17, 145, 15, capacity(free).text(), DIM)?;
        } else {
            frame.formatted(35, y + 17, 135, format_args!("Partition {}", slot + 1), INK)?;
            frame.text(
                180,
                y + 17,
                145,
                15,
                capacity(entry.last.saturating_sub(entry.first) + 1).text(),
                INK,
            )?;
            let kind = if entry.kind == disk::ESP {
                "EFI"
            } else if entry.kind == disk::LINUX {
                "Linux"
            } else {
                "Other"
            };
            frame.text(330, y + 17, 150, 15, kind, INK)?;
            frame.text(
                486,
                y + 17,
                140,
                15,
                role_at(draft, slot).unwrap_or("Unassigned"),
                INK,
            )?;
        }
        frame.target(rect, Action::Slot(slot))?;
    }
    let y = 206 + rows * 25;
    let entry = &draft.table[edit.slot];
    if entry.kind != [0; 16] {
        if entry.id == [0; 16] {
            frame.formatted(
                24,
                y + 16,
                span,
                format_args!("LBA {}–{}   New partition", entry.first, entry.last),
                DIM,
            )?;
        } else {
            frame.formatted(
                24,
                y + 16,
                span,
                format_args!(
                    "LBA {}–{}   PARTUUID {}",
                    entry.first,
                    entry.last,
                    super::Guid(entry.id)
                ),
                DIM,
            )?;
        }
    }
    let y = y + 37;
    for (x, label, enabled, key) in [
        (24, "Add Linux", true, 30),
        (132, "Add EFI", !edit.second, 18),
        (
            240,
            "Resize new",
            entry.kind != [0; 16] && entry.id == [0; 16],
            19,
        ),
        (348, "Delete", entry.kind != [0; 16], 32),
    ] {
        frame.button(
            Rect::new(x, y, 100, 34),
            label,
            enabled.then_some(Action::Key(key)),
            Style::Normal,
        )?;
    }
    for (x, label, enabled, key) in [
        (24, "Use as EFI", !edit.second && entry.kind == disk::ESP, 2),
        (
            132,
            "Use as /",
            !edit.second && entry.kind == disk::LINUX,
            3,
        ),
        (
            240,
            "Use as /data",
            (edit.second || plan.second.is_none()) && entry.kind == disk::LINUX,
            4,
        ),
    ] {
        frame.button(
            Rect::new(x, y + 41, 100, 34),
            label,
            enabled.then_some(Action::Key(key)),
            Style::Normal,
        )?;
    }
    if edit.error != 0 {
        let message = if edit.error == -13 {
            "Existing partitions cannot be resized."
        } else if edit.error == -28 {
            "The requested partition does not fit."
        } else {
            "That operation could not be applied."
        };
        frame.text(
            356,
            y + 63,
            frame.width.saturating_sub(380),
            15,
            message,
            WARNING,
        )?;
    }
    let y = frame.footer();
    frame.key(
        24,
        y,
        136,
        if accounts_approved {
            "Back to review"
        } else {
            "Set up accounts"
        },
        28,
        Style::Primary,
    )?;
    frame.button(
        Rect::new(176, y, 82, 34),
        "Previous",
        Some(Action::Key(103)),
        Style::Normal,
    )?;
    frame.button(
        Rect::new(266, y, 82, 34),
        "Next",
        Some(Action::Key(108)),
        Style::Normal,
    )
}

pub(super) fn review(
    frame: &mut Frame<'_>,
    lines: &[Text<200>],
    scroll: usize,
    plan: &Plan,
    disks: &[Disk],
    problem: bool,
    confirm: bool,
) -> Result<usize> {
    let reinstall = plan.reinstall;
    frame.header(
        if reinstall {
            "Replace system, keep existing data"
        } else {
            "Fresh installation"
        },
        "Review & Confirm",
    )?;
    let mut rail = 78;
    let column = (frame.width - 60) / 3;
    let data = plan.second.as_ref().unwrap_or(&plan.boot);
    for (i, (label, draft, slot)) in [
        ("EFI boot files", &plan.boot, plan.boot.roles.esp),
        ("System root  /", &plan.boot, plan.boot.roles.root),
        (
            if reinstall {
                "Keep existing  /data"
            } else {
                "User files  /data"
            },
            data,
            data.roles.data.or(data.roles.keep),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let x = 24 + i * (column + 6);
        frame.panel(Rect::new(x, rail, column, 49));
        frame.text(x + 8, rail + 19, column - 16, 14, label, DIM)?;
        if let Some(slot) = slot {
            let entry = &draft.table[slot];
            frame.formatted(
                x + 8,
                rail + 39,
                column - 16,
                format_args!(
                    "{}p{}   {}",
                    string(disks[draft.disk].name()),
                    slot + 1,
                    capacity(entry.last - entry.first + 1).text()
                ),
                INK,
            )?;
        } else {
            frame.text(x + 8, rail + 39, column - 16, 14, "Unassigned", WARNING)?;
        }
    }
    rail += 55;
    for draft in plan.drafts() {
        map(frame, 24, rail, frame.width - 48, draft, &disks[draft.disk])?;
        rail += 52;
    }
    frame.warning(
        rail,
        if reinstall {
            "This build may be incompatible with your existing data."
        } else {
            "Data will be erased on partitions marked for formatting or deletion."
        },
    )?;
    rail += 34;
    if reinstall {
        frame.text(
            35,
            rail + 16,
            frame.width - 60,
            14,
            "If you continue, you are responsible for the resulting system.",
            WARNING,
        )?;
        rail += 24;
    }
    let ack = frame.height - 96;
    frame.panel(Rect::new(24, ack, frame.width - 48, 34));
    frame.fill(Rect::new(32, ack + 5, 24, 24), BORDER);
    frame.fill(
        Rect::new(33, ack + 6, 22, 22),
        if problem {
            BG
        } else if confirm {
            ACCENT
        } else {
            PANEL
        },
    );
    if confirm {
        frame.step_icon(38, ack + 10, true, false);
    }
    frame.text(
        66,
        ack + 22,
        frame.width - 96,
        14,
        "I understand the selected disks will be modified as reviewed.",
        INK,
    )?;
    if !problem {
        frame.target(Rect::new(24, ack, frame.width - 48, 34), Action::Key(57))?;
    }
    let rows = frame.rows_until(lines, scroll, rail, ack - 4)?;
    let y = frame.footer();
    frame.key(
        24,
        y,
        86,
        if confirm { "Cancel" } else { "Back" },
        1,
        Style::Normal,
    )?;
    frame.page_buttons(y, scroll, rows, lines.len())?;
    if !confirm && !reinstall {
        frame.key(240, y, 133, "Edit partitions", 25, Style::Normal)?;
    }
    frame.button(
        Rect::new(frame.width - 180, y, 156, 34),
        "Install Gultall",
        (confirm && !problem).then_some(Action::Key(21)),
        Style::Primary,
    )?;
    Ok(rows)
}

pub(super) fn status(
    frame: &mut Frame<'_>,
    step: &str,
    title: &str,
    lines: &[Text<200>],
    scroll: usize,
    action: &'static str,
) -> Result<()> {
    frame.header(step, title)?;
    if title == "Installation complete" || title == "Installation stopped" {
        let color = if title == "Installation complete" {
            ACCENT
        } else {
            DESTRUCTIVE
        };
        frame.fill(Rect::new(24, 72, frame.width.saturating_sub(48), 3), color);
    }
    let rows = frame.rows(lines, scroll, 84)?;
    let y = frame.footer();
    if !action.is_empty() {
        frame.key(24, y, 92, action, 1, Style::Normal)?;
        frame.page_buttons(y, scroll, rows, lines.len())?;
    }
    Ok(())
}

fn account_card(frame: &mut Frame<'_>, rect: Rect, title: &str) -> Result<()> {
    frame.panel(rect);
    frame.fill(
        Rect::new(rect.x + 1, rect.y + 1, rect.w - 2, rect.h - 2),
        0x0b1d32,
    );
    frame.fill(Rect::new(rect.x + 1, rect.y + 1, rect.w - 2, 29), 0x1c3858);
    frame.text(rect.x + 12, rect.y + 21, rect.w - 24, 17, title, INK)
}

fn avatar(frame: &mut Frame<'_>, x: usize, y: usize, owner: bool) {
    let (light, dark) = if owner {
        (0x9ddcff, 0x348cca)
    } else {
        (0xffde91, 0xdf9227)
    };
    for dy in 0..22i32 {
        for dx in 0..20i32 {
            let distance = (dx - 9) * (dx - 9);
            if distance + (dy - 5) * (dy - 5) <= 25
                || (dy >= 11 && distance + (dy - 20) * (dy - 20) <= 81)
            {
                frame.fill(
                    Rect::new(x + dx as usize, y + dy as usize, 1, 1),
                    if dx < 11 { light } else { dark },
                );
            }
        }
    }
}

fn password_eye(frame: &mut Frame<'_>, rect: Rect, field: usize, visible: bool) -> Result<()> {
    frame.button(
        rect,
        "",
        Some(Action::TogglePassword(field)),
        if visible {
            Style::Selected
        } else {
            Style::Normal
        },
    )?;
    let x = rect.x + 6;
    let y = rect.y + 9;
    for (dy, inset) in [5, 3, 2, 1, 0, 1, 2, 3, 5].into_iter().enumerate() {
        if dy == 0 || dy == 8 {
            frame.fill(Rect::new(x + inset, y + dy, 16 - 2 * inset, 1), INK);
        } else {
            frame.fill(Rect::new(x + inset, y + dy, 2, 1), INK);
            frame.fill(Rect::new(x + 14 - inset, y + dy, 2, 1), INK);
        }
    }
    frame.fill(Rect::new(x + 6, y + 3, 4, 3), INK);
    if visible {
        for i in 0..12 {
            frame.fill(Rect::new(x + 2 + i, y + 9 - i * 10 / 12, 2, 1), INK);
        }
    }
    Ok(())
}

pub(super) fn accounts(frame: &mut Frame<'_>, form: &Form) -> Result<usize> {
    avatar(frame, 20, 16, false);
    avatar(frame, 34, 12, true);
    frame.text(
        65,
        32,
        frame.width - 85,
        23,
        "Install Gultall — User Accounts",
        INK,
    )?;
    frame.text(
        65,
        54,
        frame.width - 85,
        14,
        "Create local accounts. The first account will be the machine owner.",
        DIM,
    )?;
    frame.fill(Rect::new(16, 68, frame.width - 32, 1), BORDER);

    let bottom = frame.height - 88;
    let left = (frame.width - 44) / 2;
    let right = 28 + left;
    let other = frame.width - right - 16;
    let middle = 78 + (bottom - 78) * 58 / 100;
    let list = Rect::new(16, 78, left, middle - 78);
    let detail = Rect::new(right, list.y, other, list.h);
    let auto = Rect::new(list.x, middle + 10, left, bottom - middle - 10);
    let about = Rect::new(right, auto.y, other, auto.h);
    account_card(
        frame,
        list,
        if form.choosing_automatic {
            "Choose an automatic-login account"
        } else {
            "Accounts"
        },
    )?;
    account_card(
        frame,
        detail,
        if form.selected.is_some() {
            "Selected account details"
        } else {
            "New account details"
        },
    )?;
    account_card(frame, auto, "Automatic login")?;
    account_card(frame, about, "About accounts")?;

    let list_top = list.y + 37;
    let rows = (middle - 42 - list_top) / 31;
    let top = form.top.min(form.users.len().saturating_sub(rows));
    let highlighted = if form.choosing_automatic {
        form.automatic
    } else {
        form.selected
    };
    let list_area = Rect::new(26, list_top, left - 20, rows * 31);
    frame.fill(list_area, 0x07182b);
    if form.users.is_empty() {
        frame.text(
            37,
            list_top + 22,
            left - 40,
            14,
            "Add at least one local account.",
            DIM,
        )?;
    }
    for (i, user) in form.users.iter().enumerate().skip(top).take(rows) {
        let y = list_top + (i - top) * 31;
        let row = Rect::new(27, y + 1, left - 22, 29);
        if highlighted == Some(i) {
            frame.fill(row, ACCENT);
        }
        avatar(frame, 36, y + 4, i == 0);
        frame.text(65, y + 21, left - 187, 15, user.name.text(), INK)?;
        let badge = Rect::new(left - 102, y + 5, 108, 21);
        frame.fill(badge, if i == 0 { 0x3271a5 } else { 0x304761 });
        frame.text(
            badge.x + 8,
            y + 20,
            96,
            12,
            if i == 0 {
                "Machine owner"
            } else {
                "Ordinary account"
            },
            INK,
        )?;
        frame.target(row, Action::AccountRow(i))?;
    }
    let owner = form.selected.map_or(form.users.is_empty(), |i| i == 0);
    if let Some(i) = form.selected {
        frame.text(right + 13, detail.y + 58, other - 26, 15, "Username", DIM)?;
        frame.text(
            right + 13,
            detail.y + 82,
            other - 26,
            17,
            form.users[i].name.text(),
            INK,
        )?;
        frame.text(
            right + 13,
            detail.y + 114,
            other - 26,
            14,
            "Password set",
            DIM,
        )?;
    } else {
        for (index, label) in ["Username", "Password", "Confirm password"]
            .into_iter()
            .enumerate()
        {
            let y = detail.y + 39 + index * 34;
            frame.text(right + 12, y + 20, 123, 14, label, INK)?;
            let eye_width = if index == 0 || form.choosing_automatic {
                0
            } else {
                33
            };
            let rect = Rect::new(right + 137, y, other - 149 - eye_width, 28);
            frame.fill(
                rect,
                if index == form.field
                    && !form.choosing_automatic
                    && frame
                        .focus
                        .is_none_or(|index| index == frame.controls.len())
                {
                    0x55aaff
                } else {
                    BORDER
                },
            );
            frame.fill(Rect::new(rect.x + 2, y + 2, rect.w - 4, rect.h - 4), BG);
            if !form.choosing_automatic {
                frame.target(rect, Action::AccountField(index))?;
            }
            let text = if index == 0 {
                form.name.text()
            } else {
                form.password_text(index)
            };
            frame.text(rect.x + 8, y + 19, rect.w - 14, 14, text, INK)?;
        }
    }
    let action_y = middle - 36;
    frame.button(
        Rect::new(right + 12, action_y, 132, 27),
        if form.selected.is_some() {
            "New account…"
        } else {
            "Add Account"
        },
        (!form.choosing_automatic).then_some(Action::AddAccount),
        Style::Normal,
    )?;
    frame.text(
        right + 155,
        action_y + 19,
        other - 167,
        14,
        if owner {
            "Machine owner"
        } else {
            "Ordinary account"
        },
        DIM,
    )?;
    if form.selected.is_none() && !form.choosing_automatic {
        for field in 1..=2 {
            password_eye(
                frame,
                Rect::new(right + other - 40, detail.y + 39 + field * 34, 28, 28),
                field,
                form.password_visible(field),
            )?;
        }
    }
    frame.button(
        Rect::new(26, action_y, 132, 27),
        "Delete Account",
        (form.selected.is_some() && !form.choosing_automatic).then_some(Action::DeleteAccount),
        Style::Normal,
    )?;
    if form.users.len() > rows {
        for (x, label, forward, enabled) in [
            (left - 98, "Up", false, top != 0),
            (left - 45, "Down", true, top + rows < form.users.len()),
        ] {
            frame.button(
                Rect::new(x, action_y, 49, 27),
                label,
                enabled.then_some(Action::ScrollAccounts(forward)),
                Style::Normal,
            )?;
        }
    }

    let toggle = Rect::new(28, auto.y + 38, left - 24, 24);
    frame.fill(Rect::new(toggle.x, toggle.y + 2, 18, 18), BORDER);
    frame.fill(
        Rect::new(toggle.x + 2, toggle.y + 4, 14, 14),
        if form.automatic.is_some() { ACCENT } else { BG },
    );
    if form.automatic.is_some() {
        frame.step_icon(toggle.x + 3, toggle.y + 5, true, false);
    }
    if !form.users.is_empty() {
        frame.target(toggle, Action::ToggleAutomatic)?;
    }
    frame.text(
        toggle.x + 26,
        toggle.y + 17,
        toggle.w - 26,
        14,
        "Enable automatic login after installation",
        if form.users.is_empty() { DIM } else { INK },
    )?;
    let name = form.automatic.map_or("Off", |i| form.users[i].name.text());
    let mut label = Text::<80>::new();
    write!(label, "Account: {name}").map_err(|_| -75)?;
    frame.button(
        Rect::new(28, auto.y + 67, left - 24, 27),
        label.text(),
        form.automatic.map(|_| Action::ChooseAutomatic),
        if form.choosing_automatic {
            Style::Selected
        } else {
            Style::Normal
        },
    )?;
    let arrow = if form.automatic.is_some() { INK } else { DIM };
    for row in 0..5 {
        frame.fill(
            Rect::new(left - 15 + row, auto.y + 78 + row, 9 - 2 * row, 1),
            arrow,
        );
    }
    if auto.h >= 116 {
        frame.text(
            28,
            auto.y + 113,
            left - 24,
            13,
            "Optional. The owner can change this later.",
            DIM,
        )?;
    }
    for (i, text) in [
        "Each account has private files and settings.",
        "The machine owner can change automatic login.",
        "The built-in Administrator starts disabled.",
    ]
    .into_iter()
    .enumerate()
    {
        frame.text(right + 14, about.y + 50 + i * 21, other - 27, 13, text, DIM)?;
    }

    if let Some(error) = form.error {
        frame.warning(bottom + 3, error)?;
    }
    let y = frame.footer();
    let status = if form.choosing_automatic {
        "Select an account from the list."
    } else if form.users.is_empty() {
        "Add an account to continue."
    } else {
        ""
    };
    let space = frame.width - 392;
    if status.is_empty() {
        frame.formatted(
            18,
            y + 22,
            space,
            format_args!("{} configured", form.users.len()),
            INK,
        )?;
    } else {
        frame.text(18, y + 22, space, 14, status, DIM)?;
    }
    frame.key(
        frame.width - 365,
        y,
        164,
        "Back to Storage Layout",
        1,
        Style::Normal,
    )?;
    frame.button(
        Rect::new(frame.width - 193, y, 177, 34),
        "Continue to Review  →",
        (!form.users.is_empty() && !form.choosing_automatic).then_some(Action::Key(28)),
        Style::Primary,
    )?;
    Ok(rows)
}

pub(super) fn installation(
    frame: &mut Frame<'_>,
    plan: &Plan,
    disks: &[Disk],
    activity: Activity,
    done: bool,
    pending: bool,
) -> Result<()> {
    let Activity {
        stage,
        target,
        transfer,
    } = activity;
    let mut detail = Text::<200>::new();
    if done {
        detail.write_str("Detach the installer medium and boot the selected disk.")
    } else {
        match stage {
            Stage::Release | Stage::Prepare => detail.write_str(stage.label()),
            _ => write!(
                detail,
                "Active target /dev/{}",
                string(disks[target].name())
            ),
        }
        .map_err(|_| -75)?;
        if pending {
            detail.write_str("  •  Stop requested. Finishing the active stage.")
        } else {
            Ok(())
        }
    }
    .map_err(|_| -75)?;
    frame.header(
        detail.text(),
        if done {
            "Installation complete"
        } else {
            "Installing Gultall"
        },
    )?;
    let steps = [
        (Stage::Release, true),
        (Stage::Reserve, true),
        (Stage::Retained, plan.reinstall),
        (
            Stage::BootGpt,
            plan.boot.edit(&disks[plan.boot.disk]) != gultall_syscall::INSTALL_CURRENT_GPT,
        ),
        (
            Stage::DataGpt,
            plan.second
                .as_ref()
                .is_some_and(|d| d.edit(&disks[d.disk]) != gultall_syscall::INSTALL_CURRENT_GPT),
        ),
        (Stage::Data, !plan.reinstall),
        (Stage::Root, true),
        (Stage::Efi, true),
    ];
    let active_steps = steps.iter().filter(|(_, used)| *used);
    let completed = active_steps
        .clone()
        .filter(|(step, _)| *step < stage)
        .count();
    let fraction = if stage.transfers() { transfer } else { 0 };
    let percent = if done {
        100
    } else {
        ((completed as u64 * 100 + fraction) / active_steps.clone().count() as u64).min(99)
    };
    let span = frame.width.saturating_sub(48);
    frame.panel(Rect::new(24, 82, span, 65));
    frame.formatted(
        36,
        105,
        span.saturating_sub(24),
        format_args!("Overall progress    {percent}%"),
        INK,
    )?;
    frame.fill(Rect::new(36, 116, span.saturating_sub(24), 15), BORDER);
    frame.fill(
        Rect::new(
            36,
            116,
            span.saturating_sub(24) * percent as usize / 100,
            15,
        ),
        0x43c93c,
    );
    for (index, (n, _)) in active_steps.enumerate() {
        let y = 160 + index * 36;
        frame.panel(Rect::new(24, y, span, 34));
        if *n == stage {
            frame.fill(Rect::new(25, y + 1, span.saturating_sub(2), 32), SELECTED);
        }
        let (state, color) = if *n < stage {
            ("Completed", 0x77ef74)
        } else if *n == stage {
            ("In progress", INK)
        } else {
            ("Pending", DIM)
        };
        frame.step_icon(36, y + 10, *n < stage, *n == stage);
        frame.text(66, y + 22, span.saturating_sub(166), 15, n.label(), INK)?;
        if *n == stage && n.transfers() {
            if span >= 600 {
                let width = span / 5;
                let x = frame.width - 136 - width;
                frame.fill(Rect::new(x, y + 13, width, 9), BORDER);
                frame.fill(
                    Rect::new(x, y + 13, width * fraction as usize / 100, 9),
                    0x43c93c,
                );
            }
            frame.formatted(
                frame.width.saturating_sub(120),
                y + 22,
                96,
                format_args!("{}%", transfer.min(100)),
                INK,
            )?;
        } else {
            frame.text(
                frame.width.saturating_sub(120),
                y + 22,
                96,
                14,
                state,
                color,
            )?;
        }
    }
    if done {
        frame.fill(Rect::new(24, 72, span, 3), ACCENT);
    }
    let y = frame.footer();
    frame.button(
        Rect::new(24, y, 154, 34),
        if done {
            "Close"
        } else if pending {
            "Stopping…"
        } else {
            "Stop at safe point"
        },
        (!pending || done).then_some(Action::Key(1)),
        Style::Normal,
    )
}
