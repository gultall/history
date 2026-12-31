//! Runtime USB class discovery and mass storage. The controller gate owns
//! transfer submission, completion dispatch and slot retirement. Namespace
//! updates happen after releasing that gate.
use super::{IoError, Online, Storage, bot, cancelled, flush_disk, read_blocks, write_blocks};
use crate::{
    block::{Device, Media, Statistics, WriteError, admin},
    fs_ref::{Pending, Retire, Strong},
    heap::Owned,
    pci::Function,
    process::TaskDeadline,
    shared::Shared,
    usb::{
        class::Binding,
        hid,
        hub::{Hub, ROUTED_PORTS},
        ownership::{
            EnumerateError, EnumerateOutcome, HubFault, HubStepResult, run_gated_hub_step,
        },
        xhci::{Controller, HID_DEPTH, HID_PACKET, Path, Port},
    },
    vfs::FsError,
};
use gultall_core::{
    Error,
    block::{BlockError, Geometry},
};

const PORT_POLL_NS: u64 = 200_000_000;
const HID_POLL_NS: u64 = 2_000_000;
const MAX_ROOT_RETRIES: u8 = 3;
const STORAGE_PROBE_TIMEOUT_NS: u64 = 15_000_000_000;

pub(crate) struct Attachment {
    host: &'static Storage,
    port: Port,
    geometry: Geometry,
    statistics: Statistics,
}

impl Retire for Attachment {
    fn retire(&mut self, _: &mut Pending) {}
}

pub(super) struct Attached {
    identity: Strong<Attachment>,
    transport: Option<bot::Disk>,
    next: Option<Owned<Self>>,
}

impl Online {
    fn attachment(&mut self, path: Path) -> &mut Option<Owned<Attached>> {
        let mut at = &mut self.attachments;
        while at
            .as_ref()
            .is_some_and(|entry| entry.identity.port.path != path)
        {
            at = &mut at.as_mut().unwrap().next;
        }
        at
    }

    fn detach(&mut self, path: Path) -> Option<Owned<Attached>> {
        let at = self.attachment(path);
        let mut entry = at.take()?;
        *at = entry.next.take();
        Some(entry)
    }
}

impl Storage {
    pub(crate) fn start_hotplug(
        &'static self,
        function: Function,
        primary: bool,
    ) -> Result<(), Error> {
        let (ports, boot_hub) = {
            let live = self.online.lock().map_err(|_| Error::Invalid)?;
            let online = live.as_ref().ok_or(Error::Invalid)?;
            (
                online.host.runtime_ports(),
                online.root.as_ref().and_then(|root| root.hub),
            )
        };
        let mut worker = Shared::new(Worker {
            storage: self,
            function,
            primary,
            namespace: crate::filesystem::context()?.namespace,
            ports,
            roots: [Owned::array_init(|| None)?, Owned::array_init(|| None)?],
            published: None,
        })?;
        if let Some(parent) = boot_hub
            && let Binding::Hub(hub) = parent.binding()
        {
            // The boot scan retains the live hub and child slots. Seed
            // the worker with that parent instead of resetting the bus.
            let mut connection = Connection::empty();
            connection.port = Some(parent);
            connection.hub = Some(HubState::new(hub)?);
            connection.observed = true;
            *worker.root_entry(parent.number) = Some(Shared::new(connection)?);
        }
        let token = worker.as_ptr() as u64;
        let task = crate::task::construct_worker_with_argument(run as *const () as u64, token)?;
        core::mem::forget(worker);
        // SAFETY: the worker is unpublished and owns the retained argument.
        unsafe { crate::task::publish_worker(task) };
        Ok(())
    }

    fn attach_disk(
        &'static self,
        online: &mut Online,
        port: Port,
        transport: bot::Disk,
    ) -> Result<(), Error> {
        let identity = Strong::new(Attachment {
            host: self,
            port,
            geometry: transport.geometry(),
            statistics: Statistics::new(),
        })?;
        let mut entry = Owned::new(Attached {
            identity,
            transport: Some(transport),
            next: None,
        })?;
        entry.next = online.attachments.take();
        online.attachments = Some(entry);
        Ok(())
    }

    fn stop_failed_host(&self, live: &mut Option<Online>, error: Error) {
        if let Some(mut removed) = live.take() {
            crate::klog::public!("USB: retiring controller ({error:?})");
            let _ = removed.host.stop();
            self.signal_suspend_worker(true);
        }
    }
}

impl Attachment {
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
        let rejected = |error| IoError::Local(WriteError::NotSubmitted(error));
        let mut live = crate::block::lock_controller(&self.host.online).map_err(|error| {
            rejected(if error == FsError::NoMemory {
                BlockError::Exhausted
            } else {
                BlockError::Cancelled
            })
        })?;
        let online = live
            .as_mut()
            .ok_or_else(|| rejected(BlockError::DeviceLost))?;
        if !online.host.selective_port_present(self.port) {
            return Err(rejected(BlockError::DeviceLost));
        }
        let mut entry = online
            .detach(self.port.path)
            .ok_or_else(|| rejected(BlockError::DeviceLost))?;
        let result = if core::ptr::eq(&*entry.identity, self)
            && let Some(disk) = entry.transport.as_mut()
        {
            let timer = TaskDeadline::new().map_err(|_| rejected(BlockError::Exhausted));
            timer.and_then(|timer| {
                if cancelled() {
                    return Err(rejected(BlockError::Cancelled));
                }
                exchange(&mut online.host, self.port, disk, &timer)
            })
        } else {
            Err(rejected(BlockError::DeviceLost))
        };
        if let Err(IoError::Command(error)) = &result {
            crate::klog::public!(
                "USB storage port {}: {operation} failed ({error:x?})",
                self.port.path
            );
        }
        if matches!(
            result,
            Err(IoError::Command(bot::CommandError::Transport(_)))
        ) {
            crate::klog::public!(
                "USB: storage transport interrupted on port {}",
                self.port.path
            );
            entry.transport = None;
            if let Err(error) = online.host.release_port(self.port) {
                let mut removed = live.take().unwrap();
                let _ = removed.host.stop();
                self.host.signal_suspend_worker(true);
                crate::klog::public!(
                    "USB: failed to retire slot after transport error ({error:?})"
                );
                return result;
            }
        }
        entry.next = online.attachments.take();
        online.attachments = Some(entry);
        result
    }
}

impl Device for Attachment {
    fn media(&self) -> Media {
        Media::Removable
    }
    fn statistics(&self) -> Option<[u64; 4]> {
        self.statistics.sample()
    }
    fn geometry(&self) -> Geometry {
        self.geometry
    }

    fn read(&self, first: u64, dest: &mut [u8]) -> Result<(), BlockError> {
        self.geometry.sector(first, dest.len())?;
        self.io("read", |host, port, disk, timer| {
            read_blocks(host, port, disk, timer, first, dest)
        })
        .map_err(IoError::cause)?;
        self.statistics.complete(false, dest.len());
        Ok(())
    }

    fn write(&self, first: u64, src: &[u8]) -> Result<(), WriteError> {
        self.geometry
            .sector(first, src.len())
            .map_err(WriteError::NotSubmitted)?;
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

struct Publication {
    attachment: Strong<Attachment>,
    nodes: Option<admin::Published>,
    next: Option<Owned<Self>>,
}

// A connection owns one slot and retires all of its sources together.
struct InputDevice {
    port: Port,
    sources: [Option<hid::Device>; 2],
}

impl InputDevice {
    fn new(port: Port, interfaces: hid::Interfaces) -> Result<Self, Error> {
        let composite = interfaces.entries.iter().all(Option::is_some);
        let [keyboard, mouse] = interfaces.entries;
        Ok(Self {
            port,
            sources: [
                keyboard
                    .map(|interface| hid::Device::new(port, interface, composite, None))
                    .transpose()?,
                mouse
                    .map(|interface| hid::Device::new(port, interface, composite, interfaces.mouse))
                    .transpose()?,
            ],
        })
    }
}

struct Connection {
    port: Option<Port>,
    observed: bool,
    retries: u8,
    debounce_until: u64,
    input: Option<Shared<InputDevice>>,
    hub: Option<Shared<HubState>>,
    probe: Option<StorageProbe>,
}

struct StorageProbe {
    scsi: bot::Probe,
    deadline: u64,
    next_poll: u64,
}

impl Connection {
    fn empty() -> Self {
        Self {
            port: None,
            observed: false,
            retries: 0,
            debounce_until: 0,
            input: None,
            hub: None,
            probe: None,
        }
    }

    fn bind(&mut self, port: Port) -> Result<(), Error> {
        let port = port.watch_connection();
        self.port = Some(port);
        match port.binding() {
            Binding::Hid(interfaces) => {
                self.input = Some(Shared::new(InputDevice::new(port, interfaces)?)?);
            }
            Binding::Hub(hub) => {
                self.hub = Some(HubState::new(hub)?);
            }
            Binding::BulkStorage(_) | Binding::Uas(_) => {
                self.probe = Some(StorageProbe {
                    scsi: bot::Probe::default(),
                    deadline: crate::process::now().saturating_add(STORAGE_PROBE_TIMEOUT_NS),
                    next_poll: 0,
                });
            }
        }
        Ok(())
    }

    // Caller holds the controller gate. Retain registrations until after
    // the gate is dropped. Children must settle before their parent slot.
    fn disable(&mut self, online: &mut Online) -> Result<(), Error> {
        self.probe = None;
        if let Some(hub) = &mut self.hub {
            for child in &mut hub.children {
                child.disable(online)?;
            }
        }
        if let Some(port) = self.port.take() {
            let release = if matches!(port.binding(), Binding::BulkStorage(_) | Binding::Uas(_)) {
                online
                    .detach(port.path)
                    .is_none_or(|entry| entry.transport.is_some())
            } else {
                true
            };
            if release {
                online.host.release_port(port)?;
            }
        }
        Ok(())
    }
}

struct HubState {
    hub: Hub,
    children: [Connection; ROUTED_PORTS],
    // Bit zero is hub-wide status. Preserve other bits until serviced.
    pending: u16,
}

impl HubState {
    fn new(hub: Hub) -> Result<Shared<Self>, Error> {
        Shared::new(Self {
            hub,
            children: core::array::from_fn(|_| Connection::empty()),
            pending: u16::MAX,
        })
    }
}

enum ServiceError {
    Gone,
    Failed,
}

impl From<Error> for ServiceError {
    fn from(_: Error) -> Self {
        Self::Failed
    }
}

// Split the eight-bit root-port index across allocations that fit a page.
type RootGroup = [Option<Shared<Connection>>; 128];

struct Worker {
    function: Function,
    primary: bool,
    storage: &'static Storage,
    namespace: &'static crate::vfs::Namespace,
    ports: [bool; 256],
    roots: [Owned<RootGroup>; 2],
    published: Option<Owned<Publication>>,
}

impl Worker {
    fn root_entry(&mut self, number: u8) -> &mut Option<Shared<Connection>> {
        let index = usize::from(number);
        &mut self.roots[index / 128][index % 128]
    }

    fn refresh_root(&mut self, number: u8) {
        let path = Path {
            root: number,
            route: 0,
        };
        let storage = self.storage;
        let root = self.root_entry(number);
        let mut retired = None;
        let mut live = storage.online.cleanup();
        let Some(online) = live.as_mut() else {
            retired = root.take();
            drop(live);
            drop(retired);
            return;
        };
        let (connected, changed) = online.host.port_connection(number);
        if let Some(mounted) = online
            .root
            .as_ref()
            .filter(|mounted| mounted.port.number == number)
        {
            if mounted.hub.is_some() && (!connected || changed) {
                storage.stop_failed_host(&mut live, Error::Invalid);
                retired = root.take();
                drop(live);
                drop(retired);
            }
            return;
        }
        if connected && !changed && root.as_ref().is_some_and(|root| root.observed) {
            return;
        }
        let result = (|| {
            let prior_retries = if connected && !changed {
                root.as_ref().map_or(0, |conn| conn.retries)
            } else {
                0
            };
            retired = root.take();
            if let Some(connection) = &mut retired {
                connection.disable(online)?;
            }
            online.host.forget_subtree(path);
            if changed {
                online.host.acknowledge_connection(number);
            }
            if connected {
                let connection = root.insert(Shared::new(Connection::empty())?);
                connection.retries = prior_retries;
                match online
                    .host
                    .enumerate(number)
                    .map_err(EnumerateError::into_error)?
                {
                    EnumerateOutcome::Bound(port) => {
                        if let Err(error) = connection.bind(port) {
                            connection.disable(online)?;
                            return Err(error);
                        }
                        connection.observed = true;
                        connection.retries = 0;
                    }
                    EnumerateOutcome::Unsupported => {
                        connection.observed = true;
                    }
                    EnumerateOutcome::Transient(error) => {
                        connection.retries = connection.retries.saturating_add(1);
                        if connection.retries >= MAX_ROOT_RETRIES {
                            crate::klog::public!(
                                "USB port {}: enumeration failed after {} attempts ({error:?}); waiting for reconnect",
                                number,
                                connection.retries,
                            );
                            connection.observed = true;
                        }
                    }
                }
            }
            Ok(())
        })();
        if let Err(error) = result
            && error != Error::Exhausted
        {
            storage.stop_failed_host(&mut live, error);
        }
        drop(live);
        drop(retired);
    }

    fn is_boot_hub(live: &Option<Online>, connection: &Connection) -> bool {
        live.as_ref()
            .and_then(|online| online.root.as_ref())
            .and_then(|root| root.hub)
            .zip(connection.port)
            .is_some_and(|(root, port)| root.path == port.path)
    }

    fn disable_connection(
        live: &mut Option<Online>,
        connection: &mut Connection,
    ) -> Result<(), Error> {
        if let Some(online) = live.as_mut() {
            connection.disable(online)?;
        }
        Ok(())
    }

    fn refresh_child_locked(
        &self,
        online: &mut Online,
        parent: Port,
        state: &mut HubState,
        child: u8,
        timer: &TaskDeadline,
        retired: &mut Option<Connection>,
    ) -> Result<bool, HubFault> {
        let hub = state.hub;
        let connection = &mut state.children[usize::from(child - 1)];
        let Some(path) = parent.path.downstream(child) else {
            return Err(HubFault::Controller(Error::Invalid));
        };
        if !online.host.selective_port_present(parent) {
            return Err(HubFault::Gone);
        }
        let is_root = online
            .root
            .as_ref()
            .is_some_and(|root| root.port.path == path);
        let host = &mut online.host;
        let status = host
            .hub_status(parent, child, Some(timer))
            .map_err(HubFault::Hub)?;
        if is_root {
            // A mounted child keeps its address and identity for the
            // boot lifetime. Losing it requires fencing the host.
            if !status.same_device() {
                return Err(HubFault::Controller(Error::Invalid));
            }
            host.clear_hub_changes(parent, child, status, Some(timer))
                .map_err(HubFault::Hub)?;
            return Ok(true);
        }
        let replace = status.connection_changed()
            || !status.connected()
            || (connection.port.is_some() && !status.enabled());
        if replace {
            *retired = Some(core::mem::replace(connection, Connection::empty()));
            if let Err(error) = retired.as_mut().unwrap().disable(online) {
                return Err(HubFault::Controller(error));
            }
            online.host.forget_subtree(path);
        }
        let host = &mut online.host;
        host.clear_hub_changes(parent, child, status, Some(timer))
            .map_err(HubFault::Hub)?;
        if status.connected() && !connection.observed {
            let now = crate::clock::monotonic_ns().map_err(HubFault::Controller)?;
            if connection.debounce_until == 0 {
                connection.debounce_until = now.saturating_add(100_000_000);
            }
            if now < connection.debounce_until {
                return Ok(false);
            }
            match host
                .enumerate_child(parent, hub, child, Some(timer))
                .map_err(HubFault::from)?
            {
                EnumerateOutcome::Bound(port) => {
                    if let Err(error) = connection.bind(port) {
                        if let Err(retire_error) = connection.disable(online) {
                            return Err(HubFault::Controller(retire_error));
                        }
                        return Err(if error == Error::Exhausted {
                            HubFault::Exhausted
                        } else {
                            HubFault::Controller(error)
                        });
                    }
                    connection.observed = true;
                    connection.retries = 0;
                }
                outcome => {
                    // If the downstream port bounced during reset, keep the
                    // pending bit set so the next tick clears and re-debounces it.
                    let after = online
                        .host
                        .hub_status(parent, child, Some(timer))
                        .map_err(HubFault::Hub)?;
                    if after.connection_changed() {
                        connection.debounce_until = 0;
                        return Ok(false);
                    }
                    if let EnumerateOutcome::Transient(error) = outcome {
                        connection.retries = connection.retries.saturating_add(1);
                        if connection.retries < MAX_ROOT_RETRIES {
                            connection.debounce_until = now.saturating_add(PORT_POLL_NS);
                            return Ok(false);
                        }
                        crate::klog::public!(
                            "USB hub child {path}: enumeration failed after {} attempts ({error:?}); waiting for reconnect",
                            connection.retries,
                        );
                    }
                    connection.observed = true;
                }
            }
        }
        Ok(true)
    }

    fn finish_stopped_hub(&self, path: Path, connection: &mut Connection, error: Error) {
        crate::klog::public!("USB: hub {} stopped ({error:?})", path);
        crate::usb::inventory::remove(self.function.0, Some(path));
        connection.input = None;
        connection.hub = None;
    }

    fn reports(&self, input: &mut InputDevice) -> Result<(), ServiceError> {
        let mut batch = [([0u8; HID_PACKET], 0usize); HID_DEPTH];
        for (channel, source) in input.sources.iter_mut().enumerate() {
            let Some(source) = source else { continue };
            let count = {
                let mut live = self.storage.online.cleanup();
                let online = live.as_mut().ok_or(ServiceError::Gone)?;
                if !online.host.selective_port_present(input.port) {
                    return Err(ServiceError::Gone);
                }
                online.host.read_interrupt_batch(
                    input.port,
                    channel,
                    source.endpoint,
                    HID_DEPTH,
                    &mut batch,
                )?
            };
            let _ = source.publish();
            if count > 0 {
                let now_ns = crate::clock::monotonic_ns().unwrap_or(0);
                source.report_batch(&batch[..count], count >= HID_DEPTH, now_ns);
            }
        }
        Ok(())
    }

    fn retire_failed(&self, connection: &mut Connection) {
        let mut live = self.storage.online.cleanup();
        if let Some(online) = live.as_mut() {
            let boot_hub = online.root.as_ref().and_then(|root| root.hub);
            if boot_hub
                .zip(connection.port)
                .is_some_and(|(root, port)| root.path == port.path)
            {
                self.storage.stop_failed_host(&mut live, Error::Invalid);
            } else if let Err(error) = connection.disable(online) {
                self.storage.stop_failed_host(&mut live, error);
            }
        }
        drop(live);
        connection.input = None;
        connection.hub = None;
    }

    fn service_input(&self, connection: &mut Connection) -> bool {
        match connection.input.as_mut().map(|input| self.reports(input)) {
            Some(Ok(())) => true,
            Some(Err(error)) => {
                if matches!(error, ServiceError::Gone) {
                    // The root scan will retire the complete changed path.
                    return false;
                }
                if let Some(port) = connection.port {
                    crate::klog::public!("USB HID: retiring failed port {}", port.path);
                    crate::usb::inventory::remove(self.function.0, Some(port.path));
                }
                self.retire_failed(connection);
                false
            }
            None => false,
        }
    }

    fn service_storage(&self, connection: &mut Connection, timer: &TaskDeadline, now: u64) {
        let Some(probe) = &mut connection.probe else {
            return;
        };
        if now < probe.next_poll {
            return;
        }
        let port = connection.port.unwrap();
        let mut live = self.storage.online.cleanup();
        let Some(online) = live.as_mut() else {
            return;
        };
        let result = if now >= probe.deadline {
            Err(Error::Timeout)
        } else {
            match probe.scsi.poll(&mut online.host.pipe(port, Some(timer))) {
                Ok(Some(disk)) => self.storage.attach_disk(online, port, disk),
                Ok(None) => {
                    if probe.next_poll == 0 {
                        crate::klog::public!(
                            "USB storage port {}: waiting for disk readiness",
                            port.path
                        );
                    }
                    probe.next_poll = crate::process::now().saturating_add(PORT_POLL_NS);
                    return;
                }
                Err(error) => Err(error),
            }
        };
        connection.probe = None;
        if let Err(error) = result {
            crate::klog::public!(
                "USB storage port {}: disk probe failed ({error:?})",
                port.path
            );
            if let Err(error) = connection.disable(online) {
                self.storage.stop_failed_host(&mut live, error);
            }
        }
    }

    fn service_hub(&self, connection: &mut Connection, timer: &TaskDeadline, now: u64) -> bool {
        let Some(state) = connection.hub.as_ref() else {
            return false;
        };
        if now < state.hub.ready_at {
            return true;
        }
        let parent = connection.port.unwrap();
        let hub = state.hub;
        match run_gated_hub_step(
            self.storage.online.cleanup(),
            connection,
            |live, conn| Self::is_boot_hub(live, conn),
            |live, conn| {
                let online = live.as_mut().ok_or(HubFault::Gone)?;
                let host = &mut online.host;
                if !host.selective_port_present(parent) {
                    return Err(HubFault::Gone);
                }
                let state = conn.hub.as_mut().unwrap();
                let mut bytes = [0; HID_PACKET];
                if let Some(length) = host
                    .read_interrupt(parent, 0, hub.status, 1, &mut bytes)
                    .map_err(HubFault::Hub)?
                {
                    let changes =
                        u16::from_le_bytes([bytes[0], if length > 1 { bytes[1] } else { 0 }]);
                    state.pending |= changes;
                }
                if state.pending & 1 != 0 {
                    host.hub_change(parent, Some(timer))
                        .map_err(HubFault::Hub)?;
                    state.pending &= !1;
                }
                Ok(())
            },
            |live, conn| Self::disable_connection(live, conn),
            |live, error| self.storage.stop_failed_host(live, error),
        ) {
            HubStepResult::Ok(()) => {}
            HubStepResult::Gone => return false,
            HubStepResult::Retry => {}
            HubStepResult::Stopped(error) => {
                self.finish_stopped_hub(parent.path, connection, error);
                return false;
            }
        }
        for child in 1..=hub.ports {
            let bit = 1 << child;
            let index = usize::from(child - 1);
            let needs_refresh = {
                let state = connection.hub.as_ref().unwrap();
                state.pending & bit != 0 && now >= state.children[index].debounce_until
            };
            if needs_refresh {
                let mut retired = None;
                let outcome = run_gated_hub_step(
                    self.storage.online.cleanup(),
                    connection,
                    |live, conn| Self::is_boot_hub(live, conn),
                    |live, conn| {
                        let online = live.as_mut().ok_or(HubFault::Gone)?;
                        self.refresh_child_locked(
                            online,
                            parent,
                            conn.hub.as_mut().unwrap(),
                            child,
                            timer,
                            &mut retired,
                        )
                    },
                    |live, conn| Self::disable_connection(live, conn),
                    |live, error| self.storage.stop_failed_host(live, error),
                );
                // Drop replaced input registrations only after the gate is released.
                drop(retired);
                match outcome {
                    HubStepResult::Ok(true) => connection.hub.as_mut().unwrap().pending &= !bit,
                    HubStepResult::Ok(false) => continue,
                    HubStepResult::Gone => return false,
                    HubStepResult::Retry => {
                        connection.hub.as_mut().unwrap().children[index].debounce_until =
                            now.saturating_add(PORT_POLL_NS);
                        continue;
                    }
                    HubStepResult::Stopped(error) => {
                        self.finish_stopped_hub(parent.path, connection, error);
                        return false;
                    }
                }
            }
            let child_conn = &mut connection.hub.as_mut().unwrap().children[index];
            self.service(child_conn, timer, now);
        }
        true
    }

    fn service(&self, connection: &mut Connection, timer: &TaskDeadline, now: u64) -> bool {
        if connection.hub.is_some() {
            return self.service_hub(connection, timer, now);
        }
        self.service_storage(connection, timer, now);
        self.service_input(connection)
    }

    fn reconcile_publications(&mut self) {
        let mut at = &mut self.published;
        while let Some(entry) = at.as_ref() {
            let current = {
                let mut live = self.storage.online.cleanup();
                live.as_mut()
                    .and_then(|online| online.attachment(entry.attachment.port.path).as_ref())
                    .is_some_and(|current| {
                        current.transport.is_some()
                            && core::ptr::eq(&*current.identity, &*entry.attachment)
                    })
            };
            let nodes = entry.nodes.as_ref().unwrap();
            if current {
                let _ = nodes.clean_expired();
                at = &mut at.as_mut().unwrap().next;
            } else if nodes.remove().is_ok() {
                let mut old = at.take().unwrap();
                *at = old.next.take();
            } else {
                at = &mut at.as_mut().unwrap().next;
            }
        }
        let mut after = Path { root: 0, route: 0 };
        loop {
            let next = {
                let live = self.storage.online.cleanup();
                live.as_ref().and_then(|online| {
                    core::iter::successors(online.attachments.as_deref(), |entry| {
                        entry.next.as_deref()
                    })
                    .filter(|entry| entry.transport.is_some() && entry.identity.port.path > after)
                    .min_by_key(|entry| entry.identity.port.path)
                    .map(|entry| entry.identity.clone())
                })
            };
            let Some(attachment) = next else { break };
            after = attachment.port.path;
            let occupied =
                core::iter::successors(self.published.as_deref(), |entry| entry.next.as_deref())
                    .any(|entry| entry.attachment.port.path == after);
            if !occupied {
                let _ = self.publish(attachment);
            }
        }
    }

    fn publish(&mut self, attachment: Strong<Attachment>) -> Result<(), FsError> {
        // Reserve the list node before making the namespace update.
        let mut entry = Owned::new(Publication {
            attachment,
            nodes: None,
            next: None,
        })?;
        entry.nodes = Some(admin::publish_removable(
            self.namespace,
            self.function,
            entry.attachment.port.path,
            self.primary,
            entry.attachment.clone(),
        )?);
        entry.next = self.published.take();
        self.published = Some(entry);
        Ok(())
    }
}

extern "C" fn run(argument: u64) -> ! {
    // SAFETY: publication transfers one retained Shared argument to this task.
    let mut worker = unsafe { Shared::<Worker>::from_ptr(argument as *mut _) };
    if let Ok(timer) = TaskDeadline::new() {
        let mut next_port_poll = 0;
        loop {
            let now = crate::process::now();
            if now >= next_port_poll {
                let active = {
                    let mut live = worker.storage.online.cleanup();
                    live.as_mut().is_some_and(|online| {
                        online.host.idle_port_events();
                        true
                    })
                };
                for port in 1..=u8::MAX {
                    if worker.ports[usize::from(port)] {
                        worker.refresh_root(port);
                    }
                }
                worker.reconcile_publications();
                if !active && worker.published.is_none() {
                    break;
                }
                next_port_poll = crate::process::now().saturating_add(PORT_POLL_NS);
            }
            let mut next = next_port_poll;
            for (group, index) in (1..=usize::from(u8::MAX)).map(|i| (i / 128, i % 128)) {
                if let Some(mut connection) = worker.roots[group][index].take() {
                    if worker.service(&mut connection, &timer, now) {
                        next = next.min(now.saturating_add(HID_POLL_NS));
                    }
                    worker.roots[group][index] = Some(connection);
                }
            }
            timer.park_until(next);
        }
    }
    drop(worker);
    crate::task::finish_worker()
}
