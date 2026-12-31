//! Boot-lifetime USB mass storage adapter. A sleeping lock serializes complete
//! BOT commands for this controller while unrelated devices can make progress.
#[cfg(not(feature = "qualification"))]
mod hotplug;
#[cfg(not(feature = "qualification"))]
use hotplug::Attached;
#[cfg(not(feature = "qualification"))]
pub(crate) use hotplug::Attachment;

use super::{
    bot,
    xhci::{Controller, Port},
};
use crate::{
    block::{
        Device, WriteError,
        gpt::{Guid, disk_matches},
    },
    process::TaskDeadline,
    task,
    vfs::{FsError, Sleeping},
};
use gultall_core::{
    Error, PAGE,
    block::{BlockError, Geometry},
};

struct Online {
    host: Controller,
    root: Option<Root>,
    #[cfg(not(feature = "qualification"))]
    attachments: Option<crate::heap::Owned<Attached>>,
}

struct Root {
    port: Port,
    disk: bot::Disk,
    #[cfg(not(feature = "qualification"))]
    hub: Option<Port>,
    #[cfg(not(feature = "qualification"))]
    suspend: PortPower,
}

#[derive(Debug)]
pub(super) enum ScanError {
    Ambiguous,
    Device(Error),
}

impl From<Error> for ScanError {
    fn from(error: Error) -> Self {
        Self::Device(error)
    }
}

#[cfg(not(feature = "qualification"))]
const IDLE_BEFORE_SUSPEND_NS: u64 = 2_000_000_000;

#[cfg(not(feature = "qualification"))]
enum PortPower {
    Disabled,
    Active(u64),
    Suspended,
}

#[cfg(not(feature = "qualification"))]
struct SuspendWake {
    pending: bool,
    retired: bool,
    waiters: crate::threads::WaitQueue,
}

enum IoError {
    Local(WriteError),
    Command(bot::CommandError),
}

impl From<bot::CommandError> for IoError {
    fn from(error: bot::CommandError) -> Self {
        Self::Command(error)
    }
}

impl From<WriteError> for IoError {
    fn from(error: WriteError) -> Self {
        Self::Local(error)
    }
}

impl IoError {
    fn cause(self) -> BlockError {
        match self {
            Self::Local(error) => error.cause(),
            Self::Command(bot::CommandError::InvalidRange) => BlockError::InvalidRange,
            Self::Command(_) => BlockError::Io,
        }
    }

    fn write_error(self) -> WriteError {
        match self {
            Self::Local(error) => error,
            // A rejected write can have reached the medium, and an earlier
            // chunk may already have completed.
            error => WriteError::MayHaveWritten(error.cause()),
        }
    }
}

pub(crate) struct Storage {
    statistics: crate::block::Statistics,
    root_geometry: Option<Geometry>,
    online: Sleeping<Option<Online>>,
    #[cfg(not(feature = "qualification"))]
    suspend_wake: crate::sync::Lock<SuspendWake>,
}

impl Storage {
    /// Scratch qualification selects its fixture without a GPT identity.
    #[cfg(feature = "m27-vtd-tests")]
    pub(crate) fn probe(mut host: Controller, identity: Option<Guid>) -> Result<Self, Error> {
        match Self::find_root(&mut host, identity) {
            Ok(Some(root)) => return Ok(Self::new(host, Some((root.disk.geometry(), root)))),
            Ok(None) | Err(ScanError::Ambiguous) => (),
            Err(ScanError::Device(error)) => {
                let _ = host.stop();
                return Err(error);
            }
        }
        let _ = host.stop();
        Err(Error::Invalid)
    }

    /// Keep the controller online for hot-plug even when the disk is on another bus.
    #[cfg(not(feature = "qualification"))]
    pub(super) fn discover(
        mut host: Controller,
        identity: Option<Guid>,
    ) -> Result<Self, ScanError> {
        let root = match identity {
            Some(identity) => match Self::find_root(&mut host, Some(identity)) {
                Ok(root) => root,
                Err(error) => {
                    let _ = host.stop();
                    return Err(error);
                }
            },
            None => None,
        };
        Ok(Self::new(
            host,
            root.map(|root| (root.disk.geometry(), root)),
        ))
    }

    #[cfg(not(feature = "qualification"))]
    pub(super) fn has_root(&self) -> bool {
        self.root_geometry.is_some()
    }

    fn new(host: Controller, root: Option<(Geometry, Root)>) -> Self {
        let (root_geometry, root) = root.unzip();
        Self {
            statistics: crate::block::Statistics::new(),
            root_geometry,
            online: Sleeping::new(Some(Online {
                host,
                root,
                #[cfg(not(feature = "qualification"))]
                attachments: None,
            })),
            #[cfg(not(feature = "qualification"))]
            suspend_wake: crate::sync::Lock::new(SuspendWake {
                pending: false,
                retired: false,
                waiters: crate::threads::WaitQueue::new(),
            }),
        }
    }

    fn find_root(host: &mut Controller, identity: Option<Guid>) -> Result<Option<Root>, ScanError> {
        let mut matched = None;
        for number in host.connected_ports()? {
            #[cfg(not(feature = "qualification"))]
            host.acknowledge_connection(number);
            let Some(port) = host
                .enumerate(number)
                .map_err(super::ownership::EnumerateError::into_error)?
                .bound()
            else {
                continue;
            };
            #[cfg(not(feature = "qualification"))]
            if let super::class::Binding::Hub(hub) = port.binding() {
                Self::scan_hub(host, port, hub, identity, &mut matched)?;
                if !matched.as_ref().is_some_and(|root: &Root| {
                    root.hub.is_some_and(|parent| parent.path == port.path)
                }) {
                    crate::klog::public!("USB boot scan: releasing non-boot hub {}", port.path);
                    host.release_port(port)?;
                }
                continue;
            }
            Self::consider(host, port, identity, &mut matched, None)?;
            if identity.is_none() && matched.is_some() {
                break;
            }
        }
        let Some(root) = matched else {
            return Ok(None);
        };
        #[cfg(not(feature = "qualification"))]
        {
            if !host.selective_port_present(root.port) {
                return Err(Error::Invalid.into());
            }
            if let Some(parent) = root.hub {
                let status = host.hub_status(parent, root.port.path.route as u8, None)?;
                if !status.same_device() {
                    return Err(Error::Invalid.into());
                }
                crate::klog::public!("USB: selected boot path {}", root.port.path);
                return Ok(Some(root));
            }
        }
        crate::klog::public!("USB: selected root port {}", root.port.path);
        Ok(Some(root))
    }

    #[cfg(not(feature = "qualification"))]
    fn scan_hub(
        host: &mut Controller,
        parent: Port,
        hub: super::hub::Hub,
        identity: Option<Guid>,
        matched: &mut Option<Root>,
    ) -> Result<(), ScanError> {
        crate::klog::public!(
            "USB boot scan: hub {} ports={} hs={}",
            parent.path,
            hub.ports,
            hub.high_speed,
        );
        host.wait_for_boot_hub(hub)?;
        if !host.selective_port_present(parent) {
            return Err(Error::Invalid.into());
        }
        for child in 1..=hub.ports {
            let status = host.hub_status(parent, child, None)?;
            host.clear_hub_changes(parent, child, status, None)?;
            if status.connected()
                && let Some(port) = host
                    .enumerate_child(parent, hub, child, None)
                    .map_err(super::ownership::EnumerateError::into_error)?
                    .bound()
            {
                Self::consider(host, port, identity, matched, Some(parent))?;
                if identity.is_none() && matched.is_some() {
                    break;
                }
            }
        }
        Ok(())
    }

    fn consider(
        host: &mut Controller,
        port: Port,
        identity: Option<Guid>,
        matched: &mut Option<Root>,
        #[cfg_attr(feature = "qualification", allow(unused_variables))] parent: Option<Port>,
    ) -> Result<(), ScanError> {
        #[cfg(not(feature = "qualification"))]
        let port = port.watch_connection();
        let candidate = (|| -> Result<Option<_>, Error> {
            let super::class::Attached::Storage(mut disk) = super::class::probe(host, port)?;
            if let Some(identity) = identity {
                if disk.geometry().logical_size != 512 {
                    return Ok(None);
                }
                let mut header = [0; 512];
                disk.read(&mut host.pipe(port, None), 1, &mut header)?;
                if !disk_matches(&header, disk.geometry(), identity) {
                    if port.path.route == 0 {
                        crate::klog::public!(
                            "USB: system image identity mismatch on root port {}",
                            port.path
                        );
                    } else {
                        crate::klog::public!(
                            "USB: system image identity mismatch on hub path {}",
                            port.path
                        );
                    }
                    return Ok(None);
                }
            }
            Ok(Some(disk))
        })();
        if let Ok(Some(disk)) = candidate {
            if matched.is_some() {
                crate::klog::public!("USB: multiple devices match the system image identity");
                return Err(ScanError::Ambiguous);
            }
            *matched = Some(Root {
                port,
                disk,
                #[cfg(not(feature = "qualification"))]
                hub: parent,
                #[cfg(not(feature = "qualification"))]
                suspend: PortPower::Disabled,
            });
        } else {
            if let Err(error) = candidate {
                crate::log!("M27 USB port {} probe: {error:?}\n", port.path);
            }
            host.release_port(port)?;
        }
        Ok(())
    }

    fn io(
        &self,
        operation: &'static str,
        exchange: impl FnOnce(
            &mut Controller,
            Port,
            &mut bot::Disk,
            &TaskDeadline,
        ) -> Result<(), IoError>,
    ) -> Result<(), IoError> {
        let mut live = crate::block::lock_controller(&self.online).map_err(|error| {
            WriteError::NotSubmitted(if error == FsError::NoMemory {
                BlockError::Exhausted
            } else {
                BlockError::Cancelled
            })
        })?;
        let state = live
            .as_mut()
            .ok_or(WriteError::NotSubmitted(BlockError::DeviceLost))?;
        let root = state.root.as_mut().expect("root device");
        if cancelled() {
            return Err(WriteError::NotSubmitted(BlockError::Cancelled).into());
        }
        let timer =
            TaskDeadline::new().map_err(|_| WriteError::NotSubmitted(BlockError::Exhausted))?;
        #[cfg(not(feature = "qualification"))]
        if let Some(parent) = root.hub {
            let check = if !state.host.selective_port_present(parent) {
                Err(("parent root port lost", None))
            } else {
                match state
                    .host
                    .hub_status(parent, root.port.path.route as u8, Some(&timer))
                {
                    Ok(status) if status.same_device() => Ok(()),
                    Ok(status) => Err(("child port status changed", Some(Ok(status)))),
                    Err(error) => Err(("hub GET_STATUS failed", Some(Err(error)))),
                }
            };
            if let Err((reason, detail)) = check {
                // The parent connection can survive replacement of its child.
                // Do not acknowledge the child's identity latch or submit BOT.
                state.host.log_boot_hub_failure(
                    parent,
                    root.port.path.route as u8,
                    operation,
                    reason,
                    detail,
                );
                let mut removed = live.take().unwrap();
                let _ = removed.host.stop();
                self.signal_suspend_worker(true);
                return Err(WriteError::NotSubmitted(BlockError::DeviceLost).into());
            }
        }
        #[cfg(not(feature = "qualification"))]
        let resumed = if !matches!(root.suspend, PortPower::Disabled) {
            let suspended = matches!(root.suspend, PortPower::Suspended);
            let result = if suspended {
                state.host.resume_port(root.port, &timer)
            } else if state.host.selective_port_present(root.port) {
                Ok(())
            } else {
                Err(Error::Invalid)
            };
            if let Err(error) = result {
                // Resume is before the first BOT command of this request.
                // A disconnect or ambiguous link failure requires retirement
                // rather than guessing which device is on the mounted port.
                state.host.log_port_power(
                    root.port,
                    if suspended {
                        "resume failed before BOT I/O"
                    } else {
                        "port identity check failed before BOT I/O"
                    },
                );
                let mut removed = live.take().unwrap();
                let stopped = removed.host.stop();
                crate::klog::public!(
                    "USB selective suspend: port unavailable {error:?}, controller stop {stopped:?}"
                );
                self.signal_suspend_worker(true);
                return Err(WriteError::NotSubmitted(BlockError::DeviceLost).into());
            }
            suspended
        } else {
            false
        };
        let result = exchange(&mut state.host, root.port, &mut root.disk, &timer);
        #[cfg(not(feature = "qualification"))]
        if !matches!(root.suspend, PortPower::Disabled)
            && let Ok(now) = crate::clock::monotonic_ns()
        {
            root.suspend = PortPower::Active(now.saturating_add(IDLE_BEFORE_SUSPEND_NS));
        }
        if let Err(IoError::Command(bot::CommandError::Transport(cause))) = &result {
            // A failed transport exchange may leave endpoints stalled or the
            // device waiting for data. Stop it before exposing DeviceLost to
            // another request. The DMA platform retains backing if retirement fails.
            #[cfg(not(feature = "qualification"))]
            {
                if resumed {
                    state
                        .host
                        .log_port_power(root.port, "first BOT request after resume failed");
                }
                state
                    .host
                    .log_boot_transport_failure(root.port, operation, *cause);
            }
            let mut removed = live.take().unwrap();
            let stopped = removed.host.stop();
            crate::log!("USB storage transport failed: {cause:?}, controller stop: {stopped:?}\n");
            #[cfg(not(feature = "qualification"))]
            self.signal_suspend_worker(true);
        }
        drop(live);
        #[cfg(not(feature = "qualification"))]
        if resumed {
            if !FIRST_RESUME.swap(true, core::sync::atomic::Ordering::Relaxed) {
                crate::klog::public!("USB selective suspend: root port resumed");
            }
            self.signal_suspend_worker(false);
        }
        if let Err(IoError::Command(error)) = &result {
            match error {
                bot::CommandError::InvalidRange => {}
                bot::CommandError::FlushRejected { cdb_bytes, sense } => {
                    crate::klog::public!(
                        "USB storage {operation} failed: SYNCHRONIZE CACHE({cdb_bytes}), sense={sense:x?}"
                    );
                }
                error => crate::klog::public!("USB storage {operation} failed: {error:x?}"),
            }
        }
        result
    }

    pub(crate) fn stop(&mut self) -> Result<(), Error> {
        let live = self.online.get_mut();
        if let Some(mut online) = live.take() {
            online.host.stop()?;
        }
        Ok(())
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn retire(&self) -> Result<(), Error> {
        let attached = self.online.lock().map_err(|_| Error::Invalid)?.take();
        self.signal_suspend_worker(true);
        if let Some(mut attached) = attached {
            attached.host.stop()?;
        }
        Ok(())
    }

    #[cfg(not(feature = "qualification"))]
    pub(super) fn start_suspend_worker(&'static self) -> Result<(), Error> {
        let mut live = self.online.lock().map_err(|_| Error::Invalid)?;
        let state = live.as_mut().ok_or(Error::Invalid)?;
        let root = state.root.as_mut().ok_or(Error::Invalid)?;
        if root.hub.is_some() || root.port.uses_uas() {
            return Err(Error::Unsupported);
        }
        if !state.host.selective_port_present(root.port) {
            state
                .host
                .log_port_power(root.port, "not eligible at activation");
            return Err(Error::Unsupported);
        }
        state.host.log_port_power(root.port, "initial state");
        let now = crate::clock::monotonic_ns()?;
        let worker = task::construct_worker_with_argument(
            selective_suspend_worker as *const () as u64,
            self as *const Storage as u64,
        )?;
        root.suspend = PortPower::Active(now.saturating_add(IDLE_BEFORE_SUSPEND_NS));
        drop(live);
        self.signal_suspend_worker(false);
        // SAFETY: the task was privately constructed above and its argument
        // is the boot-lifetime root block device.
        unsafe { task::publish_worker(worker) };
        Ok(())
    }

    #[cfg(not(feature = "qualification"))]
    fn signal_suspend_worker(&self, retired: bool) {
        let flags = crate::arch::disable();
        let mut wake = self.suspend_wake.lock();
        wake.pending = true;
        wake.retired |= retired;
        let mut batch = task::WakeBatch::new();
        wake.waiters.wake_all(&mut batch);
        drop(wake);
        batch.publish();
        crate::arch::restore(flags);
    }

    #[cfg(not(feature = "qualification"))]
    fn wait_suspend_activity(&self) -> bool {
        let current = task::current();
        loop {
            let flags = crate::arch::disable();
            let mut wake = self.suspend_wake.lock();
            if wake.retired || core::mem::take(&mut wake.pending) {
                wake.waiters.remove(current);
                let active = !wake.retired;
                drop(wake);
                crate::arch::restore(flags);
                return active;
            }
            if wake.waiters.front().is_null() {
                wake.waiters.push(current);
            }
            task::prepare_park(current);
            drop(wake);
            task::park(flags);
        }
    }

    #[cfg(not(feature = "qualification"))]
    fn idle_suspend(&self, timer: &TaskDeadline) -> Result<Option<u64>, Error> {
        let mut live = self.online.lock().map_err(|_| Error::Invalid)?;
        let state = live.as_mut().ok_or(Error::Invalid)?;
        let root = state.root.as_mut().ok_or(Error::Invalid)?;
        let PortPower::Active(deadline) = root.suspend else {
            return Ok(None);
        };
        if crate::clock::monotonic_ns()? < deadline {
            return Ok(Some(deadline));
        }
        root.suspend = match state.host.suspend_port(root.port, timer) {
            Ok(true) => {
                if !FIRST_SUSPEND.swap(true, core::sync::atomic::Ordering::Relaxed) {
                    crate::klog::public!("USB selective suspend: root port entered U3");
                }
                PortPower::Suspended
            }
            Ok(false) => {
                crate::klog::public!(
                    "USB selective suspend: suspend declined, keeping port active"
                );
                self.signal_suspend_worker(true);
                PortPower::Disabled
            }
            Err(error) => {
                state
                    .host
                    .log_port_power(root.port, "suspend transition failed");
                let mut removed = live.take().unwrap();
                let stopped = removed.host.stop();
                crate::klog::public!(
                    "USB selective suspend: port transition failed {error:?}, controller stop {stopped:?}"
                );
                return Err(error);
            }
        };
        Ok(None)
    }
}

#[cfg(not(feature = "qualification"))]
static FIRST_SUSPEND: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
#[cfg(not(feature = "qualification"))]
static FIRST_RESUME: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

#[cfg(not(feature = "qualification"))]
extern "C" fn selective_suspend_worker(argument: u64) -> ! {
    // SAFETY: worker publication follows permanent root-device allocation.
    let disk = unsafe { &*(argument as *const Storage) };
    if let Ok(timer) = TaskDeadline::new() {
        'worker: while disk.wait_suspend_activity() {
            loop {
                match disk.idle_suspend(&timer) {
                    Ok(Some(deadline)) => timer.park_until(deadline),
                    Ok(None) => break,
                    Err(_) => break 'worker,
                }
            }
        }
    } else {
        crate::klog::public!("USB selective suspend: worker timer unavailable");
    }
    task::finish_worker()
}

impl Drop for Storage {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

fn cancelled() -> bool {
    // SAFETY: the current continuation pins its Task for the call's duration.
    unsafe {
        task::current()
            .as_ref()
            .is_some_and(|task| !task.storage_commit_active() && task.cancellation_requested())
    }
}

// Ordinary ext4 block operations are page-sized. Partition each page
// across the two stream tags so both can be active in one block request.
// The chunk size is a multiple of the 512-byte logical sector.
const UAS_CHUNK_BYTES: usize = PAGE as usize / 2;

fn streamed_blocks<'a>(
    mut pipe: super::xhci::Pipe<'_>,
    disk: &bot::Disk,
    mut first: u64,
    opcode: u8,
    mut chunks: impl Iterator<Item = bot::Data<'a>>,
) -> Result<(), IoError> {
    let block_size = disk.geometry().logical_size as usize;
    let mut submitted = false;
    let mut next_cdb = |bytes| {
        let cdb = disk.cdb(opcode, first, bytes)?;
        first += (bytes / block_size) as u64;
        Ok::<_, bot::CommandError>(cdb)
    };
    while let Some(data) = chunks.next() {
        if cancelled() {
            return Err(if submitted && opcode == 0x2a {
                WriteError::MayHaveWritten(BlockError::Cancelled)
            } else {
                WriteError::NotSubmitted(BlockError::Cancelled)
            }
            .into());
        }

        let cdb = next_cdb(data.len())?;
        let head = super::xhci::UasRequest { cdb: &cdb, data };
        if let Some(data) = chunks.next() {
            let cdb = next_cdb(data.len())?;
            let tail = super::xhci::UasRequest { cdb: &cdb, data };
            pipe.uas_batch(&mut [head, tail])?;
        } else {
            pipe.uas_batch(&mut [head])?;
        }
        submitted = true;
    }
    Ok(())
}

fn read_blocks(
    host: &mut Controller,
    port: Port,
    disk: &mut bot::Disk,
    timer: &TaskDeadline,
    mut first: u64,
    dest: &mut [u8],
) -> Result<(), IoError> {
    if port.uses_uas() {
        return streamed_blocks(
            host.pipe(port, Some(timer)),
            disk,
            first,
            0x28,
            dest.chunks_mut(UAS_CHUNK_BYTES).map(bot::Data::In),
        );
    }
    for bytes in dest.chunks_mut(PAGE as usize) {
        if cancelled() {
            return Err(WriteError::NotSubmitted(BlockError::Cancelled).into());
        }
        disk.read(&mut host.pipe(port, Some(timer)), first, bytes)?;
        first += (bytes.len() / disk.geometry().logical_size as usize) as u64;
    }
    Ok(())
}

fn write_blocks(
    host: &mut Controller,
    port: Port,
    disk: &mut bot::Disk,
    timer: &TaskDeadline,
    mut first: u64,
    src: &[u8],
) -> Result<(), IoError> {
    if port.uses_uas() {
        return streamed_blocks(
            host.pipe(port, Some(timer)),
            disk,
            first,
            0x2a,
            src.chunks(UAS_CHUNK_BYTES).map(bot::Data::Out),
        );
    }
    for (index, bytes) in src.chunks(PAGE as usize).enumerate() {
        if cancelled() {
            return Err(if index == 0 {
                WriteError::NotSubmitted(BlockError::Cancelled)
            } else {
                WriteError::MayHaveWritten(BlockError::Cancelled)
            }
            .into());
        }
        disk.write(&mut host.pipe(port, Some(timer)), first, bytes)?;
        first += (bytes.len() / disk.geometry().logical_size as usize) as u64;
    }
    Ok(())
}

fn flush_disk(
    host: &mut Controller,
    port: Port,
    disk: &mut bot::Disk,
    timer: &TaskDeadline,
) -> Result<(), IoError> {
    disk.flush(&mut host.pipe(port, Some(timer)))
        .map_err(IoError::from)
}

impl Device for Storage {
    #[cfg(not(feature = "qualification"))]
    fn media(&self) -> crate::block::Media {
        crate::block::Media::Removable
    }

    #[cfg(not(feature = "qualification"))]
    fn statistics(&self) -> Option<[u64; 4]> {
        self.statistics.sample()
    }

    fn geometry(&self) -> Geometry {
        self.root_geometry.expect("root device")
    }

    fn read(&self, first: u64, dest: &mut [u8]) -> Result<(), BlockError> {
        self.geometry().sector(first, dest.len())?;
        if dest.is_empty() {
            return Ok(());
        }
        self.io("read", |host, port, disk, timer| {
            read_blocks(host, port, disk, timer, first, dest)
        })
        .map_err(IoError::cause)?;
        self.statistics.complete(false, dest.len());
        #[cfg(feature = "m44c-io-trace")]
        crate::idle_io_trace::completed("usb", first, dest.len());
        Ok(())
    }

    fn write(&self, first: u64, src: &[u8]) -> Result<(), WriteError> {
        self.geometry()
            .sector(first, src.len())
            .map_err(WriteError::NotSubmitted)?;
        if src.is_empty() {
            return Ok(());
        }
        self.io("write", |host, port, disk, timer| {
            write_blocks(host, port, disk, timer, first, src)
        })
        .map_err(IoError::write_error)?;
        self.statistics.complete(true, src.len());
        Ok(())
    }

    fn flush(&self) -> Result<(), BlockError> {
        self.io("flush", flush_disk).map_err(IoError::cause)
    }
}
