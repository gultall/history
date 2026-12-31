# M11a: VFS device nodes and ioctl

Local implementation on `milestone_11a_dev`, from accepted M10
`e1c8ecac894c093abf0852831b0e5fcd302acb4d`. The founder approved sections 3.1–3.5
of [the staged design](M11-DESIGN.md), including pending transaction refinements,
for implementation on 2026-11-12. Independent milestone acceptance is pending.

## Namespace and backend boundary

`node.rs` now holds the common instance/inode and prepared directory interfaces
previously inside ramfs. An explicit instance backend distinguishes ramfs from
the device filesystem; inode storage distinguishes directories, ramfs pages and
retained device objects. Ramfs retains its sparse page radix and file semantics.
The boot namespace mounts a separate device instance at `/devices`; lookup,
mount traversal, parent navigation, cookies, metadata and directory enumeration
all use the existing VFS. No pathname dispatch recognizes device strings.

`Namespace::register` prepares the inode, membership, name, location and index
link before publishing into a device directory. Failure releases private backing;
identities may be consumed but never reused. Registration populations are limited
by resources and checked identity space. Userspace create/mkdir/remove cannot
mutate a device backend. Metadata/enumeration report kind 3 and byte size zero.
`Place::snapshot` rejects device storage with Unsupported, without entering a
stream read, so the ordinary executable loader cannot block on a device.

`unregister` pins the exact device before namespace mutation, detaches membership
under the directory/topology protocol, then disconnects the retained object.
No fallible step follows detach. Name disappearance and device disconnect have
separate ordering points: a previously resolved open can be admitted before the
terminal device transition; the removal call returns only after that transition
and waiter notification. Re-registering a name constructs a different object.
Neither an old location nor an old handle resolves the replacement by name.

## Opens, authority and allocation

The existing type-6 handle Object owns `OpenFile`: a retained location plus optional
device stream reference. Device state has separate fallible slab backing, so the
shared Object stays compact for regular files, IPC and synchronization resources.
Stream/device owning edges use the existing iterative reference retirement worklist.
Regular/directory opens retain their previous behavior. An
independent device open allocates a fresh funded queue. Sharing the Object shares
its exact open instance, including consumption ownership and unread records.
Rights belong to each handle and are checked on every syscall. Devices support
READ=1, WRITE=2, METADATA=8 and CONTROL=32; directories support ENUMERATE/METADATA;
regular files retain READ/WRITE/METADATA/TRUNCATE. The development access context
remains permissive; this milestone introduces no input-isolation claim.

Open reserves fallible handle backing/identity and Object storage before namespace
publication. Regular create-exclusive uses an explicitly infallible open-description
construction after VFS publication. Device opens prepare queue backing before
checking connected state; failure drops it without a handle. Open admission is
ordered by the device condition: a concurrent removal after admission can yield
a successfully opened, already-disconnected handle. Existing table lookup pins the
Object before releasing the process lock. A racing close removes future lookup
authority while pinned calls finish; last close does not cancel a pinned call.
Process retirement waits for all continuations to unwind before reclaiming them.

There is no new allocator, global execution lock or device/open population cap.
The first backend is the qualification loopback; M11b can extend the device/open
operation dispatch without changing VFS traversal or the filesystem handle ABI.
The mock constructor and registration callers are qualification-only. Normal
images mount an empty `/devices` and contain no mock node or keyboard driver.

## Stream transactions and synchronization

The loopback uses 64 funded 16-byte records per open. This is a buffering policy,
not an object-population limit. Ring storage comes from the existing fallible slab
allocator. POST rejects full capacity without changing its monotonic per-open
sequence. Reserved unread records count against capacity, preventing producers
from overwriting them; committed slots become available to producers immediately.

One short condition per device orders connectivity, queue state and transaction
admission across its opens. Queues remain independent; only their brief condition
updates serialize. Unrelated devices share no execution lock. The device wait list
can wake readers of other opens, which recheck their own conditions. It uses the
existing intrinsic thread links and Parking/Blocked/Woken handshake. No allocation,
VM ownership, user copy or sleep occurs under the condition. Bounded record staging
is copied from the head under the condition and then delivered outside it.

A read waits until data or a terminal condition exists and its open has no active
consumer. Reservation sets active-consumer ownership and captures the initial
bounded prefix length. It retains ownership through per-record VM acquisition,
validation, output copy and commit, including intervals without any lock. Other
readers cannot skip to a later prefix. A zero-length read validates authority and
offset and returns zero without testing connectivity or accessing the buffer.
Positive lengths must be multiples of the record size; stream offsets must be zero.
Writes and truncation are unsupported.

Output is resident-only. For each complete record, the read acquires the existing
sleeping VM guard, validates all its writable pages and holds that guard through
copy and the commit decision. An unmap before acquisition produces EFAULT without
consumption; an unmap while the guard is held waits. No public protection-change
operation exists yet; the same VM guard governs any mapping mutation. It does not
exclude userspace writes to its own bytes. A later record fault returns the already
committed whole-record prefix. Unreturned output bytes must be ignored.

Lock order is VM ownership -> device condition -> task park interlock at commit.
A device condition is endpoint-class synchronization in the existing lock-order
checker: it allows VM -> condition, rejects condition -> VM and nested object
conditions. Open/namespace setup can take existing directory/inode sleeping locks
but drops them before device user access. A wait registers under the condition,
drops it and parks without VM ownership. POST, removal and query do not depend on
active-consumer ownership. GET_INFO snapshots metadata and does not advance a
cursor, so it need not wait for the consumer transaction.

Cancellation is checked before each copy and commit; the existing task grant
interlock orders the consumption commit against thread cancellation. A committed
record remains consumed. Allocation-free RAII finalization clears active ownership,
preserves the uncommitted suffix at the connected queue head and wakes waiters.
A returning zero-progress cancelled call reports ECANCELED; a partial call reports
its committed byte count. Process termination may suppress that userspace return,
but cannot discard the continuation before finalization.

Disconnect uses the same condition as reservation admission. A preexisting
reservation may finish its captured prefix after disconnect; there is no further
reservation to fill that call. Unreserved data becomes logically inaccessible at
the terminal transition. Active backing is neither freed nor overwritten; its
uncommitted suffix is discarded at finalization. An inactive disconnected queue's
inaccessible backing remains owned until its open is released. New nonempty reads
and posts fail ENODEV even before deferred wakeup reaches their waiter. Removal
pops/wakes one waiter per short critical section and publishes after unlocking;
it never waits for a copying consumer or VM ownership. Commit, rollback, wakeup,
close and retirement allocate nothing, including at zero free frames.

## ABI and qualification

Call 37 uses RDI=handle, RSI=op and RDX=the single argument. The operation determines
argument meaning; unknown operations never dereference it. Mock POST (1) takes a
scalar and requires WRITE|CONTROL. GET_INFO (2) requires METADATA, copies its fixed
16-byte size/version input header, validates its complete 40-byte resident writable
output and writes a private connectivity snapshot. The remaining fields are
output-only. There is no global inference of pointer arguments or untrusted-size
allocation. See [the living syscall reference](SYSCALLS.md#device-files-and-ioctl-call-37-m11a)
for every layout, register, error and partial-result contract. Both C and Rust
libraries are updated together. Existing wrappers for calls 27–36 keep their
layouts and signatures; shared constants now include CONTROL and device kind.
No command interface or ELF command metadata exists for these qualification probes.

`just qualify-m11a` builds the opt-in `device-tests-only` image and runs actual
VFS-loaded C/Rust callers on one/four CPUs at 128 MiB. Its logs, commands, hashes,
source state and results live under `build/m11a`. The full qualification driver
also runs these tests before inherited suites, and its host validator requires
the new evidence. The focused image skips unrelated suites; it is not a normal
boot image. `--no-build` requires the appropriate already-built qualification image.

Coverage includes namespace discovery, device metadata and loader rejection,
independent opens, real blocked-thread wakeup by another thread's POST, rights,
wrong/stale handles, bad headers/versions/pointers, unsupported calls, length and
offset rules, full-queue behavior, resident-only output, partial records, concurrent
read ordering, producer progress during reservations, pinned close, faults before
VM acquisition and unmap exclusion while copying. Qualification supplies reduced
rights to the same Object through existing internal handle installation; this
checks shared-open rights/lifetime without introducing M12a's public spawn API.

Timing hooks pause after reservation, while mappings are pinned, after copying,
after a committed record and immediately before transaction finalization. Tests
remove and cancel at each boundary, repeat with output
faults, and check connectivity before delayed removal wakeup. Shared-open process
cancellation covers blocked/no-reservation and zero/positive committed prefixes,
including removal before cancellation, with actual zero free frames. All six
registration preparation failure sites and every open preparation site are
injected, including a fully prepared open rejected by racing
removal; guest frame and slab counts return exactly to baseline. Hooks control
timing, resource exhaustion and production unregister; all records originate in
userspace POST, all outputs use production read/ioctl, and the host only observes.

No M11a physical criterion is claimed: M11a–M14 qualification is QEMU-only, with
physical integration at M15. ELF-001, FS-001, FS-002, HANDLE-001 and ALLOC-002 retain
their later deadlines; no earlier scaling/memory-pressure trigger was observed.
Previously resolved debt remains resolved; PAYLOAD-001's ongoing ABI-maintenance
obligation is fulfilled here. No debt closure or milestone acceptance is asserted.
