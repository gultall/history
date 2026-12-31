//! The registry holds live attachment identities, while devfs handles,
//! report handles, and ext4 spans can outlive unplug. The transport rejects
//! those old identities, and disk report lifetime follows publication and
//! retirement under the same registry lock order (registry -> disk admin -> VFS).
use super::{Disk, DiskRef, Name, Node, PowerFlush, State, dev_directory, gpt, label};
use crate::{
    block::DeviceRef,
    fs_ref::Strong,
    heap::Owned,
    pci::Function,
    system_reports::DiskReport,
    usb::storage::Attachment,
    vfs::{DeviceUpdate, FsError, FsResult, Location, Namespace, Sleeping},
};
use core::sync::atomic::{AtomicU64, Ordering};

/// Monotonic boot-local sequence distinguishing removable disk report
/// directories across reconnects on the same port.
static REPORT_SEQUENCE: AtomicU64 = AtomicU64::new(1);

struct Entry {
    disk: Strong<Disk>,
    next: Option<Owned<Entry>>,
}

struct Registry {
    head: Option<Owned<Entry>>,
    fenced: bool,
}

impl Registry {
    fn disks(&self) -> impl Iterator<Item = &Strong<Disk>> {
        core::iter::successors(self.head.as_deref(), |entry| entry.next.as_deref())
            .map(|entry| &entry.disk)
    }
}

static ONLINE: Sleeping<Registry> = Sleeping::new(Registry {
    head: None,
    fenced: false,
});

pub(super) fn removable_disk(span: &crate::block::Span) -> Option<DiskRef> {
    ONLINE
        .lock()
        .ok()?
        .disks()
        .find(|disk| span.same_device(&*disk.device))
        .map(|disk| DiskRef::Removable(disk.clone()))
}

pub(super) fn fence(transition: &mut PowerFlush) -> FsResult<()> {
    let mut online = ONLINE.lock()?;
    if online.fenced {
        return Err(FsError::Busy);
    }
    for disk in online.disks() {
        transition.fence_disk(DiskRef::Removable(disk.clone()))?;
    }
    online.fenced = true;
    transition.removable_fence = true;
    Ok(())
}

pub(super) fn thaw() {
    ONLINE.cleanup().fenced = false;
}

/// All names for one attachment are published together. The completed
/// scan and every devfs allocation precede the topology update.
pub(crate) fn publish_removable(
    namespace: &'static Namespace,
    function: Function,
    port: crate::usb::xhci::Path,
    primary: bool,
    attachment: Strong<Attachment>,
) -> FsResult<Published> {
    let dir = dev_directory(namespace)?;
    let mut state = State::new();
    match gpt::read_verified(&*attachment) {
        Ok(map) => state.map = Some(map),
        Err(gpt::SelectionError::InvalidTable) => {
            state.legacy = match super::legacy::discover(&*attachment) {
                Ok(layout) => layout,
                Err(gultall_core::block::BlockError::InvalidRange) => None,
                Err(gultall_core::block::BlockError::Exhausted) => return Err(FsError::NoMemory),
                Err(gultall_core::block::BlockError::Cancelled) => {
                    return Err(FsError::Cancelled);
                }
                Err(_) => return Err(FsError::Io),
            };
        }
        Err(_) => return Err(FsError::Io),
    }
    let name = if primary {
        Name::new(format_args!("usb{port}"))
    } else {
        Name::new(format_args!("usb{:04x}-{port}", function.0 >> 8))
    };
    let disk = Strong::new(Disk {
        device: DeviceRef::Usb(attachment),
        function,
        namespace: 0,
        model: label(b"USB removable medium"),
        serial: [0; 20],
        name,
        alias: Name::EMPTY,
        boot: [None; 2],
        state: Sleeping::new(state),
        installing: false.into(),
        next: None,
    })?;
    let mut entry = Owned::new(Entry {
        disk: disk.clone(),
        next: None,
    })?;
    let owner = DiskRef::Removable(disk.clone());
    let mut update = DeviceUpdate::new();
    let node = crate::device::Device::block(Node {
        disk: owner.clone(),
        partition: None,
    })?;
    update.stage(&dir, name.bytes(), node)?;
    let mut online = ONLINE.lock()?;
    if online.fenced {
        return Err(FsError::Busy);
    }
    {
        let state = disk.state.lock()?;
        owner.stage_partitions(&mut update, &dir, state.partitions(), state.layout)?;
        namespace.replace_devices(&dir, update, core::iter::empty())?;
    }
    let sequence = REPORT_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let device_name = core::str::from_utf8(name.bytes()).expect("ASCII device name");
    let report_id = if primary {
        Name::new(format_args!("{device_name}-{sequence}"))
    } else {
        Name::new(format_args!("{device_name}-{sequence:x}"))
    };
    let report =
        match crate::system_reports::register_disk(namespace, report_id, name, disk.device.clone())
        {
            Ok(report) => Some(report),
            Err(error) => {
                crate::klog::public!("USB: disk report unavailable for {device_name}: {error:?}");
                None
            }
        };
    entry.next = online.head.take();
    online.head = Some(entry);
    crate::klog::public!("USB: published removable disk {device_name}");
    Ok(Published {
        disk,
        dir,
        namespace,
        report,
    })
}

pub(crate) struct Published {
    disk: Strong<Disk>,
    dir: Location,
    namespace: &'static Namespace,
    report: Option<DiskReport>,
}

impl Published {
    /// No new access is admitted once the session ends. Wait for existing
    /// references to drain, then use the same flush as ordinary unmount.
    pub(crate) fn clean_expired(&self) -> FsResult<()> {
        let mut state = self.disk.state.lock()?;
        let failed = state
            .mounts()
            .find(|entry| {
                Namespace::mount_instance(entry.mount.as_ref().unwrap())
                    .host_session()
                    .is_some_and(|session| session.check().is_err())
            })
            .map(|entry| entry.partition);
        if let Some(partition) = failed {
            super::unmount_lost(self.namespace, &mut state, partition)?;
            self.dir.notify_directory_change();
        }
        let expired = state
            .mounts()
            .find(|entry| {
                let mount = entry.mount.as_ref().unwrap();
                Namespace::mount_session_ended(mount) && !Namespace::mount_busy(mount)
            })
            .map(|entry| entry.partition);
        if let Some(partition) = expired {
            super::unmount(self.namespace, &mut state, partition)?;
            self.dir.notify_directory_change();
        }
        Ok(())
    }

    /// Called only after the transport has stopped admitting this identity.
    /// Lock order is registry, disk administration, then VFS topology.
    pub(crate) fn remove(&self) -> FsResult<()> {
        let mut online = ONLINE.lock()?;
        if online.fenced {
            return Err(FsError::Busy);
        }
        let mut at = &mut online.head;
        while at
            .as_ref()
            .is_some_and(|entry| !core::ptr::eq(&*entry.disk, &*self.disk))
        {
            at = &mut at.as_mut().unwrap().next;
        }
        if at.is_none() {
            return Ok(());
        }
        let mut state = self.disk.state.lock()?;
        state.removed = true;
        while let Some(mounted) = state.mounts.as_ref() {
            let partition = mounted.partition;
            super::unmount_lost(self.namespace, &mut state, partition)?;
        }
        let remove = core::iter::once(self.disk.name).chain(
            state
                .partitions()
                .map(|part| self.disk.name.partition(part.index)),
        );
        self.namespace
            .replace_devices(&self.dir, DeviceUpdate::new(), remove)?;
        if let Some(report) = &self.report
            && let Err(error) = report.retire(self.namespace)
        {
            crate::klog::public!("USB: disk report retirement failed: {error:?}");
        }
        state.map = None;
        state.legacy = None;
        let mut old = at.take().unwrap();
        *at = old.next.take();
        Ok(())
    }
}
