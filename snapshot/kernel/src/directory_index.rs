//! Fallibly prepared AVL links. Callers serialize index access and enforce
//! unique immutable keys. Insert and remove allocate nothing.
use crate::heap::Owned;
use core::cmp::Ordering;
use gultall_core::Error;

type Link<T> = Option<Owned<Node<T>>>;

pub(crate) struct Node<T> {
    pub value: T,
    left: Link<T>,
    right: Link<T>,
    height: u8,
}

impl<T> Node<T> {
    pub fn prepare(value: T) -> Result<Owned<Self>, Error> {
        Owned::new(Self {
            value,
            left: None,
            right: None,
            height: 1,
        })
    }

    fn update_height(&mut self) {
        self.height = 1 + height(&self.left).max(height(&self.right));
    }

    fn balance(&self) -> i16 {
        i16::from(height(&self.left)) - i16::from(height(&self.right))
    }
}

fn height<T>(link: &Link<T>) -> u8 {
    link.as_ref().map_or(0, |node| node.height)
}

fn rotate_left<T>(mut node: Owned<Node<T>>) -> Owned<Node<T>> {
    let mut next = node.right.take().unwrap();
    node.right = next.left.take();
    node.update_height();
    next.left = Some(node);
    next.update_height();
    next
}

fn rotate_right<T>(mut node: Owned<Node<T>>) -> Owned<Node<T>> {
    let mut next = node.left.take().unwrap();
    node.left = next.right.take();
    node.update_height();
    next.right = Some(node);
    next.update_height();
    next
}

fn rebalance<T>(mut node: Owned<Node<T>>) -> Owned<Node<T>> {
    node.update_height();
    if node.balance() > 1 {
        if node.left.as_ref().unwrap().balance() < 0 {
            node.left = node.left.take().map(rotate_left);
        }
        rotate_right(node)
    } else if node.balance() < -1 {
        if node.right.as_ref().unwrap().balance() > 0 {
            node.right = node.right.take().map(rotate_right);
        }
        rotate_left(node)
    } else {
        node
    }
}

fn insert<T>(link: &mut Link<T>, item: Owned<Node<T>>, cmp: &impl Fn(&T, &T) -> Ordering) {
    let Some(mut root) = link.take() else {
        *link = Some(item);
        return;
    };
    match cmp(&item.value, &root.value) {
        Ordering::Less => insert(&mut root.left, item, cmp),
        Ordering::Greater => insert(&mut root.right, item, cmp),
        Ordering::Equal => unreachable!("duplicate directory index key"),
    }
    *link = Some(rebalance(root));
}

fn remove_min<T>(link: &mut Link<T>) -> Owned<Node<T>> {
    let mut root = link.take().unwrap();
    if root.left.is_none() {
        *link = root.right.take();
        return root;
    }
    let first = remove_min(&mut root.left);
    *link = Some(rebalance(root));
    first
}

fn remove<T>(link: &mut Link<T>, cmp: &impl Fn(&T) -> Ordering) -> Owned<Node<T>> {
    let mut root = link.take().expect("directory index key exists");
    let found = match cmp(&root.value) {
        Ordering::Less => remove(&mut root.left, cmp),
        Ordering::Greater => remove(&mut root.right, cmp),
        Ordering::Equal => {
            *link = match (root.left.take(), root.right.take()) {
                (None, right) => right,
                (left, None) => left,
                (left, mut right) => {
                    let mut replacement = remove_min(&mut right);
                    replacement.left = left;
                    replacement.right = right;
                    Some(rebalance(replacement))
                }
            };
            return root;
        }
    };
    *link = Some(rebalance(root));
    found
}

pub(crate) struct Index<T>(Link<T>);

impl<T> Index<T> {
    pub const fn new() -> Self {
        Self(None)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    pub fn find(&self, cmp: impl Fn(&T) -> Ordering) -> Option<&T> {
        let mut node = self.0.as_deref();
        while let Some(current) = node {
            node = match cmp(&current.value) {
                Ordering::Less => current.left.as_deref(),
                Ordering::Greater => current.right.as_deref(),
                Ordering::Equal => return Some(&current.value),
            };
        }
        None
    }

    pub fn successor(&self, cmp: impl Fn(&T) -> Ordering) -> Option<&T> {
        let mut node = self.0.as_deref();
        let mut best = None;
        while let Some(current) = node {
            if cmp(&current.value) == Ordering::Less {
                best = Some(&current.value);
                node = current.left.as_deref();
            } else {
                node = current.right.as_deref();
            }
        }
        best
    }

    pub fn insert(&mut self, item: Owned<Node<T>>, cmp: impl Fn(&T, &T) -> Ordering) {
        insert(&mut self.0, item, &cmp);
    }

    pub fn remove(&mut self, cmp: impl Fn(&T) -> Ordering) -> Owned<Node<T>> {
        remove(&mut self.0, &cmp)
    }

    /// Consume links without recursing or allocating. Rotate a left child
    /// above the root until the minimum link can be detached.
    pub fn drain(&mut self, mut retire: impl FnMut(Owned<Node<T>>)) {
        while let Some(mut root) = self.0.take() {
            if let Some(mut left) = root.left.take() {
                root.left = left.right.take();
                left.right = Some(root);
                self.0 = Some(left);
            } else {
                self.0 = root.right.take();
                retire(root);
            }
        }
    }
}

impl<T> Drop for Index<T> {
    fn drop(&mut self) {
        self.drain(drop);
    }
}
