# M12a: init, process launch and supervision

This document records the original M12a implementation. The current Rust
supervisor and service schema are documented in [M28d](M28d-IMPLEMENTATION.md).

Implementation on `milestone_12a_dev`, based on accepted M11c
`986e15eb01eb1b24618f4cbb11db22c1113ae1aa`. The founder explicitly approved
implementation after amending [the focused design](M12a-PREIMPLEMENTATION.md).
This document records implementation, not independent milestone acceptance.
The [native ABI](SYSCALLS.md#call-38-explicit-process-spawning-m12a) and both
language libraries define the public layouts, rights, errno and safety contract.

## Kernel startup and service ownership

Kernel bootstrap owns CPU/memory/scheduler setup, the permanent reaper and timer
service, VFS and seed population, hardware activation and initial object-directory
creation. It loads `/bin/init` through the same immutable VFS ELF loader as every
other process. It grants init system/session directories with rights 3, provides
argv `["init"]`, marks that process critical, then publishes it. It launches no
other normal userspace service. Qualification retains its internal controllers.
Criticality belongs to this process identity, is not inherited, and cannot be
requested through spawn. Explicit init process exit, fatal fault/OOM or last
thread exit is a kernel fatal error even for status zero. It is never silently
restarted. Ordinary process death remains contained.

Init discovers regular files with a nonempty basename and `.jsonc` suffix in
`/etc/init`, sorts names by unsigned byte order, and parses one service per file.
The basename is a stable supervisor identity; it is not authority and need not
match the binary name. Files are retained privately after parsing. Bad files
produce named errors and are skipped; partial parser storage is freed. Failure
to enumerate the directory or fund the overall job list is fatal. There is no
cross-file snapshot, dependency graph or reload mechanism. Configuration changes
apply on the next boot; a respawn still reads a fresh executable snapshot.

`config/init` supplies the default six services. `GULTALL_INIT_CONFIG` selects a
replacement host directory at image build time. These files become ordinary
ramfs files under `/etc/init`; the host never performs guest parsing or service
selection. Build packaging currently accepts portable ASCII filenames; the
runtime scanner handles the VFS's full byte-name contract and escapes diagnostic
control bytes. There is no runtime service-count or file-size cap.

Supervisor, fixture and keyboard-reader output buffer up to the native 256-byte console
transfer size without allocating. Short lines are emitted in one syscall, which
reduces fragmentation. The framebuffer renders in bounded steps: even a single
console syscall does not guarantee an atomic line beside concurrent child output.
The independent review's parse_order screenshot retains an example of interleaving.
The keyboard reader still emits completed text only after Enter; buffering adds
no allocation and changes no character, loss or discard-through-Enter policy.
Long names/lines stream multiple bounded chunks rather than gaining a length
ceiling; those chunks retain the console's ordinary interleaving semantics.

The schema is version 1 with `path`, full string `args` including argv[0], ordered
`grants`, `wait`, and optional `restart_delay_ms`. The iterative schema parser
handles JSONC comments/trailing commas and UTF-8/Unicode escapes, rejects duplicate
or unknown fields and embedded NUL, and never recursively descends arbitrary
nesting. Strings compact in place in retained file storage; argument descriptors
refer to that storage until spawn snapshots them. Arrays and file buffers grow
fallibly using ordinary userspace VM calls.

The single-threaded supervisor polls running jobs in name order between launch
attempts, applies observed exits, then attempts at most one launch. It starts
unstarted services in name order; otherwise it selects the earliest due restart,
with name ordering for ties. Blocking wait-any is only a wake hint; ordered polls
precede the next launch. A child exit occurring after its poll can coexist with
one in-progress spawn; no launch follows an observed fatal event. `ignore` skips
an entry, `once` tolerates any outcome, `fatal` rejects every exit,
`fatal_nonzero` accepts only normal status zero, and `respawn` reschedules every
outcome. Restart delays default to 1000 ms and must be at least 100 ms, including
for rapid successful exits. Initial/replacement spawn failure is fatal. An empty
monitored set with no pending restart is fatal; a pending restart instead causes
a blocking timer wait. No supervisor polling loop runs while idle.

## Spawn transaction, startup and grants

Call 38 copies the descriptor, counted path, argument/grant arrays and string
bytes into private fallible storage. Native strings may contain non-UTF-8 bytes
but no embedded NUL. Child argc/argv and NUL-terminated strings live in owned
writable, non-executable mappings. The 64-byte version-2 startup record is passed
in RDI at ELF entry; it has no fixed address or legacy numeric/directory fields.
All payloads and entry shims use this format. Internal qualification selectors
are decimal argv strings, not a second startup ABI. The retained DATA scratch
page is test/demo workspace, independent of startup metadata. Native construction
avoids allocating an unused internal-bootstrap startup record.

A forked filesystem context retains the same namespace and initial cwd location
but has its own cwd slot. The child is a separate process/Space. Grants install
child-local entries to the same objects, preserving device open/subscription
identity. Unselected entries are absent. Source lookup, rights-subset validation,
object pinning and RECEIVE-authority acquisition share the parent's table lock.
Close before acquisition returns EBADF; acquisition before close retains the
object and authority. No publication binding crosses to the child. Ordered
startup records contain kernel-derived handle/type/rights. Receiving normal
programs validate their expected grant shape before use; init cannot grant
rights beyond its retained bootstrap sources. No role name reaches the kernel.

All fallible work, including the parent's return-handle storage/identity, precedes
commit. Under parent Process.state, caller Task.park and the target CPU queue lock
(in that order), commit rechecks termination/cancellation, links the prepared
completion handle and inserts the initialized child into the queue. Queue
insertion is the linearization point. No allocation, destructor, blocking step
or user copy intervenes. Locks drop in reverse order; remote wake/IPIs follow.
Termination that wins admission prevents both publications. Spawn that wins
survives later ordinary-parent termination, even if the parent never sees its
return. A sibling can close the new handle before the spawning thread returns.
No caller accesses the child pointer after publication. Failed shells return to
the ordinary preemptible reaper; unpublished ID reservations are never reused.

## Completion, waiting and clocks

A WAIT-only type-7 handle observes one process-wide terminal object, not merely
the initial thread. The first process-terminal cause wins; explicit process_exit
records a low-32-bit normal status, a final thread_exit supplies its status if no
process cause exists, and faults/OOM/kernel termination have distinct abnormal
kinds. Ordinary thread-join type-2 handles retain their existing behavior.

Last-process destruction removes filesystem/handle/VM resources. The final task
reaper then releases its control frame before publishing terminal completion.
An external retained process pin can defer final destruction; its eventual final
drop publishes only after releasing the retained resources. A completion handle
retains the small result object rather than the dead process. Publication is one
release transition; terminal readers use acquire loads and never mutate/consume
it. Independent concurrent waiters and repeated/duplicate observations work.

Each wait snapshots its input and allocates its own intrusive per-object watcher
nodes and wake-generation signal. Watcher links use completion-local conditions;
timer links use the timer-list condition. Notifications increment the call's
signal generation and wake its task only when armed. Registration and the final
park handshake cannot lose a completion or cancellation. Removal takes the same
condition that pins the call's raw signal pointer, so node/signal destruction
cannot race notification. Shared state lock order is completion/timer condition
then signal then task park. Notification claims enter a caller-owned WakeBatch;
the outer completion/timer condition is released before queue publication and
wake IPIs, with IF clear continuously from claim through publication. Raw signal
pointers are accessed only while the outer condition pins them; the batch then
owns the task publication token independently of signal lifetime. There is no
reverse queue-to-condition acquisition. Each notification touches one waiter in
bounded atomic work; traversal between notifications is preemptible.

A decision samples time, scans terminal objects in input order and prefers an
observed completion over expiration. A completion racing an already scanned
object can be observed on the next call after a timeout; there is no simultaneous
snapshot promise. Inputs and the entire output are preflighted before observation.
No user mapping reference survives blocking. After selection the VM guard is
reacquired and the entire 64-byte output revalidated before any copy, excluding
concurrent mapping changes until copying finishes. A selected result can still
fail output validation/cancellation without changing the immutable terminal
object; all error returns write no result bytes.

Call 40 exposes the existing shared monotonic nanosecond domain. A qualified
clock is a bootstrap prerequisite; unsupported sources fail boot rather than
fabricating time. The current qualified shared source is the 64-bit HPET. This
is not wall-clock time or the future local-time policy. Timer IRQs only wake a
permanent service when timers are registered; that service rotates retained timer
nodes and checks deadlines in preemptible, constant-sized list steps. Delivery
has scheduler/tick granularity and population-dependent latency, with no realtime
bound. No timer scan executes in IRQ context, and no fixed timer/wait population
limit or global kernel execution lock exists.

## Loader and inherited fixtures

ELF validation now scans headers sequentially through a snapshot cursor, funds
one typed node per load segment, uses iterative bottom-up merge sorting to check
page-range overlap, then maps from the validated plan. It accepts unordered
segments and preserves permissions/reservations/extent rules. Construction no
longer parses twice. Metadata and list destruction are fallible/iterative and
allocation-free on cleanup. Native wait/argument/grant-table traversal uses
sequential cursors rather than restarting linked-prefix scans.

The dynamic startup page is an eager commitment and occupies low VM space.
Inherited qualification fixtures were corrected: VM rollback explicitly
fills the remaining low-address hole, and committed-survivor testing measures
prepared-process commitment before adding the survivor's application pages.
These changes preserve production VM semantics and the tests' failure coverage.
An inherited IPC cancellation fixture also waited for a transient survivor-at-head
state that SMP could legitimately pass before observation. GDB confirmed the
cancelled task was retired with cleared admission links while the survivor had
already consumed the message. The fixture now waits for the stable removal of
the cancelled head; actual FIFO identity, service counts and exact reclamation
assertions remain in place. A focused IPC target reproduces all four nested
VM/GRAPH progress/cancellation cases; the failed attempt and debugger findings
are retained in the milestone evidence.

ELF-001's remedy is submitted for independent closure. FS-001 remains due before
M13; FS-002, HANDLE-001 and ALLOC-002 retain their later deadlines. No recorded
blocking debt is silently waived. OS-version advancement starts at M12c; M12a
does not introduce a splash/version override. Seats/raw-input authority remain
the scheduled M12d/M17 work, not an input-isolation claim here.

## Qualification and scaffolding

`just qualify-m12a` exercises real C/Rust public callers on one/four CPUs:
shared objects/device opens, reductions and omitted authority, input/errors,
large startup arrays, concurrent/repeated waits, timer/output/close races,
parent termination around commit, real exhaustion and allocation rollback.
`just qualify-init` runs independent guest boots of each supervisor policy,
per-file failure continuation, shared-binary services, throttling and fatal init
outcomes, capturing serial and framebuffer evidence. `GULTALL_SERVICE_TESTS=1`
adds `/tests/service_probe` only to these opt-in images. `GULTALL_INIT_TEST` selects
explicit init-exit/crash/missing-directory fixtures; default images contain the
real init binary and configuration. Host tools only supply files/input and
observe; all launches, timing, exit decisions and fatal handling run in the guest.

The complete executed results, failed attempts/corrections, source correspondence
and remaining validation limits are in [the handoff](../MILESTONE_HANDOFF.md).
M11–M14 are QEMU-only under the approved schedule. No ThinkPad validation or
milestone acceptance is claimed by this implementation.


## Corrective qualification

The [correction record](M12a-CORRECTIONS.md) maps the approved qualification list
to the expanded guest suites and documents the single-observation completion
repair. `GULTALL_SERVICE_TESTS=1` opts into normal-boot `init-tests` instrumentation;
the default image excludes those kernel/user fixtures. The original handoff and
review evidence remain historical; consult the correction archive for reruns.

M13a startup integration adds optional schema-v1 `start` policy (`immediate`, the
compatible default, or `after-startup`). See [configuration](../config/README.md)
and [M13a corrections](M13a-IMPLEMENTATION.md). Deferred jobs start after required
one-shot work and splash completion, retain ordinary supervision/grants, and
cannot themselves require startup completion. Existing services omitting the new
field retain launch eligibility and diagnostics.
