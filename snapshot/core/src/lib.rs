#![no_std]
pub mod account;
pub mod acl;
pub mod backtrace;
pub mod block;
pub mod boot_features;
pub mod counter;
pub mod crc32c;
pub mod dmar;
pub mod elan;
pub mod elf;
pub mod input;
pub mod ivrs;
pub mod jbd2;
pub mod jsonc;
pub mod nvme;
pub mod pci;
pub mod ps2;
pub mod ps2_leds;
pub mod runas;
pub mod runas_audit;
pub mod sha256;
pub mod tags;
pub mod usb_hid;

pub const PAGE: u64 = 4096;
pub const USER_END: u64 = 0x6000_0000_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Exhausted,
    Invalid,
    Unsupported,
    Timeout,
}

/// Physical address in the initial 64 TiB direct-map envelope. No ownership.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysAddr(u64);
impl PhysAddr {
    pub const fn new(value: u64) -> Result<Self, Error> {
        if value < 0x400000000000 {
            Ok(Self(value))
        } else {
            Err(Error::Unsupported)
        }
    }
    pub const fn value(self) -> u64 {
        self.0
    }
}
/// Canonical address under the initial four-level paging contract. No mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VirtAddr(u64);
impl VirtAddr {
    pub const fn new(value: u64) -> Result<Self, Error> {
        if value < 0x800000000000 || value >= 0xffff800000000000 {
            Ok(Self(value))
        } else {
            Err(Error::Invalid)
        }
    }
    pub const fn value(self) -> u64 {
        self.0
    }
}

/// Translate a linked image address using its offset from the virtual base.
/// Subtract before adding: a high-half virtual address plus a physical base can
/// overflow even when the resulting physical address fits. Reject addresses below
/// the image base, addition overflow, and results outside the physical envelope.
pub fn image_physical(
    base: PhysAddr,
    image: VirtAddr,
    address: VirtAddr,
) -> Result<PhysAddr, Error> {
    let offset = address
        .value()
        .checked_sub(image.value())
        .ok_or(Error::Invalid)?;
    PhysAddr::new(base.value().checked_add(offset).ok_or(Error::Invalid)?)
}

/// Validates sorted/disjoint firmware ranges and accounts complete usable pages.
#[derive(Default)]
pub struct MemoryTotals {
    previous: u64,
    pub supplied: u64,
    pub usable: u64,
}
impl MemoryTotals {
    pub const fn new() -> Self {
        Self {
            previous: 0,
            supplied: 0,
            usable: 0,
        }
    }
    pub fn add(&mut self, base: u64, len: u64, usable: bool) -> Result<Option<(u64, u64)>, Error> {
        let end = base.checked_add(len).ok_or(Error::Invalid)?;
        if len == 0 || base < self.previous {
            return Err(Error::Invalid);
        }
        let total = self.supplied.checked_add(len).ok_or(Error::Invalid)?;
        let range = if usable {
            if end > 0x400000000000 {
                return Err(Error::Unsupported);
            }
            page_range(base.max(PAGE), end.saturating_sub(base.max(PAGE))).ok()
        } else {
            None
        };
        let bytes = range.map_or(0, |(start, end)| end - start);
        self.usable = self.usable.checked_add(bytes).ok_or(Error::Invalid)?;
        self.supplied = total;
        self.previous = end;
        Ok(range)
    }
}

/// Returns the page-aligned interior of a nonempty physical range.
pub fn page_range(base: u64, len: u64) -> Result<(u64, u64), Error> {
    let end = base.checked_add(len).ok_or(Error::Invalid)? & !(PAGE - 1);
    let start = base.checked_add(PAGE - 1).ok_or(Error::Invalid)? & !(PAGE - 1);
    if start >= end {
        return Err(Error::Invalid);
    }
    Ok((start, end))
}

/// Checks a complete userspace range, including overflow and the canonical gap.
pub fn user_range(start: u64, len: u64) -> Result<(), Error> {
    if !(PAGE..USER_END).contains(&start)
        || start.checked_add(len).ok_or(Error::Invalid)? > USER_END
    {
        return Err(Error::Invalid);
    }
    Ok(())
}

/// Monotonic identities are never reused. Exhaustion is explicit.
#[derive(Default)]
pub struct Ids(u64);
impl Ids {
    pub const fn new() -> Self {
        Self(0)
    }
    pub fn next_id(&mut self) -> Result<u64, Error> {
        self.reserve(1)
    }
    /// Reserve contiguous identities atomically; failure leaves the counter unchanged.
    pub fn reserve(&mut self, count: u64) -> Result<u64, Error> {
        self.reserve_through(count, u64::MAX)
    }
    /// Reserve only if the entire range fits the caller's representable identity
    /// domain. Failed capacity checks preserve every still-available identity.
    pub fn reserve_through(&mut self, count: u64, maximum: u64) -> Result<u64, Error> {
        if count == 0 {
            return Err(Error::Invalid);
        }
        let end = self
            .0
            .checked_add(count)
            .filter(|&end| end <= maximum)
            .ok_or(Error::Exhausted)?;
        let start = self.0 + 1;
        self.0 = end;
        Ok(start)
    }
}

/// Execution ownership states, shared by queue assertions and host tests.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskState {
    Constructing,
    Blocked,
    Ready,
    Queued,
    Running,
    Retired,
}
impl TaskState {
    pub fn permits(self, next: Self) -> bool {
        matches!(
            (self, next),
            (Self::Constructing, Self::Ready)
                | (Self::Constructing, Self::Retired)
                | (Self::Ready, Self::Retired)
                | (Self::Running, Self::Blocked)
                | (Self::Blocked, Self::Ready)
                | (Self::Ready, Self::Queued)
                | (Self::Queued, Self::Running)
                | (Self::Running, Self::Ready)
                | (Self::Running, Self::Retired)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn image_translation_handles_high_physical_placement() {
        let image = VirtAddr::new(0xffff_ffff_8000_0000).unwrap();
        for base in [0x0100_0000, 0x8000_0000, 0x1_0000_0000, 0x3fff_fff0_0000] {
            for offset in [0, PAGE, 0x80000] {
                assert_eq!(
                    image_physical(
                        PhysAddr::new(base).unwrap(),
                        image,
                        VirtAddr::new(image.value() + offset).unwrap()
                    )
                    .unwrap()
                    .value(),
                    base + offset
                );
            }
        }
        // The old left-associated intermediate sum overflows at 2 GiB placement.
        assert!(0x8000_0000u64.checked_add(image.value()).is_none());
        assert_eq!(
            image_physical(
                PhysAddr::new(0x1000000).unwrap(),
                image,
                VirtAddr::new(image.value() - PAGE).unwrap()
            ),
            Err(Error::Invalid)
        );
        assert_eq!(
            image_physical(
                PhysAddr::new(0x400000000000 - PAGE).unwrap(),
                image,
                VirtAddr::new(image.value() + PAGE).unwrap()
            ),
            Err(Error::Unsupported)
        );
        assert_eq!(
            image_physical(
                PhysAddr::new(0x1_0000_0000).unwrap(),
                VirtAddr::new(0).unwrap(),
                image
            ),
            Err(Error::Invalid)
        );
    }
    #[test]
    fn checked_ranges() {
        assert_eq!(page_range(1, 8192), Ok((4096, 8192)));
        assert_eq!(page_range(u64::MAX - 1, 8), Err(Error::Invalid));
        assert_eq!(page_range(1, 12), Err(Error::Invalid));
        assert_eq!(user_range(USER_END - 1, 1), Ok(()));
        for (p, n) in [(0, 1), (USER_END, 0), (u64::MAX, 1), (4096, u64::MAX)] {
            assert_eq!(user_range(p, n), Err(Error::Invalid));
        }
    }
    #[test]
    fn identities_never_wrap() {
        let mut batch = Ids::new();
        assert_eq!(batch.reserve(0), Err(Error::Invalid));
        assert_eq!(batch.reserve(7), Ok(1));
        assert_eq!(batch.reserve(u64::MAX), Err(Error::Exhausted));
        assert_eq!(batch.reserve(2), Ok(8));
        assert_eq!(batch.next_id(), Ok(10));
        assert_eq!(batch.reserve_through(3, 12), Err(Error::Exhausted));
        assert_eq!(batch.reserve_through(2, 12), Ok(11));
        let mut ids = Ids(u64::MAX - 1);
        assert_eq!(ids.next_id(), Ok(u64::MAX));
        assert_eq!(ids.next_id(), Err(Error::Exhausted));
        assert_eq!(ids.next_id(), Err(Error::Exhausted));
    }
    #[test]
    fn execution_ownership_transitions() {
        use TaskState::*;
        assert!(Ready.permits(Queued));
        assert!(Queued.permits(Running));
        assert!(Running.permits(Ready));
        assert!(Running.permits(Retired));
        assert!(Constructing.permits(Ready));
        assert!(Constructing.permits(Retired));
        assert!(Running.permits(Blocked));
        assert!(Blocked.permits(Ready));
        for next in [Constructing, Blocked, Ready, Queued, Running, Retired] {
            assert!(!Retired.permits(next));
        }
        assert!(!Running.permits(Queued));
        assert!(!Queued.permits(Queued));
    }
    #[test]
    fn sparse_memory_accounting() {
        let mut map = MemoryTotals::new();
        assert_eq!(map.add(0, 4096, true), Ok(None));
        assert_eq!(map.add(4096, 8192, true), Ok(Some((4096, 12288))));
        assert_eq!(map.add(1 << 40, 1 << 20, false), Ok(None));
        assert_eq!(map.usable, 8192);
        assert_eq!(map.supplied, 12288 + (1 << 20));
        assert_eq!(map.add(8192, 4096, true), Err(Error::Invalid));
        assert_eq!(map.add(u64::MAX, 2, false), Err(Error::Invalid));
        assert_eq!(map.add(1 << 46, 4096, true), Err(Error::Unsupported));
    }
    #[test]
    fn addresses_are_not_interchangeable() {
        assert!(PhysAddr::new(0x400000000000).is_err());
        assert!(VirtAddr::new(0x800000000000).is_err());
        assert!(VirtAddr::new(0xffff800000000000).is_ok());
    }
}

pub mod acpi;
pub mod boot;
pub mod font;
pub mod framebuffer;
pub mod splash;

pub mod vm;

pub mod civil;
pub mod terminal;
pub mod terminal_font;
