# M29b filesystem inspection and repair

Boot the shared Gultall image from USB. Run `df PATH` to resolve a path through
the current namespace and identify the mount, native ext4 volume and parent
disk. Ext4 totals use filesystem block capacity and checkpointed free blocks.
Totals include filesystem metadata and ext4-reserved space. Ramfs, devfs and
virtio-fs report mount identity but have no capacity counters in this ABI.
Reporting on input device paths uses a location-only METADATA handle. It
creates no input queue and carries no rights to read or control the device.

Run `du PATH` for allocated bytes per directory. Ext4 includes the inode's extent
metadata and unwritten allocations. Ramfs counts data pages. Each hard-linked
inode is counted once per operand. A bare final symbolic link is measured as
a link. A trailing separator follows the final link and requires a directory.
The command prints encountered mount boundaries.
Usage describes a live walk, so concurrent namespace or allocation changes can
affect the result. Both commands default to the current directory.

## Offline maintenance

After identifying the device with `disk list`, select an unmounted Linux GPT
partition. In the examples below `/dev/nvme0p1` is a disposable partition.

```text
fsck check /dev/nvme0p1
fsck repair /dev/nvme0p1
fsck check /dev/nvme0p1
```

Check does no writes, flushes or mount publication. It verifies the native
journaled 4 KiB ext4 profile on a 512-byte logical-sector device. It checks the
primary superblock and journal bootstrap, group geometry, allocation bitmaps
and counts, the group descriptor's unused inode-table suffix, inode
checksums, complete extent trees, overlapping or unowned
allocations, directory checksums and unique names, reference counts and
connectivity. The checker reports the first blocking phase and group or inode
when available. Ordinary file contents have no on-disk checksum. Unsupported
features and external xattr blocks prevent a clean verdict. The command does
not synchronize external access to the media or enforce a new mount policy.

Repair displays the pinned device and its LBA range and defaults to No. A
Yes permits native interrupted-write recovery through validated replay,
restoration of a recognized torn primary superblock and completion of any
native orphan work. Replay validates the entire supported transaction before
using its home addresses. An unpublished update is discarded by the existing
protocol. The command reports completed recovery actions and audits the
resulting metadata. It does not reconstruct arbitrary metadata or clear
undetermined damage. A write or flush failure can leave replay or cleanup
pending, so check again before mounting.

When the directory tree cannot be trusted, locate a readable allocated
regular inode and extract it to a new path on another mounted writable ext4
volume.

```text
fsck recoverable /dev/nvme0p1
fsck recover /dev/nvme0p1 INODE /data/recovered-file
```

The list reports inode numbers and logical sizes. A damaged directory may
no longer reliably identify a filename or parent. Recoverable candidates have
valid inode and extent metadata and readable initialized blocks in their
logical range. Candidates can still contain old or damaged bytes. Copy checks
the current inode again, reads the source under the administration gate and
retains the exact destination handle throughout. It preserves sparse and
unwritten ranges as holes. Existing destination paths are refused. An I/O
failure or exhausted destination can leave a partial newly created file.
Neither candidate enumeration nor extraction modifies the source or repairs
unresolved damage.

## Ownership and resource bounds

Storage reporting starts from a handle that pins the VFS mount. Ext4 free
space is read under its volume checkpoint. The checkpoint is released before
device-name resolution takes the corresponding disk gate. No process VM
guard is held during storage I/O.

Offline work holds the existing per-disk administration gate, checks the
partition generation and mount state, and retains the verified GPT span.
Mount, format, rescan and power preflight use that same gate. Offline
operations on different disks can proceed concurrently. Recovery writes to the
destination through ordinary checkpointed ext4 I/O, without taking its disk
administration gate. No temporary mount or orphan worker is published.
Audit scratch scales with one filesystem group bitmap block and the native
extent-depth limit. Fallible AVL indexes scale with observed inode, extent
and directory-entry counts. A validation or allocation failure releases these
private indexes without changing the source. Explicit repair can commit
durable changes before the subsequent audit runs out of resources.

Run `just qualify-m29b --output build/qualification/m29b` after
`just build-system`. The observer uses disposable disk images for the full,
interrupted and unrepaired cases, including contradictory inode-table
suffixes. It checks exact recovered bytes, operand resolution and devfs
reporting. To include the syscall probe, build a second system image with
`GULTALL_M29B_TESTS=1` and pass its path with `--probe-image`. The probe checks
descriptor errors and denied input operations on location-only handles. For a
physical run, flash the same build to an approved disposable USB device and
use only the verified scratch partitions. Record image SHA-256, device
identity and partition GUID, the splash, the command transcript, and the
recovered byte comparison. [Syscall contracts](SYSCALLS.md#filesystem-storage-reporting-50-m29b)
