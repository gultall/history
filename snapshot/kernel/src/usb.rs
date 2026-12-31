mod bot;
mod class;
#[cfg(not(feature = "qualification"))]
mod hid;
#[cfg(not(feature = "qualification"))]
mod hub;
#[cfg(not(feature = "qualification"))]
pub(crate) mod inventory;
mod ownership;
pub(crate) mod storage;
mod uas;
pub(crate) mod xhci;

#[cfg(not(feature = "qualification"))]
use crate::{block::Device, dma, heap::Owned, pci::Function};
#[cfg(not(feature = "qualification"))]
use gultall_core::Error;

#[cfg(not(feature = "qualification"))]
struct Host {
    function: Function,
    storage: storage::Storage,
    next: Option<Owned<Host>>,
}

#[cfg(not(feature = "qualification"))]
impl Drop for Host {
    fn drop(&mut self) {
        while let Some(mut next) = self.next.take() {
            self.next = next.next.take();
        }
    }
}

#[cfg(not(feature = "qualification"))]
static HOSTS: crate::sync::Lock<Option<&'static Host>> = crate::sync::Lock::new(None);

#[cfg(not(feature = "qualification"))]
fn hosts() -> impl Iterator<Item = &'static Host> {
    core::iter::successors(*HOSTS.lock(), |host| host.next.as_deref())
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn root() -> Option<(Function, &'static dyn Device)> {
    hosts()
        .find(|host| host.storage.has_root())
        .map(|host| (host.function, &host.storage as &dyn Device))
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn quiesce() -> Result<(), Error> {
    let mut result = Ok(());
    for host in hosts() {
        if let Err(error) = host.storage.retire() {
            crate::klog::public!("USB {:06x}: retirement failed {error:?}", host.function.0);
            result = Err(error);
        }
    }
    result
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn hotplug_available() -> bool {
    HOSTS.lock().is_some()
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn start_workers() -> bool {
    let primary = root()
        .map(|(function, _)| function.0)
        .or_else(|| hosts().map(|host| host.function.0).min());
    let mut hotplug = false;
    for host in hosts() {
        match host
            .storage
            .start_hotplug(host.function, Some(host.function.0) == primary)
        {
            Ok(()) => hotplug = true,
            Err(error) => crate::klog::public!(
                "USB {:06x}: hot-plug worker unavailable: {error:?}",
                host.function.0
            ),
        }
    }
    if !crate::power_profile::usb_suspend() {
        return hotplug;
    }
    let Some(host) = hosts().find(|host| host.storage.has_root()) else {
        crate::klog::public!(
            "Boot warning: usb-selective-suspend requires a native USB boot disk; using default (off)"
        );
        return hotplug;
    };
    match host.storage.start_suspend_worker() {
        Ok(()) => crate::klog::public!("USB selective suspend: enabled for root port"),
        Err(error) => crate::klog::public!(
            "Boot warning: usb-selective-suspend unavailable ({error:?}); using default (off)"
        ),
    }
    hotplug
}

#[cfg(not(feature = "qualification"))]
pub(crate) struct BootSearch {
    pub function: Option<Function>,
    pub identity: crate::block::gpt::Guid,
}

#[cfg(not(feature = "qualification"))]
pub(crate) struct Pending {
    function: Function,
    controller: Option<xhci::Controller>,
    next: Option<Owned<Pending>>,
}

#[cfg(not(feature = "qualification"))]
impl Drop for Pending {
    fn drop(&mut self) {
        while let Some(mut next) = self.next.take() {
            self.next = next.next.take();
        }
    }
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn prepare(dma: &mut dma::Platform<'_>) -> Option<Owned<Pending>> {
    let mut head = None;
    for function in
        crate::pci::functions().filter(|f| f.read(8) >> 8 == gultall_core::pci::XHCI_CLASS)
    {
        let result = (|| {
            let mut domain = dma.domain(function)?;
            let controller = xhci::Prepared::new(function)?.fund(&mut domain)?;
            let node = Owned::new(Pending {
                function,
                controller: Some(controller),
                next: None,
            })?;
            dma.attach(domain)?;
            Ok::<_, Error>(node)
        })();
        match result {
            Ok(mut node) => {
                node.next = head.take();
                head = Some(node);
            }
            Err(error) => crate::klog::public!(
                "USB {:06x}: controller preparation failed: {error:?}",
                function.0
            ),
        }
    }
    head
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn pending_functions(head: Option<&Pending>) -> impl Iterator<Item = Function> {
    core::iter::successors(head, |node| node.next.as_deref()).map(|node| node.function)
}

#[cfg(not(feature = "qualification"))]
fn start_host(
    function: Function,
    mut controller: xhci::Controller,
    active: dma::ActiveDomain,
    identity: Option<crate::block::gpt::Guid>,
) -> Result<storage::Storage, storage::ScanError> {
    if let Err(error) = controller.start(active) {
        if let Err(stop_error) = controller.stop() {
            crate::klog::public!(
                "USB {:06x}: stop after failed start: {stop_error:?}; DMA backing remains pinned",
                function.0
            );
        }
        return Err(error.into());
    }
    storage::Storage::discover(controller, identity)
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn activate(
    mut pending: Option<Owned<Pending>>,
    dma: &dma::ActivePlatform,
    search: Option<BootSearch>,
) -> Result<(), Error> {
    let mut head: Option<Owned<Host>> = None;
    let mut selected = false;
    let mut ambiguous = false;
    while let Some(mut node) = pending {
        pending = node.next.take();
        let function = node.function;
        let controller = node.controller.take().expect("prepared xHCI controller");
        let Some(active) = dma.domain(function) else {
            continue;
        };
        let identity = search.as_ref().and_then(|search| {
            search
                .function
                .is_none_or(|expected| expected.0 == function.0)
                .then_some(search.identity)
        });
        match start_host(function, controller, active, identity) {
            Ok(mut storage) => {
                if dma.domain(function).is_some_and(|domain| domain.faulted()) {
                    if let Err(error) = storage.stop() {
                        crate::klog::public!(
                            "USB {:06x}: stop after IOMMU fault: {error:?}; DMA backing remains pinned",
                            function.0
                        );
                    }
                    crate::klog::public!(
                        "USB {:06x}: IOMMU fault while activating controller",
                        function.0
                    );
                    continue;
                }
                let matched = storage.has_root();
                let mut host = Owned::new(Host {
                    function,
                    storage,
                    next: None,
                })?;
                host.next = head.take();
                head = Some(host);
                ambiguous |= selected && matched;
                selected |= matched;
                crate::klog::public!("USB {:06x}: xHCI controller ready", function.0);
            }
            Err(storage::ScanError::Ambiguous) => ambiguous = true,
            Err(storage::ScanError::Device(error)) => crate::klog::public!(
                "USB {:06x}: controller activation failed: {error:?}",
                function.0
            ),
        }
    }
    if ambiguous {
        crate::klog::public!("USB: multiple devices match the system image identity");
        return Err(Error::Invalid);
    }
    if selected && dma.mode() == dma::Mode::Vtd {
        crate::klog::public!("USB: device-scoped VT-d block device ready");
    } else if !selected && search.is_some() && head.is_some() {
        crate::klog::public!("USB: no available device matches the system image identity");
    }
    if let Some(head) = head {
        let pointer = core::ptr::from_ref(&*head);
        core::mem::forget(head);
        // SAFETY: the successful boot inventory is retained permanently.
        *HOSTS.lock() = Some(unsafe { &*pointer });
    }
    Ok(())
}
