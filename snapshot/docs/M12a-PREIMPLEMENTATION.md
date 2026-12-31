# M12a focused review: init, spawn and startup grants

Status: implementation explicitly approved by the founder on 2026-11-13.
The approved proposal below governs implementation; milestone acceptance is not
claimed.
The founder requested string arguments, init supervision/fatality, per-service
configuration, and the publication/event-loop/startup/wait/grant refinements below.
Earlier amendment requests did not authorize implementation. The subsequent
explicit approval authorizes this milestone on this local branch.
milestones/ requires a focused review of startup ownership, spawn, handle grants
and rollback. The founder approved the new public ABI and service policy below
as the implementation contracts. This is a bounded review, not a proposal
for a general service manager or a new process architecture.

Local branch: `milestone_12a_dev`. Accepted base:
`986e15eb01eb1b24618f4cbb11db22c1113ae1aa` (M11c). Fetched origin/master,
local master and the peeled annotated milestone_11c tag agree. The starting tree
was clean. No branch or tag is to be published by the implementer.

## Startup ownership and normal behavior

The kernel initializes CPUs, memory, scheduler/reaper, VFS, image seed files,
devices and initial object directories, then loads only `/bin/init` as its
normal initial userspace program through the existing VFS ELF loader. Device
activation remains kernel work; choosing and launching programs becomes init
work. Internal test workloads remain available only in qualification images.

Seed an ordinary `/etc/init` directory containing one readable JSONC file per
service, from repository configuration files using the same ramfs packaging
approach as executable seeds. Init enumerates the directory through existing
filesystem calls and considers regular files with the case-sensitive `.jsonc`
suffix and a nonempty basename. Ignore other entries and do not recurse into
subdirectories. Each matching file describes exactly one service; there is no
aggregate init configuration file or `programs` array.

The filename without its final `.jsonc` suffix is the service name:
`/etc/init/keyboard.jsonc` defines `keyboard`. Service identity is independent of
executable pathname; multiple named services may run the same binary with the
same or different arguments, grants and supervision policies. No separate `name`
field overrides the filename. Diagnostics identify both service name and path,
escaping nonprinting filename bytes rather than treating them as console control
characters. The name remains stable across respawns; each spawned instance has
its own process identity.

Collect candidate filenames, sort them by unsigned filename-byte order, then
read, parse and validate them independently in that order to build the runtime
job list. An unreadable, disappeared, malformed or schema-invalid service file
prints a specific error and is skipped; continue scanning the remaining files.
Release partial parser/job storage on every failed file. Complete this scan
before launching valid jobs. A failure to open/enumerate the configuration
directory or allocate the overall job list is a fatal startup error, since init
cannot construct its intended service set. Do not substitute kernel-selected
services. An empty directory or all-invalid/all-ignored files leads to the
existing fatal no-monitored-process condition after scanning, not an immediate
abort at the first parse error.

Linearize initial launch attempts in sorted service-name order. This is launch
ordering only: do not wait for a service to become ready or exit before starting
the next, and do not infer dependencies from names or shared binaries. The
single-threaded event loop below defines when exits affect subsequent launches.
No configuration reload, dependency graph or cross-file atomic snapshot is added:
startup performs one
directory scan and retains successfully parsed jobs, including their arguments
and grants, for supervision and respawn. Later file changes are not reread until
the next boot; executable contents are still acquired afresh on each spawn.

Init remains alive to supervise configured children and perform scheduled
restarts. A failure of init itself, including any process exit with any status or
a userspace crash, is a fatal kernel error.

The kernel marks the bootstrap init process as critical before its first runnable
publication. This property belongs to that process identity, not its executable
pathname, PID value or an inheritable handle. Ordinary spawn cannot create a
critical process. Failure to load or launch bootstrap init is also fatal. A
process-fatal exception, OOM termination, explicit process_exit, or exit of its
last thread must reach the kernel fatal diagnostic path; orderly status zero
does not exempt init. A nonfatal worker-thread exit in a still-running init does
not end its process. The diagnostic identifies init and its terminal cause and
preserves serial/framebuffer failure reporting; there is no kernel restart of init.

Proposed per-service schema (unknown members, duplicate members, nonintegral or
out-of-range numbers, invalid escapes and malformed comments are errors).
For `/etc/init/keyboard.jsonc`:

```jsonc
{
  "version": 1,
  "path": "/bin/keyboard",
  "args": ["keyboard"],
  "wait": "fatal",
  "grants": []
}
```

For `/etc/init/ipc_coordinator.jsonc`:

```jsonc
{
  "version": 1,
  "path": "/bin/ipc_coordinator",
  "args": ["ipc_coordinator"],
  "wait": "fatal_nonzero",
  // Names designate init's explicitly received directory authority.
  "grants": [
    {"name": "system", "rights": 3},
    {"name": "session", "rights": 3}
  ]
}
```

Package `filesystem.jsonc`, `filesystem_rust.jsonc`, `ipc_worker1.jsonc` and
`ipc_worker2.jsonc` as separate services to preserve the other normal workloads.
The two worker services both use `/bin/ipc_worker`, with args
`["ipc_worker", "--worker", "1"]` and `["ipc_worker", "--worker", "2"]`,
respectively, `fatal_nonzero` policies, and system/session grant rights 1.
The filesystem services use their corresponding binaries and argv[0], with
`fatal_nonzero` and no grants.

Each entry requires an explicit `wait` policy:

| Policy | Launch and exit behavior |
| --- | --- |
| `ignore` | Skip this configured entry; do not launch a process. |
| `once` | Launch once. Observe completion for resource cleanup and monitor accounting, but take no action based on its status or crash. |
| `fatal` | Launch once. Any exit, including status zero, or crash is fatal. |
| `fatal_nonzero` | Launch once. Normal status zero is permitted; a nonzero status or crash is fatal. |
| `respawn` | Launch again after every exit or crash, optionally after `restart_delay_ms`. |

Here `ignore` means a disabled entry; `once` is the launch-and-let-it-run policy.
For example, `"wait": "respawn", "restart_delay_ms": 1000` schedules a new
instance no earlier than one second after init observes the previous instance's
completion. The optional delay is an unsigned u64 number of milliseconds,
defaults to 1000, and must be at least 100; it is valid only with `respawn`.
This minimum is a deliberate restart-throttling policy, including successful
status-zero exits, not a capacity limit. Reject a smaller value or conversion/
deadline overflow. Each replacement uses
the configured path, argument strings and grants from init's retained authority,
loads the then-current executable through VFS, and receives fresh process-local
handles. A previous instance must finish before its replacement is launched.
Respawn never overlaps instances of one configured entry.

An initial or replacement spawn failure is not a child exit: init reports the
entry and errno, then treats startup/supervision failure as fatal. This avoids
silently losing a configured service or spinning on an unsuccessful spawn.
The `ignore` entry is still schema-validated but performs no executable lookup.

### Deterministic supervision loop

Init uses one supervision thread. Its job states are NOT_STARTED, RUNNING,
RESTART_PENDING(deadline), FINISHED and IGNORED. After scanning configuration,
each iteration performs these steps:

1. Poll every RUNNING completion in sorted service-name order with a finite
   deadline of zero. A successful result is an observed terminal event. Apply
   that job's policy immediately: FINISHED, a restart deadline computed from
   monotonic time sampled at observation, or fatal diagnosis and init exit.
   Close the handled completion handle. A poll timeout leaves the job RUNNING;
   other wait errors are supervision failures and fatal. Each pass visits each
   currently RUNNING job once; it is not an atomic snapshot of all processes.
2. If no fatal event was observed, issue at most one spawn attempt: first the
   next NOT_STARTED nonignored service in sorted order, otherwise a due restart
   with the earliest deadline (service-name order breaks ties). A successful
   spawn replaces that job's completion handle and marks it RUNNING. A failed
   spawn is fatal as specified above. Return to step 1 after this one attempt.
3. If no launch is immediately due, and there are RUNNING jobs or pending
   restarts, wait on all RUNNING completions, ordered by service name, with the
   earliest restart deadline or an indefinite wait if none is pending. Completion
   and timeout merely return control to step 1: discard the wait-any result as a
   wake hint and perform the ordered polls before acting on a restart. Waiting
   observes rather than consumes completion, so this cannot lose an event.
4. With no NOT_STARTED jobs, no RUNNING jobs and no pending restarts, diagnose
   exhaustion and exit init, triggering the kernel's critical-init failure path.
   Empty/all-invalid/all-ignored configurations reach this step after scanning.

Fatality becomes effective when init observes a terminal event in step 1, not
at the instant another CPU terminates the child. Once observed, no further spawn
is attempted. A child may terminate after its poll, while init prepares or
commits a due restart of another service. That one in-progress spawn may succeed;
its result is recorded before the next ordered observation pass. There is no
rollback of that launch and no promise of instantaneous reaction. If the new
instance exits during its own spawn call, its immutable completion remains
observable on the next pass. A queued restart always yields to the observation
pass preceding its attempt, but not to an exit that init has not yet observed.
No supervision threads race to implement service policy.

A pending delayed restart keeps supervision active even when no child is alive;
init blocks on its deadline, without busy-waiting. Polling between launch attempts
is bounded by the current job set; idle supervision uses the blocking wait.

`args` is the complete ordered argument vector, including argv[0] by convention;
init forwards it exactly, without inserting the path, splitting strings or
performing shell expansion. Empty strings are valid arguments. An empty array
means argc zero. Require an explicit `args` array; the old numeric `argument`
member is no longer part of this schema. Program options and role selection are
parsed by the receiving program, not by init or the kernel.

Support JSON whitespace, strings/escapes, unsigned decimal u64 rights,
arrays/objects, line/block comments and trailing commas. Decode JSON strings to
UTF-8, including valid surrogate pairs; reject invalid encoding, unpaired
surrogates, embedded NUL in paths/names/arguments and unsupported schema values.
Input and parsed storage grow fallibly, without a program-count or
configuration-size ceiling unrelated to
available memory. The parser must handle nesting without unbounded C/Rust stack
recursion, including malformed input. Configuration grants resolve init-local
names; they never treat an arbitrary numeric parent handle as authority.

Preserve normal IPC/filesystem demonstrations and the M11c keyboard diagnostics.
Move first-source discovery/selection into userspace for the configured keyboard
consumer: no source option means select the first discovered supported source;
`--source <nonzero-u64>` selects an explicit source for qualification. It still
consumes one source, reports discovered count and selected pathname/identity, and reports
absence. This intentional user-visible selection-policy amendment is part of
this proposal; seats and init-owned raw input follow at M12d. A/B/C remain absent
from default normal boot but selectable by configuration for the variation demo.

## Public spawn and startup interface

Propose syscall 38, `process_spawn`: RDI points to a 72-byte v1 descriptor of
nine u64 words:
`size, version, flags, path, path_bytes, arguments, argument_count, grants, grant_count`.
Size is 72, version is 1, flags are zero. Paths are counted bytes using existing
VFS semantics. Relative lookup uses a retained snapshot of the parent's cwd;
the child receives an independent cwd slot initially retaining that same location
and namespace. Subsequent parent/child chdir does not change the other's cwd.

`arguments` points to an ordered array of 16-byte entries, each containing
`address, bytes` as u64 words. Each entry describes one counted argument string,
excluding its terminating NUL. The kernel rejects embedded NUL and appends a NUL
in the child's copy. Native argument bytes need not be UTF-8; the JSONC producer
uses UTF-8. Zero-length strings are valid and need no readable input mapping;
zero argument_count permits a null arguments pointer. The vector is complete:
the kernel does not synthesize argv[0]. There is no fixed argument-count or total
argument-size ceiling; checked arithmetic, user-address-space bounds and fallible
memory allocation govern capacity.

Snapshot the descriptor, argument entries and all argument bytes into owned
kernel storage before constructing the child. Copy failure or overflow aborts
the spawn transaction. Concurrent caller mutation cannot alter the private
snapshot after copying; copying is not an atomic snapshot of caller memory.
No parent pointer is installed in the child. Parent changes, release of its input
buffers, or exit after successful spawn cannot invalidate the child's arguments.

Each ordered grant is 16 bytes: `parent_handle, rights`. Empty lists permit a
null grants pointer. Count and byte multiplication are checked; all input bytes
are copied into private fallible storage before construction. Duplicate source
handles are legal and produce independent child table entries to the same object.
Each requested mask must be valid for its object type and a subset of the source
handle rights. No additional delegation-right bit is introduced at M12a; M12d's
seat authority review must refine the policy for seats and raw input as scheduled.

Success returns a positive process-completion handle in RAX, with WAIT right 1.
Its terminal record identifies the child by a nonreused process identity;
neither that numeric identity nor knowledge of a pathname conveys wait authority.
The handle conveys no terminate authority. Completion applies to the entire
process, not just its initial thread. Spawned children of an ordinary process
survive parent exit; bootstrap init's exit instead fatally stops the system.
Closing a completion handle releases observation authority, not the child.

### Final proposed wait and clock ABI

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
| 40 | status | Zero-extended u32 code for normal exit; zero for abnormal kinds. |
| 48 | detail | Zero for normal exit/OOM; x86 exception vector for fault; 1 = rejected user return state, 2 = other kernel termination for kind 4. |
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
or waiter/timer backing exhaustion; ECANCELED means caller termination observed
before output commitment. Validate descriptor, snapshot inputs, validate/pin all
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
This does not introduce wall-clock time or local-time policy. The layouts and
rules here are the proposal to mirror into SYSCALLS.md and both libraries, not a
permission to finalize those implementation artifacts before explicit approval.

Extend call 1, process_exit, to accept the low 32 bits of RDI as process status;
the existing no-argument wrappers explicitly pass zero and remain valid. Add
status-taking C/Rust wrappers and preserve normal return status through their
entry shims. If a process ends by its last thread's ordinary thread_exit, that
last thread's status supplies the normal process code. A process-wide explicit
exit records its code before cancelling sibling threads. The first committed
process-terminal cause wins under synchronization; later sibling exits or
cancellation cannot overwrite it. Fatal userspace faults and OOM record distinct
abnormal causes. Publish completion only after all process threads are quiescent
and ordinary process resources have been reclaimed; a retained completion handle
keeps only the small terminal object, not the dead address space or handle table.

Proposed failures: EFAULT for invalid input mappings; EINVAL for descriptor,
arithmetic, rights-mask, embedded argument NUL or path syntax errors; EBADF for
missing/stale source handles; EACCES for rights amplification; EOPNOTSUPP for unsupported grant types
or ELF features; ENOEXEC for malformed executable images; ordinary VFS lookup
errors for executable acquisition; ENOMEM for fallible backing, VM or identity
exhaustion; ECANCELED for cancelled parent admission. Failed calls return a
negative errno and publish no child. Existing internal loader callers can retain
their current Error conversion; the public call preserves typed lookup/ELF errors.
The implementation must enumerate exact errno precedence in SYSCALLS.md.

### Replacement startup ABI and ordered grants

Replace the old DATA+16 record entirely. Initial process entry receives RDI
pointing to a 64-byte startup record, all little-endian u64 words, in this order:
`size=64, version=2, flags=0, argc, argv, grant_count, grants, reserved=0`.
Version 2 explicitly replaces the old version-1 record; no compatibility reader
or fallback is retained.
RSP is the aligned initial stack top, with no return address. There are no
numeric workload, system-directory or session-directory fields and no implicit
handle inheritance. The kernel chooses the startup mapping through the ordinary
VM allocator after ELF reservations; its address is not a fixed ABI constant.
Update all C/Rust programs, entry shims and qualification callers together to
consume this one ABI. Convert qualification workload selectors to string
arguments, rather than preserving a parallel legacy startup format.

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
parent exit and source-handle close. Startup record/grant metadata may be mapped
read-only; argv pointers and strings are writable. All startup mappings are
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
| init (kernel bootstrap) | 0: system directory, type 5, rights 3; 1: session directory, type 5, rights 3. |
| ipc_coordinator | 0: system directory, type 5, rights 3; 1: session directory, type 5, rights 3. |
| ipc_worker (either named service) | 0: system directory, type 5, rights 1; 1: session directory, type 5, rights 1. |
| keyboard, filesystem, filesystem_rust, A/B/C | No grants. |

The receiving program validates the exact expected count, each slot's type and
rights before using any grant; reject missing, extra, reordered incompatible or
overprivileged grants with a diagnostic and nonzero exit. Same-type/same-right
objects cannot be distinguished by these checks: assigning the intended system
versus session directory remains init's responsibility. Kernel metadata asserts
object type and installed rights, not the semantic role of an object. Additional
test programs define their own ordered contracts, including device capability
checks where relevant, and validate them in guest code.

Init builds its source-name table only from its validated bootstrap grants.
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

Supported grants: mutexes, semaphores, IPC endpoints, object directories, and
filesystem/device open handles. Completion/thread handles are unsupported in this
stage. Device grants retain the same OpenFile object and subscription/queue;
they never call open again. Independent opens retain separate queues. Metadata,
control, read/write and synchronization rights continue to be checked at each
operation. Mutex ownership stays with its owning thread; sharing a handle never
transfers ownership. Publication bindings and unlink authority are not copied;
an explicit directory grant conveys only its selected directory rights.

## Transaction and concurrency

Prepare each grant's fallible backing before taking the parent table lock. Under
that lock validate the selected live handle, pin the object, and acquire any
endpoint RECEIVE authority before close can detach the source's last grant.
After successful acquisition, concurrent source close cannot revoke this private
grant; close that wins before acquisition yields EBADF. A grant list is processed
in order, not promised as an atomic snapshot of the entire parent table.
On any failure release every acquired pin, grant and private table entry.

Construct an unpublished task with the M10 immutable executable snapshot, private
VM, independent filesystem context, granted handles, startup record, argument
storage and parent-local completion-handle backing. Reserve the parent return
handle identity and all required completion storage before commitment. Failure
must leave neither a visible completion handle nor a runnable child. Do not reuse
IPC Batch export unchanged: it currently admits only kinds 1/3/4 and masks to
rights 7; directories and filesystem handles need their own type-valid masks.
Factor common grant-acquisition mechanics while preserving message attachment
type restrictions and graph/cycle rules. Spawn grants do not enter endpoint
queues and must not acquire message-cycle graph edges.

### Exact spawn publication protocol

Use the **parent Process.state lock** as the process-wide spawn/termination
admission lock. `Process::terminate` already acquires it before setting
`terminating`; every new process-terminal path must preserve this arbitration.
The calling Task.park lock additionally arbitrates caller-only cancellation or
ownership closure, using the same flags as `task::grant/cancel/close_ownership`.
The mutex ownership-list lock is not the spawn admission lock.

The call privately owns a prepared child in Ready-but-unpublished state, its
complete startup storage and child handle table, and a fully initialized but
unlinked parent completion-handle node with a reserved ID. At this point nothing
can look up that return handle, and no scheduler can execute the child. The
child may already be in its own private process membership list; it has no
external publication or executing member. All allocation, ELF/VFS work, user
copying, endpoint grant acquisition, ID reservation and CPU choice precede the
following constant-work commit section:

1. Acquire parent Process.state, then caller Task.park. Reject with ECANCELED if
   parent.terminating, caller.cancelled or caller.ownership_closed is set. Releasing
   these locks without linking anything leaves the prepared child private for
   discard. No other operation can set these admission flags through a path
   bypassing the corresponding lock.
2. Acquire the chosen CPU run-queue lock. Required nesting is **parent state ->
   caller park -> target run queue**. No scheduler/run-queue holder may acquire
   a process-state or task-park lock while retaining the queue lock; audit those
   paths when introducing this order. Child publication does not acquire its
   process lock because construction already established private membership.
3. Link the prebuilt completion-handle node into the parent's handle list and
   transfer its ownership to the table. With the queue lock still held, mark
   the child counted, update LIVE, and perform its Ready-to-Queued transition
   and intrusive queue insertion. **That queue insertion is the successful
   spawn's linearization point.** Both table lookup and scheduler dequeue are
   excluded until their respective locks are released. Nothing fallible, no
   user copy, no allocation and no destructor may run between handle linkage
   and insertion. This is one constant-sized table splice and one queue splice.
4. Release queue, caller park and parent state in reverse order. Request any
   required remote-CPU wake/IPI after dropping these locks. Return the reserved
   completion-handle ID in RAX. The child may execute immediately after the
   queue lock is released, before the spawning caller returns.

Process termination that wins the parent-state lock sets terminating before
spawn can pass step 1: spawn fails and neither handle nor runnable child is
published. Caller-only cancellation that wins Task.park similarly prevents
commit. Spawn that wins both locks commits both resources before termination
can pass its admission point; subsequent parent death closes its table entry
but does not undo the independent child. Critical-init termination instead
fatally stops the system. A sibling may close the new handle immediately after
publication, even before the spawning thread returns; this is ordinary shared
process-table close behavior, not a partial spawn failure.

Independently testable invariant: **a returned spawn failure has never made its
child runnable or its completion handle visible; every successful queue insertion
has a fully initialized child and an already-linked completion handle, with no
remaining fallible preparation.** A parent termination/caller cancellation race
has exactly one of those outcomes. Reserved but unpublished IDs may be burned;
ID reuse is not permitted. Instrument barriers before admission, after obtaining
the admission locks, and after insertion; collect a child first-instruction
marker, handle visibility and exact post-reap resource baselines. Tests must
force both race winners without blocking, allocating or waiting for a test peer
inside the constant-work commit locks; use lock-attempt observations and
nonblocking hooks rather than parking there.

Failed task shells use the existing preemptible reaper/discard path, outside the
commit locks. Wait for quiescent reaping before checking resource baselines. No
allocator/VFS/loader work occurs under a process spin lock or with interrupts
disabled. The only nested queue lock is this bounded publication transaction;
there is no global spawn execution lock.

## ELF-001 and focused qualification

ELF-001 is blocking at M12a. Replace repeated program-header reads with a
sequential table snapshot/cursor and fallible segment metadata; sort page ranges
with bounded-stack O(n log n) work and reject adjacent overlaps, preserving
unordered disjoint inputs. Mapping consumes the validated segment plan instead
of parsing again. Segmented snapshots need sequential access or an efficient
index, including distant header offsets; caching headers alone must not retain
linked-prefix rescans. Inject failure in new metadata preparation and verify
unchanged snapshot ownership and exact cleanup. No segment-count cap is added.

Implement and inspect, then run the following before review:

- C and Rust public-call payloads: every supported type, reduced rights,
  amplification/invalid/unsupported masks and handles, duplicates, omitted
  handles, child-local startup discovery, device shared-open identity and
  independent-open isolation. Parent/child exchange messages and operate on the
  same mutex/semaphore/directory objects through normal interfaces.
- Controlled close-before-acquisition and close-after-acquisition races,
  including last RECEIVE authority; parent cancellation before/after commitment.
  Failure at each allocation stage, partial grant construction and startup-array
  allocation; prove no child ran and exact frames/slab/grant recovery after reap.
  Include multi-page grant arrays, invalid pointers, overflow and real exhaustion.
  Force the specified parent-state/park admission races with termination and
  cancellation winning before commit and spawn winning before cancellation.
  Verify handle invisibility and child first-instruction markers against queue
  insertion; include a child exiting before spawn returns and a sibling closing
  the published completion handle before the caller observes its return.
- C/Rust argument readers: argc zero, argv[0], empty strings, spaces, UTF-8 JSON
  escapes, native non-UTF-8 bytes, multiple pages and many arguments, null sentinel
  and child-local pointers. Reject embedded NUL, invalid mappings and arithmetic
  overflow. Exercise argument-copy/allocation failure, parent buffer mutation or
  release after copying, and parent exit without corrupting child arguments;
  verify exact cleanup and that failed argument preparation never launches a child.
  Validate the replacement startup ABI through all entry shims, including
  qualification; no old fixed-address record reader may remain. Test receiving
  program rejection of missing/extra/wrong-type/overprivileged grant slots,
  explicit device capabilities, same-binary services with distinct identities,
  unknown init source names and attempted config/public-API rights amplification.
- Counted ELF reads/traversals at increasing header counts and distant offsets;
  unordered/overlap/permission/reservation/overflow regression fixtures.
- Real QEMU normal boot with default and alternative service directories;
  adding/removing/renaming files changes the discovered jobs and launch order.
  Verify malformed, unsupported-schema and unreadable/disappeared files each
  produce a named diagnostic while valid services still launch. Include multiple
  services sharing a binary, ignored non-JSONC entries/subdirectories, long names,
  ordering independent of enumeration order, per-file rollback, overall job-list
  allocation failure, missing/unreadable directory and empty/all-invalid cases.
  Verify failed-service spawn fatality, actual guest keyboard text and preserved
  filesystem/IPC outputs. Host only supplies files/input and observes output;
  init performs directory enumeration, parsing, ordering and spawning in the guest.
- Supervision on one/four CPUs: every wait policy, normal zero/nonzero exits,
  crashes and OOM, ignored entries, empty/all-completed monitored sets, and fatal
  init exit/crash including status zero. Verify kernel fatal diagnostics in
  separate expected-fatal QEMU boots. Finite demos may exit successfully while
  the keyboard process keeps default init supervision active.
- Wait-any races: exit before registration, simultaneous completions,
  concurrent close/cancellation, bad output retry, repeated wait, multithreaded
  process completion, and exact reclamation while completion handles remain.
  Verify exact ABI sizes/offsets and all error results; duplicate handles and
  concurrent independent observers must return the same immutable terminal
  data. Exercise expired-deadline/ready-result precedence, completion on either
  side of each observed flag load, timeout with completion immediately afterward,
  and mutation/release/remapping of output while blocked and during final VM
  copying. Selected-result EFAULT/ECANCELED must leave completion observable.
  Run minimum/default/longer-delay respawns, reject delays below the minimum,
  verify rapid status-zero exits remain throttled, zero-live-child timer waits,
  multiple deadlines, no overlapping replacements, retained startup grants, and initial/
  replacement spawn failure. Verify sleeping CPU behavior rather than polling.
  Cover completion/wait allocation failure, timer/cancellation cleanup and status
  propagation through real C/Rust entry shims and exit wrappers.
  Force child completion before a restart's observation pass, after its poll,
  during replacement construction and after publication; verify exactly the
  event-loop ordering and the permitted one in-progress launch before observing
  a fatal exit. Check equal restart deadlines use service-name order and that
  no future launch follows an observed fatal event.
- One/four-CPU targeted spawn, loader, IPC attachment, device and keyboard
  regressions; relevant full-system build, rustfmt and configured Clippy checks.
  Update living syscall reference, both language wrappers and payload authoring
  docs in the same implementation changes.

M11–M14 are explicitly QEMU-only; physical integration remains unverified until
M15. No OS-version change is due before M12c. ELF-001 resolution is submitted for
independent verification, never declared closed by the implementer. FS-001 is due
before M13; FS-002, HANDLE-001 and ALLOC-002 retain their later deadlines unless
actual new workloads expose unacceptable cost. No such cost is established by
this design-only change.

## Authorization and acceptance

The founder explicitly granted implementation approval on 2026-11-13 after the
recorded amendments. Implement on this same local branch. Runtime qualification,
independent review, integration, tagging and publication remain outstanding;
implementation approval is not milestone acceptance.
