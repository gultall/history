//! Shared DMA ownership contract for native controllers.
#[cfg(not(feature = "qualification"))]
mod amd;
#[cfg(not(feature = "qualification"))]
mod direct;
mod vtd;

#[cfg(feature = "m27-vtd-tests")]
pub(crate) use vtd::InjectedInvalidation;

use crate::pci::Function;
use core::sync::atomic::{AtomicU64, Ordering};
use gultall_core::Error;

static NEXT_DOMAIN_ID: AtomicU64 = AtomicU64::new(1);

fn next_key() -> Result<u64, Error> {
    NEXT_DOMAIN_ID
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
        .map_err(|_| Error::Exhausted)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[cfg(not(feature = "qualification"))]
pub(crate) enum Mode {
    Vtd,
    Amd,
    Direct,
}

pub(crate) enum Platform<'a> {
    Vtd(vtd::Platform<'a>),
    #[cfg(not(feature = "qualification"))]
    Amd(amd::Platform<'a>),
    #[cfg(not(feature = "qualification"))]
    Direct(direct::Pending),
}

pub(crate) enum Domain {
    Vtd(vtd::Domain),
    #[cfg(not(feature = "qualification"))]
    Amd(amd::Domain),
    #[cfg(not(feature = "qualification"))]
    Direct(direct::Domain),
}

pub(crate) enum ActivePlatform {
    Vtd(vtd::ActivePlatform),
    #[cfg(not(feature = "qualification"))]
    Amd(amd::ActivePlatform),
    #[cfg(not(feature = "qualification"))]
    Direct(direct::Active),
}

pub(crate) enum ActiveDomain {
    Vtd(vtd::ActiveDomain),
    #[cfg(not(feature = "qualification"))]
    Amd(amd::ActiveDomain),
    #[cfg(not(feature = "qualification"))]
    Direct(direct::ActiveDomain),
}

impl<'a> Platform<'a> {
    pub(crate) fn new(table: &'a [u8]) -> Result<Self, Error> {
        vtd::Platform::new(table).map(Self::Vtd)
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn amd(table: &'a [u8]) -> Result<Self, Error> {
        amd::Platform::new(table).map(Self::Amd)
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn remapper_controls(
        table: Option<&'a [u8]>,
    ) -> Result<impl Fn(Function) -> bool, Error> {
        let ivrs = table
            .filter(|table| table.starts_with(b"IVRS"))
            .map(amd::handoff)
            .transpose()?;
        Ok(move |function: Function| {
            ivrs.as_ref().is_some_and(|table| {
                table
                    .units()
                    .any(|unit| u32::from(unit.id().requester) << 8 == function.0)
            })
        })
    }

    /// # Safety
    /// Firmware DMA has ended and no unowned translation affects these devices.
    /// Callers must ensure every selected device can address the managed frames.
    #[cfg(not(feature = "qualification"))]
    pub(crate) unsafe fn direct() -> Self {
        Self::Direct(direct::Pending::default())
    }

    /// A read-only preflight for direct fallback. A usable or unknown unit
    /// rules out fallback, as does any active firmware translation.
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn unusable_inactive(table: &[u8]) -> Result<bool, Error> {
        match table.get(..4) {
            Some(b"DMAR") => vtd::unusable_inactive(table),
            Some(b"IVRS") => amd::unusable_inactive(table),
            _ => Err(Error::Unsupported),
        }
    }

    pub(crate) fn domain(&self, function: Function) -> Result<Domain, Error> {
        match self {
            Self::Vtd(platform) => platform.domain(function).map(Domain::Vtd),
            #[cfg(not(feature = "qualification"))]
            Self::Amd(platform) => platform.domain(function).map(Domain::Amd),
            #[cfg(not(feature = "qualification"))]
            Self::Direct(_) => direct::Domain::new(function).map(Domain::Direct),
        }
    }

    pub(crate) fn attach(&mut self, domain: Domain) -> Result<(), Error> {
        match (self, domain) {
            (Self::Vtd(platform), Domain::Vtd(domain)) => platform.attach(domain),
            #[cfg(not(feature = "qualification"))]
            (Self::Amd(platform), Domain::Amd(domain)) => platform.attach(domain),
            #[cfg(not(feature = "qualification"))]
            (Self::Direct(platform), Domain::Direct(domain)) => platform.attach(domain),
            #[cfg(not(feature = "qualification"))]
            _ => Err(Error::Invalid),
        }
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn require_handoff_drain(&mut self, function: Function) -> Result<(), Error> {
        match self {
            Self::Vtd(platform) => platform.require_handoff_drain(function),
            _ => Err(Error::Unsupported),
        }
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn block_firmware_requesters(&mut self, group: [Function; 2]) -> Result<(), Error> {
        match self {
            Self::Amd(platform) => platform.block_firmware_requesters(group),
            _ => Err(Error::Unsupported),
        }
    }

    /// # Safety
    /// The BSP must own and drain the affected requesters and upstream routes.
    /// AMD-Vi may additionally contain integrated firmware requesters under
    /// an explicitly validated deny policy. They must have no active driver
    /// or firmware DMA consumer. Drivers may start only after activation.
    pub(crate) unsafe fn activate(self) -> Result<ActivePlatform, Error> {
        match self {
            // SAFETY: both translated backends receive the ownership guarantee above.
            Self::Vtd(platform) => unsafe { platform.activate() }.map(ActivePlatform::Vtd),
            #[cfg(not(feature = "qualification"))]
            // SAFETY: AMD-Vi receives the same ownership guarantee.
            Self::Amd(platform) => unsafe { platform.activate() }.map(ActivePlatform::Amd),
            #[cfg(not(feature = "qualification"))]
            Self::Direct(platform) => platform.activate().map(ActivePlatform::Direct),
        }
    }
}

impl Domain {
    pub(crate) fn page(&mut self, access: Access) -> Result<Page, Error> {
        match self {
            Self::Vtd(domain) => domain.page(access),
            #[cfg(not(feature = "qualification"))]
            Self::Amd(domain) => domain.page(access),
            #[cfg(not(feature = "qualification"))]
            Self::Direct(domain) => domain.page(access),
        }
    }
}

impl ActivePlatform {
    pub(crate) fn domain(&self, function: Function) -> Option<ActiveDomain> {
        match self {
            Self::Vtd(platform) => platform.domain(function).map(ActiveDomain::Vtd),
            #[cfg(not(feature = "qualification"))]
            Self::Amd(platform) => platform.domain(function).map(ActiveDomain::Amd),
            #[cfg(not(feature = "qualification"))]
            Self::Direct(platform) => platform.domain(function).map(ActiveDomain::Direct),
        }
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn mode(&self) -> Mode {
        match self {
            Self::Vtd(_) => Mode::Vtd,
            Self::Amd(_) => Mode::Amd,
            Self::Direct(_) => Mode::Direct,
        }
    }
}

impl ActiveDomain {
    pub(crate) fn owns(&self, function: Function, page: &Page) -> bool {
        match self {
            Self::Vtd(domain) => domain.owns(function, page),
            #[cfg(not(feature = "qualification"))]
            Self::Amd(domain) => domain.owns(function, page),
            #[cfg(not(feature = "qualification"))]
            Self::Direct(domain) => domain.owns(function, page),
        }
    }

    /// Fault status for this requester's domain. Bit 0 indicates a unit-wide
    /// failure (including lost fault records or a failed translation
    /// invalidation, so no requester on the unit can be proven fault-free).
    /// Bit 1 indicates a fault attributed to this requester.
    pub(crate) fn fault_status(&self) -> u32 {
        match self {
            Self::Vtd(domain) => domain.fault_status(),
            #[cfg(not(feature = "qualification"))]
            Self::Amd(domain) => domain.fault_status(),
            #[cfg(not(feature = "qualification"))]
            Self::Direct(_) => 0,
        }
    }

    #[cfg(any(not(feature = "qualification"), feature = "m27-vtd-tests"))]
    pub(crate) fn faulted(&self) -> bool {
        self.fault_status() & 3 != 0
    }

    #[cfg(feature = "m27-vtd-tests")]
    pub(crate) fn clear_faults(&self) {
        match self {
            Self::Vtd(domain) => domain.clear_faults(),
            #[cfg(not(feature = "qualification"))]
            _ => (),
        }
    }

    #[cfg(feature = "m27-vtd-tests")]
    pub(crate) fn inject_invalidation_failure(&self, failure: vtd::InjectedInvalidation) {
        match self {
            Self::Vtd(domain) => domain.inject_invalidation_failure(failure),
            #[cfg(not(feature = "qualification"))]
            _ => (),
        }
    }

    /// Revoke this requester's translation context and reclaim its backing
    /// when quiesced and hardware invalidation succeeds.
    ///
    /// # Errors
    /// Returns an error if hardware invalidation fails or the covering unit
    /// already latched an invalidation failure. On failure, DMA backing stays
    /// pinned and repeated retirement of the same requester continues to fail.
    ///
    /// # Safety
    /// The caller owns the device and all CPU users have stopped using its pages.
    /// For quiesced=true, the controller completed stop/reset and bus mastering is off.
    pub(crate) unsafe fn retire(&self, quiesced: bool) -> Result<(), Error> {
        match self {
            // SAFETY: the same lifetime and quiescence guarantees hold for VT-d.
            Self::Vtd(domain) => unsafe { domain.retire(quiesced) },
            #[cfg(not(feature = "qualification"))]
            Self::Amd(domain) => domain.retire(quiesced),
            #[cfg(not(feature = "qualification"))]
            Self::Direct(domain) => domain.retire(quiesced),
        }
    }
}

/// Permission from the device's point of view.
#[derive(Clone, Copy)]
pub(crate) enum Access {
    Read,
    Write,
    ReadWrite,
}

impl Access {
    fn bits(self) -> u64 {
        match self {
            Self::Read => 1,
            Self::Write => 2,
            Self::ReadWrite => 3,
        }
    }
}

/// An address in a domain, paired with its CPU mapping. The domain owns the
/// frame. Callers synchronize with the device before touching the raw pointer.
pub(crate) struct Page {
    domain_id: u64,
    iova: u64,
    cpu: u64,
}

impl Page {
    pub(crate) fn device_addr(&self) -> u64 {
        self.iova
    }

    pub(crate) fn cpu_ptr<T>(&self) -> *mut T {
        self.cpu as *mut T
    }
}
