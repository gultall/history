//! Stable CPU mapping of a managed frame used by a DMA owner.
//! Device addresses are assigned separately by the device or IOMMU backend.
use super::{Frame, kernel_va};
use gultall_core::{Error, PhysAddr};

pub(crate) struct DmaPage {
    cpu: kernel_va::Page,
    physical: PhysAddr,
}

impl DmaPage {
    /// The owner must ensure that the device can no longer access the frame
    /// before dropping this page. CPU retirement happens on drop.
    pub(crate) fn alloc() -> Result<Self, Error> {
        Self::map(Frame::alloc()?)
    }

    pub(crate) fn map(frame: Frame) -> Result<Self, Error> {
        let physical = frame.physical();
        Ok(Self {
            cpu: kernel_va::Page::map(frame)?,
            physical,
        })
    }

    pub(crate) fn physical(&self) -> PhysAddr {
        self.physical
    }

    pub(crate) fn ptr<T>(&self) -> *mut T {
        self.cpu.ptr()
    }
}
