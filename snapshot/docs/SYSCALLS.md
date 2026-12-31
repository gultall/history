# Gultall native syscall reference

**Current console contracts:** [Graphical ANSI presentation](M19c-IMPLEMENTATION.md) and [hosted consoles](#m19b-hosted-consoles) extend the capability model. The [M15e console and input capability extensions](#m15e-console-and-input-capability-extensions) supersede the historical ambient-console and permissive input-open contracts below.

Living contract as of M12a (implementation pending independent review). Update this file and both
`payloads/lib/gultall.h` and `payloads/lib/gultall.rs` with every production ABI change.
Sources of truth: `kernel/src/task.rs::syscall_dispatch`, `threads.rs::syscall`,
`ipc.rs::syscall`, `filesystem.rs::syscall`, `device.rs::ioctl` and `memory.rs::vm_call`, with validation in `core/src/vm.rs`.

## Machine convention and safety

x86-64 little endian, `syscall` instruction. RAX holds the u64 call number;
RDI, RSI, RDX, R10, R8, R9 hold u64 arguments in that order. Unlisted arguments are ignored.
RAX returns an i64: nonnegative success or a negative error value, except call 40
which returns a full unsigned u64 timestamp. There is no
thread-local errno. RCX and R11 are destroyed; other general registers and
x87/SIMD state are preserved. Treat flags and arbitrary memory as clobbered;
wrappers deliberately provide a compiler memory barrier. Mutex acquisition and
release, including semaphore acquire/release, provide acquire/release ordering. A syscall alone is not a substitute
for synchronization of shared application data.

Addresses and handles are u64, lengths are byte counts. User pointer ranges must
be readable when copied; the kernel copies descriptors rather than retaining
pointers. The caller must synchronize concurrent descriptor/buffer mutation.
Rust wrappers are unsafe: uphold pointer validity, initialization, aliasing and
thread-safety; never release or remap memory backing live Rust references, code,
stacks or another thread's accesses. Descriptor entry points must implement the
machine entry convention below. Raw results must be checked before use as an
address or handle. Low-level wrappers do not allocate or translate errors. The explicit environment
runtimes described below allocate through native eager VM calls.

Invalid return RIP/RSP, process cancellation or a userspace fault can terminate
the process instead of returning any result. A cancellation error computed inside
a syscall may therefore never reach userspace. Demand faults can terminate the
process on backing exhaustion; call 5 does not promise committed backing.

## Terminal output (M15a)

Call 0's framebuffer sink interprets the [documented ANSI subset](M15a-IMPLEMENTATION.md#byte-stream-subset).
Parser/style/cursor state belongs to the shared terminal, persists across calls
and process exit, and supports sequences split at any write boundary. Writers
must coordinate to prevent byte interleaving; syscall writes are not atomic
messages. Restore SGR/visibility explicitly; CAN (0x18) cancels incomplete input.
Serial receives original bytes, retaining destructive-Backspace encoding.
Native call 44 still clears black/homes, preserving ANSI parser/style/visibility.
All call-0 and call-44 registers, limits, pointer safety, errors, return counts
and clobbers below remain unchanged. Both language wrappers remain allocation-free.

## Error vocabulary

These conventional symbolic names label the actual numeric kernel returns:

| Name | RAX | Meaning |
| --- | ---: | --- |
| EPERM | -1 | Unlock attempted by a nonowner |
| ENOENT | -2 | Missing pathname component or target |
| EIO | -5 | Disk-backed filesystem I/O failure or detected metadata corruption |
| ENOEXEC | -8 | Malformed executable, malformed shebang, or script used as a shebang interpreter |
| EBADF | -9 | Unknown, closed, stale or wrong-type handle |
| ENOMEM | -12 | Memory, metadata, address placement or identity space exhausted |
| EACCES | -13 | Handle lacks required right |
| EFAULT | -14 | User copy failed (invalid/unreadable range or demand backing failure) |
| EBUSY | -16 | Try-lock sees another owner, or directory removal protects a mount |
| EEXIST | -17 | Target or exact VM placement interval already exists |
| ENODEV | -19 | Device disconnected |
| ENOTDIR | -20 | Non-directory pathname component |
| EISDIR | -21 | Directory supplied where a regular file is required |
| EINVAL | -22 | Malformed request or invalid operation |
| ENOTTY | -25 | Unsupported ioctl operation/backend |
| ETXTBSY | -26 | Conflicting mutation on an active lazy executable backing |
| ESPIPE | -29 | Nonzero offset on a nonseekable device |
| EROFS | -30 | Mutation of a read-only mounted filesystem |
| EPIPE | -32 | Byte pipe lost its readers or IPC endpoint lost receive authority |
| ERANGE | -34 | Caller-supplied output buffer is too small |
| EDEADLK | -35 | Self-join or recursive acquisition |
| ENAMETOOLONG | -36 | Pathname or component exceeds supported length |
| ENOSYS | -38 | Unknown production call number |
| ELOOP | -40 | Path lookup exceeds the symbolic link follow limit, or queued endpoint attachments would create a retention cycle |
| EOVERFLOW | -75 | Semaphore maximum, filesystem arithmetic or identity exhaustion |
| EOPNOTSUPP | -95 | Unsupported flags, versions or delegated object types |
| ETIMEDOUT | -110 | process_wait finite deadline expired without an observed completion |
| ESTALE | -116 | Retained filesystem or protected-binding witness invalidated before commit |
| ECANCELED | -125 | Process terminating during acquisition/join |
| EOWNERDEAD | -130 | Mutex terminally abandoned by exiting owner |

## Calls 0–5: console, process, virtual memory

Every returning output is in RAX; none of these calls writes an output descriptor.
The error lists below are exhaustive for syscall returns (see termination above).

| Number / name | Inputs (register: type, meaning) | Success / purpose | Errors and conditions |
| --- | --- | --- | --- |
| 0 console_write | RDI: u64 buffer address; RSI: u64 requested bytes | Number of bytes written, 0..min(requested,256), through standard output | The stdout errors of [call 52](#call-52-standard-stream-io), using the clamped count |
| 1 exit | RDI: u64; low 32 bits are normal process status | Does not return; terminates the entire process and requests sibling cancellation | Cannot return an error |
| 2 reserve | RDI: u64 length | Base address of a new unpopulated first-fit anonymous reservation | EINVAL: zero/non-page-multiple length or VM lock cancellation; ENOMEM: no suitable virtual interval or metadata memory |
| 3 allocate | RDI: u64 base (0 for fresh placement); RSI: u64 length; RDX: u64 permission bits | Base of fully committed zeroed anonymous region; existing reservation must match exactly | EINVAL: invalid interval/permissions, missing or non-reserved/non-dynamic region, VM lock cancellation; ENOMEM: virtual placement, metadata, page-table or data backing exhaustion |
| 4 release | RDI: u64 base; RSI: u64 length | 0 after removing the exact dynamic region and releasing its ownership or shared mapping pin | EINVAL: invalid interval, missing/non-dynamic region (including managed thread stacks), VM lock cancellation; no ENOMEM: release needs no allocation |
| 5 allocate_demand | RDI: u64 base (0 for fresh placement); RSI: u64 length; RDX: u64 permission bits | Base of zero-fill-on-first-access anonymous region, no physical commitment | EINVAL: same request validation as allocate; ENOMEM: placement or metadata exhaustion |

VM pages are 4096 bytes. Positive lengths and nonzero bases are page aligned;
intervals must fit `[4096,0x600000000000)` without overflow. Permissions accept
exactly R=1, RW=3 or RX=5 (W=2, X=4). No W+X. Existing allocations require an
exact unpopulated dynamic reservation. Release takes an exact dynamic interval,
including untouched reservations, demand regions, and shared surface mappings.
Initial image and stack mappings are outside this operation. Surface backing
survives through every other grant or mapping pin. [Call 56](#call-56-shared-desktop-surface-backing)
Eager allocation failure rolls back newly acquired backing; a fresh
failed allocation removes its reservation, while a supplied reservation survives.

<a id="calls-60-and-61--private-mappings"></a>

## Calls 60 and 61 — memory mappings

| Call | RDI | RSI | RDX | R10 | R8 | R9 | Signed RAX on success |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 60 mmap | Page-aligned hint, exact address or zero | Byte length | Protection bits | Mapping flags | Open VFS handle or `UINT64_MAX` for anonymous | Page-aligned file byte offset or zero | Base address |
| 61 munmap | Page-aligned user base | Byte length | | | | | Zero |

Both calls take register arguments only and use the standard RCX/R11, flags and
memory clobbers. They round a positive length up to 4096 bytes. Protection
values are NONE=0, READ=1, READ|WRITE=3 and READ|EXECUTE=5. Specify exactly
one of SHARED=1 and PRIVATE=2.
ANONYMOUS=0x20 selects private demand-populated zero backing and requires
`UINT64_MAX` in R8 and offset zero. Private file mappings require READ or
NONE and a valid VFS handle. A nonzero aligned address without a fixed
flag is a hint whose rounded interval `[addr, addr + rounded_length)` must
still fit canonical user space `[4096, 0x600000000000)` without overflow
(`EINVAL`, -22). `FIXED_NOREPLACE=0x100000` requires a nonzero aligned free
span and returns `EEXIST` (-17) on collision. Invalid combinations, alignment or
zero length return `EINVAL` (-22). Rounding or file-offset overflow returns
`EOVERFLOW` (-75). Destructive `FIXED`, anonymous `SHARED`, other shared
protections, and otherwise valid private file requests for `READ|WRITE` or
`READ|EXEC` return `EOPNOTSUPP` (-95).

Handle lookup returns EBADF for a stale, invalid or wrong-type handle, EISDIR
for a VFS directory, or EACCES for missing READ or disallowed use in the
current login context. Current VFS read admission runs against the retained
object and acquired home binding. It propagates VFS errors such as EACCES,
EIO or ENOMEM. Unsupported objects and backends return EOPNOTSUPP after read
admission. Native extent-based ext4 and regular ramfs files participate.
Virtio-fs, generated files, devices and streams decline. Placement or metadata
exhaustion returns ENOMEM. Cancellation before publication can return ECANCELED.
A failed mmap leaves no mapping or retained source.

For `MAP_SHARED`, use `PROT_READ|PROT_WRITE` on a writable native extent-based
ext4 regular file. The handle and current VFS policy must allow both read
and write. Read-only volumes return EROFS (-30) when backend admission is
reached. Immutable or append-only ext4 files return EOPNOTSUPP. The range may
extend past EOF or cover an empty file. Admission does not extend the file.
Backends without coherent writable pages return EOPNOTSUPP (-95). An
active executable inode lease returns ETXTBSY (-26). Executable admission
also returns ETXTBSY while a writable mapping or its resident cache pages
awaiting final writeback exist. `mprotect` may select NONE, READ or READ|WRITE
on a shared mapping. It cannot grant execution.

Shared mappings pin their file and mount and retain the admitted authority
after handle close, unlink or an ACL change. Shared mappings and ordinary
buffered reads and writes observe the same cached bytes. Coordinate concurrent
access when ordering or an atomic multi-byte update matters. A partial EOF
page is initially zero beyond EOF. Stores in its tail never extend the file
and the tail is omitted from writeback. Truncate, allocation, append and
positioned writes may change size during admission. Shrink revokes affected
translations. Access to a whole page beyond current EOF terminates the
process with vector 14 (file-mapping-eof), including after a previous
successful access. Growth exposes zeros except where written and the same
mapping can fault pages back in. Under pressure a fill can require eviction
and synchronous writeback. I/O and allocation failures can fault the user.
Use call 74 for explicit durability.

A private mapping pins the inode, mount and admitted read authority. Closing the
handle, replacing or unlinking the pathname, or changing the ACL leaves that
grant usable. Fresh mappings check current authority. The file cursor is
unaffected. Each page captures the bytes returned by one positioned read on
first access. Later writes and truncations affect pages still awaiting their
first fill. Sparse holes and the tail of a short final page supply zeros.
The rounded last page can expose bytes beyond the requested logical length.
Callers must coordinate mapped reads with unmap and keep their accesses within
the logical range. No physical residency is promised by mmap.

A first user read wholly beyond the current EOF or unable to read the backing
terminates the process with the normal vector 14 completion. The fault log
distinguishes file EOF and file I/O. Page funding exhaustion uses the demand
exhaustion completion. Writes to private file pages and instruction fetches
from file-data mappings fault without reading file backing.

Demand-capable syscall input copies can populate a mapped page. These include
pipe input (call 30 through a pipe and call 52 standard output bound to a pipe),
ordinary file writes, console writes and the descriptor readers using
`Space::copy_user`. Copy faults use the calling operation's copy-error and
partial-transfer rules. For a pipe write, EOF and I/O return EFAULT and
page or table exhaustion returns ENOMEM, with no queue change for the failed
transfer. Resident-only inputs (including IPC paths that use `Resident::read`)
can read a file-data page after it is resident. An absent file-data page for
these inputs returns the normal copy error. Private file pages cannot be
used as syscall output buffers. A pipe read with queued bytes rejects a
private page with EFAULT without consuming the bytes. A resident shared
page with write permission can serve as a writable buffer. Lazy ELF input
and output follow their existing rules.

Munmap checks length and rounding first, then requires a page-aligned, valid
user interval. EINVAL covers zero length, invalid range or overlap with any
ineligible VM region. Rounded length overflow is EOVERFLOW. Holes are allowed.
Unmap can trim, split or remove file and anonymous call-60 mappings
in the same interval. It also accepts one exact runtime image reservation
created by call 70, including its holes,
keeping surviving pages at the same addresses and file offsets. Split
metadata exhaustion returns ENOMEM, and cancellation before removal can
return ECANCELED. Failure leaves mappings and translations intact. Successful
unmap synchronizes TLB invalidation before frame reuse. An in-flight hardware
fill can retain the backing pin after unmap and will retry against the current
mapping. An active syscall buffer transaction can delay unmap. Call 4
continues to release its existing region types.

## Calls 69 and 70 — protection changes and DSO admission

**Call 69** takes base in RDI, positive byte length in RSI, protection in RDX,
and flags in R10. It rounds length up to pages and returns zero on success.
Flag zero changes current protection within existing maximum permissions.
`SEAL_RELRO=1` requires protection READ and the exact validated RELRO range of
one image. It irreversibly reduces the current and maximum protection to READ
for that admission. A later READ or NONE request is allowed. A write or execute
grant above the region ceiling (including write on image text, write/execute on
sealed RELRO, or write/execute on private file mappings) returns `EACCES` (-13).
`EINVAL` (-22) covers zero length, unaligned or out-of-range user intervals,
unknown flags or `SEAL_RELRO` without `PROT_READ`, `SEAL_RELRO` mismatching one
image's exact RELRO range, ineligible region kinds, mixed image/non-image
intervals, and partial native call-3/call-5 regions. Length rounding overflow
returns `EOVERFLOW` (-75). Invalid or unfunded transitions leave the previous
mappings intact. Any unmapped page in the rounded interval or exhausted
split/detached-page/page-table funding returns `ENOMEM` (-12). Cancellation
before commit returns `ECANCELED` (-125). On success all required SMP invalidations have
completed. The caller must synchronize code/data use with protection changes.
Protection does not split native call-3 and call-5 regions, which must be
changed as exact whole regions and released through call 4. See the
[region eligibility table](M46a-DESIGN.md#region-eligibility-backing-and-accounting).

**Call 70** takes a counted VFS path in RDI/RSI, aligned address hint in RDX,
placement in R10 (0 for hint, 1 for exact), result address in R8 and zero in
R9. It returns zero on success. The result is 104 bytes with these u64 fields.

| Offset | Field |
| --- | --- |
| 0 | Size, input 104 |
| 8 | Version, input 1 |
| 16 | Reservation base |
| 24 | Reservation byte count |
| 32 | Load bias |
| 40 | Biased program-header table address |
| 48 | Program-header count |
| 56 | Program-header entry size |
| 64 | Filesystem instance identity |
| 72 | Inode identity |
| 80 | Resolved absolute pathname output address |
| 88 | Resolved pathname buffer capacity in bytes |
| 96 | Resolved pathname length excluding NUL, input zero |

The path and result input fields must be readable. The result and pathname
must be exclusively writable through the syscall and may not overlap each
other or the admitted reservation. The kernel prepares their backing before
the final placement transaction. It rechecks residency and permission before
publication. On failure, both outputs retain their bytes and no image
reservation is published. Output prefaulting can still populate writable
pages in existing mappings.

| Error | RAX | Condition |
| --- | ---: | --- |
| EINVAL | -22 | Empty path, unaligned result address, unsupported placement value, nonzero R9, bad result size/version or nonzero input path length field, or a target other than a regular file (including directories). Also invalid placement interval, a zero or incongruent exact address, overlapping outputs or an output inside the selected reservation, and relative paths in protected-path mode. |
| EFAULT | -14 | Unreadable path or result descriptor, invalid output address, or an output that is unmapped or lacks write permission at publication. |
| ERANGE | -34 | Resolved pathname buffer is too short for the pathname and terminating NUL. |
| ENOEXEC | -8 | Malformed ELF or invalid library layout. |
| EOPNOTSUPP | -95 | Unsupported ELF feature or unsupported executable backing. |
| EACCES | -13 | Read or execute denied, quarantined image, or protected-launch authorization failure. |
| EEXIST | -17 | Eligible exact placement collides with another region. |
| ENOMEM | -12 | No suitable span or allocation failure, including funding a copy, output page or image admission. |
| ECANCELED | -125 | Cancellation in a VFS or protected-launch operation before commit. |
| ESTALE | -116 | Topology or a protected binding changed before the protected-path proof could be pinned. |

Path resolution, backing admission and canonical path construction can also
propagate VFS errors, including `ENOENT` (-2), `EIO` (-5), `EBUSY` (-16),
`ENOTDIR` (-20), `ETXTBSY` (-26), `ENAMETOOLONG` (-36), and `ELOOP` (-40).
Admission enforces read and execute ACLs, backend
quarantine and protected-launch checks. The immutable admitted bytes govern
both validation and paging. Call 61 removes the entire reservation. The caller
must retain ownership
and synchronize all users before it removes an image.

Both calls clobber RCX and R11 and have the standard flags and memory clobbers.
Dynamic startup uses the AMD64 entry stack, `AT_GULTALL_STARTUP=0x504f0001`
(which points to the 80-byte V1 dynamic record), and
`AT_GULTALL_EXEC_BIAS=0x504f0002` for the main ELF load bias. The existing
native startup record is passed by reference. See
[ELF and startup](M46a-DESIGN.md#elf-and-startup) for the full field layout
and supported launch modes.

## Descriptors

All fields are u64 little-endian words, naturally aligned in the language bindings;
the kernel copies bytes and does not require pointer alignment. No output fields.

| Descriptor | Byte offset | Field and required value |
| --- | ---: | --- |
| ThreadDesc | 0 | size = 48 |
| | 8 | version = 1 |
| | 16 | flags = 0 |
| | 24 | entry: executable user address |
| | 32 | argument: arbitrary u64 delivered in RDI |
| | 40 | stack_bytes: positive multiple of 4096, with room for two guard pages |
| MutexDesc | 0 | size = 32 |
| | 8 | version = 1 |
| | 16 | flags = 0 (all nonzero values unsupported) |
| | 24 | reserved = 0 |
| SemaphoreDesc | 0 | size = 40 |
| | 8 | version = 1 |
| | 16 | flags = 0 (all nonzero values unsupported) |
| | 24 | initial: initial available permits, 0..maximum |
| | 32 | maximum: positive u64 maximum available count |

A new thread starts at entry with page-aligned RSP at the managed stack top,
argument in RDI, and no return address. Use a machine-entry trampoline that calls an
ordinary C/Rust function with SysV stack alignment, then calls thread_exit with
its result. Returning directly from a descriptor entry faults. The supplied
`entry.c` applies the equivalent rule to process startup and calls process exit.

## Calls 6–13: threads, mutexes, handles

All handles are process-local u64 identities; lookup pins the object. IDs are
never reused. Thread creation returns a join-right handle (right 1); mutex
creation returns rights 7 (acquire 2, release 4, reserved observation 1).
Publish/open (calls 18–19) provide reduced-right handles; message attachments
(calls 25–26) delegate equal or reduced rights. EACCES applies to these public
restricted handles as well as internal startup grants. Calls 6–13 write no output memory.

| Number / name | Inputs | RAX success / purpose | Exhaustive errors and conditions |
| --- | --- | --- | --- |
| 6 thread_create | RDI: u64 address of 48-byte ThreadDesc | New positive thread handle; privately constructs resources before runnable publication | EFAULT: descriptor copy failure; EINVAL: bad size/version/flags, invalid or non-executable entry, invalid stack size/overflow, VM cancellation or terminating process rejecting publication; ENOMEM: frames, metadata, stacks, virtual space or thread/handle IDs exhausted |
| 7 thread_exit | RDI: u64, low 32 bits are completion status | Does not return; current thread exits, last thread ends process | Cannot return an error |
| 8 thread_join | RDI: u64 thread handle | u32 completion status zero-extended in RAX after quiescent cleanup; repeatable, does not consume handle | EBADF: invalid/stale/wrong type; EACCES: missing join right; EDEADLK: self-join; ECANCELED: termination while waiting |
| 9 mutex_create | RDI: u64 address of 32-byte MutexDesc | Positive anonymous non-recursive mutex handle, initially unlocked | EFAULT: descriptor copy failure; EINVAL: bad size/version/reserved or terminating process rejecting handle installation; EOPNOTSUPP: nonzero flags; ENOMEM: object/table memory or handle IDs exhausted |
| 10 mutex_lock | RDI: u64 mutex handle | 0, ownership acquired, blocking with FIFO handoff if needed | EBADF: invalid/stale/wrong type; EACCES: missing acquire right; EOWNERDEAD: abandoned; EDEADLK: already owner; ECANCELED: process terminating |
| 11 mutex_try_lock | RDI: u64 mutex handle | 0, ownership acquired without waiting | All errors of mutex_lock, plus EBUSY if another thread owns it |
| 12 mutex_unlock | RDI: u64 mutex handle | 0, ownership released or handed to oldest eligible waiter | EBADF: invalid/stale/wrong type; EACCES: missing release right; EPERM: caller is not owner (including unlocked/abandoned mutex) |
| 13 handle_close | RDI: u64 handle of any type | 0, removes this reference from process table | EBADF: unknown or already closed handle; no rights requirement |

Closing a thread handle does not cancel it. Closing an owned mutex handle does
not release ownership. In-flight operations retain pinned references across close.
Owner exit terminally abandons its mutexes: waiters and future acquirers receive
EOWNERDEAD; there is no recovery operation. No recursive mutex, timeout, general
deadlock detection or priority inheritance is promised.

## Calls 14–16: counting semaphores

| Number / name | Inputs | RAX success / purpose | Exhaustive errors and conditions |
| --- | --- | --- | --- |
| 14 semaphore_create | RDI: u64 address of 40-byte SemaphoreDesc | Positive process-local semaphore handle, rights 7 (acquire 2, release 4, reserved observation 1) | EFAULT: descriptor copy failure; EINVAL: wrong size/version, zero maximum or initial > maximum, terminating process rejecting handle installation; EOPNOTSUPP: nonzero flags; ENOMEM: object/table memory or handle IDs exhausted |
| 15 semaphore_acquire | RDI: u64 semaphore handle | 0 after consuming one available permit or receiving a direct FIFO grant; sleeps if none available | EBADF: invalid/stale/wrong type; EACCES: missing acquire right; ECANCELED: termination before acquisition |
| 16 semaphore_release | RDI: u64 semaphore handle | 0 after granting one permit to the oldest eligible queued waiter, or adding one available permit | EBADF: invalid/stale/wrong type; EACCES: missing release right; EOVERFLOW: no eligible waiter and available count equals maximum; count unchanged on error |

Unlisted registers are ignored; no output memory is written. Creation copies the
whole descriptor. Flags/layout validation follows copy, then size/version/count
validation precedes flags validation. Counts support the full u64 range; maximum
is an application-selected available-count bound, not a kernel object-population
limit. Release transfers exactly one permit and may be called by any thread with
the release right; semaphores have no owner, recursion check or owner-death state.
A direct grant consumes a permit immediately, so a later release may increase the
available count while the granted waiter is still waking. Maximum does not bound
total outstanding acquisitions.

Release publishes preceding writes; acquisition observes writes preceding the
corresponding release. FIFO applies to registered waiters; a spurious ungranted
wake rechecks the condition and may register again. New arrivals cannot consume
a direct grant reserved for a waiter. Waiting and waking allocate no memory.
Close removes a handle without revoking already pinned operations. Closing the
last handle while a waiter sleeps does not wake it; applications must retain a
release handle or terminate the process to unblock it. Final destruction waits
for all handle and operation references. No timeout, try-acquire, batch release,
naming, duplication or cross-process transfer ABI is supplied.

Cancellation before grant removes the waiter without consuming a permit. A grant
that wins first remains consumed; process termination prevents the continuation
from returning to userspace. There is no permit rollback on thread/process exit,
just as an ordinary successful acquisition is not automatically released on exit.

## Qualification-only instrumentation

Numbers 0x100–0x1ff are reserved for private test controls in qualification builds;
production builds return ENOSYS. These are intentionally not supported native
application syscalls or language APIs. They manipulate harness state and can
assert/panic or wait indefinitely if misused. Their volatile source contracts are
`qualification.rs::test_syscall`, `vm_tests.rs::syscall`,
`demand_tests.rs::syscall` and `thread_tests.rs::syscall`; C/Rust qualification payloads consume them for assertions and controlled timing.
Application computation, transport and authority operations use production calls.

## Byte IPC and object directories (17–23)

The machine ABI, clobbers, negative RAX errors and cancellation safe point above
also apply to these calls. Every argument is a u64 in RDI: descriptor address for
17–19 and 21–22, publication-aware handle for 20, endpoint handle for 23. No output memory descriptor is written. Successful
create/open/publish return a positive caller-local handle in RAX; unlink/shutdown
return zero; send/receive return the accepted/delivered byte count (including zero).
Calls 0–16 and their C/Rust wrappers retain their contracts.

All descriptors consist solely of little-endian u64 words at consecutive 8-byte
offsets. Size at offset 0 must equal the listed size; version at offset 8 is 1;
flags at offset 16 must be zero except create's SENSITIVE=1 and open's
WAIT=1 and OPEN_UNLINK=2 (combinable). Unsupported flags return
ENOTSUP separately from invalid layouts. No pointers or handle values transfer
implicitly through a message's byte payload.

| Call | Name | Size | Words at offsets 24, 32, 40, 48, 56 |
| --- | --- | --- | --- |
| 17 | endpoint_create | 40 | slot_count, maximum_message_bytes |
| 18 | object_publish | 64 | directory_handle, name_address, name_bytes, object_handle, exported_rights |
| 19 | object_open | 64 | directory_handle, name_address, name_bytes, expected_type, requested_rights |
| 20 | object_unlink | — | RDI is publication-aware object handle; no descriptor |
| 21 | message_send | 48 | endpoint_handle, source_address, byte_count |
| 22 | message_receive | 48 | endpoint_handle, destination_address, buffer_capacity |
| 23 | endpoint_shutdown | — | RDI is handle; no descriptor |

A SENSITIVE endpoint accepts byte-only messages and limits the configured slot
size to 4096 bytes. An oversized slot returns EINVAL. It erases kernel staging
after success or failure, unpublished tail bytes on a failed send, consumed
bytes before slot reuse, and remaining payload storage during final endpoint
destruction. A failed receive preserves the queued payload for retry. Shutdown
keeps the existing drain semantics. The sender and receiver own erasure of
their userspace copies and must both close their references to end retention.

Publish/open support mutex type 1, semaphore type 3 and endpoint type 4;
completion type 2 and directory type 5 cannot be exported. Mutex/semaphore rights
are observation=1 (reserved), acquire=2, release=4. Endpoint rights are SEND=1,
RECEIVE=2, SHUTDOWN=4. Creation grants 7. Directory rights are LOOKUP=1 and
PUBLISH=2 (includes unlink). Export/request masks may be any subset of 7,
including zero, and cannot exceed the source rights or immutable export ceiling.
Open checks the exact expected type before rights. Handles remain process-local
identities; equal numeric values across processes convey no authority.

Named mutexes/semaphores are the same objects used by anonymous calls 9–16:
opening neither copies state nor resets counts/abandonment. Owner identity is a
system-wide thread identity. Ownership pins the mutex after handle close; thread
or process death terminally abandons only its owned mutexes, before completion is
published. Publisher death, unlink and directory teardown only remove discovery;
a surviving peer's ownership and semaphore counts are preserved. Pinned waits
survive last-handle close; retain a peer able to release or terminate the waiter.
Cancellation and grants interlock under each candidate thread's park lock. A
cancelled waiter is skipped without consuming a permit or taking ownership;
a prior grant keeps the existing consumed-permit/owner-abandonment semantics.
Retirement permanently closes ownership admission before draining owned mutexes.
No shared user mappings are introduced; synchronization can coordinate message
transactions and service admission. Acquire/release memory ordering is preserved.

Slot count and maximum must be positive; maximum must fit signed RAX. Total
page-list backing arithmetic must fit isize. The queue is fully backed before
create succeeds. Each queue slot owns backing sized for the configured maximum.
Send stages only the supplied byte count before reserving a slot. Names and
staging use the same storage policy as slots. Empty payloads require no backing,
small allocations share kernel slabs, and spans larger than a page use a list
of independently funded pages. Receive and teardown require no allocation.
The storage policy leaves the size checks, layouts, register ABI, copy safety,
and C and Rust wrappers unchanged. Names have an explicit positive length and permit only ASCII letters,
digits, underscore, hyphen and dot; `.` and `..` alone are invalid. Comparison is
case-sensitive. Names have no arbitrary length ceiling. Publication is exclusive
and holds an immutable rights ceiling independent of publisher exit/handle close.
Names do not hold receive authority. Open with WAIT blocks until publication;
without WAIT it fails if absent. Session teardown is kernel-owned and cancels new
operations/waiters; opened object operations remain usable.

Publication returns a new **rightless object handle** that identifies this exact
directory entry and grants unlink authority. Its type matches the published object and its
rights mask is zero; for endpoints it does not keep receive authority alive. The
source object handle retains its existing rights and remains usable. All name,
entry and output-handle storage/identity are acquired before publication commits;
no fallible step follows the namespace commit.

Every successful named open retains its exact publication provenance as well as
the object reference. Open normally requires directory LOOKUP; OPEN_UNLINK
additionally requires directory PUBLISH and grants unlink authority on the returned
handle. This authority is independent of the exported object-rights ceiling:
OPEN_UNLINK with object rights zero is a valid cleanup handle. Requesting it does
not grant object operation rights. It is not implicitly granted to ordinary openers,
even if they possess another PUBLISH-capable directory handle. Granted authority
survives closing the directory handle. A lookup pinned before unlink can finish,
subject to endpoint lifecycle checks, but remains tied to the old publication.

Call 20 takes only that handle in RDI, checks its retained authority, and detaches
that exact entry under its directory lock. It performs no user memory access,
allocation or VM acquisition. It does not close the handle or shut down the endpoint.
Repeated/concurrent unlinks return ENOENT after one succeeds. Anonymous object
handles have no binding (EINVAL); ordinary named handles lack unlink authority
(EACCES). A replacement or another alias to the same object is unaffected.
Closing a publication-aware handle uses call 13 and does not implicitly unlink.
After explicit directory teardown, unlink returns ECANCELED. A stale binding can
retain its name, object and directory metadata until its handles close; these
are explicit owned pins, not receive authority. Entries never reference handles
or directories, so this creates no reference cycle.

Unlink increments the namespace revision with saturation. At u64::MAX, publication
fails ENOMEM for revision identity exhaustion; existing handles, opens, unlink and
teardown still work. Traversal checks pinned entry membership at saturation before
following successor pointers, avoiding ABA without requiring unlink allocation.

Send stages a private source copy before reserving a tail slot. It never waits
for queue space: full queues or competing tail reservations return EAGAIN. A
successful append is ordered FIFO and accepted once; it does not acknowledge
application processing. The source can be changed after return. A zero-length
message consumes a slot and ignores its source address. Shutdown is terminal and idempotent: no further append
or RECEIVE-handle acquisition succeeds. The last installed RECEIVE authority
closing also shuts down. Close atomically detaches receive authority before
table removal; wakes and destruction follow outside the table lock. Installed authority acquisition linearizes after all
fallible handle allocation/identity checks and before infallible table linking;
a concurrent last close either wins and rejects it or observes this grant.
Queued accepted messages drain before EPIPE. Sender exit alone does not close.

The complete 48-byte receive descriptor must be resident and user-readable;
absent backing returns EFAULT without population or queue changes. Other descriptor
calls retain demand-populating input copies.

Receive blocks for an eligible head and serves registered receivers FIFO. It
requires capacity at least the endpoint maximum and a valid user interval for
that capacity. Only bytes actually delivered must have resident writable pages;
untouched demand pages fail EFAULT without population. Touch/commit the buffer
before receiving. Receive allocates no kernel storage, including waiting and
rollback. A VM guard pins mappings through copy and finalization, but is never
held while waiting on a queue. Copies remain preemptible and check cancellation
between page chunks. A failed/cancelled copy can partially modify the destination
but leaves the entire record queued. Successful commit removes it exactly once;
subsequent cancellation does not redeliver it. Application acknowledgement is
required to recover from receiver death after commit. Callers must synchronize
user accesses to receive buffers; no call retains another process's user pointer.

| Error in RAX | Conditions |
| --- | --- |
| -2 ENOENT | open without WAIT: absent name; unlink: the handle’s exact publication is already detached |
| -9 EBADF | stale/wrong-type handle; open expected_type unsupported or different from the published type |
| -11 EAGAIN | send: full queue or another tail reservation |
| -12 ENOMEM | create: backing/object/handle/identity exhaustion; publish: name/entry/output-handle/handle-identity or namespace revision exhaustion; open: name/handle/identity exhaustion; send: staging exhaustion |
| -13 EACCES | insufficient handle rights; open rights exceed publication ceiling; OPEN_UNLINK without directory PUBLISH; unlink without granted unlink authority; publish RECEIVE on an ENDPOINT_LOCAL_RECEIVE endpoint; call 21 send to an ENDPOINT_REQUIRE_LOCAL_REPLY endpoint |
| -14 EFAULT | descriptor/name/source copy fails (including nonresident receive descriptors); receive destination interval invalid or delivered bytes lack resident writable mappings |
| -17 EEXIST | publish: duplicate name |
| -22 EINVAL | invalid descriptor size/version, names, capacities, arithmetic, rights masks; create/open/publish handle preparation after process termination; unlink on an anonymous object handle |
| -32 EPIPE | send after shutdown; drained receive after shutdown; open acquiring RECEIVE after shutdown |
| -90 EMSGSIZE | send exceeds configured maximum, receive capacity below maximum (checked before payload access/claim) |
| -95 ENOTSUP | unsupported descriptor flags |
| -125 ECANCELED | open/unlink/publish after directory teardown; cancelled blocking open/receive or staged/reserved copy |

Shutdown only returns EBADF/EACCES errors. **Unlink only returns EBADF, EINVAL,
EACCES, ENOENT or ECANCELED**, never ENOMEM or EFAULT. It remains allocation-free
at zero free frames and even at namespace revision exhaustion. Handle close uses
call 13 and additionally triggers the last-receiver lifecycle rule. Shutdown,
receive, unlink, cancellation, retirement and session teardown require no free
frames once the required handles, resident readable receive descriptors and resident receive buffers exist. Acquiring a
publication-aware handle by publish/open may fail for memory; callers must acquire
and retain their cleanup handles before relying on allocation-free unlink.

### Initial startup record

M12a replaces the old fixed-address record. See [process startup and grants](#process-startup-and-grants-m12a).

## Calls 24–26: message handle attachments (version 1)

All input descriptors contain consecutive little-endian u64 words at offsets
0,8,16,..., use version=1 and flags=0 except for the create and receive flags below. Unknown size/version returns EINVAL. Unknown flags return EOPNOTSUPP. RDI points to the entire descriptor; unlisted
registers are ignored. Machine convention and clobbers above apply unchanged.

| Call | Descriptor words in memory, in order | Success in RAX |
| --- | --- | --- |
| 24 endpoint_create_ex | size=48, version, flags, slots, maximum, attachments | Positive endpoint handle, rights 7 |
| 25 message_send_ex | size=64, version, flags, endpoint, buffer, bytes, attachments, count | Number of payload bytes accepted |
| 26 message_receive_ex | size=72, version, flags, endpoint, buffer, bytes, handles, count, result | Number of payload bytes delivered |

Creation uses the same positive slots and maximum-byte constraints as call 17;
attachments is the maximum attachment count per message (zero is valid).
Slot metadata is prebacked. Impossible checked sizes return EINVAL, available
memory bounds actual capacities. No global attachment/handle population ceiling
is imposed. Old call 17 creates a zero-attachment queue. Call 21 can send byte-only
messages to queues without a required local reply. Call 22 returns EMSGSIZE without consuming an attached
head message. Existing byte-only receive capacity rules remain unchanged.

Call 24 flags are mutually exclusive. Flag 1, `ENDPOINT_LOCAL_RECEIVE`,
keeps the only RECEIVE right with the creating process. Call 18 publication,
call 25 attachments and call 38 startup grants reject exporting that right
with EACCES. SEND and SHUTDOWN retain ordinary delegation rules. The queue
closes when its creator closes the handle or the process retires it, even
while other processes hold SEND. Flag 2, `ENDPOINT_REQUIRE_LOCAL_REPLY`,
requires `attachments=1`. Call 25 sends to that endpoint must carry exactly
one SEND-only attachment to an `ENDPOINT_LOCAL_RECEIVE` endpoint for which
the sending handle still has RECEIVE at attachment acquisition. An ordinary
endpoint, an already delegated SEND-only handle, or a missing or differently
granted attachment returns EACCES, subject to normal descriptor and capacity
checks. Call 21 sends to that endpoint return EACCES. Both flags use the same
descriptor, rights at creation, register and pointer conventions as flags 0.

Send requires endpoint SEND. `buffer,bytes` identifies opaque payload bytes;
a zero-byte payload ignores buffer. `attachments` points to `count` pairs of u64
`{handle,rights}` (16 bytes each), copied before reservation; count=0 ignores it.
Supported source types are endpoints, mutexes, semaphores and sealed surface
grants. Other types, including surface producer handles, directories and thread
completions, return EOPNOTSUPP. Rights may contain only bits 1,2,4 and must be a
subset of the source handle's rights. Zero rights and duplicates are allowed for
existing attachment types. A sealed surface grant requires exactly SURFACE_READ
(1) and a destination endpoint in the same active login. [Call 56](#call-56-shared-desktop-surface-backing)
Each accepted attachment retains the exact object and, for endpoint RECEIVE,
a live receive grant acquired atomically with source authorization. Sender handles
remain installed. Later sender close/death, unlink or name replacement cannot
redirect or revoke accepted authority. Publication provenance and unlink authority
are never exported; every delivered handle is unbound (unlink returns EINVAL).
Rights on synchronization objects retain their existing meanings.

Receive requires endpoint RECEIVE. `buffer,bytes` describes writable byte capacity;
`handles,count` describes capacity in u64 receiver-local handle values; `result`
points to 16 writable bytes `{actual_bytes,actual_handles}` at offsets 0,8.
Call 26 flag 1 (RECEIVE_INCLUDE_SENDER) extends this result to 88 bytes.
Bootstrap init can request it on authenticated account endpoints created by
login operation 12. The packaged `runasd` process can request it on its
bootstrap-granted receive endpoint created by operation 33. Senders use
their ordinary send descriptor. The kernel captures
the sender snapshot during send and publishes it with the queued message.
Attachments and payload bytes cannot substitute an identity. Inspect the
snapshot only after successful receive. Its process ID identifies the sending
process at send time and conveys neither a handle nor proof of liveness.

| Result offset | Authenticated receive field |
| --- | --- |
| 16 | u64 effective local account ordinal |
| 24 | u64 origin login generation |
| 32 | 16-byte effective account UUID |
| 48 | 16-byte origin account UUID |
| 64 | u64 sender process identity |
| 72 | u64 most recent identity transition ID, or zero for direct login and its inheriting processes |
| 80 | u64 hosted terminal instance at send time. A spawned process without a default endpoint retains its originating hosted terminal instance through pipelines and redirection. Zero means no hosted terminal. This field does not grant console I/O. |

An unscoped sender has all-zero metadata. A scoped maintenance sender has
an account ordinal and login and process identities with nil UUIDs.

Flag 2 (RECEIVE_NONBLOCK) does not enqueue the receiver to wait for a
message. If there is no eligible unreserved message, RAX is EAGAIN.
The normal FIFO and closed-endpoint rules still apply. This flag can be
combined with authenticated receive.

Unlike call 22, capacity need only fit the actual head message. Zero capacities
ignore their buffer addresses. The three declared output ranges must be pairwise
disjoint. The complete descriptor must already be resident/readable; all declared
nonempty output ranges must be resident/writable, including untouched capacity.
No demand pages are populated and no receive allocation is required. Synchronize
concurrent access to outputs and mappings as specified above. Outputs may overlap
the input descriptor because it is copied before delivery.

Receive blocks in FIFO receiver order if empty/reserved, releasing VM and graph
guards before parking. Capacity or copy/installation failure preserves the whole
message and installs no usable handles. Partial output on error grants nothing;
reserved IDs are burned and retries use fresh IDs. An atomic release publication
makes the entire handle batch usable at the delivery linearization point; other
threads can subsequently close individual delivered handles immediately. Check
success before consuming outputs. Termination before final commit rolls back;
termination racing after it can lose to commit. No fallible output follows commit.
Queued RECEIVE counts as live authority; discarding the last such grant terminally
closes its endpoint. Explicit shutdown still permits accepted messages to drain.

Queue retention cycles are deliberately unsupported: every queued endpoint
attachment, including a rightless one, adds a destination-to-target retention edge.
Self, mutual and indirect cycles return ELOOP (-40) before enqueue. A preemptible
transaction lock serializes graph mutation; scratch traversal storage is fallible
and dynamically sized. Ordinary byte-only sends and receives bypass this graph.
Final endpoint destruction releases queued entries iteratively outside graph and
IRQ-safe locks, with no allocation and no recursive stack growth.

Exhaustive errors (all are negative RAX; no output on creation/send):

| Call | Errors and conditions |
| --- | --- |
| 24 | EFAULT (-14): descriptor copy; EINVAL (-22): layout, impossible capacity, zero slots/maximum, terminating installation, combined create flags or attachment capacity other than one for ENDPOINT_REQUIRE_LOCAL_REPLY; EOPNOTSUPP (-95): unknown flags; ENOMEM (-12): queue/object/handle backing or identity exhaustion |
| 25 | EFAULT (-14): descriptor, attachment or payload copy; EINVAL (-22): layout, rights bits, overflow or zero rights for a sealed surface grant; EOPNOTSUPP (-95): flags/unsupported attachment type; EBADF (-9): invalid/stale destination or source; EACCES (-13): missing SEND, source rights amplification, invalid login authority for destination or source, a login-scoped attachment sent outside its login, export of local RECEIVE, or failure to provide the required local reply; EMSGSIZE (-90): byte/count exceeds endpoint capacity; ENOMEM (-12): staging, batch, entry, receive-grant counter or graph traversal exhaustion; EPIPE (-32): closed destination or attached RECEIVE endpoint; EAGAIN (-11): full queue or producer reservation; ELOOP (-40): retention cycle; ECANCELED (-125): cancellation before enqueue |
| 26 | EFAULT (-14): nonresident/unreadable descriptor or invalid/nonresident/nonwritable output; EINVAL (-22): layout, overlap or count-byte overflow; EOPNOTSUPP (-95): flags; EBADF (-9): invalid/stale/wrong destination type; EACCES (-13): missing RECEIVE, invalid login scope or authenticated receive by a caller or endpoint ineligible for it; EAGAIN (-11): NONBLOCK and no eligible message; EMSGSIZE (-90): insufficient byte/handle capacity; ENOMEM (-12): receiver identity exhaustion (no memory allocation); EPIPE (-32): closed and empty queue; ECANCELED (-125): cancellation before delivery |

A computed cancellation error may be replaced by process retirement at syscall
return, as for existing calls. No timeout, move semantics, revocation, directory
transfer or process-spawn API is introduced.

## Filesystem: calls 27–36 (M9c)

All calls take one descriptor address in **RDI**; RSI/RDX are unused. RAX is
signed: a nonnegative result or a negative errno. The existing syscall register
and memory clobbers apply unchanged. Descriptors are little-endian u64 words,
8-byte fields in the order below (unaligned descriptors are supported). Every
input descriptor starts with `size, version, flags` at byte offsets 0, 8, 16.
`size` must equal the exact size below. File open supports versions 1 through 6.
fs_stat supports versions 1 through 6. fs_remove, fs_enumerate, and fs_getcwd
support versions 1 through 3. fs_rename supports versions 1 and 2. The remaining
calls in this table use version 1. Unknown versions or flag
bits return EOPNOTSUPP. No pointer or reserved feature is implicitly trusted.
The kernel snapshots descriptors and counted path bytes before using outputs;
descriptor/output aliasing is allowed. Concurrent changes by other user threads
require application synchronization. No path/name contains a NUL terminator;
embedded NUL returns EINVAL. Paths are byte sequences, including non-UTF-8 names.
There is no ABI path-length ceiling: storage is fallible and segmented.

On production data volumes, ordinary processes receive EACCES on operations
inside the primary `/data/state` tree and on replacing the `state` entry.
VFS checks apply to resolved locations and to I/O through existing handles.
Ordinary callers also receive EACCES for modification of the primary
`/data/home` directory entry or its immediate bindings. Processes without
account identity receive EACCES inside its enrolled homes. See the
[private-home acquisition rules](#primary-data-home-bindings) for retained files.

Bootstrap init starts at `/`. Children inherit their parent's working
directory. In the production profile, `/` is read-only ext4, the configured
writable ext4 volume appears at `/data`, and `/tmp` is a ramfs whose contents
are discarded on reboot. `/dev` is devfs and `/sys` is read-only sysfs. An explicitly configured QEMU
virtio-fs export may appear at `/mnt/host`. If the export is unavailable,
the empty directory rejects file and directory creation with EROFS at boot,
including when `/mnt` uses writable ramfs. The disk-backed qualification profile
can attach an optional ext4 accessory at `/mount/disk`. See the
[filesystem layout and boot contract](fs_layout.md#volumes-and-boot).

Relative paths use a retained cwd snapshot;
threads share cwd and chdir atomically replaces it. Absolute paths, `.`, `..`,
repeated separators and mount-root parents use the production VFS resolver.
`file/..` is ENOTDIR. Ordinary lookup follows ext4 symbolic links in any
component, including the final component of non-creating open, chdir, and
executable lookup. Absolute targets restart at the namespace root. Relative
targets start at the containing directory, and remaining components use the
same traversal and mount rules. chdir records the resolved directory, so
getcwd reports its physical path. A dangling link returns ENOENT when followed.
An attempted 41st expansion in one lookup returns ELOOP (-40), including
for an acyclic chain. Mutation calls resolve their parent paths and operate
on the final name itself. A dangling link therefore occupies its name for
exclusive creation and can be unlinked or renamed.
Authenticated local callers use the native ACL on native filesystems.
Traversal requires directory search. File open checks the requested rights
independently. Metadata, enumeration, file transfer and truncation also check
current access on the pinned inode. The executable hint remains advisory.
Image and script loading require read and execute together.

| Call | Name | Descriptor after header (offset 24 onward) | Size | Successful RAX |
| --- | --- | --- | --- | --- |
| 27 | fs_open | path address, path byte count, rights, input authority (v2–3), directory handle (v4), mount witness handle (v5), or hosted base directory handle (v6), policy address and byte count (v3) | 48 (v1), 56 (v2/v4/v5/v6), 72 (v3) | new positive process-local handle |
| 28 | fs_mkdir | path address, path byte count | 40 | 0 |
| 29 | fs_read | handle, buffer address, byte count, file offset | 56 | bytes delivered (0 at EOF) |
| 30 | fs_write | handle, buffer address, byte count, file offset | 56 | bytes committed |
| 31 | fs_stat | handle, metadata or content revision output address (v1–3, v5–6) or generation output address and previous generation (v4) | 40 (v1–3, v5–6), 48 (v4) | 0 |
| 32 | fs_enumerate | handle, cookie, name output address, name capacity, entry output address (v1–3; v3 uses shared cursor with cookie 0) | 64 | 1 for entry, 0 at end |
| 33 | fs_truncate | handle, new byte size | 40 | 0 |
| 34 | fs_remove | path address, path byte count; expected instance and expected inode (v2), or pinned open handle (v3) | 40 (v1), 56 (v2), 48 (v3) | 0 |
| 35 | fs_chdir | path address, path byte count | 40 | 0 |
| 36 | fs_getcwd | buffer address, capacity, directory handle (v2), or path address and byte count (v3) | 40 (v1), 48 (v2), 56 (v3) | path byte count |
| 46 | fs_rename | old path address, old path byte count, new path address, new path byte count; expected source and destination instance and inode (v2) | 56 (v1), 88 (v2) | 0 |
| 48 | fs_symlink | target address, target byte count, link path address, link path byte count | 56 | 0 |

Flags are zero except for the masks specified for fs_open, fs_read, fs_write, fs_stat, fs_remove,
and fs_rename. fs_open flag 1 (`FS_CREATE`) means
**create-exclusive**, never replace/open-if-existing; flag 2 (`FS_DIRECTORY`)
requires/creates a directory. File open of a directory returns EISDIR; directory
open of a file returns ENOTDIR. Create publication prepares inode, membership,
location, handle backing and handle identity first. Successful publication has
an infallible handle-install commit. A failing returning call leaves no created
entry on native filesystems. Submitted virtio-fs creates follow the host
outcome rules below. fs_mkdir is also create-exclusive. There is no implicit
truncation. Flag 4 (`FS_NOFOLLOW`) retains a final symbolic link for
metadata instead of following it. Intermediate links still resolve. A trailing
separator follows the link and requires the result to be a directory.
Flag 4 with create returns EINVAL. Without FS_REGULAR, it permits only METADATA
or directory ENUMERATE. With FS_REGULAR, regular-file rights are permitted and
a bare final symlink returns EINVAL before checking rights on that symlink.
The type check and open act on the same retained location.
Flag 8 (`FS_APPEND`) selects append for the resulting regular-file handle.
It requires WRITE, allows CREATE, and rejects DIRECTORY, NOFOLLOW and a
console authority handle with EINVAL. Ramfs, native ext4 and confined FAT32/exFAT support append.
Devices and unsupported backends return EOPNOTSUPP (-95). Ordinary pathname,
rights and read-only checks still apply.
Flag 16 (`FS_TEMPORARY`) treats the path as an existing ramfs directory,
including through ordinary symlink resolution. It requires WRITE and rejects
other flags, CONTROL or a console authority handle with EINVAL. It returns ENOTDIR
(-20) for a nondirectory, EOPNOTSUPP (-95) on other filesystems and ENOMEM
(-12) if backing or handle funding fails. It creates an empty regular file
with the requested rights and no directory entry. Only handles, stream
bindings and operations that retain it keep the file alive.
fs_remove flag 1 (`FS_REMOVE_DIRECTORY`) removes an empty directory; zero unlinks
a file or symbolic link. Version 1 takes the 40-byte path descriptor. Version 2
takes a 56-byte descriptor appending `expected_instance` and `expected_inode`
at offsets 40 and 48. Version 3 takes a 48-byte descriptor appending an open
filesystem `handle` at offset 40, looking up the caller's open handle without
requiring `FS_METADATA` (`EBADF` (-9) if invalid or not a filesystem handle,
`EACCES` (-13) if the handle's session does not permit the caller), pinning
the referenced inode for the call, and deriving `(expected_instance,
expected_inode)` directly from that in-memory inode without disk I/O or
metadata allocation. When `path` is zero and `path_bytes` is zero in version 3,
the kernel does not re-resolve a pathname; instead it unlinks the handle's own
entry directly from its pinned parent directory inode under the parent mutation
lock (and ext4 namespace writer lock), reauthorizing the parent's current ACL
and live home ancestry even if the containing directory or an ancestor was
renamed, and requiring both the entry membership identity and
`(instance, inode)` to match (`ENOENT` (-2) if already unlinked or moved,
`ESTALE` (-116) if replaced, `EBUSY` (-16) for a mount root, `EINVAL` (-22)
for the namespace root, an anonymous `FS_TEMPORARY` file, or a nonzero `path`
with `path_bytes == 0`, and `EOPNOTSUPP` (-95) on virtio-fs, devfs, or
confined removable FAT volumes). On native ext4 and ramfs, versions 2 and 3
verify under the parent mutation lock (and ext4 namespace writer lock) that the
named entry's `(instance, inode)` identity matches before unlinking it,
returning `ESTALE` (-116) if another object occupies the name; virtio-fs
exports whose host unlink cannot bind identity to removal return `EOPNOTSUPP`
(-95). On confined removable FAT volumes, versions 2 and 3 (with a non-empty
path) serialize the `f_stat` identity check and `f_unlink` inside the
per-volume worker: version 3 still extracts `(expected_instance, expected_inode)`
from the caller's open handle in kernel memory without disk I/O or metadata
allocation, while the worker performs `f_stat` on the volume to verify the
entry before unlinking it. If the worker currently holds an active file data
open on the matching node (for example, while a concurrent read is between
FUSE `OPEN` and `RELEASE`), the worker returns `EBUSY` (-16); an idle userspace
`FS_READ`/`FS_WRITE` handle does not retain an active worker `FIL` open, so
version 3 with an idle handle unlinks the matching entry and detaches its node
(subsequent I/O on that retained handle returns `ENOENT`, -2), and a
metadata-only handle (`FS_METADATA`) suffices to pin the node ID without
requesting data rights. Empty-path version 3 (`path == 0`, `path_bytes == 0`)
returns `EOPNOTSUPP` (-95) on confined removable FAT volumes. Because ext4 exposes its on-disk inode number as
identity and reclaims unlinked inodes once their final reference retires,
version-2 callers relying on `(instance, inode)` identity across calls must retain an
open handle to the expected object until `fs_remove` returns so the inode
number cannot be reused in the interim. rmdir requires a directory entry. mkdir/rmdir accept trailing separators; file creation rejects an empty
final component and file unlink with a trailing separator returns ENOTDIR.
Mutation names `.`/`..` or an empty final component (including `/`) return EINVAL.
Mount points and ancestors protecting mounts return EBUSY on rmdir.
Removing a name from a native sticky directory requires ownership of the
parent or entry in addition to ordinary mutation rights. Production callers
with only world rights lack that ownership and receive EACCES (-13).
fs_rename version 1 takes the 56-byte descriptor and supports
`FS_RENAME_SOURCE_DIRECTORY` (1, requires the source entry itself to be a
directory or ENOTDIR) and `FS_RENAME_NO_REPLACE` (2, returns EEXIST (-17) if
the destination name already exists). Version 2 takes an 88-byte descriptor
appending `expected_source_instance`, `expected_source_inode`,
`expected_dest_instance`, and `expected_dest_inode` at offsets 56, 64, 72, and
80, and adds `FS_RENAME_MATCH_SOURCE` (4), `FS_RENAME_MATCH_DEST` (8), and
`FS_RENAME_PRESERVE_DEST_ACL` (16). Version 1 rejects flags 4, 8, and 16 with
EINVAL (-22). `FS_RENAME_NO_REPLACE` cannot be combined with
`FS_RENAME_MATCH_DEST` or `FS_RENAME_PRESERVE_DEST_ACL` (EINVAL). In version 2,
the expected-source fields must be zero when `FS_RENAME_MATCH_SOURCE` is clear,
and the expected-dest fields must be zero when `FS_RENAME_MATCH_DEST` is clear
(EINVAL). Under the ext4 namespace writer lock and parent directory locks,
`FS_RENAME_MATCH_SOURCE` requires `old_path` to exist (ENOENT (-2) if absent)
and match `(expected_source_instance, expected_source_inode)` (ESTALE (-116)
if present with a different identity), and `FS_RENAME_MATCH_DEST` requires
`new_path` to exist and match `(expected_dest_instance, expected_dest_inode)`
(ESTALE (-116) if absent or mismatched); as with `fs_remove` v2, callers
relying on object identity across calls must keep an open handle to each
expected inode until `fs_rename` returns so ext4 cannot reclaim and reuse its
inode number. When `FS_RENAME_PRESERVE_DEST_ACL` is set, `new_path` must exist
(ESTALE otherwise). If `old_path` and `new_path` refer to the same inode (after
`NO_REPLACE`, `MATCH_SOURCE`, `MATCH_DEST`, and `PRESERVE_DEST_ACL`
destination-existence checks), `fs_rename` succeeds as a no-op without
modifying the namespace or checking `FS_RENAME_PRESERVE_DEST_ACL` ACL-edit
authorization. Otherwise, when `FS_RENAME_PRESERVE_DEST_ACL` is set, the caller
must be authorized to edit `old_path`'s native ACL and both entries must share
the same native ACL owner UUID (EACCES otherwise), and the kernel atomically
copies `new_path`'s current effective native ACL onto `old_path` in the same
ext4 journal transaction as the rename (returning EOPNOTSUPP if the source inode
is immutable, append-only, or carries foreign inline attributes, or ENOSPC if
external attribute allocation fails). Virtio-fs returns EOPNOTSUPP (-95) for
any version-2 descriptor (including zero flags and zero expected fields) or any
nonzero version-1 flag. Unknown flags or unsupported versions return EOPNOTSUPP
(-95); wrong descriptor sizes return EINVAL (-22).
Local FAT32/exFAT supports SOURCE_DIRECTORY, NO_REPLACE (EEXIST even
for aliases) and v2 MATCH_SOURCE. Keep the source handle open through
the call. A different instance or changed inode returns ESTALE. The
worker checks the source and destination in one serialized request.
A busy source can return EBUSY. MATCH_DEST and PRESERVE_DEST_ACL
return EOPNOTSUPP on these volumes.
Flag 32 (`FS_REGULAR`) opens an existing regular file. Add NOFOLLOW to reject
a bare final symlink. It returns EISDIR for a directory or EINVAL for a different
object kind. It rejects CREATE, DIRECTORY and TEMPORARY. It does
not request METADATA implicitly. The shell uses it when reading scripts.

Flag 1024 (`FS_CREATE_OR_OPEN`) uses the call 27 v1 or hosted v6 descriptor
above, with the same registers, readable counted path and returned handle.
It follows links using the ordinary lookup rules, including a dangling final
link, and opens the resolved regular file or creates its missing final name.
It supports native v1 `FS_APPEND` or v1/v6 `FS_HOSTED_CURSOR` with their
existing flag and rights restrictions. Writable v1 opens may also request
`FS_SYNC`, including with either permitted cursor mode. Other flags, other
versions and CONTROL rights are invalid (EINVAL). It never truncates the existing file.

Creation passes the retained parent and final name to ordinary exclusive
creation, with native parent mutation checks, ACL inheritance and handle
preparation before publication. If a competing create occupies the name,
the kernel retries lookup from the same cwd or base-directory snapshot and
checks for cancellation between attempts. A missing intermediate component
or an absent name followed by a separator returns ENOENT without creating
anything. Ordinary open and create errors apply, including ELOOP for more
than 40 link expansions, ENOTDIR for a non-directory along the way, EISDIR
for a directory result, EACCES for denied authority, and EROFS for read-only
mutation. Nonregular entries use the usual native regular-file check
(EINVAL), or the hosted kind check (EOPNOTSUPP for a device).

Flag 64 (`FS_PROTECTED_SERVICE`) gives bootstrap init a read-only open of
an absolute native service record through protected bindings. It permits
only READ and METADATA, with no other flags or authority handle. Flag,
rights, and authority validation runs before the bootstrap privilege check:
invalid combinations (including combinations with `FS_STAGE` or `FS_CREATE`)
return EINVAL (-22) for all callers, while valid `FS_PROTECTED_SERVICE`
requests from non-bootstrap callers and paths outside the protected
namespace return EACCES (-13). Nonregular objects return EINVAL. The open
pins the verified file for ordinary reads through call 29.

Flag 128 (`FS_STAGE`) requires a writable journaled ext4 parent directory for
exclusive regular-file creation (`FS_CREATE`). Flag validation runs before
privilege and filesystem checks: missing `FS_CREATE` or any combination with
`FS_DIRECTORY`, `FS_NOFOLLOW`, `FS_TEMPORARY`, `FS_REGULAR`, or
`FS_PROTECTED_SERVICE` returns EINVAL (-22) for all callers. Admission checks the
resolved parent directory under ordinary mutation/search authority without
requiring `FS_METADATA`, returning ENOTDIR (-20) for a nondirectory, EOPNOTSUPP
(-95) on non-ext4 mounts (such as virtio-fs or ramfs), and EROFS (-30) on
read-only ext4 before creating any directory entry.

**Private Trash directory (v5).** RAX is 27 and RDI points to the readable
56-byte descriptor. Flags at offset 16 are 0 for lookup and 1 for on-demand
provisioning. Path and length at offsets 24 and 32 are zero. Rights at offset
40 are 12 (`ENUMERATE | METADATA`). The last word at offset 48 is an opened
filesystem METADATA handle on the selected mount, including a no-follow
handle to a symbolic link. RSI and RDX are ignored. RCX, R11, flags and memory
are clobbered. Success returns the caller's private directory handle in RAX.
The caller supplies no UUID or path. A successful create publishes owner-only
access for the authenticated account's UUID; the shared sticky parent is
system-owned. Provisioning the primary data root is scoped to `.trash`.
Other roots require the caller's ordinary permission to create there.

Errors in RAX include EFAULT for an unreadable descriptor, EINVAL for an
invalid size or field, EBADF for an invalid witness, and EACCES for missing
rights, an inactive or absent account, denied lookup or creation, or a conflicting
directory owner, ACL, or mount. ENOENT reports a missing directory on lookup,
EROFS a read-only provisioning mount, and EOPNOTSUPP a non-native backend or
qualification kernel. Allocation and metadata failures return ENOMEM, ENOSPC,
or EIO. If provisioning creates the shared parent and the later account
creation fails or is cancelled, the valid empty parent can be reused on retry.

Rights are `FS_READ=1`, `FS_WRITE=2`, `FS_ENUMERATE=4`, `FS_METADATA=8`,
`FS_TRUNCATE=16`, `FS_CONTROL=32`. Files support 1/2/8/16; directories support 4/8;
device streams support 1/2/8/32. CONTROL on regular files is EINVAL. Zero rights is
valid; unknown/inapplicable rights return EINVAL at open. Read/write/stat/list/
truncate require their respective right. Handles pin exact locations, never
path strings, and remain valid after unlink. Each operation pins its opened
object under the process table lock, then releases that lock before VFS work.
A racing close either wins before pinning (EBADF) or leaves the pinned operation
usable. Existing call 13 closes these handles without allocating. IDs are
monotonic and never reused. Existing IPC publish (18) rejects filesystem handles
with EBADF; attachments (25) reject them with EOPNOTSUPP when requested rights
are present (otherwise EACCES). Named open (19) rejects type 6 with EBADF.
Call 38 supports explicit filesystem startup grants. Process retirement releases
handles and cwd only after all member continuations quiesce.

Call 29 flags 1 and 2 read the target of a retained symbolic link. Flag 1
requires the entire target to fit. Flag 2 copies the prefix that fits, as
used by POSIX `readlink`. The two flags are mutually exclusive (EOPNOTSUPP).
The existing 56-byte v1 descriptor at RDI takes a no-follow
METADATA handle at offset 24, an exclusive writable buffer and capacity at
offsets 32 and 40, and zero at offset 48. Success returns the byte count in RAX
with no terminator. RAX returns EINVAL for a non-link or nonzero offset,
EBADF or EACCES for invalid or insufficient handle rights, EACCES if current
VFS read authority fails, ERANGE for insufficient capacity with flag 1, and
EFAULT for invalid output. Capacity larger than `isize::MAX` returns EOVERFLOW.
An absent target backing or cancelled copy can also return the native VFS
error (including EIO, ENOMEM and ECANCELED). An error writes no target bytes.
Keep the descriptor readable and the copied range resident, writable and
exclusive until return. The ordinary filesystem syscall register and memory
clobbers apply, and RSI and RDX are ignored. The C and Rust wrapper names
are `gultall_fs_read_link_prefix` and `fs_read_link_prefix` for flag 2.

Regular-file fs_read/write are positional and have no shared cursor. On an
append handle, fs_write requires offset zero (EINVAL otherwise) and selects
the current EOF under the backend's write/truncate lock for each staged
batch. Concurrent appenders cannot overwrite each other's accepted bytes.
Multi-batch requests can interleave. EOF plus batch length overflow returns
EOVERFLOW (-75), with ordinary prefix behavior.
Reads by append handles remain positional. Device streams define their own
consumption rules. Arithmetic overflow in
`offset + count` or a count exceeding isize::MAX returns EOVERFLOW before I/O.
The complete nonempty user interval must be a valid user address range, otherwise
EFAULT before I/O. Zero-length I/O validates the descriptor and handle/right,
ignores the data pointer, returns 0 and does not inspect file contents. Writes
process at most 512 input bytes at a time. For an already resident ramfs
unit, the VM guard pins the complete range before the inode is locked. The
copy uses local CPU slots only while both frames are pinned. Other writes
stage input with the filesystem lock released. Native ext4 can collect these units into a private
batch of up to sixteen filesystem blocks. If a later input unit faults, the
kernel can accept the complete preceding units, subject to cancellation and device
failure. Unavailable larger staging falls back to the 512-byte path. Input
copies can populate demand mappings. Reads require resident
writable output per chunk. For ramfs, the VM guard spans the backend read and
copy. For ext4, the kernel stages disk data with the VM guard released.
Multi-chunk requests stage up to one filesystem block in a private buffer.
A 512-byte delivery unit that straddles filesystem blocks is staged on its
own. The kernel releases the ext4 checkpoint before validating and delivering
each output unit under its VM guard. A fault in a later output unit still
returns the exact earlier prefix. Missing demand backing returns EFAULT
without population. With valid output, ext4 EOF before delivery returns zero. Media
failure before any delivery returns EIO. The kernel stages
bounded chunks; concurrent operations can interleave between chunks. After any
progress a later error returns the positive completed contiguous prefix, including
user-copy failure, cancellation or memory exhaustion. Without progress it returns
the error. EOF/short writes return a short count. No negative returning result
conceals a confirmed accepted/delivered prefix. An unanswered virtio-fs
write can have an unknown host outcome. Sparse holes and truncated/regrown tails
read as zero. File size reflects accepted bytes. Accepted ext4 writes remain
visible after a writer has been interrupted or exited.

Native journaled ext4 checks cancellation before admitting a disk mutation.
After admission, the kernel completes the journal protocol, including any
required truncation cleanup, before acting on caller cancellation. Device
errors and timeouts still apply. The next independent write chunk checks
cancellation before admission. A returning write reports ECANCELED (-125)
if cancellation prevents progress, or the positive accepted prefix.
An admitted namespace change can become visible even if the caller exits
before receiving its result. This rule also applies to standard-stream
writes through an ext4 file binding.

Version 1 of fs_stat writes 32 bytes: `instance, inode, kind, byte_size` at
offsets 0/8/16/24.
Kind is 1 for file, 2 for directory, 3 for device, and 4 for symbolic link.
Directory/device size is 0. Stat uses a handle to the resolved object.
Enumeration reports the symbolic link's own kind and inode. Identity is the pair
(instance,inode). fs_enumerate writes one **complete** counted name (no NUL) and
a version 1 result of 32 bytes with `inode, kind, name_bytes, next_cookie` at
offsets 0/8/16/24.
Start cookie 0; pass the returned next_cookie for the next call. `.`/`..` are
included. Visible mount entries identify mounted roots. Concurrent mutations do
not produce a snapshot; cookies are monotonic and never reused. At end both
outputs remain unchanged. Name and entry output intervals must be disjoint
(EINVAL otherwise). Insufficient name capacity returns ERANGE with no output.

Version 2 of fs_stat and fs_enumerate uses the same input descriptor size and
zero input flags. The result is 40 bytes. The first 32 bytes match version 1 and
the last u64 at offset 32 contains result flags. Bit 0 is
`FS_EXECUTABLE_HINT`. Native ext4 reports it on regular files with any Unix
execute bit set. Ramfs reports it on programs seeded from the boot inventory.
Other ramfs files, host-backed virtio-fs entries, directories, devices and
symbolic links report zero. Callers should mask out unknown bits. The executable
loader independently checks the file contents when it starts a program.

Version 3 is available for fs_stat only. Keep the 40-byte input descriptor
and set version to 3 with flags zero. The writable output is 64 bytes.
The first 40 bytes match version 2. Signed 64-bit creation, modification,
and access times at offsets 40, 48, and 56 are Unix UTC seconds.
INT64_MIN indicates that the backend has no recorded value for that field.
The same METADATA rights and errors apply. Invalid output returns EFAULT
and an unsupported descriptor version or nonzero flags returns EOPNOTSUPP.
Native ext4 reads one verified inode and treats zeroed legacy time fields
as unrecorded. The virtio-fs reply provides modification and access time
and leaves creation time unavailable.

Version 4 of fs_stat watches a retained native or confined local removable
directory open with ENUMERATE rights. The 48-byte descriptor contains six u64
words. Size (48), version (4) and flags are at offsets 0, 8 and 16. The open
handle, output address and previous generation are at offsets 24, 32 and 40.
With flags zero, previous generation zero samples the current nonzero
generation. Any other value waits until the directory generation differs from it
and writes the generation as one little-endian u64. The kernel checks current
directory-read authority on admission and before returning the result. The
generation is opaque and meaningful only for the same retained directory.
Directory entry and mount namespace changes can coalesce into one wake; confined
local removable volumes advance the mount's watch generation on namespace
mutations and on disconnect or device loss. Sample before enumeration and reuse
that sample for the first wait to cover changes during enumeration.

Flag 1 (FS_DIRECTORY_WATCH_CANCEL) takes zero for output and previous
generation. It permanently cancels version-4 waits on that open description,
including through handle aliases. Each independent open has its own cancellation
state. One call can block on an open description at a time (EBUSY for a second
blocking call). An in-flight syscall retains the open if another thread closes
its handle. To retire a watch, cancel the description and join the waiter before
closing the handle or freeing its output. Cancel requires the open's ENUMERATE
right and works after ordinary directory authorization is revoked.

Version 4 returns EBADF for a bad handle, EACCES for missing rights or read
authority, ENOTDIR for a retained non-directory, EOPNOTSUPP for virtio-fs or
unknown flags, EINVAL for the wrong descriptor size or nonzero cancellation
operands, EFAULT for inaccessible user memory, ECANCELED on open or caller
cancellation, and EOVERFLOW if the generation is exhausted. VFS path validation
may also fail for a detached or unreadable directory. A wait releases process
VM guards and VFS mutation locks before parking. The descriptor must be readable
and the generation output must remain resident, writable and synchronized until
return. Failed calls leave the generation output unchanged. The call uses the
same registers and clobbers as versions 1–3.

Version 6 of fs_stat uses the 40-byte descriptor with flags zero and
writes three u64 words `instance, inode, revision` (24 bytes) to offsets 0,
8 and 16. It requires METADATA rights and current authority on a native
regular file. Compare a new pathname resolution against a previous
record while retaining the previous handle. Retaining that handle
prevents reuse of the sampled inode identity.

The descriptor must remain readable and the 24-byte output must remain
resident, writable, and synchronized until return. The kernel stages the
revision before validating the writable output interval. The opaque
revision tracks content changes, including same-size writes and truncation
through another handle or name. It can also change for a failed write and
does not encode timestamps or persistence. Native ext4 and ramfs support
the operation. Version 6 returns EBADF (-9) for an invalid or wrong-type
handle, EACCES (-13) for missing METADATA rights or denied current
authority, EINVAL (-22) for the wrong descriptor size, EOPNOTSUPP (-95) for
nonzero flags, non-regular file kinds, or host-backed/non-native files,
EBUSY (-16) for an active content update, ramfs revision exhaustion, or an
ext4 writable shared admission (including before first touch) or cached
shared pages awaiting retirement, EOVERFLOW (-75) for ext4 revision exhaustion, EFAULT (-14) for
an invalid descriptor or non-resident/read-only output, and ECANCELED (-125)
on process cancellation. Registers and clobbers match the other stat
variants. No record is written on error; any failure leaves the output
unchanged. Use `gultall_fs_content_revision` in C and `FsContentRevision`
in Rust with the existing stat wrappers.

fs_getcwd writes a complete absolute counted path, without a terminator; ERANGE
never delivers a partial path. A detached cwd or detached retained ancestor is
ENOENT. Handles and `chdir("..")` still use the retained original ancestor chain;
recreating a name does not redirect it. A path can become stale immediately after
return. Ramfs fs_truncate changes size atomically under the inode lock without
allocation. Ext4 truncation uses private transaction staging. Growth creates
sparse zeros and shrinkage discards the old tail and releases unused blocks.

Metadata, enumeration and getcwd require resident writable output intervals.
Ramfs and device metadata, ramfs and device enumeration, and getcwd validate
under a VM guard **before** filesystem locks. Ext4 stat stages metadata before
taking the delivery guard. Ext4 enumeration stages a complete name and record
or the end-of-directory result before taking the delivery guard. It validates
the full declared name capacity and version-selected record interval under one guard
before writing either. A mapping fault returns EFAULT with both outputs
untouched. At end of directory it checks both ranges and returns zero without
writing. ERANGE leaves both outputs untouched. Their descriptors may be
demand-populated inputs. Temporary name/path output staging is fallible;
ENOMEM leaves outputs untouched. Output mapping changes are excluded through
copy completion. Output buffers may overlap descriptors, since all inputs have
already been copied. Kernel locks do not protect against concurrent userspace
writes: callers must synchronize those accesses themselves. Namespace mutations
and cwd replacement have no user output. Native namespace mutations and cwd
replacement commit all-or-nothing. Submitted host mutations follow the
virtio-fs rules below. Cancellation unwinds staging, pins and guards at safe
syscall boundaries. A commit that wins
before cancellation is retained, then retirement releases installed handles.

Ext4 reports the VFS instance ID and on-disk inode number. Separate hard-link
names have independent cookies and share the same `(instance, inode)` identity.
Enumeration skips unsupported inode kinds. Direct lookup of these names
returns EOPNOTSUPP. Reads of legacy indirect files and traversal into legacy
indirect directories return EOPNOTSUPP. The M23 profile returns EROFS for
mutation, including opens with WRITE or TRUNCATE rights. The M24 journaled
profile permits WRITE and TRUNCATE opens, sparse growth, allocation into holes,
conversion of unwritten extents, and journaled namespace mutation. Immutable,
append-only, and legacy indirect files reject content mutation with
EOPNOTSUPP. Last-link removal of an inode with an external extended-attribute
block or a legacy indirect mapping returns EOPNOTSUPP. Fast symbolic links
store the target in the inode and are eligible for removal. Retained handles
can use an unlinked inode until the last reference closes. The kernel then
reclaims it asynchronously, and boot recovery finishes interrupted reclamation.
Even during shared admission, fs_truncate can shrink a file
without funding mapped bytes that lie beyond the new EOF. Surviving pending
bytes stay visible and can be committed by fsync. Once the new size commits,
discarded bytes read as zero on regrowth. Growth clears cached EOF padding before exposing new bytes.

Call 46 loads two counted paths using the same cwd snapshot. The descriptor
is exactly 56 bytes, with size, version 1, flags, old address and count, and
new address and count at offsets 0, 8, 16, 24, 32, 40 and 48. RDI points to it, RAX returns
zero or a negative errno, and the standard register and memory clobbers apply.
The caller must keep the descriptor and both input ranges readable and
synchronize concurrent user modifications. Both final names must be ordinary
components without a trailing separator.

Flags zero permits any supported source kind. Bit 0 (`SOURCE_DIRECTORY`)
requires the source entry itself to be a directory. On journaled ext4 the
check and rename use the same namespace writer and parent directory guards.
A regular file or a symbolic link at that name returns ENOTDIR, including
when both names refer to that entry. Confined FAT32 and exFAT check this
condition in the same request as rename. They can replace a compatible
file or an empty directory. An in-flight open file at either name can
return EBUSY. A failed move restores the staged destination while the media
remains available. Virtio-fs returns EOPNOTSUPP for bit 0
because its host rename cannot atomically impose the source-kind condition.
Unknown flags return EOPNOTSUPP.

The journaled ext4 backend atomically moves the source and replaces an
existing compatible target. Renaming one hard-link alias onto another alias
of the same inode succeeds without changing either. A replacement directory
must be empty, and a directory cannot move into its own subtree. Crossing
mounts returns EXDEV after validating parent search and protected paths and
names, before checking entry mutation authority on either parent. A caller
that falls back to copying and removing the source needs the ordinary
authority for each of those operations. Same-mount rename still checks
mutation authority on both parents. In a native sticky source parent the
caller must own the parent or source entry. In a native sticky destination
parent a replacement also requires ownership of the parent or replaced entry.
Failure of either ownership check returns EACCES. Ramfs and devices return
EOPNOTSUPP for same-mount rename.

### Primary data home bindings

On the primary data mount, entry moves into and out of an enrolled home
preserve the inode and require mutation authority at both parents. EACCES
reports denial at a protected path or parent, including the protected home
bindings. Lookup and enumeration through retained directory locations check
current home ownership if their historical ancestor chain detached.
A new file open or create (call 27) captures its effective home binding when
acquired, including through a retained directory whose ancestor moved.
Acquisition is ordered against primary data volume rename. If the selected
leaf detaches before acquisition, the open returns ENOENT. The acquired binding
governs metadata, read, write and truncate, including when a different account
receives the handle. A caller outside that private home account receives EACCES.
Renaming or unlinking the file or its ancestors preserves that binding and the
granted rights. Retained directories still pin the inode.
Existing locations retain their historical path bindings. A cwd whose
recorded binding or ancestor is detached therefore returns ENOENT from
fs_getcwd. Resolving the new name uses its new parent chain. A moved entry
gets a fresh cookie in the destination directory.

Call 48 takes the readable, 56-byte version-1 descriptor in RDI, with size
56, version 1, and flags 0 at offsets 0, 8, and 16. The target address and
count are at offsets 24 and 32. The new link path address and count are at
40 and 48. RAX returns zero or a negative errno with the standard register
and memory clobbers. Keep both counted ranges and the descriptor readable,
and synchronize concurrent changes for the duration of the call.

fs_symlink creates a new name on writable ext4. It stores the target
verbatim, including separators, without resolving it. The target must be
nonempty and contain no NUL. Its maximum length is one ext4 filesystem
block minus one byte (4095 bytes on the system volume), leaving room for
the on-disk terminator. The link path requires an ordinary final component
and rejects trailing separators. Creation is exclusive (EEXIST for an
occupied name), uses no output buffer or handle, and reports EROFS for
read-only ext4 or EOPNOTSUPP for other backends. A failing preparation
publishes nothing. Commit and recovery use the native ext4 transaction
semantics below.

On native system ext4 volumes, ordinary writes update a bounded shared cache.
A reported prefix is visible immediately through other opens and may still
be awaiting writeback. The background volume worker combines writes and
continues after close. Dirty memory and outstanding journal space are bounded.
Pressure can require publication and checkpointing before more writes are
accepted. A crash can lose writes that have not reached a durable journal
commit. Native create, rename and truncate commit after earlier accepted work;
their changes are recoverable after success. Temporary and
staged opens complete data writes durably. The legacy qualification volume
also completes writes durably.

Call 27 version 1 accepts `FS_SYNC` (2048) on writable regular opens. It is
compatible with create, create-or-open, native append and hosted cursors
under their usual restrictions. Native ext4 makes the positive write prefix
and related metadata durable in the journal before returning. The volume may
checkpoint those images later. Ramfs
accepts the flag with its ordinary volatile semantics. Virtio-fs and device
streams return EOPNOTSUPP. Other descriptor versions, DIRECTORY, CONTROL and a missing
WRITE right are invalid (EINVAL).

### Call 68 — synchronize native file data and metadata

`fsync` takes a filesystem handle in RDI and returns zero or a negative errno
in RAX. It uses the standard register and memory clobbers and borrows no user
buffer. A regular file requires WRITE or METADATA authority. A directory
requires METADATA. The implementation commits the native ext4 volume's
accepted writes through the call's acquisition of the writer gate. This
includes file data, metadata and earlier native namespace mutations. It also
captures and commits shared mapped data. A store racing a mapped-page snapshot
can remain pending for the next synchronization. Success
means crash recovery can recover those writes from the journal or their
checkpointed locations. Success
on ramfs means the volatile state is current. Virtio-fs and device handles
return EOPNOTSUPP. EBADF, EACCES and ECANCELED report handle, access and
cancellation failures. A transient allocation failure before any checkpoint
write can reach the device returns ENOMEM and preserves the accepted data for
retry, including when funding the first device request. Mapped writeback can
return ENOSPC (-28) when a dirty sparse range needs blocks or E2BIG (-7) when
the update exceeds journal transaction capacity. EIO reports device
or delayed writeback failure. An indeterminate ext4 writeback failure fences
the volume until reboot and journal recovery.

### Virtio-fs behavior (M25b)

The share uses the same calls, rights, descriptor layouts, registers, clobbers
and counted buffers. File/directory open, stat, positional read/write,
truncate, enumeration, cwd, create-exclusive, unlink, mkdir/rmdir, and
same-mount rename use the host export. Fresh lookups and attributes observe
host changes. Retained handles pin the FUSE inode, so removal or replacement
of a pathname does not retarget them. getcwd checks its recorded host bindings
before returning. A missing binding or a different inode at the recorded
name returns ENOENT, including when a symlink or special file replaced the
directory. Errors from the host lookup, such as EACCES or EIO, propagate.
getcwd may sleep on host requests and stages its path before validating the
resident output. Reads, stat and enumeration use the same private staging and
resident-output checks as ext4. Directory cookies after 2 belong to their
open description. Each newly issued cookie increases. Enumeration publishes
a new cookie only after delivering both outputs. An output mapping fault
leaves the continuation state unchanged. Using a cookie unknown to that open
returns EINVAL. A directory iteration can race host mutations. Start a fresh
open to obtain a fresh directory stream.

A guest handle carries Gultall rights. The daemon's configured host identity
enforces export permissions on actual lookups and operations. Host denial
returns EACCES (-13). Read-only mutations return EROFS (-30). Host quota or
space exhaustion returns ENOSPC (-28). Daemon ENFILE or EMFILE, including
descriptor exhaustion while retaining host inodes or opening host handles,
maps to ENOMEM (-12). The client enforces a 255-byte limit per name sent to
the host. A longer lookup or mutation component returns ENAMETOOLONG (-36).
Host link limits can return EMLINK (-31). Filesystem size limits can return
EFBIG (-27), including offsets or sizes beyond the host signed file size.
Symlinks and special files cannot be opened or traversed, returning
EOPNOTSUPP (-95), and enumeration skips them. The host still controls named
unlink and rename. Since M31b, [process_spawn](#call-38-explicit-process-spawning-m12a)
can eagerly stage executables from this mount. Crossing between the share and
any other mount via fs_rename returns EXDEV (-18).

Valid FUSE error replies use the following translation. EPERM and EACCES
map to EACCES. ENOMEM, ENFILE and EMFILE map to ENOMEM. ENOSPC and EDQUOT
map to ENOSPC. ENOSYS, ELOOP and EOPNOTSUPP map to EOPNOTSUPP. ENOENT,
EBUSY, EEXIST, EXDEV, ENOTDIR, EISDIR, EINVAL, EFBIG, EROFS, EMLINK,
ENAMETOOLONG, ENOTEMPTY and EOVERFLOW keep their numeric values. Other
daemon errors, including an explicit EIO reply, are reported as EIO (-5).
A valid error reply leaves the session available for later operations.

For a submitted host-share create, a valid daemon error may follow publication
of the host entry. This applies to exclusive file and directory creation with
fs_open (27) and to fs_mkdir (28). For example, the daemon can create the entry
and then exhaust descriptors while preparing the inode reply. Gultall returns
the mapped errno and installs no guest handle for a failed fs_open. The error
alone does not establish whether the operation created an entry. Gultall does
not retry or remove the name on failure. A subsequent lookup can inspect the
current binding, which can also change through concurrent host activity.
Guest errors before submission leave the namespace unchanged.

There is no guest writeback. A positive fs_write count covers bytes whose
host write the daemon acknowledged. The file is available to other host
processes and survives QEMU restart. The guest offers no host stable-media
flush. Close releases the guest reference and does not perform a host fsync.
If a mutation was submitted and the session fails before a valid reply,
the host outcome can be unknown. The guest returns EIO (-5) or the previously
confirmed write prefix and does not replay the request. Following transport
failure the mounted share stays in place and returns EIO on host I/O until
reboot. Native ext4 and ramfs keep their existing failure and durability
contracts. [M25b contract](M25b-IMPLEMENTATION.md)

### Common filesystem errors

| errno | Value | Condition |
| --- | --- | --- |
| ENOENT | -2 | empty path, missing component, selected file name detached before acquisition (27), creation/removal through detached parent, detached cwd/ancestor for getcwd |
| EIO | -5 | disk media failure, detected ext4 metadata corruption, failed journal checkpoint, virtio-fs transport or protocol failure, or daemon errno mapped to EIO by the rules above. fs_read and fs_write return a positive prefix after progress |
| E2BIG | -7 | ext4 metadata update exceeds the capacity of the journal transaction |
| EBADF | -9 | invalid/stale/wrong-type filesystem handle (27 v4, 29–33, 36 v2) or input authority handle (27 v2) |
| ENOMEM | -12 | path/context/open/handle/output staging or VFS/file backing exhausted, demand input population exhausted, open ID storage exhausted, or daemon ENOMEM, ENFILE or EMFILE (including descriptor pressure) |
| EACCES | -13 | existing filesystem handle lacks required right (27 v4, 29–33, 36 v2), or open fails [input](#call-27-authorized-input-open) or [graphics](#m17-graphics-open-and-startup-grants) authority checks (27), or requests WRITE/CONTROL on the kernel log, or ACL or protected path authority denies lookup, enumeration or mutation (including either rename parent), or sticky-directory ownership denies removal or rename, or a file's acquired home binding denies metadata, I/O or truncate |
| EFAULT | -14 | invalid descriptor/input/output mapping, invalid nonempty user range, or missing/read-only output backing; later I/O failures return progress instead |
| EBUSY | -16 | removal or rename protects mount point or ancestor (34/46), removing a confined removable FAT file with an active worker file data open (34), a second concurrent blocking fs_stat v4 directory watch (31), an active content update, writable shared admission, cached shared pages awaiting retirement or ramfs revision exhaustion on fs_stat v6 (31) |
| EEXIST | -17 | create-exclusive/mkdir/symlink name already exists (27/28/48) |
| EXDEV | -18 | fs_rename has valid, searchable parents and permitted names on different mounts |
| ENOTDIR | -20 | traversed component/final directory request, directory handle operand (27 v4, 36 v2), or directory replacement target is a file; file unlink with trailing separator |
| EISDIR | -21 | file open requests a directory, file unlink targets directory, or file rename would replace directory |
| EINVAL | -22 | wrong descriptor size, embedded NUL, empty symbolic link target, invalid mutation final name, invalid open rights, overlapping enumeration outputs, or rename moves a directory into its own subtree |
| ETXTBSY | -26 | Ext4 content write, append or truncate on an inode with an active executable lease (30/33). An earlier accepted write prefix can still be returned. |
| ENOSPC | -28 | no free ext4 data block, extent-tree block, or inode |
| EROFS | -30 | prohibited mutation or writable open rights for the selected ext4 profile |
| ERANGE | -34 | insufficient complete-name/path output capacity (32/36) |
| EMLINK | -31 | ext4 or the host filesystem reached a link limit |
| ENAMETOOLONG | -36 | ext4 mutation final component exceeds 255 bytes, symbolic link target exceeds the ext4 limit, a virtio-fs lookup or mutation name exceeds 255 bytes, or the daemon reports ENAMETOOLONG |
| ENOTEMPTY | -39 | rmdir or rename replacement targets a nonempty directory |
| ELOOP | -40 | path lookup needs more than 40 ext4 symbolic link expansions |
| EOVERFLOW | -75 | I/O interval/count overflow (29/30), path/output count exceeds isize::MAX, namespace membership identity or directory cookie exhausted during creation (27/28/48), ramfs inode identity exhausted during creation (27/28), virtio-fs enumeration cookie space exhausted (32), getcwd length arithmetic overflow, kernel log cursor overtaken by eviction, fs_stat v4 directory change generation exhausted (31), or ext4 content revision exhausted on fs_stat v6 (31) |
| EOPNOTSUPP | -95 | unknown descriptor version, unsupported flags, symbolic link creation outside ext4, direct lookup of a private ext4 name, legacy indirect access, or mutation of an immutable or append-only ext4 file |
| ECANCELED | -125 | process cancellation observed during preparation or sleeping VM/VFS lock acquisition; later I/O returns progress instead |

Path calls (27/28/34/35/36 v3/46/48/55/72) can return resolution/preparation errors in the table;
handle operations do not re-resolve names. On writable ext4, fs_stat (31)
may sleep while refreshing file metadata and can also return ENOMEM for
staging exhaustion or EIO for media or metadata errors. Ext4 stat also
returns EIO after an indeterminate checkpoint failure. These errors leave
the output unchanged. fs_truncate
(33) can also return an ext4 transaction, allocation, overflow or disk error.
fs_enumerate (32) additionally has ENOMEM/ERANGE/overlap/count errors; fs_getcwd
(36) additionally has ENOMEM/ENOENT/ERANGE/length errors. Error ordering is not an
ABI promise when multiple inputs are invalid. Both libraries expose all layouts,
flags, rights and wrappers; Rust calls are unsafe because the caller owns pointer
validity, lifetimes, synchronization and result handling. C has the same obligations.

## Device files and ioctl: call 37 (M11a)

`/dev` is a mounted device backend using ordinary path traversal and directory
cookies. Driver registration alone creates/removes device nodes; userspace
create/mkdir/remove there returns EOPNOTSUPP (-95). File opens (27, DIRECTORY
clear) also accept device nodes. Each independent open funds a private stream;
threads or reduced-right handles sharing an open share consumption. Every operation
checks its invoking handle's rights. Close removes authority from the table while
pinned calls finish; process termination cancels sleeping calls before reclamation.
Removal prevents new opens and new read reservations; a reused name never redirects
an existing handle. A lookup racing removal can return ENOENT or ENODEV (-19).
There is no physical device in normal M11a images; the mock is qualification-only.

Calls 29/30 require offset 0 for devices, otherwise ESPIPE (-29), including
zero-length requests. Device writes return EOPNOTSUPP (-95); TRUNCATE rights
cannot be acquired. The kernel log delivers a byte stream with finite EOF and explicit eviction reporting. See [M22 kernel log replay](#m22-kernel-log-replay). Fixed-size record reads require a multiple of the device record
size, otherwise EINVAL (-22). A zero read validates handle, rights and offset,
ignores the output pointer and returns 0 even after removal. Positive reads block
without holding VM guards until data or a terminal condition exists. Successful
reads return a whole-record prefix, possibly shorter than requested. One active
consumption transaction per open prevents a concurrent reader passing a reserved
prefix. No VM guard or queue spinlock survives a wait.

Each complete output record must be resident/writable when copied (EFAULT (-14)
otherwise, no demand population). Its VM guard excludes mapping changes through
that record's commit. EFAULT/cancellation leaves uncommitted records at the head
while connected; an already committed prefix is returned instead of a later error.
Cancellation with zero progress is ECANCELED (-125). Output beyond the returned
count is unspecified. A reservation made before removal may commit its bounded
prefix afterwards. Removal alone does not revoke it; subsequent nonempty reads
return ENODEV. Unreserved records and an uncommitted reserved suffix are discarded
on disconnect. Rollback, commit, cancellation and cleanup allocate nothing.

`ioctl(handle, op, arg)` uses RAX=37, RDI=handle, RSI=op, RDX=arg; RAX returns
nonnegative success or a negative native errno. There is no fourth argument.
RCX/R11/flags and memory are clobbered as for the existing native wrappers.
`op` alone determines whether arg is zero, a scalar or a descriptor address;
unknown ops never cause an arbitrary arg to be dereferenced. Structured requests
start with `u64 size, version`; the kernel copies a fixed known input layout,
requires its exact size and version 1, and validates outputs separately. Outputs
may alias the request inputs after those have been copied. Callers synchronize
concurrent userspace access; kernel mapping guards do not own userspace bytes.

The qualification loopback `/dev/mock-events` implements these operations:

| op | arg and rights | result / commit |
| --- | --- | --- |
| 1 MOCK_POST | scalar u64 value; WRITE\|CONTROL | 0 after enqueue of `{u64 sequence, value}`; sequence begins at 1 independently per open; EAGAIN (-11) if full, EOVERFLOW (-75) on sequence exhaustion, no mutation on failure |
| 2 MOCK_GET_INFO | address of 40-byte descriptor; METADATA | 0; input size=40/version=1 at offsets 0/8, output `size,version,record_bytes,capacity,connected` at 0/8/16/24/32; record_bytes=16, capacity=64, connected=0/1; query remains usable after disconnect |

The 64-record FIFO is a per-open buffering policy, fully funded before open
publication; it does not cap device, open or process counts. POST has no pointer
or allocation and validates connectivity/cancellation before its enqueue commit.
GET_INFO reads only the 16-byte header; the remaining 24 bytes are output-only,
with no input flags or reserved fields. It snapshots connectivity and copies
under a resident VM guard. Removal can occur immediately after that snapshot.

Operation rights are checked before backend support. For example, MOCK_POST on
a regular file without WRITE|CONTROL can return EACCES before ENOTTY.
Errors for the mock controls (precedence for multiply invalid inputs is unspecified):

| errno | value | condition |
| --- | --- | --- |
| EBADF | -9 | invalid/stale handle or non-filesystem object |
| EAGAIN | -11 | MOCK_POST queue full |
| ENOMEM | -12 | GET_INFO input demand population fails |
| EACCES | -13 | invoking handle lacks the operation's required rights |
| EFAULT | -14 | GET_INFO header unreadable or complete output not resident/writable |
| ENODEV | -19 | MOCK_POST after device disconnect |
| EINVAL | -22 | GET_INFO size is not 40 |
| ENOTTY | -25 | unknown operation or any operation on regular file/directory |
| EOVERFLOW | -75 | MOCK_POST sequence identity exhausted |
| EOPNOTSUPP | -95 | GET_INFO version is not 1 |
| ECANCELED | -125 | POST cancellation before commit or cancelled GET_INFO VM acquisition |

Both native libraries provide the raw three-argument wrapper and mock descriptor/
record constants. Rust ioctl is unsafe: callers meet the selected operation's
pointer, lifetime and synchronization contract and inspect the signed result.
See [block-device ioctls](#native-block-device-ioctls-37-m29d) for disk and partition controls.

## Native input sources (M11b, ioctl call 37)

Modern virtio keyboard devices appear through normal enumeration/open as
`/dev/keyboardN` (kind 3). Numbering is boot-local discovery order; the
nonzero source ID is independent, never reused in this boot, and retained by
stale opens after removal. No keyboard syscall or character translation exists.
M14 also registers the ACPI-discovered i8042 keyboard as
`/dev/keyboard-i8042`, through these same layouts/operations. Normal `just run`
enables i8042 and supplies one virtio keyboard; focused historical profiles omit
i8042 to preserve their configured device counts, and `just qualify-m11b` supplies
two virtio keyboards. Seats are implemented by M12d below; raw opens remain
permissive development authority until M17.

Independent opens have independent funded 64-record queues. Shared/granted handles
to the same Object share one queue and consumption transaction. Open permits READ,
METADATA and CONTROL; WRITE is rejected with EACCES (-13), and other device-invalid
rights retain EINVAL. Read requires READ, offset zero and a whole multiple of 40
bytes. Zero-length reads return zero; nonempty reads block until records, loss,
cancellation or disconnection. No write/seek/truncate operation is introduced.

Every record is little endian, eight-byte aligned in the language declarations:

| Offset | Type | Meaning |
| --- | --- | --- |
| 0 | u64 | common monotonic elapsed nanoseconds, sampled at complete-report commit |
| 8 | u64 | source identity |
| 16 | u64 | report sequence, starting at 1 and shared by every record in a report |
| 24 | u16 | type: EV_SYN=0, EV_KEY=1 or EV_REL=2 |
| 26 | u16 | code: SYN_REPORT=0, Linux key/button code (0–767), or a relative axis code |
| 28 | i32 | signed payload: SYN_REPORT=0, key up=0/down=1/repeat=2, button up=0/down=1, relative delta in native units |
| 32 | u32 | Flags. Physical records and unconfigured virtual hosts report zero. Bit 2 identifies a hosted lock state. If set, bit 0 is Num Lock and bit 1 is Caps Lock. |
| 36 | u32 | observed physical modifiers after this transition |

Modifier bits 0–7 are left Shift, right Shift, left Ctrl, right Ctrl, left Alt,
right Alt, left Meta, right Meta. Caps/Num Lock toggle state is userspace policy.
Every record of an opted-in virtual report, including SYN_REPORT, carries the
same flags captured when the host submitted that report. A consumer uses the
explicit mask ahead of interpreting the key. It does not toggle its local
lock state from raw lock keys in a tagged report. SYNC still reports observed
keys and physical modifiers. The next tagged report carries the host mask
even after a reader changes or resynchronizes.
The common layer preserves duplicate value-1 transitions supplied by a backend.
The virtio backend emits 0/1. The i8042 wire has no separate repeat field: a make
code for an already observed held key is classified as typematic value 2. The
common model accepts both. The 96-byte key bitmap uses code/8 and
bit code%8. Relative sources advertise axes X=0, Y=1 and optionally wheel=8.
Buttons occupy codes 0x110–0x11f. Each complete report is validated against the
source's capabilities before committing any record. Pointer buttons do not
contribute to modifiers. Snapshots include observed held buttons and do not
accumulate relative deltas.

The ACPI power-button source, when available, appears as
`/dev/power-button`. A short press publishes KEY_POWER (116) down and up with
one SYN_REPORT, without supplying a general keyboard. Bootstrap init binds it
to the local seat. The signed-in compositor may use the press to open
Gultall Security under the normal session and lock checks.

Reports end in SYN_REPORT. Reads can split reports but never split records;
consumers must assemble through the terminator. Ordering is per source, with no
cross-source total event order. Timestamps can be equal, have a common epoch and
do not promise hardware sample time or nanosecond accuracy. The clock subsystem
selects a source satisfying monotonic, stable-rate and shared-epoch requirements;
M14 prefers the shared ACPI PM counter, with HPET as a fallback when PM
registration is unsupported. TSC is calibrated and described separately but is not
certified as a shared SMP clock merely because it can be read or calibrated.

The query/synchronization operations below use RAX=37, RDI=handle,
RSI=op, RDX=user-address and existing clobbers. The first 16 input bytes are u64 size/version;
version must be 1 and size must exactly match below. Remaining bytes are output
only, require resident writable mappings, and must be ignored on error.

| Operation | Number | Rights | Output layout |
| --- | --- | --- | --- |
| INPUT_INFO | 0x100 | METADATA | 64 bytes: eight u64 words: size, version, source, record_bytes=40, capacity=64, key_bytes=96, flags=3, committed report sequence |
| INPUT_CAPS | 0x101 | METADATA | 144 bytes: six u64 words: size, version, source, supported type bitmap (3 for keyboard, 7 for relative pointer), flags=2, reserved=0; then 96-byte supported-key bitmap |
| INPUT_SYNC | 0x102 | READ | 144 bytes: six u64 words: size, version, source, snapshot sequence, modifier bitmap, flags=2; then 96-byte observed held-key bitmap |
| POINTER_CAPS | 0x104 | METADATA | 32 bytes: u64 size at 0, version at 8, source at 16, relative-axis bitmap at 24. Keyboard sources return EOPNOTSUPP (-95). |

Flags bit 0 means connected (INFO); bit 1 means **observed state only**. Every
snapshot has that limitation. New opens begin unsynchronized: a nonempty read
returns EOVERFLOW (-75) until INPUT_SYNC succeeds. Source tracking continues even
without readers. A fresh device starts with an empty observed state; no claim is
made about host keys already held before capture begins.

Reader overflow latches loss without overwriting reserved records or report
terminators. The source keeps processing received complete reports and updating
observed state independently. An admitted read can finish its reserved prefix;
subsequent reads return EOVERFLOW until synchronization. INPUT_SYNC serializes
with reads on that open, snapshots a complete report boundary and discards queued
records through that boundary only on success; later queued reports survive.
Copying holds no source/queue spinlock or source membership lock. If more queue
loss occurs during copying it returns EAGAIN (-11) without resetting consumption;
removal returns ENODEV (-19) without resetting it. Both require ignoring output.
A successful sync clears only this subscription's loss. Output faults likewise
preserve its queue/loss; cancellation returns ECANCELED (-125). Close, rollback,
finalization, delivery and cancellation cleanup allocate nothing. A detected
ELAN pointer framing gap also latches loss on its subscriptions and clears the
source's observed held buttons. Its seat requires fresh synchronization.
Recovery publishes no button edge from the malformed frame.

**Transport limitation:** standard virtio-input may silently discard a report
when eventq buffers are insufficient. Per-reader loss recovery cannot reconstruct
such events, detect every missing key release, or certify current physical state.
The driver replenishes the funded eventq and resumes delivery after exhaustion;
it does not synthesize SYN_DROPPED for loss it cannot observe. A state query returns
kernel-observed state, which can remain stale. Kernel/consumer lock-toggle policy
must not mistake that snapshot for hardware recovery. This limitation was
explicitly accepted by the founder during M11b implementation.

Unknown operations return ENOTTY (-25) without dereferencing arg; mock operations
are unsupported on keyboard streams. Invalid/stale handles return EBADF (-9),
insufficient rights EACCES (-13), bad size EINVAL (-22), unsupported version
EOPNOTSUPP (-95), bad/nonresident output EFAULT (-14), allocation failure ENOMEM
(-12). Existing stream offset/length and partial-prefix rules continue unchanged.
Malformed completions, configuration changes, invalid/overlong unfinished reports
or device-reset-required status disconnect the source, remove its node and wake
readers. Already admitted reads retain their reserved prefix as in M11a; new
nonempty reads prefer ENODEV over queued data/loss. No runtime reset recovery or
physical hotplug implementation is claimed. DMA backing is retained by the boot
owner, including when reset cannot prove quiescence. The i8042 backend has no
DMA. Capture overflow, parity/timeout or lost report framing disconnects the
affected source, unregisters it and withdraws seat state. On a dual-port
controller the routes can still drain bytes so the sibling port can progress.
The M20 physical input drivers retain the device-directory location from
registration so removal and reader notification need no new allocations.
The permanent workers remain boot-owned. The M20 desktop can expose separate
keyboard and TrackPoint streams, and an ELAN trackpad stream. The two pointer
streams emit ordinary relative reports. ELAN advertises axis bit 8 and emits
signed relative wheel events (code 8) during a two-finger vertical swipe with
the physical button released. Holding that button retains primary-contact
pointer motion when a second contact is present. An upward swipe produces
positive wheel values and a downward swipe negative values. The compositor
can reverse touchpad wheel direction as a presentation preference. This uses the existing relative
axis bitmap and event layout. Virtio HID's advertised legacy gear releases are
consumed by the transport when the device advertises a relative wheel axis.
The native report retains the relative detent. AUX-tagged bytes cannot enter keyboard
reports. Initial and synchronized state reflects observed input.
Caps/Num hardware LED output uses M14's approved `INPUT_SET_LEDS` extension
documented below; lock-toggle policy remains in userspace.

Both native libraries provide matching PointerCaps/InputInfo/InputCaps/InputState/InputEvent
layouts, operation constants and typed ioctl wrappers (Rust wrappers are unsafe
because output residency remains a caller obligation). Existing raw call 37,
filesystem descriptors, register assignments and clobbers are unchanged.

### Graphics device ioctls (M16)

Enumerate device nodes under `/dev`, open a candidate with call 27, and
query with call 37. QEMU virtio-gpu entries are named `graphics-xxxxxx` using
their PCI location. Graphics streams can carry METADATA, READ, WRITE and CONTROL.
In the production profile, [bootstrap init](#m17-graphics-open-and-startup-grants)
opens streams and passes them through startup grants. The explicit legacy
graphics diagnostic profile permits direct stream opens. Read and write on a
graphics stream return EOPNOTSUPP at offset zero and ESPIPE at other offsets.
Acquiring a graphics lease grants no console/input authority.

These operations use the call 37 register convention RAX=37, RDI=file handle,
RSI=operation, RDX=argument. RAX returns zero on success unless specified below,
or a negative errno.
RCX and R11 are clobbered as usual. ACQUIRE and RELEASE take immediate zero in
RDX. INFO and PRESENT use the following little-endian u64 descriptors.

| Operation | Number | Rights | Argument |
| --- | --- | --- | --- |
| GRAPHICS_INFO | 0x300 | METADATA | 72-byte descriptor, first 16 bytes input |
| GRAPHICS_ACQUIRE | 0x301 | WRITE and CONTROL | 0 |
| GRAPHICS_PRESENT | 0x302 | WRITE and CONTROL | 48-byte input descriptor |
| GRAPHICS_RELEASE | 0x303 | WRITE and CONTROL | 0 |
| GRAPHICS_PRESENT_REGION | 0x304 | WRITE and CONTROL | 64-byte input descriptor |
| GRAPHICS_PANEL_BRIGHTNESS | 0x305 | WRITE and CONTROL | Immediate brightness, 1–10000 hundredths of a percent |
| GRAPHICS_PANEL_LID_LOCK | 0x306 | WRITE and CONTROL | Immediate lid lock policy, 0 off or 1 on |

| Offset | INFO | PRESENT |
| --- | --- | --- |
| 0 | size=72 | size=48 |
| 8 | version=1 | version=1 |
| 16 | observed geometry generation | expected geometry generation |
| 24 | connected (0 or 1) | userspace pixel address |
| 32 | width in pixels | exact frame byte count |
| 40 | height in pixels | flags=0 |
| 48 | stride in bytes | |
| 56 | frame byte count | |
| 64 | format=1 (BGRX8888) | |

All INFO output must be resident and writable. Ignore it on error. On a valid
disconnected or temporarily invalidated adapter, INFO succeeds with connected
and geometry fields zero, and retains the current geometry generation. The
snapshot can become stale before the next call. Pixels must remain resident and
readable until PRESENT returns. The kernel copies the entire frame under one
VM guard before making it eligible for submission, then releases the guard.
Applications coordinate concurrent writes if a coherent source frame is needed.
Rows are tightly packed, with B, G, R, and ignored X bytes for each pixel.
DMA uses separate driver-owned backing with X initialized to zero.

GRAPHICS_PRESENT_REGION uses the same register convention, lease and
completion/error contract as PRESENT. Its first 48 bytes have the PRESENT
layout with size=64. Offsets 48, 52, 56 and 60 hold little-endian u32 x, y,
width and height. Coordinates are zero-based. Empty or out-of-mode rectangles
return EINVAL. The address and exact frame byte count still describe the
full-mode layout. Only selected bytes must be resident and readable, and the
full numerical interval must be a valid user range. The caller keeps the
descriptor and selected bytes stable until return. No copy is submitted on
EFAULT. The successful operation uploads and flushes the rectangle while
preserving previous pixels outside it. Use full PRESENT to establish an image
when acquiring or recovering a lease. The backend initially initializes
scanout to black. Each call is serialized with other presents on that adapter.
On virtio the synchronous return follows the device fence. On the fixed-mode
firmware framebuffer it follows the last write-combining store fence.

An independent open competes for exclusive presentation. Handles derived from
the same open share its lease and present serialization. A failed acquire
publishes no lease. Failed user copy submits no frame. RELEASE is idempotent
when the open has no current lease. Last close initiates allocation-free
retirement after its pinned syscall references drain. Retirement excludes new
acquisition until the worker has disabled scanout and detached backing or taken
the adapter offline, or until the firmware worker has handed the aperture
back to the text console. A display-change event invalidates the old lease and
advances the generation. Later acquisitions use newly queried geometry. An old
open's RELEASE or last close cannot remove a new lease.

Handle/type checks return EBADF (-9), and missing rights return EACCES (-13).
After generic handle and rights checks, unsupported backend operations return
ENOTTY (-25) without copying RDX. Descriptor copy precedes size (EINVAL, -22)
and version (EOPNOTSUPP, -95) checks. Copy failure returns EFAULT (-14) or
ENOMEM (-12) for demand funding. Nonzero flags or immediate arguments are
EINVAL. ACQUIRE checks for a failed adapter
(ENODEV, -19), then an active or retiring lease (EBUSY, -16). It returns
ENODEV when no scanout is connected, EAGAIN (-11) while geometry is being
refreshed, and ENOMEM when backing cannot be fully funded or
exceeds the virtio PCI queue's scatter-descriptor capacity. The firmware
backend reports EBUSY while the startup splash still owns the aperture. PRESENT checks connection,
generation (EAGAIN), current geometry, exact length (EINVAL) and lease
ownership (EACCES) before copying pixels (EFAULT on invalid/unmapped input).
Wait cancellation is ECANCELED (-125). Lease identity exhaustion is EOVERFLOW
(-75). Malformed or error device completions return EIO (-5). A command
deadline returns ETIMEDOUT (-110). A failed transport takes the adapter offline.

The M44b panel operations require the active firmware graphics lease on the
shared open. They have no user memory input or output and allocate no memory.
BRIGHTNESS selects the PWM level rounded to the nearest supported duty with a
minimum of one active tick. While the lid blanks the panel, it updates the
selection for restoration. LID_LOCK returns 1 when a closure is latched for
the lease, otherwise 0. Disabling the policy leaves any pending latch in
effect. Firmware graphics retirement clears the framebuffer before releasing
the latch. The kernel serializes both operations with firmware lid and Fn
brightness events. Neither operation sends a session lock request.
They return ENODEV (-19) for a missing panel backend or virtio graphics,
EACCES (-13) when the open lacks the active lease, EINVAL (-22) for an
out-of-range argument, and ECANCELED (-125) when the caller is retiring.
BRIGHTNESS can also return EAGAIN (-11) while firmware PWM registers fail
validation. Both the native C and Rust wrappers use these immediate arguments.

After submission, cancellation or failure can leave a partially updated
image. Physical refresh timing and tear-free updates are outside this contract.
Cancellation releases the syscall wait. The virtio worker retains DMA ownership
until completion or reset. A failed reset quarantines the outstanding DMA
storage and prevents reacquisition. The firmware worker uses the kernel-owned
framebuffer reservation with CPU writes. Both native libraries expose the same
layouts and operations for either backend.

### Input indicators (M14 approved extension)

`INPUT_SET_LEDS=0x103` uses call 37 with `RDI=handle`, `RSI=0x103`,
`RDX=immediate desired mask` (**not a pointer**): Num Lock bit 0 (=1),
Caps Lock bit 1 (=2); all other bits must be zero. It requires CONTROL on a
raw input open (kind 6) or OUTPUT on a seat subscription (kind 10). No descriptor,
size/version, pointed-to output or additional memory lifetime requirement exists.
RAX returns the number of supported sources that accepted the request (0 is
valid). Normal syscall RCX/R11, flags and wrapper memory clobbers apply.

The kernel transports desired bits only; userspace owns lock policy. A raw open
addresses one source; a seat addresses its bound, connected sources under
membership serialization. Unsupported sources (currently virtio-input) and
disconnected seat bindings are skipped. i8042 accepts one coalescing desired
mask without allocating or retaining caller memory. Successful submission does
not certify hardware completion; a newer accepted mask may supersede it.
Completion is asynchronous/best effort. Controller-busy/ACK deadlines are 500ms
per attempt and each byte permits at most three transmissions after explicit
RESEND. Timeout, exhausted RESEND or command-error replies disable LED commands
until reboot and produce a driver diagnostic, preserving scan delivery. Capture
loss/parity/overrun still retires input under the existing transport contract.

Multi-source submission is not atomic. On the first backend/lock error, stop;
return an already accepted positive count, otherwise the negative errno. Earlier
submissions are not rolled back. Binding traversal order is unspecified. Retrying
the latest desired mask is safe. A terminal seat returns ENODEV at admission;
a later concurrent stream failure does not cancel an admitted request. M17 domain
revocation must provide its separately required stronger exclusion. There is no explicit seat deletion while references remain. An unbound/rebound
source is not automatically initialized from a seat-wide lock state.

Errors: EBADF (-9) invalid/wrong-kind handle; EACCES (-13) missing CONTROL/OUTPUT;
ENOTTY (-25) ioctl on a non-input object; EINVAL (-22) mask bits outside 0..1
(before any submission); ENODEV (-19) disconnected raw source, failed capture or
terminal seat; EIO (-5) i8042 commands previously disabled; ECANCELED (-125)
cancelled sleeping-lock acquisition; EOVERFLOW (-75) accepted-count overflow.
Handle/authority checks precede mask validation. No EFAULT/ENOMEM results arise
from this immediate operation. Both C/Rust `input_set_leds` wrappers take the
mask as an integer. An OUTPUT-only subscription need not synchronize and cannot
read or query input without CONSUME.

## Calls 71 and 72 — native process identity and path access

Call 71 ignores its operands and returns the current native process ID in
RAX. All threads of the same process share this boot-local ID. It is an
identifier with no handle rights. The call accesses no user memory and
cannot return an error.

Call 72 takes a counted path address in RDI, its byte length in RSI, and the
native access mask in RDX. Mask bits are 1 for read, 2 for write, and 4 for
execute. A zero mask checks lookup alone. Relative names resolve from a
retained snapshot of the caller's working directory. The VFS follows
ordinary symbolic links and checks namespace and ACL policy using the
caller's current subject. A write check also requires a writable location.
Success returns zero. It conveys no handle or reservation. A later access
or executable admission independently checks its full policy and may fail.

Keep the counted path readable through return and synchronize mutations
to its storage. An empty path returns ENOENT (-2). Embedded NUL, unknown
mask bits or a missing filesystem context return EINVAL (-22). A byte count
above `isize::MAX` returns EOVERFLOW (-75) before validating or copying the
path range. Invalid user ranges return EFAULT (-14), allocation failures
return ENOMEM (-12), and cancellation returns ECANCELED (-125).
The resolution and preparation errors in
[Common filesystem errors](#common-filesystem-errors) apply, including missing
components, ACL or namespace denial (EACCES -13), ENOTDIR, ELOOP, and backend
lookup errors such as EIO and ENAMETOOLONG. The final VFS policy check can
return EACCES or EROFS (-30) for a write check on a read-only location.
RAX holds the result and the call writes no output memory. The normal syscall register,
flags, and wrapper memory clobbers apply. The C and Rust libraries expose
both operations with the same operands and outcomes.

## Call 73 — hosted process identity

RDI zero returns the caller's positive hosted process ID in RAX, shared by
all threads. This form always succeeds. A nonzero RDI selects a process
completion handle with WAIT rights and returns that process's hosted ID,
including after exit. A missing handle or incorrect kind returns EBADF
(-9). Denied access returns EACCES (-13). No user memory is accessed.
The C and Rust wrappers are `gultall_hosted_pid` and `hosted_pid`.

The kernel reserves a number in 1 through INT32_MAX before publication
and retains it for the lifetime of the process and any completion references.
The number grants no rights. Call 71 and native wait records retain their
independent 64-bit IDs.

## Call 74 — synchronize shared file mappings

RAX=74, RDI is a page-aligned user address, RSI is a positive byte length,
and RDX must be MS_SYNC=4. Other argument registers are unused. RAX returns
zero or a negative errno. The standard RCX/R11, flags and wrapper memory
clobbers apply. No userspace argument memory is read or written. The kernel
rounds the range up to pages and requires it to stay within a single shared
file admission. Adjacent protection splits of that admission are allowed.

The operation waits for native ext4 journal durability for changes captured
in the range. Pages wholly past EOF have no file bytes to publish. An ext4 transaction can also make other data durable. If
writers race the capture they can leave further changes pending. Coordinate
writers when persistence of a specific update matters. Concurrent unmap
can remove the address, but cannot change the original file and byte range
after synchronization pins its backing.

EINVAL covers invalid flags, alignment, address interval or zero length.
EOVERFLOW covers length rounding. ENOMEM covers a hole in the interval or
transient allocation failure. EOPNOTSUPP covers other region kinds or
multiple admissions. ECANCELED can occur before or during synchronization.
ENOSPC can occur when committing a sparse hole, E2BIG can occur if the
filesystem cannot fit that update in a journal transaction, and EIO includes
delayed or indeterminate device failures. In a multi-page call an earlier page can
have committed before a later page returns an error. Dirty data stays owned
by ext4 across unmap and process exit. Call 61 itself has no durability
guarantee.

## Call 38: explicit process spawning (M12a)

RAX=38, RDI points to a versioned spawn descriptor; RSI/RDX are ignored.
The supported size/version pairs are 88/2, 128/3, 152/4, 160/5, 168/6, 96/7,
and 168/8. All layouts share the version-2 field prefix described under
[Process environments](#process-environments-m13b). A readable header with a
retired or unknown size/version pair returns EINVAL before the descriptor body
is read. An unreadable 16-byte header returns EFAULT.

A counted path follows existing VFS rules;
relative paths use a retained snapshot of caller cwd. Child cwd is independent.
Each argument entry is two u64 words `address, bytes`; embedded NUL is EINVAL.
Zero-length arguments permit a null address. Each grant entry is two u64 words
`parent_handle, rights`. Empty arrays permit null pointers. All arrays, strings
and descriptors must be resident/readable during their snapshot; no demand
population occurs. Caller must synchronize concurrent input modification; the
snapshot need not be atomic across input ranges. Child receives independent
copies of all strings and child-local handles in the requested order. A
shebang or registered launch rewrites argv as specified below.
No unselected handle is inherited. Grants retain the source object or open
instance, with [input-domain derivation](#call-38-and-startup-version-4) for
domain-bound grants. Duplicate grants are permitted. Requested rights must be
a subset of the source handle's rights. Valid masks: mutex/semaphore/endpoint
7, directory 3, filesystem/device open 63, input manager 25, seat control 27,
subscription 28 (including M14 OUTPUT), read pipe 1, write pipe 2.
For seat kinds the source additionally needs DELEGATE even for zero-rights grants.
No thread/completion export is supported. Bindings
and unlink authority attached to publication handles do not cross the boundary.

Success returns a positive WAIT-only process completion handle (object type 7).
This is not a process ID or terminate authority. No output buffer is written.
All preparation is fallible and private; queue insertion under parent process
state, calling thread park and target run-queue locks commits both handle and
child. No failure is returned after publication. Concurrent close that wins
before grant acquisition yields EBADF; acquisition that wins pins the same
object and any RECEIVE authority across later source close. Failed construction
uses the preemptible reaper; wait for reaping before measuring recovery.

Errors: EFAULT for invalid/nonresident descriptor or counted input; EINVAL for
size/version/flags, multiplication/range arithmetic, embedded argument NUL or
invalid masks/path; EBADF for missing/stale grants; EACCES for rights beyond a
source handle or a process-local endpoint RECEIVE grant; EPIPE (-32) for an endpoint whose RECEIVE authority is already
closed; EOPNOTSUPP for unsupported grant types/ELF features; ENOEXEC for
malformed ELF or a malformed/unsupported shebang; ENOMEM for backing,
identities or address placement; ECANCELED for VM/caller/process cancellation.
Executable lookup preserves VFS errno (including
ENOENT, ENOTDIR, EISDIR, ELOOP). The kernel acquires an immutable version or
stages the executable in private memory without retaining the process VM
guard. Disk read failures during launch return EIO. For
virtio-fs, the kernel reads the entire observed file length from one retained
regular inode using a read-only host open. Concurrent host writes may affect
the collected bytes. Growth beyond the observed length is ignored. A short
reply or transport failure returns EIO, other VFS errors propagate, and a size
that cannot be represented in staging returns EOVERFLOW. Allocation, transfer
and validation failures discard the staged bytes before child publication.
Validation and mapping use the same completed private image, and the child
does not read from the executable's host source.

### Shebang dispatch (M31e)

All call 38 layouts recognize `#!` at offset zero of the acquired executable.
The directive must fit in the first 256 bytes, including LF if present.
LF, CRLF and EOF in that range terminate the directive. Spaces and tabs
outside the fields are ignored. The first field is an absolute VFS
interpreter path. Remaining text, trimmed at the ends, is one optional
literal argument. Embedded NUL or CR, a missing or relative interpreter
field and an overlong directive return ENOEXEC. A single interpreter hop
is supported. The interpreter must be a supported native ELF image, and
a second shebang returns ENOEXEC. VFS lookup and transfer errors propagate
from either file, including ENOENT for a missing interpreter.

The startup argc and argv become
`[interpreter, optional_argument, script_path, original_argv[1..]]`.
The original argv can be empty. The script path retains the exact bytes
supplied in the spawn descriptor, including relative spelling. Empty
operands in the original argv tail survive. Grants, job membership,
filesystem context, environment and streams follow the original launch
plan. The interpreter reopens the script through its ordinary VFS access,
so concurrent pathname or content changes can affect what it reads. The
interpreter ELF itself is mapped from the same version that was validated.
Any selection, acquisition, staging, argument allocation or validation
failure precedes publication.

The descriptor and startup layouts, registers, clobbers, result and memory
safety requirements are unchanged. The C and Rust wrappers expose the same
call for both native ELF and shebang launch.

Validation order is descriptor, path/argument/grant-table
snapshots, individual argument snapshots, environment snapshot/validation (v2),
VFS image acquisition/ELF validation/construction, standard stream resolution (v4),
grant acquisition in index order, startup backing, completion-handle preparation,
then commit admission. Each phase may return ENOMEM. Source rights-subset checks
precede type/mask checks, so an invalid excessive mask can return EACCES. Errors
before a later phase take precedence; a ready child does not mask input errors.

Call 1 now records its low-32-bit RDI status before sibling cancellation. Last
ordinary thread_exit supplies its status if no process-terminal cause was
recorded. The first committed terminal cause wins. Faults/OOM publish abnormal
kinds, never normal zero. Process completion publishes only after thread
quiescence and resource reclamation, retaining only completion state. A process
completion handle does not retain its dead address space. Bootstrap init is
critical: any whole-process exit/crash, including normal zero, is a fatal kernel
error. Ordinary parent death does not undo a previously committed spawn.

### Calls 75–76 and registered executable formats (M48a)

Ordinary call 38 spawns under a signed-in account recognize registered
binary prefixes at offset zero. Native ELF magic and shebangs take priority,
including malformed instances. Otherwise the longest matching prefix wins.
Without a match the usual ELF validation applies. The registry does not
participate in boot, service, explicit login, installer or broker witness
selection. A process started through Run As can use ordinary spawn with
its effective account.

**Call 75** installs or removes a rule for this boot across all accounts.
Only an effective Administrator principal may change the registry (EACCES
before reading arguments). RDI points to seven consecutive u64 words.
RSI and RDX are ignored.

| Byte | Field |
|---|---|
| 0 | Descriptor size 56 |
| 8 | Version 1 |
| 16 | Operation 1 to add, 2 to remove |
| 24, 32 | Address and byte count of a literal binary signature, 1–32 bytes |
| 40, 48 | Address and byte count of an absolute launcher path without NUL, both zero for removal |

Keep all inputs readable, resident and stable during the call. The kernel
copies them and retains no user addresses. Invalid fields, reserved signatures
beginning with ELF magic or `#!`, and relative paths give EINVAL. Exact
duplicates give EEXIST, removing an absent signature gives ENOENT. Success
returns zero. Launcher lookup occurs at spawn, so administrators should
choose paths under their control. A locked index serializes insertion,
removal and selection. Selection retains the chosen path through concurrent
removal. No registry lock covers filesystem access, user copies or allocation.

The original file requires execute and read access. The launcher is opened
under the caller's authority with the usual interpreter and quarantine
checks. It must be a native ELF, static or dynamic. No second dispatch or
shorter match is attempted on failure. Standard spawn errors apply, including
ENOENT for a missing launcher and ENOEXEC for recursive formats. The child
gets `[launcher, requested_path, original_argv[1..]]`, even with an empty
original argument list. The normal environment, grant, stream, job,
cancellation and transactional publication rules apply. The requested path
is a display name. Use call 76 for the matched content.

**Call 76** takes an unsigned byte offset in RDI, writable destination in
RSI and capacity in RDX. It returns the number of bytes copied, clipped
at EOF, or zero at or beyond EOF or for zero capacity. Only the launcher
process and its threads have this view (otherwise ENOENT). The kernel
retains the very same staged bytes or executable snapshot used for matching
until process destruction. Reads have independent offsets and no write
operation. The view is never inherited. Keep the destination resident,
writable and exclusive during the call. Discard its contents on error,
including a partial copy before a fault, cancellation or filesystem error.

Both calls use the common RAX result and syscall clobbers (RCX, R11,
flags and memory). EFAULT indicates inaccessible user storage, ENOMEM
indicates exhausted backing and ECANCELED indicates cancellation or process
teardown. Snapshot reads also propagate VFS errors. C uses
`gultall_format_update` and `gultall_format_read` in
[`gultall_format.h`](../payloads/lib/gultall_format.h). Rust uses
`format_update(signature, Some(path))`, `format_update(signature, None)`
and `format_read(offset, output)` in [gultall.rs](../payloads/lib/gultall.rs).

### Lazy executable pages (M39d)

An ordinary native launch from a snapshot-capable file validates the ELF and
reserves its load ranges against a single pinned version. Later modifications,
renames and unlinks cannot change the running image. Authorized first access
loads a private page, preserving ELF protections and zero fill. Static ELF
addresses remain usable for synchronous syscall copies, including calls that
require resident buffers. This does not implicitly populate anonymous demand
buffers for resident-only calls. A copy that cannot populate its buffer uses
the call's existing copy error.

Allocation failure on a userspace demand fault in an ELF mapping terminates
the process. Call 39 reports kind 3, status 0 and detail 0. An illegal access
or a failed executable disk read reports kind 2 with page-fault vector 14.
Header read failures occur before publication and report the existing VFS
error. A syscall copy that cannot page in a static ELF buffer reports its
existing copy error.

If process termination wins during a user page-in, the selected terminal
cause governs the wait result. The kernel unwinds the page-in before
retiring the task and emits no fault event for that cancelled operation.

An ext4 executable lease pins the opened inode, including when its
pathname is replaced or unlinked. While leased, file writes, append and
truncate return ETXTBSY (-26) even through descriptors opened before the
launch. Writable shared mapping admission also returns ETXTBSY. Launch
applies the same exclusion while writable shared admission or pending
mapped pages pin that inode. Normal process exit releases the lease before call 39 completes; a
crashing process's exact-image digest worker releases its bounded lease pin
as soon as hashing finishes, independently of process completion and crashd
delivery. Ordinary rename and unlink still apply. A fresh launch resolves
the replacement. Privileged broker witnesses preserve their exact eager
capture, and mutable virtio-fs execution uses private staging. No registers,
descriptors, clobbers or completion kinds change.

### Calls 39–40: wait and monotonic clock

Syscall 39, `process_wait`: RDI points to the following 64-byte descriptor. All
fields are little-endian u64, with no implicit padding or userspace pointers of
host-dependent width. RSI/RDX are unused and ignored.

| Offset | Field | Contract |
| --- | --- | --- |
| 0 | size | Exactly 64. |
| 8 | version | Exactly 1. |
| 16 | flags | Bit 0 = FINITE_DEADLINE; all other bits zero. |
| 24 | handles | Address of ordered u64 process-completion handles. |
| 32 | count | Handle count; duplicate entries are permitted. |
| 40 | deadline_ns | Absolute monotonic nanoseconds if finite; otherwise must be zero. |
| 48 | result | Address of a writable, resident 64-byte result. |
| 56 | reserved | Zero. |

Success returns RAX zero and writes this complete 64-byte result, all u64 words:

| Offset | Field | Contract |
| --- | --- | --- |
| 0 | size | 64. |
| 8 | version | 1. |
| 16 | index | Selected index in the copied handle array. |
| 24 | process_id | Nonreused child process identity; no authority. |
| 32 | kind | 1 = normal exit; 2 = userspace fault; 3 = demand-memory exhaustion; 4 = other kernel termination. |
| 40 | status | Zero-extended u32 code for normal exit, 130 for job interruption (kind 4, detail 3), otherwise zero. |
| 48 | detail | Zero for normal exit and OOM. Faults report the x86 exception vector. For kind 4, 1 = rejected user return state, 2 = other kernel termination, 3 = console job interruption. |
| 56 | reserved | Zero. |

The terminal object has one release-published PENDING-to-COMPLETE transition,
after which identity, kind, status and detail never change. Acquire-readers see
the whole record. Waiter membership is separate mutable bookkeeping; no wait
claims, acknowledges, clears or otherwise consumes terminal state. Duplicate
handles and independent concurrent waiters, including threads waiting on the
same object with different deadlines, are supported. Each can obtain the same
terminal result repeatedly until it closes its handle. All handles are validated
and pinned before observation; no lookup by numeric process identity is allowed.

**Observation and deadline ordering:** a decision pass first samples monotonic
time T, then acquire-loads each pinned terminal object in input-index order,
stopping at the first COMPLETE record. That completion wins even if the deadline
was already expired at entry, or expires during the pass. If none is observed
and the finite deadline is <= T, select timeout. Otherwise register/retain wait
notifications and repeat a decision pass before parking. A wake from either a
timer or completion only requests a new pass; it does not itself choose the
result. On wake repeat the same time-sample/ordered-observation procedure.

The pass is preemptible and is not a simultaneous snapshot of all objects.
If a lower-index object completes after its acquire-load, a later-index observed
completion may win. Objects already COMPLETE before the pass are therefore
selected in lowest-index order, including duplicate handles. Completion racing
an expiring deadline wins if observed in that pass; if publication occurs after
that object's load and no completion is observed, a timeout selected from T is
allowed. There is no subsequent rescan after selection just to change that
decision. In particular, a timeout can be returned while a child that raced the
pass is now complete; the next wait observes it. A pending notification does not
override an already selected outcome. These observation rules, not notification
delivery order or the timer interrupt's arrival order, arbitrate the race.

An empty handle array with a finite deadline is a blocking timer wait; it permits
a null handles pointer. Without a finite deadline an empty array is EINVAL.
The finite empty wait uses task-owned signal and timer storage and requires no
allocation. The result mapping must still pass the same writable preflight.
Preallocate registration state before parking; use completion-local condition
locks to register each waiter and recheck terminal state under that lock, then
repeat the decision pass. Completion publication detaches/wakes registered
observers in bounded atomic steps. Timer and completion wakeups use the existing
parking handshake; notifications occurring between the recheck and actual park
must prevent sleeping. Timeout, cancellation and successful return remove all
registrations before freeing their storage. Pins and registration nodes remain
owned by that call until cleanup; concurrent close cannot invalidate them.
No process-count-sized traversal runs with interrupts disabled, and no global
wait/termination execution lock is introduced.

**User-memory safety:** snapshot descriptor and handle-array bytes, checking all
range arithmetic before access. Prepare storage, pin all handles and preflight
the entire output mapping using the caller Space's existing resident/VM guard;
release the VM guard before blocking. Never retain a raw user pointer or mapping
reference across a wait. After selecting a result, copy the immutable terminal
record into kernel-local storage, reacquire the resident/VM guard and revalidate
the entire 64-byte writable output before writing any byte. Hold that guard
through the full copy so concurrent release/remapping/permission changes cannot
invalidate it; release it before returning. If the address was remapped between
preflight and final validation, the current valid writable mapping receives the
output. A lost/nonresident/read-only mapping yields EFAULT. No demand population
or allocation is attempted while holding the final copy guard. Concurrent user
writes to the buffer are the caller's synchronization responsibility; output is
not an atomic snapshot for other userspace threads.

Errors return a negative errno and do not write result memory. ETIMEDOUT
means the selected timeout; EBADF means an unknown/stale/wrong-type handle;
EACCES means missing WAIT rights; EFAULT means invalid/nonresident input or
output mappings; EINVAL means bad size/version/flags/reserved, overflow, invalid
indefinite deadline fields or an indefinite empty set; ENOMEM means preparation
or waiter/timer backing exhaustion for waits with handles; ECANCELED means
caller termination observed before output commitment. Validate descriptor,
snapshot inputs, validate/pin all
handles in index order, preflight output and prepare waiting resources before
deciding ready/timeout. Errors in those phases take precedence over readiness
or expiration. After selection, final output validation or cancellation can
still fail: the terminal object is unchanged, no event is consumed, and retry is
valid. There is no fallible operation after the final validated output copy
begins. Final copy commitment uses existing VM-copy/cancellation ordering; a
termination after commitment need not let the caller observe its return.

Syscall 40, `monotonic_time`: no inputs; RDI/RSI/RDX are ignored. RAX returns the
full unsigned u64 count of nanoseconds since the kernel monotonic clock's
boot epoch, shared across CPUs, nondecreasing and using the same domain as wait
deadlines and input timestamps. It has no errno return; clock initialization is
a kernel bootstrap prerequisite. Resolution is platform-dependent, and successive
reads may be equal. This clock does not wrap during a supported boot lifetime;
representational exhaustion is a fatal clock error rather than a silent wrap.
Callers check addition overflow when forming deadlines. Neither clock adjustment
nor local-time presentation changes this domain. Both calls preserve the usual
native syscall registers except RAX, RCX, R11 and flags clobbered by the existing
syscall convention; compiler wrappers also declare memory effects as appropriate.
This does not introduce wall-clock time or local-time policy. See the C and Rust descriptor/wrapper libraries for matching layouts.


## Process startup and grants (M12a)

Initial process entry receives RDI pointing to a versioned startup record and
RSP at the aligned initial stack top with no return address. The supported
records are [version 3](#process-environments-m13b) and
[version 4](#call-38-and-startup-version-4). Each starts with the little-endian
u64 words `size, version, flags=0, argc, argv, grant_count, grants, reserved=0`.
The kernel chooses the startup mapping through the ordinary VM allocator
after ELF reservations. There is no implicit handle inheritance.

`argv` points to argc child-local u64 pointers followed by a null pointer; each
entry points to a child-owned NUL-terminated byte string. Even argc zero supplies
an argv array containing its null sentinel. `grants` points to grant_count
24-byte records, each `handle, type, rights` as u64 words, in exactly the spawn
descriptor's grant order; for zero grants the pointer is zero. Type identifiers
are mutex=1, semaphore=3, endpoint=4, directory=5, filesystem-open=6, matching
the native object ABI. The kernel derives type and rights from the object and
actual installed child handle, never from a role name supplied by init. Device
opens use filesystem-open type; device class/capabilities are queried through
existing file/ioctl operations if the receiving program requires them.

All startup storage belongs to the child and survives parent buffer changes,
parent exit and source-handle close. Startup records, arrays, grant metadata and strings are writable. All startup mappings are
non-executable. Lifetime
is the process lifetime unless the child explicitly releases their VM regions.
There is no fixed startup-page, argument-count or grant-count capacity. Fully
initialize every record/string/handle before runnable publication. Both language
libraries expose and validate record size/version/flags/reserved and lengths
before program startup; entry shims preserve RDI through their SysV call setup.
Bootstrap gives init argv `["init"]`. Environment variables remain outside M12a;
M13 reuses this string-argument spawn API.

Each service's ordered `grants` array is part of the receiving program's documented
interface, not a set or an unordered name map. The existing `name` in JSONC
selects an init-local authority source; its position selects the program role.
The contract for the initial programs is:

| Program | Ordered roles / required types and exact rights |
| --- | --- |
| init (kernel bootstrap) | 0: system directory, type 5, rights 3; 1: session directory, type 5, rights 3; 2: input manager, type 8, rights 9. |
| ipc_coordinator | 0: system directory, type 5, rights 3; 1: session directory, type 5, rights 3. |
| ipc_worker (either named service) | 0: system directory, type 5, rights 1; 1: session directory, type 5, rights 1. |
| keyboard | 0: default-seat subscription, type 10, rights 4. |
| shell | 0: default-seat subscription, type 10, rights 20 (CONSUME plus OUTPUT); 1: default-seat-control, type 9, rights 10 (SUBSCRIBE plus DELEGATE). |
| filesystem, filesystem_rust, A/B/C | No grants. |

The receiving program validates the exact expected count, each slot's type and
rights before using any grant; reject missing, extra, reordered incompatible or
overprivileged grants with a diagnostic and nonzero exit. Same-type/same-right
objects cannot be distinguished by these checks: assigning the intended system
versus session directory remains init's responsibility. Kernel metadata asserts
object type and installed rights, not the semantic role of an object. Additional
test programs define their own ordered contracts, including device capability
checks where relevant, and validate them in guest code.

Init resolves system/session from its validated bootstrap grants and default-seat
from the seat it creates using its bootstrap manager. The default-seat name
accepts exactly rights 4 (CONSUME) or 20 (CONSUME plus OUTPUT) and creates a
new subscription at each launch/respawn. Init retains control rights 27 and a
parent subscription with the requested rights plus DELEGATE; it grants only the
explicitly configured rights to the child.
The M15d `default-seat-control` name accepts exactly rights 10 and borrows init's
existing control handle; it is never replaced by a subscription. Grant array
order determines startup slots. The normal shell requires subscription then
control. Before each external foreground spawn, shell creates a subscription
with rights 12, passes only CONSUME (4) as child slot 0 (type 10), and closes
its private temporary handle after spawn success or failure. Children receive no
OUTPUT, SUBSCRIBE or DELEGATE. Programs may ignore this optional grant; man
validates it before paging. Shell waits for completion then commits seat SYNC,
discarding pending report/held translation state and child-time typeahead before
printing a prompt. Builtins retain their input behavior. Nested interactive shells
and background control delegation are outside this temporary convention.
Independent subscriptions duplicate input: this is coordination, not exclusive
foreground isolation or revocation. A retained child subscription survives shell
resumption. M15e must replace this mechanism. No syscall descriptor, register,
clobber, error or kernel right contract changes in M15d.

Before spawning each service it resolves each configured source, verifies the
requested rights mask is valid for the type and a subset of its retained handle
rights, and preserves array order. Unknown source names or excessive rights are
service-validation errors: diagnose and skip that file while scanning others.
The kernel independently revalidates live source handles and rights under the
parent table lock on every spawn, including respawn; init cannot invent rights
through configuration, metadata or a fabricated numeric handle. The kernel
receives only handles and masks, never service/source/role names, and performs
no role inference. Source names are not a public ambient lookup mechanism.
Multiple service names using one binary obey that binary's same ordered contract.
The service name is init's supervision identity, not kernel authority or an
implicit argv rewrite. If a program needs its configured service name, its file
passes that name as an explicit ordinary string argument; init still forwards
the declared args unchanged.

## Call 41: startup_report (M12c)

`RAX=41`, `RDI=op`, `RSI=address`, `RDX=length`. Copies 1–40 printable ASCII
bytes (32–126 inclusive, no terminator) from caller memory. Returns zero in RAX.
No output memory or retained pointers. Normal syscall register, flags and memory
clobbers apply (RCX/R11 destroyed; wrappers conservatively clobber memory/flags).
Rust callers must keep the source readable and prevent concurrent mutation during
copy. The display bound is a status-label bound, not a service/population limit.

Op 0 reports an informational stage. Op 1 declares startup complete and
restores the text console if the graphical path has yet to take over. Op 2
reports a failure stage. Op 3 declares startup services ready and opens the
session reporting phase. Only bootstrap init may use ops 1, 3 and 4. Init and its
directly spawned processes can use ops 0 and 2 while services are starting.
After op 3 only init may continue to report. After op 1 reporting closes for all
callers. Descendants do not inherit authorization. Authority is assigned before
runnable publication, shared by threads, and cannot be delegated with a handle.
Op 4 stops startup for a local recovery decision. It displays the failure
reason, rejects further reports during the prompt and waits without holding
the phase lock. R returns zero to init for console recovery. X requests a
normal reboot with storage flush. Reboot preparation errors return to init.
Esc reveals the transcript without cancelling the choice. A missing or
disconnected last keyboard selects text and returns ENODEV (-19). On return,
only init can report further stages or complete startup.

Ops 0–3 convey diagnostic status. Existing service supervision and sign-in
protocols supply readiness independently. Accepted reports identify their sender
in the kernel log and console stream, including after the first graphical lease.

Errors, in check order:

- `-13 EACCES` when the caller lacks reporting authority or a service attempts
  op 1, 3 or 4. Checked before user memory access.
- `-22 EINVAL` for an operation outside 0–4, length outside 1–40, or
  nonprintable bytes.
- `-14 EFAULT` when the source range cannot be copied, including demand-copy exhaustion.
- `-125 ECANCELED` when process termination cancels acquisition of the report mutex.
- `-114 EALREADY` when startup is complete, a service reports after op 3, or
  init repeats op 3. Checked after validation and copy.

A sleeping mutex serializes accepted phase changes and their output. No VM or
scheduler lock is held while drawing. Each framebuffer critical section draws
a bounded span. Ops 0–3 allocate no storage except for pages populated by
ordinary demand copy. Op 2 leaves the phase unchanged and does not terminate
processes or alter init's exit policy. Esc or a panic can independently expose
the retained text console without changing the reporting phase.

## Managed seats: call 42, file read 29, ioctl 37 (M12d)

The approved [seat contract](M12d-PREIMPLEMENTATION.md) specifies ownership,
linearization, loss recovery and future revocation. No numeric seat lookup exists.
Object types and valid rights masks:

| Kind | Rights |
| --- | --- |
| 8 input manager | MANAGE=1, DELEGATE=8 |
| 9 seat control | MANAGE=1, SUBSCRIBE=2, DELEGATE=8, OUTPUT=16 |
| 10 subscription | CONSUME=4, DELEGATE=8, OUTPUT=16 |

Only the bootstrap init receives a manager. Executing init or spawning a child
does not recreate one. Call 38 accepts types 8–10 with equal/reduced rights;
DELEGATE must be present on the source even for a zero-rights grant. Call 38
checks requested-rights subset before its object mask, so excess unknown bits may
return EACCES before EINVAL. Shared grants
retain exactly the same object/queue and lifetime. IPC attachments still reject
these types with EOPNOTSUPP. Closing uses call 13. There is no explicit delete:
control and subscription references retain the seat owner and its bindings.
In-flight operations retain objects independently of numeric handle close.

Call 42 takes `RDI=descriptor`, RSI/RDX ignored. The descriptor has eight
little-endian u64 words (64 bytes): `size=64, version=1, operation, handle,
argument, rights, output=0, output_bytes=0`. RAX returns a positive process-local
handle for CREATE/SUBSCRIBE, zero for BIND/UNBIND, the number of selected queues
for ROUTE_DOMAIN, or negative errno. Normal
syscall RCX/R11, flags and wrapper memory clobbers apply. No output pointer is
retained or copied after handle publication.

| Operation | Handle and authority | Argument / rights |
| --- | --- | --- |
| 1 CREATE | Manager MANAGE | argument=0; rights selects control mask; DELEGATE requires manager DELEGATE |
| 4 BIND | Control MANAGE | argument=input open; rights=0; raw open needs READ and CONTROL |
| 5 UNBIND | Control MANAGE | argument=source ID; rights=0 |
| 7 SUBSCRIBE | Control SUBSCRIBE | argument=0; rights selects subscription mask; DELEGATE requires control DELEGATE; OUTPUT requires control OUTPUT |
| 8 ROUTE_DOMAIN | Bootstrap init with Control MANAGE | argument=child input-domain controller from console operation 17; rights=1 to suspend or 0 to resume |

ROUTE_DOMAIN selects queues on this seat scoped to the controller's exact
input domain. The controller's parent must be the seat control's input
authority. EACCES means the caller, parent or live domain check failed.
EBADF means either handle is absent or wrong-kind. EINVAL covers other
rights values. The core serializes routing changes with report publication.
A transition discards queued records and invalidates READ/SYNC
reservations. Suspended queues receive no reports. Reads and ioctls on
them return EACCES. Resume requires a fresh SYNC. Physical source state
continues to update, and an incomplete pointer report crossing the
boundary follows the existing route-change rule. EOVERFLOW covers a
routing or queue counter exhausted during the transition. An exhausted
queue stays inaccessible. Repeating the current state succeeds without
another discard. Queue references and delegation rights are unchanged.

Other operations (including 2/3/6) are EINVAL. Unknown rights bits are EINVAL.
Input sources belong exclusively to one seat; binding captures continuously
observed keys/source sequence atomically with source fanout publication. It never
drains or borrows the caller's direct FIFO. Closing that open preserves binding.
Direct readers remain independent. Snapshot inventory is sorted by source ID.

Nonempty call-29 reads on kind 10 require CONSUME, zero flags/offset, and length
multiple of 40. Zero length succeeds without synchronization. Address interval
validation and the existing 56-byte I/O descriptor are unchanged. Events retain
M11b's layout. Seat sequence counts whole reports across all sources; time is
sampled under seat serialization. Source ID remains physical attribution.
Modifier bits are the OR of all sources' physical modifiers after each transition.
Type 0x100 code 1/2 denotes attachment/detachment, followed by SYN_REPORT;
membership changes invalidate delivery and require SYNC. Lock-toggle state is
consumer policy. Physical state cannot be reconstructed after silent transport loss.

Each new subscription starts UNSYNCHRONIZED; init never synchronizes it. Reads
return EOVERFLOW until the consumer commits SYNC. Each queue funds 64 records,
a buffering policy rather than a source/handle/population ceiling. Admission is
whole-report: insufficient space appends nothing, preserves backing and increments
an invalidation generation even when already overflowed. Fitting reports continue
to append while invalid; reads cannot drain them until successful SYNC. Reads
serialize with shared READ/SYNC reservations and recheck validity and cancellation
at each record commit. An already committed prefix may be returned on a later
error; ignore any bytes beyond the returned prefix. Empty reads block with
condition-protected registration and bounded-step notification.

Call 37 on kind 10 requires CONSUME for either input operation below.
The separate immediate SET_LEDS operation requires OUTPUT as documented above:

- `0x200 INFO`: RDX points to 64 bytes, u64 fields `size=64, version=1,
  seat_id, record_bytes=40, capacity=64, inventory_generation, stream_sequence,
  flags=2` (observed state only). Only size/version are input.
- `0x201 SYNC`: RDX points to 80 bytes, u64 fields `size=80, version=1,
  entries, entry_capacity, entry_count, inventory_generation, stream_sequence,
  aggregate_modifiers, flags=2, reserved=0`. Input is size/version, entries,
  entry_capacity, reserved; remaining fields are output. Each entry is 128 bytes:
  `source_id:u64, source_sequence:u64, flags:u64` (bit 0 keyboard, bit 1
  observed-only, bit 2 relative pointer, bit 3 touchpad and accompanied by bit 2),
  `modifiers:u32, reserved:u32=0, keys:[u8;96]`. Pointer entries use the
  same bitmap for held buttons. If a pointer report spans a change in its seat
  membership or foreground routing, its seat events are suppressed, its
  observed button state commits, and current seat readers must synchronize
  again. Consumers discard partial reports on loss and suppress activation
  from any button already held in a snapshot until it is released.

  SYNC also accepts `version=2` on seat subscriptions and console input
  endpoints. The 80-byte descriptor and 128-byte entries retain their layouts.
  Byte offset 72 is output-only in version 2 and returns `loss_generation` as
  a u64. It is zero until the FIFO first loses input and strictly increases
  whenever overflow or seat invalidation invalidates delivery. Snapshot and
  loss generation commit together. Successful SYNCs, ordinary transfers and
  intentional queue discards do not change the loss generation. A caller can
  compare snapshots from its FIFO across a loan even if another reader already
  synchronized. Do not compare generations from different FIFOs. Other fields,
  flags, return values and error behavior follow version 1. Version 1 continues
  to require zero at offset 72 and returns zero there.

Overlapping descriptor/used-entry output ranges return EINVAL.
ERANGE writes required entry_count only and preserves delivery state. Other
failed outputs are tentative and must be ignored. SYNC reserves consumption,
funds inventory outside serialization, captures boundary B and generations under
core/queue locks, releases them for VM validation/copy, then rechecks membership,
loss, terminal state and cancellation. Only its final atomic queue update discards
records at/before B and establishes SYNCHRONIZED; retained complete reports after
B survive. Overflow/membership change after capture returns EAGAIN without
advancing or discarding. ENODEV denotes terminal delivery; sequence/generation
counters never wrap. Source disappearance detaches and invalidates, leaving an
empty live seat synchronizable; it does not terminally fail that seat.

Error/check order for call 42: descriptor copy (EFAULT, or ENOMEM for copy
exhaustion), size (EINVAL), version (EOPNOTSUPP), output fields (EINVAL), operation
and argument/rights layout (EINVAL), handle type (EBADF), operation/delegation
rights (EACCES). Object/handle/snapshot funding can return ENOMEM; sleeping-lock
cancellation ECANCELED. BIND checks input kind (EOPNOTSUPP), connection (ENODEV),
exclusive assignment (EBUSY) and terminal seat (ENODEV); UNBIND missing ID is
ENOENT. Identity/sequence space exhaustion is EOVERFLOW. Creating objects never
performs user output after publication. Multiple-invalid-input precedence beyond
this ordering is not a contract.

Read dispatch retains call 29 descriptor errors: wrong size is EINVAL; unsupported
version/nonzero flags are EOPNOTSUPP. It checks descriptor/handle/CONSUME before
offset and interval, then record alignment. A nonzero offset or a length not divisible by 40 is EINVAL;
invalid address intervals are EFAULT and lengths above isize::MAX are EOVERFLOW. ENODEV precedes loss, EOVERFLOW denotes initial/lost delivery,
ECANCELED denotes cancelled admission/commit; EFAULT denotes invalid/nonresident
output. Ioctl checks handle/CONSUME before opcode (ENOTTY), descriptor copy, size,
version and SYNC reserved/range validation (EINVAL). SYNC may additionally return
ERANGE, ENOMEM, EAGAIN, ENODEV, ECANCELED or EFAULT as above. No caller pointer is
retained. Rust callers keep descriptors resident/readable and output exclusively
writable for the complete call, including entry arrays. Both language wrappers
match these layouts; ordinary raw-input contracts remain as M11b except CONTROL
now explicitly authorizes seat binding and LED submission. **Raw opens are still permissive:** M12d
protects seat capabilities, not input isolation. Raw authority and revocation are
explicitly deferred to M17, including LED OUTPUT and raw CONTROL operations.

## UTC wall clock and console control (calls 43–44, M13a)

These calls use the common native register ABI: RAX is the number/result,
RDI/RSI/RDX are inputs; RCX, R11, flags and memory are clobbered. Other preserved
registers follow the common ABI. They take no descriptors or user memory.

| Call | Inputs | Result |
| --- | --- | --- |
| 43 `wall_time` | No inputs; unused registers ignored | Nonnegative whole UTC seconds since 1970-01-01, or `-ENODATA` (61) if the initial UTC source is invalid/unavailable, `-EOVERFLOW` (75) if elapsed time is unavailable/unrepresentable |
| 44 `console_control` | RDI operation, RSI/RDX ignored | Operation 0 clears the visible framebuffer and homes the cursor, returning 0. M15c operation 1 returns positive visible text columns; operation 2 returns positive usable text rows excluding splash-reserved rows. Unknown operations or a serial-only/unsupported console return `-EOPNOTSUPP` (95) |

Call 43 has no local-time adjustment. Boot samples the ACPI-declared CMOS century
register, validates Gregorian dates in 2000–2099 (BCD/binary and 12/24-hour), and
anchors UTC to the shared monotonic clock. Invalid battery state, SET, absent
century support, unstable samples or invalid fields leave time unknown. Leap
seconds are unsupported. The authenticated M40b clock editor updates the RTC
and UTC anchor through bootstrap-only call 53 operation 53. Call 43 retains
its input, result, error and clobber ABI. The
source has one-second resolution and subsecond sampling uncertainty; elapsed
monotonic time advances it independently of calendar presentation. The `now`
program applies the documented America/Denver recurrence for 2007–2099; it
reports a range error for older/newer times rather than inventing historical rules.

Call 44 is the initial native **output/control** interface, reusable by future
terminal implementations. Like call 0, its output currently addresses the global
boot console without a handle. Successful clear resets the framebuffer text
cursor to (0,0), releases splash reservation and mirrors ANSI clear/home bytes to
serial. A serial-only sink has no negotiated terminal capabilities, so does not
claim success. Clearing uses bounded pixel steps under the existing display lock;
concurrent writes drain pending clearing before rendering. There is no isolation
or transaction spanning multiple calls/writers. Callers needing ordered console
content must serialize their writers. No allocation or user copy occurs. Neither
call grants new capability authority; per-stream handles/PTYs remain later work.

Geometry queries read Text’s validated grid under the existing framebuffer lock.
They do not allocate, touch user memory, change presentation, or acquire another
lock. Both dimensions must be queried before rich layout; no runtime mode resize
is currently supported. A missing or unusable text grid returns -95. The geometry
extension leaves operation 0, register locations, clobbers and pointer-free safety
requirements unchanged.

C `gultall_wall_time`/`gultall_console_control` and Rust `wall_time`/`console_control`
use these exact registers and signed results. Their only safety obligations are
native Gultall execution and application synchronization of output; no pointers,
layouts or mapping lifetimes are involved. C/Rust example payloads exercise the
clock query, positive geometry (or -95 without a usable display), and unsupported
control operation. `sleep` uses call 39's
empty-set finite deadline, not a new syscall or busy loop.

M13a interactive-echo correction: call 0 interprets byte 8 as destructive
Backspace: erase the preceding visible text cell and leave the cursor there,
crossing a wrapped row when visible. At the top-left it has no effect. Serial
mirrors it as BS SPACE BS; the result still counts accepted **input** bytes, not
the expanded serial byte count. Applications own editing boundaries (the shell
emits it only for nonempty pending input). Registers, buffer lifetime, bounds,
clobbers, errors and C/Rust wrapper layouts remain unchanged.


## Process environments (M13b)

The base Call 38 layout is an **88-byte version-2 descriptor**, consecutive u64 words:
`size=88, version=2, flags=0, path, path_bytes, arguments, argument_count,
grants, grant_count, environment, environment_count`. Offset 72 is the environment array address and offset 80 is its count.
Each entry is the 16-byte counted-string pair `{address, bytes}`, containing the
complete `NAME=value` without NUL. Zero count explicitly means empty and ignores
the array address. There is no implicit kernel inheritance or environment authority.

Names match `[A-Za-z_][A-Za-z0-9_]*`. Values contain any non-NUL bytes, including
`=` and non-UTF-8. Empty values are present; absence is separate. Invalid names,
missing `=`, embedded NUL and duplicate names yield EINVAL. Checked count/size/
startup arithmetic overflow is EINVAL. There is no fixed count, entry-size or
aggregate limit: all copies and startup mappings require actual physical backing;
allocation exhaustion returns ENOMEM. Invalid/nonresident inputs return EFAULT.
Other call-38 errors, grant rules, register/memory clobbers and cancellation
semantics remain unchanged. No error precedence across independent invalid inputs
is promised. Synchronize input mutations through syscall return. Copies across
multiple buffers are not an atomic snapshot of racing writes. All fallible work
precedes child/completion publication; failed child storage may remain owned by
the preemptible reaper until quiescence.

Version-2 spawn produces an **80-byte version-3 startup record**. Its first 64
bytes retain the prior fields with `size=80, version=3`; offset 64 holds
`environment_count` and offset 72 holds `envp`. `envp` points to count child-owned
u64 string pointers plus a null sentinel, even for zero entries. Each string is
NUL-terminated. Record, arrays and strings are writable, NX, independently owned
by the child until mapping release/change or process exit. Parent/child/sibling
storage never aliases. This initial mapping is not updated by runtime mutations.
Native C and Rust startup accessors accept only the supported exact size/version
pairs, zero flags and reserved words, and valid arrays. An unknown or retired
header is rejected before accessing fields beyond the common prefix.

C `payloads/lib/environment.h` provides an explicitly owned `gultall_environment`
initialized with `{0}`; Rust exposes `Environment::new()`. Import counted entries
or a supported startup record by copying. Lookup returns presence separately from a
borrowed counted value, enumeration preserves insertion order, replacement keeps
its position, new names append, removal preserves survivor order, and missing
removal succeeds. Clear/destruction releases runtime storage, never startup
mappings. Invalid names/values/duplicate imports return EINVAL; allocation failure
returns ENOMEM and preserves the original instance. C supports self-borrowed set
inputs. Rust borrows enforce exclusive mutation. Shared C instances, their borrows
and spawn must be synchronized by the caller; shared Rust mutation requires a
lock. There is no implicit process-global or thread-safe libc environment.

`gultall_env_spawn` / `Environment::spawn` borrow the selected instance to build
version-2 descriptors; use the current instance for inheritance or a separately
constructed replacement, including an empty instance. C null instance is EINVAL,
never inheritance. Argument/grant pointers and mapped storage must remain valid
through return, with the same safety requirements as raw call 38. Init imports
an explicitly empty environment. Since M13c it sets `PATH=/bin` in its owned
instance before passing snapshots to service launches/respawns; existing JSONC
configurations are unchanged. The shell imports startup as exported variables
and supplies its exported subset plus command-prefix assignments to external
commands. Shell-local variables, expansion and PATH are userspace policy, not
additional kernel environment mechanisms. See [M13c semantics](M13c-IMPLEMENTATION.md).
These application-policy changes leave this ABI and both C/Rust runtimes unchanged.
# M15e console and input capability extensions

This section supersedes earlier ambient-console and permissive input-open
descriptions. Calls 0 and 44 retain their register decoding, but use the caller's
explicit default endpoint binding. Without the binding or required rights they
return EACCES (-13). Closing its source handle does not destroy the binding's
owned reference. There is no fallback to ambient framebuffer or serial access.
Kernel diagnostics and early boot remain independent. Background writes remain
permitted; background input operations fail EACCES without consumption or waiting
for foreground. No signal delivery or job stopping is introduced.

All new descriptors contain native little-endian u64 fields. Syscall input is
snapshotted; no user pointers survive return. Results use RAX, including negative
errno. The existing syscall clobbers RCX, R11, flags and memory apply. Other
argument registers not specified below are ignored. C/Rust descriptor pointers
must remain readable throughout their calls; read/ioctl destinations must satisfy
the existing resident writable user-copy contract. Concurrent mutation of input
descriptors is unsupported. Partial/tentative output from a failed read or
snapshot must not be interpreted as delivered input.

## Objects and rights

| Kind | Role | Rights |
| --- | --- | --- |
| 8 | Scoped input manager | MANAGE=1, DELEGATE=8, RAW=16; root mask 25 |
| 11 | Console session control | CONTROL=1, DELEGATE=64 |
| 12 | Console endpoint | WRITE=1, READ_INPUT=2, QUERY=4, PRESENT=8, INDICATORS=16, TRANSFER=32, DELEGATE=64 |
| 13 | Direct-loan controller | CONTROL=1; nondelegable |
| 14 | Derived input-domain supervisor | REVOKE=1; nondelegable |
| 15 | Anonymous pipe read end | READ=1 |
| 16 | Anonymous pipe write end | WRITE=2 |
| 17 | Login session control | CONTROL=1; nondelegable |
| 18 | Sealed desktop surface grant | SURFACE_READ=1; login-scoped attachments |
| 19 | Desktop surface producer | WRITE=1; nondelegable |

RAW permits explicitly authorized input opens, with individual operations still
limited by filesystem handle rights. MANAGE authorizes seat creation and its
management/control profile. A consumption-only subscription cannot create or
delegate another subscription. Existing seat kinds 9/10 and their rights remain;
they now retain the applicable revocation domain. Startup delegation of those
objects requires the recipient's explicitly derived child domain. Input domains
have leader-process lifetime; ancestral revocation invalidates descendants.
Ordinary processes receive no such authority. Object/seat IDs are metadata, never
reopen credentials. IPC attachment transport still rejects these object kinds.

Endpoint delegation requires DELEGATE even for zero requested rights. Terminal
leases cannot delegate READ_INPUT, INDICATORS or TRANSFER. Retained endpoints keep
independent output/query/presentation rights until session closure. A transferred
endpoint identifies one immutable lease; it is never silently rebound on regrant.
Native foreground launches normally request rights 63, without DELEGATE.

## Calls 29, 30, 37, 0 and 44

Calls 29/30 accept endpoint kind 12 through the existing 56-byte filesystem I/O
descriptor. Offset must be zero (otherwise ESPIPE -29). Call 29 requires
READ_INPUT and uses existing 40-byte seat records, whole-report production,
FIFO reservation, loss and SYNC semantics. Suspended or terminal input returns
EACCES, including zero-length input. An unsynchronized active reader returns
EOVERFLOW (-75). A successful committed prefix can be returned if authority is
lost after earlier records committed. Uncommitted records never consume another
owner's queue. Call 30 requires WRITE and accepts at most 256 bytes per call,
returning the sink-accepted prefix. Zero accepted bytes is a zero result, not an
implicit serial retry. Invalid user buffers return EFAULT (-14); copy population
failure returns ENOMEM (-12); cancellation returns ECANCELED (-125).

Call 37 takes endpoint handle in RDI, operation in RSI and argument in RDX:

| Operation | Right | Argument/result |
| --- | --- | --- |
| 0 | PRESENT | Clear/home; argument ignored, returns 0 |
| 1 / 2 | QUERY | Columns / usable rows; argument ignored, returns positive count |
| 3 | QUERY | Terminal feature bits; argument ignored, bit 0 indicates ANSI presentation support |
| 0x200 | READ_INPUT | Existing seat INFO descriptor pointer |
| 0x201 | READ_INPUT | Existing seat SYNC descriptor pointer |
| 0x103 | INDICATORS | Native Num/Caps mask, existing accepted-source-count result |

Unknown endpoint ioctls return ENOTTY (-25). INFO, SYNC and indicators require an
ACTIVE lease and live domain; geometry does not expose input state. Existing seat
descriptor, capacity, loss, allocation and device errors continue to apply.
Explicit controls and bounded writes serialize against ownership recovery.
Recovery-failed sessions return EIO (-5); closed sessions return EACCES.
Unsupported framebuffer geometry/clear returns EOPNOTSUPP (-95).

Call 0 writes the selected stdout binding, retaining RDI=buffer and RSI=count
(clamped to 256). An unredirected stdout uses the default console WRITE right. Call 44 uses PRESENT for clear
and QUERY for geometry and feature bits; unknown legacy operations return EOPNOTSUPP. ANSI WRITE
can itself alter presentation; PRESENT is not a text-sanitization guarantee.
Concurrent background output may interrupt prompts or change attributes.

## Call 27: authorized input open

Retain the 48-byte version 1 file-open request. Version 2 is 56 bytes: the same
six fields followed by an input-manager authority handle at byte 48. A nonzero
authority must be kind 8 with RAW and a live domain. Version 1 and version 2
with zero authority allow exactly METADATA for an input device. This handle
pins the location for fs_stat and storage reporting and creates no stream or
queue. Input info and capability ioctls return ENOTTY on this handle. Reads,
input sync and indicator controls fail the handle rights check with EACCES.
Other input-device open requests without authority return EACCES. Unknown
versions or flags return EOPNOTSUPP; bad sizes and raced headers return EINVAL
(-22). Wrong authority handle/type returns EBADF (-9); missing rights or revoked
authority returns EACCES. All established path/open, ENOMEM, EFAULT and device
errors still apply. For create-exclusive file and directory opens, the kernel
checks the supplied authority before namespace publication and holds the domain
effect gate through handle installation. Revocation before that check leaves no
created entry. Only a raw-input filesystem open retains the input domain.
Its operations recheck that domain. Revocation wakes blocked reads and fences
snapshots and indicators.

### Version 3 explicit creation policy

A 72-byte version 3 descriptor extends version 2 with a readable complete
ACL policy pointer and byte count at offsets 56 and 64. CREATE is required.
An exclusive regular-file creation with this layout can also request
HOSTED_CURSOR. See [Hosted open descriptions](#hosted-open-descriptions-and-spawn-m41b).
The specified access policy uses the typed rule layout of [call 55](#call-55-native-acls)
and replaces inheritance, including if both masks
are zero. A create-open for an authenticated caller must request only rights
allowed to the owner by the initial ACL. A zero-rights open permits an empty ACL. The new owner is the caller. A new directory still inherits the
parent's default policies for future children. The version 1 and 2 forms
inherit without a policy argument. An invalid policy returns EINVAL and an
oversized policy returns ENOSPC. Backend, pathname, allocation, or policy
failure leaves no new name. An explicit policy on a host export returns
EOPNOTSUPP. See [call 55](#call-55-native-acls) for policy encoding.

### M17 graphics open and startup grants

In the production profile, only bootstrap init can open a graphics stream.
Other processes can enumerate graphics nodes and use call 27 with exactly
METADATA, either version 1 (48 bytes) or version 2 (56 bytes) with zero input
authority. The resulting kind-6 handle supports fs_stat (call 31) and
GRAPHICS_INFO returns ENOTTY (-25) before accessing its descriptor. For a
resolved graphics node, other unprivileged open requests that pass the
descriptor, authority and path checks return EACCES (-13).

Init can use either open version. Call 27 validates a nonzero version-2 input
authority as described above. The resulting graphics open carries only the
graphics authority of its handle.

Call 38 can grant a subset of init's graphics handle rights using the existing
attachment descriptor. The recipient shares the same open description and
any lease already held by that description. Closing init's handle leaves the
child's grant and the lease usable. Granting a graphics stream from any other
process in the production profile returns EACCES (-13). Object publish and IPC
attachments reject filesystem objects. Calls 27 and 38 take a descriptor
address in RDI and return a positive handle or negative errno in RAX. Call 37
uses RDI, RSI and RDX as described in the graphics ioctl section. All three
calls clobber RCX and R11. The C and Rust wrappers use these same layouts.

## Call 38 and startup version 4

Spawn version 3 is 128 bytes. It retains version 2's eleven fields, with
size=128/version=3, then appends:

| Byte | Field | Meaning |
| --- | --- | --- |
| 88 | foreground | Lending endpoint handle, or 0 |
| 96 | console_rights | Fresh endpoint rights, subset of lender; zero without foreground |
| 104 | output_grant | UINT64_MAX for foreground; otherwise one-based grant-descriptor slot, or 0 for no binding |
| 112 | input_authority | Source kind-8 manager for explicit child-domain derivation, or 0 |
| 120 | input_profile | Subset of source manager rights (mask 25); zero without authority |

Foreground requires the caller to lead its ACTIVE lease and hold TRANSFER plus
all requested rights. Preparation funds child VM/startup, queue, endpoint, parent
controller and completion handle before closing old admission. Process runnable
publication and controller/completion publication are one existing scheduler
transaction. Failure before admission leaves input/presentation untouched;
failure during reset publishes no child and leaves explicit recovery status.
Concurrent losing transfers return EACCES or EBUSY (-16). Unsupported rights or
inconsistent plan fields return EINVAL. Unavailable seat returns ENODEV (-19).
Generation exhaustion returns EOVERFLOW; allocation/copy/load/spawn errors retain
their established meanings. A caller cancelled at publication returns ECANCELED.

### M31c console job launch

In the version 3 and 4 descriptors, byte 16 accepts `JOB=1` and
`BACKGROUND=2`. BACKGROUND requires JOB. Either job plan requires a nonzero
lending console endpoint at byte 88 and UINT64_MAX at byte 104. Rights at
byte 96 follow the same subset rules as a direct foreground launch. Invalid
flag bits or combinations, use in an older layout, and inconsistent endpoint
selection return EINVAL (-22). With flags zero, the existing descriptor
interpretation continues to apply.

JOB starts a new job owned by the active lender, on its console session.
Without BACKGROUND the job becomes the foreground loan at publication. With
BACKGROUND the same kind-12 child endpoint is installed in both startup v4
console fields (bytes 80 and 88). Its lease starts SUSPENDED and input reads and
SYNC fail EACCES (-13) until selected. Authorized output is usable while
backgrounded. The lender keeps its active lease and no input or presentation
boundary occurs on background launch or exit. The waiting process receives a
positive completion handle in RAX. Call 45 op 6 returns its separately owned
loan-controller handle, and op 32 selects the background loan. No new user
pointer is retained. Allocation failure for job, process or console-loan
backing returns ENOMEM (-12) before publication. Each process carries its
membership links, so linking it requires no allocation. Publication fails
with ECANCELED (-125) if the caller's job is closed, including a request to
start a new job, or if the inherited job's owner has exited. Other console
spawn errors apply to both modes.

Ordinary descendants inherit job cancellation membership even without a
console grant. A new JOB establishes a separate loan and membership. Completion
still describes the direct spawned process. The C wrapper accepts the unchanged
descriptor layout and exposes `GULTALL_SPAWN_JOB` and `GULTALL_SPAWN_BACKGROUND`.
Rust exposes the same flags and `Environment::spawn_job`, with the same pinned
input and explicit grant requirements as `Environment::spawn`.

### M31d standard stream spawn descriptor

Call 38 additionally accepts a 152-byte descriptor (size 152, version 4).
The 128-byte prefix follows version 3, including console delegation and job
flags. The remaining fields are:

| Byte | Field | Meaning |
| --- | --- | --- |
| 128 | stdin_handle | Read source |
| 136 | stdout_handle | Ordinary write destination |
| 144 | stderr_handle | Diagnostic write destination |

Each little-endian u64 selects the child's default console (0), the parent's
corresponding binding (UINT64_MAX), optional inheritance (UINT64_MAX-1), or a
caller-local directional pipe or regular-file handle. Optional inheritance
uses the same resolution as required inheritance. If the parent has neither an
explicit binding in that direction nor a default console with the directional
right, optional inheritance selects the child's default (as for 0), while
required inheritance returns EACCES. A child with no separately delegated
default then has no stream in that direction. Allocation failures, cancellation
and errors from explicitly named handles still propagate. Inheritance shares the existing binding, including a
file's synchronized sequential cursor. A fresh file binding starts at offset
zero. Writes via an append handle select EOF per staged chunk instead of
using the binding cursor. Inheriting an unredirected stream pins the
corresponding console endpoint, including the applicable direction right. When spawn delegates a
console lease, inherited console stdin uses the child's new default endpoint
and its READ right. This also applies when the caller's console binding was
itself inherited. File and pipe stdin still inherit their original binding.
Reads and synchronization require the selected input lease to be active and
return EACCES (-13) while a background job's lease is suspended. Named
sources require READ=1 or WRITE=2. Resolving a binding holds a reference to
the object through child exit and reaping, independently of close in the
caller. These bindings install no discoverable process-local handle and add
no grant or startup record words. Startup remains version 4 and describes
any explicitly installed console endpoint. Earlier spawn versions keep
their existing binding defaults.

The call retains the argument registers, RAX completion result, clobbers,
memory safety requirements and errors of call 38. Missing or wrong-type
handles return EBADF (-9); insufficient handle or inherited console rights
return EACCES (-13); a device file used as a named stream returns EOPNOTSUPP
(-95). Backing exhaustion returns ENOMEM (-12), and cancelled console
binding acquisition returns ECANCELED (-125). Underlying device-kind
resolution errors propagate as in ordinary VFS operations. Failed preparation
publishes no child or completion. C exposes `gultall_spawn_streams_desc` and
`GULTALL_STREAM_INHERIT`; Rust exposes `SpawnStreamsDesc` and `STREAM_INHERIT`.

### M31a foreground typeahead and isolation

Native direct foreground spawn continues to use the 128-byte version 3
descriptor with flags zero. Startup v4 still supplies the child input and
output endpoint. The child and lender use one console FIFO in succession.
The active reader's lease identity and routing generation are checked at
read and SYNC commit. Complete unread reports survive both the launch and the
return by default. Input consumed by the old reader stays consumed. If the old
reader committed a partial report, its remaining suffix is skipped at the
handoff. Overflow or inventory loss still requires resynchronization.

For a coherent console stream, the existing 80-byte seat SYNC (call 37,
op 0x201) reports `stream_sequence` at byte 48 as the boundary before the
first complete unread report, or the live seat boundary when none remains.
Held bits and modifier masks correspond to that boundary. Inventory generation
and per-source sequence counters are current samples. A successful SYNC skips
the remaining suffix of any partially read report and leaves all complete
unread reports queued. A failed SYNC does not consume records. Following
loss, explicit isolation or initial attachment,
SYNC instead snapshots live state and discards records through that boundary.
A successful snapshot is required after each lease handoff before reads.
Ordinary seat subscriptions retain their documented live-boundary SYNC.
The shell uses SYNC version 2 at this boundary. If the FIFO loss generation
changed during an ordinary loan, the shell drops the already-read suffix,
reports input loss and resets its lock toggles before prompting. An isolated
return establishes a fresh baseline as part of its intentional discard.

Call 45 operations 30 and 31 use the standard 64-byte v1 descriptor in RDI
with zero argument, rights and reserved words. RSI and RDX are ignored.
RAX returns the scalar result or negative errno. RCX, R11, flags and memory
are clobbered. The descriptor must remain readable and stable during the call.
Operation 30 requires a kind 12 endpoint with READ_INPUT bound to the
session's active leaf lease. The caller must be the lease leader or belong
to the lease's foreground job and share that job leader's identity transition.
It discards the existing stream, marks the lease for discard on return, and
returns zero. Call SYNC before the next read. Repeating operation 30 on the
same active lease succeeds and preserves records queued since the first
request. Operation 31 requires a kind 13 controller with CONTROL and its
original lender. It returns 1 if the child requested isolation or 0 otherwise,
including after child exit. The lender can obtain the controller with
operation 6 and query it before closing it.

Both operations use the standard descriptor errors and EBADF for missing or
wrong-type handles. Both return EACCES when handle rights or login scope
deny access. Operation 30 also returns EACCES if the endpoint has no lease,
its lease is inactive or is no longer the session's leaf, the session
is closed, or the caller fails the eligibility check above. Operation 31
returns EACCES if the caller is not the original lender. Isolation returns
EIO in a failed session. Lock cancellation returns ECANCELED. A routing generation that
cannot advance returns EOVERFLOW without clearing the queue. Isolation
requires no new buffer, and production use shares the existing seat queue.

The selected output grant is installed and bound, and is reported through the
standard output role rather than repeated in the ordinary startup grant array.
A foreground endpoint likewise uses the standard roles. A derived input-manager
grant is appended to ordinary grants. Domain derivation requires DELEGATE and all
requested profile rights; it binds a fresh token to the child leader and source
domain. Existing seat/raw startup grants are scoped to that new domain; raw and
diagnostic subscriptions get fresh delivery queues. Console endpoint delegation
instead retains the same lease and queue. Spawn version 2 installs no implicit
console binding or input authority.

Startup version 4 is 96 bytes: version 3's 80-byte prefix, then output endpoint
handle at byte 80 and foreground input endpoint handle at byte 88. A zero role
means absent authority. Environment fields retain their meaning. Applications
must preserve these fields when normalizing arguments. Bootstrap init retains
the earlier startup layout with four explicit grants: system/session directories,
root input manager (25), and console control (65). Its output binding is explicitly
installed by bootstrap. Kernel-selected qualification workloads also receive
explicit bootstrap output; arbitrary native children do not.

## Call 45: console session operations

RDI points to a 64-byte descriptor: size=64, version=1, operation, handle,
argument, rights, reserved[2]=0. All successful transitions return scalar RAX
results without a subsequent fallible output copy. Unknown versions/operations
return EOPNOTSUPP; bad size, reserved fields or extraneous operation fields return
EINVAL. Unspecified argument/rights fields below must be zero.

| Op | Handle | Argument / rights | Result |
| --- | --- | --- | --- |
| 1 ATTACH | Session control, CONTROL | Seat control (MANAGE) / 0 | 0; before root creation, otherwise EBUSY |
| 2 ROOT | Session control, CONTROL | 0 / endpoint rights | Fresh root endpoint; EBUSY if a live root remains |
| 3 BIND_OUTPUT | Endpoint, WRITE | 0 / 0 | 0; pins that endpoint and its actual rights as default |
| 4 RELEASE | Own leader endpoint, no additional right | 0 / 0 | 0; terminal release and ancestor recovery |
| 5 LEASE_STATE | Endpoint, QUERY | 0 / 0 | ACTIVE=1, SUSPENDED=2, RELEASED=3, REVOKED=4 |
| 6 LOAN_CONTROLLER | Spawn completion, WAIT | 0 / 0 | Already-published lender-local controller handle; ENOENT (-2) without a loan |
| 7 RECLAIM | Direct controller | Parent endpoint, TRANSFER / 0 | 0; revoke direct loan subtree and recover |
| 8 RECOVER | Session control, CONTROL | 0 / 0 | 0; explicit backend retry, never revives terminal leases |
| 9 CLOSE_SESSION | Session control, CONTROL | 0 / 0 | 0; revoke live leases and output authority |
| 10 OFFER | Original direct controller | Parent endpoint, TRANSFER / replacement rights | 0; privately funds a fresh loan to the same living recipient |
| 11 ACCEPT | Own earlier terminal endpoint | 0 / 0 | Fresh endpoint handle; does not replace default binding |
| 12 OFFER_RESULT | Original direct controller | 0 / 0 | Already-published new lender-local controller; EAGAIN (-11) before acceptance |
| 13 CANCEL | Original direct controller | 0 / 0 | 0; cancels its pending offer |
| 14 DEFAULT_HANDLE | 0 | 0 / 0 | Original handle ID of explicit binding; does not allocate or reopen a closed handle |
| 16 REVOKE_DOMAIN | Domain supervisor, REVOKE | 0 / 0 | 0; permanent subtree revocation |
| 17 DOMAIN_SUPERVISOR | Completion for derived recipient | Original source manager, DELEGATE / 0 | Fresh nondelegable domain-supervisor handle, original leader only |
| 18 SESSION_STATE | Endpoint, QUERY | 0 / 0 | READY=1, TRANSITIONING=2, RECOVERY_FAILED=3, CLOSED=4 |
| 19 LEASE_ID | Endpoint, QUERY | 0 / 0 | Immutable unique lease identity |
| 20 REVOKE_LEASE | Session control, CONTROL | Endpoint in that session / 0 | 0; permanent input withdrawal and recovery |
| 21 DESELECT / 22 SELECT | Session control, CONTROL | 0 / 0 | 0; suspend/recover selected text routing |
| 23 DECLINE | Own earlier terminal endpoint | 0 / 0 | 0; cancel pending replacement |
| 24 HOST_CREATE | 0 | Packed geometry / presentation feature mask | New nondelegable session control (kind 11, rights 1) |
| 25 HOST_RESIZE | Hosted session control, CONTROL | Packed geometry / 0 | 0; replace both logical dimensions |
| 26 HOST_KEY | Hosted session control, CONTROL | Packed key event / 0 | 0; publish a virtual keyboard report to the active lease |
| 27 HOST_RESET_KEYS | Hosted session control, CONTROL | 0 / 0 | 0; release all virtual held keys |
| 28 HOST_DRAIN | Hosted session control, CONTROL | Resident writable 256-byte destination / 0 | 1..256 byte count, 0 for clear/home, 257 for ANSI recovery, or EAGAIN when empty or reserved |
| 29 HOST_WAIT_OUTPUT | Hosted session control, CONTROL | 0 / 0 | 0 when the output queue has a record |
| 30 ISOLATE_INPUT | Console endpoint with READ_INPUT on the active leaf lease. Caller leads the lease or belongs to its foreground job and shares the job leader's identity transition. | 0 / 0 | 0, starts an isolated interaction |
| 31 LOAN_ISOLATED | Direct-loan controller, CONTROL and lender | 0 / 0 | 0 or 1, whether its child requested isolation |
| 32 JOB_FOREGROUND | Job-loan controller, CONTROL and original active lender | 0 / 0 | 0 if selected, 1 if the child is already retiring |
| 33 JOB_WAIT_STOP | Job-loan controller, CONTROL and original lender | 0 / 0 | 0 for a quiescent stop with the lender's input restored, 1 for terminal retirement |
| 34 JOB_BACKGROUND | Job-loan controller, CONTROL and original active lender | 0 / 0 | 0 if resumed without input, 1 if the child is already retiring |
| 35 HOST_SET_LOCKS | Hosted session control, CONTROL | Num Lock bit 0, Caps Lock bit 1 / 0 | 0, publish explicit lock metadata for subsequent virtual keyboard reports |
| 37 CAN_LEND | Input endpoint, READ | 0 / 0 | 1 if the endpoint carries TRANSFER and the caller is the lease leader. 0 for a borrower without lending authority. EBADF for an invalid or wrong-kind handle and EACCES for missing READ or input lease. The query does not change the route. |
| 38 OPEN_JOB_TERMINAL | 0 | 0 / 0 | Fresh console endpoint with READ, WRITE and QUERY for the caller's active foreground job lease on the terminal behind stdout. |
| 39 HOST_PASTE_ROUTE | Hosted session control, CONTROL | 0 / 0 | Current route generation for a later Begin |
| 40 HOST_PASTE_BEGIN | Hosted session control, CONTROL | Begin descriptor address / 0 | Transfer ID and reserved input sequence |
| 41 HOST_PASTE_APPEND | Hosted session control, CONTROL | Append descriptor address / 0 | Number of bytes accepted, after any backpressure |
| 42 HOST_PASTE_FINISH | Hosted session control, CONTROL | Transfer ID / 0 | 0, makes the end boundary available after all pending text |
| 43 HOST_PASTE_ABORT | Hosted session control, CONTROL | Transfer ID / 0 | 0, replaces the unread suffix with a cancellation marker |

OPEN_JOB_TERMINAL uses operation 38 at offset 16 of the existing descriptor
in RDI. All words from offset 24 through 63 are zero. RAX returns the
caller-owned handle or a negative errno. The usual RCX/R11, flags and memory
clobbers apply. Close the handle when finished. The kernel retains the lease
reference in the handle and checks the current lease on input. This
operation does not lend or transfer a lease, change stdin, or confer
delegation rights. A pipeline reader can independently read its byte stream
and use the returned endpoint for terminal interaction. Eligibility
requires the same job and identity transition as the active lease. A
delegated `runas` child in another transition cannot acquire this side
channel from its waiting client's job.

OPEN_JOB_TERMINAL can return EINVAL for extraneous inputs, ENOTTY when
stdout is redirected or has no exact binding, EACCES when there is no
eligible foreground lease or console output, ENOMEM for endpoint or handle
backing, or ECANCELED if interrupted. Unusable consoles can return EIO.
Operations 30 and 38 recheck console state at use. A lease change can revoke
input between open and the next read.

HOST_SET_LOCKS uses the 64-byte version 1 descriptor in RDI. The operation
is at offset 16, the hosted control handle at 24, and the immediate mask at
32. Bytes 40–63 must be zero. RAX receives the signed result. RSI and RDX
are ignored, with the usual RCX/R11, flags and memory clobbers. Keep the
descriptor resident and readable until return. No application address is
retained. The host and the kernel serialize the setting with HOST_KEY and
HOST_RESET_KEYS under the same per-session lock. Already published reports
retain their original mask. The operation generates no input, grants no
physical LED authority, and leaves routing, leases and held keys intact.
Zero opts in with both locks off. A new hosted control begins untagged.
The call returns EINVAL (-22) for invalid fields or mask bits, EFAULT (-14)
or ENOMEM (-12) for descriptor copy failure, EBADF (-9) for a missing or
wrong-kind handle, EACCES (-13) for insufficient rights or a closed session,
EOPNOTSUPP (-95) for an unsupported version or a non-hosted control, and
ECANCELED (-125) when a cancellable session lock wait is interrupted.

JOB_FOREGROUND takes the same 64-byte version 1 call 45 descriptor in RDI,
with op 32 at byte 16, controller at byte 24, and zero in bytes 32 through 63.
RSI/RDX are ignored, with the usual RCX/R11, flags and memory clobbers. The
selection is serialized with other session transitions. The original lender
must still lead the active leaf. On transfer the child gains input, the lender
is suspended and the existing direct-loan input and presentation recovery rules
apply. Foreground selection requires a live suspended route for the job.
Return codes in RAX are 0 or 1 as in the table, EINVAL
(-22) for bad layout or nonzero unused fields, EOPNOTSUPP (-95) for unsupported
descriptor version, EFAULT (-14) or ENOMEM (-12) for descriptor copy failure,
EBADF (-9) for a missing/stale/non-controller handle, EACCES (-13) for a
missing CONTROL right, wrong lender/loan, closed session or unusable lease,
EIO (-5) for session recovery failure, EOVERFLOW (-75) for routing or
activation generation exhaustion, and ECANCELED (-125) if the caller is
cancelled acquiring session state. The C and Rust
`console_job_foreground` wrappers use only the controller and locally owned
descriptor storage.

### M39c hosted console paste

The nondelegable host control handle authorizes this input. Capture the route
generation before fetching or validating a selection. Begin checks it against
the active leaf lease and reserves one position at a report boundary. The
secondary Begin descriptor contains five little-endian u64 words at offsets
0, 8, 16, 24 and 32. They are size=40, version=1, captured route generation,
total nonzero UTF-8 byte count, and allow-line-breaks (0 or 1). The host must
fetch and validate the complete immutable selection before Begin.

Append has six little-endian u64 words at offsets 0, 8, 16, 24, 32 and 40.
They are size=48, version=1, transfer ID, byte offset expected from the start
of the transfer, readable buffer address, and byte count in 1..64. Every
chunk is complete UTF-8. Its bytes must fit the declared total and start
where the previous call stopped. All modes reject C0 and C1 controls and
DEL. The override permits CR, LF, U+0085, U+2028 and U+2029. The kernel validates
each submitted chunk. A successful call accepts the complete chunk exactly
once. It can park for space in the 64-scalar buffer without holding the
session lock. Finish requires every declared byte and Abort discards the
unread suffix. The host must abort an abandoned transfer if the route remains
active. The control handle's close retires the session and wakes waiters.

The outer descriptor pointer is in RDI. RSI and RDX are ignored. RAX returns
the operation result or negative errno. RCX, R11, flags and memory are
clobbered. All descriptor and counted source ranges must remain readable
and stable through the call. The kernel snapshots them, retains no caller
address after return, and copies no output to them.

- EBADF or EACCES for a bad control handle, insufficient rights or no live
  active route. EOPNOTSUPP for a non-hosted session. EIO if a session has
  failed routing recovery.
- EINVAL for malformed descriptors or data, extraneous arguments, bad
  offsets or lengths, and premature or repeated Finish. EFAULT for an
  unreadable range, or ENOMEM for exhaustion while copying it.
- EBUSY if another transfer is active or the report FIFO has no free
  position. EOVERFLOW for an unsynchronized queue or exhausted sequence.
  ENODEV when the seat is terminal.
- ESTALE if the route changed since capture or the ID no longer names an
  active transfer. ECANCELED if the blocked continuation is canceled.
  Rejected chunks do not advance the offset.

Ordinary hosted console endpoint reads and unredirected console stdin reads
return text records in the existing 40-byte seat layout. All records for a
paste have the same sequence and timestamp. Source is the hosted virtual
keyboard ID, flags are zero, and modifiers are captured at reservation.
Type (offset 24) is 0x101. Code (offset 26) is 1 for Begin, 2 for a Unicode
scalar, 3 for End or 4 for Cancel. Value (offset 28) is the scalar for code 2
and zero for boundaries. End or Cancel consumes the whole sequence position.
A Cancel may arrive by itself, including on a successor route with preserved
keyboard reports before or after that position. It carries no text. No
SYN_REPORT follows these boundaries. Physical reports continue to use their
ordinary metadata, held-key semantics and SYN_REPORT.

A reader can receive one record at a time. With no pending scalar at the
head paste, a read waits for input, Finish or cancellation. Later keyboard
reports wait behind it. Aliases of the active lease share the consumption
cursor. An unsuccessful copy does not advance it. A cancellation racing a
tentative text copy can return EAGAIN; ignore the tentative bytes and retry.
A live reader that already consumed some bytes receives no replay. Consumers
assembling an edit must discard a canceled or input-loss prefix. Route
handoff, input loss, isolation and session close retire stale text progress.
SYNC skips incomplete text on resynchronization. A preserved Cancel occupies
the sequence slot without delivering any of the retired text to the successor.
A legacy reader with a strict private decoder needs rebuilding to process the
new record kind. The shared SDKs expose the host operations and record constants.


### M31g console job stop and resume

Ops 33 and 34 use the same 64-byte call 45 descriptor as op 32. The operation
is at byte 16, controller at byte 24, and bytes 32 through 63 must be zero.
RDI supplies the descriptor pointer, RAX returns the result, and the usual
RCX, R11, flags and memory clobbers apply. These lender-only operations borrow
the controller and require no output buffer. The C and Rust wrappers expose
`console_job_wait_stop` and `console_job_background`.

For ops 32–34, the job's launch controller and controllers returned by
accepted replacement loans share the job operation state for the original
lender. If the borrower accepts a replacement, handback and both resume modes
apply to the current job route. Endpoint operations and direct-loan controller
operations such as RECLAIM continue to address their specific lease. Released
endpoints retain their terminal state and cannot read through a replacement.

With the same modifier and fresh-press rules as Ctrl+C, Ctrl+Z requests a
stop on the job of the currently routed console lease. It stops the job's
pipeline supervisor, stages and ordinary descendants. A stop preserves
process, pipe and completion state. It is distinct from a terminal result.
CTRL+C received on the job's active route and session teardown take precedence
over a pending stop. A process in a stopping job cannot commit publication
of a new, separately scoped job. That launch fails with ECANCELED and
unwinds its private resources. The shell waits with op 33 when the job has the foreground.
Op 33 waits without holding session state. On a quiescent stop it restores the
lender's route and presentation under session serialization. A terminal
observation can precede final reaping. Use call 39 to obtain the final result.

Op 32 accepts a background or previously stopped job. It restores the
retained live route before opening execution admission. A read already waiting
on that lease rechecks authority on continuation. The existing seat
synchronization rule still applies when routing invalidates the snapshot.
A background resume keeps the lender's input and preserves EACCES for
unauthorized console reads. Permanent release, revocation and session closure
retain their existing checks. If release wins before stop handback, the job
may resume in the background and its released input lease stays terminal.

For both ops, EINVAL means a bad layout or nonzero unused field. EOPNOTSUPP
means an unsupported descriptor version. Descriptor copy errors are EFAULT
or ENOMEM. EBADF means a missing, stale or wrong-type controller. EACCES
means a missing right, a controller outside the original lender's authority,
or an unavailable lease or closed session. ECANCELED means the observer
or the session lock acquisition was cancelled. EIO indicates session
recovery failure, which leaves input fail-closed.

Op 33 is for a lender waiting for its foreground job to yield or retire.
It returns EBUSY if another foreground observer is already blocked on the
job, EAGAIN if a concurrent controller operation consumes the stop before
input recovery, and EOVERFLOW if a routing generation is exhausted. Op 34
requires an active lender and reports EBUSY if the live job has no observed
quiescent stop.

A fresh keyboard C press with either Ctrl held and neither Alt nor Super held
interrupts the job on the currently routed console input lease. Native keyboard
delivery and the private hosted session's HOST_KEY producer issue this request
for their console session. Closure reserves kind 4, status 130,
detail 3 for each member whose terminal result is still undecided. A prior
exit or fault keeps its recorded result. Wake delivery runs asynchronously.
Until delivery, a member attempting to publish another child, including a new
JOB, receives ECANCELED (-125). The key report retains ordinary input
accounting, including held state. The seat evaluates interruptions once at
publication. Closing the session or losing the controlling process
terminates its jobs with the ordinary termination result if they still have no
result. The C and Rust wait-result wrappers expose the interruption detail as
`GULTALL_PROCESS_JOB_INTERRUPT` / `PROCESS_JOB_INTERRUPT`. Single-handle waits
with no deadline or a zero absolute deadline reserve no wait backing on the heap.

Control and lease-controller possession alone cannot substitute for the original
lender/recipient identity checks. Endpoint close removes one reference, not the
lease or other references. Controller close cancels its pending offer, but never
revokes an accepted loan. RELEASE of RELEASED and RECLAIM of a terminal direct
loan are successful no-ops without reset or generation change. RELEASE of REVOKED
returns EACCES. Terminal endpoints retain cause-query/close capability after
session closure. Session closure denies repeated control mutations with EACCES.

OFFER leaves the lender ACTIVE. One pending transaction per controller relationship
is allowed (EBUSY on conflict); there is no population cap. OFFER and ACCEPT
check for another live recipient lease in the session, including a suspended
lease retained for foreground resume. A conflict returns EBUSY. A rejected
OFFER leaves any previously published OFFER_RESULT unchanged.
Dead recipient/parent, closed controller, stale activation or
unauthorized relationship returns EACCES. ACCEPT with no offer returns EAGAIN.
Preparation/ENOMEM failure does not transfer ownership. Acceptance atomically
publishes both funded handles, suspends the lender and selects a fresh initially
unsynchronized lease. Old endpoints/descendants remain terminal. Later source
activation changes invalidate an offer; stale private storage is discarded when
that relationship is next accessed, cancelled, closed or its leader is reaped.
No PID lookup or IPC capability transport is used. CANCEL/DECLINE destroy private
resources and do not reset the console. Backend recovery errors return EIO even
when the terminal release/revoke itself committed; a repeated no-op is not retry.

All operations can return EBADF for unknown/closed/wrong-type handles, EACCES for
rights, ownership, domain or session failures, ECANCELED for cancelled lock or
publication admission, ENOMEM for construction and EFAULT for descriptor copies.
Counter exhaustion returns EOVERFLOW and fails closed. Descriptor/authority
failure before admission has no ownership effect. Backend reset failure leaves
RECOVERY_FAILED and no admitted foreground input. READY describes the backend;
there may be no owner, or text may be deselected. Forced recovery cancels parser
fragments, restores default attributes/cursor visibility and preserves text and
cursor position. The returning shell preserves unread reports by default, performs SYNC,
suppresses keys held at that boundary until release, then starts a clean prompt
line. Recovery is sink acceptance, not display readback.

## M19b hosted consoles

Operations 24–29 extend the existing call 45 descriptor and use the same
RDI descriptor pointer, RAX result and x86-64 clobbers. Packed geometry is one
u64 with positive u32 columns in bits 0–31 and positive u32 rows in bits 32–63.
Packed input is one u64 with an evdev key code (0–767) in bits 0–31 and a value
in bits 32–63 (0 release, 1 press, 2 repeat). Other values are EINVAL (-22).
Key injection and release publish ordinary seat reports through a private
virtual keyboard. Reports can overrun a slow reader's funded FIFO and trigger
the existing loss and SYNC contract. A Ctrl+C press on an active job also requests
interruption as described above. Key reporting can also return EIO (-5)
for a clock failure or EOVERFLOW (-75) when a sequence is exhausted. The
backend has no physical LEDs. Accepted indicator requests return zero sources.

Any process can allocate its own hosted session. HOST_CREATE allocates the
private keyboard, seat, output queue and control handle. The descriptor's
rights word is a presentation feature mask for this operation. Pass zero
for a plain host or 1 (ANSI) for a renderer implementing the subset and
recovery handling below. Other bits, a nonzero handle, or a zero dimension
return EINVAL (-22). The feature mask is immutable per session and does not
grant additional handle rights. HOST_CREATE returns ENOMEM
(-12) when a resource cannot be funded or no representable handle remains,
and EOVERFLOW (-75) when the seat identity counter is exhausted. It returns
EINVAL (-22) if the caller is already terminating when control-handle
preparation checks its state, or ECANCELED (-125) if seat setup or publication
is cancelled. Failure leaves no session installed. The control can establish
its first input owner with ROOT. Virtual ROOT rejects DELEGATE (EINVAL).
Virtual controls and endpoints
are nondelegable. ATTACH, DESELECT, SELECT and OFFER on a hosted session
return EOPNOTSUPP (-95). HOST_RESIZE through HOST_WAIT_OUTPUT on the framebuffer
session return EOPNOTSUPP. Foreground launch and input-lease checks otherwise
use the existing contract. A foreground spawn can return ENOMEM if its
session membership cannot be funded. Geometry queries report the last
HOST_RESIZE pair. Each call reads one dimension, so a pair of calls can
straddle a resize. A change to either dimension queues an empty SYN_REPORT
from the virtual keyboard. Foreground readers can query geometry on this
report without waiting for a key transition. Resending the current dimensions
does not queue a report.

Calls 0 and 30 enqueue up to 256 bytes atomically in a hosted session, and
call 37 or 44 clear adds an ordered clear/home record. They can park when the
bounded queue is full. Draining wakes writers and closing or cancellation
ends their wait with EACCES (-13) or ECANCELED (-125), respectively. A
zero-length write enqueues nothing. No additional register or I/O descriptor
fields are used. The renderer decides which presentation controls it supports.
Feature operation 3 on calls 37 and 44 requires QUERY and returns 1 for the
framebuffer's existing ANSI subset or the host's advertised mask (1 for
graphical Terminal, 0 for a plain host). Unsupported framebuffer queries
return EOPNOTSUPP. The graphical Terminal applies [its ANSI subset](M19c-IMPLEMENTATION.md)
to the byte stream in userspace. Its clear/home record clears to the default
background and homes while preserving parser state, pending UTF-8, style and visibility.

HOST_DRAIN consumes one record only after validating the full writable
resident buffer and committing a successful copy. EFAULT (-14) for invalid
destination, EAGAIN (-11) for no available record, EACCES for closed session
and ECANCELED for a cancelled drain leave the record unconsumed. On error,
discard tentative destination bytes. On success only the reported positive
prefix is initialized by the operation. A result of zero consumes a
clear/home record without writing the destination. A result of 257 consumes an
ANSI recovery boundary without writing the destination. The graphical renderer
flushes an incomplete UTF-8 scalar as U+FFFD using the current style and
cursor position. The renderer then cancels partial ANSI parsing, restores the
default style and shows the cursor. ANSI hosts receive the boundary
in FIFO order before the next foreground owner is admitted, including on
recovery from owner death. Adjacent reset boundaries can coalesce. Reset
publication needs neither an ordinary FIFO slot nor a wait for the renderer.
Keep the full destination resident and exclusively writable throughout the
call even when the next record is a control. The kernel retains no caller
address after return.

HOST_WAIT_OUTPUT parks when the queue is empty, including before the first
write. Queued clear/home and reset boundaries are readable work too. This call neither
reserves nor consumes a record and does not guarantee a later drain against
another consumer. Closure wakes the waiter with EACCES (-13) and process
cancellation returns ECANCELED (-125).

C and Rust expose the op constants, gultall_console_geometry /
console_geometry and gultall_console_key / console_key for packing,
the output buffer length and the reset return constant. The existing gultall_console_session /
console_session and gultall_console_control / console_control wrappers
forward the operations. EBADF (-9) covers invalid or wrong-type handles,
EACCES covers inadequate rights or a closed session, ECANCELED covers
cancelled admission. The descriptor copy returns EFAULT (-14) for an unreadable
descriptor or ENOMEM (-12) if populating its source pages exhausts memory.

CLOSE_SESSION, closing the hosted control handle, or its owner's exit
revoke the session, wake input/output waiters and request termination of
all live processes spawned on the session's foreground leases. This includes
a borrower that explicitly released its lease while it was still running.
Standard process completion still waits for resource teardown. Processes
spawned without a foreground lease have their normal independent lifetime.

### M22 kernel log replay

Open `/dev/klog` with READ (optionally METADATA). WRITE or CONTROL at open
returns EACCES. Each open captures a finite interval of public kernel records.
Boot records produced before the shared clock is available have timestamp zero
and retain their insertion order.
Duplicated handles share the cursor. Call 29 with offset zero returns bytes
from one timestamped line, a short positive count, or zero at the captured
end. A nonzero offset returns ESPIPE. A zero-length read preserves the cursor.
EOVERFLOW reports eviction and advances to the surviving part of the interval.
An already staged line survives eviction. EFAULT on invalid resident output
and ECANCELED on termination before delivery preserve its unread bytes.
Device-specific ioctls are unsupported. The existing C and Rust file-open,
read and close bindings use the ordinary filesystem descriptors unchanged.

M30a also provides `/dev/klog-follow` with the same open rights and read
descriptor. Its cursor starts at the oldest record retained at open and
continues in sequence as records arrive. A positive-length read at the current
end waits until a record arrives or the task is cancelled. The reader reports
EOVERFLOW before resuming at the oldest surviving record. A zero-length read
returns zero immediately. Independent opens have independent cursors and
waits. Duplicated handles share a cursor and serialize reads. An in-flight read
retains its open description through handle close. Terminating the task
cancels its wait and releases the reference.

## Call 47: power_transition (M26, M28c)

RDI is action 3, remounting the running system root read/write. RSI and
RDX are ignored. This call uses the standard register, flags and memory
clobbers and takes no pointer. The packaged remount process consumes its
one-shot grant from the brokered launch. Bootstrap init retains a live-only
operation. The C and Rust wrappers take the action word and return signed RAX. Remount returns
zero on success, including when the root is already writable. Local shutdown
and reboot use [call 54](#call-54-local-power-and-logout-m32a).

| RAX | Condition |
| --- | --- |
| -13 EACCES | Caller lacks live bootstrap authority or an unused brokered remount grant in an active session. Checked before the action selector. Retrying after a valid brokered attempt returns this error even if the original storage operation failed. |
| -22 EINVAL | Eligible caller supplied an unsupported action. The brokered grant remains unused. |
| -95 EOPNOTSUPP | Unsupported platform or storage operation, no remountable system root, or unsupported journal format. |
| -16 EBUSY | Another init thread is already attempting remount, shutdown, or reboot. |
| -12 ENOMEM | Allocation failed while preparing the action or doing storage I/O. |
| -5 EIO | Native checkpoint, journal validation or device I/O failed. |
| -30 EROFS | The device reported read-only media. |
| -125 ECANCELED | Storage admission or I/O reported cancellation. |

All actions run in sleepable process context and share the machine action
interlock. Remount prepares the existing root's journal and orphan worker
before admitting writes. Failure leaves the root read-only and allows retry.
The root's identity and current handles are preserved. Existing open
descriptors keep their original rights. The next boot publishes root read-only.

On the designated M27 ThinkPad USB-root profile, the committed shutdown
quiesces xHCI and runs firmware S5 preparation before entering soft-off.

## Runtime RAM filesystem ioctls (call 37, M45a)

Pass a filesystem directory handle with METADATA in RDI, operation 0x500
(mount) or 0x501 (unmount) in RSI, and a readable descriptor address in RDX.
The C wrapper is `gultall_ramfs_ioctl` and the Rust wrapper is `ramfs_ioctl`.
The descriptor holds five little-endian u64 fields in order: size (40),
version (1), flags (0), path pointer and path byte count. The path is
resolved relative to the directory handle or from the namespace root if
absolute. Keep the descriptor and counted path readable until the call
returns. RAX returns zero on success or negative errno. RCX and R11 and the
standard flags and memory clobbers apply.

The caller needs traversal and metadata rights on the base and mutation
rights on the covered directory. The ordinary mount and sticky-directory
checks apply. A successful mount publishes a fresh writable instance with
the covered directory's ACL. Mounting over a populated directory returns
ENOTEMPTY. Mount roots and reserved directories return EBUSY. Bad handle,
path and descriptor, denied authority, cancellation and allocation errors
use the ordinary VFS and ioctl errors. Failed requests publish no instance.

Only mounts created by 0x500 can be detached using 0x501. The path must
select the mount root, otherwise the operation returns EINVAL. A pinned
mount, including an open file, cwd or nested mount, returns EBUSY. On a
successful detach the topology drops its reference and releases the
instance and its contents. The covered directory is visible again.

## Native block-device ioctls (37, M29d)

Open a disk or partition in `/dev` using call 27. An alias resolves through
ordinary pathname lookup to the same device. Call 37 uses RDI for the
invoking handle, RSI for the operation and RDX for the request address.
RAX returns signed success or negative errno. RCX and R11 are clobbered,
with the standard flags and memory clobbers. The C wrapper is
`gultall_disk_ioctl` and the Rust wrapper is `disk_ioctl`. Syscall 49 is
unassigned and returns ENOSYS.

All operations take a 56-byte request. Its little-endian u64 fields at
offsets 0, 8, 16, 24, 32, 40 and 48 are size (56), version (1), flags (0),
revision, cursor, buffer address and byte length or capacity. For
operations 0x400–0x408, callers should zero unused fields. A valid
invoking handle supplies all primary device authority. The kernel checks
its rights and block backend before reading the request. Secondary handles
are checked separately in the caller's handle table.
For operations 0x409–0x41f and 0x426, the fields below are required.

| Operation | Rights | Input and output |
| --- | --- | --- |
| 0x400 Info | METADATA | Whole-disk or partition handle and a writable 480-byte record. Returns 1. |
| 0x401 Partition | METADATA | Whole-disk handle, the previous partition ordinal as cursor (0 to begin), and a writable 480-byte record. Returns 1 for the next occupied entry or 0 at end. MBR primary ordinals are 1–4 and logical ordinals begin at 5. A detected bare volume uses ordinal 1. |
| 0x402 Replace GPT | CONTROL | Whole-disk handle and the revision shown to the operator. Writes and flushes a GPT with one aligned Linux filesystem partition. Returns 0 after readback and publication. |
| 0x403 Format ext4 | CONTROL | Unmounted GPT partition handle and the revision shown to the operator. The buffer and length can supply a counted UTF-8 volume label (at most 16 UTF-8 bytes, no leading or trailing whitespace or control characters). Both are zero for an unlabeled volume. Cursor 1 (`GULTALL_DISK_FORMAT_VALIDATE_LABEL` / `DISK_FORMAT_VALIDATE_LABEL`) validates the label and target revision without writing, and cursor 0 formats. The GPT type does not select the formatter. An EFI System Partition on a disk backing a boot mount returns EBUSY. Returns 0 after writing and flushing the new ext4 filesystem. |
| 0x404 Mount | CONTROL | Linux GPT partition handle and a readable name of 1–255 bytes for a new mount point directly under /mnt. Returns 0 after publishing a writable ext4 mount. |
| 0x405 Rescan | CONTROL | Whole-disk handle. Reads and verifies both GPT copies and publishes partition nodes. Returns 0. |
| 0x406 Mount path | CONTROL | Linux GPT partition for ext4, or a published hot-plug volume containing ext4, FAT32 or exFAT. Buffer contains the counted path. Revision is zero or an open METADATA handle to the exact directory the operator approved covering. Cursor bit 0 requests read-only inspection without replay or disk writes. Cursor bit 1 confines access to the calling login session. FAT32 and exFAT mounts outside recovery always use login scope. A zero cursor selects writable mode. Unknown bits return EINVAL. Returns 0 after publishing the mount. |
| 0x407 Unmount | CONTROL | Mounted partition handle. A session mount requires the active session that created it. Returns 0 after flush and detach. |
| 0x408 Query mount path | METADATA | Mounted partition handle and a writable buffer with the supplied capacity. Returns the current absolute path byte count. No NUL terminator. |
| 0x409 Check ext4 | METADATA | Unmounted Linux GPT partition, revision and cursor zero, writable 40-byte check record. Reads only. Returns 0 with the audit result. |
| 0x40a Repair ext4 | CONTROL | Same partition and output as Check. Pass the confirmed revision and cursor zero. Returns 0 with the repair and audit result. |
| 0x40b Next recovery file | METADATA | Same partition, revision zero, cursor is the preceding u32 inode (0 to begin), writable 16-byte result. Returns 1 with the next file or 0 at end with the result untouched. Reads only. |
| 0x40c Recover file | CONTROL | Same partition, cursor is the u32 source inode, and revision holds the retained destination handle with WRITE and TRUNCATE. Buffer and length are zero. Returns 0 after copying data and setting the exact length on the empty regular file on another writable native ext4 volume. |
| 0x40d GPT bounds | METADATA | Whole-disk handle, Info revision, cursor zero, and a writable 32-byte record. Returns 1. Four u64 fields give first usable LBA, last usable LBA (both inclusive), entry count, and start alignment in LBAs. With no verified GPT, reports the supported initialization bounds. |
| 0x40e Append GPT | CONTROL | Whole-disk handle, confirmed Info revision, cursor zero, and a readable array with length in bytes. Each 16-byte record holds the aligned first LBA and nonzero logical block count as two u64 fields. Returns 0 after both GPT copies have been flushed, read back and verified, and partition nodes have been published. |
| 0x40f GPT table | METADATA | Whole-disk handle, Info revision, cursor zero, and a resident writable 16,384-byte table. Requires a verified GPT. Returns 1 with every slot in ordinal order. |
| 0x410 Write GPT | CONTROL | Whole-disk handle, confirmed Info revision, and a readable 16,384-byte proposed table. Cursor zero edits a verified GPT. Cursor one initializes a disk without a verified GPT and writes a protective MBR. Returns 0 after exact readback of both copies and node publication. |
| 0x411 Ext4 format capacity | METADATA | Whole-disk handle and Info revision. Cursor is the proposed partition's logical sector count. Buffer and length describe a resident writable 32-byte result. Returns 1 and performs no media I/O. |
| 0x412 Reserve installation | CONTROL | Whole-disk handle and Info revision. Cursor zero. Buffer and length describe a readable 72-byte plan. Returns 0 with write exclusion in effect. |
| 0x413 Commit installation GPT | CONTROL | Owning whole-disk open. All request fields after flags are zero. Writes the staged table and returns 0 after verified publication. |
| 0x414 Format installation partition | CONTROL | Owning whole-disk open. Cursor is a current CONTROL partition handle for the reserved root or fresh data role. Revision, buffer and length are zero. Returns 0 after formatting and flushing. |
| 0x415 Release installation | CONTROL | Owning whole-disk open. All request fields after flags are zero. Returns 0 after releasing the reservation. |
| 0x416 Mount installation volume | CONTROL | Owning whole-disk open. Cursor is the root or fresh data CONTROL partition handle for revision 0 (populate) or 1 (verify), the retained data CONTROL handle for revision 2 (inspect), or the fresh data CONTROL handle for revision 3 (verify accounts). Buffer and length zero. Returns 0. |
| 0x417 Seal installation volume | CONTROL | Owning whole-disk open. All request fields after flags are zero. Flush a writable private mount before detaching, or end the readback mount. Returns 0. |
| 0x418 Installation file operation | CONTROL | Owning whole-disk open and a readable 80-byte file request. Revision and cursor zero. Returns 0 for creation or a byte count for I/O. |
| 0x419 Begin ESP transfer | CONTROL | Owning whole-disk open and the reserved ESP CONTROL handle in cursor. Length is the image size in bytes. Revision and buffer zero. Returns 0 once the partition and verified system stages are checked. |
| 0x41a Write ESP chunk | CONTROL | Owning whole-disk open. Revision is the next byte offset, cursor zero, and buffer/length specify a readable whole-sector chunk. Returns 0. |
| 0x41b Flush ESP | CONTROL | Owning whole-disk open. All request fields after flags are zero. Makes the complete transfer durable and begins readback. Returns 0. |
| 0x41c Verify ESP chunk | CONTROL | Same request as 0x41a, with offset restarting from zero and the expected sector bytes. Returns 0 when those bytes match stable media. |
| 0x41d Inspect offline ESP | CONTROL | ESP partition handle, Info revision, first logical sector in cursor, and a resident writable byte-addressable buffer. Length is a positive multiple of the logical sector size, up to 4096 bytes. Returns the byte count. Cannot run against a reserved disk. |
| 0x41e Format FAT32 | CONTROL | Same handle, revision, optional volume label and validation cursor as Format ext4. An empty label produces an unlabeled volume. Nonempty labels must be valid UTF-8 with no leading or trailing whitespace, control characters, or `*?.,;:/\|+=<>[]"`, must not match `"NO NAME"` (ASCII case-insensitive), must map every non-ASCII character through the FAT worker's CP437 table, and must encode to at most 11 CP437 bytes (space-padded in BPB `BS_VolLab` and the root volume-label directory entry, escaping a leading `0xE5` byte as `0x05`). Returns 0 after writing and flushing a new FAT32 filesystem. |
| 0x41f Format exFAT | CONTROL | Same request and result as 0x41e, with exFAT written instead. Labels must be valid UTF-8 with no leading or trailing whitespace, control characters, or `"*/:<>?\|`, and must encode to at most 11 UTF-16 code units. Nonempty labels write an `0x83` root volume-label directory entry. |
| 0x426 Query volume label | METADATA | Partition handle, revision and cursor zero, and a writable buffer with the supplied capacity. A session mount requires the active session that created it. Mounted partitions return the cached UTF-8 label without media I/O. An unmounted removable partition is probed for ext4, FAT32 or exFAT using read-only media I/O. An unmounted nonremovable partition returns ENOENT, a busy removable partition returns EBUSY, and an unrecognized filesystem returns EOPNOTSUPP. Returns the label byte count (0 if unlabeled) or ERANGE if the buffer is too small. No NUL terminator. At mount time, ext4 reads `s_volume_name` (NUL- and trailing-space-trimmed UTF-8), FAT32 checks the first 64 sectors of the first root cluster for a volume-label entry and falls back to BPB `BS_VolLab` (trailing spaces stripped, `"NO NAME"` treated as unlabeled), and exFAT checks the first 64 sectors of the first root cluster for an `0x83` UTF-16LE label (trailing spaces stripped); invalid UTF-8 or control characters normalize to unlabeled. |

Operations 0x420–0x425 are reserved for the kernel-launched filesystem
worker's original thread. RDI is zero. An ordinary process receives
EACCES, even if it holds disk CONTROL. The worker has only its assigned
partition, which remains tied to the exact attachment. Its request
descriptor has the 56-byte layout above, with flags and revision zero.

| Operation | Input and output |
| --- | --- |
| 0x420 Receive | Zero cursor and a resident writable 36,864-byte buffer. Waits for one kernel FUSE request and returns its byte count. FORGET consumes the request without a reply. |
| 0x421 Reply | Zero cursor and a resident readable FUSE response of 16–36,864 bytes. Finishes the current request and returns zero. |
| 0x422 Geometry | Zero cursor and a resident writable 24-byte result. Returns zero and sets three u64 values for partition sectors, logical sector bytes and read-only mode (0 or 1). |
| 0x423 Read | Cursor is the first partition-relative sector. Length is a positive whole-sector byte count of at most 4096. Buffer must be resident and writable. Returns the byte count. |
| 0x424 Write | Same request as Read with a resident readable buffer. Returns the byte count or EROFS for a read-only partition. |
| 0x425 Flush | Cursor, buffer and length are zero. Returns zero after flushing the assigned writable partition, or EROFS for a read-only partition. |

Reply and sector operations require an outstanding FUSE request and return
EIO after the worker channel closes. Invalid descriptors and out-of-range
sectors return EINVAL. Invalid user buffers return EFAULT. The kernel
checks the response length, request number and operation result before
passing data into the VFS. Server exit, a transport timeout, or a
malformed response closes the channel and fails pending I/O.

The FAT32 and exFAT formatters return ENOSPC for a span too small for the
required allocation metadata or data clusters, and EOPNOTSUPP if its sector
size, offset or cluster geometry cannot be represented. For 0x403, 0x41e and
0x41f, an unknown cursor bit, mismatched zero buffer/length, invalid UTF-8,
leading or trailing whitespace, control characters, filesystem-forbidden
characters, `"NO NAME"` (ASCII case-insensitive) on FAT32, or a character
outside ASCII/CP437 on FAT32 returns EINVAL; a raw label buffer longer than
44 bytes or an encoded label exceeding 16 UTF-8 bytes (ext4), 11 CP437 bytes
(FAT32) or 11 UTF-16 code units (exFAT) returns ENAMETOOLONG; and an
inaccessible label buffer returns EFAULT. Formatting returns
EOPNOTSUPP for a non-GPT partition, ESTALE for a changed disk revision, and
EBUSY for a reserved or mounted target or a protected boot ESP. I/O or
cancellation failure can leave
partially published metadata. Inspect the medium before reusing the target.

A read-only ext4 mount returns EBUSY when restoration or journal replay is
required. A session mount requires a hot-plug partition and a zero revision.
Its path must be a new, direct child of `/mnt`. It returns EACCES when the
caller lacks an active signed-in session. Ordinary ext4 access checks apply
within that session. After session retirement, the kernel flushes and
detaches the mount once open references drain. Surprise removal detaches
lost mounts and removes the disk's device entries. Once removal completes,
disk ioctls on retained block handles return ENODEV, while in-flight device
I/O and I/O on retained filesystem references return EIO.

In installed recovery, a direct foreground launch of the native
`/bin/disk` command from the protected recovery shell receives authority
for Mount path and Unmount. The process must still supply CONTROL and
meet ordinary VFS checks. The grant includes reusing empty directories
directly beneath `/mnt` despite its sticky ownership check.
That authority stays with the admitted process.
Other mutating disk requests in installed recovery return EACCES.

Revision 2 of 0x416 validates the protected account database and its home
bindings in the kernel. The private mount permits only sealing and releasing.
File operations return EACCES on that mount. Same-disk replacement requires a
successful inspection and seal before root formatting. Bitblast reserves both
targets and performs this step before any target writes on split disks.
Missing account storage returns ENOENT, malformed data returns
EBADMSG, an unsupported format returns EOPNOTSUPP, and a mismatched partition
or home binding returns ESTALE. Incorrect file types and protection on the
account store return EACCES or ENOTDIR. Other VFS and device errors apply.
Revision 3 requires a sealed freshly populated data volume. It performs the
same account validation and then permits ordinary installer file readback
on that private mount. A system root or retained partition is invalid for
revision 3 and returns EACCES.

The format capacity record has four little-endian u64 fields at byte offsets
0, 8, 16 and 24. They are ext4 block bytes, total ext4 blocks, initial free
blocks after filesystem metadata and journal allocation, and initial free
inodes. The formatter and query use the same layout calculation. The query
does not validate a proposed starting LBA or check whether a partition fits
alongside other entries. Use GPT bounds and table validation for that.
An undersized span returns ENOSPC. An unsupported sector size or ext4 block
count returns EOPNOTSUPP. A partition handle, count beyond the disk, or
incorrect result length returns EINVAL. A stale revision returns ESTALE.
An unavailable disk map returns EIO. The ordinary rights, cancellation and
output validation errors apply.

The installation plan holds nine little-endian u64 fields at offsets 0 through
64, in order. Size is 72, version is 1 and flags is zero. Edit is 0 for the
current GPT, 1 to edit a verified GPT or 2 to initialize without one. Table is
zero for edit 0, otherwise it addresses a readable 128-slot GPT table with the
same format and GUID generation rules as 0x410. The last four fields are the
ESP, root, fresh data and retained data slots. A zero omits that role. ESP and
root must occur together on one disk. Data roles are exclusive, and retaining
data requires edit 0. At least one role is required. The kernel snapshots the
plan and table before acquiring the disk gate and independently checks the
geometry, on-media GPT, role types and formatter minimum capacities.

Call 59 supplies the installer approval that governs this range. Reserve
every reviewed disk before inspecting and sealing retained data. The kernel
admits the first GPT or filesystem write after confirming the complete
reservation set, on-media GPT and reviewed revisions. Competing leases,
ordinary disk mutations while reserved, mounted targets and disks backing
the current boot return EBUSY. Read-only metadata remains available.
Each reservation belongs to the exact open and admitting process. Subsequent
operations require the complete set with its expected revisions. GPT
publication advances the partition generation. Reopen partition handles
before continued access. Successful format advances the expected disk
revision.

A changed plan, stale layout or missing reviewed reservation can return
ESTALE. Invalid plans or calls out of order return EINVAL or EBUSY.
A partition outside the approved role, absent approval, or different owner
returns EACCES. Filesystem and device errors propagate. A reservation or
pre-write check failure invalidates the approval and drops any acquired
leases. Closing a required open or retiring the recipient invalidates further
writes and releases the leases after admitted I/O drains. Releasing one
owning open ends that installation attempt. Operations already committed
remain on disk.

Offline ESP inspection is read-only and requires an active live login or
its qualification storage grant. The dedicated qualification kernel can issue
a process-bound installer grant for the selected disposable attachment through
service spawn role 5. Its native storage operations still apply disk and
per-open ownership checks. An out-of-scope attachment returns EACCES.
Installed missing-data recovery returns EACCES for block CONTROL and permits
metadata inspection.

The installation file record holds ten little-endian u64 fields, in order.
Size is 80, version is 1 and flags is zero. The remaining fields are action,
path address, path bytes, mode, file byte offset, buffer address and length.
The counted relative path is 1 to 256 bytes and resolves exclusively within
the installed volume. A path longer than 256 bytes returns ENAMETOOLONG.
Each ext4 name is limited to 255 bytes. A longer final name on creation
returns ENAMETOOLONG. Empty components, `.` and `..` are invalid. No
symlinks are traversed. The private mount is invisible to ordinary filesystem
opens.

| Action | Additional fields |
| --- | --- |
| 1 mkdir, 2 create | Mode 0–0777 octal. Offset, buffer and length zero. |
| 3 symlink | Mode 0777 octal and offset zero. Buffer and length are the counted target bytes, with no NUL. Staging accepts 1–4096 bytes. Ext4 requires the target to be shorter than its filesystem block, so the 4096-byte installer block size allows targets of 1–4095 bytes. A 4096-byte non-NUL target returns ENAMETOOLONG. Zero length, a length above 4096, or any NUL returns EINVAL. |
| 4 write, 5 read | Mode zero, file offset and a counted data buffer. A short count reports the transferred prefix. |
| 6 stat | Mode and offset zero and a writable 24- or 48-byte record. Returns the record length. The first three u64 fields hold kind (1 directory, 2 file, 3 symlink), mode and byte size. The 48-byte record appends the durable ext4 UID, inode number and inode generation as three u64 fields. |
| 7 readlink | Mode and offset zero and a writable buffer. Returns the counted link target or ERANGE if it does not fit. |
| 8 mkdir with owner | On the writable fresh data mount, atomically create a directory with mode 0700, the nonzero u32 local UID supplied in offset and the owner-only ACL for the supplied account UUID. Mode is zero. Buffer points to 16 readable UUID bytes, length is 16. Returns 0. Other writable roles return EACCES, a bad buffer returns EFAULT, and a nil UUID, invalid UID or incorrect extent returns EINVAL. |

File writes and creation require the writable mount and return EROFS during
readback. A private readback mount issues no writes or flushes. It returns
EBUSY when the volume needs restoration or replay and EIO when the journal
requires replay without a corresponding ext4 recovery flag. In scope,
ordinary VFS errors include ENOENT for a missing entry,
ENOTDIR for a traversal through a nondirectory, EEXIST for duplicate creation,
and ENOSPC for exhaustion. File reads and writes stage 1–4096 bytes per
request. ESP chunks stage positive whole sectors up to 4096 bytes. A wrong
ESP handle or reserved role returns EACCES, an oversized image returns ENOSPC
and a readback mismatch returns EIO. The ESP can be written only after the
reserved root and any fresh data on that disk were sealed and reopened for
verification. Orderly power operations report EBUSY while a reservation is active.

The 480-byte record has eight u64 fields at offsets 0 through 56. They hold
the PCI function (bus in bits 23–16, device in 15–11, function in 10–8),
logical block count of the object, logical block bytes, namespace ID (zero
for other transports), current disk revision, partition ordinal (zero for
a whole disk), inclusive starting LBA, and flags. Flags 1, 2 and 4 mean
in use, verified GPT available, and partition map unavailable due to I/O or
publication failure. Flag 8 means the mount path exceeds the 260-byte field.
The field is clear and operation 0x408 retrieves the complete path. Flag 16
identifies a runtime USB attachment. Flag 32 identifies a discovered MBR layout. Flag 64 identifies a bare filesystem spanning the device. The GUID and GPT type fields are zero for non-GPT layouts. The remaining
fixed-width fields are GUID (16 bytes
at 64), GPT type GUID (16 at 80), model (40 at 96), serial (20 at 136),
device basename (32 at 156), optional alias basename (32 at 188) and
mount path (260 at 220). GPT GUIDs use on-disk byte order. Text fields
may use their full length. Kernel-generated fields are zero-filled after the
last byte when shorter than their field width. Controller-originated models
and serials retain their device-provided padding. The GUID refers to the disk
for a whole disk and to the partition otherwise.

Callers must supply a readable descriptor and the exact input or output
buffer for the operation. The call can sleep. Requests and input buffers are copied before I/O. Output buffers must be
resident and writable on delivery. Callers synchronize concurrent access
and mapping changes throughout the call. Block-device
opens allow METADATA and CONTROL. The typed controls operate on the open
object. Ordinary file read/write has no block-data interface.

An operator-facing writer shows the current record and asks for consent
before submitting its revision. Under the per-disk gate, the kernel checks
that revision and verifies the target is unmounted. Repartitioning and
rescanning require all child volumes to be unmounted, including boot
volumes. Formatting increments the revision at admission. Repartitioning
and rescanning retire the previous partition generation. An open from that
generation returns ESTALE for these controls, even if the same name is
published again. New nodes appear together after successful verification.
A write error can follow a partial update. Replace GPT compares the current
on-media GPT with the published map after checking the revision. A mismatch
returns ESTALE before node retirement or any write. Replace generates a disk
GUID and PARTUUID after retiring the old nodes. Missing RDRAND returns
EOPNOTSUPP. Failure of an available generator or a generated identifier
collision returns EIO. For Replace GPT, EUCLEAN distinguishes a durable
replacement whose readback or node publication then failed. Rescan is
available after a partial update or failed publication.

M29c's bounds, disk and partition query records share the same revision.
Both writers reread the current GPT under the disk gate. A changed layout
returns ESTALE before a write. Append requires a verified GPT in the current
512-byte logical sector, 128-entry profile. The kernel snapshots its entire
input before acquiring the gate and validates all ranges before retiring the
old nodes. It allocates the first unused entry for each record in input order.
New entries use Linux filesystem type and new partition GUIDs. Existing
entry bytes, the disk GUID, header fields other than CRCs, and the protective
MBR are preserved. Append flushes the alternate table and header before the
primary and verifies the exact result from both copies before publication.
Under this gate, a mounted disk or child returns EBUSY and a revision or
media-layout mismatch returns ESTALE. EOPNOTSUPP indicates there is no
verified supported GPT or the CPU lacks RDRAND for GUID generation. EIO
covers failure of an available GUID generator, collision with an existing
identifier, an unavailable published map, I/O, or a mismatched readback.
EINVAL covers a wrong handle selection, nonzero cursor, invalid length,
misalignment, zero counts, overlaps or out-of-bounds
ranges. EOVERFLOW covers LBA arithmetic overflow. ENOSPC covers exhausting
the GPT slots. Invalid buffers can return EFAULT, allocation can return
ENOMEM, read-only media can return EROFS, and cancellation can return
ECANCELED. For Append GPT, EUCLEAN means verified disk data with failed node
publication. Errors after retirement leave the partition nodes absent until
a successful rescan. The two copies may differ after an interrupted write.

Each table slot for operations 0x40f and 0x410 has 128 bytes. Offsets 0 and 16 hold
the type GUID and PARTUUID in GPT byte order. Offsets 32, 40 and 48 hold
little-endian u64 first LBA, inclusive last LBA and attributes. Offset 56
holds 36 little-endian UTF-16 code units for the GPT name. A zero type denotes
an unused slot. Use a zeroed slot for deletion and a zero PARTUUID in an
occupied slot to request a new identifier. Callers synchronize concurrent
access and mapping changes for the entire array. The kernel copies the
whole input to private pages before admission. It does not write or move
partition contents and does not check filesystem boundaries when an end
LBA changes. A retained PARTUUID stays in its original slot and keeps its
start. New starts must be aligned. Attributes must be preserved for retained
entries and zero for new entries. New PARTUUIDs must be unique, distinct
from the disk GUID, and cannot repurpose an identifier from another range
or slot of the original table. Opaque unchanged entries are preserved.

Write GPT uses the same revision, mounted-volume, readback, and publication
rules as Append GPT. Wrong cursor or array length, malformed slots, duplicate
identifiers and invalid geometry within the usable range return EINVAL.
Missing a required verified table, or requesting initialization while one
exists, returns EOPNOTSUPP. The read-only table query also returns EOPNOTSUPP
if no verified table exists. Write GPT needs RDRAND to initialize the disk
GUID or to generate a requested PARTUUID. Append and Write resolve generated
identifiers before retiring nodes. Invalid memory, exhaustion, and partial I/O
have the same error meanings as above. A failed write can leave the two
copies inconsistent and the old partition nodes retired.

Operations 0x409–0x40c use the same per-disk gate as mounting, partition changes and
power preflight. Linux GPT type alone does not establish a supported ext4
layout. The 40-byte check result has five u64 fields at offsets 0, 8, 16,
24 and 32. Status is clean (0), interrupted write needs recovery (1), unsafe
with unresolved damage or unsupported layout (2), or repaired and verified
(3). Area is zero unless reporting a failure, or superblock (1), journal (2),
allocation group (3), inode (4) or directory inode (5). Subject depends on area
when reporting a failure: for allocation group (3), inode (4) and directory
inode (5), it gives the zero-based group or inode number where meaningful; for
journal (2) in Check (0x409) and Repair (0x40a), it is either zero when no
specific journal record is identified or packs the offending 32-bit transaction
sequence in the high 32 bits (`subject >> 32`) and the 32-bit logical journal
block in the low 32 bits (`subject & 0xffffffff`). Actions are a bitmask of
completed replay (1), primary superblock restore (2), recovery-flag clearance
(4), and orphan cleanup (8). Cause is the positive errno associated with
unresolved damage. The 16-byte candidate record is inode and logical byte
length as two u64 fields. Candidate IDs describe the media at the time of
each read. Recovery validates the inode again and preserves sparse holes.

All four operations return EBUSY on a mounted source and ESTALE for a
retired partition identity. Repair increments the disk revision at admission
and returns ESTALE for a stale confirmation. With the required rights, a
filesystem handle to a non-block object returns EOPNOTSUPP, and a whole
block disk without a selected partition returns EINVAL. EINVAL also covers
nonzero required-zero fields, incorrect result lengths, out-of-range u32
cursors and a nonempty or non-regular destination on writable native ext4.
EOPNOTSUPP includes an unsupported GPT partition type or destination backend.
Invalid handles or insufficient rights return EBADF or EACCES. Other errors
include EIO on unreadable or invalid
recovery data, ENOMEM for private staging, ECANCELED for process retirement,
EROFS for read-only media, ENOSPC for destination exhaustion and EFAULT for
an invalid result buffer. Check and repair surface unsupported or corrupt
metadata through the result record when possible. A repair error can follow
partial durable progress, including if delivery fails after repair. A recovery
error can leave a partial destination file. No recovery extraction writes to
the source.

Mount path accepts an existing native directory or creates the final directory
under a writable native parent. Ordinary symlink lookup applies. It refuses
mount roots, directories that contain an existing mount, /bin and /mnt/host.
A cover of an entry in a sticky directory requires ownership of the parent
or covered entry in addition to ordinary mount path authority.
For a nonempty cover, admission rechecks the directory with namespace locks
held and returns ENOTEMPTY if no matching directory handle was supplied. An
approved directory may be covered on a read-only filesystem because the mount
does not modify the directory on disk. Open references to the original
directory and its files continue to address the covered locations. Ext4
mount preparation may replay the partition's journal before attachment.
Successful unmount leaves the covered directory in place. Unmount and related device
operations share the per-disk gate. An open location, working directory or
child mount pins the mounted instance and makes unmount busy. The unmount flush
includes pending mapped data on writable ext4. A flush failure leaves the
volume mounted. Query mount path writes no partial output when
capacity is insufficient. Both path operations require valid user ranges for
the supplied byte counts.

| RAX | Condition |
| --- | --- |
| -2 ENOENT | Required directory is absent or the partition has no manual mount. |
| -5 EIO | Device or media I/O, filesystem validation, journal recovery, flush or identifier generation failed. |
| -7 E2BIG | Creating the mount-point directory or writing back mapped data during unmount would exceed the corresponding ext4 journal's transaction capacity. |
| -9 EBADF | Invalid or closed handle. |
| -12 ENOMEM | Allocation failed during I/O, scan, or mount setup. |
| -13 EACCES | The open lacks the required rights, or path authority or sticky-directory ownership denies the mount. |
| -14 EFAULT | Request or selected buffer is inaccessible. |
| -16 EBUSY | Target or relevant child is mounted, the cover is protected, the mount has retained locations, or mount topology changed. |
| -17 EEXIST | Mount or device name already exists. |
| -18 EXDEV | Recovery destination is on the source volume. |
| -20 ENOTDIR | A required directory resolved to another kind of object. |
| -22 EINVAL | Wrong request or record size, wrong disk/partition selection, invalid range, invalid mount name, or invalid format label (invalid UTF-8, leading/trailing whitespace, control or forbidden characters, `"NO NAME"` on FAT32, or non-CP437 character on FAT32) or format cursor. |
| -25 ENOTTY | Unsupported operation, including block ioctls in the qualification-only mock kernel. |
| -28 ENOSPC | The partition is too small to format, the GPT lacks free entries, or the recovery destination is full. Mount path can exhaust parent ext4 inodes or blocks while creating the mount point. Unmount can exhaust ext4 blocks while committing a dirty mapped hole. |
| -30 EROFS | Media is read-only. |
| -31 EMLINK | Creating the mount-point directory would raise its ext4 parent's link count above 65,000. |
| -34 ERANGE | Query mount path or query volume label output capacity is too small. |
| -36 ENAMETOOLONG | Mount name exceeds 255 bytes. For 0x403, 0x41e and 0x41f, the raw label buffer exceeds 44 bytes or the encoded label exceeds 16 UTF-8 bytes (ext4), 11 CP437 bytes (FAT32) or 11 UTF-16 code units (exFAT). For 0x418, the counted path exceeds 256 bytes, the ext4 creation name exceeds 255 bytes, or a staged, non-NUL symlink target reaches the ext4 block size (4096 bytes). |
| -38 ENOSYS | Retired call 49. |
| -39 ENOTEMPTY | The directory to cover is nonempty and requires approval. |
| -40 ELOOP | Mount path exceeds the filesystem symbolic-link traversal limit. |
| -75 EOVERFLOW | An arithmetic or generation counter exceeded its representation. |
| -95 EOPNOTSUPP | Unsupported version, flags, non-block backend for a recognized block operation, geometry, GPT or ext4 profile. |
| -116 ESTALE | The supplied revision or the open partition generation is stale, the on-disk GPT differs from the published layout, or an approved cover no longer resolves to the retained directory. |
| -117 EUCLEAN | GPT writes were flushed and the partition nodes could not be refreshed. |
| -125 ECANCELED | Process cancellation interrupted admission, copyout, mount or I/O. |

Call 47 fences and flushes dynamically mounted native volumes before closing
process admission under its existing action and error contract.

### Report files (27 and 29, M38a)

Call 27 opens sysfs report files with READ and/or METADATA. A metadata-only
open creates no stream. WRITE and TRUNCATE fail with EROFS and CONTROL fails
with EACCES. FS_REGULAR fails with EINVAL on report nodes.
Every logged-in user can read the hardware maps and binary ACPI tables.
Process reports retain the viewer restrictions below.

Call 29 uses the existing 56-byte I/O descriptor. Report streams require
offset zero (ESPIPE otherwise). Duplicated or transferred handles share
the sequential cursor. Open again for a fresh report. A process report
binds to its opening PID, active login and effective account when present,
and Administrator status. A nonempty read with a different subject fails
with EACCES, including on a transferred handle. A failed copy to a
nonresident or nonwritable destination returns EFAULT and preserves
staged bytes for retry. Cancellation during admission or before copyout
returns ECANCELED. See the [report contract](M38a-DESIGN.md#observation-interface)
for the JSON schema and snapshot semantics.

### Filesystem storage reporting (50, M29b)

Pass a readable 56-byte descriptor in RDI. Its seven u64 fields, in order,
are size (56), version (1), flags, filesystem handle, result address, mount
path address and mount path capacity. All modes require a METADATA handle and
the caller's current metadata authority on the selected inode, as for fs_stat.
RSI and RDX are ignored. RAX is zero on success or a negative errno. RCX and
R11 are clobbered along with flags and memory. This call is available in
production builds.

In flags-0 and `STORAGE_MOUNT` (1) modes, `result` addresses a 112-byte record
with six u64 values at offsets 0 through 40: mount ID,
backend (ext4=1, ramfs=2, devfs=3, virtio-fs=4, empty=5, sysfs=6), allocated bytes,
total bytes, free bytes and mount path length. Offsets 48 and 80 each hold a
32-byte zero-padded devfs node name without the `/dev/` prefix. A name can
occupy the entire field.

- With flags zero, both path fields must be zero. The record reports mount
  identity and inode allocation only. Ext4 uses the inode's allocated
  512-byte sectors. Ramfs counts data frames. Virtio-fs returns UINT64_MAX
  for allocation unavailable. The remaining fields are zero.
- Flag 1 (`STORAGE_MOUNT`) returns the canonical mount path as counted bytes
  without a NUL. Allocation is zero. Ext4 total bytes cover filesystem blocks
  including metadata and reserved space. The checkpoint-protected free-block
  count includes reserved free blocks. Native volume and parent-disk names are
  supplied when the backing span has published devfs nodes. Non-ext4
  backends report zero capacity and empty names.
- Flag 2 (`STORAGE_MEDIA`) requires both path fields to be zero and writes a
  single little-endian u64 media class (`0` unknown, `1` fixed, `2` removable)
  to `result` instead of the 112-byte record. `STORAGE_MOUNT` and
  `STORAGE_MEDIA` are mutually exclusive; combining them (`flags = 3`) returns
  EINVAL (-22).

The result and path ranges must be disjoint and output pages must be
resident and writable at delivery. Failure leaves all outputs unchanged.
EBADF (-9) means an invalid or wrong-kind handle. EACCES (-13) means the
handle lacks METADATA or current authorization fails. The latter includes
ACL or tag membership changes and private-home bindings on retained or
transferred handles.
EINVAL (-22) covers a malformed descriptor, overlapping ranges, combined
`STORAGE_MOUNT | STORAGE_MEDIA` flags (3), or nonzero path fields with flags
zero or `STORAGE_MEDIA` (2). EOPNOTSUPP (-95) covers unknown flag bits (outside
`0x3`) or versions.
ERANGE indicates insufficient path capacity. EFAULT indicates an invalid
input or output range. Additional failures include ENOENT for a detached
mount path, EOVERFLOW for an unrepresentable path, ENOMEM for private
staging, EIO for storage or metadata failure, and ECANCELED upon process
retirement.


## Call 51: anonymous pipe creation

RAX=51. RDI is the address of a resident, writable 16-byte output record of two
little-endian u64 words, `read` at byte 0 and `write` at byte 8. RSI/RDX are
ignored. Clobbers RCX and R11 as above. Success returns 0 in RAX and two
caller-owned handles (kind 15 with READ=1, kind 16 with WRITE=2). Close with
call 13. C uses `gultall_pipe_create` with `gultall_pipe_ends`; Rust uses
`pipe_create` with `PipeEnds`. The caller must synchronize mapping changes,
buffer accesses and use or close of the returned handles.

EFAULT (-14) means the output is invalid, nonresident or unwritable. ENOMEM
(-12) means backing or handle identity exhaustion. ECANCELED (-125) means the
caller lost its resident VM acquisition to cancellation. EINVAL (-22) means
handle reservation found the process terminating. Both slots and the pipe are
funded before publication. Errors publish neither handle nor output words.

Use calls 29/30 with the existing filesystem I/O descriptor and offset zero.
A wrong-direction, stale or unknown handle returns EBADF (-9), missing rights
EACCES (-13), and a nonzero offset ESPIPE (-29). Transfer behavior and remaining
errors are as described for pipes below. Pipe handles can be passed at equal or
reduced rights in explicit startup grants and can serve as standard stream
sources. They have no IPC attachment transfer or namespace entry.

## Call 52: standard stream I/O

RAX=52, with operation in RDI, address in RSI and byte count in RDX.
The syscall clobbers RCX and R11. On success RAX contains a byte count, the
query result or zero for successful SYNC. Negative RAX contains errno.

| RDI | Operation | RSI and RDX |
| --- | --- | --- |
| 0 | Read stdin | Resident writable output address and maximum byte count |
| 1 | Write stdout | Readable input address and requested byte count |
| 2 | Write stderr | Readable input address and requested byte count |
| 3 | Query stdin kind | Both zero. Returns 1 for a console seat and 0 for a file or pipe. |
| 4 | Synchronize console stdin | RSI points to the same writable seat SYNC descriptor and output array as endpoint ioctl 0x201. RDX must be zero. |

C wrappers are `gultall_stdin_read`, `gultall_stdout_write`, `gultall_stderr_write`,
`gultall_stdin_is_console` and `gultall_stdin_sync`. Rust provides `standard_io`
for operations 0–2 and `stdin_is_console` and `stdin_sync` for the other
operations. Keep all selected input and output buffers live and coordinate
concurrent mapping and data access until return. Call 0 is the compatibility
stdout entry point with the existing 256-byte clamp.

Pipe transfer is a FIFO byte stream with one page of per-pipe storage. A
nonzero read waits for data or the last writer to go away, and returns zero
only after all buffered bytes drain and no writer remains. A write waits for
room for its clamped prefix (up to 256 bytes, copied as one unit) or returns
EPIPE (-32) when the last reader goes away. An outstanding operation retains
its end during the syscall. Zero-byte pipe operations return zero immediately.
EFAULT (-14) covers an invalid user interval, unreadable input or nonresident
or unwritable output. A failed output copy leaves unread bytes queued. ENOMEM
(-12) means demand backing could not be acquired while staging write input.
ECANCELED (-125) covers cancellation while transferring or parked. The
user-interval check returns EOVERFLOW (-75) for a count beyond isize::MAX.

File transfer uses the corresponding positional file I/O behavior from
[calls 29 and 30](#filesystem-calls-2736-m9c), including error and committed
prefix handling, and advances the binding's cursor by bytes returned. Append
bindings select EOF per staged chunk under the contract of call 30.
Overflow of the cursor plus requested count returns EOVERFLOW (-75);
cancelled cursor acquisition returns ECANCELED (-125). Console transfer
uses the existing endpoint read/write contracts, including the 40-byte seat
record alignment, active lease, loss, writable output and cancellation
requirements for input and the 256-byte console write clamp. SYNC preserves
the existing seat descriptor and errors. It returns ENOTTY (-25) for
file/pipe stdin. The kind query requires the appropriate default input right
if no explicit binding exists, but does not require an active lease.
Missing default console rights return EACCES (-13), cancelled console
binding acquisition returns ECANCELED (-125), and malformed operations or
reserved arguments return EINVAL (-22).

### M32a login spawn descriptor

Version 5 appends a local login control handle at byte offset 152, for a
total size of 160 bytes. Only bootstrap init may use it. The child receives
the specified active account and login before publication and begins with
the verified home as its working directory. The child startup record stays
at version 4. A greeter launch has no account home and inherits init's
working directory. Versions 2–4 inherit the caller's membership and working
directory. Publication into a closed login returns ECANCELED. An ordinary
caller supplying version 5 returns EACCES. Other spawn fields and errors
retain their existing meanings.

### M38c protected service spawn

Version 6 extends version 5 to 168 bytes and appends a service role at
byte offset 160. The session word at offset 152 may be zero for a
service outside a login. Only bootstrap init can use this descriptor.
The role is immutable, applies only to the new process, and cannot be
inherited or passed to peers. Startup retains version 4.

| Role | Session and authority |
| --- | --- |
| 0 protected process | Uses the same protected native snapshot and delegates the explicit startup grants. During volume recovery, the foreground protected `/bin/shell` started by init also receives the recovery launch scope described under call 54. |
| 1 crash consumer | No login. Authorizes privileged call 58 operations and the bounded crash-history storage operations. |
| 2 runas broker | No login. Its separate scoped RECEIVE grant identifies the session it can broker. |
| 3 greeter | Active sign-in or prompt session. Only the pre-login sign-in session permits power requests. |
| 4 compositor | Active signed-in session, or no login for the system desktop. Local logout requires a signed-in session. |
| 5 qualification storage fixture | Qualification storage image only. No login. Permits native installer operations on the exclusive fixture attachment pinned at launch. Production kernels treat this role as unknown. |

The kernel resolves the absolute native service path through protected
bindings and maps the captured snapshot. Unsafe bindings or unauthorized
caller and role scope return EACCES. Unknown role or invalid descriptor
returns EINVAL. A script in a protected service launch returns ENOEXEC.
An existing crash consumer returns EBUSY. A missing fixture attachment
returns ENODEV, and multiple matching fixture attachments return EEXIST.
The native loader's I/O and allocation errors apply. The call takes its
descriptor in RDI, returns a completion handle or negative errno in RAX,
and retains the normal RCX, R11, flags and memory clobbers.

## Call 53: local login control

Pass a readable descriptor address in RDI. RSI and RDX are ignored.
RAX returns a nonnegative result or negative errno. Normal register, flags
and memory clobbers apply. All offsets are bytes. The header has size `96`,
version `1` and flags zero at offsets 0, 8 and 16. Operation, handle, account
ID, login name address and counted login bytes are u64 at offsets 24, 32,
40, 48 and 56. The 16-byte on-disk GPT GUID begins at offset 64. Ext4 inode
number and generation are u64 at offsets 80 and 88 and must fit u32.
Operations 1, 11, 17, 18 and 24 use size `112`, version `2` and append the non-nil
16-byte account UUID at offset 96. Version 1 of operation 1 returns EOPNOTSUPP.

| Operation | Inputs and result |
| --- | --- |
| 1 create | Bootstrap init only. Handle is zero. Supply an account ID, counted login name, partition GUID and home binding taken from a verified account record. Returns a local control handle. The kernel verifies the partition and the direct native directory's type, local UID, mode `0700`, inode, generation and native ACL owner UUID. |
| 2 close | Bootstrap init only. Supply a control handle. Revoke admission and request retirement of all members. Idempotent. Returns the current status below. |
| 3 status | Bootstrap init only. Supply a control handle. RAX is 0 for active, 1 for closed with pending retirement, 2 once all admitted process storage and handles have been released. |
| 4 self account | Returns the effective local account ID, or zero outside an active login. |
| 5 self session | Returns the origin login generation, or zero outside an active login. |
| 6 manage directory | Bootstrap init only. Supply an active control handle. Returns a handle with LOOKUP and PUBLISH for the login's IPC directory. |
| 7 look up directory | All fields other than the descriptor header and operation are zero. Active session members receive a LOOKUP-only handle for their login's IPC directory. A caller with no active login gets EACCES. |
| 8 create greeter | Bootstrap init only. All fields other than the descriptor header and operation are zero. Returns a control handle for the same exclusive local admission slot. The greeter has a unique session generation, account ID zero, and no account home or compositor directory. Operations 2 and 3 retire and inspect it. Either directory operation, process spawn, and VFS storage writes by the greeter return EACCES. |
| 9 create settings endpoint | Bootstrap init only. Supply an active signed-in or maintenance control handle. Returns a scoped endpoint with SEND, RECEIVE and SHUTDOWN. The endpoint holds one record of up to 33 bytes and one attachment. Bootstrap init can receive the authenticated sender envelope with call 26. Init chooses whether to publish SEND in that generation. |
| 10 create maintenance | Bootstrap init only on an installed system with mounted data. All fields other than the descriptor header and operation are zero. Opens the exclusive local admission slot with reserved account ID 2, a private IPC directory and no account home. Operations 2 and 3 retire and inspect it. |
| 11 provision home | Bootstrap init only. Version 2. Supply counted ordinary login name, nonzero ordinary local ID and UUID. Handle points to a writable 16-byte inode and generation result (two little-endian u64s). Partition and both binding fields are zero. Atomically create the protected home with owner-only ACL, or recover the matching existing entry. Returns 0. Rejects an existing entry with incompatible ownership or layout. |
| 12 account endpoint | Bootstrap init only. Supply an active signed-in control handle. Returns a scoped SEND, RECEIVE and SHUTDOWN endpoint with one sensitive record of up to 292 bytes and up to two attachments. |
| 13 prepare tags | Bootstrap init only. Supply an active signed-in control handle. Reuse name pointer and length for a contiguous array of non-nil 16-byte UUIDs in strict byte order. The empty array is permitted. A non-nil UUID in partition selects a registered account, otherwise select the origin account. Prepare an immutable membership snapshot. Returns 0. EBUSY means a snapshot is already prepared. |
| 14 publish tags | Bootstrap init only. Supply the control handle and the same UUID selector as operation 13. Atomically consume the prepared membership snapshot as the new active snapshot. Returns 0 or EINVAL if nothing was prepared. |
| 15 discard tags | Bootstrap init only. Supply the control handle and the same UUID selector as operation 13. Consume the prepared snapshot and free its backing. Returns 0 or EINVAL if nothing was prepared. |
| 16 create unlock greeter | Bootstrap init only. Supply the current signed-in session control handle. Returns a separate control handle for a confined greeter with account ID zero, a distinct generation, no home or IPC directory, and no power eligibility. It has the same process spawn and storage mutation denials as operation 8. |
| 17 provision reserved Administrator home | Bootstrap init only on an installed primary data volume. Version 2. Supply ordinal 1, the counted canonical Administrator name, the active data partition GUID and the UUID from the unbound reserved record in the protected revision 3 pending database. Both binding fields are zero. Handle points to the writable 16-byte result used by operation 11. The kernel rereads the witness before creating or recovering its private direct home. Returns 0. |
| 18 validate bound home | Bootstrap init only. Version 2. Same validated input fields as operation 1. Check the direct home and return 0 without opening a local session. |
| 19 check policy protection | Bootstrap init only. Version 1. All other fields are zero. Check that the primary data volume of an installed system or paired live image has a protected regular `/data/state/runas.jsonc` under the protected primary state directory, with its system owner, private mode and native ACL. Return 0. The caller parses the policy contents separately. |
| 20 close direct Administrator | Bootstrap init only. Version 1. All other fields are zero. Close an active direct Administrator login through normal session retirement. Return 0 if the session was closed or no direct Administrator login is active. Delegated descendants in another login are unaffected. |
| 21 check sender | Version 1. Bootstrap init supplies the origin login control handle, or `runasd` supplies its RECEIVE handle for that login. The authenticated process identity goes in account at offset 40 and the origin login generation in home_generation at offset 88. All other payload fields are zero. Returns 0 if the sender remains live in the active origin session. |
| 22 begin account retirement | Bootstrap init only. Version 1. Supply the active signed-in login control handle and non-nil account UUID in the partition field at offset 64. All remaining payload fields are zero. Return 0 and fence further admission for the UUID in this login. Init holds the fence while it writes the durable account tombstone. |
| 23 abort account retirement | Bootstrap init only. Same layout as operation 22. Return 0 and release that UUID's retirement fence. Use only after a definitive pre-publication failure. |
| 24 reserve principal | Bootstrap init only on an installed system. Version 2. Supply the active signed-in origin control handle and the target account fields of operation 18. Returns a private handle pinning the canonical target principal in that login. It cannot be exported or passed in startup grants. Close it to release the reservation. This operation does not publish a process. |
| 25 read launch context | Version 1. Bootstrap init supplies the origin control handle, or `runasd` supplies its RECEIVE handle for that login. Supply the authenticated sender process in account, origin generation in home_generation, and its hosted terminal instance in the first eight bytes of partition. Name points to a resident writable 24-byte output and name_bytes is 24. Home_inode and the second eight partition bytes are zero. Returns 0 and writes three u64 words, the session verification generation, terminal verification generation, and the job stop generation. A zero terminal or job generation means the respective binding is absent. |
| 26 forget terminal verification | Bootstrap init only. Version 1. Same sender selector as operation 25 with both buffer fields zero. Advance the hosted terminal verification generation and return 0. |
| 27 suspend verification | Bootstrap init only. Version 1. Supply the active signed-in control handle. All other payload fields are zero. Advance the session verification generation and deny new launch-context checks until resumed. Returns 0. |
| 28 resume verification | Bootstrap init only. Same layout as operation 27. Allow new launch-context checks and retain the advanced generation. Returns 0. |
| 29 capture executable | Version 1. Bootstrap init supplies the signed-in origin control handle or `runasd` supplies its RECEIVE handle for that login. Supply the authenticated sender process in account and origin generation in home_generation. Name points to the resident counted executable pathname. The partition field contains two u64 words, a principal reservation handle in the same scope and a protection selector. Selector 0 admits relative paths against the sender's current directory. Selector 1 requires an absolute path and checks caller ability to change the image or redirect a traversed binding. Home_inode is zero. Returns a private handle retaining the target and immutable executable snapshot. A script also captures its ELF interpreter. |
| 30 revalidate executable | Version 1. Bootstrap init or `runasd` supplies its private executable witness handle and leaves all other payload fields zero. Returns 0 if native path bindings and bytes still match for the live sender and reserved target. Repeats the protection checks when selected at capture. |
| 33 create runas endpoint | Bootstrap init only. Version 1. Supply the active installed or paired-live login control handle. Other payload fields are zero. Returns SEND, RECEIVE and SHUTDOWN on a scoped endpoint with one queued request byte and up to two attachments. Requests supply the reply endpoint first with SEND and SHUTDOWN. The optional second attachment is RECEIVE on a same-session unauthenticated endpoint with zero attachment capacity for counted request input. Incorrect attachment rights or order return EACCES on send. Init publishes SEND and installs RECEIVE only when starting the packaged `runasd` image outside the login. The primary RECEIVE grant is ineligible for IPC transfer or redelegation. |
| 34 runasd forget verification | Version 1. Supply the broker's RECEIVE handle, authenticated sender process in account, origin generation in home_generation and its nonzero hosted terminal instance in the first eight partition bytes. Other payload fields are zero. The kernel checks the endpoint's login and live sender and advances that terminal's verification generation. Returns 0. |
| 35 derive runas control | Bootstrap init only. Version 1. Supply the endpoint handle returned by operation 33. Other payload fields are zero. Returns SEND and SHUTDOWN without RECEIVE. Init closes its original handle once the daemon has the receive grant, so daemon retirement closes admission. |
| 36 runasd audit storage | Version 1 on installed or paired-live native ext4. Supply the broker's RECEIVE handle and selector in account. Bootstrap init may use selectors 0, 2 and 4 with the active installed login control for independent owner inspection and funding. Selectors 0 and 1 read and write `/data/log/runas/launches`, with slots 0 through 16383. Selectors 2 and 3 read and write `/data/log/runas/denials`, with slots 0 through 8191. For slot transfers supply the resident buffer in name, name_bytes 512, and the zero-based slot in home_inode. RAX returns 512 for a full transfer and 0 for a read beyond EOF or before the file exists. Selectors 1 and 3 complete a native ext4 transaction before success. Selector 4 physically funds the launch allocation and returns 0. Broker-only selectors 5 and 6 stage launch and denial writes, respectively, in the native ext4 write cache using the same slot transfer contract. Success for a staged write does not imply persistence. A later durable write drains preceding staged writes on the volume. All unused fields are zero. |
| 37 runasd policy snapshot | Version 1 on installed or paired-live native ext4. Supply the broker's RECEIVE handle, writable policy output and capacity in name and name_bytes, and a disjoint writable 24-byte result address in home_inode. With all three fields zero this is a size query. Other payload fields are zero. RAX returns the policy length. |
| 38 manage runas policy generation | Bootstrap init only. Version 1. Account selects query (0), begin (1), committed (2), or uncertain (3). An installed native volume supports all selectors. A paired live volume supports query only. For query and begin, home_generation is zero and RAX returns the generation. For committed and uncertain, home_generation is the value returned by begin and success returns 0. Other payload fields are zero. |
| 39 reserve runas target | Version 1 on installed or paired-live native ext4. `runasd` supplies its RECEIVE handle, canonical account name and length in name and name_bytes, and a writable 16-byte UUID result in home_inode. Other payload fields are zero. RAX returns a private principal reservation handle. Closing it releases the pending reference. |
| 40 bracket target tag update | Bootstrap init only. Version 1. Supply the signed-in login control in handle, begin (1) or finish (2) in account, and zero or the token returned by begin in home_generation. Other payload fields are zero. Begin returns the token. Finish returns 0. |
| 41 read runasd audit identity | Version 1 on an installed system or paired live image. Supply the broker's RECEIVE handle, writable name pointer, and name_bytes 24. Other payload fields are zero. Returns 0 and writes an opaque 16-byte boot ID and the calling broker's u64 process ID in little-endian order. |
| 42 read runasd request size | Version 1. Runasd supplies the RECEIVE grant transferred through operation 33's endpoint. All other payload fields are zero. RAX returns the queued byte count, EAGAIN if empty, or a negative errno for unavailable or unauthorized handles. The size is a snapshot. Fetch with a nonblocking receive and check the received count. |
| 45, 46 bracket credential replacement | Bootstrap init only. Version 1 with the active signed-in login control and zero unused fields. Begin (45) advances the verification generation and suspends broker admission while the credential store changes. End (46) restores admission with the advanced generation, subject to the independent desktop lock gate. RAX returns 0, EBUSY if already in the requested phase, EOVERFLOW if the generation is exhausted, or ECANCELED for a retired login. |
| 47 read active policy generation | Version 1 with the packaged broker's scoped RECEIVE handle and zero unused fields. RAX returns the active policy generation or EAGAIN during an in-progress or uncertain update. |
| 48 read parent transition ID | Version 1. Supply the packaged broker's scoped RECEIVE handle, sender process ID in account and login generation in home_generation. Supply a resident, writable 32-byte output in name and name_bytes. Other fields are zero. RAX returns 0 and the output contains the boot ID, broker PID and request sequence of the sender's most recent delegated transition, or 32 zero bytes for direct login. A stale sender returns ESTALE or ECANCELED. |
| 49 recover existing client completion | Version 1. Supply the packaged broker's scoped RECEIVE handle, sender process ID in account, login generation in home_generation and an already recorded child process ID in home_inode. Other fields are zero. RAX returns the existing WAIT handle number in that client's table, or ENOENT if no such handle remains. The caller establishes the runas request and the current audit boot before using a recorded PID. The call installs no new handle. |
| 51 check runas remount eligibility | Version 1. The packaged broker supplies the captured executable witness in handle. Set name and name_bytes to zero, or supply a resident writable 16-byte name buffer with name_bytes 16 to receive the machine-owner UUID. Other fields are zero. Returns 0 for a protected native witness whose requested and resolved paths are both `/bin/remount-root` and whose launch target is Administrator. The authenticated sender must be the direct machine owner or, on an installed system, effective Administrator. Other witnesses or principals fail with EACCES. A missing or wrong-kind handle returns EBADF, malformed fields return EINVAL, and an invalid output returns EFAULT. Storage and sender lifetime errors propagate. The operation grants no remount authority and publishes no process. |
| 52 read captured executable location | Version 1. Bootstrap init or `runasd` supplies its private witness in handle, a resident writable output in name and its capacity in name_bytes. Both buffer fields are zero for a size query. Other payload fields are zero. RAX returns the counted byte length in either mode. A copy writes exactly those bytes without a NUL terminator. This is the absolute native VFS location captured for the requested ELF or script source, after symlink traversal. It remains immutable for the lifetime of the witness. Reading it does not perform a new lookup or establish admission. |
| 53 set system clock | Version 1, bootstrap init only in an installed system. Supply the active login control handle at offset 32, authenticated sender process ID at 40, UTC Unix seconds at 64 and login generation at 88. All other payload words are zero. The process must be the live direct machine owner or effective Administrator. Returns 0 after the UTC RTC write verifies and the wall-clock anchor has changed. EACCES for an ineligible caller or sender, EBADF for an invalid handle, ESTALE for a mismatched sender generation, ECANCELED for retired scope or sender, EINVAL for malformed fields, ERANGE for unrepresentable UTC, EOPNOTSUPP for an unsupported or invalid RTC source, EAGAIN if the RTC is updating before any field writes, EIO for failed readback with verified rollback, EOVERFLOW for a failed monotonic sample with verified rollback, or EUCLEAN if RTC persistence is uncertain. The protected owner-record lookup can also return native filesystem errors. No output memory is written. |
| 54 read effective identity | Version 1. Active signed-in members may read their own effective account and current tags. Only operation, name and name_bytes carry payload values. A zero pointer and capacity query the size. Otherwise name points to resident writable storage and name_bytes is its capacity. RAX returns the byte count in either mode. The result contains two little-endian u32 fields at offsets 0 and 4 (local account ID and name length), the canonical name padded to 32 bytes at offset 8, then sorted raw 16-byte tag UUIDs at offset 40. The copy pins one immutable membership snapshot. ERANGE indicates insufficient capacity before any writes. Membership may change between calls. EACCES for callers without an active signed-in effective principal, EINVAL for invalid fields, EFAULT for invalid memory, ECANCELED if the address space is closing, and EOVERFLOW for unrepresentable output. No address is retained. |

Unused fields are zero. Keep the descriptor and counted name resident and
readable through return. No user pointer is retained. Control handles may
be closed by the owner but cannot be granted to a child or exported by IPC.
Init closes the login through operation 2 before releasing the control
handle. A single local login occupies the seat until closed and retired.
One unlock greeter can coexist with the signed-in session. Operation 16
returns EACCES for a non-user owner, ECANCELED for an inactive or stale
owner, and EBUSY while a previous unlock greeter is active or draining.
Closing the owner also closes its unlock greeter, and owner status and
replacement account for retirement of both contexts. Closing the helper
alone leaves the owner active.
The generation never repeats in the same boot. Creation returns EBUSY for
an occupied seat, ENOENT for a missing home, ESTALE for a mismatched
partition or directory binding, EIO for corrupt ACL metadata, and ENOMEM for
backing exhaustion. EINVAL
means an invalid operation, field or extent. EOVERFLOW covers identity or
admission counter exhaustion. Usual EFAULT and EOPNOTSUPP descriptor errors
apply. EBADF means the handle is absent or of the wrong kind. EACCES means
the caller lacks authority. A directory request for a closed login returns
ECANCELED. The kernel creates the directory with the session and checks its
scope again when a member uses a handle, including after a concurrent close.
Close returns EBUSY while an accepted local power transition owns the session.
For operation 11 keep the output resident and writable through return. A copyout
error can follow creation. The same request can recover the binding. Operation
11 returns EACCES for a conflicting existing binding, EOPNOTSUPP when the
production home service is absent and native filesystem errors on I/O or
allocation failure. Operation 17 has the same output and
retry rules as 11. It also returns EACCES for an ineligible installation,
non-pending witness or unprotected database, ESTALE for a substituted
partition or reserved identity, EBUSY for an already bound record, EBADMSG
(-74) for a corrupt witness, ENOENT for a missing database, and EOPNOTSUPP
for an unsupported witness revision or absent production home service.
Operation 18 uses the home and descriptor errors of operation 1.
Operation 19 returns EOPNOTSUPP outside the installed primary-volume
configuration, ENOENT for a missing policy, EACCES for invalid protection,
ESTALE for a different volume, and native I/O or allocation errors when
reading metadata. Operation 20 returns EOPNOTSUPP outside the installed
configuration and EBUSY while an accepted local power action owns the direct
Administrator session. Operation 21 returns ESTALE for a different
generation and ECANCELED for a closed session, missing or exiting sender,
or a sender in a terminating job. It grants no handle and has no output buffer.
Operation 22 returns EACCES for a non-account session, EBUSY while the
account has a direct, pending or live reference, ENOENT if already fenced,
and ENOMEM for fence allocation failure. Operation 23 returns ENOENT
if there is no such fence. Both return ECANCELED for a closed login,
EBADF for a missing or wrong control handle, and EINVAL for invalid fields.
Neither takes a userspace buffer beyond the descriptor.
Operation 24 uses the binding and descriptor errors of operation 18.
It additionally returns EACCES outside installed signed-in use, EBADF
for a wrong control handle, ECANCELED for a closed origin, ENOENT for
a retired UUID, ESTALE for an inconsistent registered ordinal, and ENOMEM
if it cannot fund credential or handle storage.
Operations 25 and 26 check the scope and live sender as in operation 21.
ESTALE also covers a changed hosted terminal binding. ECANCELED covers a
closed terminal, suspended verification, a stopped job, or invalidation
during the check. ENOMEM is not required for the generation snapshot.
EACCES covers non-account sessions and forgetting without a hosted terminal.
EOVERFLOW covers exhausted generation space. Operation 25 can return
EFAULT for invalid output. Its result is a snapshot for later comparison,
with no handle or admission authority. Operations 27 and 28 return EACCES
for a non-account session and ECANCELED for a closed session. Operation 27
also returns EOVERFLOW on generation exhaustion.
Operations 29 and 30 give no process publication or mapping authority.
Witnesses cannot be transferred or passed as startup grants. Close the
handle to release its target reference and snapshot storage. Both operations
can return EBADF for a wrong handle, ECANCELED for a dead sender or closed
scope, EACCES for denied lookup or execute rights or for a caller-mutable
protected path, EOPNOTSUPP for a foreign filesystem without stable kernel
bindings, ENOMEM for snapshot storage exhaustion, or native filesystem
errors. Operation 29 additionally returns EINVAL for invalid descriptors
and relative protected paths, EFAULT for an inaccessible path buffer,
ENOEXEC for a malformed script or ELF and ESTALE for a mismatched scope.
Operation 30 returns ESTALE for a changed or missing path binding,
changed resolved location, changed executable bytes, or changed script
interpreter. Operation 52 returns EACCES for an unauthorized caller, EBADF
for a wrong witness handle, EINVAL for nonzero unused fields, ERANGE for a
short buffer without writing any bytes, EFAULT for inaccessible output, or
ECANCELED if the caller is retiring or the broker's login is inactive.
Descriptor and clobber rules are the same as for the other version 1
operations.

Operations 33 through 35 use the ordinary 96-byte login descriptor in RDI and
return in RAX. Operation 33 can return ENOMEM for endpoint or handle backing
and EACCES for ineligible callers or logins. Operation 34 can return EINVAL
for a malformed selector, EACCES for an unauthorized caller or missing
authority, EBADF for an invalid handle, ESTALE for a stale terminal binding,
and ECANCELED for a login or request that is no longer live. Operation 35
can return EACCES outside bootstrap init, EBADF for a wrong handle and
ENOMEM for backing. The usual
descriptor-copy errors apply. The broker accepts request byte 1 and a reply
endpoint from the same login with SEND and SHUTDOWN. The granted reply
handle authorizes only those operations and conveys no login membership.
The broker replies with one little-endian signed status word. The caller
does not supply its own identity.

Operation 36 uses the same RDI descriptor and RAX result. A full read needs
a writable buffer. At EOF the output is untouched. Writes copy the entire
immutable source before opening the protected allocation. An out-of-range
slot returns ENOSPC. An invalid
selector or size returns EINVAL. Ineligible callers get EACCES, invalid
handles get EBADF, and unreadable descriptors or invalid buffers get EFAULT.
Unexpected storage, inode or file format failures return native errors.
There is no arbitrary path, delete, truncate, or file-handle authority.
The broker owns slot contents and recovery, including how it interprets
zero-filled holes. Each allocation has its own protected file and logical
limit. Selector 4 requires zero in name, name_bytes and home_inode. It
returns 0 after physically funding all 8 MiB of the launch file through
recoverable native ext4 transactions. Existing record bytes are preserved.
ENOSPC means insufficient native space. An error may leave a partially
funded prefix and callers can retry after native recovery. Denial writes
return EAGAIN until reservation succeeds
for the native launch binding in the current boot. A storage error may
leave an uncertain transaction.

Operation 41 initializes the boot ID lazily and returns the same ID for
every broker on that boot. The broker process ID distinguishes broker
incarnations within the boot. The operation returns EOPNOTSUPP if the
hardware random source is unavailable and EIO if it fails. It also returns
EACCES for an ineligible caller, EBADF for an invalid grant, EINVAL for an
invalid descriptor, EFAULT for bad output, and ECANCELED if the caller's
address space is closing. Output is untouched on failure.

Operation 37 reads only the protected primary `/data/state/runas.jsonc` and
returns mount identity, entry identity and boot-local policy generation as
three little-endian u64 words. Writable output ranges need to be resident and
disjoint over the delivered bytes. A policy replacement between query and
read can change the required length. A short buffer returns ERANGE and
leaves both outputs untouched. A missing policy returns ENOENT. Corrupt
storage or an incompatible file layout fails the read. EACCES denotes
missing broker authority, EBADF denotes an invalid handle, EFAULT denotes
an unreadable descriptor or invalid output, and ENOMEM denotes snapshot
allocation failure. Overlapping outputs return EINVAL. Authorization and
binding checks remain necessary when publishing a launch. The snapshot
confers no write authority. Reads and queries return EAGAIN during a policy
update, while a replacement remains uncertain, or if the generation changes
during the snapshot. The active generation must be checked again at publication.

Operation 38 advances the generation and suspends broker admission before
the trusted writer publishes a staged replacement. A confirmed durable rename resumes
admission. An uncertain write keeps it suspended across logouts until a
confirmed replacement or a reboot and native recovery. Only one update can
be in progress. A concurrent begin gets EBUSY, and finishing with a stale
generation gets ESTALE. Query returns EAGAIN while admission is suspended.
Invalid actions or selectors return EINVAL. Generation exhaustion returns
EOVERFLOW before opening an update. The kernel holds no policy lock during
storage I/O. Its final publication check holds the generation through queue
insertion, so begin and launch publication are ordered.

Operation 39 reads the protected account and tag stores and checks the
selected UUID's bound native home. It returns only the UUID and reservation.
An invalid account name returns EINVAL. An absent or retired UUID returns
ENOENT. A disabled ordinary account, ineligible broker or invalid store
authority returns EACCES. Administrator may be reserved with direct sign-in
disabled. An enrollment intent or concurrent tag update returns EAGAIN.
A stale home binding returns ESTALE and malformed stored records return
EBADMSG. An invalid output or unreadable name or descriptor returns EFAULT.
Allocation failure returns ENOMEM. The reservation has no IPC or startup
transfer authority and does not start a process.

Operation 40 brackets the tag writer's affected-principal scan, durable
replacement and live membership publication. It does not hold the session
lock across storage I/O. An in-flight update returns EBUSY on another begin.
A mismatched finish returns ESTALE and generation exhaustion returns
EOVERFLOW. The writer closes the session if it cannot confirm live tags
after a potentially durable change.

Production operation 43 uses version 4 and operation 44 uses version 3.
Both are confined to the packaged `runasd` holding a private executable witness.
The `m37a-broker-tests` kernel
feature enables equivalent qualification operations 31 and 32 for bootstrap
init and the packaged broker. The caller supplies its own private witness and a
descriptor whose version 3 prefix contains size, version, flags,
operation 43 or 31, the executable witness handle, terminal instance, session
verification generation, terminal verification generation, job stop
generation, absolute monotonic deadline in nanoseconds, argument descriptor
pointer and count, environment descriptor pointer and count, and the policy
generation. The argument and environment arrays use the ordinary spawn `Arg` layout and must remain resident
with their contents through return.

For operation 43, set size 128, version 4 and append the nonzero allocated
request sequence at byte 120. The kernel joins it with the audit boot ID and
the broker process ID before publishing the child. Ordinary descendants
inherit the audit identity. For operations 31, 32 and 44, set size 120 and
version 3. All words are little-endian. Call 53 retains no user pointer
and has the native syscall register and memory clobbers.

For ordinary launches, use flags 0. For operation 43 the packaged daemon
uses flag 2 after a fresh password comparison to request a one-shot remount
grant. The kernel rechecks operation 51's caller and executable
restrictions and the normal publication fences. Bootstrap init may set flag 1 to qualify the final
filesystem check. The kernel rewrites the first byte of the witnessed
executable with its existing value after revalidation and before admission.
The source must be a writable native regular file for that test.

The first attempt consumes the witness. Success publishes one native
ELF child and returns a wait handle in the authenticated client's table.
The client and child share the existing job and standard stream bindings.
The child starts in the reserved account's home. The launch
accepts the trusted broker's environment and supplies no startup
grants, console controller or boot-image privileges. The return handle
requires no separate transfer.

The call returns EBUSY for an already consumed witness, ETIMEDOUT at or past
the publication deadline, ECANCELED for an inactive or invalidated login,
terminal, job or client, and ESTALE for a changed executable witness or
console binding, an outdated or suspended policy, or tags, mount topology,
consulted filesystem instances or relative working directory that changed or
are being mutated after executable revalidation began. A script starts its
captured ELF interpreter with `/dev/fd/runas-script` as the script operand.
Call 27 opens the immutable source in that interpreter only. It returns
EROFS for a create, temporary, write or truncate request to the bound path,
and ENOENT when the caller has no such source. Other errors
follow ordinary spawn and witness revalidation, including EACCES outside
bootstrap init and the packaged daemon, EBADF for the wrong witness, EINVAL for a malformed
descriptor, EFAULT for unreadable arguments, and ENOMEM for preparation
failure. An error does not install a wait handle or publish a child.

Operations 44 and 32 use the same descriptor size and version. Set only the size,
version, operation, and witness handle. It returns the committed child
process ID in RAX, even after child exit while the witness remains open.
It returns ENOENT when no child has been committed, including before a
launch attempt and after a failed launch. The scheduler records the ID
after insertion under the queue lock. Querying has no launch side effect.
Errors include EACCES outside bootstrap init and the packaged daemon, EBADF for an invalid witness,
EFAULT for an unreadable descriptor, and EINVAL for nonzero unused fields.

Operations 13 to 15 retain no pointer, stage resources
before publication and perform no filesystem I/O. An explicit unregistered
UUID returns ENOENT. A new ACL check retries if
the held immutable tag snapshot changed during authorization. Already admitted
work may finish. Handle rights still cap every operation.

An endpoint created by a login member has the same scope as the process.
The kernel checks membership on directory and endpoint requests. Scoped
endpoints may be published only in directories with the same scope and
exported only in attachments to endpoints with that scope. Bootstrap init
retains service access so it can remove old bindings after member retirement.
Closure denies new requests. Already admitted operations can unwind before
their processes release their resources.

Init publishes `sign-in-settings` in an installed login's directory or, with
a different handler, in the maintenance directory. A request contains byte 1
for automatic login off, byte 2 followed by an ordinary login name to select
that account, or byte 3 to discard the greeter display override in maintenance.
Attach SEND and SHUTDOWN to a private 8-byte reply endpoint from the same
generation. The reply is an i64 little-endian result, zero on success or a
negative errno. ENOENT means the named account is absent or ineligible. EINVAL
means a malformed owner operation. EACCES means an operation outside the
handler's authority. The installed handler admits the direct machine owner
and effective Administrator using the authenticated sender envelope. Other failures retain the native VFS errno. Endpoint
backpressure is EAGAIN. The operation may persist before a reply is lost, and
these requests can safely be retried. The boot decision is unaffected until
the next boot.

Init publishes `account-management` in the active account directory. One
292-byte sensitive request contains an operation byte, a name length and 32
name bytes, two 1-byte lengths and two 128-byte payloads. Unused bytes are zero.
Operation 1 changes the caller's password using current and new payloads.
Operations 2 and 3 enroll or retire a named account. Enrollment takes the
new password in the second payload. Operations 4, 5 and 6 add, remove or
look up the named tag. Operations 7 and 8 assign or remove its membership
for the username in the first payload. Init trusts the kernel-enforced
session scope. On installed systems the direct machine owner and effective
Administrator can enroll and retire users and edit tags. Attach SEND and
SHUTDOWN to a private scoped reply endpoint of eight
bytes for operations 1–3 or 24 bytes for operations 4–8. The first eight
reply bytes contain the little-endian i64 status. A successful tag reply
appends the 16-byte tag UUID. Frontends keep password bytes in private
buffers, wipe them after use, and submit through the sensitive endpoint.

Installed operations 9 and 10 enable and disable Administrator sign-in.
Operation 12 replaces the delegation policy, operation 15 funds the audit
log, and operation 22 sets the clock. For these operations the directly
signed-in machine owner supplies the current password in the first payload.
Effective Administrator sends an empty first payload. Init verifies the
direct Administrator password or the originating login's password through
its trusted prompt. The comparison is bound to that request. The second
payload holds the new Administrator password for operation 9. Operation 12
also receives a private carrier for the replacement policy. Operation 22
stores the eight little-endian UTC seconds in the name field with length 8.
These operations return the usual eight-byte status reply. ECANCELED can
indicate prompt cancellation or requester retirement. ETIMEDOUT indicates
an expired prompt, and EAGAIN permits a retry after backpressure. Disabling
the currently signed-in direct Administrator can retire it before the reply
arrives.

Account-management read-only operations 20 and 21 resolve one account or
tag UUID, respectively. Use the same 292-byte request. Byte 1 is 16,
bytes 2 through 17 contain the UUID, and the remainder is zero. Attach
SEND and SHUTDOWN to a private 64-byte reply endpoint in the active
session. The signed little-endian word at byte 0 is the returned name
length or a negative errno. The counted name starts at byte 8 and the
rest of the reply is zero. These lookups require an authenticated session
sender and return ENOENT for an unregistered UUID, EINVAL for invalid
input, EACCES for an unauthorized sender, or the protected store's error.
They expose only the requested display label. Account tombstones retain
their original name. Retired tags have numbered labels and cannot be
chosen through the active tag-name lookup (operation 6).


## Call 54: local power and logout (M32a)

RDI is the operation and RSI is its action. RDX is ignored. The call retains the
usual RAX result, register and flags clobbers, and memory clobber. It takes no
descriptor or user pointer.

| Operation | Inputs and result |
| --- | --- |
| 1 request power | RSI is 1 for shutdown or 2 for reboot. An eligible effective principal in the active local graphical login may request either action. A verified sign-in greeter can request either action in its pre-login generation. A native command launched directly in the foreground by the protected recovery shell may request its bound action. Success retires the caller as part of the transition. |
| 2 wait for power | Bootstrap init only, RSI zero. Waits for a queued request and returns zero. |
| 3 serve power | Bootstrap init only, RSI zero. Takes the queued request, revalidates it and runs the transition. Returns zero after delivering the result to the requester. An empty queue returns EAGAIN. A successful transition never returns. |
| 4 log out | Verified compositor in the signed-in session only, RSI zero. Closes that session to new admission and retires its members. |
| 5 request forced power | Same action and authority as operation 1. A volume's checkpoint or device flush returning EIO is reported in the kernel log. Preflight continues with the other volumes and retains their fences through process retirement. Recent writes to a failed volume may be lost. Other errors and firmware requirements follow operation 1. |

The kernel uses the effective principal installed before process publication.
A delegated process uses its effective principal in the origin login.
Acceptance rechecks that authority, process lifetime and session generation.
Administrator's registered UUID and credential epoch are verified against
the protected store and current login when requesting and accepting a transition.
On an installed system a policy-admitted delegated Administrator remains
eligible while direct sign-in is disabled. Direct Administrator and live
media paths require the enabled sign-in state. The broker never holds the session
lock across that I/O. Applications and ordinary commands use the same call.
The verified pre-login greeter still uses its designated launch authority.

When the boot mount selects volume recovery, init starts the protected local
console shell. A direct foreground launch of native `/bin/shutdown` or
`/bin/reboot` from that shell receives authority for its corresponding action
until the process retires. The kernel binds the action to the resolved native
image. Background jobs, interpreters, and other callers have no recovery
grant. It cannot be inherited or transferred. The broker rechecks the
requester's lifetime and cancellation before storage preflight.

A single machine-wide slot bounds pending transitions. Logout and acceptance
take the same per-session lock. If logout wins, the queued request cannot
commit. If acceptance wins, logout returns EBUSY until a failed transition
has released its fences. Storage preflight and process retirement run
outside the per-session lock under the machine action interlock shared with
call 47. See the [native storage and service retirement contract](M26-IMPLEMENTATION.md#native-storage-and-service-retirement).
Preflight fences and flushes writable native volumes in root, data and manual
mount order, including pending mapped data. A preflight failure releases the
fences, returns the error to the requester and keeps the session usable.
Operation 5 bypasses EIO from a volume's storage preflight.

After successful preflight, the kernel retains the fences, closes process
admission and retires userspace services. It then drains mapped pages again
on ext4 volumes whose preflight flush succeeded, to capture stores that raced
the first flush. If that drain fails, the kernel emits emergency framebuffer
and serial diagnostics. An ordinary transition halts, while a forced
transition continues toward firmware. Neither outcome returns an errno to
the retired requester. Virtio-fs host durability follows the M25b contract.

EACCES means the caller or action is ineligible, including a missing or
unverifiable effective Administrator record or a disabled sign-in where enabled
sign-in is required. An unlock greeter receives
EACCES for operations 1 and 5 even while its linked owner session is active. EINVAL
means the operation or action word is invalid. EBUSY means another transition
is queued or in progress, or logout lost to an accepted attempt. ECANCELED
means the request was cancelled, its session closed, or the credential epoch
changed during Administrator validation.
ENOMEM means backing or preflight allocation failed. ENOSPC (-28) means
preflight writeback of a dirty mapped hole needs free ext4 blocks.
E2BIG (-7) means a mapped update exceeds ext4 journal transaction capacity.
Both operations 1 and 5 can return these errors. EIO, EROFS and EOPNOTSUPP
retain the storage or platform meanings above. C exposes the `gultall_local_*`
functions and Rust exposes the corresponding `local_*` functions.

## Call 55: native ACLs

Pass the address of a readable 64-byte descriptor in RDI. RSI and RDX are
ignored. RAX returns a byte count for inspection, zero for an edit, or
negative errno. RCX and R11 are clobbered along with flags and memory.
Eight little-endian u64 fields hold size (64), version (1), flags,
operation, target address or handle, target length, buffer address and byte
count. When flags is 0 or 1 (`ACL_NOFOLLOW`), target and target length name a
counted NUL-free path; flag 1 selects the final symlink itself, and
intermediate symlinks and trailing separators use ordinary pathname rules in
both modes. When flags is 2 (`ACL_HANDLE`), target is an open filesystem handle
and target length must be 0. Combining flags 1 and 2 returns EINVAL (-22).
Operations 1–5 may also set bit 2 (`ACL_TYPED`) in any valid target mode.
Without it, inspection fails with EOVERFLOW (-75) if any policy contains users,
and replacement fails with EOVERFLOW (-75) if the selected policy contains users.
Legacy tag-only patches still preserve unrelated user rules. Supplying a user
rule or a user-rule removal without the flag returns EINVAL.

Operation 1 writes the complete native ACL value into a writable output
buffer. The authenticated inode owner can inspect regardless of its metadata
right, including through an open handle lacking `FS_METADATA`. Other callers
need metadata access (and `FS_METADATA` on the handle in handle mode).
Operations 2, 3 and 4 read one complete policy to replace access, default file
and default directory policy, respectively. Edits preserve the owner and
unselected policies. They require reachable ownership and a writable native
mount; in handle mode no specific handle right is required beyond a valid open
filesystem handle. Operations 3 and 4 require a directory. All requests are
subject to protected namespace rules.

Operation 5 reads a patch for the access policy and applies it atomically
under the same update lock used by replacements on that inode. It uses the
policy encoding below with two exceptions. A mask byte of 255 preserves that
mask, and an entry with both masks zero removes the rule for that typed UUID.
Removing an absent rule succeeds. An empty patch is invalid. Principal keys must
still be non-nil, strictly ordered and unique. Owner UUID and directory
defaults are preserved. Invalid input, allocation failure or insufficient
space for the merged ACL leaves the previous policy intact before transaction
admission. Native ext4 has the usual cancellation and storage completion
semantics for admitted mutations.

Operation 6 (`ACL_TRANSFER_OWNER`) requires `ACL_HANDLE` alone. The input begins
with the expected 16-byte owner UUID followed by 1 to 32 bytes of canonical
account name without a terminator. The enabled ordinary local account is
resolved in the protected account store and pinned against retirement during
the operation. An active inode owner or an active Administrator with file
administration authority for the selected volume may transfer a reachable
inode. The handle identifies the selected inode and requires no particular
byte rights. Ext4 and ramfs use the same update ordering as ACL edits and
reject detached entries or ancestor routes, mount roots, protected namespaces and reserved
home, trash and storage roots. The operation changes the owner UUID only.
The owner mask applies to the new owner on subsequent authorization, the
previous owner is evaluated under the ordinary ACL rules, and children
retain their existing owners and ACLs. Existing home boundaries still apply.
Ext4 persists the change in the native ACL journal transaction.

The native value has version byte 1 (tag-only) or 2 (contains user rules), a directory byte (0 or 1), two reserved
zero bytes, the 16-byte owner UUID and the access policy. Directory values
then carry their default file followed by default directory policy. A policy
consists of owner and world mask bytes, a little-endian u16 rule count and
20 bytes for each rule. A rule contains a 16-byte non-nil UUID, one-byte
allow and deny masks, a principal kind (0 tag, 1 user), and one reserved zero
byte. Rules are strictly ordered first by UUID bytes, then by principal kind.
Version 1 values contain only kind 0. The owner uses the owner mask. For other
callers, matching user and tag denies override matching allowances and the
world mask. An explicit creation policy in call 27 uses the same rule layout. The masks are disjoint and at least one must be nonzero per
rule. Bits 0, 1, 2 and 3 are read, write, execute and metadata. For directories
these mean enumerate, modify entries, search and metadata. Other bits are
reserved. The largest value fits in a 4 KiB native xattr block after its
32-byte header, 28-byte entry and 4-byte terminator.

Keep the descriptor and counted input readable through return. Inspection
writes only the returned number of bytes, and leaves the output unchanged
on error. Keep the corresponding output range resident and writable.
Applications synchronize concurrent buffer or mapping changes. Ordinary
lookup errors also apply, including ENAMETOOLONG (-36) for an overlong
virtio-fs component and ELOOP (-40) for excessive symlink expansion.
[Common filesystem errors](#common-filesystem-errors)

| RAX | Condition |
| --- | --- |
| -2 ENOENT | Empty path, missing component, unknown transfer account, retirement won the reservation race, or the selected entry detached (including by rename or unlink) before edit admission. |
| -5 EIO | Backend I/O or checkpoint failure, or malformed native metadata. |
| -7 E2BIG | The native edit exceeds journal transaction capacity. |
| -9 EBADF | Handle mode selected an absent or non-filesystem handle. |
| -11 EAGAIN | Account provisioning or live account policy publication raced ownership transfer. |
| -12 ENOMEM | Backing or private staging allocation failed. |
| -13 EACCES | Search, protected namespace, metadata inspection (including missing `FS_METADATA` on a non-owner handle) or edit ownership check failed. Transfer also requires an eligible signed-in subject and an enabled recipient account. |
| -14 EFAULT | A descriptor, counted user range, input copy or resident writable output is invalid. |
| -20 ENOTDIR | Resolution requires a directory or a default-policy edit selects a nondirectory. |
| -22 EINVAL | Wrong descriptor size, unknown operation, conflicting `NOFOLLOW` and `HANDLE` flags, nonzero target length in handle mode, embedded NUL in the path, malformed policy or patch, or ownership transfer with an invalid account name or without handle mode. |
| -28 ENOSPC | Edit input or encoded result exceeds the native bound, or the volume lacks space for the edit. |
| -30 EROFS | The mount or media prohibits the edit. |
| -34 ERANGE | Inspection capacity is too small for the complete value. |
| -74 EBADMSG | The protected account metadata used for transfer is corrupt. |
| -75 EOVERFLOW | The counted path, input or output capacity exceeds isize::MAX, a backend counter cannot represent the operation, or legacy ACL inspection or replacement without `ACL_TYPED` encounters existing user rules. |
| -95 EOPNOTSUPP | Unsupported descriptor version or flag, selected backend without native ACL support, unsupported ext4 features, immutable or append-only ext4 edit, or transfer in the standalone kernel qualification profile. |
| -116 ESTALE | Ownership transfer raced a change to the expected owner or the resolved account identity. |
| -125 ECANCELED | Caller termination or cancellation interrupted a syscall, lock or storage step. An ext4 edit already admitted follows native transaction completion rules. |

## Call 56: shared desktop surface backing

All arguments are u64 and all results are in RAX. The machine clobbers
above apply. There is no memory descriptor or pointer output.

| Operation (RDI) | RSI | RDX | Success |
| --- | --- | --- | --- |
| 0, create | Page-aligned nonzero byte length | 0 | A producer handle to new zeroed backing in the caller's active login |
| 1, acquire writer | Producer handle | 0 | Base address of the sole writable, nonexecutable mapping |
| 2, seal | Producer handle | Exact writer base | Immutable grant handle, after revoking the entire writer mapping and retiring its translations |
| 3, map reader | Immutable grant handle | Exact page-aligned backing length | Base address of a read-only, nonexecutable mapping of the grant |

EBADF indicates a missing or wrong-kind handle. EACCES indicates absent
required rights or a caller outside the active grant scope. EINVAL indicates
an invalid operation, length, reserved argument, mapping base, or backing
mismatch. VM construction interrupted by process termination, or handle
reservation during termination in create or seal, can also return EINVAL. ENOMEM indicates unavailable frames, metadata, virtual
placement or handle storage. Writer acquisition returns EBUSY while any
writer or immutable grant survives. Seal may return ECANCELED if the caller
cannot acquire its VM lock due to cancellation. No returning seal error
retires the writer.

Use call 4 with the exact base and length to abandon an unsealed writer or
release a read mapping. The mapping owns a separate lifetime pin from its
handle. End all references and coordinate other threads before release or
seal. Successful seal waits for writable translations on other CPUs and
for kernel copies holding the VM lock. Decrementing the last immutable
grant reference makes the producer eligible to acquire the backing again.
The last backing reference returns all data frames and the associated
commitment. Holding an old immutable handle keeps that revision readable
and the backing ineligible for another writer.

Call 25 can send a sealed grant as an attachment with the single right
SURFACE_READ (1) to an endpoint of the same login. Producer handles cannot
be exported. Sealed grants cannot be published as directory objects or
used as ordinary VM reservations. Call 13 closes handles without unmapping
pixels. Address-space teardown retires all mappings before releasing their
pins.

## Call 57: process termination request (M38a)

RDX selects the identifier in RDI. RDX 0 uses the boot-local PID of an
observed process. RDX 1 uses a process completion handle with WAIT
rights and is available to bootstrap init for service retirement. RSI
must be zero.
There is no descriptor and no copy to or from userspace memory. RAX is zero
for accepted cancellation, or a negative errno. The usual native convention
clobbers RAX, RCX, R11 and flags. SDK wrappers declare the usual memory effects.

For PID requests the caller must have an active authenticated effective account. Ordinary
callers can terminate a process in that same login and effective account.
An active effective Administrator can terminate eligible applications in
other active logins. Critical processes, system infrastructure and
unauthenticated targets are protected. Starting with M38c, the registered
signed-in compositor is eligible while it owns its input domain. Its
retirement closes the login. PID visibility confers no authority.
The kernel pins the exact target before applying its existing termination
mechanism. Success is asynchronous. A successful request does not imply that
the target has retired or that its I/O has been rolled back.

| Error | Condition |
| --- | --- |
| EINVAL (-22) | Identifier zero, nonzero RSI, or an unknown RDX operation. |
| EBADF (-9) | The completion handle is invalid or has the wrong type. |
| EACCES (-13) | The caller lacks an active authenticated account or termination authority, or the target is protected. |
| ESTALE (-116) | The observed PID is absent, or the target was already retiring when the request was admitted. |
| ECANCELED (-125) | The calling continuation was cancelled before requesting termination. |

## Call 58 · Crash history daemon control (M38b)

Only the process launched by bootstrap init with the exclusive
boot-scoped crash consumer grant can use operations 0–5 of call 58. Ordinary launches of the same
binary get EACCES (-13). For these privileged operations authorization
precedes validation or dereferencing any user address. RAX returns the signed
result. The [machine convention](#machine-convention-and-safety) gives the
register, flags, and memory clobbers. All inputs in the table are u64.

| RDI operation | RSI | RDX | Success in RAX |
| --- | --- | --- | --- |
| 0 · Peek | Writable resident event address | 376, 336 or 328 | 0 if the queue is empty or the oldest event is pending, with output untouched. 1 copies the oldest completed event and leaves it queued. |
| 1 · Acknowledge | Event ID returned by peek | 0 | 0 removes the matching head. Call after durable storage succeeds. |
| 2 · Bind boot ID | Proposed nonzero history sequence at most INT64_MAX | 0 | Returns the boot ID. The first proposal fixes it for the remainder of this boot, including daemon restarts. |
| 3 · Read slot | Slot index 0–63 | Writable resident 2048-byte output address | 2048 copies a complete slot. 0 means no slot and leaves output untouched. |
| 4 · Write slot | Slot index 0–63 | Readable 2048-byte input address | 2048 after one slot is committed through the primary ext4 journal. The slot can replace an existing slot or extend the file consecutively. |
| 5 · Count storage failure | 0 | 0 | 0 increments this boot's storage-failure counter. Use once per failed persistence attempt, including a failed format check. |
| 6 · Personal | Exclusive lower event ID (initially 0) | Writable resident 584-byte output address | 1 copies the oldest matching acknowledged event above the cursor. 0 leaves output untouched. |
| 7 · Personal details | Exclusive lower event ID (initially 0) | Writable resident 752-byte output address | Same as operation 6 with the faulting thread’s register snapshot appended. |

Operation 6 returns the unchanged 376-byte event followed by the secondary
module path length at 376, truncation flag at 384 (both u64) and 192
zero-padded path suffix bytes at 392. These are zero when no module
digest is available. The stored module path is a lookup hint only.
Verify the full digest against the same bytes used to resolve the PC.

Operation 7 preserves the 584-byte operation 6 prefix and appends 21
little-endian u64 values in order. These are RAX, RBX, RCX, RDX, RSI,
RDI, RBP, RSP, R8 through R15, RFLAGS, CS, SS, exception error code
and fault address. RIP is the existing instruction field. The error code
is zero for exceptions without a code. Only vector 14 reports a fault
address, which can itself be zero. The extra fields stay in memory and
are absent from the daemon ABI and shared history.

Operations 6 and 7 require an active signed-in session and effective principal
(EACCES otherwise). Both use the same registers and clobbers. The kernel
matches both login ID and effective UUID and never consumes the result.
The last 64 acknowledged signed-in events are retained across the boot,
independent of the persistent log. Older events may be overwritten. Advance
the cursor to the returned ID. Global loss counters in these copies are
zero. EFAULT and ECANCELED follow Peek. No slot or acknowledgement
authority accompanies the read.

The event is little endian. Offsets 0 through 96 contain consecutive u64
fields in this order: event ID, boot ID, monotonic nanoseconds, UTC Unix
seconds, process ID, thread ID, x86 exception vector, instruction address,
reason, dropped notifications, failed storage attempts, path byte count, and
path-truncated flag (0 or 1). Offset 104 contains 32 raw SHA-256 bytes of the
executed ELF snapshot. Offset 136 contains 192 path bytes. A 336-byte peek adds the main ELF load bias as a u64 at offset 328. Subtract this value from a main-image instruction address to recover its link-time address. A 376-byte peek additionally supplies the interpreter or shared library load bias at offset 336 and its 32-byte SHA-256 at offset 344 when the faulting PC lies in that module's executable segment and attribution is available. A zero module digest and zero module bias indicate unavailable secondary attribution. The path and original digest still identify the main ELF. Shorter sizes receive the corresponding unchanged prefix. The counted path is
followed by zero fill and may contain non-UTF-8 bytes. A boot ID of zero means
the daemon has yet to bind an ID. Zero UTC seconds means UTC is unavailable.
Reasons are 1 for an architectural exception, 2 for a demand fault that could
not obtain backing, and 3 for an invalid userspace return. The last two
counters are sampled when peeking. The other fields describe the fault or
the executable snapshot. For a lazily mapped image, fault publication queues
a pending record and admits a snapshot pin to a separate bounded pending-digest
ring (8 waiting jobs and one active job, each holding up to one main and one module snapshot) served by a dedicated
worker. The worker computes the exact snapshot digest asynchronously and
releases its snapshot pin and any ext4 executable write exclusion as soon as
hashing finishes, independently of process reclamation, completion, and daemon
delivery (see [Lazy executable pages](#lazy-executable-pages-m39d)). Because
the worker can finish on either side of process completion, a successful peek
supplies no evidence of victim retirement, and completed retirement does not
guarantee a ready record. Peek preserves FIFO order and returns 0 with output
untouched while the oldest record is pending. Lock contention at fault
publication, unavailable monotonic time, notification queue saturation (64
records), unavailable digest admission for a required main snapshot, or failure
to read the main digest drops or discards the record and increments the dropped
count. If only the module digest read fails, the main record becomes ready with
zero module fields and no increment to the dropped count. If the digest worker
is unavailable or its ring is full and the main digest is already known, the
main record remains deliverable with zero module fields and no dropped-count
increment. The notification queue and publication lock must still admit it.

ECANCELED (-125) means the service is terminating or cannot take the
cancellable VM or filesystem guard. EINVAL (-22) covers an unknown operation,
invalid reserved inputs, size, proposed boot ID or slot index, or a missing
filesystem context. ESTALE (-116) covers acknowledging an unbound boot ID or
a head that is absent or differs from the supplied ID. EFAULT (-14) covers an
invalid user range or an invalid or nonresident destination. Writable ranges
are validated in full before copyout. Write-slot input can fault in demand
backing and returns ENOMEM (-12) on backing exhaustion.

Slot operations also return EBADMSG (-74) for an oversized or misaligned
history or an attempt to extend past the next slot, EIO (-5) for failed storage
or a short transfer, EACCES (-13) for an invalid primary log/file binding,
ACL, single-link constraint or block geometry, and EOPNOTSUPP (-95) on the
kernel qualification build without native persistent storage. Underlying
VFS failures propagate with the numeric mapping of
[the native file interface](#common-filesystem-errors). In particular
a missing log directory returns ENOENT (-2), a read-only volume returns EROFS
(-30) when mutation is required, and lacking journaled allocation returns
ENOSPC (-28). No user pointer is retained. The wrappers take typed buffers
and require exclusive copyout storage and synchronized, readable copy-in
bytes for the duration of the call.


## Call 59 · Local installation plan review (M38c)

RDI selects the operation. RSI and RDX are shown below. RAX holds the
signed result. RCX, R11, flags and memory have the standard syscall
clobbers. Each descriptor is little-endian and starts with three u64 words
at offsets 0, 8 and 16 for byte size, version 1 and flags zero. The kernel
retains private plan and GPT snapshots. User memory is borrowed only
during the call.

| RDI operation | RSI | RDX | Success in RAX |
| --- | --- | --- | --- |
| 0 · Submit | Address of 48-byte plan descriptor | 0 | Positive review ID for the packaged installer in an active signed-in live session. |
| 3 · Confirm | Review ID | 1 | 0 when the submitting installer confirms its pending plan. |
| 5 · Abort | Review ID | 0 | 0 and invalidation of the original caller's attempt, including every acquired lease. |

Submit's trailing words at offsets 24, 32 and 40 are mode (0 install,
1 reinstall retaining data), disk count (1 or 2), and address of a
contiguous array of 48-byte disk descriptors. Each disk descriptor has the
same header. Its last three words are the whole-disk CONTROL handle, the
reviewed Info revision, and the address of the readable 72-byte install
plan used by ioctl 0x412. EFI and root share one disk. The fresh or retained
data volume may share that disk or use a second attachment. The complete
plan includes each target revision, GPT edit and partition role. Retain
requires a current GPT on the data disk and never authorizes format there.

The ordinary native launch of `/bin/bitblast` in the live graphical login
admits the installer when its mapped snapshot came through the read-only
system volume bindings. A copy, script, delegated launch or self-declared
role lacks that authority. Bitblast submits the plan from its review window
before accepting the Install button. Confirm applies to the immutable
snapshot for that exact process and login. The kernel does not consume UI
events. The packaged installer owns presentation and input handling. User
confirmation does not grant disks or bypass the per-open or all-disk
pre-write checks. Session retirement or attachment replacement invalidates
further writes.

All operations return EINVAL (-22) for invalid operation or reserved words.
EACCES (-13) covers a caller without installer authority. Submit also returns
EACCES without a signed-in login or principal, or without CONTROL access
to a target handle. Confirm and Abort return EACCES if the review belongs
to a different process or login.

| Submit error | Condition |
| --- | --- |
| EBADF (-9) | A target handle is absent or has the wrong object kind. |
| EINVAL (-22) | A plan, disk, or install descriptor reports an incorrect byte size, a filesystem handle lacks a whole-disk install open, or the mode, count, targets, edit or roles are invalid. |
| EOPNOTSUPP (-95) | A descriptor version or flag bit is unsupported, the requested GPT edit mode or disk sector geometry is unsupported for the current media, a GPT initialization or edit requires a new GUID on a CPU without RDRAND, or a fresh root or data role has an unsupported sector size or 4 KiB block count exceeding the ext4 formatter's u32 range (see [storage GUID generation and format capacity](#native-block-device-ioctls-37-m29d)). |
| EBUSY (-16) | Another review is live, a target is reserved, or a target is in use, including mounted media and boot disks. |
| ESTALE (-116) | A reviewed revision differs from the current disk revision, or the on-media GPT differs from the published layout during capture. |
| ECANCELED (-125) | The caller is terminating, the login retires during capture, or a required wait or device request is canceled. |
| EFAULT (-14) | A descriptor, disk array, or GPT table cannot be read from user memory. |
| ENOMEM (-12) | Snapshot allocation, user-memory access or GPT preparation exhausts memory. |
| EIO (-5) | Capture cannot verify the device, complete a device read, obtain the review clock, or generate a collision-free GPT GUID (hardware RDRAND retries exhausted or generated identifier collision; see [storage GUID generation](#native-block-device-ioctls-37-m29d)). |
| ENOSPC (-28) | A proposed filesystem role is too small for the formatter. |
| EOVERFLOW (-75) | A review ID or storage arithmetic exceeds its representable range. |

Confirm and Abort report ESTALE (-116) if the ID no longer names the review,
and ECANCELED (-125) if the owned review expired before confirmation, its
process or login has retired, or waiting for the review gate is canceled.
Confirm also returns ESTALE for an ID that no longer names a pending
decision, including repeated confirmation. The installation ioctls report
their own [reservation errors](#native-block-device-ioctls-37-m29d).

## Call 62: file and directory quarantine (M39f)

`RDI` holds the user address of a readable 48-byte version-1
`gultall_fs_quarantine_desc` (`size = 48`, `version = 1`, `flags`,
`operation`, `target`, `target_bytes`). `RSI`, `RDX`, `R10`, `R8`, and `R9` are
ignored. The standard syscall clobbers apply.

Operations are `1` (`QUARANTINE_QUERY`), `2` (`QUARANTINE_SET`), and `3`
(`QUARANTINE_CLEAR`). Flags are `0` (follow a final symlink), `1`
(`QUARANTINE_NOFOLLOW`, select the final symlink itself), or `2`
(`QUARANTINE_HANDLE`, operate on an open filesystem handle in `target` with
`target_bytes = 0`). Combining `QUARANTINE_NOFOLLOW` and `QUARANTINE_HANDLE`
returns `EINVAL` (-22).

Query requires metadata inspection authority on the selected inode (and
`FS_METADATA` on the handle in handle mode) and returns `0` if unmarked, `1` if
marked, or negative errno. Set and clear enforce the same inode security-metadata
mutation authority as call 55 (owner, effective file administrator, or kernel,
plus protected-namespace and home-owner checks). Repeated authorized sets and
clears succeed.

Only ext4 filesystems support persistent quarantine marks. Non-ext4 backends
(including ramfs, virtio-fs, devices, and reports) return `EOPNOTSUPP` (-95)
for query, set, and clear. Read-only ext4 volumes support query and return
`EROFS` (-30) for set and clear.

**Ext4 representation.** The mark is stored as the ext4 extended attribute
`security.quarantine` (`e_name_index = 6`, `e_name = "quarantine"`, zero-length
value written with `e_value_size = 0`, `e_value_offs = 0`; empty attributes
with any `e_value_offs` are accepted on read). When combined with
`trusted.gultall.acl`, both attributes are stored inline in the inode if they
fit, or together in the inode's single exclusive external xattr block
(`h_refcount = 1`, `h_blocks = 1`, with standard ext4 per-entry `e_hash`,
combined `h_hash`, and `h_checksum`). If a maximum-size ACL occupies the full
external xattr block, `security.quarantine` is stored inline. Editing an ACL
preserves `security.quarantine`, and toggling `security.quarantine` preserves
any native ACL. Hard links and same-filesystem renames preserve the mark.
Unlink, orphan recovery, and offline `fsck` validate and account for both
inline and external xattr storage.

**Launch acceptance and creation.** Kernel executable loading checks
`security.quarantine` on the opened ext4 inode under the volume's read
checkpoint during both eager staging and M39d snapshot acquisition, returning
`EACCES` (-13) when marked. Mark mutations execute under the volume's write
checkpoint, ordering any completed set before subsequent launch acceptance. A
launch already accepted continues to run, including later M39d page faults on
its executable snapshot. In shebang dispatch, the kernel retains both the
opened script and the opened interpreter and checks their quarantine
eligibility together at one common launch acceptance point (holding both ext4
read checkpoints simultaneously in a deadlock-free order when they reside on
different volumes), while preserving the interpreter's subsequent pathname
reopen of the script. Reading a marked file as data and browsing a marked
directory remain permitted.

Call 27 (`fs_open`) additionally accepts `FS_QUARANTINE` (`256`) when combined
with `FS_CREATE` (and not `FS_NOFOLLOW`, `FS_TEMPORARY`, `FS_REGULAR`, or
`FS_PROTECTED_SERVICE`) to atomically create a new ext4 regular file or
directory with `security.quarantine` set in the creation transaction. Non-ext4
parents return `EOPNOTSUPP` (-95) and read-only ext4 parents return `EROFS`
(-30) before publishing a name.

| RAX | Condition |
| --- | --- |
| 0 | Unmarked (query) or mark updated / already in requested state (set, clear). |
| 1 | Marked (query). |
| -2 ENOENT | Empty path, missing component (including an absent >255-byte component on native directory backends such as ext4 and ramfs, where lookup searches the visible directory index), or entry detached before mutation admission. |
| -5 EIO | Backend I/O or checkpoint failure, or malformed native xattr metadata. |
| -7 E2BIG | The native edit exceeds journal transaction capacity. |
| -9 EBADF | Handle mode with a missing or non-filesystem handle. |
| -12 ENOMEM | Backing or private staging allocation failed. |
| -13 EACCES | Search, handle right (`FS_METADATA` for handle query), metadata inspection, protected namespace, home-owner, or edit ownership check failed. |
| -14 EFAULT | Descriptor or counted path could not be read from user memory. |
| -20 ENOTDIR | Path resolution required a directory. |
| -22 EINVAL | Wrong descriptor size, unknown operation, invalid flag combination, nonzero `target_bytes` in handle mode, or embedded NUL in path. |
| -28 ENOSPC | The ext4 volume lacks space to allocate an external xattr block. |
| -30 EROFS | The ext4 mount or media prohibits mutation. |
| -36 ENAMETOOLONG | An overlong (>255-byte) component in virtio-fs path lookup, or `ENAMETOOLONG` reported by the virtio-fs daemon (see [Common filesystem errors](#common-filesystem-errors)). |
| -40 ELOOP | Excessive symlink expansion during path lookup. |
| -75 EOVERFLOW | Counted path exceeds `isize::MAX` or a backend counter overflowed. |
| -95 EOPNOTSUPP | Unsupported descriptor version or flag, non-ext4 backend, foreign inline xattrs, or immutable/append-only ext4 inode. |
| -125 ECANCELED | Caller termination or cancellation interrupted the call. |

## Folder-action filesystem and spawn extensions (M39g)

These layouts use consecutive little-endian u64 words. The existing raw C and
Rust call wrappers keep the descriptor pointer in RDI and return a signed
result in RAX with the normal syscall clobbers. Keep all counted input ranges
live and readable through return. Keep output ranges resident, writable and
disjoint from the descriptor. Synchronize concurrent buffer edits and mapping
changes. Existing descriptor versions retain their contracts.

**Call 27, version 4** takes 56 bytes. The first six words have the Call 27 v1
layout, with `size=56`, `version=4`, and `flags=FS_REGULAR | FS_NOFOLLOW`.
The seventh word is an open filesystem directory handle with FS_METADATA.
The pathname is a single counted basename. Rights may contain FS_READ and
FS_METADATA, or be zero. The kernel retains the handle's exact directory,
authorizes traversal under the current caller, and resolves the child within
it. An empty counted path, a stale directory binding, or a missing file
returns ENOENT (-2). A symlink, a disallowed nonempty name (`.`, `..`, or a
name containing `/` or NUL), or another nonregular non-directory result fails
with EINVAL (-22); a directory child returns EISDIR (-21). A nondirectory
handle returns ENOTDIR (-20), and a bad handle, insufficient rights, or lookup
or I/O error propagates. Success returns an open handle to the selected inode.
No create, truncate, or append is performed.

**Call 36, version 2** takes `size=48, version=2, flags=0, buffer, capacity,
directory`. It writes the counted absolute name of the exact opened
directory, without a NUL, and returns the byte count. A wrong descriptor size
returns EINVAL (-22) and nonzero flags return EOPNOTSUPP (-95). The directory
handle must carry FS_METADATA and still admit current caller traversal and
metadata. A detached or covered binding returns ENOENT. An undersized output
returns ERANGE and can be retried with a larger buffer. Host-backed bindings
follow the same validation rules as getcwd. Closing the handle in another
thread after lookup does not affect an in-flight call.

**Call 50, version 1, STORAGE_MEDIA (2)** reuses the 56-byte storage descriptor.
Mount path and capacity must be zero (nonzero values return EINVAL, as does
combining `STORAGE_MOUNT | STORAGE_MEDIA` = 3; unknown flag bits return
EOPNOTSUPP). Result addresses one resident, writable u64 validated before copy
so failure (including EFAULT) leaves the caller's bytes unchanged. Success
returns zero and writes `0` (unknown), `1` (fixed), or `2` (removable) for the
opened object's backing mount. Native virtio-blk and NVMe storage are fixed,
native USB storage is removable, and virtual filesystems without a block-device
classification are unknown. The same metadata authority as other storage modes
applies. No space accounting or disk-name lookup occurs.

**Call 38, version 7** takes 96 bytes. The first eleven words match the v2
environment descriptor, with `size=96`, `version=7`, and `flags=0`.
The final word is a retained open directory handle with FS_METADATA. The
child inherits login membership, the current job and standard streams, and
receives that location as its initial working directory. Absolute commands
follow ordinary VFS resolution.
Relative commands must be a single regular, non-symlink child. The directory
must admit traversal by the caller. The opened executable, its shebang
script where applicable, and the directory are checked at one ordered
quarantine acceptance point. A present mark returns EACCES and publishes no
child. Backends without quarantine are eligible, while I/O or metadata
errors on supporting backends propagate. Mark changes that complete after
acceptance leave an admitted executable lease usable. Descriptor v7 uses
the v2 startup, grant, environment, and errno conventions, including its
version-3 startup record and dynamic argument storage. It does not add job
or stream selectors, change ordinary permissions, or add an argv cap.

## Call 63 — tcb_set

Pass the current thread's new x86-64 FS base in RDI. A base of zero
clears it. Other values must be in `[4096, 0x600000000000)`. RAX
returns zero or EINVAL (-22). An invalid input leaves the old base in
place. The kernel does not dereference the address or pin its mapping.
The caller must keep the runtime's FS-relative storage valid while it
is in use. This call has the standard RCX/R11, flags and memory
clobbers and also updates IA32_FS_BASE on successful return.

New processes and native threads start with zero FS base and do not
inherit it. The scheduler preserves the base across preemption,
blocking and migration, including interruptions of kernel
continuations. Native kernel code has no FS-relative TLS. Userspace
FSGSBASE instructions are disabled.

## Call 31 v5 — advisory POSIX permissions

The 40-byte stat descriptor uses `version=5` and `flags=0`. The output is
96 bytes. The first 64 bytes match the v3 layout, followed by one u64
permission word at offset 64 and three u64 nanosecond components at offsets
72, 80 and 88 for creation, modification and access. A missing timestamp
has zero nanoseconds. Bits 8–6 and 2–0 of the permission word project owner and world
read, write and execute permissions to Unix mode order. The other bits are
zero. Backends without native ACLs return zero in this word. The projection
requires metadata authority and does not encode tags or grant rights.
ACL and inode metadata are independently sampled on the same pinned inode.
Versions 1, 2, 3 and 5 also accept a captured regular-file `HOSTED_STREAM`
handle when that handle carries `FS_METADATA` (`EOPNOTSUPP` for pipe or
console bindings, checked before `FS_METADATA`; `EACCES` when a regular-file
binding lacks `FS_METADATA`).
An error leaves the result untouched. Other fields, errors, lifetime and
clobbers match v3. The result types are `gultall_fs_metadata_v5` in C and
`FsMetadataV5` in Rust. Use the existing stat wrappers.

## Call 36 v3 — resolved absolute path

**Call 36, version 3** takes `size=56, version=3, flags=0, buffer, capacity,
path, path_bytes`. It snapshots the counted path and uses normal VFS
resolution from the caller's current directory, including final symlinks.
It requires metadata access on the resolved object and returns the byte
count of its visible absolute name in RAX, without a terminator. This uses
the same pathname writer as version 2. A short buffer returns ERANGE.
Missing, detached or covered locations return ENOENT, pathname loops
return ELOOP, and other lookup and copy errors propagate. An error leaves
the output unchanged. Keep path and descriptor readable and keep the
output resident, writable and exclusive until return. Registers and
clobbers match version 2. C provides `gultall_fs_resolve_path` and Rust
provides `fs_resolve_path`.

## Call 64 — nanosleep

Pass an unsigned relative duration in nanoseconds in RDI. RSI and RDX are
ignored. Return is zero after the monotonic deadline, zero immediately for
a zero duration, or negative errno in RAX. Uses standard RCX/R11, flags
and memory clobbers. The call reads and writes no caller buffers.

EOVERFLOW (-75) means the absolute deadline exceeds `u64::MAX`.
ECANCELED (-125) means retirement has cancelled the continuation. Expiry can be
delivered late due to clock granularity, scheduling, or job suspension.
The call does not expose POSIX signal or remaining-time output.

## Call 65 — private futexes

RDI points to a readable 48-byte v1 descriptor. Its six consecutive u64
fields are `size=48, version=1, operation, address, value, deadline`. RSI
and RDX are ignored. RAX returns a result or negative errno with the standard
RCX/R11, flags and memory clobbers. No caller memory is written.

Operation 0 waits on a naturally aligned resident, readable u32 if its
atomic value equals the low 32 bits of `value`. `deadline` is an absolute
monotonic nanosecond deadline, or `UINT64_MAX` for no deadline. The compare
and registration are atomic against wake. A selected or spurious wake
returns zero. A caller must recheck its condition with an atomic load after
return. Operation 1 selects and wakes up to `value` waiters on the same
address in the same process and returns the number selected. `deadline`
must be zero. Wake checks the user address range without reading the word.

EINVAL (-22) covers a wrong size, version or operation, unaligned address,
nonzero high bits of `value`, or nonzero wake deadline. EFAULT (-14) covers
an invalid descriptor, word range or wait mapping. ENOMEM (-12) can arise
while populating a lazily mapped executable page for the descriptor or
word. EAGAIN (-11) means the wait comparison failed. ETIMEDOUT (-110)
means the deadline expired before wake selection. ECANCELED (-125) means
the process or thread is retiring.

The futex key is the virtual address within the calling process. Keep
the word mapped and its storage live until all waits finish. Use atomic
accesses and publish the condition before waking. Aliases or separate
processes do not share a queue. C provides `gultall_futex_wait` and
`gultall_futex_wake`. Rust provides `futex_wait` and `futex_wake`.

## Call 66 — set file times

RDI points to an 80-byte readable descriptor. Its ten consecutive eight-byte
fields are `size=80, version=1, flags, base_handle, path, path_bytes,
atime_seconds, atime_ns, mtime_seconds, mtime_ns`. Seconds are signed Unix
UTC seconds. Explicit timestamps reject `INT64_MIN` (`-9223372036854775808`),
which is reserved for absent timestamps in `fs_stat`, with `EINVAL`. Each
unsigned nanosecond field is 0–999,999,999, `UINT64_MAX`
for the current wall clock, or `UINT64_MAX-1` to omit that field. Special
values require zero seconds. Both NOW fields use the same whole-second UTC
sample. The call writes no user memory and returns zero or negative errno in
RAX. RSI and RDX are ignored. Clobbers are the usual RCX/R11, flags and memory.

For flags 0 or 1, resolve the counted path from cwd (`base_handle=0`) or
from an open native directory with metadata rights. An absolute path ignores
the base handle. Flag 1 selects the final symlink itself. With flags 2,
`base_handle` is an open filesystem object or a captured regular-file
`HOSTED_STREAM` handle carrying `FS_METADATA` (`EOPNOTSUPP` for pipe or
console bindings, checked before `FS_METADATA`; `EACCES` when a filesystem
handle or regular-file binding lacks `FS_METADATA`), and both
path fields must be zero. The kernel pins the selected object during the
operation. Coordinate concurrent accesses to the descriptor and pathname.

Reachable ownership or existing administrative authority permits explicit
updates on native filesystems. A caller with native write permission can
set both times to NOW. Protected namespace rules apply in either case.
Two OMIT fields resolve the target without changing it. Ext4 journals
both updates in one inode transaction and refreshes change time using the
current clock when available. An inode without extended timestamp fields
stores whole seconds. The timestamp pair on ramfs changes under one inode
lock. Virtio-fs sends the selected fields in one SETATTR operation under
the existing host transport and permission rules.

EINVAL denotes malformed fields, reserved `INT64_MIN` explicit seconds, or
out-of-range nanoseconds, and
EOPNOTSUPP an unsupported version, flag mask, object or inode feature.
EBADF and EACCES cover invalid handles and missing native authority.
ENODATA means clock time is unavailable for NOW, EOVERFLOW that a requested
time cannot be represented, and EROFS a read-only destination. The ordinary
path, copy, allocation, cancellation and storage errors also apply. Journal
admission follows ordinary ext4 failure and cancellation semantics.
C provides `gultall_fs_set_times` and Rust provides `fs_set_times`.

## Hosted open descriptions and spawn (M41b)

**Call 27.** Flag 512 (`FS_HOSTED_CURSOR`) on a v1 regular file or directory
open creates a shared sequential cursor initially zero. It combines with
CREATE, CREATE_OR_OPEN, DIRECTORY or REGULAR under their existing rules.
Writable v1 regular files may also request SYNC. CONTROL, devices and other
flags are excluded. A v3 regular-file open permits flag 512 with its required
exclusive CREATE and explicit ACL. Its cursor starts at zero. Creation
continues to publish the name, creation policy and handle atomically.
A v6 descriptor is 56 bytes, requires flag 512, and
rejects SYNC. Its seventh word is zero for cwd or an opted-in directory handle.
Relative paths use that retained directory and require current traversal. Absolute
paths ignore the handle. The native v1 and v4 pathname rules are otherwise
unchanged. C uses `gultall_fs_open_hosted_desc` for v6 and Rust reuses the
layout of `FsOpenChildDesc` with `version=6`.

**Calls 29 and 30.** Flag 4 (`FS_IO_CURSOR`) on the v1 I/O descriptor uses
the shared cursor. The offset word must be zero. Success advances the cursor
by the delivered prefix under the open's sleeping lock. A request extending
past `INT64_MAX` returns EOVERFLOW. A captured stream handle also accepts
flag 4. It uses its captured direction and binding. Console input through
this hosted byte API returns EOPNOTSUPP. Flags 1 and 2 on call 29 remain
separate symlink operations. Combined flags return EOPNOTSUPP.

**Call 32 v3.** The 64-byte enumeration descriptor and 40-byte result have
the v2 layout, with `version=3`, `flags=0` and `cookie=0` on input. The
directory must have a shared cursor and enumeration rights. The selected
entry and its next cookie use the existing output layout. Only a delivered
entry advances the shared cursor. An unqualified description returns
EOPNOTSUPP. The previous versions retain their explicit cookie behavior.

**Call 38 v8.** The 168-byte descriptor keeps the first 152 bytes of v4.
Flags, the ordinary grant vector and its count, and words at offsets 96
through 120 must be zero. The word at offset 88 may specify a retained hosted
cwd with current native traversal authority. Zero snapshots the caller's
cwd in the ordinary way. The three explicit native standard bindings are
at offsets 128, 136 and 144. A zero binding leaves that direction unavailable.
Their file cursors are shared if the source used `FS_HOSTED_CURSOR`.

Offsets 152 and 160 hold a readable array address and count. Each entry
consists of two u64 words, `fd, parent_handle`. Descriptor numbers must be
strictly increasing and fit signed 32-bit positive range including zero.
Each entry can select an opt-in regular file or directory, a pipe end, or a
captured standard binding. The child receives a new handle with the selected
source handle's rights. Multiple entries can share an open description.
Only selected capabilities cross the boundary. No POSIX descriptor number is
interpreted as a native capability or grants rights on its own. Neither the
parent's table nor its cwd is modified by the kernel. Version 8 returns the
ordinary wait handle, and keeps the child's v4 native startup record. All
vector backing, child-local capabilities, and standard bindings are prepared
before child publication. Invalid descriptors, unrecognized source types,
bad handles, permission failures, and allocation failures return EINVAL,
EOPNOTSUPP, EBADF, EACCES or ENOMEM respectively. Existing path, executable,
copy and cancellation errors still apply. C provides `gultall_spawn_hosted_desc`
and `gultall_spawn_fd`. Rust provides `SpawnHostedDesc` and `SpawnFd`.

**Call 67.** RDI is an operation. RSI and RDX contain the operands below.
The call returns a nonnegative result or negative errno in RAX, with
standard RCX/R11, flags and memory clobbers.

| Operation | Operands and result |
| --- | --- |
| 0 Capture | RSI is native stdin, stdout or stderr (0–2). RDX is zero. Returns an owned handle that pins the current binding and its direction, plus `FS_METADATA` when the underlying regular-file binding carried `FS_METADATA`. An unavailable stream returns EBADF. Close with call 13. |
| 1 Seek | RSI is a shared-cursor or captured binding handle. RDX points to four readable words `size=32, version=1, signed_displacement, whence`. Returns the position. Whence 0, 1 and 2 mean start, current and end. End requires `FS_METADATA` on both direct shared-cursor handles and captured regular-file handles (`EACCES` when absent). For directory cookies, use absolute nonnegative positions or query with current plus zero. Pipe and console handles return ESPIPE. |
| 2 Startup | RSI is a resident writable record array and RDX its record capacity. A null pointer and zero capacity queries count. A result gives the immutable launch record count, or ENODATA on a legacy launch. Each 32-byte record is four u64 words `fd, child_handle, kind, rights`. Kinds are 1 regular, 2 directory, 15 read pipe, 16 write pipe, and 22 captured binding. A short array returns ERANGE. Records describe startup even if the corresponding handle is later closed. |
| 3 Binding kind | RSI is a captured handle and RDX zero. Returns 1 regular file, 2 pipe, or 3 console. |
| 4 Release standard | Both operands zero. Drops the caller's legacy standard bindings and disables implicit console fallback. Already captured handles and in-flight operations retain their own references. |
| 5 Console input | RSI is a captured console input binding with filesystem READ rights and RDX is zero. Returns an owned console endpoint with console READ rights only. Read native seat records with Call 29 and take a seat snapshot with Call 37 request 0x201. Both recheck the original input lease. The endpoint carries READ only. Close it with Call 13. EACCES for insufficient input rights, ENOTTY for a readable captured file or pipe, EBADF for an invalid or wrong-kind handle, EINVAL for a nonzero RDX, ENOMEM for backing allocation, and ECANCELED if the caller is retiring. |

Keep input descriptors stable and output memory exclusively writable during
the call. Additional errors include EINVAL for malformed descriptors or a
seek before zero, EOVERFLOW for an unrepresentable position, EFAULT for bad
input or output storage, EBADF for invalid handles, ENOMEM for capture backing,
and cancellation or native storage errors during seek. The C and Rust
`hosted_capture_stream`, `hosted_seek`, `hosted_startup_fds`,
`hosted_stream_kind`, `hosted_release_standard`, and `hosted_console_input` implement
these operations. The C names carry the `gultall_` prefix.

### M42b performance profile transport

Diagnostic call `0x16c` is present in an `m42b-profile` build. Normal
installed kernels return ENOSYS (-38). RDI points to a readable,
immutable buffer for the duration of the call, RSI is its byte count
from 1 to 128 and RDX is ignored. The common x86-64 syscall clobbers
apply. No pointer or handle is retained. C uses
`gultall_performance_trace` and Rust uses `performance_trace`.

The buffer contains `M42B USER <event> <start_ns> <end_ns>\n` in ASCII,
where the event is a fixed profiling label and both timestamps are
unsigned decimal values in the guest monotonic clock domain. The kernel
adds the process ID, sequence number, cumulative block-park time in
nanoseconds and scheduler CPU sample count before publishing to the
bounded `/dev/klog` ring. Readers should check sequence gaps and snapshot
completeness. These entries carry user-supplied timestamp values.
Successful publication returns zero. Returns EACCES (-13) outside the
instrumented process names, EINVAL (-22) for an invalid size or record,
EFAULT (-14) for inaccessible input, or ENOMEM (-12) if copying input
exhausts its backing.
