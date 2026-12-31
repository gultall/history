//! Direct DMA retains the same page lifetime contract without hardware isolation.
use super::{Access, Page, next_key, vtd::Backing};
use crate::{heap::Owned, pci::Function, sync::Lock};
use core::sync::atomic::{AtomicBool, Ordering, fence};
use gultall_core::Error;

pub(crate) struct Domain {
    function: Function,
    key: u64,
    backing: Backing,
}

impl Domain {
    pub(super) fn new(function: Function) -> Result<Self, Error> {
        Ok(Self {
            function,
            key: next_key()?,
            backing: Backing::new(1 << 46),
        })
    }

    pub(super) fn page(&mut self, _: Access) -> Result<Page, Error> {
        let (physical, cpu) = self.backing.fund_page()?;
        Ok(Page {
            domain_id: self.key,
            iova: physical,
            cpu,
        })
    }
}

struct Entry {
    function: Function,
    key: u64,
    retired: AtomicBool,
    backing: Lock<Option<Backing>>,
    next: Option<Owned<Self>>,
}

#[derive(Default)]
pub(crate) struct Pending {
    head: Option<Owned<Entry>>,
}

impl Pending {
    pub(super) fn attach(&mut self, domain: Domain) -> Result<(), Error> {
        if entries(self.head.as_deref()).any(|entry| entry.function.0 == domain.function.0) {
            return Err(Error::Invalid);
        }
        let mut entry = Owned::new(Entry {
            function: domain.function,
            key: domain.key,
            retired: AtomicBool::new(false),
            backing: Lock::new(Some(domain.backing)),
            next: None,
        })?;
        entry.next = self.head.take();
        self.head = Some(entry);
        Ok(())
    }

    pub(super) fn activate(mut self) -> Result<Active, Error> {
        if entries(self.head.as_deref()).any(|entry| entry.function.word(4) & 4 != 0) {
            return Err(Error::Unsupported);
        }
        fence(Ordering::SeqCst);
        let head = self.head.take();
        let root = head.as_deref().map(core::ptr::from_ref);
        core::mem::forget(head);
        // SAFETY: published entries are deliberately pinned for kernel lifetime.
        Ok(Active(root.map(|root| unsafe { &*root })))
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        while let Some(mut entry) = self.head.take() {
            self.head = entry.next.take();
        }
    }
}

fn entries(head: Option<&Entry>) -> impl Iterator<Item = &Entry> {
    core::iter::successors(head, |entry| entry.next.as_deref())
}

pub(crate) struct Active(Option<&'static Entry>);

impl Active {
    pub(super) fn domain(&self, function: Function) -> Option<ActiveDomain> {
        entries(self.0)
            .find(|entry| entry.function.0 == function.0 && !entry.retired.load(Ordering::Acquire))
            .map(ActiveDomain)
    }
}

pub(crate) struct ActiveDomain(&'static Entry);

impl ActiveDomain {
    pub(super) fn owns(&self, function: Function, page: &Page) -> bool {
        self.0.function.0 == function.0
            && self.0.key == page.domain_id
            && !self.0.retired.load(Ordering::Acquire)
    }

    pub(super) fn retire(&self, quiesced: bool) -> Result<(), Error> {
        let mut backing = self.0.backing.lock();
        if self.0.retired.swap(true, Ordering::AcqRel) {
            return if backing.is_none() {
                Ok(())
            } else {
                Err(Error::Unsupported)
            };
        }
        if !quiesced || self.0.function.word(4) & 4 != 0 {
            // The requester may still know physical addresses; keep backing pinned.
            return Err(Error::Unsupported);
        }
        let pages = backing.take();
        drop(backing);
        drop(pages);
        Ok(())
    }
}
