#![allow(dead_code)] // Some backend test interfaces are only used by qualification.
//! In-memory backend. Directories share VFS membership records; file pages are
//! authoritative and are never evicted. All mutable state is inode-local.
pub use crate::node::Instance;
use crate::{
    fs_ref::{Pending, Retire, Strong},
    memory::{Frame, ReadTarget},
    vfs::{FsError, FsResult},
};
use core::sync::atomic::{AtomicU64, Ordering};

static HOLE: [u8; 4096] = [0; 4096];

static IDS: AtomicU64 = AtomicU64::new(1);
pub(crate) fn identity() -> FsResult<u64> {
    next_identity(&IDS)
}
fn next_identity(ids: &AtomicU64) -> FsResult<u64> {
    ids.try_update(Ordering::Relaxed, Ordering::Relaxed, |v| v.checked_add(1))
        .map_err(|_| FsError::Overflow)
}
pub(crate) fn interval(offset: u64, len: usize) -> FsResult<u64> {
    if len > isize::MAX as usize {
        return Err(FsError::Overflow);
    }
    offset.checked_add(len as u64).ok_or(FsError::Overflow)
}
// A 16-way radix covers the 52 page-index bits of a u64 byte offset.
// A shared root freezes its descendants: a writer first makes each branch
// on its path unique, then copies a shared leaf before changing its frame.
const DEPTH: usize = 13;
const FANOUT: usize = 16;

struct Radix {
    child: [Option<Strong<Radix>>; FANOUT],
    page: Option<Frame>,
    data_pages: u64,
}

impl Radix {
    fn new() -> Self {
        Self {
            child: Default::default(),
            page: None,
            data_pages: 0,
        }
    }

    fn slot(index: u64, depth: usize) -> usize {
        ((index >> ((DEPTH - 1 - depth) * 4)) & 15) as usize
    }

    fn unique(node: &mut Strong<Self>) -> FsResult<&mut Self> {
        if node.count() != 1 {
            let page = if let Some(old) = &node.page {
                let mut frame = Frame::alloc()?;
                frame.copy_from(old);
                Some(frame)
            } else {
                None
            };
            *node = Strong::new(Self {
                child: node.child.clone(),
                page,
                data_pages: node.data_pages,
            })?;
        }
        Ok(node.get_mut().unwrap())
    }
}

impl Retire for Radix {
    fn retire(&mut self, pending: &mut Pending) {
        for child in &mut self.child {
            pending.release(child.take());
        }
    }
}

// Truncation removes whole siblings of the last retained page and may empty
// the path itself. Retire those references after releasing the data lock.
#[derive(Default)]
pub(crate) struct Retired {
    levels: [[Option<Strong<Radix>>; FANOUT]; DEPTH + 1],
}

#[derive(Clone)]
pub(crate) struct Pages {
    pub(crate) size: u64,
    root: Option<Strong<Radix>>,
}
impl Pages {
    fn data_pages(&self) -> u64 {
        self.root.as_ref().map_or(0, |node| node.data_pages)
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn allocated_bytes(&self) -> u64 {
        self.data_pages().saturating_mul(4096)
    }

    pub(crate) fn densely_backed(&self) -> bool {
        self.size.div_ceil(4096) == self.data_pages()
    }

    pub(crate) fn new() -> Self {
        Self {
            size: 0,
            root: None,
        }
    }

    fn page(&self, index: u64) -> Option<&Frame> {
        let mut node = self.root.as_ref()?;
        for depth in 0..DEPTH {
            node = node.child[Radix::slot(index, depth)].as_ref()?;
        }
        node.page.as_ref()
    }

    fn with_page(&self, index: u64, read: impl FnOnce(&[u8])) {
        if let Some(frame) = self.page(index) {
            frame.with_bytes(read);
        } else {
            read(&HOLE);
        }
    }

    pub(crate) fn read(&self, offset: u64, dst: &mut [u8]) -> usize {
        self.read_into(offset, ReadTarget::Slice(dst))
    }

    pub(crate) fn read_into(&self, offset: u64, mut dst: ReadTarget<'_>) -> usize {
        let count = self.size.saturating_sub(offset).min(dst.len() as u64) as usize;
        let mut done = 0;
        while done < count {
            let at = offset + done as u64;
            let within = (at % 4096) as usize;
            let n = (4096 - within).min(count - done);
            if let Some(frame) = self.page(at / 4096) {
                dst.copy_frame(done, frame, within..within + n);
            } else {
                dst.zero(done, n);
            }
            done += n;
        }
        count
    }

    pub(crate) fn digest(&self) -> [u8; 32] {
        let mut digest = gultall_core::sha256::Digest::default();
        for index in 0..self.size.div_ceil(4096) {
            let n = (self.size - index * 4096).min(4096) as usize;
            self.with_page(index, |page| digest.write(&page[..n]));
        }
        digest.finish()
    }

    /// The caller exclusively owns the live inode data. On failure the tree
    /// can have private branches but retains exactly the original file bytes.
    pub(crate) fn ensure(&mut self, index: u64) -> FsResult<&mut Frame> {
        let added_at = self.prepare_page(index)?;
        let mut link = &mut self.root;
        for depth in 0..DEPTH {
            let node = link.as_mut().unwrap().get_mut().unwrap();
            // The newly built suffix already counts its new leaf. Update
            // only the existing ancestors, after preparation has succeeded.
            if added_at.is_some_and(|first| depth < first) {
                node.data_pages += 1;
            }
            link = &mut node.child[Radix::slot(index, depth)];
        }
        Ok(link
            .as_mut()
            .unwrap()
            .get_mut()
            .unwrap()
            .page
            .as_mut()
            .unwrap())
    }

    fn prepare_page(&mut self, index: u64) -> FsResult<Option<usize>> {
        let mut link = &mut self.root;
        for depth in 0..=DEPTH {
            let Some(node) = link else {
                let mut suffix = Strong::new(Radix {
                    page: Some(Frame::alloc()?),
                    data_pages: 1,
                    ..Radix::new()
                })?;
                for level in (depth..DEPTH).rev() {
                    let mut branch = Radix::new();
                    branch.child[Radix::slot(index, level)] = Some(suffix);
                    branch.data_pages = 1;
                    suffix = Strong::new(branch)?;
                }
                *link = Some(suffix);
                return Ok(Some(depth));
            };
            let node = Radix::unique(node)?;
            if depth == DEPTH {
                return Ok(None);
            }
            link = &mut node.child[Radix::slot(index, depth)];
        }
        unreachable!()
    }

    pub(crate) fn truncate(&mut self, size: u64, retired: &mut Retired) -> FsResult<()> {
        if size == 0 {
            retired.levels[0][0] = self.root.take();
        } else if size < self.size {
            let last = (size - 1) / 4096;
            let tail = (size % 4096) as usize;
            // Prepare the only path that we will edit before discarding bytes.
            let mut link = &mut self.root;
            for depth in 0..DEPTH {
                let Some(node) = link else { break };
                link = &mut Radix::unique(node)?.child[Radix::slot(last, depth)];
            }
            if tail != 0
                && let Some(node) = link
            {
                let frame = Radix::unique(node)?.page.as_mut().unwrap();
                frame.clear_tail(tail);
            }
            Self::cut(&mut self.root, last, 0, retired);
        }
        self.size = size;
        Ok(())
    }

    fn cut(link: &mut Option<Strong<Radix>>, last: u64, depth: usize, retired: &mut Retired) {
        if depth == DEPTH || link.is_none() {
            return;
        }
        let node = link.as_mut().unwrap().get_mut().unwrap();
        let slot = Radix::slot(last, depth);
        Self::cut(&mut node.child[slot], last, depth + 1, retired);
        for i in slot + 1..FANOUT {
            retired.levels[depth][i] = node.child[i].take();
        }
        node.data_pages = node
            .child
            .iter()
            .flatten()
            .map(|child| child.data_pages)
            .sum();
        if node.data_pages == 0 {
            retired.levels[depth][0] = link.take();
        }
    }
}

#[cfg(feature = "qualification")]
pub fn test_identity_exhaustion() {
    let ids = AtomicU64::new(u64::MAX - 1);
    assert_eq!(next_identity(&ids), Ok(u64::MAX - 1));
    assert_eq!(next_identity(&ids), Err(FsError::Overflow));
    assert_eq!(next_identity(&ids), Err(FsError::Overflow));
    assert_eq!(ids.load(Ordering::Relaxed), u64::MAX);
}
