//! Process-local intrusive AVL index. All nodes are funded as part of their
//! handle allocation, including attachments funded by the sender. Tree links
//! neither own handles nor extend their lifetimes. The process table lock
//! serializes traversal and mutation, including rotations.

use super::Handle;
use core::{cmp::Ordering, ptr::null_mut};

pub(super) struct Links {
    left: *mut Handle,
    right: *mut Handle,
    height: u8,
}

impl Links {
    pub(super) const fn new() -> Self {
        Self {
            left: null_mut(),
            right: null_mut(),
            height: 1,
        }
    }
}

// SAFETY: every nonnull pointer supplied to these helpers identifies an
// initialized and pinned handle. The owning process table is locked. Insert
// and remove transfer node membership without transferring allocation ownership.
pub(super) unsafe fn find(mut root: *mut Handle, id: u64) -> *mut Handle {
    // SAFETY: traversed links remain valid while the table is locked.
    unsafe {
        while !root.is_null() {
            root = match id.cmp(&(*root).id) {
                Ordering::Less => (*root).index.left,
                Ordering::Greater => (*root).index.right,
                Ordering::Equal => return root,
            };
        }
    }
    null_mut()
}

pub(super) unsafe fn insert(root: *mut Handle, node: *mut Handle) -> *mut Handle {
    if root.is_null() {
        return node;
    }
    // SAFETY: source node is private and absent from this locked tree.
    unsafe {
        match (*node).id.cmp(&(*root).id) {
            Ordering::Less => (*root).index.left = insert((*root).index.left, node),
            Ordering::Greater => (*root).index.right = insert((*root).index.right, node),
            Ordering::Equal => unreachable!("duplicate handle identity"),
        }
        balance(root)
    }
}

pub(super) unsafe fn remove(root: *mut Handle, id: u64) -> *mut Handle {
    assert!(!root.is_null());
    // SAFETY: the specified key is present in the locked tree. Moving the
    // successor node keeps both handles' identities and backing unchanged.
    unsafe {
        match id.cmp(&(*root).id) {
            Ordering::Less => (*root).index.left = remove((*root).index.left, id),
            Ordering::Greater => (*root).index.right = remove((*root).index.right, id),
            Ordering::Equal => {
                let Links { left, right, .. } = (*root).index;
                if left.is_null() {
                    return right;
                }
                if right.is_null() {
                    return left;
                }
                let mut successor = right;
                while !(*successor).index.left.is_null() {
                    successor = (*successor).index.left;
                }
                let right = remove(right, (*successor).id);
                (*successor).index.left = left;
                (*successor).index.right = right;
                return balance(successor);
            }
        }
        balance(root)
    }
}

unsafe fn height(node: *mut Handle) -> u8 {
    if node.is_null() {
        return 0;
    }
    // SAFETY: caller pins this nonnull node under the table lock.
    unsafe { (*node).index.height }
}

#[cfg(feature = "qualification")]
pub(super) unsafe fn checked_height(root: *mut Handle) -> u8 {
    if root.is_null() {
        return 0;
    }
    // SAFETY: qualification holds the same table lock as production traversal.
    unsafe {
        let Links {
            left,
            right,
            height,
        } = (*root).index;
        let children = [checked_height(left), checked_height(right)];
        assert!(children[0].abs_diff(children[1]) <= 1);
        assert_eq!(height, 1 + children[0].max(children[1]));
        height
    }
}

unsafe fn update(root: *mut Handle) {
    // SAFETY: caller holds the table lock. The maximum tree height fits u8:
    // handles are keyed by positive signed 64-bit identities.
    unsafe {
        let n = &mut (*root).index;
        n.height = 1 + height(n.left).max(height(n.right));
    }
}

unsafe fn rotate_left(root: *mut Handle) -> *mut Handle {
    // SAFETY: root and its nonnull right child are pinned in the locked tree.
    unsafe {
        let child = (*root).index.right;
        (*root).index.right = (*child).index.left;
        (*child).index.left = root;
        update(root);
        update(child);
        child
    }
}

unsafe fn rotate_right(root: *mut Handle) -> *mut Handle {
    // SAFETY: root and its nonnull left child are pinned in the locked tree.
    unsafe {
        let child = (*root).index.left;
        (*root).index.left = (*child).index.right;
        (*child).index.right = root;
        update(root);
        update(child);
        child
    }
}

unsafe fn balance(root: *mut Handle) -> *mut Handle {
    // SAFETY: caller owns tree mutation. The taller child is nonnull and both
    // its subtrees already obey the AVL invariant.
    unsafe {
        let Links { left, right, .. } = (*root).index;
        let left_height = height(left);
        let right_height = height(right);
        if left_height > right_height + 1 {
            if height((*left).index.left) < height((*left).index.right) {
                (*root).index.left = rotate_left(left);
            }
            return rotate_right(root);
        }
        if right_height > left_height + 1 {
            if height((*right).index.right) < height((*right).index.left) {
                (*root).index.right = rotate_right(right);
            }
            return rotate_left(root);
        }
        update(root);
        root
    }
}
