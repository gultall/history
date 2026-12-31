# M23 read-only on-disk filesystem design

**Status: Ready for implementation.**

The accepted base is
`36f349e46cebdc25f99564354da45e61a5837b88` (`milestone_22`). The governing
requirements are [M23](../milestones/23/23.md),
[FS-002](../qualification/debt/FS-002.md), the
[VFS contract](M9b-IMPLEMENTATION.md), and the
[M22 disk-read calling contract](M22-DESIGN.md#m23-disk-read-integration-dependency).

## Approved design decisions

M28a extends this profile with native ext4 symbolic links. The live resolution,
enumeration, and mutation contracts are in the [syscall reference](SYSCALLS.md#filesystem-calls-2736-m9c).

- Use ext4, the intended native format in [VISION](../VISION.md#filesystems-and-storage).
  Qualify the [M23 ext4 profile](#m23-ext4-profile) for regular files and directories, including
  nested extent trees, sparse and unwritten extents, and hard-linked regular
  files. Omit unsupported inode kinds from enumeration and return
  `EOPNOTSUPP` on direct lookup of their names. This keeps the existing
  directory-entry ABI and prevents a symlink or special file from acquiring
  regular-file or device semantics. [Ext4 on-disk format](https://docs.kernel.org/filesystems/ext4/index.html)
- Make mounting opt-in through a boot setting that selects the virtio-blk PCI
  function for this boot. Interpret the whole selected device as an ext4 volume
  and attach it at `/mount/disk`, a child of the existing ramfs mount. A missing
  setting leaves boot unchanged. Failure to find or validate the optional volume
  leaves `/mount/disk` unpublished and logs a bounded diagnostic. Keep ramfs
  as the system root. Partition discovery and public mount administration are
  outside this proposal.
- Report `EROFS` for mutation of the mounted filesystem, including write or
  truncate opens, and `EIO` for unreadable media or detected metadata corruption
  after mount. Preserve established handle checks, path and directory type errors,
  mount protection, allocation errors, and completed-prefix rules. The syscall
  descriptor layouts and register conventions stay the same. Update the living
  syscall reference and the C and Rust interfaces and error documentation as
  applicable. Disk directories and files use the existing VFS kind and location
  interfaces. Exposing additional inode kinds and persistent permissions requires
  a separate namespace and access-policy contract.

## M23 ext4 profile

The three superblock feature words must match these values exactly. A missing
or additional bit rejects the volume at mount, including a journal, journal
recovery, indexed directories, 64-bit descriptors or an explicit checksum seed.

| Superblock field | Required value | Features |
| --- | --- | --- |
| `s_feature_compat` | `0x00000000` | None |
| `s_feature_incompat` | `0x00000042` | `filetype`, `extent` |
| `s_feature_ro_compat` | `0x00000443` | `sparse_super`, `large_file`, `extra_isize`, `metadata_csum` |

Use Linux-format revision 1 inodes of 256 bytes, 32-byte group descriptors,
and filesystem blocks of 1024, 2048 or 4096 bytes. The filesystem block size
must be a multiple of the device logical block size. Probe the primary
superblock at byte 1024 using whole device blocks and extract its 1024 bytes
at the proper offset. Check that the declared volume fits the selected device.
Require a clean filesystem state with no recorded errors or outstanding orphan
cleanup. A failed mount check leaves `/mount/disk` absent.

Before publication, validate the primary superblock and the metadata needed to
open inode 2 as an extent-backed directory and read its ordinary directory
blocks. Validate descendants on demand. Regular files and directories use extent
trees, including the in-inode root and external index and leaf blocks. Holes
and unwritten extents in regular files read as zero-filled ranges. Initialized
extents deliver stored data up to EOF. A valid
legacy indirect mapping in a descendant yields `EOPNOTSUPP` on access.
An inode layout that contradicts the volume flags, such as an indexed directory
on this profile, is corrupt and yields `EIO`.

Verify the ext4 CRC32C for each metadata structure before using its contents.
The primary superblock checksum covers the bytes preceding its checksum field.
Use the UUID-derived seed for group descriptors, initialized allocation bitmaps,
inodes, external extent nodes and directory blocks as each is used. Compare the
stored low 16 bits for these 32-byte group descriptors and their bitmap checksums.
For an inode, check both halves when its extra fields contain the high half.
The inode checksum covers the inline extent root. Verify each external extent
tail and ordinary directory checksum tail with the owning inode number and
generation. A missing required tail or mismatch fails the operation. Discard a
failed private directory load in full. Healthy siblings remain accessible after
a descendant metadata failure. [Ext4 checksum definitions](https://docs.kernel.org/filesystems/ext4/checksums.html)
and [group descriptor layout](https://docs.kernel.org/filesystems/ext4/group_descr.html)

Create the base fixture in a fresh directory with e2fsprogs 1.47.4. Set
`block_bytes` to each supported value. The 64 MiB size is for the fixture.

```sh
block_bytes=1024
truncate -s 64M disk.img
mke2fs -q -t ext4 -b "$block_bytes" -I 256 \
  -O none,filetype,extent,sparse_super,large_file,extra_isize,metadata_csum \
  -E lazy_itable_init=0 disk.img
dumpe2fs -h disk.img
e2fsck -fn disk.img
```

## Implementation boundaries

When a boot setting selects a PCI function, record its activation outcome for
the mount continuation. Discovery completion establishes absence. For a discovered
function, keep the outcome pending until activation publishes an online device
reference or records failure, including preparation, worker allocation, attachment
and activation timeout. Retain the result so completion before waiter registration
is observable. A miss in the online-device registry cannot establish absence.

Let the scheduler start and the device workers run. A separate schedulable
continuation waits only for the selected function and mounts it once online,
leaving its device worker available to service mount reads. Publish normal init
after the mount succeeds or the optional attempt ends with a bounded diagnostic
and the ramfs desktop can proceed. With no selection, boot takes the existing
init path.

Have each backend supply its prepared root inode. Ramfs and devfs construct
their directory roots as today. Ext4 supplies the validated volume root
(inode 2). The VFS wraps that inode in the mount's synthetic root membership
and retains the covered location for path reconstruction and parent traversal.

For the optional boot mount, publish the new ramfs child and its covering mount
in one namespace transaction. Resolve the visible ramfs parent at `/mount`.
Privately prepare the `disk` directory, membership, both directory index links,
covered location, ext4 root membership, mount and topology link. Keep probing,
disk reads and allocation outside the namespace commit locks. Under the parent
directory lock and then the topology lock, recheck that the parent is attached
and visible, the name is available, and the instance can be mounted. Check
cookie capacity before commit. Once all checks succeed, claim the instance,
assign the cookie and link the membership and covering mount before releasing
either lock. The commit must be infallible after claiming the instance.

Lookup and enumeration can observe absence or the mounted ext4 root. Failure
releases the private objects and preserves the original namespace, including
any same-name entry that won a race. Independent devices and unrelated
namespace operations can progress while a read is pending.

The ext4 instance retains its selected device and validated geometry. Disk inodes
hold the instance and an immutable inode locator. For ext4, `fs_stat` reports
the VFS instance ID and the on-disk inode number widened to `u64`. Enumeration
reports that same inode number for each regular-file alias. Each hard link has
its own membership identity, name and parent-directory cookie. Loading aliases
in separate directories can allocate separate read-only wrappers for the same
locator. Their public identity is independent of allocation and load order.
This mapping needs no instance-owned inode cache and preserves the owning
references from mount to root and from inode to instance.
Allocate file and directory state as needed. Stage directory loading privately,
then publish a complete index under per-directory synchronization. Readers in
other directories do not wait on this publication. Failed loads expose no
partial contents and release private allocations. Disk metadata paths must
validate checked arithmetic, device and volume spans, record boundaries,
checksums, inode references and extent-tree progress before using decoded values.
Data reads use bounded logical-block scratch space and treat holes as zeroes.

Resolve FS-002 with a fallible ordered index per directory keyed by the exact
byte name and a second ordered index keyed by the existing cookie. The latter
selects the first still-attached entry strictly after a supplied cookie. For a
visible entry, insertion
prepares both index links before publishing membership. Removal unlinks both
under the existing directory transaction and preserves retained locations and
mount-visibility checks. Keep cookies monotonic and maintain allocation-free
removal and iterative retirement. Use the same membership index for loaded ext4
directories, with deterministic on-disk entry order for disk cookie assignment.
Select the index structures during implementation and document their lookup and
cookie-successor bounds, including sorted insertion. For balanced comparison
trees with `n` entries, a warm hit, miss or successor takes at most
`O(log(n + 1))` index comparisons, and a complete listing takes at most
`O(n log(n + 1))`. An alternative must justify its bounds against FS-002.

While staging an ext4 directory, retain each valid name of an unsupported inode
kind as a private entry in the name index only. Resolving that component returns
`EOPNOTSUPP`. A name absent from the completed index returns `ENOENT`. The
private entry has no VFS location, public kind or cookie. Enumeration proceeds
directly to the next visible membership in the cookie index. Validate the inode
reference and type before classifying the name. Corrupt metadata follows the
directory-load failure path. Allocation failure while recording a private entry
also discards the staged directory so a retry can rebuild the complete index.

For every disk-backed syscall path, separate blocking filesystem work from VM
guarded user copies. In `fs_read`, stage each chunk through the existing VFS and
block-device APIs. Revalidate the destination after the read and hold the VM
guard through delivery. Discard a failed block-read buffer. With a valid
destination, EOF before delivery returns zero. Before any delivery, a media
read failure returns `EIO` and a destination mapping fault returns `EFAULT`.
After delivery starts, a later error returns the exact contiguous byte count
already copied.

For disk-backed `fs_enumerate`, check descriptor, handle rights, output ranges
and overlap, then stage the complete name and 32-byte entry record, or the
end-of-directory result, in kernel memory. Release filesystem locks before
acquiring the final VM guard. Under that one guard, validate the full declared
name capacity and the entire entry-record interval for resident writable
memory before writing either output. Hold the guard through both copies.
A mapping fault returns `EFAULT` with neither output written. Insufficient
name capacity returns `ERANGE` with neither output written. At end of directory
validate both intervals under the same guard and return zero without writing.
Document this disk-backed ordering in the syscall reference during implementation.

Stage disk-backed `fs_stat` metadata before taking its delivery guard. For
process spawn, read the executable through the retained VFS location into a
private snapshot with the process VM guard released. Pass a complete snapshot
to the ELF loader. On a media read failure, discard the snapshot and return
`EIO` before publishing a child.

## Qualification

- Boot the normal QEMU image with a real fixture disk and use Terminal and the
  ordinary shell utilities to list, navigate and read both ramfs and ext4. Verify
  cross-mount `..`, path reconstruction, stable identities, sparse reads, EOF,
  and rejection of mutations. Reboot with no disk, the wrong device selected,
  and invalid or unsupported media. Verify preservation of the ramfs desktop.
- Place hard links to one regular file in two different ext4 directories. On
  fresh boots, open the aliases in opposite orders. Verify that each name appears
  in its own directory, both enumeration records match the inode returned by
  `fs_stat`, both handles report the same `(instance, inode)`, and both read
  the expected bytes. Place a FIFO between visible names in on-disk
  order. Resume `fs_enumerate` from the first name's cookie and verify that it
  returns the next visible name. Opening the FIFO must return `EOPNOTSUPP`
  and opening an absent neighbor must return `ENOENT`. From M28a, verify
  inode-resident and extent-backed symbolic links can be opened and appear
  in enumeration with the symbolic link kind.
- For populated fixtures, record the final feature words and clean state, then
  inspect the test file's extent tree independently with `debugfs`. Verify
  an external index and leaf, initialized data with known bytes, a hole and an
  unwritten extent. Compare guest reads across their boundaries and EOF to the
  expected bytes. Exercise each filesystem block size on 512-byte logical media
  and 4 KiB filesystem blocks on 4 KiB logical media. The same 1 KiB image on
  4 KiB logical media must leave the mount absent.
- Exercise rejection with independently inspected fixtures. An additional
  `dir_index` feature, a dirty volume, a volume requiring journal replay, a bad superblock checksum
  and a bad root directory checksum must each leave the mount absent. Preserve
  valid checksums in fixtures testing a feature or clean-state rule. With a bad
  checksum in the last block of a child directory, the first listing must return
  `EIO` without delivering an entry, retry must expose no partial index, and a
  sibling must remain readable. Corrupt an external file extent node separately
  and verify `EIO` on a first read that needs it.
- On one vCPU, hold the selected function before it becomes online. Observe that
  the mount continuation reaches its wait and init is still unpublished. Release
  activation and verify that the first userspace lookup reads a known disk file.
  Also complete activation before the continuation checks its outcome. Repeat
  with an absent selection, a selected worker allocation failure and an attachment
  failure. Each failure must reach the ramfs desktop with `/mount/disk` absent.
  Keep an unrelated disk's activation pending through init publication in both
  success and failure cases.
- Exercise the boot mount transaction from a qualification observer with access
  to the ramfs namespace before init. Pause after preparing the cover and
  before commit. Lookup of `/mount/disk` must return `ENOENT` and enumeration
  of `/mount` must omit `disk`. Inject failure at each private allocation,
  including mount and topology-link allocation, and check those outcomes again
  after boot continues. For a successful commit, compare the enumerated
  `disk` inode with `fs_stat` on the visible root, read a known root child,
  and verify that `chdir("..")` from the mounted root reaches `/mount`.
  Race lookup and enumeration with commit and check each completed operation
  against the two permitted observations.
- In a qualification guest, delay completion at the actual device queue during
  disk-backed `fs_read`. From a peer in the same process, change an unrelated
  mapping while the read is pending. Repeat with a destination unmap before the
  first delivery and after a confirmed first chunk. Verify `EFAULT` and the exact
  positive prefix respectively. With valid output, verify zero at EOF and
  `EIO` on failure of the first data read. Exercise cancellation, malformed
  metadata and fallible allocations without exposing stale bytes or partial
  namespace changes.
- Open a cold ext4 child directory and call `fs_enumerate` with an ordinary
  entry pending and its two outputs on separate mapped pages. Hold the device
  completion during directory loading. From a peer in the same process, unmap
  only the entry-record page before releasing completion. Require `EFAULT` and
  an untouched sentinel in the name buffer. Restore the mapping and retry the
  same cookie. Require the expected complete name, inode, kind and next cookie.
  At end of directory, verify zero and untouched sentinels with valid outputs,
  then `EFAULT` with either destination unmapped.
- Spawn a known ELF from the fixture through the ordinary process syscall and
  verify its expected exit status. Repeat with a device error on a later read
  of the executable after an earlier snapshot chunk succeeded. Require `EIO`
  and verify that the guest publishes no child for the failed call.
- Drive the same lookup and listing workload through ordinary guest filesystem
  calls on ramfs and ext4 at successive doublings of directory population.
  Use fixed-length names, including a run inserted in sorted order. Count key
  comparisons or node visits in the target directory's name and cookie indexes.
  For the first access to each cold ext4 directory, report entries decoded,
  disk blocks read and index construction work separately. Start the warm
  measurements after publication, using the same loaded directory.
- Report warm hit and miss costs across the key range, maximum work for one
  cookie successor, and total work to enumerate through EOF. Verify the returned
  names and counts. Compare growth with the documented bounds on both backends,
  including the sorted run. This measures index work independently of device
  latency, syscall overhead and Terminal rendering.
- Inject allocation failure preparing the second link for a visible entry.
  On ramfs, failed creation must leave the name absent from lookup and listing.
  On ext4, a failed cold load must return `ENOMEM` and discard the private
  index. After retry, lookup and enumeration must agree and each expected
  name must appear once. Retest cookie continuation across concurrent insert
  and remove, retained detached locations, mount visibility and cleanup.
  Independent review owns closing FS-002.
- Verify the configured Milestone 23 label in the packaged splash image.
