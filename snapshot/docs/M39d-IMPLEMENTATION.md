# M39d lazy executable paging

## Source and validation

Ordinary spawn and the boot loader resolve the executable once to a retained
VFS location. The backend capability is checked on that object with execute
authority. A successful RAM snapshot freezes the file length and retains one
radix root. Neither the VFS name nor the inode needs to survive. An explicit
backend refusal selects the existing private staging path. Other acquisition
errors abort launch.

Ramfs advertises the capability for files with a data frame covering every
file page. Sparse ramfs uses the same allocation-accounted eager staging as
before, which also bounds crash-digest work by physical image backing.
Native ext4 volumes with a journal runtime can also advertise a pinned
version. The existing tracked inode pins its storage and the executable
lease pins its size and extent tree. The mount runtime exists before a
remountable root publishes inodes, so the lease survives promotion to a
writable root. An ext4 image whose logical length exceeds its allocated
storage falls back to eager staging to bound deferred crash hashing.
Sources without a journal runtime and mutable virtio-fs use eager staging.
Virtio-fs retains its existing host-open transfer error contract. Identity
broker launches retain their accepted private witness and exact byte
comparison through admission. Protected service and installer sources are
native ext4 under their existing rules.

Ramfs snapshot acquisition and each native write unit linearize under the
inode data lock. Unchanged radix branches are shared. Writers make the path
unique before changing any frame. Shrink prepares the retained boundary
before trimming or clearing the tail, and reclaims detached branches outside
the content lock. Allocation failure leaves the original file contents and
length available. A multi-chunk write can still commit a prefix. Reference
retirement is iterative and allocation-free. The radix depth derives from
the 64-bit file offset.

Ext4 admits the executable lease inside a reader checkpoint and checks
write exclusion inside the writer checkpoint. The per-inode lease count is
keyed by on-disk inode number in the orphan registry, so retained opens and
other inode wrappers observe the same rule. Writes, append and truncate
return ETXTBSY while the lease is active. A writable open itself may still
succeed. Namespace operations retain their ordinary permissions and
commit rules. Rename can atomically replace the name, and the journaled
orphan registry retains the original inode and blocks when its final name
is removed. Last release wakes reclamation. Boot orphan recovery handles
interruption before the release.

Both loader modes use the same ELF scanner, load plan and page-fill code.
Bounds, reserved intervals, nonoverlap and W^X are checked before installing
regions. The static ranges remain fixed in the VM index. A private zeroed
frame receives only the bytes intersecting the page and the ELF file extent.
Memory beyond that extent and unaligned page fringes stay zero. There is no
shared writable view into file backing.

## Faults and retirement

The process address space owns the snapshot pins. The preemptible CPL3 fault
continuation takes the existing VM sleeping lock. Siblings serialize fills in
that address space and reuse an already published leaf. Other address spaces
remain independent. The same lock pins accepted static buffers through kernel
copies. Resident-only operations can populate ELF buffers to preserve their
prior usability and still require anonymous buffers to be resident. Thread
creation can validate a nonpresent executable thread entry against its fixed
region.

Ext4 page-ins take a per-address-space fill lock, check for an existing
translation under the VM lock, and retain the input version while reading
outside the VM lock. The completed frame is published only after
reacquiring the VM lock and checking access and translation state.
The fill lock coalesces repeat faults and permits independent address spaces
to page in concurrently. Resident syscall transactions hold a separate
removal fence across a disk fill, so earlier validations stay pinned while
the VM lock is temporarily released. The fence orders resident copies
against dynamic release, stack reclamation and surface sealing. Only
address spaces with disk-backed ELF regions use that fence.

A page-in needs a leaf frame and any missing intermediate tables. Allocation
failure rolls back the table path and retires the process with the existing
demand exhaustion completion. A protection violation retains the
architectural exception outcome. An unreadable executable page reports
vector 14 with the normal fault completion, and the kernel logs
`executable-io`. A syscall copy that cannot populate a static ELF buffer
uses the call's ordinary copy failure.

If termination wins while a user fault is paging in, the VM operation
unwinds before task retirement. Wait reports the selected terminal cause.
The page-fault handler emits a diagnostic and a crash record only when the
fault wins terminal-cause selection. [VM-004](../qualification/debt/VM-004.md)

Construction rollback and quiescent teardown release mappings and snapshot
pins. Crash reporting keeps the existing exact SHA-256 identity without
coupling full-image reads to process reclamation or completion. For a lazy
image, the fault producer attempts the crash queue lock once and enqueues
both the bounded value metadata and a snapshot pin into a fixed-capacity
pending-digest ring (8 slots) served by a dedicated boot-resident kernel
worker. Saturation, lock contention, or monotonic clock failure drops the
incoming event and increments the existing dropped count. Process teardown,
frame reclamation, and wait completion run immediately on the global reaper
without waiting for digest I/O. The digest worker hashes each pinned version
outside the queue lock, immediately drops the snapshot pin to release
ramfs storage or ext4 executable write exclusion independently of crashd
delivery, and transitions the event to ready (or discards it and increments
the dropped count on read or allocation failure).

The [native syscall reference](SYSCALLS.md#lazy-executable-pages-m39d) records
the observable policy. The C and Rust spawn, wait, and crash wrappers retain
the same register and descriptor layouts, clobbers, completion values, copy
errors and caller safety requirements.

## Qualification

Build a production image with `python3 tools/gultall.py build --system`.
Build a separate instrumented image with `GULTALL_M39D_PAGING_TESTS=1`. Run
`python3 tools/qualify_m39d.py SYSTEM ENROLLED OUTPUT --accel kvm` for the
production image and add `--inject` for the instrumented one. The test uses
native C callers through the installed desktop shell, plus kernel observations
of the isolated ELF segments and a real virtio-fs export. The injected case
fails a page-table allocation after the first intermediate table and leaf
frame were funded. It observes rollback and process retirement, then runs
another executable. The M10 kernel fixture also exercises allocation rollback
and quiescent reclamation.

Use `--ext4` to run the installed probe on writable ext4. It checks
ETXTBSY through an open obtained before launch, atomic rename replacement,
and write admission after the last mapping retires. The probe also exercises
two threads using one lazy ext4 page, a pipe read populating an untouched
lazy ext4 page (preserving failure atomicity and EOF), and a file read
writing to an untouched ELF buffer. The instrumented run observes a single
backing read for the contended page, exercises an unreadable disk page, and
delays a crash digest while verifying that victim and unrelated process
mappings retire and complete on the reaper independently before the exact
old-image crash digest persists. Use `--ext4 --orphan-recovery` to verify an
unnamed inode remains allocated while mapped and is reclaimed after a VM
power cut and reboot.

The historical disk-fixture root opts into eager staging in qualification
builds. Its zero-frame tests start already-constructed helper programs
while deliberately withholding frames, then attribute any failure to the
subsystem under test. The installed ext4 probe uses the production pager
and injects exhaustion at actual page-in.
