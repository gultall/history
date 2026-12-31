//! Boot-device selection and one-shot completion. The mount worker waits on the
//! device-defined activation result before using the common block interface.
use super::Device;
use crate::{
    arch,
    pci::Function,
    sync::Lock,
    task::{self, WakeBatch},
    threads::WaitQueue,
};
use gultall_core::Error;

#[derive(Clone, Copy)]
pub(crate) enum BootError {
    Absent,
    Device(Error),
}

impl core::fmt::Debug for BootError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Absent => f.write_str("selected function absent"),
            Self::Device(error) => error.fmt(f),
        }
    }
}

enum BootOutcome {
    Undiscovered,
    Pending,
    Finished(Result<&'static dyn Device, BootError>),
}

struct Slot {
    function: Option<Function>,
    outcome: BootOutcome,
    wait: WaitQueue,
}

impl Slot {
    const fn new() -> Self {
        Self {
            function: None,
            outcome: BootOutcome::Undiscovered,
            wait: WaitQueue::new(),
        }
    }

    fn matches(&self, function: Function) -> bool {
        self.function
            .is_some_and(|selected| selected.0 == function.0)
    }
}

struct BootSelection {
    // System root and split data, or accessory and fixture root in a test image.
    slots: [Slot; 2],
    profile: crate::ext4::Profile,
    #[cfg(feature = "disk-fixtures")]
    fixture: Option<(super::gpt::Guid, super::gpt::Guid)>,
    #[cfg(not(feature = "qualification"))]
    volumes: Option<crate::boot::SystemVolumes>,
}

static BOOT_DISK: Lock<BootSelection> = Lock::new(BootSelection {
    slots: [Slot::new(), Slot::new()],
    profile: crate::ext4::Profile::ReadOnly,
    #[cfg(feature = "disk-fixtures")]
    fixture: None,
    #[cfg(not(feature = "qualification"))]
    volumes: None,
});

/// Set the boot selector on the BSP before probing any storage driver.
pub(crate) fn select(function: Function, profile: crate::ext4::Profile) {
    let mut selection = BOOT_DISK.lock();
    selection.slots[0].function = Some(function);
    selection.profile = profile;
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn select_volumes(volumes: crate::boot::SystemVolumes) {
    let mut selection = BOOT_DISK.lock();
    selection.profile = crate::ext4::Profile::System;
    if let Ok((_, crate::boot::DataDevice::Pci(function))) = volumes.data
        && !selection.slots[0].matches(function)
    {
        selection.slots[1].function = Some(function);
    }
    selection.volumes = Some(volumes);
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn take_volumes() -> crate::boot::SystemVolumes {
    BOOT_DISK
        .lock()
        .volumes
        .take()
        .expect("configured system volumes")
}

#[cfg(feature = "disk-fixtures")]
pub(crate) fn select_fixture(function: Function, disk: super::gpt::Guid, root: super::gpt::Guid) {
    let mut selection = BOOT_DISK.lock();
    assert!(
        !selection.slots[0].matches(function),
        "fixture and accessory ports overlap"
    );
    selection.slots[1].function = Some(function);
    selection.fixture = Some((disk, root));
}

#[cfg(all(feature = "disk-fixtures", feature = "block-tests"))]
pub(crate) fn is_fixture(function: Function) -> bool {
    let selection = BOOT_DISK.lock();
    selection.fixture.is_some() && selection.slots[1].matches(function)
}

#[cfg(feature = "disk-fixtures")]
pub(crate) fn fixture_root() -> crate::vfs::FsResult<super::Span> {
    let (disk_id, part_id) = BOOT_DISK.lock().fixture.expect("selected fixture root");
    let disk = wait_slot(1).map_err(|error| {
        crate::klog::public!("fixture device unavailable: {error:?}");
        crate::vfs::FsError::Io
    })?;
    super::gpt::partition(disk, Some(disk_id), part_id).map_err(|error| {
        crate::klog::public!("fixture GPT {disk_id} PARTUUID {part_id}: {error:?}");
        crate::vfs::FsError::Io
    })
}

#[cfg(all(feature = "disk-fixtures", not(feature = "qualification")))]
pub(crate) fn fixture_boot_mount() -> crate::vfs::FsResult<super::admin::BootMount> {
    let (_, partition) = BOOT_DISK.lock().fixture.expect("selected fixture root");
    let disk = wait_slot(1).map_err(|_| crate::vfs::FsError::Io)?;
    Ok(super::admin::BootMount {
        disk,
        partition: Some(partition),
        path: b"/",
    })
}

/// Seal BSP discovery before any activation or mount worker can run.
pub(crate) fn finish_discovery() {
    for slot in &mut BOOT_DISK.lock().slots {
        if matches!(slot.outcome, BootOutcome::Undiscovered) {
            slot.outcome = BootOutcome::Finished(Err(BootError::Absent));
        }
    }
}

#[cfg(all(feature = "disk-fixtures", not(feature = "qualification")))]
pub(crate) fn selected() -> bool {
    BOOT_DISK.lock().slots[0].function.is_some()
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn system_selected() -> bool {
    matches!(BOOT_DISK.lock().profile, crate::ext4::Profile::System)
}

pub(crate) fn selects(function: Function) -> bool {
    BOOT_DISK
        .lock()
        .slots
        .iter()
        .any(|slot| slot.matches(function))
}

/// Called during boot discovery after funding device activation.
pub(crate) fn prepared(function: Function) {
    let mut selection = BOOT_DISK.lock();
    if let Some(slot) = selection
        .slots
        .iter_mut()
        .find(|slot| slot.matches(function))
        && matches!(slot.outcome, BootOutcome::Undiscovered)
    {
        slot.outcome = BootOutcome::Pending;
    }
}

/// Publish a boot-lifetime device or terminal activation error from discovery
/// or its activation worker. Only the first matching outcome takes effect.
pub(crate) fn complete(function: Function, result: Result<&'static dyn Device, BootError>) {
    let flags = arch::disable();
    let mut selection = BOOT_DISK.lock();
    #[cfg(feature = "m23-tests")]
    let selected = selection.slots[0].matches(function);
    let mut wakes = WakeBatch::new();
    if let Some(slot) = selection
        .slots
        .iter_mut()
        .find(|slot| slot.matches(function))
        && !matches!(slot.outcome, BootOutcome::Finished(_))
    {
        slot.outcome = BootOutcome::Finished(result);
        #[cfg(feature = "m23-tests")]
        if selected {
            crate::m23_tests::selected_finished();
        }
        slot.wait.wake_all(&mut wakes);
    }
    drop(selection);
    wakes.publish();
    arch::restore(flags);
}

/// Only the scheduled boot mount continuation calls this. Outcome and queue
/// share a lock, so publication before or during registration is retained.
#[cfg_attr(feature = "qualification", allow(dead_code))]
pub(crate) fn wait() -> Result<(&'static dyn Device, crate::ext4::Profile), BootError> {
    let profile = BOOT_DISK.lock().profile;
    wait_slot(0).map(|disk| (disk, profile))
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn wait_data(function: Function) -> Result<&'static dyn Device, BootError> {
    let at = usize::from(!BOOT_DISK.lock().slots[0].matches(function));
    wait_slot(at)
}

/// Resolve both identities after discovery without mounting or recovering any
/// candidate. An I/O failure prevents establishing uniqueness.
#[cfg(not(feature = "qualification"))]
pub(crate) fn find_partition(
    disks: impl Iterator<Item = &'static dyn Device>,
    disk_id: super::gpt::Guid,
    part_id: super::gpt::Guid,
) -> Result<(&'static dyn Device, super::Span), super::gpt::SelectionError> {
    use super::gpt::{SelectionError, partition};
    let mut found = None;
    for disk in disks {
        match partition(disk, Some(disk_id), part_id) {
            Ok(span) => {
                if found.replace((disk, span)).is_some() {
                    return Err(SelectionError::Ambiguous);
                }
            }
            Err(error @ SelectionError::Io(_)) => return Err(error),
            Err(_) => (),
        }
    }
    found.ok_or(SelectionError::PartitionAbsent)
}

fn wait_slot(at: usize) -> Result<&'static dyn Device, BootError> {
    let me = task::current();
    loop {
        let flags = arch::disable();
        let mut selection = BOOT_DISK.lock();
        let slot = &mut selection.slots[at];
        if let BootOutcome::Finished(outcome) = slot.outcome {
            drop(selection);
            arch::restore(flags);
            return outcome;
        }
        assert!(matches!(slot.outcome, BootOutcome::Pending));
        #[cfg(feature = "m23-tests")]
        if at == 0 {
            crate::m23_tests::selected_wait();
        }
        task::prepare_park(me);
        slot.wait.push(me);
        drop(selection);
        task::park(flags);
        BOOT_DISK.lock().slots[at].wait.remove(me);
    }
}
