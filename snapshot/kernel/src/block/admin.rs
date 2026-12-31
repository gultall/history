//! Boot-attached block devices and their validated partition generations.
//! Devfs nodes pin identity. A per-disk gate orders destructive operations,
//! topology publication and mount admission.
mod format;
mod install;
mod label;
mod legacy;
mod removable;

use label::VolumeLabel;

pub(crate) use install::InstallOpen;
pub(crate) use install::{release_process, review_control};
use removable::removable_disk;
pub(crate) use removable::{Published, publish_removable};

/// Qualification images pin the single disposable NVMe attachment at spawn.
#[cfg(feature = "m38c-storage-fixture")]
pub(crate) struct StorageFixture(&'static Disk);

#[cfg(feature = "m38c-storage-fixture")]
impl StorageFixture {
    pub(crate) fn resolve() -> Result<Self, i64> {
        if !filesystem::live_installer() {
            return Err(-13);
        }
        let mut matches = disks().filter(|disk| {
            disk.serial.trim_ascii() == b"PG29-0" && disk.boot.iter().all(Option::is_none)
        });
        let disk = matches.next().ok_or(-19)?;
        if matches.next().is_some() {
            return Err(-17);
        }
        Ok(Self(disk))
    }
}

use super::{
    Device, DeviceRef,
    gpt::{self, Guid, SelectionError},
};
use crate::{
    ext4::{self, DynamicOrphanWorker, Volume},
    filesystem::{self, Context},
    fs_bytes::Bytes,
    fs_ref::Strong,
    heap::{Owned, Segmented},
    pci::Function,
    ramfs::Instance,
    sync::Lock,
    task::Task,
    vfs::{
        AccessContext, DeviceUpdate, FsError, FsResult, Guard, Location, Mount, Namespace, Sleeping,
    },
};
use core::fmt::Write as _;
use gultall_core::block::BlockError;

const INFO: u64 = 0x400;
const PARTITION: u64 = 0x401;
const REPLACE: u64 = 0x402;
const FORMAT: u64 = 0x403;
const MOUNT: u64 = 0x404;
const RESCAN: u64 = 0x405;
const MOUNT_PATH: u64 = 0x406;
const UNMOUNT: u64 = 0x407;
const QUERY_MOUNT_PATH: u64 = 0x408;
const CHECK: u64 = 0x409;
const REPAIR: u64 = 0x40a;
const NEXT_RECOVERY_FILE: u64 = 0x40b;
const RECOVER_FILE: u64 = 0x40c;
const GPT_BOUNDS: u64 = 0x40d;
const GPT_APPEND: u64 = 0x40e;
const GPT_TABLE: u64 = 0x40f;
const GPT_WRITE: u64 = 0x410;
const FORMAT_CAPACITY: u64 = 0x411;
const FORMAT_FAT32: u64 = 0x41e;
const FORMAT_EXFAT: u64 = 0x41f;
const FORMAT_VALIDATE_LABEL: u64 = 1;
const QUERY_LABEL: u64 = 0x426;
const MOUNT_READ_ONLY: u64 = 1;
const MOUNT_SESSION: u64 = 2;
const STALE: i64 = -116;
const REFRESH_FAILED: i64 = -117;

#[derive(Clone, Copy)]
pub(crate) struct Name {
    bytes: [u8; 32],
    len: usize,
}

impl Name {
    const EMPTY: Self = Self {
        bytes: [0; 32],
        len: 0,
    };

    fn new(args: core::fmt::Arguments<'_>) -> Self {
        let mut name = Self::EMPTY;
        name.write_fmt(args)
            .expect("hardware-bounded block node name");
        name
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }

    fn partition(self, part: u32) -> Self {
        let mut name = self;
        write!(name, "p{part}").expect("GPT-bounded partition suffix");
        name
    }
}

impl core::fmt::Write for Name {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        let end = self.len.checked_add(text.len()).ok_or(core::fmt::Error)?;
        self.bytes
            .get_mut(self.len..end)
            .ok_or(core::fmt::Error)?
            .copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(crate) struct BootMount {
    pub(crate) disk: &'static dyn Device,
    pub(crate) partition: Option<Guid>,
    pub(crate) path: &'static [u8],
}

struct Mounted {
    partition: Guid,
    mount: Option<Strong<Mount>>,
    label: VolumeLabel,
    next: Option<Owned<Self>>,
}

struct State {
    map: Option<gpt::Map>,
    legacy: Option<legacy::Layout>,
    unavailable: bool,
    removed: bool,
    alias_published: bool,
    layout: u64,
    revision: u64,
    mounts: Option<Owned<Mounted>>,
    install: Option<Owned<install::Reservation>>,
}

impl State {
    const fn new() -> Self {
        Self {
            map: None,
            legacy: None,
            unavailable: false,
            removed: false,
            alias_published: false,
            layout: 1,
            revision: 1,
            mounts: None,
            install: None,
        }
    }

    fn partitions(&self) -> impl Iterator<Item = gpt::Partition> + Clone {
        self.map
            .iter()
            .flat_map(gpt::Map::partitions)
            .chain(self.legacy.iter().flat_map(legacy::Layout::partitions))
    }

    fn mounts(&self) -> impl Iterator<Item = &Mounted> {
        core::iter::successors(self.mounts.as_deref(), |entry| entry.next.as_deref())
    }
}

struct Disk {
    device: DeviceRef,
    function: Function,
    namespace: u32,
    model: [u8; 40],
    serial: [u8; 20],
    name: Name,
    alias: Name,
    boot: [Option<BootMount>; 2], // The boot layout has at most / and /data.
    state: Sleeping<State>,
    installing: core::sync::atomic::AtomicBool,
    next: Option<&'static Self>,
}

#[derive(Clone)]
enum DiskRef {
    Boot(&'static Disk),
    Removable(Strong<Disk>),
}

impl crate::fs_ref::Retire for Disk {
    fn retire(&mut self, _: &mut crate::fs_ref::Pending) {}
}

impl core::ops::Deref for DiskRef {
    type Target = Disk;

    fn deref(&self) -> &Disk {
        match self {
            Self::Boot(disk) => disk,
            Self::Removable(disk) => disk,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Node {
    disk: DiskRef,
    partition: Option<(u64, gpt::Partition)>,
}

impl Node {
    pub(crate) fn install_open(&self) -> Option<InstallOpen> {
        match self.disk {
            DiskRef::Boot(disk) if self.partition.is_none() => Some(InstallOpen::new(disk)),
            _ => None,
        }
    }
}

static DISKS: Lock<Option<&'static Disk>> = Lock::new(None);

fn disks() -> impl Iterator<Item = &'static Disk> {
    core::iter::successors(*DISKS.lock(), |disk| disk.next)
}

/// Resolve a pinned ext4 span to the current devfs names. The mount pins
/// the partition generation while the disk's gate protects map inspection.
pub(crate) fn span_names(span: &super::Span) -> FsResult<Option<(Name, Name)>> {
    let disk = disks()
        .find(|disk| span.same_device(&*disk.device))
        .map(DiskRef::Boot)
        .or_else(|| removable_disk(span));
    let Some(disk) = disk else {
        return Ok(None);
    };
    let state = disk.state.lock()?;
    Ok(state
        .partitions()
        .find(|part| span.same_range(&disk.span(part)))
        .map(|part| (disk.name.partition(part.index), disk.name))
        .or_else(|| {
            span.same_range(&super::Span::whole_device(disk.device.clone()))
                .then_some((disk.name, disk.name))
        }))
}

fn dev_directory(namespace: &Namespace) -> FsResult<Location> {
    namespace.resolve(&AccessContext::Kernel, &namespace.root()?, b"/dev")
}

fn identity(disk: &crate::nvme::Disk) -> Option<u64> {
    let serial = disk.serial.trim_ascii();
    if serial.is_empty()
        || !serial.iter().all(|&byte| (32..127).contains(&byte))
        || serial.iter().all(|&byte| byte == b'0')
    {
        return None;
    }
    // A repeatable alias is a hint to this machine's operator. Ambiguous
    // serial tuples or hash collisions suppress aliases for all contenders.
    Some(
        disk.model
            .iter()
            .chain(&disk.serial)
            .copied()
            .chain(disk.namespace.to_le_bytes())
            .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
            }),
    )
}

impl Disk {
    fn span(&self, part: &gpt::Partition) -> super::Span {
        part.owned_span(self.device.clone())
    }

    fn in_use(&self, state: &State, part: Option<Guid>) -> bool {
        self.boot
            .iter()
            .flatten()
            .any(|boot| part.is_none() || boot.partition.is_none() || boot.partition == part)
            || state
                .mounts()
                .any(|mount| part.is_none_or(|id| mount.partition == id))
    }

    fn mount_path(
        &self,
        namespace: &Namespace,
        state: &State,
        part: Guid,
        bytes: &mut [u8],
    ) -> FsResult<bool> {
        let mut at = 0;
        for boot in self
            .boot
            .iter()
            .flatten()
            .filter(|boot| boot.partition.is_none_or(|id| id == part))
        {
            if at != 0 {
                bytes[at] = b',';
                at += 1;
            }
            bytes[at..at + boot.path.len()].copy_from_slice(boot.path);
            at += boot.path.len();
        }
        if let Some(mount) = state.mounts().find(|mount| mount.partition == part) {
            match namespace.mount_path(mount.mount.as_ref().unwrap(), bytes) {
                Err(FsError::Range) => return Ok(false),
                other => {
                    other?;
                }
            }
        }
        Ok(true)
    }

    fn clear(&self, state: &mut State, namespace: &Namespace, dir: &Location) -> FsResult<()> {
        let layout = state.layout.checked_add(1).ok_or(FsError::Overflow)?;
        let revision = state.revision.checked_add(1).ok_or(FsError::Overflow)?;
        namespace.replace_devices(
            dir,
            DeviceUpdate::new(),
            state
                .partitions()
                .map(|part| self.name.partition(part.index)),
        )?;
        state.map = None;
        state.legacy = None;
        state.unavailable = true;
        state.layout = layout;
        state.revision = revision;
        Ok(())
    }
}

impl DiskRef {
    fn scan(&self, state: &mut State, namespace: &Namespace, dir: &Location) -> Result<(), i64> {
        let map = match gpt::read_verified(&*self.device) {
            Ok(map) => map,
            Err(SelectionError::InvalidTable) => {
                state.unavailable = false;
                if matches!(self, Self::Removable(_)) {
                    let legacy = legacy::discover(&*self.device).map_err(block_error)?;
                    let mut update = DeviceUpdate::new();
                    if let Some(table) = &legacy {
                        self.stage_partitions(&mut update, dir, table.partitions(), state.layout)
                            .map_err(filesystem::errno)?;
                        namespace
                            .replace_devices(dir, update, core::iter::empty())
                            .map_err(filesystem::errno)?;
                        state.legacy = legacy;
                        return Ok(());
                    }
                }
                return Err(-95);
            }
            Err(error) => {
                state.unavailable = true;
                return Err(map_error(error));
            }
        };
        self.publish(state, namespace, dir, map)
    }

    fn publish(
        &self,
        state: &mut State,
        namespace: &Namespace,
        dir: &Location,
        map: gpt::Map,
    ) -> Result<(), i64> {
        let mut update = DeviceUpdate::new();
        self.stage_partitions(&mut update, dir, map.partitions(), state.layout)
            .map_err(filesystem::errno)?;
        namespace
            .replace_devices(dir, update, core::iter::empty())
            .map_err(filesystem::errno)?;
        state.map = Some(map);
        state.unavailable = false;
        Ok(())
    }

    fn stage_partitions(
        &self,
        update: &mut DeviceUpdate,
        dir: &Location,
        parts: impl Iterator<Item = gpt::Partition>,
        generation: u64,
    ) -> FsResult<()> {
        for part in parts {
            let device = crate::device::Device::block(Node {
                disk: self.clone(),
                partition: Some((generation, part)),
            })?;
            update.stage(dir, self.name.partition(part.index).bytes(), device)?;
        }
        Ok(())
    }
}

/// Snapshot the complete input before taking the disk gate. The wire format
/// cannot name an existing entry or a raw sector write.
fn gpt_ranges(task: &Task, request: &Request) -> Result<crate::heap::Allocation, i64> {
    if request.cursor != 0 || request.length == 0 || !request.length.is_multiple_of(16) {
        return Err(-22);
    }
    if request.length / 16 > gpt::ENTRY_COUNT as u64 {
        return Err(-28);
    }
    let mut bytes = crate::heap::Allocation::new(request.length as usize, 1).map_err(|_| -12)?;
    // SAFETY: this preemptible syscall pins the current task's active space.
    unsafe { task.space.copy_user(request.buffer, bytes.as_mut_slice()) }.map_err(|error| {
        match error {
            gultall_core::Error::Exhausted => -12,
            _ => -14,
        }
    })?;
    Ok(bytes)
}

fn commit_gpt(
    disk: &DiskRef,
    state: &mut State,
    namespace: &Namespace,
    proposed: &gpt::Map,
    initialize: bool,
) -> Result<u64, i64> {
    let dir = dev_directory(namespace).map_err(filesystem::errno)?;
    disk.clear(state, namespace, &dir)
        .map_err(filesystem::errno)?;
    proposed.write_update(&*disk.device).map_err(block_error)?;
    if initialize {
        gpt::write_mbr(&*disk.device).map_err(block_error)?;
    }
    publish_committed_gpt(disk, state, namespace, &dir, proposed)
}

#[inline(never)]
fn publish_committed_gpt(
    disk: &DiskRef,
    state: &mut State,
    namespace: &Namespace,
    dir: &Location,
    proposed: &gpt::Map,
) -> Result<u64, i64> {
    let readback = gpt::read_verified(&*disk.device).map_err(|error| match error {
        SelectionError::InvalidTable => -5,
        other => map_error(other),
    })?;
    if !proposed.same_layout(&readback) {
        return Err(-5);
    }
    disk.publish(state, namespace, dir, readback)
        .map_err(|error| {
            crate::klog::public!("disk: GPT written but partition publication failed ({error})");
            REFRESH_FAILED
        })?;
    Ok(0)
}

fn snapshot_table(task: &Task, request: &Request) -> Result<gpt::Table, i64> {
    if request.cursor > 1 || request.length != gpt::TABLE_BYTES as u64 {
        return Err(-22);
    }
    gultall_core::user_range(request.buffer, request.length).map_err(|_| -14)?;
    let mut table = gpt::allocate_table().map_err(block_error)?;
    for (index, page) in table.iter_mut().enumerate() {
        // SAFETY: this syscall pins the active task and copy_user pins each
        // mapped range. The complete private result is validated before use.
        unsafe {
            task.space
                .copy_user(request.buffer + 4096 * index as u64, page.as_mut_slice())
        }
        .map_err(|error| {
            if error == gultall_core::Error::Exhausted {
                -12
            } else {
                -14
            }
        })?;
    }
    Ok(table)
}

fn verify_gpt(disk: &Disk, state: &State) -> Result<Option<gpt::Map>, i64> {
    if state.unavailable {
        return Err(-5);
    }
    match (gpt::read_verified(&*disk.device), &state.map) {
        (Ok(fresh), Some(current)) if fresh.same_layout(current) => Ok(Some(fresh)),
        (Err(SelectionError::InvalidTable), None) => Ok(None),
        (Err(SelectionError::Io(error)), _) => Err(block_error(error)),
        _ => Err(STALE),
    }
}

// Keep the funded readback Map out of callers' stack frames when they
// only need the generation check before admitted storage I/O.
#[inline(never)]
fn verify_current_gpt(disk: &Disk, state: &State) -> Result<(), i64> {
    verify_gpt(disk, state).map(drop)
}

struct Discovery {
    device: &'static dyn Device,
    function: Function,
    namespace: u32,
    name: Name,
    alias: Name,
    model: [u8; 40],
    serial: [u8; 20],
}

fn label(text: &[u8]) -> [u8; 40] {
    let mut model = [0; 40];
    model[..text.len()].copy_from_slice(text);
    model
}

fn discover() -> impl Iterator<Item = Discovery> {
    let usb = crate::usb::root().map(|(function, device)| Discovery {
        device,
        function,
        namespace: 0,
        name: Name::new(format_args!("usb0")),
        alias: Name::EMPTY,
        model: label(b"USB boot medium"),
        serial: [0; 20],
    });
    let nvme = crate::nvme::disks().enumerate().map(|(index, disk)| {
        let alias = identity(disk)
            .filter(|id| {
                crate::nvme::disks()
                    .filter(|disk| identity(disk) == Some(*id))
                    .count()
                    == 1
            })
            .map_or(Name::EMPTY, |id| {
                Name::new(format_args!("nvme-id-{id:016x}"))
            });
        Discovery {
            device: disk,
            function: disk.function,
            namespace: disk.namespace,
            name: Name::new(format_args!("nvme{index}")),
            alias,
            model: disk.model,
            serial: disk.serial,
        }
    });
    let virtio = crate::virtio_blk::disks()
        .enumerate()
        .map(|(index, (function, device))| Discovery {
            device,
            function,
            namespace: 0,
            name: Name::new(format_args!("vd{index}")),
            alias: Name::EMPTY,
            model: label(b"Virtio block"),
            serial: [0; 20],
        });
    usb.into_iter().chain(nvme).chain(virtio)
}

/// Publish all attached disks after their independent activation workers
/// finish. Boot mounts are already known and recorded by backing identity.
pub(crate) fn register(namespace: &Namespace, boot: [Option<BootMount>; 2]) -> FsResult<bool> {
    crate::virtio_blk::wait_initial()?;
    register_online(namespace, boot)
}

/// Publish online disks. Qualification can deliberately hold an unrelated
/// attachment until after init starts, so that caller cannot wait for it here.
pub(crate) fn register_online(
    namespace: &Namespace,
    boot: [Option<BootMount>; 2],
) -> FsResult<bool> {
    let dir = dev_directory(namespace)?;
    let mut mountable = false;
    for found in discover() {
        let name = found.name;
        match register_disk(namespace, &dir, found, boot) {
            Ok(available) => mountable |= available,
            Err(error) => crate::klog::public!(
                "disk {}: registration failed: {error:?}",
                core::str::from_utf8(name.bytes()).unwrap()
            ),
        }
    }
    Ok(mountable)
}

fn register_disk(
    namespace: &Namespace,
    dir: &Location,
    found: Discovery,
    boot: [Option<BootMount>; 2],
) -> FsResult<bool> {
    let boot = boot.map(|mount| mount.filter(|mount| core::ptr::addr_eq(mount.disk, found.device)));
    let owner = Owned::new(Disk {
        device: DeviceRef::Boot(found.device),
        function: found.function,
        namespace: found.namespace,
        model: found.model,
        serial: found.serial,
        name: found.name,
        alias: found.alias,
        boot,
        state: Sleeping::new(State::new()),
        installing: core::sync::atomic::AtomicBool::new(false),
        next: *DISKS.lock(),
    })?;
    let raw = core::ptr::from_ref(&*owner);
    // SAFETY: successful registration pins this disk for the boot. On
    // registration failure the unpublished node and disk are dropped.
    let disk = unsafe { &*raw };
    let node = crate::device::Device::block(Node {
        disk: DiskRef::Boot(disk),
        partition: None,
    })?;
    namespace.register(dir, found.name.bytes(), node)?;
    core::mem::forget(owner);
    *DISKS.lock() = Some(disk);
    if let Err(error) = crate::system_reports::register_disk(
        namespace,
        found.name,
        found.name,
        DeviceRef::Boot(found.device),
    ) {
        crate::klog::public!("disk: report registration failed: {error:?}");
    }

    let mut state = disk.state.lock()?;
    if !found.alias.bytes().is_empty() {
        match namespace.register_device_alias(dir, found.alias.bytes(), found.name.bytes()) {
            Ok(()) => state.alias_published = true,
            Err(error) => crate::klog::public!("disk: stable alias unavailable: {error:?}"),
        }
    }
    if let Err(error) = DiskRef::Boot(disk).scan(&mut state, namespace, dir)
        && error != -95
    {
        state.unavailable = true;
        crate::klog::public!(
            "disk {}: partition scan failed ({error})",
            core::str::from_utf8(found.name.bytes()).unwrap()
        );
    }
    Ok(!disk.in_use(&state, None)
        || state.map.as_ref().is_some_and(|map| {
            map.partitions()
                .any(|part| part.kind == gpt::LINUX && !disk.in_use(&state, Some(part.id)))
        }))
}

pub(crate) fn block_error(error: BlockError) -> i64 {
    match error {
        BlockError::InvalidRange => -22,
        BlockError::Overflow => -75,
        BlockError::Exhausted => -12,
        BlockError::Cancelled => -125,
        BlockError::ReadOnly => -30,
        BlockError::Unsupported => -95,
        BlockError::DeviceLost | BlockError::Io => -5,
    }
}

fn map_error(error: SelectionError) -> i64 {
    match error {
        SelectionError::Io(error) => block_error(error),
        SelectionError::PartitionAbsent | SelectionError::WrongDisk => -2,
        SelectionError::InvalidTable | SelectionError::Ambiguous => -95,
    }
}

fn output(task: &Task, address: u64, len: u64, bytes: &[u8]) -> Result<(), i64> {
    if len != bytes.len() as u64 {
        return Err(-22);
    }
    let vm = task.space.resident().map_err(|_| -125)?;
    vm.writable(address, len).map_err(|_| -14)?;
    vm.write(address, bytes).map_err(|_| -14)
}

fn inspect(
    task: &Task,
    namespace: &Namespace,
    disk: &Disk,
    state: &State,
    part: Option<gpt::Partition>,
    request: &Request,
) -> Result<u64, i64> {
    let mut record = [0; 480];
    let geometry = disk.device.geometry();
    let mut flags =
        u64::from(state.install.is_some() || disk.in_use(state, part.as_ref().map(|part| part.id)));
    if state.map.is_some() {
        flags |= 2;
    }
    if let Some(legacy) = &state.legacy {
        flags |= if legacy.whole { 64 } else { 32 };
    }
    if state.unavailable {
        flags |= 4;
    }
    if matches!(disk.device, DeviceRef::Usb(_)) {
        flags |= 16;
    }
    let (blocks, index, first, name) = if let Some(part) = part {
        if state.map.is_some() {
            record[64..80].copy_from_slice(&part.id.bytes());
            record[80..96].copy_from_slice(&part.kind.bytes());
        }
        if !disk
            .mount_path(namespace, state, part.id, &mut record[220..])
            .map_err(filesystem::errno)?
        {
            flags |= 8;
        }
        (
            part.last - part.first + 1,
            u64::from(part.index),
            part.first,
            disk.name.partition(part.index),
        )
    } else {
        if let Some(map) = &state.map {
            record[64..80].copy_from_slice(&map.id().bytes());
        }
        if state.alias_published {
            record[188..220].copy_from_slice(&disk.alias.bytes);
        }
        (geometry.blocks, 0, 0, disk.name)
    };
    for (index, field) in [
        u64::from(disk.function.0),
        blocks,
        u64::from(geometry.logical_size),
        u64::from(disk.namespace),
        state.revision,
        index,
        first,
        flags,
    ]
    .into_iter()
    .enumerate()
    {
        record[index * 8..][..8].copy_from_slice(&field.to_le_bytes());
    }
    record[96..136].copy_from_slice(&disk.model);
    record[136..156].copy_from_slice(&disk.serial);
    record[156..188].copy_from_slice(&name.bytes);
    output(task, request.buffer, request.length, &record)?;
    Ok(1)
}

struct Request {
    revision: u64,
    cursor: u64,
    buffer: u64,
    length: u64,
}

/// The block ioctl range is disjoint from the other device families.
pub(crate) fn is_ioctl(op: u64) -> bool {
    (INFO..=FORMAT_EXFAT).contains(&op) || op == QUERY_LABEL
}

/// Authorize against the invoking handle and retain its open location for
/// the duration of the operation. Resolve secondary handles independently.
#[inline(never)]
pub(crate) fn ioctl(task: &Task, handle: u64, op: u64, arg: u64) -> Result<u64, i64> {
    let pending_install = (install::RESERVE..install::ESP_READ).contains(&op);
    #[cfg(feature = "m38c-storage-fixture")]
    let fixture = pending_install && task.space.storage_fixture.is_some();
    #[cfg(not(feature = "m38c-storage-fixture"))]
    let fixture = false;
    if !pending_install || fixture {
        return ioctl_inner(task, handle, op, arg, None);
    }
    // Begin admission before decoding the open and descriptor. Every failed
    // reservation or validation by the recipient can then unwind the set.
    let mut gate = install::review_gate(task)?;
    let review = gate.as_mut().expect("approved installer");
    let result = ioctl_inner(task, handle, op, arg, Some(review));
    if (op != install::RELEASE && result.is_err()) || (op == install::RELEASE && result.is_ok()) {
        review.invalidate();
    }
    result
}

fn ioctl_inner(
    task: &Task,
    handle: u64,
    op: u64,
    arg: u64,
    review: Option<&mut install::Review>,
) -> Result<u64, i64> {
    let context = task.space.fs.as_ref().ok_or(-22)?;
    filesystem::live(task)?;
    let rights = match op {
        INFO | PARTITION | QUERY_MOUNT_PATH | QUERY_LABEL | CHECK | NEXT_RECOVERY_FILE
        | GPT_BOUNDS | GPT_TABLE | FORMAT_CAPACITY => filesystem::METADATA,
        REPLACE
        | FORMAT
        | FORMAT_FAT32
        | FORMAT_EXFAT
        | MOUNT
        | MOUNT_PATH
        | UNMOUNT
        | RESCAN
        | REPAIR
        | RECOVER_FILE
        | GPT_APPEND
        | GPT_WRITE
        | install::RESERVE..=install::ESP_READ => filesystem::CONTROL,
        _ => return Err(-25),
    };
    let object = crate::threads::lookup(&task.space, handle, 6, rights)?;
    let open = object.fs.as_ref().ok_or(-95)?;
    let device = open.location.device().map_err(filesystem::errno)?;
    let node = device
        .as_ref()
        .and_then(|device| device.block.as_ref())
        .ok_or(-95)?;
    let mutating = rights == filesystem::CONTROL;
    if mutating
        && filesystem::installed_recovery()
        && !(task.space.recovery_mount && matches!(op, MOUNT_PATH | UNMOUNT))
    {
        return Err(-13);
    }
    #[cfg(feature = "m38c-storage-fixture")]
    let fixture = if (install::RESERVE..=install::ESP_READ).contains(&op) {
        if let Some(grant) = task.space.storage_fixture.as_ref() {
            if !core::ptr::eq(grant.0, &*node.disk) {
                return Err(-13);
            }
            true
        } else {
            false
        }
    } else {
        false
    };
    #[cfg(not(feature = "m38c-storage-fixture"))]
    let fixture = false;
    if (install::RESERVE..=install::ESP_READ).contains(&op)
        && !fixture
        && (!filesystem::live_installer()
            || task.space.principal.is_none()
            || !task
                .space
                .login
                .as_ref()
                .is_some_and(|session| session.signed_in() && session.active()))
    {
        return Err(-13);
    }
    let [_, _, _, revision, cursor, buffer, length] = filesystem::descriptor(task, arg, 0)?;
    let request = Request {
        revision,
        cursor,
        buffer,
        length,
    };
    if (install::RESERVE..install::ESP_READ).contains(&op) {
        return open
            .install
            .as_ref()
            .ok_or(-22)?
            .operate(task, context, handle, op, &request, review);
    }
    if mutating
        && node
            .disk
            .installing
            .load(core::sync::atomic::Ordering::Acquire)
    {
        return Err(-16);
    }
    operate(task, context, node, op, &request, mutating)
}

/// The presentation revision is checked under the same gate as the in-use
/// state. Hold the invoking object in the caller across this operation.
fn operate(
    task: &Task,
    context: &Context,
    node: &Node,
    op: u64,
    request: &Request,
    mutating: bool,
) -> Result<u64, i64> {
    let disk = &node.disk;
    let table = if op == GPT_WRITE {
        if node.partition.is_some() {
            return Err(-22);
        }
        Some(snapshot_table(task, request)?)
    } else {
        None
    };
    let ranges = if op == GPT_APPEND {
        if node.partition.is_some() {
            return Err(-22);
        }
        Some(gpt_ranges(task, request)?)
    } else {
        None
    };
    let mut name = [0; 255];
    let name = if op == MOUNT {
        let len = usize::try_from(request.length).map_err(|_| -36)?;
        let bytes = name.get_mut(..len).ok_or(-36)?;
        // SAFETY: the current syscall pins the caller, and the VM helper
        // makes a checked snapshot into a bounded kernel buffer.
        unsafe { task.space.copy_user(request.buffer, bytes) }.map_err(|error| match error {
            gultall_core::Error::Exhausted => -12,
            _ => -14,
        })?;
        crate::vfs::name_valid::<[u8]>(bytes).map_err(filesystem::errno)?;
        if bytes == b"host" {
            return Err(-16);
        }
        bytes
    } else {
        &mut name[..0]
    };
    let path = if op == MOUNT_PATH {
        if request.cursor & !(MOUNT_READ_ONLY | MOUNT_SESSION) != 0 {
            return Err(-22);
        }
        Some(filesystem::path(task, request.buffer, request.length)?)
    } else {
        None
    };
    let confirmed = if op == MOUNT_PATH && request.revision != 0 {
        Some(crate::threads::lookup(
            &task.space,
            request.revision,
            6,
            filesystem::METADATA,
        )?)
    } else {
        None
    };
    let mut state = disk.state.lock().map_err(filesystem::errno)?;
    if state.removed {
        return Err(-19);
    }
    if mutating && disk.installing.load(core::sync::atomic::Ordering::Acquire) {
        return Err(-16);
    }
    let part = match node.partition {
        Some((layout, part)) if layout == state.layout => Some(part),
        Some(_) => return Err(STALE),
        None => None,
    };
    match op {
        install::ESP_READ => {
            let part = part.ok_or(-22)?;
            if part.kind != gpt::ESP {
                return Err(-13);
            }
            if request.revision != state.revision {
                return Err(STALE);
            }
            verify_gpt(disk, &state)?;
            install::read_esp(task, disk.span(&part), request)
        }
        INFO => inspect(task, context.namespace, disk, &state, part, request),
        PARTITION => {
            if part.is_some() {
                return Err(-22);
            }
            if state.unavailable {
                return Err(-5);
            }
            let part = state
                .partitions()
                .filter(|part| u64::from(part.index) > request.cursor)
                .min_by_key(|part| part.index);
            match part {
                Some(part) => inspect(task, context.namespace, disk, &state, Some(part), request),
                None => Ok(0),
            }
        }
        GPT_BOUNDS => {
            if part.is_some() || request.cursor != 0 {
                return Err(-22);
            }
            if request.revision != state.revision {
                return Err(STALE);
            }
            if state.unavailable {
                return Err(-5);
            }
            let geometry = disk.device.geometry();
            let (first, last) = match &state.map {
                Some(map) => map.usable(),
                None => gpt::empty_bounds(geometry).map_err(block_error)?,
            };
            let mut record = [0; 32];
            let alignment = gpt::ALIGNMENT_BYTES / u64::from(geometry.logical_size);
            for (chunk, value) in record.as_chunks_mut::<8>().0.iter_mut().zip([
                first,
                last,
                gpt::ENTRY_COUNT as u64,
                alignment,
            ]) {
                *chunk = value.to_le_bytes();
            }
            output(task, request.buffer, request.length, &record)?;
            Ok(1)
        }
        GPT_TABLE => {
            if part.is_some() || request.cursor != 0 || request.length != gpt::TABLE_BYTES as u64 {
                return Err(-22);
            }
            if request.revision != state.revision {
                return Err(STALE);
            }
            if state.unavailable {
                return Err(-5);
            }
            let map = state.map.as_ref().ok_or(-95)?;
            let vm = task.space.resident().map_err(|_| -125)?;
            vm.writable(request.buffer, request.length)
                .map_err(|_| -14)?;
            for (index, page) in map.pages().enumerate() {
                vm.write(request.buffer + 4096 * index as u64, page)
                    .map_err(|_| -14)?;
            }
            Ok(1)
        }
        FORMAT_CAPACITY => {
            let mut geometry = disk.device.geometry();
            if part.is_some() || request.cursor > geometry.blocks || request.length != 32 {
                return Err(-22);
            }
            if request.revision != state.revision {
                return Err(STALE);
            }
            if state.unavailable {
                return Err(-5);
            }
            geometry.blocks = request.cursor;
            let capacity = crate::ext4::format::capacity(geometry).map_err(filesystem::errno)?;
            let mut record = [0; 32];
            for (chunk, value) in record.as_chunks_mut::<8>().0.iter_mut().zip(capacity) {
                *chunk = value.to_le_bytes();
            }
            output(task, request.buffer, request.length, &record)?;
            Ok(1)
        }
        GPT_APPEND | GPT_WRITE => {
            if disk.in_use(&state, None) {
                return Err(-16);
            }
            if request.revision != state.revision {
                return Err(STALE);
            }
            let initialize = op == GPT_WRITE && request.cursor == 1;
            let geometry = disk.device.geometry();
            let mut proposed = match (verify_gpt(disk, &state)?, initialize) {
                (Some(map), false) => map,
                (None, true) => gpt::empty_map(geometry).map_err(block_error)?,
                _ => return Err(-95),
            };
            // Build either proposal here so Append and post-write readback
            // do not nest another Map-sized frame on the task kernel stack.
            if let Some(ranges) = ranges.as_ref() {
                let ranges = ranges.as_slice().as_chunks::<16>().0;
                if ranges.len() > gpt::ENTRY_COUNT - proposed.partitions().count() {
                    return Err(-28);
                }
                proposed
                    .append(ranges, geometry.logical_size)
                    .map_err(block_error)?;
            } else {
                proposed
                    .edit(table.unwrap(), geometry.logical_size)
                    .map_err(block_error)?;
            }
            commit_gpt(disk, &mut state, context.namespace, &proposed, initialize)
        }
        REPLACE | RESCAN => {
            if part.is_some() {
                return Err(-22);
            }
            if disk.in_use(&state, None) {
                return Err(-16);
            }
            if op == REPLACE {
                if request.revision != state.revision {
                    return Err(STALE);
                }
                verify_gpt(disk, &state)?;
            }
            let dir = dev_directory(context.namespace).map_err(filesystem::errno)?;
            disk.clear(&mut state, context.namespace, &dir)
                .map_err(filesystem::errno)?;
            if op == REPLACE {
                gpt::replace(&*disk.device).map_err(block_error)?;
            }
            disk.scan(&mut state, context.namespace, &dir)
                .map_err(|error| {
                    if op == REPLACE {
                        state.unavailable = true;
                        crate::klog::public!(
                            "disk: GPT written but partition publication failed ({error})"
                        );
                        REFRESH_FAILED
                    } else {
                        error
                    }
                })?;
            Ok(0)
        }
        QUERY_MOUNT_PATH => {
            let part = part.ok_or(-22)?;
            let capacity = filesystem::interval(request.buffer, request.length)?;
            let mut bytes = Segmented::new(capacity).map_err(|e| filesystem::errno(e.into()))?;
            let entry = state
                .mounts()
                .find(|mount| mount.partition == part.id)
                .ok_or(-2)?;
            let size = context
                .namespace
                .mount_path(entry.mount.as_ref().unwrap(), &mut bytes)
                .map_err(filesystem::errno)?;
            let vm = task.space.resident().map_err(|_| -125)?;
            vm.writable(request.buffer, request.length)
                .map_err(|_| -14)?;
            filesystem::output(&vm, request.buffer, &bytes, size);
            Ok(size as u64)
        }
        QUERY_LABEL => {
            let part = part.ok_or(-22)?;
            if request.cursor != 0 || request.revision != 0 {
                return Err(-22);
            }
            let volume_label =
                if let Some(entry) = state.mounts().find(|mount| mount.partition == part.id) {
                    if !Namespace::mount_allows_session(
                        entry.mount.as_ref().unwrap(),
                        task.space.login.as_deref(),
                    ) {
                        return Err(-13);
                    }
                    entry.label
                } else {
                    let span = disk.span(&part);
                    if !span.removable_attachment() {
                        return Err(-2);
                    }
                    if state.unavailable || disk.in_use(&state, Some(part.id)) {
                        return Err(-16);
                    }
                    let foreign = foreign_filesystem(&span)?;
                    if !foreign && !native_filesystem(&span)? {
                        return Err(-95);
                    }
                    read_volume_label(&span, foreign)
                };
            let label = volume_label.bytes();
            if label.len() as u64 > request.length {
                return Err(-34);
            }
            if !label.is_empty() {
                let vm = task.space.resident().map_err(|_| -125)?;
                vm.writable(request.buffer, request.length)
                    .map_err(|_| -14)?;
                vm.write(request.buffer, label).map_err(|_| -14)?;
            }
            Ok(label.len() as u64)
        }
        UNMOUNT => {
            let part = part.ok_or(-22)?;
            if let Some(mounted) = state.mounts().find(|mount| mount.partition == part.id)
                && !Namespace::mount_allows_session(
                    mounted.mount.as_ref().unwrap(),
                    task.space.login.as_deref(),
                )
            {
                return Err(-13);
            }
            unmount(context.namespace, &mut state, part.id).map_err(filesystem::errno)?;
            Ok(0)
        }
        CHECK | REPAIR | NEXT_RECOVERY_FILE | RECOVER_FILE => {
            let part = part.ok_or(-22)?;
            if disk.in_use(&state, Some(part.id)) {
                return Err(-16);
            }
            if part.kind != gpt::LINUX {
                return Err(-95);
            }
            let span = disk.span(&part);
            let result_bytes = match op {
                CHECK | REPAIR => 40,
                NEXT_RECOVERY_FILE => 16,
                _ => 0,
            };
            if request.length != result_bytes || (result_bytes == 0 && request.buffer != 0) {
                return Err(-22);
            }
            if result_bytes != 0 {
                let vm = task.space.resident().map_err(|_| -125)?;
                vm.writable(request.buffer, result_bytes).map_err(|_| -14)?;
            }
            match op {
                CHECK | REPAIR => {
                    if request.cursor != 0 || (op == CHECK && request.revision != 0) {
                        return Err(-22);
                    }
                    if op == REPAIR {
                        if request.revision != state.revision {
                            return Err(STALE);
                        }
                        state.revision = state.revision.checked_add(1).ok_or(-75)?;
                    }
                    let record = ext4::check::inspect(span, op == REPAIR, task)
                        .map_err(filesystem::errno)?;
                    output(
                        task,
                        request.buffer,
                        request.length,
                        filesystem::words_bytes(&record),
                    )?;
                    Ok(0)
                }
                NEXT_RECOVERY_FILE => {
                    if request.revision != 0 {
                        return Err(-22);
                    }
                    let after = u32::try_from(request.cursor).map_err(|_| -22)?;
                    let Some(record) =
                        ext4::check::next_file(span, after, task).map_err(filesystem::errno)?
                    else {
                        return Ok(0);
                    };
                    output(
                        task,
                        request.buffer,
                        request.length,
                        filesystem::words_bytes(&record),
                    )?;
                    Ok(1)
                }
                RECOVER_FILE => {
                    let number = u32::try_from(request.cursor).map_err(|_| -22)?;
                    let dest = crate::threads::lookup(
                        &task.space,
                        request.revision,
                        6,
                        filesystem::WRITE | filesystem::TRUNCATE,
                    )?;
                    let loc = &dest.fs.as_ref().ok_or(-95)?.location;
                    ext4::check::recover_file(span, number, loc, task)
                        .map_err(filesystem::errno)?;
                    Ok(0)
                }
                _ => unreachable!(),
            }
        }
        FORMAT | FORMAT_FAT32 | FORMAT_EXFAT | MOUNT | MOUNT_PATH => {
            let part = part.ok_or(-22)?;
            if disk.in_use(&state, Some(part.id)) {
                return Err(-16);
            }
            let formatting = matches!(op, FORMAT | FORMAT_FAT32 | FORMAT_EXFAT);
            if formatting && state.map.is_none() {
                return Err(-95);
            }
            if formatting && part.kind == gpt::ESP && disk.boot.iter().any(Option::is_some) {
                // Firmware uses the boot disk's ESP even though it is not
                // mounted in the running namespace.
                return Err(-16);
            }
            let span = disk.span(&part);
            if formatting {
                if request.cursor & !FORMAT_VALIDATE_LABEL != 0
                    || (request.buffer == 0) != (request.length == 0)
                {
                    return Err(-22);
                }
                if request.revision != state.revision {
                    return Err(STALE);
                }
                let mut bytes = [0; 44];
                let len = usize::try_from(request.length).map_err(|_| -36)?;
                let label = bytes.get_mut(..len).ok_or(-36)?;
                if !label.is_empty() {
                    // SAFETY: snapshot the counted user buffer before any disk writes.
                    unsafe { task.space.copy_user(request.buffer, label) }.map_err(|error| {
                        match error {
                            gultall_core::Error::Exhausted => -12,
                            _ => -14,
                        }
                    })?;
                }
                let label = format::Label::parse(op, label)?;
                if request.cursor == FORMAT_VALIDATE_LABEL {
                    return Ok(0);
                }
                state.revision = state.revision.checked_add(1).ok_or(-75)?;
                let serial = u32::from_le_bytes(part.id.bytes()[..4].try_into().unwrap());
                format::create(
                    &span,
                    part.first,
                    serial,
                    label,
                    filesystem::access(task).owner(),
                )?;
            } else {
                let namespace = context.namespace;
                let removable = op == MOUNT_PATH && span.removable_attachment();
                let foreign = removable && foreign_filesystem(&span)?;
                if !foreign && part.kind != gpt::LINUX && !(removable && native_filesystem(&span)?)
                {
                    return Err(-95);
                }
                if let Some(path) = &path {
                    let span = if request.cursor & MOUNT_READ_ONLY != 0 {
                        span.read_only()
                    } else {
                        span
                    };
                    let confirmed = confirmed
                        .as_ref()
                        .map(|open| open.fs.as_ref().map(|fs| &fs.location).ok_or(-95))
                        .transpose()?;
                    let source = MountSource { span, foreign };
                    let scoped = request.cursor & MOUNT_SESSION != 0
                        || foreign && !task.space.recovery_mount;
                    if !scoped {
                        mount_at_path(context, task, &mut state, part.id, source, path, confirmed)?;
                    } else {
                        if confirmed.is_some() || !source.span.removable_attachment() {
                            return Err(-22);
                        }
                        mount_for_session(context, task, &mut state, part.id, source, path)?;
                    }
                } else {
                    let parent = namespace
                        .resolve(
                            &AccessContext::Kernel,
                            &namespace.root().map_err(filesystem::errno)?,
                            b"/mnt",
                        )
                        .map_err(filesystem::errno)?;
                    mount(
                        task,
                        &mut state,
                        part.id,
                        MountSource { span, foreign },
                        |instance| {
                            namespace.mount_new_child(
                                &filesystem::access(task),
                                &parent,
                                name,
                                instance,
                            )
                        },
                    )
                    .map_err(filesystem::errno)?
                }
            }
            Ok(0)
        }
        _ => unreachable!(),
    }
}

struct MountSource {
    span: super::Span,
    foreign: bool,
}

fn native_filesystem(span: &super::Span) -> Result<bool, i64> {
    let geometry = span.geometry();
    let length = geometry.logical_size as usize;
    if !(512..=4096).contains(&length) {
        return Ok(false);
    }
    let lba = (1080 / length) as u64;
    if lba >= geometry.blocks {
        return Ok(false);
    }
    let mut block = Owned::<[u8; 4096]>::array_init(|| 0).map_err(|_| -12)?;
    span.read(lba, &mut block[..length]).map_err(block_error)?;
    let at = 1080 % length;
    if block[at..at + 2] == [0x53, 0xef] {
        return Ok(true);
    }
    // A pending system-format recovery stores its backup superblock at byte 0.
    if lba != 0 {
        span.read(0, &mut block[..length]).map_err(block_error)?;
    }
    Ok(block[56..58] == [0x53, 0xef])
}

fn foreign_filesystem(span: &super::Span) -> Result<bool, i64> {
    let length = span.geometry().logical_size as usize;
    if !(512..=4096).contains(&length) {
        return Ok(false);
    }
    let mut block = Owned::<[u8; 4096]>::array_init(|| 0).map_err(|_| -12)?;
    span.read(0, &mut block[..length]).map_err(block_error)?;
    Ok(fat_signature(&block[..length]))
}

fn fat_signature(block: &[u8]) -> bool {
    if block[510..512] != [0x55, 0xaa] {
        return false;
    }
    // FAT32's type label is advisory. The worker validates the volume.
    let fat32 = matches!(block[0], 0xeb | 0xe9)
        && u16::from_le_bytes([block[11], block[12]]) as usize == block.len()
        && block[13].is_power_of_two()
        && matches!(block[16], 1 | 2)
        && block[17..19] == [0; 2]
        && block[22..24] == [0; 2]
        && block[36..40] != [0; 4];
    &block[3..11] == b"EXFAT   " || fat32
}

fn mount_for_session(
    context: &Context,
    task: &Task,
    state: &mut State,
    partition: Guid,
    source: MountSource,
    path: &Segmented,
) -> Result<(), i64> {
    let session = task
        .space
        .login
        .as_ref()
        .filter(|session| session.active() && session.signed_in() && task.space.principal.is_some())
        .ok_or(-13)?;
    let prefix = b"/mnt/";
    if path.len() <= prefix.len()
        || !prefix
            .iter()
            .enumerate()
            .all(|(i, byte)| path.byte(i) == *byte)
    {
        return Err(-22);
    }
    let name = crate::fs_bytes::View {
        source: path,
        at: prefix.len(),
        len: path.len() - prefix.len(),
    };
    crate::vfs::name_valid(&name).map_err(filesystem::errno)?;
    if name.equals(b"host") {
        return Err(-16);
    }
    let namespace = context.namespace;
    let access = filesystem::access(task);
    let parent = namespace
        .resolve(&access, &context.snapshot(), b"/mnt")
        .map_err(filesystem::errno)?;
    mount(task, state, partition, source, |instance| {
        namespace.mount_child_scoped(&access, &parent, &name, instance, Some(session.clone()))
    })
    .map_err(filesystem::errno)
}

fn mount_at_path(
    context: &Context,
    task: &Task,
    state: &mut State,
    partition: Guid,
    source: MountSource,
    path: &Segmented,
    confirmed: Option<&Location>,
) -> Result<(), i64> {
    let namespace = context.namespace;
    let cwd = context.snapshot();
    let access = filesystem::access(task);
    match namespace.resolve(&access, &cwd, path) {
        Ok(covered) => {
            if confirmed.is_some_and(|dir| !dir.same(&covered)) {
                return Err(STALE);
            }
            if covered.reserved_storage_cover() {
                return Err(-16);
            }
            let allow_cover = confirmed.is_some();
            namespace
                .check_mount_directory(&covered, allow_cover)
                .map_err(filesystem::errno)?;
            // Recovery has no authenticated UUID for the sticky /mnt
            // directory. The direct recovery grant admits empty mount
            // covers there so they can be used again after unmount.
            let mount_access = if task.space.recovery_mount
                && filesystem::installed_recovery()
                && covered.is_mnt_child()
                && !allow_cover
            {
                &AccessContext::Kernel
            } else {
                &access
            };
            mount(task, state, partition, source, |instance| {
                namespace.mount_existing(mount_access, &covered, instance, Some(allow_cover))
            })
        }
        Err(FsError::NotFound) if confirmed.is_none() => {
            let end = (0..path.len())
                .rev()
                .find(|&i| path.byte(i) != b'/')
                .ok_or(-2)?
                + 1;
            let path = crate::fs_bytes::View {
                source: path,
                at: 0,
                len: end,
            };
            let (parent, name) = filesystem::parent(context, &access, &cwd, &path)?;
            if (name.equals(b"host") && parent.root_child_named(b"mnt"))
                || (name.equals(b"bin") && parent.is_namespace_root())
            {
                return Err(-16);
            }
            mount(task, state, partition, source, |instance| {
                namespace.mount_new_child(&access, &parent, &name, instance)
            })
        }
        Err(FsError::NotFound) => return Err(STALE),
        Err(error) => return Err(filesystem::errno(error)),
    }
    .map_err(filesystem::errno)
}

fn read_volume_label(span: &super::Span, foreign: bool) -> VolumeLabel {
    let geometry = span.geometry();
    let length = geometry.logical_size as usize;
    if !(512..=4096).contains(&length) || geometry.blocks == 0 {
        return VolumeLabel::EMPTY;
    }
    let Ok(mut block) = Owned::<[u8; 4096]>::array_init(|| 0) else {
        return VolumeLabel::EMPTY;
    };
    if !foreign {
        let lba = (1144 / length) as u64;
        let at = 1144 % length;
        if lba >= geometry.blocks || at + 16 > length {
            return VolumeLabel::EMPTY;
        }
        if span.read(lba, &mut block[..length]).is_err() {
            return VolumeLabel::EMPTY;
        }
        return VolumeLabel::from_utf8_trimmed(&block[at..at + 16]);
    }
    if span.read(0, &mut block[..length]).is_err() {
        return VolumeLabel::EMPTY;
    }
    if &block[3..11] == b"EXFAT   " {
        let heap = u64::from(u32::from_le_bytes([
            block[88], block[89], block[90], block[91],
        ]));
        let root_cluster = u64::from(u32::from_le_bytes([
            block[96], block[97], block[98], block[99],
        ]));
        let sector_shift = block[108];
        let cluster_shift = block[109];
        if !(9..=12).contains(&sector_shift)
            || (1usize << sector_shift) != length
            || cluster_shift > 25
            || root_cluster < 2
        {
            return VolumeLabel::EMPTY;
        }
        let spc = 1u64 << cluster_shift;
        let Some(root_lba) = root_cluster
            .checked_sub(2)
            .and_then(|c| c.checked_mul(spc))
            .and_then(|off| heap.checked_add(off))
        else {
            return VolumeLabel::EMPTY;
        };
        let sectors = spc.min(64);
        for s in 0..sectors {
            let lba = root_lba + s;
            if lba >= geometry.blocks || span.read(lba, &mut block[..length]).is_err() {
                break;
            }
            for entry in block[..length].as_chunks::<32>().0 {
                match entry[0] {
                    0x00 => return VolumeLabel::EMPTY,
                    0x83 => {
                        let count = usize::from(entry[1]);
                        return if count <= 11 {
                            VolumeLabel::from_utf16le(&entry[2..24], count)
                        } else {
                            VolumeLabel::EMPTY
                        };
                    }
                    _ => {}
                }
            }
        }
        return VolumeLabel::EMPTY;
    }
    // FAT32: prefer root directory volume label entry, fall back to BPB.
    let bpb_label = if block[66] == 0x29 {
        VolumeLabel::from_fat11(&block[71..82])
    } else {
        VolumeLabel::EMPTY
    };
    let spc = u64::from(block[13]);
    let reserved = u64::from(u16::from_le_bytes([block[14], block[15]]));
    let num_fats = u64::from(block[16]);
    let fat_size = u64::from(u32::from_le_bytes([
        block[36], block[37], block[38], block[39],
    ]));
    let root_cluster = u64::from(u32::from_le_bytes([
        block[44], block[45], block[46], block[47],
    ]));
    if spc == 0 || !spc.is_power_of_two() || root_cluster < 2 {
        return bpb_label;
    }
    let Some(root_lba) = num_fats
        .checked_mul(fat_size)
        .and_then(|f| reserved.checked_add(f))
        .and_then(|data| {
            root_cluster
                .checked_sub(2)
                .and_then(|c| c.checked_mul(spc))
                .and_then(|off| data.checked_add(off))
        })
    else {
        return bpb_label;
    };
    let sectors = spc.min(64);
    for s in 0..sectors {
        let lba = root_lba + s;
        if lba >= geometry.blocks || span.read(lba, &mut block[..length]).is_err() {
            break;
        }
        for entry in block[..length].as_chunks::<32>().0 {
            if entry[0] == 0x00 {
                return bpb_label;
            }
            if entry[0] == 0xe5 || entry[11] == 0x0f {
                continue;
            }
            if (entry[11] & 0x08) != 0 && (entry[11] & 0x10) == 0 {
                return VolumeLabel::from_fat11(&entry[0..11]);
            }
        }
    }
    bpb_label
}

fn mount(
    task: &Task,
    state: &mut State,
    partition: Guid,
    source: MountSource,
    attach: impl FnOnce(&Strong<Instance>) -> FsResult<Strong<Mount>>,
) -> FsResult<()> {
    let label = read_volume_label(&source.span, source.foreign);
    let mut entry = Owned::new(Mounted {
        partition,
        mount: None,
        label,
        next: None,
    })?;
    if source.foreign {
        let session = crate::fuse::Session::connect_volume(task, source.span)?;
        let instance = Instance::host(&session)?;
        let worker = crate::fuse::Session::prepare_worker(&session)?;
        entry.mount = Some(attach(&instance)?);
        worker.publish();
    } else {
        let writable = !source.span.read_only;
        let volume = if writable {
            if source.span.removable_attachment() {
                Volume::probe_removable(source.span)?
            } else {
                Volume::probe_partition(source.span, true)?
            }
        } else {
            if source.span.removable_attachment() {
                Volume::inspect_removable(source.span)?
            } else {
                Volume::inspect_partition(source.span)?
            }
        };
        let instance = Instance::ext4(volume)?;
        let worker = writable
            .then(|| DynamicOrphanWorker::prepare(&instance))
            .transpose()?;
        entry.mount = Some(attach(&instance).inspect_err(|error| {
            crate::klog::public!("ext4: could not attach the volume to the namespace ({error:?})");
        })?);
        if let Some(worker) = worker {
            worker.publish();
        }
    }
    entry.next = state.mounts.take();
    state.mounts = Some(entry);
    Ok(())
}

fn unmount(namespace: &Namespace, state: &mut State, partition: Guid) -> FsResult<()> {
    let at = mount_slot(state, partition);
    let mount = at
        .as_ref()
        .ok_or(FsError::NotFound)?
        .mount
        .as_ref()
        .unwrap();
    if Namespace::mount_busy(mount) {
        return Err(FsError::Busy);
    }
    let instance = Namespace::mount_instance(mount);
    if let Some(volume) = instance.volume() {
        let checkpoint = volume
            .writable_data()
            .then(|| volume.power_flush(false))
            .transpose()?;
        namespace.unmount(mount, || {
            if let Some(checkpoint) = &checkpoint {
                volume.stop_orphan_worker(checkpoint);
            }
        })?;
    } else if let Some(session) = instance.host_session() {
        let flush = session.local().ok_or(FsError::Invalid)?.flush(false)?;
        namespace.unmount(mount, || {})?;
        session.disconnect();
        drop(flush);
    } else {
        return Err(FsError::Invalid);
    }
    let mut removed = at.take().unwrap();
    *at = removed.next.take();
    Ok(())
}

fn mount_slot(state: &mut State, partition: Guid) -> &mut Option<Owned<Mounted>> {
    let mut at = &mut state.mounts;
    while at
        .as_ref()
        .is_some_and(|mount| mount.partition != partition)
    {
        at = &mut at.as_mut().unwrap().next;
    }
    at
}

fn unmount_lost(namespace: &Namespace, state: &mut State, partition: Guid) -> FsResult<()> {
    let at = mount_slot(state, partition);
    let mount = at
        .as_ref()
        .ok_or(FsError::NotFound)?
        .mount
        .as_ref()
        .unwrap();
    let instance = Namespace::mount_instance(mount);
    if let Some(volume) = instance.volume() {
        volume.device_lost();
    }
    if let Some(session) = instance.host_session() {
        session.disconnect();
    }
    namespace.detach_lost_mount(mount)?;
    let mut removed = at.take().unwrap();
    *at = removed.next.take();
    Ok(())
}

pub(crate) struct PowerFlush {
    volumes: Option<Owned<VolumeGate>>,
    disks: Option<Owned<DiskGate>>,
    removable_fence: bool,
}

struct VolumeGate {
    _guard: VolumeCheckpoint,
    _mount: Strong<Mount>,
    next: Option<Owned<Self>>,
}

enum VolumeCheckpoint {
    Native { guard: ext4::PowerFlush<'static> },
    Local { _guard: Guard<'static, ()> },
}

struct DiskGate {
    guard: Guard<'static, State>,
    _owner: DiskRef,
    next: Option<Owned<Self>>,
}

impl Drop for PowerFlush {
    fn drop(&mut self) {
        while let Some(mut gate) = self.volumes.take() {
            self.volumes = gate.next.take();
        }
        while let Some(mut gate) = self.disks.take() {
            self.disks = gate.next.take();
        }
        if self.removable_fence {
            removable::thaw();
        }
    }
}

/// Freeze device administration before taking any filesystem checkpoint.
/// A mount on one disk may be creating a cover on another volume.
pub(crate) fn fence_for_power() -> FsResult<PowerFlush> {
    let mut result = PowerFlush {
        volumes: None,
        disks: None,
        removable_fence: false,
    };
    for disk in disks() {
        result.fence_disk(DiskRef::Boot(disk))?;
    }
    removable::fence(&mut result)?;
    Ok(result)
}

impl PowerFlush {
    pub(crate) fn finish_mapped(&self) -> FsResult<()> {
        let mut result = Ok(());
        let mut current = self.volumes.as_deref();
        while let Some(entry) = current {
            if let VolumeCheckpoint::Native { guard } = &entry._guard {
                result = result.and(guard.finish_mapped());
            }
            current = entry.next.as_deref();
        }
        result
    }

    fn fence_disk(&mut self, disk: DiskRef) -> FsResult<()> {
        // SAFETY: the reference moved into DiskGate pins the state and is
        // dropped after the guard, including on allocation failure.
        let state = unsafe { &*core::ptr::from_ref(&disk.state) };
        let mut entry = Owned::new(DiskGate {
            guard: state.lock()?,
            _owner: disk,
            next: None,
        })?;
        if entry.guard.install.is_some() {
            return Err(FsError::Busy);
        }
        entry.next = self.disks.take();
        self.disks = Some(entry);
        Ok(())
    }

    pub(crate) fn flush_mounts(&mut self, force: bool) -> FsResult<()> {
        let mut disk = self.disks.as_deref();
        while let Some(gate) = disk {
            for mounted in gate.guard.mounts() {
                let mount = mounted.mount.as_ref().unwrap().clone();
                let instance = Namespace::mount_instance(&mount);
                if !instance.writable_data() {
                    continue;
                }
                // SAFETY: this entry owns the mount and drops the checkpoint
                // before releasing that owner, including on partial failure.
                let instance = unsafe { &*core::ptr::from_ref(instance) };
                let checkpoint = if let Some(volume) = instance.volume() {
                    let checkpoint = volume.power_flush(force)?;
                    if checkpoint.lost {
                        crate::klog::public!(
                            "power: partition {} checkpoint or flush failed: Io",
                            mounted.partition
                        );
                    }
                    VolumeCheckpoint::Native { guard: checkpoint }
                } else if let Some(session) = instance.host_session() {
                    VolumeCheckpoint::Local {
                        _guard: session.local().ok_or(FsError::Invalid)?.flush(force)?,
                    }
                } else {
                    return Err(FsError::Invalid);
                };
                let mut entry = Owned::new(VolumeGate {
                    _guard: checkpoint,
                    _mount: mount,
                    next: None,
                })?;
                entry.next = self.volumes.take();
                self.volumes = Some(entry);
            }
            disk = gate.next.as_deref();
        }
        Ok(())
    }
}
