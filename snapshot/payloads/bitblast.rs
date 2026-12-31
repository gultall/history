#![no_std]

#[path = "../core/src/account.rs"]
mod account;
#[path = "bitblast/accounts.rs"]
mod accounts;
#[path = "../core/src/crc32c.rs"]
mod crc32c;
mod desktop;
mod desktop_client;
#[path = "bitblast/disk.rs"]
mod disk;
#[path = "bitblast/execute.rs"]
mod execute;
#[path = "bitblast/fat.rs"]
mod fat;
#[path = "lib/password.rs"]
mod password;
#[cfg(m38c_stale_decision_test)]
#[path = "bitblast/review_test.rs"]
mod review_test;
#[path = "lib/secret.rs"]
mod secret;
#[path = "bitblast/sha256.rs"]
mod sha256;
#[path = "bitblast/size.rs"]
mod size;
#[path = "bitblast/source.rs"]
mod source;
#[path = "lib/buffer.rs"]
mod storage;
#[path = "bitblast/ui.rs"]
mod ui;

use core::{
    fmt::{self, Write},
    sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering},
};
use desktop::*;
use desktop_client::{Client, Watchdog, WindowEvents};
use disk::{Disk, Draft, Function, Guid, string};
use execute::{Plan, Required, Stage};
use gultall_syscall as p;
use gultall_text::Font;
use size::{SizeInput, Unit};
use source::{Manifest, Release};
use storage::Buffer;
use ui::{AccountStep, Action, Controls, Frame, Step};

#[derive(Clone, Copy)]
struct Text<const N: usize> {
    data: [u8; N],
    len: usize,
}
impl<const N: usize> Text<N> {
    const fn new() -> Self {
        Self {
            data: [0; N],
            len: 0,
        }
    }
    fn bytes(&self) -> &[u8] {
        &self.data[..self.len]
    }
    fn text(&self) -> &str {
        core::str::from_utf8(self.bytes()).unwrap()
    }
}
impl<const N: usize> Write for Text<N> {
    fn write_str(&mut self, value: &str) -> fmt::Result {
        let end = self.len.checked_add(value.len()).ok_or(fmt::Error)?;
        self.data
            .get_mut(self.len..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(value.as_bytes());
        self.len = end;
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Input {
    Key(u16, Option<u8>),
    Click(usize, usize),
}

struct Window {
    width: usize,
    height: usize,
    inputs: Buffer<Input>,
    next: usize,
    closed: bool,
    held: u8,
    caps: bool,
}

impl Window {
    fn next_input(&mut self) -> Option<Input> {
        let input = self.inputs.get(self.next).copied()?;
        // SAFETY: this occupied slot is exclusively borrowed. Do not leave a
        // consumed password keystroke in spare queue capacity.
        unsafe { core::ptr::write_volatile(&mut self.inputs[self.next], Input::Key(0, None)) };
        self.next += 1;
        if self.next == self.inputs.len() {
            self.inputs.clear();
            self.next = 0;
        }
        Some(input)
    }
}

impl WindowEvents for Window {
    fn closed(&self) -> bool {
        self.closed
    }
    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        let input = match op {
            WINDOW_CONFIGURE
                if a != 0 && b != 0 && a.checked_mul(b).is_some_and(|n| n <= 4 * 1024 * 1024) =>
            {
                self.width = a as usize;
                self.height = b as usize;
                return Ok(());
            }
            WINDOW_RESET => {
                self.held = 0;
                return Ok(());
            }
            WINDOW_KEY if a <= u16::MAX as u64 => {
                let modifier = match a {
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
                    if b == 0 {
                        self.held &= !modifier;
                    } else {
                        self.held |= modifier;
                    }
                    return Ok(());
                }
                if a == 58 && b == 1 {
                    self.caps = !self.caps;
                    return Ok(());
                }
                if b != 1 && !(b == 2 && matches!(a, 2..=11 | 14 | 103 | 108)) {
                    return Ok(());
                }
                let byte = if self.held & !3 == 0 {
                    printable(a, self.held & 3 != 0, self.caps)
                } else {
                    None
                };
                Input::Key(a as u16, byte)
            }
            WINDOW_BUTTON if b == u64::from(p::BTN_LEFT) | (1 << 32) => {
                let x = a as u32 as i32;
                let y = (a >> 32) as i32;
                if x < 0 || y < 0 {
                    return Ok(());
                }
                Input::Click(x as usize, y as usize)
            }
            WINDOW_WHEEL if b as u16 == p::REL_WHEEL => {
                Input::Key(if (b >> 32) as i32 > 0 { 103 } else { 108 }, None)
            }
            WINDOW_CLOSE => {
                self.closed = true;
                return Ok(());
            }
            _ => return Ok(()),
        };
        self.inputs
            .reserve(self.inputs.len().checked_add(1).ok_or(-12)?)?;
        self.inputs.push(input);
        Ok(())
    }
}

struct Painter {
    font: Font,
    pixels: Mapping,
    next_ping: u64,
    controls: Controls,
    focus: Option<usize>,
}
impl Painter {
    fn step<T>(
        &mut self,
        client: &Client<Window>,
        step: Step,
        accounts: AccountStep,
        render: impl FnOnce(&mut Frame<'_>) -> Result<T>,
    ) -> Result<T> {
        self.draw(client, |frame| {
            frame.rail(step, accounts)?;
            render(frame)
        })
    }

    fn ping(&mut self, client: &Client<Window>) -> Result<()> {
        let now = p::monotonic_time();
        if now >= self.next_ping {
            client.keepalive(now)?;
            self.next_ping = now.saturating_add(IDLE_DEADLINE / 3);
        }
        Ok(())
    }

    fn action(&mut self, input: Input) -> Option<Action> {
        match input {
            Input::Key(15, _) if !self.controls.is_empty() => {
                self.focus = Some(self.focus.map_or(0, |i| (i + 1) % self.controls.len()));
                None
            }
            Input::Key(28, _) if self.focus.is_some() => {
                let action = self.focus.take().and_then(|i| self.controls.get(i));
                action.map(|(_, action)| *action)
            }
            Input::Key(key, _) => {
                self.focus = None;
                Some(Action::Key(key))
            }
            Input::Click(x, y) => {
                self.focus = None;
                self.controls
                    .iter()
                    .find(|(rect, _)| rect.contains(x, y))
                    .map(|(_, action)| *action)
            }
        }
    }

    fn draw<T>(
        &mut self,
        client: &Client<Window>,
        render: impl FnOnce(&mut Frame<'_>) -> Result<T>,
    ) -> Result<T> {
        self.ping(client)?;
        let (w, h) = {
            let state = client.state.borrow();
            (state.width, state.height)
        };
        let count = w.checked_mul(h).ok_or(-75)?;
        let bytes = count.checked_mul(4).ok_or(-75)?;
        if self.pixels.size < bytes {
            self.pixels = Mapping::new(bytes)?;
        }
        // SAFETY: the private mapping has checked space, alignment and ownership.
        let pixels = unsafe {
            core::slice::from_raw_parts_mut(self.pixels.ptr.as_ptr().cast::<u32>(), count)
        };
        pixels.fill(ui::BG);
        self.controls.clear();
        let result = render(&mut Frame {
            font: &mut self.font,
            pixels,
            width: w,
            origin: 0,
            height: h,
            controls: &mut self.controls,
            focus: self.focus,
        })?;
        match client.present(w, h, |at| pixels[at]) {
            Err(-22)
                if {
                    let current = client.state.borrow();
                    (current.width, current.height) != (w, h)
                } =>
            {
                self.controls.clear();
                Ok(result)
            }
            other => other.map(|()| result),
        }
    }
}

fn line(lines: &mut Buffer<Text<200>>, value: core::fmt::Arguments<'_>) -> Result<()> {
    let mut row = Text::new();
    row.write_fmt(value).map_err(|_| -75)?;
    lines.reserve(lines.len().checked_add(1).ok_or(-12)?)?;
    lines.push(row);
    Ok(())
}

struct Setup {
    boot: usize,
    data: usize,
    erase: [bool; 2],
    size: [u64; 2],
    sizing: Option<(usize, SizeInput)>,
}
impl Setup {
    fn new(required: &Required) -> Self {
        // Budget 25% above the archive's 4 KiB block inventory for ext4
        // metadata and spare space, rounded up in 64 MiB increments.
        // Plan validation checks actual free blocks and inodes on each disk.
        let root_bytes = (required.root.blocks * 5120)
            .max(1)
            .next_multiple_of(64 << 20);
        Self {
            boot: 0,
            data: 0,
            erase: [false; 2],
            size: [root_bytes, 64 << 20],
            sizing: None,
        }
    }
    fn key(&mut self, key: u16, count: usize) {
        if let Some((role, input)) = self.sizing.as_mut() {
            match key {
                1 => self.sizing = None,
                28 => {
                    if let Some(bytes) = input.bytes() {
                        self.size[*role] = bytes;
                        self.sizing = None;
                    }
                }
                key => input.key(key),
            }
            return;
        }
        match key {
            48 => self.select_disk(0, (self.boot + 1) % count),
            32 => self.select_disk(1, (self.data + 1) % count),
            18 => self.erase[0] = !self.erase[0],
            20 if self.boot != self.data => self.erase[1] = !self.erase[1],
            19 => self.sizing = Some((0, SizeInput::new(Unit::Mib))),
            33 => self.sizing = Some((1, SizeInput::new(Unit::Mib))),
            _ => {}
        }
    }
    fn select_disk(&mut self, role: usize, index: usize) {
        if role == 0 && self.boot != index {
            if self.boot == self.data {
                self.data = index;
                self.erase[1] = false;
            }
            self.boot = index;
            self.erase[0] = false;
        } else if role == 1 && self.data != index {
            self.data = index;
            self.erase[1] = false;
        }
    }
}

fn identity(lines: &mut Buffer<Text<200>>, disk: &Disk, role: &str) -> Result<()> {
    line(
        lines,
        format_args!(
            "{role}: /dev/{}  {}  PCI {}  {}",
            string(disk.name()),
            ui::capacity(disk.info.blocks).text(),
            Function(disk.info.function),
            string(&disk.info.model)
        ),
    )?;
    line(
        lines,
        format_args!(
            "  Serial {}  GPT {}",
            string(&disk.info.serial),
            if disk.info.guid == [0; 16] {
                "new"
            } else {
                "see disk GUID below"
            }
        ),
    )?;
    if disk.info.guid != [0; 16] {
        line(lines, format_args!("  Disk GUID {}", Guid(disk.info.guid)))?;
    }
    Ok(())
}

fn role_at(draft: &Draft, index: usize) -> Option<&'static str> {
    [
        (draft.roles.esp, "EFI"),
        (draft.roles.root, "/"),
        (draft.roles.data, "/data"),
        (draft.roles.keep, "/data retained"),
    ]
    .into_iter()
    .find_map(|(slot, role)| (slot == Some(index)).then_some(role))
}

struct PartitionEdit {
    second: bool,
    slot: usize,
    esp_bytes: u64,
    typing: Option<(u16, SizeInput)>,
    error: i64,
}

impl PartitionEdit {
    fn new(esp_bytes: u64) -> Self {
        Self {
            second: false,
            slot: 0,
            esp_bytes,
            typing: None,
            error: 0,
        }
    }

    fn key(&mut self, plan: &mut Plan, disks: &[Disk], key: u16) -> bool {
        if let Some((operation, input)) = &mut self.typing {
            match key {
                1 => self.typing = None,
                28 => {
                    if let Some(bytes) = input.bytes() {
                        let key = *operation;
                        self.typing = None;
                        return self.change(plan, disks, key, bytes);
                    }
                }
                key => input.key(key),
            }
            return false;
        }
        if matches!(key, 18 | 19 | 30) {
            let draft = if self.second {
                plan.second.as_ref().unwrap()
            } else {
                &plan.boot
            };
            let entry = &draft.table[self.slot];
            if key == 19 && (entry.kind == [0; 16] || entry.id != [0; 16]) {
                self.error = -13;
                return false;
            }
            let input = match key {
                18 if !self.second => SizeInput::with_bytes(self.esp_bytes),
                18 => return false,
                19 => SizeInput::with_bytes((entry.last - entry.first + 1) * 512),
                _ => SizeInput::new(Unit::Mib),
            };
            self.typing = Some((key, input));
            self.error = 0;
            return false;
        }
        self.change(plan, disks, key, 0)
    }

    fn change(&mut self, plan: &mut Plan, disks: &[Disk], key: u16, bytes: u64) -> bool {
        if matches!(key, 1 | 28) {
            return true;
        }
        if matches!(key, 105 | 106) && plan.second.is_some() {
            self.second = !self.second;
            self.slot = 0;
        }
        let split = plan.second.is_some();
        let draft = if self.second {
            plan.second.as_mut().unwrap()
        } else {
            &mut plan.boot
        };
        self.error = 0;
        let change: Result<()> = (|| {
            match key {
                103 | 108 => {
                    let (slots, count) = ui::partition_slots(&draft.table);
                    let current = slots[..count].iter().position(|&slot| slot == self.slot);
                    let next = match (current, key) {
                        (Some(index), 103) => index.saturating_sub(1),
                        (Some(index), _) => (index + 1).min(count - 1),
                        _ => 0,
                    };
                    self.slot = slots[next];
                }
                30 | 18 => {
                    let (kind, label) = if key == 30 {
                        (disk::LINUX, "Linux")
                    } else {
                        (disk::ESP, "Gultall EFI")
                    };
                    self.slot = draft.add(&disks[draft.disk], kind, bytes, label)?;
                }
                32 => {
                    draft.table[self.slot] = disk::EMPTY;
                    let cleared = self.slot;
                    for role in [
                        &mut draft.roles.esp,
                        &mut draft.roles.root,
                        &mut draft.roles.data,
                    ] {
                        if *role == Some(cleared) {
                            *role = None;
                        }
                    }
                    self.slot = draft
                        .table
                        .iter()
                        .position(|e| e.kind == [0; 16])
                        .unwrap_or(cleared);
                }
                19 => {
                    let selected = &mut draft.table[self.slot];
                    if selected.kind == [0; 16] || selected.id != [0; 16] {
                        return Err(-13);
                    }
                    selected.last = selected.first.checked_add(bytes / 512 - 1).ok_or(-75)?;
                }
                2 if !self.second && draft.table[self.slot].kind == disk::ESP => {
                    draft.roles.esp = Some(self.slot)
                }
                3 if !self.second
                    && draft.table[self.slot].kind == disk::LINUX
                    && draft.roles.data != Some(self.slot) =>
                {
                    draft.roles.root = Some(self.slot)
                }
                4 if (self.second || !split)
                    && draft.table[self.slot].kind == disk::LINUX
                    && draft.roles.root != Some(self.slot) =>
                {
                    draft.roles.data = Some(self.slot)
                }
                2..=4 => return Err(-22),
                _ => {}
            }
            Ok(())
        })();
        self.error = change.err().unwrap_or(0);
        false
    }
}

fn review(
    plan: &Plan,
    disks: &[Disk],
    req: &Required,
    lines: &mut Buffer<Text<200>>,
) -> Result<()> {
    for draft in plan.drafts() {
        let d = &disks[draft.disk];
        identity(
            lines,
            d,
            if draft.disk == plan.boot.disk {
                "Boot"
            } else {
                "Data disk"
            },
        )?;
        if draft.edit(d) == p::INSTALL_INITIALIZE_GPT {
            line(
                lines,
                format_args!("  Replace the entire partition map with a new GPT."),
            )?;
            line(
                lines,
                format_args!(
                    "  All existing partitions become inaccessible, including outside the proposed ranges."
                ),
            )?;
        }
        for (index, (was, now)) in d.table.iter().zip(&draft.table).enumerate() {
            if was.kind == [0; 16] && now.kind == [0; 16] {
                continue;
            }
            let role = role_at(draft, index);
            if was.kind != [0; 16] && was != now {
                line(
                    lines,
                    format_args!(
                        "  p{} LBA {}-{}: delete partition {} and its filesystem",
                        index + 1,
                        was.first,
                        was.last,
                        Guid(was.id)
                    ),
                )?;
            }
            if now.kind != [0; 16] {
                let action = match role {
                    Some("EFI") => {
                        "overwrite EFI volume with Gultall loader, kernel and boot settings"
                    }
                    Some("/") => "format and install Gultall root",
                    Some("/data") => "format and seed data",
                    _ => "retain partition and contents",
                };
                line(
                    lines,
                    format_args!(
                        "  p{} LBA {}-{} {}: {action}",
                        index + 1,
                        now.first,
                        now.last,
                        role.unwrap_or("unused")
                    ),
                )?;
                if now.id != [0; 16] {
                    line(lines, format_args!("    PARTUUID {}", Guid(now.id)))?;
                }
            }
        }
        for (slot, inventory, role) in [
            (draft.roles.root, req.root, "Root"),
            (draft.roles.data, req.data, "Data"),
        ] {
            if let Some(slot) = slot {
                let entry = &draft.table[slot];
                if let Ok(cap) = d.capacity(entry) {
                    line(
                        lines,
                        format_args!(
                            "  {role} span {}. Usable {} MiB and {} inodes. Need {} blocks and {} inodes.",
                            ui::capacity(entry.last - entry.first + 1).text(),
                            cap.free_blocks / 256,
                            cap.free_inodes,
                            inventory.blocks,
                            inventory.inodes
                        ),
                    )?;
                    if inventory.blocks > cap.free_blocks {
                        line(
                            lines,
                            format_args!("  {role}: insufficient filesystem blocks."),
                        )?;
                    }
                    if inventory.inodes > cap.free_inodes {
                        line(
                            lines,
                            format_args!("  {role}: insufficient filesystem inodes."),
                        )?;
                    }
                } else {
                    line(
                        lines,
                        format_args!(
                            "  {role}: formatter cannot calculate usable capacity for this span."
                        ),
                    )?;
                    line(
                        lines,
                        format_args!(
                            "  {role} needs {} blocks and {} inodes.",
                            inventory.blocks, inventory.inodes
                        ),
                    )?;
                }
            }
        }
        if let Some(slot) = draft.roles.esp {
            let entry = &draft.table[slot];
            line(
                lines,
                format_args!(
                    "  EFI span {} sectors. FAT32 image needs {} sectors.",
                    entry
                        .last
                        .checked_sub(entry.first)
                        .map_or(0, |n| n.saturating_add(1)),
                    req.esp / 512
                ),
            )?;
        }
    }
    if plan.second.is_none() {
        line(
            lines,
            format_args!("Other disks stay untouched and can be mounted under /mnt."),
        )?;
    }
    Ok(())
}

static CANCEL: AtomicBool = AtomicBool::new(false);
// The sole writer publishes stage, target and percentage in one update.
static ACTIVITY: AtomicU64 = AtomicU64::new(0);
static OUTCOME: AtomicI64 = AtomicI64::new(0);
const COMPLETE: i64 = 1;
const STOPPED_DURING_RELEASE: i64 = 2;
const STOPPED_AT_BOUNDARY: i64 = 3;

#[derive(Clone, Copy)]
struct Activity {
    stage: Stage,
    target: usize,
    transfer: u64,
}
impl Activity {
    fn read() -> Self {
        let value = ACTIVITY.load(Ordering::Relaxed);
        Self {
            stage: Stage::ALL[(value & 0xff) as usize],
            target: (value >> 16) as usize,
            transfer: (value >> 8) & 0xff,
        }
    }

    fn publish(self) {
        ACTIVITY.store(
            ((self.target as u64) << 16) | (self.transfer << 8) | self.stage as u64,
            Ordering::Relaxed,
        );
    }
}

struct Job<'a> {
    plan: &'a Plan,
    disks: &'a [Disk],
    manifest: &'a Manifest,
    accounts: &'a accounts::Form,
}
entry!(worker_entry, worker);
extern "C" fn worker(argument: u64) -> ! {
    // SAFETY: the UI owns these immutable borrows and joins before releasing them.
    let job = unsafe { &*(argument as *const Job<'_>) };
    let mut stop = None;
    let result = (|| {
        if &Manifest::read()? != job.manifest {
            return Err(-74);
        }
        let release = Release::snapshot(job.manifest, &mut || {
            if CANCEL.load(Ordering::Acquire) {
                stop = Some(STOPPED_DURING_RELEASE);
                return Err(-125);
            }
            Ok(())
        })?;
        execute::run(
            job.plan,
            job.disks,
            &release,
            job.accounts,
            |stage, target| {
                if stage != Stage::Complete && CANCEL.load(Ordering::Acquire) {
                    stop = Some(STOPPED_AT_BOUNDARY);
                    return Err(-125);
                }
                Activity {
                    stage,
                    target,
                    transfer: 0,
                }
                .publish();
                Ok(())
            },
            |done, total| {
                Activity {
                    transfer: (done.saturating_mul(100) / total).min(100),
                    ..Activity::read()
                }
                .publish();
            },
        )
    })();
    let outcome = stop.unwrap_or_else(|| result.err().unwrap_or(COMPLETE));
    let activity = Activity::read();
    let mut diagnostic = Text::<120>::new();
    match outcome {
        COMPLETE => {
            let _ = writeln!(diagnostic, "bitblast: installation verified");
        }
        STOPPED_DURING_RELEASE | STOPPED_AT_BOUNDARY => {
            let _ = writeln!(diagnostic, "bitblast: operator stopped installation");
        }
        error => {
            let _ = writeln!(
                diagnostic,
                "bitblast: {}, error {error}",
                activity.stage.label()
            );
        }
    }
    log(diagnostic.bytes());
    // Publish the final activity and outcome after releasing the reservations.
    OUTCOME.store(outcome, Ordering::Release);
    thread_exit()
}

fn observed_layout(disk: &Disk, lines: &mut Buffer<Text<200>>) -> Result<()> {
    let name = string(disk.name());
    let observed = disk::info(&disk.handle)
        .and_then(|info| disk::table(&disk.handle, &info).map(|table| (info, table)));
    let (info, table) = match observed {
        Ok(result) => result,
        Err(error) => {
            return line(
                lines,
                format_args!("/dev/{name}: layout unavailable ({error})."),
            );
        }
    };
    if info.flags & p::DISK_MAP_UNAVAILABLE != 0 {
        return line(
            lines,
            format_args!("/dev/{name}: no verified partition map is available."),
        );
    }
    if info.flags & p::DISK_GPT == 0 {
        return line(lines, format_args!("/dev/{name}: no GPT is published."));
    }
    line(
        lines,
        format_args!(
            "/dev/{name}: GPT {} at revision {}",
            Guid(info.guid),
            info.revision
        ),
    )?;
    for (slot, entry) in table
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.kind != [0; 16])
    {
        line(
            lines,
            format_args!(
                "  p{} LBA {}-{} PARTUUID {}",
                slot + 1,
                entry.first,
                entry.last,
                Guid(entry.id)
            ),
        )?;
    }
    Ok(())
}

fn stopped_report(
    plan: &Plan,
    disks: &[Disk],
    activity: Activity,
    outcome: i64,
) -> Result<Buffer<Text<200>>> {
    let mut lines = Buffer::new();
    let Activity {
        stage,
        target,
        transfer,
    } = activity;
    let at_boundary = outcome == STOPPED_AT_BOUNDARY;
    let verified = |step| step < stage || (step == stage && at_boundary);
    if at_boundary || outcome == STOPPED_DURING_RELEASE {
        line(&mut lines, format_args!("Stopped at operator request."))?;
    } else {
        if matches!(stage, Stage::Release | Stage::Prepare) {
            line(&mut lines, format_args!("{}", stage.label()))?;
        } else {
            line(
                &mut lines,
                format_args!("{} on /dev/{}", stage.label(), string(disks[target].name())),
            )?;
        }
        line(
            &mut lines,
            format_args!("Stage failed with error {outcome}. Inspect media before trying again."),
        )?;
        if stage.transfers() {
            line(
                &mut lines,
                format_args!("Transfer and readback: {transfer}%"),
            )?;
        }
    }
    if verified(Stage::BootGpt) && plan.boot.edit(&disks[plan.boot.disk]) != p::INSTALL_CURRENT_GPT
    {
        line(
            &mut lines,
            format_args!("Boot disk GPT committed and verified."),
        )?;
    }
    if verified(Stage::DataGpt)
        && let Some(second) = &plan.second
        && second.edit(&disks[second.disk]) != p::INSTALL_CURRENT_GPT
    {
        line(
            &mut lines,
            format_args!("Second disk GPT committed and verified."),
        )?;
    }
    if verified(Stage::Data) && !plan.reinstall {
        line(
            &mut lines,
            format_args!("Fresh data populated and verified."),
        )?;
    }
    if verified(Stage::Root) {
        line(&mut lines, format_args!("Root extracted and verified."))?;
    }
    if stage < Stage::Efi {
        line(
            &mut lines,
            format_args!("EFI write pending. No EFI payload was written."),
        )?;
    } else {
        line(
            &mut lines,
            format_args!("EFI stage incomplete. Recover from the installer medium."),
        )?;
    }
    if stage <= Stage::Retained {
        line(&mut lines, format_args!("No target writes were made."))?;
    } else {
        for draft in plan.drafts() {
            observed_layout(&disks[draft.disk], &mut lines)?;
        }
    }
    Ok(lines)
}

fn progress(
    client: &Client<Window>,
    painter: &mut Painter,
    disks: &[Disk],
    plan: &Plan,
    manifest: &Manifest,
    accounts: &accounts::Form,
) -> Result<Option<(usize, &'static str, i64)>> {
    let account_step = if plan.reinstall {
        AccountStep::Retain
    } else {
        AccountStep::Complete
    };

    let job = Job {
        plan,
        disks,
        manifest,
        accounts,
    };
    CANCEL.store(false, Ordering::Relaxed);
    OUTCOME.store(0, Ordering::Relaxed);
    Activity {
        stage: Stage::Release,
        target: plan.boot.disk,
        transfer: 0,
    }
    .publish();
    painter.step(client, Step::Install, account_step, |frame| {
        ui::installation(frame, plan, disks, Activity::read(), false, false)
    })?;
    let thread = match thread_with_stack(worker_entry, &job as *const _ as u64, 512 * 1024) {
        Ok(thread) => thread,
        Err(error) => {
            return Ok(Some((
                plan.boot.disk,
                "Cannot start installation worker",
                error,
            )));
        }
    };
    let result = (|| {
        let mut displayed = None;
        let mut result_shown = false;
        let mut scroll = 0usize;
        let mut rows = 0usize;
        loop {
            painter.ping(client)?;
            let outcome = OUTCOME.load(Ordering::Acquire);
            let done = outcome != 0;
            let activity = Activity::read();
            let closed = client.state.borrow().closed;
            if !closed && outcome < 0 && activity.stage == Stage::Retained {
                let reason = match outcome {
                    -2 => "No account database on retained data",
                    -13 | -20 => "Invalid protection on retained account storage",
                    -16 => "Retained filesystem needs recovery",
                    -74 => "Corrupt retained account database",
                    -95 => "Unsupported retained data format. Fresh installation required.",
                    -116 => "Retained account data or home binding does not match",
                    _ => "Cannot inspect retained account data",
                };
                return Ok(Some((activity.target, reason, outcome)));
            }
            let mut cancel = closed;
            while let Some(input) = client.state.borrow_mut().next_input() {
                match painter.action(input) {
                    Some(Action::Key(1)) => cancel = true,
                    Some(Action::Key(103)) if done && outcome != COMPLETE => {
                        scroll = scroll.saturating_sub(1)
                    }
                    Some(Action::Key(108)) if done && outcome != COMPLETE && scroll + 1 < rows => {
                        scroll += 1
                    }
                    _ => {}
                }
            }
            if result_shown && cancel {
                return Ok(None);
            }
            if cancel {
                CANCEL.store(true, Ordering::Release);
            }
            if closed {
                return Ok(None);
            }
            let pending = CANCEL.load(Ordering::Acquire);
            let geometry = {
                let w = client.state.borrow();
                (w.width, w.height)
            };
            let display = (
                outcome,
                activity.stage,
                activity.target,
                activity.transfer,
                pending,
                scroll,
                painter.focus,
                geometry,
            );
            if displayed != Some(display) {
                if done && outcome != COMPLETE {
                    let lines = stopped_report(plan, disks, activity, outcome)?;
                    rows = lines.len();
                    painter.step(client, Step::Install, account_step, |frame| {
                        ui::status(
                            frame,
                            "Install Gultall",
                            "Installation stopped",
                            &lines,
                            scroll,
                            "Close",
                        )
                    })?;
                } else {
                    painter.step(client, Step::Install, account_step, |frame| {
                        ui::installation(frame, plan, disks, activity, done, pending)
                    })?;
                }
                displayed = Some(display);
                result_shown = done;
            }
            client.wait_event()?;
        }
    })();
    CANCEL.store(true, Ordering::Release);
    join(&thread)?;
    result
}

fn idle(client: &Client<Window>, painter: &mut Painter, message: &str, error: i64) -> Result<()> {
    let mut lines = Buffer::new();
    line(&mut lines, format_args!("{message} ({error})"))?;
    while !client.state.borrow().closed {
        painter.draw(client, |frame| {
            ui::status(
                frame,
                "Gultall Installer",
                "Installation unavailable",
                &lines,
                0,
                "Close",
            )
        })?;
        if client.state.borrow().next == client.state.borrow().inputs.len() {
            client.wait_event()?;
        }
        if let Some(input) = client.state.borrow_mut().next_input()
            && painter.action(input) == Some(Action::Key(1))
        {
            break;
        }
    }
    Ok(())
}

fn run(startup: &p::Startup) -> Result<()> {
    let session = grant(startup, 0, p::DIRECTORY, p::LOOKUP)?;
    let watchdog = Watchdog::start()?;
    let mut painter = Painter {
        font: Font::open_default(2 * 1024 * 1024, 512 * 1024).or_else(|_| {
            Font::open(
                b"/usr/fonts/LiberationSans-Regular.ttf",
                2 * 1024 * 1024,
                512 * 1024,
            )
        })?,
        pixels: Mapping::new(4096)?,
        next_ping: 0,
        controls: Controls::new(),
        focus: None,
    };
    let client = Client::connect(
        session.0,
        Window {
            width: 920,
            height: 560,
            inputs: Buffer::new(),
            next: 0,
            closed: false,
            held: 0,
            caps: false,
        },
    )?;
    client.open_with_icon(
        b"Gultall Installer",
        include_bytes!("../config/icons/installer.png"),
    )?;
    let mut loading = Buffer::new();
    line(
        &mut loading,
        format_args!("Checking release artifacts and detecting installation targets."),
    )?;
    painter.draw(&client, |frame| {
        ui::status(
            frame,
            "Gultall Installer",
            "Checking installer media",
            &loading,
            0,
            "",
        )
    })?;
    let mut pulse = || painter.ping(&client);
    let (manifest, required) = match (|| {
        let manifest = Manifest::read()?;
        let release = Release::snapshot(&manifest, &mut pulse)?;
        let required = Required::read(&release, &mut pulse)?;
        Ok((manifest, required))
    })() {
        Ok(reviewed) => reviewed,
        Err(error) => {
            return idle(
                &client,
                &mut painter,
                "Release unavailable or invalid. Boot the installer image.",
                error,
            );
        }
    };
    let disks = disk::discover()?;
    if disks.is_empty() {
        return idle(
            &client,
            &mut painter,
            "No unmounted installation targets found.",
            -2,
        );
    }
    let mut welcome = true;
    let mut setup = Setup::new(&required);
    let mut plan: Option<Plan> = None;
    let mut editing: Option<PartitionEdit> = None;
    let mut problem: Option<(usize, &'static str, i64)> = None;
    let mut scroll = 0usize;
    let mut approval: Option<execute::Approval> = None;
    let mut disk_picker = None;
    let mut accounts = accounts::Form::new();
    loop {
        watchdog.check()?;
        let compact = {
            let window = client.state.borrow();
            window.width < 640 || window.height < 464
        };
        if compact {
            painter.draw(&client, |frame| {
                ui::status(
                    frame,
                    "Gultall Installer",
                    "Enlarge this window to continue",
                    &[],
                    0,
                    "Close",
                )
            })?;
            if client.state.borrow().closed {
                return Ok(());
            }
            if client.state.borrow().inputs.is_empty() {
                client.wait_event()?;
            }
            if let Some(input) = client.state.borrow_mut().next_input()
                && painter.action(input) == Some(Action::Key(1))
            {
                return Ok(());
            }
            continue;
        }
        let mut lines = Buffer::new();
        let mut visible_rows = 0;
        let enrolling = plan.as_ref().is_some_and(|p| !p.reinstall)
            && editing.is_none()
            && problem.is_none()
            && !accounts.approved;
        if welcome {
            painter.step(&client, Step::Welcome, AccountStep::Pending, ui::welcome)?;
        } else if let (Some(edit), Some(plan)) = (&editing, &plan) {
            painter.step(&client, Step::Storage, AccountStep::Pending, |frame| {
                if let Some((operation, input)) = &edit.typing {
                    let title = match operation {
                        18 => "Add an EFI partition",
                        19 => "Resize the selected partition",
                        30 => "Add a Linux partition",
                        _ => "Set the partition size",
                    };
                    ui::size_dialog(frame, title, input)
                } else {
                    ui::partitions(frame, edit, plan, &disks, accounts.approved)
                }
            })?;
        } else if enrolling {
            visible_rows =
                painter.step(&client, Step::Accounts, AccountStep::Pending, |frame| {
                    ui::accounts(frame, &accounts)
                })?;
        } else if let Some(plan) = &plan {
            review(plan, &disks, &required, &mut lines)?;
            if !plan.reinstall && !accounts.users.is_empty() {
                for (index, user) in accounts.users.iter().enumerate() {
                    line(
                        &mut lines,
                        format_args!(
                            "Account {}{}{}",
                            user.name.text(),
                            if index == 0 { " (owner)" } else { "" },
                            if accounts.automatic == Some(index) {
                                " (automatic login)"
                            } else {
                                ""
                            }
                        ),
                    )?;
                }
            }
            if let Some((index, role, error)) = problem {
                let mut summary = Buffer::new();
                line(
                    &mut summary,
                    format_args!("/dev/{}: {role} ({error}).", string(disks[index].name()),),
                )?;
                summary.reserve(lines.len().checked_add(1).ok_or(-12)?)?;
                for row in lines.iter() {
                    line(&mut summary, format_args!("{}", row.text()))?;
                }
                lines = summary;
            }
            let width = client.state.borrow().width;
            let width = ui::content_width(width) - 72;
            let mut wrapped = Buffer::new();
            for row in lines.iter() {
                let mut part = Text::<200>::new();
                for word in row.text().split_whitespace() {
                    let fits = painter.font.measure(15, part.text())?
                        + painter.font.measure(15, word)?
                        + 320
                        <= (width * 64) as i64;
                    if !fits && part.len > 0 {
                        line(&mut wrapped, format_args!("{}", part.text()))?;
                        part = Text::new();
                    }
                    if part.len > 0 {
                        part.write_str(" ").map_err(|_| -75)?;
                    }
                    part.write_str(word).map_err(|_| -75)?;
                }
                line(&mut wrapped, format_args!("{}", part.text()))?;
            }
            lines = wrapped;
            let account_step = if plan.reinstall {
                AccountStep::Retain
            } else if accounts.approved {
                AccountStep::Complete
            } else {
                AccountStep::Pending
            };
            visible_rows = painter.step(&client, Step::Review, account_step, |frame| {
                ui::review(
                    frame,
                    &lines,
                    scroll,
                    plan,
                    &disks,
                    problem.is_some(),
                    approval.is_some(),
                )
            })?;
        } else if let Some((role, top)) = disk_picker {
            visible_rows = painter.step(&client, Step::Storage, AccountStep::Pending, |frame| {
                ui::disk_picker(frame, &setup, &disks, role, top)
            })?;
        } else {
            painter.step(&client, Step::Storage, AccountStep::Pending, |frame| {
                if let Some((role, input)) = &setup.sizing {
                    ui::size_dialog(
                        frame,
                        if *role == 0 {
                            "Set the system partition size"
                        } else {
                            "Set the data partition size"
                        },
                        input,
                    )
                } else {
                    let suggested = Plan::fresh(
                        &disks,
                        setup.boot,
                        setup.data,
                        setup.erase,
                        setup.size,
                        required.esp,
                    );
                    ui::setup(
                        frame,
                        &setup,
                        &disks,
                        problem.map(|(_, reason, _)| reason),
                        suggested.as_ref().ok(),
                        &required,
                    )
                }
            })?;
        }
        if client.state.borrow().closed {
            return Ok(());
        }
        if client.state.borrow().inputs.is_empty() {
            client.wait_event()?;
        }
        let input = client.state.borrow_mut().next_input();
        if enrolling && let Some(input) = input {
            if matches!(input, Input::Key(15, _)) {
                if painter.focus.is_none()
                    && accounts.selected.is_none()
                    && !accounts.choosing_automatic
                {
                    painter.focus = painter
                        .controls
                        .iter()
                        .position(|(_, action)| *action == Action::AccountField(accounts.field));
                }
                painter.action(input);
                if let Some((_, Action::AccountField(field))) =
                    painter.focus.and_then(|index| painter.controls.get(index))
                {
                    accounts.field = *field;
                }
                continue;
            }

            let focused = painter
                .focus
                .and_then(|index| painter.controls.get(index))
                .map(|(_, action)| *action);
            let action = match input {
                Input::Key(103 | 108, _) => {
                    Some(Action::ScrollAccounts(matches!(input, Input::Key(108, _))))
                }
                Input::Key(28, _)
                    if focused.is_some_and(|action| !matches!(action, Action::AccountField(_))) =>
                {
                    painter.action(input)
                }
                Input::Key(28, _) if accounts.choosing_automatic => None,
                Input::Key(28, _) if accounts.name.len == 0 && !accounts.users.is_empty() => {
                    Some(Action::Key(28))
                }
                Input::Key(28, _) => Some(Action::AddAccount),
                Input::Key(1, _) => Some(Action::Key(1)),
                Input::Key(code, byte) => {
                    if focused.is_none_or(|action| matches!(action, Action::AccountField(_))) {
                        accounts.edit(code, byte);
                    }
                    None
                }
                Input::Click(..) => painter.action(input),
            };
            if let Some(action) = action {
                painter.focus = None;
                match action {
                    Action::AccountField(field) => accounts.field = field,
                    Action::AccountRow(index) => accounts.select(index),
                    Action::ScrollAccounts(forward) => accounts.scroll(forward, visible_rows),
                    Action::AddAccount if accounts.selected.is_some() => accounts.edit_draft(),
                    Action::AddAccount => accounts.add()?,
                    Action::DeleteAccount => accounts.delete_selected(visible_rows),
                    Action::TogglePassword(field) => accounts.toggle_password(field),
                    Action::ToggleAutomatic => accounts.toggle_automatic(),
                    Action::ChooseAutomatic => accounts.choose_automatic(),
                    Action::Key(28) => accounts.approve(),
                    Action::Key(1) if accounts.choosing_automatic => {
                        accounts.choosing_automatic = false
                    }
                    Action::Key(1) => {
                        accounts.clear_form();
                        accounts.selected = None;
                        plan = None;
                    }
                    _ => {}
                }
            }
            continue;
        }
        let Some(action) = input.and_then(|event| painter.action(event)) else {
            continue;
        };
        if welcome {
            match action {
                Action::Key(1) => return Ok(()),
                Action::Key(28) => welcome = false,
                _ => {}
            }
        } else if let (Some(edit), Some(current)) = (&mut editing, &mut plan) {
            match action {
                Action::Key(key) if edit.key(current, &disks, key) => {
                    editing = None;
                    problem = current.validate(&disks, &required).err();
                    scroll = 0;
                }
                Action::Slot(slot) if edit.typing.is_none() => {
                    edit.slot = slot;
                    edit.error = 0;
                }
                Action::Unit(unit) if let Some((_, input)) = &mut edit.typing => {
                    input.select_unit(unit)
                }
                _ => {}
            }
        } else if let Some(current) = &plan {
            let Action::Key(key) = action else { continue };
            match key {
                1 if approval.is_some() => {
                    approval = None;
                }
                1 => {
                    if !current.reinstall && accounts.approved {
                        accounts.approved = false;
                        scroll = 0;
                        continue;
                    }
                    plan = None;
                    problem = None;
                    scroll = 0;
                }
                103 => scroll = scroll.saturating_sub(1),
                108 if scroll + visible_rows.max(1) < lines.len() => scroll += 1,
                25 if approval.is_none() && !current.reinstall => {
                    editing = Some(PartitionEdit::new(required.esp))
                }
                57 if problem.is_none() => {
                    if approval.take().is_none() {
                        match execute::Approval::capture(current, &disks) {
                            Ok(review) => approval = Some(review),
                            Err(error) => {
                                problem = Some((
                                    current.boot.disk,
                                    "Cannot capture this installation plan. Review the targets again",
                                    error,
                                ));
                                scroll = 0;
                            }
                        }
                    }
                }
                21 if problem.is_none() => {
                    let Some(review) = approval.take() else {
                        continue;
                    };
                    let refusal = match review.confirm() {
                        Ok(()) => {
                            progress(&client, &mut painter, &disks, current, &manifest, &accounts)?
                        }
                        Err(error) => Some((
                            current.boot.disk,
                            "Installation approval expired or failed. Rescan and review the targets",
                            error,
                        )),
                    };
                    if refusal.is_none() {
                        return Ok(());
                    }
                    plan = None;
                    problem = refusal;
                    scroll = 0;
                }
                _ => {}
            }
        } else if let Some((role, top)) = &mut disk_picker {
            match action {
                Action::Disk(index) => {
                    setup.select_disk(*role, index);
                    disk_picker = None;
                    problem = None;
                }
                Action::Key(103) => *top = top.saturating_sub(1),
                Action::Key(108) if *top + visible_rows < disks.len() => *top += 1,
                Action::Key(1) => disk_picker = None,
                _ => {}
            }
        } else if let Some((_, input)) = &mut setup.sizing {
            match action {
                Action::Unit(unit) => input.select_unit(unit),
                Action::Key(key) => setup.key(key, disks.len()),
                _ => {}
            }
        } else {
            let key = match action {
                Action::PickDisk(role) => {
                    disk_picker = Some((role, 0usize));
                    continue;
                }
                Action::Key(key) => key,
                _ => continue,
            };
            match key {
                1 => welcome = true,
                25 => {
                    plan = Some(Plan::layout(&disks, setup.boot, setup.data, setup.erase));
                    editing = Some(PartitionEdit::new(required.esp));
                    problem = None;
                }
                28 | 37 => {
                    let candidate = if key == 37 {
                        Plan::reinstall(&disks, setup.boot)
                    } else {
                        Plan::fresh(
                            &disks,
                            setup.boot,
                            setup.data,
                            setup.erase,
                            setup.size,
                            required.esp,
                        )
                    };
                    match candidate {
                        Ok(candidate) => {
                            problem = candidate.validate(&disks, &required).err();
                            plan = Some(candidate);
                        }
                        Err(error) => {
                            problem = Some((
                                setup.boot,
                                if key == 37 {
                                    "No unique dedicated Gultall installation found on this disk."
                                } else {
                                    "The partitions do not fit. Change their sizes or choose a different disk."
                                },
                                error,
                            ));
                        }
                    }
                }
                _ => {
                    setup.key(key, disks.len());
                    problem = None;
                }
            }
        }
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    panic_log("bitblast", info)
}

entry!(installer_entry, installer);
extern "C" fn installer(startup: u64) -> ! {
    // SAFETY: entry retains the kernel startup record until this thread joins.
    let result = run(unsafe { &*(startup as *const p::Startup) });
    if let Err(error) = result {
        let mut message = Text::<80>::new();
        let _ = writeln!(message, "bitblast: {error}");
        log(message.bytes());
    }
    // SAFETY: the installer has dropped its owned resources.
    unsafe { p::thread_exit(u64::from(result.is_err())) }
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    #[cfg(m38c_stale_decision_test)]
    if let Some(result) = review_test::request(startup) {
        return result;
    }
    match thread_with_stack(installer_entry, startup as *const _ as u64, 512 * 1024) {
        // SAFETY: this caller retains the thread handle and startup record through join.
        Ok(handle) => unsafe { p::thread_join(handle.0) as i32 },
        Err(_) => 1,
    }
}
