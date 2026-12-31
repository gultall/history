//! Boot-attached storage. The PCI address identifies a disk for this boot.
//! References pin identity across retirement. All I/O may sleep. Callers must
//! release spinlocks and process VM guards before entering.
use gultall_core::block::{BlockError, Geometry};

#[cfg(not(feature = "qualification"))]
pub(crate) mod admin;
pub(crate) mod boot_disk;
#[cfg_attr(feature = "qualification", allow(dead_code))]
pub(crate) mod gpt;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WriteError {
    /// No part of this write was made available to the device.
    NotSubmitted(BlockError),
    /// A request was published, or an earlier part completed.
    MayHaveWritten(BlockError),
}

impl WriteError {
    pub fn cause(self) -> BlockError {
        match self {
            Self::NotSubmitted(error) | Self::MayHaveWritten(error) => error,
        }
    }
}

/// Whole-device success counters. Partition spans forward I/O to the owner
/// and never collect a second copy of its statistics.
pub(crate) struct Statistics(crate::sync::Lock<Option<[u64; 4]>>);
impl Statistics {
    pub(crate) const fn new() -> Self {
        Self(crate::sync::Lock::new(Some([0; 4])))
    }
    pub(crate) fn complete(&self, write: bool, bytes: usize) {
        if bytes == 0 {
            return;
        }
        let mut state = self.0.lock();
        if let Some(mut counters) = *state {
            let index = usize::from(write);
            *state = counters[index].checked_add(1).and_then(|operations| {
                counters[index] = operations;
                counters[index + 2] = counters[index + 2].checked_add(bytes as u64)?;
                Some(counters)
            });
        }
    }
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn sample(&self) -> Option<[u64; 4]> {
        *self.0.lock()
    }
}

#[cfg(not(feature = "qualification"))]
#[repr(u64)]
pub(crate) enum Media {
    Unknown = 0,
    Fixed = 1,
    Removable = 2,
}

pub trait Device: Sync {
    #[cfg(not(feature = "qualification"))]
    fn media(&self) -> Media {
        Media::Unknown
    }
    #[cfg(not(feature = "qualification"))]
    fn statistics(&self) -> Option<[u64; 4]> {
        None
    }
    fn geometry(&self) -> Geometry;
    /// On error discard the entire destination. A prefix may have been copied.
    fn read(&self, first: u64, dest: &mut [u8]) -> Result<(), BlockError>;
    /// Read consecutive blocks into disjoint buffers. On error discard all buffers.
    fn read_batch(&self, mut first: u64, dest: &mut [&mut [u8]]) -> Result<(), BlockError> {
        let geometry = self.geometry();
        for bytes in dest {
            geometry.sector(first, bytes.len())?;
            self.read(first, bytes)?;
            first += bytes.len() as u64 / u64::from(geometry.logical_size);
        }
        Ok(())
    }
    /// Submit whole logical blocks. Completion permits a subsequent flush.
    /// Failure can leave a completed prefix or an in-flight device write.
    fn write(&self, first: u64, src: &[u8]) -> Result<(), WriteError>;
    /// Submit disjoint buffers to consecutive device blocks. Failure can
    /// leave a submitted prefix, as with write.
    fn write_batch(&self, mut first: u64, src: &[&mut [u8]]) -> Result<(), WriteError> {
        let geometry = self.geometry();
        for (index, buffer) in src.iter().enumerate() {
            self.write(first, buffer).map_err(|error| {
                if index == 0 {
                    error
                } else {
                    WriteError::MayHaveWritten(error.cause())
                }
            })?;
            first += buffer.len() as u64 / u64::from(geometry.logical_size);
        }
        Ok(())
    }
    /// Make completed writes stable on persistent storage. The caller must
    /// wait for all writes it depends on before flushing. Concurrent writes
    /// without that ordering have no durability guarantee from this flush.
    fn flush(&self) -> Result<(), BlockError>;
}

/// Synchronous native controllers serialize requests on a sleeping lock.
/// Admitted filesystem commits must acquire it even after process
/// cancellation, so the controller can complete their remaining I/O.
#[cfg(any(not(feature = "qualification"), feature = "m27-vtd-tests"))]
pub(crate) fn lock_controller<T>(
    controller: &crate::vfs::Sleeping<T>,
) -> crate::vfs::FsResult<crate::vfs::Guard<'_, T>> {
    // SAFETY: the current continuation pins its task and owns its commit scope.
    let finishing_commit = unsafe { crate::task::current().as_ref() }
        .is_some_and(crate::task::Task::storage_commit_active);
    if finishing_commit {
        Ok(controller.cleanup())
    } else {
        controller.lock()
    }
}

/// Keep the same device identity for every I/O on a published span.
#[derive(Clone)]
pub(crate) enum DeviceRef {
    Boot(&'static dyn Device),
    #[cfg(not(feature = "qualification"))]
    Usb(crate::fs_ref::Strong<crate::usb::storage::Attachment>),
}

impl core::ops::Deref for DeviceRef {
    type Target = dyn Device;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Boot(disk) => *disk,
            #[cfg(not(feature = "qualification"))]
            Self::Usb(disk) => &**disk,
        }
    }
}

/// A checked span owns a reference to its backing attachment.
pub(crate) struct Span {
    disk: DeviceRef,
    first: u64,
    geometry: Geometry,
    read_only: bool,
}

impl Span {
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn removable_attachment(&self) -> bool {
        matches!(self.disk, DeviceRef::Usb(_))
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn same_device(&self, disk: &dyn Device) -> bool {
        core::ptr::addr_eq(&*self.disk, disk)
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn same_range(&self, other: &Self) -> bool {
        self.same_device(&*other.disk)
            && self.first == other.first
            && self.geometry.blocks == other.geometry.blocks
    }
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn whole_device(disk: DeviceRef) -> Self {
        let geometry = disk.geometry();
        Self {
            disk,
            first: 0,
            geometry,
            read_only: false,
        }
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn read_only(mut self) -> Self {
        self.read_only = true;
        self
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn is_read_only(&self) -> bool {
        self.read_only
    }
}

impl Device for Span {
    #[cfg(not(feature = "qualification"))]
    fn media(&self) -> Media {
        self.disk.media()
    }

    fn geometry(&self) -> Geometry {
        self.geometry
    }

    fn read(&self, first: u64, dest: &mut [u8]) -> Result<(), BlockError> {
        self.geometry.sector(first, dest.len())?;
        self.disk.read(self.first + first, dest)
    }

    fn read_batch(&self, first: u64, dest: &mut [&mut [u8]]) -> Result<(), BlockError> {
        let length = dest.iter().try_fold(0usize, |total, bytes| {
            total.checked_add(bytes.len()).ok_or(BlockError::Overflow)
        })?;
        self.geometry.sector(first, length)?;
        self.disk.read_batch(self.first + first, dest)
    }

    fn write(&self, first: u64, src: &[u8]) -> Result<(), WriteError> {
        if self.read_only {
            return Err(WriteError::NotSubmitted(BlockError::ReadOnly));
        }
        self.geometry
            .sector(first, src.len())
            .map_err(WriteError::NotSubmitted)?;
        self.disk.write(self.first + first, src)
    }

    fn write_batch(&self, first: u64, src: &[&mut [u8]]) -> Result<(), WriteError> {
        if self.read_only {
            return Err(WriteError::NotSubmitted(BlockError::ReadOnly));
        }
        let length = src
            .iter()
            .try_fold(0usize, |total, bytes| {
                self.geometry.sector(0, bytes.len())?;
                total.checked_add(bytes.len()).ok_or(BlockError::Overflow)
            })
            .map_err(WriteError::NotSubmitted)?;
        self.geometry
            .sector(first, length)
            .map_err(WriteError::NotSubmitted)?;
        self.disk.write_batch(self.first + first, src)
    }

    fn flush(&self) -> Result<(), BlockError> {
        if self.read_only {
            return Err(BlockError::ReadOnly);
        }
        self.disk.flush()
    }
}

/// Return a currently online reference without waiting for startup.
#[cfg_attr(not(feature = "block-tests"), allow(dead_code))]
pub fn lookup(address: crate::pci::Function) -> Option<&'static dyn Device> {
    crate::virtio_blk::find(address).map(|disk| disk as &dyn Device)
}
