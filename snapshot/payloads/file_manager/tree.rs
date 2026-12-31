//! The sidebar keeps expanded directory listings and walks them in display
//! order. The window owns the tree. One cancellable VFS scan fills a branch
//! at a time, independently of the main file listing.
use super::{
    model::{self, Listing},
    work::{Job, Output, Task},
};
use crate::{
    buffer::Buffer,
    desktop::Result,
    file_actions::without_trailing_slashes,
    launcher_descriptor::{append, bytes},
};

const ROOTS: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Item {
    Computer,
    Root(usize),
    Child { branch: usize, row: usize },
}

pub(super) struct Row {
    pub item: Item,
    pub parent: usize,
    pub depth: usize,
    pub last: bool,
    pub branch: Option<usize>,
}

struct Branch {
    parent: Option<usize>,
    path: Buffer<u8>,
    expanded: bool,
    // None requests a scan. An empty listing is a completed leaf or a
    // directory we could not enumerate. Refresh can retry either.
    children: Option<Listing>,
}

pub(super) struct Tree {
    branches: Buffer<Branch>,
    pub rows: Buffer<Row>,
    pub top: usize,
    pub selected: Option<usize>,
    computer: bool,
    current: Buffer<u8>,
    root: usize,
    reveal: bool,
    invalidated: bool,
    job: Option<(Job, usize)>,
}

fn tail<'a>(path: &'a [u8], base: &[u8]) -> Option<&'a [u8]> {
    let rest = path.strip_prefix(base)?;
    if rest.is_empty() || base == b"/" {
        Some(rest)
    } else {
        rest.strip_prefix(b"/")
    }
}

impl Tree {
    pub fn new(home: &[u8]) -> Result<Self> {
        let mut branches = Buffer::new();
        for path in [without_trailing_slashes(home), b"/", b"/data"] {
            append(
                &mut branches,
                Branch {
                    parent: None,
                    path: bytes(&[path])?,
                    expanded: false,
                    children: None,
                },
            )?;
        }
        let mut tree = Self {
            branches,
            rows: Buffer::new(),
            top: 0,
            selected: None,
            computer: true,
            current: Buffer::new(),
            root: 0,
            reveal: false,
            invalidated: false,
            job: None,
        };
        tree.rebuild()?;
        Ok(tree)
    }

    pub fn path(&self, item: Item) -> Result<Buffer<u8>> {
        match item {
            Item::Computer => Err(-22),
            Item::Root(index) => bytes(&[&self.branches[index].path]),
            Item::Child { branch, row } => {
                model::child(&self.branches[branch].path, self.name(branch, row))
            }
        }
    }

    fn name(&self, branch: usize, row: usize) -> &[u8] {
        self.branches[branch].children.as_ref().unwrap().name(row)
    }

    pub fn label(&self, item: Item) -> &[u8] {
        match item {
            Item::Computer => b"Computer",
            Item::Root(0) => b"Home",
            Item::Root(1) => b"Filesystem",
            Item::Root(_) => b"Data",
            Item::Child { branch, row } => self.name(branch, row),
        }
    }

    fn find_branch(&self, item: Item) -> Option<usize> {
        match item {
            Item::Computer => None,
            Item::Root(index) => Some(index),
            Item::Child { branch, row } => {
                let parent = &self.branches[branch].path;
                let name = self.name(branch, row);
                self.branches
                    .iter()
                    .enumerate()
                    .skip(ROOTS)
                    .find_map(|(index, child)| {
                        (child.parent == Some(branch) && tail(&child.path, parent) == Some(name))
                            .then_some(index)
                    })
            }
        }
    }

    fn ensure_branch(&mut self, item: Item) -> Result<usize> {
        if let Some(index) = self.find_branch(item) {
            return Ok(index);
        }
        let path = self.path(item)?;
        let index = self.branches.len();
        let Item::Child { branch, .. } = item else {
            return Err(-22);
        };
        append(
            &mut self.branches,
            Branch {
                parent: Some(branch),
                path,
                expanded: false,
                children: None,
            },
        )?;
        Ok(index)
    }

    pub fn disclosure(&self, row: &Row) -> Option<bool> {
        if row.item == Item::Computer {
            return Some(self.computer);
        }
        let Some(index) = row.branch else {
            return Some(false);
        };
        let branch = &self.branches[index];
        if branch
            .children
            .as_ref()
            .is_some_and(|children| children.rows.is_empty())
        {
            return None;
        }
        Some(branch.expanded)
    }

    pub fn toggle(&mut self, item: Item) -> Result<()> {
        self.reveal = false;
        if item == Item::Computer {
            self.computer = !self.computer;
        } else {
            let index = self.ensure_branch(item)?;
            self.branches[index].expanded = !self.branches[index].expanded;
        }
        self.rebuild()
    }

    pub fn navigate(&mut self, path: &[u8]) -> Result<()> {
        if *self.current == *path {
            return Ok(());
        }
        self.current = bytes(&[path])?;
        self.root = if tail(path, &self.branches[0].path).is_some() {
            0
        } else if tail(path, &self.branches[2].path).is_some() {
            2
        } else {
            1
        };
        self.computer = true;
        self.reveal = true;
        self.advance_reveal()?;
        self.rebuild()
    }

    pub fn refresh(&mut self) -> Result<()> {
        if let Some((job, _)) = &self.job {
            job.cancel();
            self.invalidated = true;
        }
        self.rows.clear();
        self.selected = None;
        for branch in &mut *self.branches {
            branch.children = None;
        }
        self.rebuild()
    }

    fn advance_reveal(&mut self) -> Result<()> {
        if !self.reveal {
            return Ok(());
        }
        let mut index = self.root;
        loop {
            self.branches[index].expanded = true;
            let branch = &self.branches[index];
            let Some(suffix) = tail(&self.current, &branch.path) else {
                return Ok(());
            };
            if suffix.is_empty() {
                break;
            }
            let next = suffix.split(|&b| b == b'/').next().unwrap_or_default();
            let Some(children) = &branch.children else {
                break;
            };
            let Some(row) = (0..children.rows.len()).find(|&row| children.name(row) == next) else {
                self.reveal = false;
                break;
            };
            index = self.ensure_branch(Item::Child { branch: index, row })?;
        }
        Ok(())
    }

    fn rebuild(&mut self) -> Result<()> {
        // The new vector is installed only after construction succeeds.
        let mut rows = Buffer::new();
        append(
            &mut rows,
            Row {
                item: Item::Computer,
                parent: 0,
                depth: 0,
                last: true,
                branch: None,
            },
        )?;
        let mut selected = None;
        if self.computer {
            let mut item = Item::Root(0);
            let mut parent = 0;
            let mut root = 0;
            loop {
                let branch = self.find_branch(item);
                let last = match item {
                    Item::Root(index) => {
                        root = index;
                        index + 1 == ROOTS
                    }
                    Item::Child { branch, row } => {
                        row + 1 == self.branches[branch].children.as_ref().unwrap().rows.len()
                    }
                    Item::Computer => unreachable!(),
                };
                let depth = rows[parent].depth + 1;
                let index = rows.len();
                append(
                    &mut rows,
                    Row {
                        item,
                        parent,
                        depth,
                        last,
                        branch,
                    },
                )?;
                if root == self.root {
                    let matched = match item {
                        Item::Root(i) => *self.branches[i].path == *self.current,
                        Item::Child { branch, row } => {
                            tail(&self.current, &self.branches[branch].path)
                                == Some(self.name(branch, row))
                        }
                        Item::Computer => false,
                    };
                    if matched {
                        selected = Some(index);
                    }
                }
                if let Some(branch) = branch
                    && self.branches[branch].expanded
                    && self.branches[branch]
                        .children
                        .as_ref()
                        .is_some_and(|list| !list.rows.is_empty())
                {
                    parent = index;
                    item = Item::Child { branch, row: 0 };
                    continue;
                }
                let mut next = index;
                while next != 0 && rows[next].last {
                    next = rows[next].parent;
                }
                if next == 0 {
                    break;
                }
                parent = rows[next].parent;
                item = match rows[next].item {
                    Item::Root(index) => Item::Root(index + 1),
                    Item::Child { branch, row } => Item::Child {
                        branch,
                        row: row + 1,
                    },
                    Item::Computer => unreachable!(),
                };
            }
        }
        self.rows = rows;
        self.selected = selected;
        Ok(())
    }

    pub fn clamp(&mut self, page: usize) {
        self.top = self.top.min(self.rows.len().saturating_sub(page));
    }

    pub fn scroll(&mut self, delta: isize, page: usize) {
        self.top = self.top.saturating_add_signed(delta);
        self.clamp(page);
    }

    pub fn stop(&mut self) {
        drop(self.job.take());
    }

    pub fn update(&mut self, wake: u64, hidden: bool, page: usize) -> Result<bool> {
        let mut changed = false;
        if let Some(result) = self.job.as_mut().and_then(|(job, _)| job.take()) {
            let (_, index) = self.job.take().unwrap();
            if !core::mem::take(&mut self.invalidated) {
                self.branches[index].children = Some(match result {
                    Ok(Output::TreeListing(list)) => list,
                    _ => Listing::empty(),
                });
                self.advance_reveal()?;
                self.rebuild()?;
                changed = true;
            }
        }
        self.clamp(page);
        if self.reveal
            && let Some(selected) = self.selected
        {
            let page = page.max(1);
            let old = self.top;
            self.top = self
                .top
                .clamp((selected + 1).saturating_sub(page), selected);
            self.reveal = false;
            changed |= old != self.top;
        }
        if self.job.is_none()
            && let Some(index) = self
                .rows
                .iter()
                .filter_map(|row| row.branch)
                .find(|&index| {
                    let branch = &self.branches[index];
                    branch.expanded && branch.children.is_none()
                })
        {
            let path = bytes(&[&self.branches[index].path])?;
            self.job = Some((Job::start(Task::TreeListing(path, hidden), wake)?, index));
        }
        Ok(changed)
    }
}
