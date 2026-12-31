# M24 persistent filesystem writes

The founder approved a restricted journaled ext4 profile, metadata replay, a
defined durability point and qualification that interrupts writes. The local
implementation supplies the block transport, boot-time replay, and durable
file and namespace mutation through the VFS.

## Block transport

The virtio-blk driver negotiates FLUSH and rejects writes to read-only devices
or devices without FLUSH. Whole logical blocks are copied to private DMA pages
before a request is submitted. Flush has a two-descriptor chain with no data
mapping. The used length covers only device-written bytes. Request and mapping
ownership remain with the queue until completion or reset, even if a
continuation is cancelled. A failed write can leave an indeterminate prefix.
The driver distinguishes errors before any descriptor is published from
errors after submission or after a completed prefix.
Callers wait for relevant writes to complete before issuing a flush. The block
layer does not serialize independent requests or disks. [Virtio block specification](https://docs.oasis-open.org/virtio/virtio/v1.3/virtio-v1.3.pdf)

## Journal and replay

The M23 boot selector retains its original read-only profile. An explicit
`m24-disk=<PCI bus:slot.function>` selector probes a journaled profile on the
same device-to-mount path. In image builds, `GULTALL_M24_DISK` sets that selector.

The journaled profile uses 4 KiB filesystem blocks on 4 KiB logical-block
devices and the M23 ext4 feature words with
`has_journal` and the transient `needs_recovery` bit. It requires internal
journal inode 8 and one initialized contiguous extent in one block group. The
ext4 superblock's checksummed backup and the checksummed inode must agree on
the mapping and file size. The journal must use JBD2 format version 2 and
checksums v3. The supported log holds one transaction with one descriptor,
whole-block payloads, a commit record and an all-zero end marker. Transaction
capacity follows from descriptor tag space and journal length. Replay rejects
records outside this profile. [Ext4 superblock](https://docs.kernel.org/filesystems/ext4/super.html) · [JBD2 format](https://docs.kernel.org/filesystems/ext4/journal.html)

The primary superblock's recovery flag and checksum occupy a single aligned
4 KiB request. Its checkpoint image and the JBD2 superblock also use one
aligned request each. Writable mounts reject smaller logical blocks before
reading or modifying the volume. M23 read-only mounts retain their original
geometry support. The M24 crash model requires the QEMU backing store to
preserve each such write as a whole on guest interruption and to honor
flush ordering. A 4 KiB logical block size prevents driver-side splitting.
Virtio's reported geometry alone supplies no guarantee of atomicity under
host power loss or on future hardware. [Virtio block specification](https://docs.oasis-open.org/virtio/virtio/v1.3/virtio-v1.3.html)

Filesystem code must set and flush `needs_recovery` before starting a
transaction. The journal engine flushes the log payloads and descriptor before
writing the commit block, then flushes the commit before publishing the
journal start. Flushing the published start is the durability point. The
operation returns success after checkpointing the home blocks, flushing them,
and durably clearing the journal start. If failure leaves the on-disk outcome
indeterminate, the journal instance refuses further operations.
Exhaustion before submission of the first recovery-marker write leaves
the mounted volume available for retry.

The boot mount continuation validates the descriptor, payload checksums,
commit, target bounds, and journal bootstrap metadata before writing any
home block. A replayed target cannot overlap the journal extent. Updates
must preserve the journal inode and the geometry needed to find it on
reboot. Replay is idempotent. Recovery clears `needs_recovery` only after
checkpointing and verifying the journal allocation. The mount is published
after recovery. Boot-time replay owns the volume exclusively and can sleep
without holding a process VM guard. Normal reads cannot follow an extent
into the reserved journal range.

## Native file writes

The journaled profile accepts WRITE handles on regular files. Native
`fs_write` uses the existing private input staging and completed-prefix
rules. Each updated initialized data block is journaled in full. This also
preserves unrelated bytes in a partial-block write. Growth can allocate a
block or initialize a block in an unwritten extent. Sparse gaps read as
zeros. The transaction includes the modified extent path, inode, bitmaps,
group descriptors, and primary free-space counts as applicable. Extent nodes
split at their ext4 on-disk capacity. Truncation preserves the last retained
partial block, clears its discarded tail, and reclaims later data and extent
blocks. A shrink larger than a single transaction publishes the new size
and a persistent orphan record first. It then reclaims extents in bounded
batches. Boot recovery can resume cleanup using the committed size.
Immutable and append-only files reject these mutations.

A sleeping volume gate admits concurrent file readers and one checkpoint
writer. Writers reserve their place in FIFO order and prevent later readers
from starving them. The gate covers hard-link aliases, which can have
distinct VFS wrappers for the same inode. Writable-profile file I/O and stat
reload the inode under that gate to observe committed size and extent changes.
Independent mounts and devices can
make progress. The caller copies user input before acquiring the gate and
validates user read output after releasing it. Commit uses fallibly allocated
block-sized buffers. Failure after starting a transaction makes subsequent
content and namespace access on the volume return EIO until reboot.

The native syscall reference and both language bindings describe the new
write behavior using the existing descriptor layouts and register convention.

## Namespace changes and orphan ownership

Native create and mkdir reserve an inode and publish a checksummed directory
record. Directories grow by ext4 block as needed. A per-volume namespace lock
serializes disk namespace writers before taking the affected VFS directory
locks. A separate checkpoint gate protects readers and disk consistency.
The VFS funds the new membership, directory indexes, and any returned location
before the journal becomes durable. Publication under the directory locks
updates the indexes and cookies with no further allocation.

Native fs_rename moves or replaces a file or directory within one writable
mount. It protects mount ancestors, rejects cycles and nonempty replacement
directories, and updates a moved directory's parent record and parent link
counts in the same journal transaction. Existing paths are detached from
their old names. Descriptors keep their inode, and historical cwd bindings
retain the VFS's detached-location behavior. The destination receives a new
cookie.

Dropping the last name places an inode on the ext4 legacy orphan chain.
An AVL registry tracks live VFS inode wrappers across hard-link aliases.
File I/O through a retained descriptor can still load and update an
unlinked inode. The last wrapper's retirement wakes a per-volume worker
without blocking on storage. The worker journals extent, inode, and
free-space reclamation. The recovery flag stays set while the chain is
nonempty, and boot walks the chain after replay, before mounting. [Ext4 inode layout](https://docs.kernel.org/filesystems/ext4/inodes.html)

The writable profile supports extent-based regular files and linear
directories. Last-link removal of an inode with external extended
attributes or legacy indirect blocks returns EOPNOTSUPP. Syscall 46 is
implemented on writable ext4. The M23 read-only selector retains its
existing semantics.

## Current qualification

- `python3 tools/qualify_m22_faults.py Writable BadLength Reorder` verifies
  guest DMA writes, flush, readback, read-only and invalid-range errors, and
  regression cases for invalid completion lengths and reordered completions.
- `cargo test -p gultall-core --lib jbd2` interrupts commit and replay after
  each simulated operation. It checks the home blocks and rejects a corrupt
  committed payload before any home write.
- `just qualify-m24` constructs an independent e2fsprogs
  transaction moving a name between two ext4 directories. An instrumented
  four-CPU guest flushes the first home block and halts. The harness kills
  QEMU and checks that the first change survived, the second is missing,
  and the log is still active. A production guest completes replay and
  reads the recovered name from Terminal. A guest syscall probe overwrites
  part of the file and sees the result through a hard-link alias. Two
  concurrent guest writers update different bytes in the same block through
  separate links, and the probe verifies both updates. On a separate copy the
  guest halts after the native write's journal start
  is durable and before it writes the home block. The old contents remain
  at the home location at the cut. The production guest then recovers
  the modification and reads it from Terminal. The test checks the empty
  journal, clean `e2fsck -fn`, and `Milestone 24` splash pixels.

The native probe also exercises tree splitting and collapse, truncate
reclamation and EOF zeroing, directory growth, native rename and replacement,
and removal with retained file and directory descriptors. Separate disposable
guests cut power before checkpointing a native rename and while retaining an
unlinked inode. The disk-full fixture checks ENOSPC with the file unchanged.
A staging allocation failure checks rollback and retry. An injected
checkpoint error blocks the cached namespace and leaves its committed rename
for reboot recovery.

The correction fixtures reject 512-byte writable geometry without changing
the image. They cut power after publishing the recovery flag and after
checkpointing but before clearing that flag. The guest probe exercises
renames from and into a historical cwd after a directory move. It injects
first-request DMA funding failure, then confirms the same mount still serves
reads, stat, and a successful retry.

No existing debt item was closed by these increments.
