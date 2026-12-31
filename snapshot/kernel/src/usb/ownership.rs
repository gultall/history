//! Ownership and failure-containment rules for xHCI slot enumeration,
//! transfer-ring Link TRB chaining, and runtime hub servicing. Kept free of
//! kernel globals so host unit tests can exercise the production state
//! transitions directly.
use gultall_core::Error;

/// xHCI TRB Chain bit (bit 4 of the control dword).
pub(crate) const TRB_CHAIN: u32 = 1 << 4;

/// Advance a single-segment xHCI transfer ring by `descriptors`, staging
/// descriptors `1..` and any wraparound Link TRB before publishing
/// `descriptors[0]`.
///
/// Per xHCI 1.2b §4.11.7.1, a Link TRB sets its Chain bit only when the
/// immediately preceding TRB chains into the next TRB of the same TD. Control
/// Setup, Data, and Status stages are distinct TDs and therefore clear Chain
/// on any intervening Link TRB.
pub(crate) fn submit_ring<T: Copy>(
    cursor: &mut usize,
    cycle: &mut bool,
    entries: usize,
    descriptors: &[T],
    control_of: impl Fn(T) -> u32,
    link_trb: impl Fn(bool) -> T,
    mut write: impl FnMut(usize, bool, T),
) -> usize {
    debug_assert!(!descriptors.is_empty());
    debug_assert!(entries >= 2);
    let first = (*cursor, *cycle);
    let mut last = first.0;
    for (i, &trb) in descriptors.iter().enumerate() {
        let index = *cursor;
        if i != 0 {
            write(index, *cycle, trb);
        }
        last = index;
        *cursor += 1;
        if *cursor + 1 == entries {
            let chained = i + 1 < descriptors.len() && control_of(trb) & TRB_CHAIN != 0;
            write(*cursor, *cycle, link_trb(chained));
            *cursor = 0;
            *cycle = !*cycle;
        }
    }
    write(first.0, first.1, descriptors[0]);
    last
}

/// Outcome of attempting to enumerate one USB port.
/// Distinguishes stable unsupported devices from transient enumeration
/// failures so callers can bound retries without retrying unsupported hardware.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EnumerateOutcome<T> {
    Bound(T),
    Unsupported,
    Transient(Error),
}

impl<T> EnumerateOutcome<T> {
    pub(crate) fn bound(self) -> Option<T> {
        match self {
            Self::Bound(value) => Some(value),
            Self::Unsupported | Self::Transient(_) => None,
        }
    }
}

/// Error classes for xHCI device enumeration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EnumerateError {
    /// Slot or memory exhaustion with no slot left acquired.
    Exhausted,
    /// Communication with an upstream hub failed; the caller must retire the
    /// hub or fence the controller before releasing the controller gate.
    #[cfg(not(feature = "qualification"))]
    Hub(Error),
    /// Slot acquisition or retirement could not be established; the caller
    /// must fence the controller under the original gate.
    Controller(Error),
}

impl EnumerateError {
    pub(crate) fn into_error(self) -> Error {
        match self {
            Self::Exhausted => Error::Exhausted,
            #[cfg(not(feature = "qualification"))]
            Self::Hub(error) => error,
            Self::Controller(error) => error,
        }
    }
}

/// Acquire one xHCI slot, run device enumeration, and guarantee that any
/// failure either disables the slot cleanly or reports `Controller` ownership
/// loss so the caller fences the controller under the original gate.
pub(crate) fn acquire_and_enumerate<H, T>(
    host: &mut H,
    max_slots: u8,
    enable_slot: impl FnOnce(&mut H) -> Result<(u32, u8), Error>,
    enumerate: impl FnOnce(&mut H, u8) -> Result<T, Error>,
    disable_slot: impl FnOnce(&mut H, u8) -> Result<(), Error>,
) -> Result<EnumerateOutcome<(u8, T)>, EnumerateError> {
    let (code, slot) = enable_slot(host).map_err(EnumerateError::Controller)?;
    match code {
        1 => {}
        9 => return Err(EnumerateError::Exhausted), // No Slots Available
        _ => return Err(EnumerateError::Controller(Error::Invalid)),
    }
    if slot == 0 || slot > max_slots {
        return Err(EnumerateError::Controller(Error::Invalid));
    }
    match enumerate(host, slot) {
        Ok(value) => Ok(EnumerateOutcome::Bound((slot, value))),
        Err(error) => {
            disable_slot(host, slot).map_err(EnumerateError::Controller)?;
            match error {
                Error::Exhausted => Err(EnumerateError::Exhausted),
                Error::Unsupported => Ok(EnumerateOutcome::Unsupported),
                other => Ok(EnumerateOutcome::Transient(other)),
            }
        }
    }
}

#[cfg(not(feature = "qualification"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HubFault {
    /// Controller or parent root port is already gone.
    Gone,
    /// Temporary slot or allocation exhaustion with all transfers settled.
    Exhausted,
    /// Hub transfer or status error; settle the hub subtree under the gate.
    Hub(Error),
    /// Controller ownership error; fence the controller under the gate.
    Controller(Error),
}

#[cfg(not(feature = "qualification"))]
impl From<EnumerateError> for HubFault {
    fn from(error: EnumerateError) -> Self {
        match error {
            EnumerateError::Exhausted => Self::Exhausted,
            EnumerateError::Hub(error) => Self::Hub(error),
            EnumerateError::Controller(error) => Self::Controller(error),
        }
    }
}

#[cfg(not(feature = "qualification"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HubStepResult<T> {
    Ok(T),
    Gone,
    Retry,
    Stopped(Error),
}

/// Run one hub operation while holding the controller gate `gate` by value.
/// Any hub transfer error settles the hub subtree (or fences a boot hub or
/// failed retirement) before `gate` is dropped; any controller ownership error
/// fences the controller immediately before `gate` is dropped. Callers must
/// drop retired input registrations only after this function returns.
#[cfg(not(feature = "qualification"))]
pub(crate) fn run_gated_hub_step<G, S, T>(
    mut gate: G,
    state: &mut S,
    is_boot_hub: impl FnOnce(&G, &S) -> bool,
    step: impl FnOnce(&mut G, &mut S) -> Result<T, HubFault>,
    disable_hub: impl FnOnce(&mut G, &mut S) -> Result<(), Error>,
    fence_host: impl FnOnce(&mut G, Error),
) -> HubStepResult<T> {
    let result = match step(&mut gate, state) {
        Ok(value) => HubStepResult::Ok(value),
        Err(HubFault::Gone) => HubStepResult::Gone,
        Err(HubFault::Exhausted) => HubStepResult::Retry,
        Err(HubFault::Hub(error)) => {
            if is_boot_hub(&gate, state) {
                fence_host(&mut gate, Error::Invalid);
            } else if let Err(retire_error) = disable_hub(&mut gate, state) {
                fence_host(&mut gate, retire_error);
            }
            HubStepResult::Stopped(error)
        }
        Err(HubFault::Controller(error)) => {
            fence_host(&mut gate, error);
            HubStepResult::Stopped(error)
        }
    };
    drop(gate);
    result
}
