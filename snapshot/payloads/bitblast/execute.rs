use crate::{
    Buffer, Text, account,
    accounts::Form,
    desktop::{Handle, Mapping, Result, log, status},
    password,
};
use core::fmt::Write;
use gultall_syscall as p;

use super::{
    disk::{self, Disk, Draft, Function, Guid, Roles, ioctl},
    fat,
    source::{self, Entry, File, Inventory, Release},
};

const CHUNK: usize = 4096;
const AUTOMATIC_LOGIN: &[u8] = b"state/automatic-login.json";

pub(super) struct Plan {
    pub boot: Draft,
    pub second: Option<Draft>,
    pub reinstall: bool,
}

pub(super) struct Approval(u64);

impl Approval {
    pub(super) fn capture(plan: &Plan, disks: &[Disk]) -> Result<Self> {
        // The accepted layout has EFI and root on one disk and data on either
        // that disk or one other. Keep the per-disk inputs pinned until return.
        let mut records = [const {
            p::InstallReviewDisk {
                size: 48,
                version: 1,
                flags: 0,
                disk: 0,
                revision: 0,
                plan: 0,
            }
        }; 2];
        let boot = plan.boot.descriptor(&disks[plan.boot.disk])?;
        let second = plan
            .second
            .as_ref()
            .map(|draft| draft.descriptor(&disks[draft.disk]))
            .transpose()?;
        for (record, (draft, descriptor)) in records.iter_mut().zip(
            plan.drafts()
                .zip(core::iter::once(&boot).chain(second.as_ref())),
        ) {
            let disk = &disks[draft.disk];
            record.disk = disk.handle.0;
            record.revision = disk.info.revision;
            record.plan = descriptor as *const _ as u64;
        }
        let desc = p::InstallReviewDesc {
            size: 48,
            version: 1,
            flags: 0,
            reinstall: u64::from(plan.reinstall),
            count: 1 + u64::from(plan.second.is_some()),
            disks: records.as_ptr() as u64,
        };
        #[cfg(m38c_install_review_test)]
        if option_env!("GULTALL_M38C_INSTALL_REVIEW_TEST") == Some("close-race") {
            check_submit_errors(&desc, &records[0], &boot, plan, disks)?;
        }
        // SAFETY: descriptors and tables are borrowed and immutable until the
        // synchronous capture. The kernel takes private snapshots.
        let id = status(unsafe { p::install_review_submit(&desc) })?;
        let approval = Self(id);
        #[cfg(m38c_stale_decision_test)]
        {
            let mut text = Text::<24>::new();
            write!(text, "{id}").map_err(|_| -75)?;
            write_proof(b"m38c-review-id", text.bytes())?;
        }
        Ok(approval)
    }

    pub(super) fn confirm(&self) -> Result<()> {
        #[cfg(m38c_stale_decision_test)]
        assert_eq!(p::install_review_confirm(self.0 ^ (1 << 62)), -116);
        status(p::install_review_confirm(self.0))?;
        #[cfg(m38c_stale_decision_test)]
        {
            assert_eq!(p::install_review_confirm(self.0), -116);
            crate::review_test::check_unrelated(self.0)?;
            write_proof(b"m38c-review-approval-proof", b"confirmed")?;
        }
        Ok(())
    }
}

impl Drop for Approval {
    fn drop(&mut self) {
        p::install_review_abort(self.0);
    }
}

pub(super) struct Required {
    pub esp: u64,
    pub root: Inventory,
    pub data: Inventory,
}

impl Required {
    pub fn read(release: &Release, pulse: &mut impl FnMut() -> Result<()>) -> Result<Self> {
        Ok(Self {
            esp: release.esp.bytes,
            root: Inventory::scan(&release.root, pulse)?,
            data: Inventory::scan(&release.data, pulse)?,
        })
    }
}

impl Plan {
    pub fn layout(disks: &[Disk], boot: usize, data: usize, replace: [bool; 2]) -> Self {
        Self {
            boot: Draft::new(boot, &disks[boot], replace[0]),
            second: (boot != data).then(|| Draft::new(data, &disks[data], replace[1])),
            reinstall: false,
        }
    }

    pub fn fresh(
        disks: &[Disk],
        boot: usize,
        data: usize,
        replace: [bool; 2],
        sizes_bytes: [u64; 2],
        esp_size: u64,
    ) -> Result<Self> {
        let mut system = Draft::new(boot, &disks[boot], replace[0]);
        system.roles.esp = Some(system.add(&disks[boot], disk::ESP, esp_size, "Gultall EFI")?);
        system.roles.root =
            Some(system.add(&disks[boot], disk::LINUX, sizes_bytes[0], "Gultall system")?);
        let second = if boot == data {
            system.roles.data =
                Some(system.add(&disks[boot], disk::LINUX, sizes_bytes[1], "Gultall data")?);
            None
        } else {
            let mut target = Draft::new(data, &disks[data], replace[1]);
            target.roles.data =
                Some(target.add(&disks[data], disk::LINUX, sizes_bytes[1], "Gultall data")?);
            Some(target)
        };
        Ok(Self {
            boot: system,
            second,
            reinstall: false,
        })
    }

    pub fn reinstall(disks: &[Disk], boot: usize) -> Result<Self> {
        let disk = &disks[boot];
        let mut found = None;
        for (esp, entry) in disk
            .table
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.kind == disk::ESP)
        {
            let mut config = [0; 4096];
            let (bytes, jsonc) = match disk::read_previous(disk, esp, &mut config) {
                Ok(n) => n,
                Err(-2 | -74 | -95) => continue,
                Err(error) => return Err(error),
            };
            let raw = &config[..bytes];
            let parsed;
            let config = if jsonc {
                parsed = gultall_settings::Settings::from_jsonc(raw)?;
                let default = parsed.unsigned("default")?.unwrap_or(0);
                let Some(entry) = parsed
                    .value("entries")
                    .ok_or(-74)?
                    .array()?
                    .nth(default as usize)
                else {
                    continue;
                };
                let Some(options) = entry.member("options")?.and_then(|value| value.string())
                else {
                    continue;
                };
                options
            } else {
                raw
            };
            let Some(root) = disk.table.iter().position(|part| {
                part.kind == disk::LINUX && matches_guid(config, b"system-partuuid=", part.id)
            }) else {
                continue;
            };
            if !matches_guid(config, b"system-gpt-id=", disk.info.guid) || entry.id == [0; 16] {
                continue;
            }
            let Some(selector) = option(config, b"data-disk=") else {
                continue;
            };
            let mut keep = None;
            for (index, candidate) in disks.iter().enumerate() {
                let device = match selector {
                    b"same" => index == boot,
                    b"gpt" | b"nvme" | b"virtio" => {
                        index != boot
                            && candidate.info.guid != [0; 16]
                            && matches_guid(config, b"data-gpt-id=", candidate.info.guid)
                    }
                    value => {
                        let mut address = Text::<16>::new();
                        write!(address, "{}", Function(candidate.info.function))
                            .map_err(|_| -75)?;
                        let has_disk_id = config
                            .split(u8::is_ascii_whitespace)
                            .any(|word| word.starts_with(b"data-gpt-id="));
                        index != boot
                            && value == address.bytes()
                            && (!has_disk_id
                                || matches_guid(config, b"data-gpt-id=", candidate.info.guid))
                    }
                };
                if !device {
                    continue;
                }
                for (slot, entry) in candidate
                    .table
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| e.kind == disk::LINUX)
                {
                    if (index != boot || slot != root)
                        && matches_guid(config, b"data-partuuid=", entry.id)
                        && keep.replace((index, slot)).is_some()
                    {
                        return Err(-74);
                    }
                }
            }
            let Some((index, slot)) = keep else {
                continue;
            };
            let mut system = Draft::new(boot, disk, false);
            system.roles = Roles {
                esp: Some(esp),
                root: Some(root),
                data: None,
                keep: (index == boot).then_some(slot),
            };
            let second = (index != boot).then(|| {
                let mut target = Draft::new(index, &disks[index], false);
                target.roles.keep = Some(slot);
                target
            });
            if found
                .replace(Self {
                    boot: system,
                    second,
                    reinstall: true,
                })
                .is_some()
            {
                return Err(-74);
            }
        }
        found.ok_or(-2)
    }

    pub(super) fn drafts(&self) -> impl Iterator<Item = &Draft> {
        core::iter::once(&self.boot).chain(self.second.as_ref())
    }

    pub fn validate(
        &self,
        disks: &[Disk],
        required: &Required,
    ) -> core::result::Result<(), (usize, &'static str, i64)> {
        let data = self.second.as_ref().unwrap_or(&self.boot);
        for draft in self.drafts() {
            if draft.needs_replacement(&disks[draft.disk]) {
                return Err((
                    draft.disk,
                    "No verified GPT. Select Replace partitions to initialize this disk",
                    -22,
                ));
            }
        }
        let Some(root) = self
            .boot
            .roles
            .root
            .filter(|_| self.boot.roles.esp.is_some())
        else {
            return Err((self.boot.disk, "EFI and root roles are required", -22));
        };
        let Some(data_slot) = data.roles.data.or(data.roles.keep) else {
            return Err((data.disk, "Data role is required", -22));
        };
        let boot_info = &disks[self.boot.disk].info;
        let data_info = &disks[data.disk].info;
        let same = self.second.is_none();
        if let Err(reason) = check_boot_selectors(
            boot_info,
            self.boot.table[root].id,
            data_info,
            data.table[data_slot].id,
            same,
        ) {
            return Err((data.disk, reason, -22));
        }
        for draft in self.drafts() {
            let d = &disks[draft.disk];
            for (i, entry) in draft
                .table
                .iter()
                .enumerate()
                .filter(|(_, e)| e.kind != [0; 16])
            {
                if entry.first > entry.last
                    || entry.first < d.bounds.first
                    || entry.last > d.bounds.last
                    || (d.table[i] != *entry && !entry.first.is_multiple_of(d.bounds.alignment))
                    || draft.table[..i].iter().any(|other| {
                        other.kind != [0; 16]
                            && other.first <= entry.last
                            && entry.first <= other.last
                    })
                {
                    return Err((draft.disk, "GPT layout", -22));
                }
            }
            for (index, role, inventory) in [
                (draft.roles.root, "Root", required.root),
                (draft.roles.data, "Fresh data", required.data),
            ] {
                if let Some(index) = index {
                    let capacity = d
                        .capacity(&draft.table[index])
                        .map_err(|error| (draft.disk, role, error))?;
                    if inventory.blocks > capacity.free_blocks
                        || inventory.inodes > capacity.free_inodes
                    {
                        return Err((draft.disk, role, -28));
                    }
                }
            }
            if let Some(index) = draft.roles.esp {
                let e = &draft.table[index];
                if required.esp == 0
                    || !required.esp.is_multiple_of(512)
                    || required.esp / 512 > e.last - e.first + 1
                    || e.first > u64::from(u32::MAX)
                {
                    return Err((draft.disk, "EFI volume", -28));
                }
            }
        }
        Ok(())
    }
}

// Zero identifies a GUID still to be generated by GPT commit.
fn check_boot_selectors(
    boot: &p::DiskInfo,
    root: [u8; 16],
    data_disk: &p::DiskInfo,
    data: [u8; 16],
    same: bool,
) -> core::result::Result<(), &'static str> {
    if !same
        && boot.flags & p::DISK_GPT != 0
        && data_disk.flags & p::DISK_GPT != 0
        && boot.guid == data_disk.guid
    {
        return Err("System and data disks have the same GPT disk GUID");
    }
    if root != [0; 16] && root == data {
        return Err("Root and data have the same partition GUID");
    }
    Ok(())
}

fn option<'a>(config: &'a [u8], key: &[u8]) -> Option<&'a [u8]> {
    let mut words = config
        .split(u8::is_ascii_whitespace)
        .filter_map(|word| word.strip_prefix(key));
    let first = words.next()?;
    if first.is_empty() || words.next().is_some() {
        return None;
    }
    Some(first)
}

fn matches_guid(config: &[u8], key: &[u8], bytes: [u8; 16]) -> bool {
    let mut guid = Text::<40>::new();
    write!(guid, "{}", Guid(bytes)).is_ok()
        && option(config, key).is_some_and(|found| found.eq_ignore_ascii_case(guid.bytes()))
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub(super) enum Stage {
    Release,
    Reserve,
    Retained,
    BootGpt,
    DataGpt,
    Prepare,
    Data,
    Root,
    Efi,
    Complete,
}

impl Stage {
    pub(super) const ALL: [Self; 10] = [
        Self::Release,
        Self::Reserve,
        Self::Retained,
        Self::BootGpt,
        Self::DataGpt,
        Self::Prepare,
        Self::Data,
        Self::Root,
        Self::Efi,
        Self::Complete,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Release => "Verify installer media",
            Self::Reserve => "Reserve installation targets",
            Self::Retained => "Inspect retained data (/data)",
            Self::BootGpt => "Write system disk GPT",
            Self::DataGpt => "Write data disk GPT",
            Self::Prepare => "Check reviewed partitions and prepare boot settings",
            Self::Data => "Format and verify data (/data)",
            Self::Root => "Install and verify system files (/)",
            Self::Efi => "Write and verify EFI boot files",
            Self::Complete => "All stages verified",
        }
    }

    pub(super) fn transfers(self) -> bool {
        matches!(self, Self::Data | Self::Root | Self::Efi)
    }
}

#[cfg(m38c_install_review_test)]
fn reject_changed_review(plan: &Plan, draft: &Draft, disks: &[Disk]) -> Result<()> {
    let disk = &disks[draft.disk];
    let request = |on: &Disk, input: &p::InstallPlan| {
        ioctl(
            &on.handle,
            p::DISK_INSTALL_RESERVE,
            on.info.revision,
            0,
            input as *const _ as u64,
            72,
        )
        .map(drop)
    };
    let (result, error) = match option_env!("GULTALL_M38C_INSTALL_REVIEW_TEST") {
        Some("close-race") => return verify_close_during_reserve(plan, draft, disks),
        Some("changed-role") => {
            let mut input = draft.descriptor(disk)?;
            input.fresh_data = core::mem::take(&mut input.retained_data);
            (request(disk, &input), -116)
        }
        Some("replacement") => {
            let peer = disks
                .iter()
                .enumerate()
                .find(|(index, other)| {
                    *index != draft.disk
                        && *index != plan.boot.disk
                        && other.info.flags & p::DISK_BUSY == 0
                })
                .map(|(_, disk)| disk)
                .ok_or(-19)?;
            (request(peer, &draft.descriptor(disk)?), -13)
        }
        Some("busy") => {
            let mount = b"m38c-busy-review-disk";
            let partition = part(disk, draft.roles.keep.ok_or(-22)?, &draft.table)?;
            ioctl(
                &partition,
                p::DISK_MOUNT,
                0,
                0,
                mount.as_ptr() as u64,
                mount.len() as u64,
            )?;
            let result = request(disk, &draft.descriptor(disk)?);
            ioctl(&partition, p::DISK_UNMOUNT, 0, 0, 0, 0)?;
            (result, -16)
        }
        _ => return Ok(()),
    };
    if result != Err(error) {
        return Err(-5);
    }
    // This runs before the installer's cleanup. A normal rescan is only
    // admitted if the kernel already released the first reservation.
    let boot = &disks[plan.boot.disk];
    ioctl(&boot.handle, p::DISK_RESCAN, 0, 0, 0, 0)?;
    let bytes = option_env!("GULTALL_M38C_INSTALL_REVIEW_TEST")
        .ok_or(-22)?
        .as_bytes();
    write_proof(b"m38c-installer-proof", bytes)?;
    Err(error)
}

#[cfg(m38c_install_review_test)]
fn check_submit_errors(
    desc: &p::InstallReviewDesc,
    entry: &p::InstallReviewDisk,
    boot: &p::InstallPlan,
    plan: &Plan,
    disks: &[Disk],
) -> Result<()> {
    let check = |desc: &p::InstallReviewDesc, expected| {
        // SAFETY: all fixture descriptors and their inputs remain readable
        // during the synchronous call, even when their header fields are wrong.
        let result = unsafe { p::install_review_submit(desc) };
        assert_eq!(result, expected);
    };
    let disk_error = |entry: p::InstallReviewDisk, expected| {
        check(
            &p::InstallReviewDesc {
                count: 1,
                disks: &entry as *const _ as u64,
                ..*desc
            },
            expected,
        );
    };
    check(&p::InstallReviewDesc { size: 40, ..*desc }, -22);
    check(
        &p::InstallReviewDesc {
            version: 2,
            ..*desc
        },
        -95,
    );
    disk_error(p::InstallReviewDisk { size: 40, ..*entry }, -22);
    disk_error(p::InstallReviewDisk { flags: 1, ..*entry }, -95);
    let short_plan = p::InstallPlan { size: 64, ..*boot };
    disk_error(
        p::InstallReviewDisk {
            plan: &short_plan as *const _ as u64,
            ..*entry
        },
        -22,
    );
    disk_error(
        p::InstallReviewDisk {
            revision: entry.revision ^ 1,
            ..*entry
        },
        -116,
    );
    let partition = disks[plan.boot.disk].open_part(plan.boot.roles.esp.ok_or(-22)?)?;
    disk_error(
        p::InstallReviewDisk {
            disk: partition.0,
            ..*entry
        },
        -22,
    );
    let sem = p::SemaphoreDesc {
        size: 40,
        version: 1,
        flags: 0,
        initial: 0,
        maximum: 1,
    };
    // SAFETY: the semaphore descriptor is readable for the complete call.
    let sem = Handle::new(unsafe { p::semaphore_create(&sem as *const _ as u64) })?;
    disk_error(
        p::InstallReviewDisk {
            disk: sem.0,
            ..*entry
        },
        -9,
    );
    Ok(())
}

#[cfg(m38c_install_review_test)]
super::desktop::entry!(close_race_entry, close_race);

#[cfg(m38c_install_review_test)]
extern "C" fn close_race(handle: u64) -> ! {
    let ready = super::desktop::sleep(250_000_000);
    // SAFETY: the spawning thread transferred ownership of this disk handle.
    let closed = unsafe { p::handle_close(handle) };
    // SAFETY: the thread has returned from close and holds no owned resources.
    unsafe { p::thread_exit(u64::from(ready.is_err() || closed != 0)) }
}

#[cfg(m38c_install_review_test)]
fn verify_close_during_reserve(plan: &Plan, draft: &Draft, disks: &[Disk]) -> Result<()> {
    let disk = &disks[draft.disk];
    let mut path = Text::<48>::new();
    write!(path, "/dev/{}", disk::string(disk.name())).map_err(|_| -75)?;
    let open = source::open(path.bytes(), p::FS_CONTROL | p::FS_METADATA, 0)?;
    let input = draft.descriptor(disk)?;
    let closer = super::desktop::thread(close_race_entry, open.0)?;
    let open = core::mem::ManuallyDrop::new(open);
    let reserve = ioctl(
        &open,
        p::DISK_INSTALL_RESERVE,
        disk.info.revision,
        0,
        &input as *const _ as u64,
        72,
    );
    // SAFETY: closer is the owned completion handle for the sibling.
    let closed = status(unsafe { p::thread_join(closer.0) })?;
    reserve?;
    if closed != 0 {
        return Err(-5);
    }
    // Both syscalls have finished. No release, abort, failed install write
    // or process exit can help cleanup before these independent rescans.
    let rescan = |disk: &Disk| ioctl(&disk.handle, p::DISK_RESCAN, 0, 0, 0, 0);
    let boot_result = rescan(&disks[plan.boot.disk]);
    let data_result = rescan(disk);
    let mut proof = Text::<80>::new();
    write!(proof, "boot={boot_result:?} data={data_result:?}").map_err(|_| -75)?;
    write_proof(b"m38c-installer-proof", proof.bytes())?;
    // The qualification case must never reach the installation write path.
    Err(-125)
}

#[cfg(any(m38c_install_review_test, m38c_stale_decision_test))]
pub(super) fn write_proof(name: &[u8], bytes: &[u8]) -> Result<()> {
    let witness = source::open(name, p::FS_WRITE | p::FS_TRUNCATE, p::FS_CREATE)?;
    let truncate = p::FsTruncateDesc {
        size: 40,
        version: 1,
        flags: 0,
        handle: witness.0,
        bytes: 0,
    };
    // SAFETY: the descriptor and owned handle remain live during truncation.
    status(unsafe { p::fs_truncate(&truncate as *const _ as u64) })?;
    let desc = p::FsIoDesc {
        size: 56,
        version: 1,
        flags: 0,
        handle: witness.0,
        buffer: bytes.as_ptr() as u64,
        bytes: bytes.len() as u64,
        offset: 0,
    };
    // SAFETY: the proof bytes and descriptor are immutable and resident.
    if status(unsafe { p::fs_write(&desc as *const _ as u64) })? != bytes.len() as u64 {
        return Err(-5);
    }
    Ok(())
}

pub(super) fn run(
    plan: &Plan,
    disks: &[Disk],
    release: &Release,
    accounts: &Form,
    // Each boundary follows successful completion of the preceding stage.
    mut stage: impl FnMut(Stage, usize) -> Result<()>,
    mut progress: impl FnMut(u64, u64),
) -> Result<()> {
    let result = (|| {
        stage(Stage::Reserve, plan.boot.disk)?;
        let scratch = Mapping::new(2 * CHUNK)?;
        // SAFETY: scratch owns two initialized, private read/write spans.
        let work = unsafe { core::slice::from_raw_parts_mut(scratch.ptr.as_ptr(), 2 * CHUNK) };
        let (first, second) = work.split_at_mut(CHUNK);
        let boot = &disks[plan.boot.disk];
        for draft in plan.drafts() {
            if draft.disk != plan.boot.disk {
                stage(Stage::Reserve, draft.disk)?;
            }
            #[cfg(m38c_install_review_test)]
            if draft.disk != plan.boot.disk && draft.roles.keep.is_some() {
                reject_changed_review(plan, draft, disks)?;
            }
            draft.reserve(&disks[draft.disk])?;
            #[cfg(m38c_install_review_test)]
            if option_env!("GULTALL_M38C_INSTALL_REVIEW_TEST") == Some("retired") {
                write_proof(b"m38c-review-retirement-armed", b"reserved")?;
                // Leave the confirmed plan and its first lease live for the
                // guest logout. Even a missed logout cannot reach a write.
                super::desktop::sleep(30_000_000_000)?;
                return Err(-110);
            }
        }
        let data_draft = plan.second.as_ref().unwrap_or(&plan.boot);
        let data_disk = &disks[data_draft.disk];
        if let Some(slot) = data_draft.roles.keep {
            stage(Stage::Retained, data_draft.disk)?;
            let retained = part(data_disk, slot, &data_draft.table)?;
            ioctl(
                &data_disk.handle,
                p::DISK_INSTALL_MOUNT,
                p::INSTALL_INSPECT_RETAINED,
                retained.0,
                0,
                0,
            )?;
            ioctl(&data_disk.handle, p::DISK_INSTALL_SEAL, 0, 0, 0, 0)?;
        }
        for draft in plan.drafts() {
            let d = &disks[draft.disk];
            if draft.edit(d) != p::INSTALL_CURRENT_GPT {
                let gpt = if draft.disk == plan.boot.disk {
                    Stage::BootGpt
                } else {
                    Stage::DataGpt
                };
                stage(gpt, draft.disk)?;
                ioctl(&d.handle, p::DISK_INSTALL_COMMIT, 0, 0, 0, 0)?;
            }
        }
        stage(Stage::Prepare, plan.boot.disk)?;
        let root = part(boot, plan.boot.roles.root.ok_or(-22)?, &plan.boot.table)?;
        let esp = part(boot, plan.boot.roles.esp.ok_or(-22)?, &plan.boot.table)?;
        let data_slot = data_draft.roles.data.or(data_draft.roles.keep).ok_or(-22)?;
        let data = part(data_disk, data_slot, &data_draft.table)?;
        let root_info = disk::info(&root)?;
        let esp_info = disk::info(&esp)?;
        let data_info = disk::info(&data)?;
        let system_disk = disk::info(&boot.handle)?;
        let data_identity = disk::info(&data_disk.handle)?;
        let cfg = boot_config(
            &system_disk,
            &root_info,
            &data_identity,
            &data_info,
            plan.second.is_none(),
        )?;
        let patch = fat::Patch::new(
            |lba, out| release.esp.read(lba * 512, out),
            release.esp.bytes / 512,
            esp_info.first,
            cfg,
        )?;

        if !plan.reinstall {
            stage(Stage::Data, data_draft.disk)?;
            populate(
                data_disk,
                &data,
                &release.data,
                (first, second),
                Some((accounts, data_info.guid)),
                &mut progress,
            )?;
        }
        stage(Stage::Root, plan.boot.disk)?;
        populate(
            boot,
            &root,
            &release.root,
            (first, second),
            None,
            &mut progress,
        )?;
        stage(Stage::Efi, plan.boot.disk)?;
        ioctl(
            &boot.handle,
            p::DISK_INSTALL_ESP_BEGIN,
            0,
            esp.0,
            0,
            release.esp.bytes,
        )?;
        for operation in [p::DISK_INSTALL_ESP_WRITE, p::DISK_INSTALL_ESP_VERIFY] {
            let mut offset = 0u64;
            while offset < release.esp.bytes {
                let count = (release.esp.bytes - offset).min(first.len() as u64) as usize;
                release.esp.read(offset, &mut first[..count])?;
                patch.apply(offset, &mut first[..count]);
                ioctl(
                    &boot.handle,
                    operation,
                    offset,
                    0,
                    first.as_ptr() as u64,
                    count as u64,
                )?;
                offset += count as u64;
                let prior = if operation == p::DISK_INSTALL_ESP_VERIFY {
                    release.esp.bytes
                } else {
                    0
                };
                progress(prior + offset, 2 * release.esp.bytes);
            }
            if operation == p::DISK_INSTALL_ESP_WRITE {
                ioctl(&boot.handle, p::DISK_INSTALL_ESP_FLUSH, 0, 0, 0, 0)?;
            }
        }
        stage(Stage::Complete, plan.boot.disk)?;
        Ok(())
    })();
    for draft in plan.drafts() {
        let _ = ioctl(
            &disks[draft.disk].handle,
            p::DISK_INSTALL_RELEASE,
            0,
            0,
            0,
            0,
        );
    }
    result
}

fn part(d: &Disk, slot: usize, table: &disk::Table) -> Result<Handle> {
    let handle = d.open_part(slot)?;
    let result = disk::info(&handle)?;
    let expected = table[slot];
    if result.index != slot as u64 + 1
        || result.kind != expected.kind
        || result.first != expected.first
        || result.blocks != expected.last - expected.first + 1
        || result.guid == [0; 16]
        || (expected.id != [0; 16] && expected.id != result.guid)
    {
        return Err(-116);
    }
    Ok(handle)
}

fn boot_config(
    boot: &p::DiskInfo,
    root: &p::DiskInfo,
    data_disk: &p::DiskInfo,
    data: &p::DiskInfo,
    same: bool,
) -> Result<[u8; fat::CONFIG_BYTES]> {
    check_boot_selectors(boot, root.guid, data_disk, data.guid, same).map_err(|_| -22)?;
    let mut options = Text::<512>::new();
    let data_selector = if same { "same" } else { "gpt" };
    write!(
        options,
        "system-disk=auto system-gpt-id={} system-partuuid={} data-disk={} data-partuuid={}",
        Guid(boot.guid),
        Guid(root.guid),
        data_selector,
        Guid(data.guid)
    )
    .map_err(|_| -75)?;
    if !same {
        write!(options, " data-gpt-id={}", Guid(data_disk.guid)).map_err(|_| -75)?;
    }
    let options = super::string(options.bytes());
    let mut config = Text::<{ fat::CONFIG_BYTES }>::new();
    write!(
        config,
        r#"{{"version":1,"default":0,"timeout":1,"entries":["#
    )
    .map_err(|_| -75)?;
    for (index, (title, flag)) in [
        ("Gultall", ""),
        ("Gultall boot details", "boot-details"),
        ("Gultall without ACPI SCI", "m44-no-sci"),
        ("Gultall without panel control", "m44-no-panel"),
    ]
    .into_iter()
    .enumerate()
    {
        if index != 0 {
            config.write_char(',').map_err(|_| -75)?;
        }
        write!(config,
            r#"{{"title":"{title}","kernel":"\\gultall","options":"{options} {flag}","width":1920,"height":1080}}"#,
        ).map_err(|_| -75)?;
    }
    writeln!(config, "]}}").map_err(|_| -75)?;
    let mut output = [b' '; fat::CONFIG_BYTES];
    output[..config.bytes().len()].copy_from_slice(config.bytes());
    Ok(output)
}

fn file_error(action: u64, entry: Entry<'_>, offset: u64, reason: core::fmt::Arguments<'_>) {
    let mut text = Text::<384>::new();
    let _ = writeln!(
        text,
        "bitblast: file action {action} at offset {offset} on {}: {reason}",
        super::string(entry.path),
    );
    log(text.bytes());
}

fn file_op(
    handle: &Handle,
    action: u64,
    entry: Entry<'_>,
    offset: u64,
    buffer: u64,
    length: u64,
) -> Result<u64> {
    let descriptor = p::InstallFile {
        size: 80,
        version: 1,
        flags: 0,
        action,
        path: entry.path.as_ptr() as u64,
        path_length: entry.path.len() as u64,
        mode: if action <= p::INSTALL_SYMLINK {
            entry.mode
        } else {
            0
        },
        offset,
        buffer,
        length,
    };
    ioctl(
        handle,
        p::DISK_INSTALL_FILE,
        0,
        0,
        &descriptor as *const _ as u64,
        80,
    )
    .inspect_err(|error| file_error(action, entry, offset, format_args!("ioctl error {error}")))
}

fn populate(
    d: &Disk,
    part: &Handle,
    archive: &File,
    (first, second): (&mut [u8], &mut [u8]),
    accounts: Option<(&Form, [u8; 16])>,
    mut progress: impl FnMut(u64, u64),
) -> Result<()> {
    let h = &d.handle;
    let total = 2 * archive.bytes;
    ioctl(h, p::DISK_INSTALL_FORMAT, 0, part.0, 0, 0)?;
    ioctl(h, p::DISK_INSTALL_MOUNT, 0, part.0, 0, 0)?;
    source::archive(archive, |e| {
        let (buffer, length) = if e.kind == p::INSTALL_SYMLINK {
            (e.link.as_ptr() as u64, e.link.len() as u64)
        } else {
            (0, 0)
        };
        file_op(h, e.kind, e, 0, buffer, length)?;
        visit_file(archive, e, first, |offset, expected| {
            let written = file_op(
                h,
                p::INSTALL_WRITE,
                e,
                offset,
                expected.as_ptr() as u64,
                expected.len() as u64,
            )?;
            if written != expected.len() as u64 {
                file_error(
                    p::INSTALL_WRITE,
                    e,
                    offset,
                    format_args!("short write of {written} bytes"),
                );
                return Err(-5);
            }
            progress(e.offset + offset + expected.len() as u64, total);
            Ok(())
        })?;
        progress(e.offset + e.bytes, total);
        Ok(())
    })?;
    if let Some((accounts, partition)) = accounts {
        provision(h, accounts, partition)?;
    }
    ioctl(h, p::DISK_INSTALL_SEAL, 0, 0, 0, 0)?;
    let verify = if accounts.is_some() {
        p::INSTALL_VERIFY_ACCOUNTS
    } else {
        1
    };
    ioctl(h, p::DISK_INSTALL_MOUNT, verify, part.0, 0, 0)?;
    if let Some((form, _)) = accounts
        && let Some(expected) = automatic_setting(form)?
    {
        let mut actual = [0; 64];
        let count = file_op(
            h,
            p::INSTALL_READ,
            regular(AUTOMATIC_LOGIN, 0),
            0,
            actual.as_mut_ptr() as u64,
            actual.len() as u64,
        )? as usize;
        if actual.get(..count) != Some(expected.bytes()) {
            return Err(-5);
        }
    }
    progress(archive.bytes, total);
    source::archive(archive, |e| {
        let mut binding = p::InstallBinding::default();
        let bytes = size_of::<p::InstallBinding>() as u64;
        if file_op(
            h,
            p::INSTALL_STAT,
            e,
            0,
            &mut binding as *mut _ as u64,
            bytes,
        )? != bytes
            || binding.owner != 0
            || binding.stat.kind != e.kind
            || binding.stat.mode != e.mode
            || (e.kind == p::INSTALL_CREATE && binding.stat.size != e.bytes)
        {
            file_error(p::INSTALL_STAT, e, 0, format_args!("metadata mismatch"));
            return Err(-5);
        }
        if e.kind == p::INSTALL_SYMLINK {
            let n = file_op(
                h,
                p::INSTALL_READLINK,
                e,
                0,
                second.as_mut_ptr() as u64,
                second.len() as u64,
            )? as usize;
            if second.get(..n) != Some(e.link) {
                file_error(p::INSTALL_READLINK, e, 0, format_args!("target mismatch"));
                return Err(-5);
            }
        }
        visit_file(archive, e, first, |offset, expected| {
            let n = file_op(
                h,
                p::INSTALL_READ,
                e,
                offset,
                second.as_mut_ptr() as u64,
                expected.len() as u64,
            )? as usize;
            if second.get(..n) != Some(expected) {
                file_error(
                    p::INSTALL_READ,
                    e,
                    offset,
                    format_args!("readback mismatch ({n} bytes)"),
                );
                return Err(-5);
            }
            progress(
                archive.bytes + e.offset + offset + expected.len() as u64,
                total,
            );
            Ok(())
        })?;
        progress(archive.bytes + e.offset + e.bytes, total);
        Ok(())
    })?;
    ioctl(h, p::DISK_INSTALL_SEAL, 0, 0, 0, 0)?;
    progress(total, total);
    Ok(())
}

fn regular(path: &[u8], mode: u64) -> Entry<'_> {
    Entry {
        path,
        link: b"",
        kind: p::INSTALL_CREATE,
        mode,
        offset: 0,
        bytes: 0,
    }
}

fn write_bytes(handle: &Handle, path: &[u8], mut offset: u64, bytes: &[u8]) -> Result<()> {
    for chunk in bytes.chunks(CHUNK) {
        let size = chunk.len() as u64;
        let written = file_op(
            handle,
            p::INSTALL_WRITE,
            regular(path, 0),
            offset,
            chunk.as_ptr() as u64,
            size,
        )?;
        if written != size {
            return Err(-5);
        }
        offset = offset.checked_add(size).ok_or(-75)?;
    }
    Ok(())
}

fn provision(handle: &Handle, form: &Form, partition: [u8; 16]) -> Result<()> {
    let owner = form.users.first().ok_or(-22)?.id;
    let count = form.users.len().checked_add(1).ok_or(-75)?;
    let header = account::Header {
        partition,
        owner,
        count: u32::try_from(count).map_err(|_| -75)?,
        provisioning: account::Provisioning::Legacy,
    };
    let mut header_bytes = [0; account::HEADER_BYTES];
    let header = header.encode(&mut header_bytes).map_err(|_| -22)?;
    let mut sorted = Buffer::new();
    sorted.reserve(form.users.len())?;
    for user in form.users.iter() {
        sorted.push(user);
    }
    sorted.sort_unstable_by(|a, b| a.name.bytes().cmp(b.name.bytes()));
    let mut records = Buffer::new();
    records.reserve(count)?;
    let admin_uuid = password::uuid()?;
    if form.users.iter().any(|user| user.uuid == admin_uuid) {
        return Err(-5);
    }
    let admin = account::Account {
        name: account::ADMIN_NAME,
        id: account::ADMIN_ID,
        uuid: admin_uuid,
        enabled: false,
        must_change_password: false,
        home: None,
        verifier: None,
    };
    records.push(admin.encode().map_err(|_| -22)?);
    for user in sorted.iter() {
        let mut path = Text::<{ 5 + account::NAME_BYTES }>::new();
        write!(path, "home/{}", user.name.text()).map_err(|_| -75)?;
        let path = path.bytes();
        file_op(
            handle,
            p::INSTALL_MKDIR_OWNED,
            regular(path, 0),
            u64::from(user.id),
            user.uuid.as_ptr() as u64,
            user.uuid.len() as u64,
        )?;
        let mut stat = p::InstallBinding::default();
        let size = size_of::<p::InstallBinding>() as u64;
        if file_op(
            handle,
            p::INSTALL_STAT,
            regular(path, 0),
            0,
            &mut stat as *mut _ as u64,
            size,
        )? != size
            || stat.owner != u64::from(user.id)
            || stat.stat.kind != 1
            || stat.stat.mode != 0o700
        {
            return Err(-5);
        }
        let home = account::Home {
            inode: u32::try_from(stat.inode).map_err(|_| -5)?,
            generation: u32::try_from(stat.generation).map_err(|_| -5)?,
        };
        let user = account::Account {
            name: user.name.bytes(),
            id: user.id,
            uuid: user.uuid,
            enabled: true,
            must_change_password: false,
            home: Some(home),
            verifier: Some(account::Verifier {
                salt: &user.salt,
                hash: &user.hash,
            }),
        };
        records.push(user.encode().map_err(|_| -22)?);
    }
    let database = b"state/accounts";
    file_op(handle, p::INSTALL_CREATE, regular(database, 0o600), 0, 0, 0)?;
    write_bytes(handle, database, 0, header)?;
    write_bytes(
        handle,
        database,
        header.len() as u64,
        records.as_flattened(),
    )?;
    if let Some(setting) = automatic_setting(form)? {
        file_op(
            handle,
            p::INSTALL_CREATE,
            regular(AUTOMATIC_LOGIN, 0o600),
            0,
            0,
            0,
        )?;
        write_bytes(handle, AUTOMATIC_LOGIN, 0, setting.bytes())?;
    }
    Ok(())
}

fn automatic_setting(form: &Form) -> Result<Option<Text<64>>> {
    form.automatic
        .map(|index| {
            let mut setting = Text::<64>::new();
            writeln!(
                setting,
                "{{\"version\":1,\"account_id\":{}}}",
                form.users[index].id
            )
            .map_err(|_| -75)?;
            Ok(setting)
        })
        .transpose()
}

fn visit_file(
    archive: &File,
    entry: Entry<'_>,
    work: &mut [u8],
    mut handle: impl FnMut(u64, &[u8]) -> Result<()>,
) -> Result<()> {
    let mut offset = 0;
    while offset < entry.bytes {
        let n = (entry.bytes - offset).min(work.len() as u64) as usize;
        archive.read(entry.offset + offset, &mut work[..n])?;
        handle(offset, &work[..n])?;
        offset += n as u64;
    }
    Ok(())
}
