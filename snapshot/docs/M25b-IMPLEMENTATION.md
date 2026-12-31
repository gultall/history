# M25b writable virtio-fs host-folder sharing

A disk-root boot accepts the optional Limine argument `host-share=TAG`. The
system builder supplies `gultall-host` by default. The boot code copies the
36-byte, zero-padded virtio-fs tag before reclaiming Limine memory. Exactly one
matching modern PCI device can be selected. A missing, ambiguous or failed optional
device leaves the native root available. A successful mount
covers `/mount/host`. If necessary, boot first creates the empty cover on
ext4. Booting again without the share exposes the ordinary ext4 cover if it
was created previously.

## Host authority and visibility

Gultall has a single filesystem access context at this milestone. The FUSE
client sends UID and GID 0, mapped by the host operator to the unprivileged
account that owns the exported directory. Use virtiofsd's namespace sandbox
and explicit UID/GID maps. The documented launcher drops the daemon's default
DAC override, DAC read/search and file-owner override capabilities. The
operator chooses the exported directory and its host permissions. All Gultall processes with ordinary filesystem rights
can use the export. Symlinks and special files are unavailable for lookup and
enumeration. Guest file and directory creation request host modes 0644 and
0755, respectively. The daemon handles permission and atomicity checks on native
host namespace changes. Host permissions and IDs do not establish Gultall
users or ACLs.

There is no guest data, entry or attribute cache. New opens and reads see host
changes completed before their corresponding host request. An open handle
retains its inode even after the host or guest moves or unlinks its name. The reported inode ID is the
daemon's node ID. It can change after the last guest lookup reference
retires.
getcwd compares the identity from each fresh lookup with the pinned cwd or
ancestor. A replacement of any kind detaches the saved binding. Ordinary
lookup still filters unsupported kinds. Concurrent host mutation can race this
check, directory iteration, or lookup across path components. An enumerating
open retains one host directory handle. Its
increasing guest cookies map to host offsets, are local to that open, and
are freed on last close. Reopening the directory starts a new iteration.

Host writes are sent as positional FUSE writes with guest writeback disabled.
A confirmed write prefix is visible to the host and survives QEMU restart.
The guest has no stable-media flush interface for this mount. A host requiring
power-loss durability must explicitly sync its files and directories.
When a submitted mutation loses its reply on session failure, the guest
reports EIO or the earlier confirmed prefix. Whether the unanswered
operation applied on the host is unknown. The failed mount remains covered
and produces EIO for later host I/O. Reboot with a live backend to establish
a new session.

The founder also approved that a submitted host-share create can leave an
entry after a valid daemon error reply. Both MKNOD and MKDIR can publish
an entry before acquiring the descriptor needed to return its FUSE inode.
Gultall preserves the mapped errno and keeps the session available after a
valid error reply. Call 27 installs no handle on this error. Guest-side
failures before submission leave the namespace unchanged. Gultall does not
retry submitted mutations or attempt to remove a name after a create error.
Concurrent host writers can replace that name. Native filesystem operations
retain their durability and error contracts.

M25b initially provided data files to existing native applications. M31b
added eager executable staging under the [spawn contract](SYSCALLS.md#call-38-explicit-process-spawning-m12a).
DAX, page caching, hot attachment, guest uid/gid support, and mounts below the
host share are outside this milestone.

## Ownership and I/O

Virtio-fs uses the existing modern PCI capability mapper and coherent QEMU
identity DMA profile. A per-export sleeping lock owns one transfer at a time
over the request and high-priority queues. Both queues and their two bounce
pages are allocated before enabling DMA. No user mapping is passed to the
device. Input is published with a release barrier and output consumed after
a used-index acquire. Reply lengths, IDs and descriptor ownership are checked
before the FUSE client interprets a message. The reply header and aligned
data buffer are described separately, including for full-size data reads.
Each RPC has a one-second
monotonic deadline. Between completion polls the caller parks on the
scheduler's funded timer. Cancellation can prevent submission, and a
submitted DMA chain is settled before the continuation unwinds. On failure,
the device is reset and bus mastering disabled. Pages whose reset was not
acknowledged are quarantined. The native block, VM, and namespace locks are
outside the transport wait.

Each successful remote lookup owns one daemon lookup reference. Its
allocation-free retirement token is funded before the lookup or create. A
boot-lifetime cleanup worker sends FUSE FORGET on the high-priority queue and
releases daemon directory handles. Each file I/O chunk opens and releases its
own daemon file handle against the pinned inode. Per-open directory offset
storage grows fallibly and is bounded by the life of the open. The per-open
stream lock spans staging, output validation and delivery. Cookie storage is
reserved before taking the resident VM guard and installed after both outputs
are copied. A failed delivery drops the reservation without advancing the
stream. Only host enumeration acquires this particular stream lock. The
local VFS prepares the inode, membership, location and userspace handle before
a create-exclusive request. No host wait holds the VFS topology lock. The
filesystem syscall path stages host-backed reads, attributes, enumeration
and cwd before taking the user's resident output guard.

Protocol references are [Virtio 1.3 filesystem device](https://docs.oasis-open.org/virtio/virtio/v1.3/csd01/virtio-v1.3-csd01.html)
and the [Linux FUSE wire definitions](https://github.com/torvalds/linux/blob/master/include/uapi/linux/fuse.h).
The [syscall reference](SYSCALLS.md#virtio-fs-behavior-m25b) defines native
outputs and error mappings.
