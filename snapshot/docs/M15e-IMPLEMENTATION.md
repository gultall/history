# M15e: console sessions and revocable foreground input

Implementation on `milestone_15e_dev`, accepted base
`e3fa98d1b2a2c5e35402d22ec6977e1d49ea4ba1` (`milestone_15d`). The founder
released implementation after approving the design. This is not acceptance.
The [design](M15e-PREIMPLEMENTATION.md) and
[living ABI reference](SYSCALLS.md#m15e-console-and-input-capability-extensions)
define observable behavior and exact wire layouts.

## Production integration

`console_session.rs` implements session controls, immutable endpoints, direct-loan
controllers and OFFER/ACCEPT. `authority.rs` implements revocation tokens, stable
leader-lifetime records, bounded-effect serialization and registered wakeups.
The mechanism uses existing handles, fallible slab/segmented storage, seats,
input queues, process publication and the reaper. It introduces no input service,
alternate event subsystem, process population limit or global kernel execution
lock. The firmware backend is the initial console, not a fixed session array.

Bootstrap explicitly installs init's output binding and console control. Init
builds the seat using its root scoped input authority, attaches the console and
creates/binds its root lease. Normal startup services receive output grants;
the shell receives a foreground loan. Shell, pager, clear/ANSI commands and both
native output runtimes use the capability path, including the legacy-call
adapters. Generated command argument normalization preserves startup-v4 roles.
Ordinary foreground commands receive rights 63, including nested TRANSFER but
not DELEGATE. A nested shell discovers the same standard input/output roles.

The normal service configuration uses `default-console`, rights 63. The former
`default-seat-control` role is rejected. An independent seat reader is an explicit
diagnostic: its service must declare `input_authority` (subset of mask 25) as
well as its desired `default-seat` consumption rights. Each launch/respawn gets
a fresh recipient-led domain and queue. Non-input files/device discovery remain
available to ordinary commands. Knowing a seat/source ID confers no access.

## Ownership and publication

Sessions own the selected lease chain. Leases own immutable parents, reader
backing and independent authorization tokens. Tokens reference stable leader
lifetime records rather than processes/address spaces. Endpoints retain their
session and optional lease; output lifetime is independent of input terminality.
Process associations keep recovery records even after the last endpoint handle
closes. Leader death is marked before recovery grants input elsewhere. A permanent,
funded I/O worker consumes embedded process recovery links without allocating.
It runs independently of victim continuations and the VM reaper: a sibling may
still hold a VM guard or block the VM reaper when console authority returns.
The worker cancels incoming/outgoing offers, ends the input domain, then restores
an eligible foreground ancestor. A retained process count pins this work; its
last release schedules final destruction on the VM reaper. Completion becomes
observable only after all process fields and allocation backing are destroyed.
Ordinary parent death continues to leave descendants alive.

Preparation funds the child's ELF/VM/startup, endpoint, queue, parent controller,
completion and table entries. Session serialization rechecks the lender and
activation generation before closing admission. It suspends/discards the old
reader, drains accepted presentation/LED work and resets defaults. Existing
process-table -> caller-park -> target-runqueue publication installs completion
and controller together with runnable child ownership. Nothing allocates or
copies user output after that publication. A cancelled publication revokes the
private borrower and recovers an eligible ancestor. Pre-admission failure does
not reset or discard the lender's input.

OFFER funds a replacement lease/endpoint/controller without suspending the
lender. The lender's new controller entry is a private PENDING handle batch,
using existing batch visibility rather than a second handle table. ACCEPT funds
its own return handle before closing admission, then publishes both handles and
the new lease in the allocation-free commit. It never retargets old endpoints
or the default binding. The recipient may explicitly BIND_OUTPUT afterward.
Original controller close cancels a pending offer, not an accepted loan.

The pending return slot pins only separate handle-table metadata. It cannot
keep the lender's process, VM or completion alive. Process teardown detaches
table lists before destroying entries outside the short lock. Pending rollback
checks whether membership survived teardown; committed entries become ordinary
independently closable handles. Stale activation generations invalidate offers;
their private reservation is retained by the explicit controller relationship
until observed, cancelled/closed or reaped. There is at most one pending offer
per relationship, without a global transaction/depth limit.

Recipient lifetime records register pending offers, including offers against
older terminal endpoints after a later ACCEPT. Recipient death pops these
registrations before acquiring lease locks and cancels each matching transaction.
Dropping an offer unlinks its registration, breaking the temporary reference
cycle. Lender recovery walks pinned controller entries outside the table lock.
Neither direction waits for VM teardown or process completion.

## Synchronization and failure boundaries

Session transitions and each bounded accepted output/control operation use the
session sleeping lock. Empty input reads never retain it. Queue producers retain
the established source -> seat core -> FIFO condition -> task-park order and
never acquire session/registration locks. Queue tokens are checked at reservation
and successful record/snapshot commit. User output copies remain tentative until
the generation/authority recheck; already committed prefixes retain their meaning.

Suspended queues collect no reports. Discard takes core -> FIFO, clears unread
data, invalidates synchronization and advances a nonwrapping generation. It also
withdraws the old reservation. A stale reservation destructor cannot clear a new
generation's reservation. Held keys come from observed snapshots, without
synthetic presses. The shared userspace consumer separately suppresses each
source's boundary-held keys, including repeats, until release. Loss drops partial
reports and starts another boundary. Silent virtio transport loss retains the
previously documented observed-state limitation.

Revocation watchers pin queue backing and wake blocked operations. Readers own
and unregister the watchers before releasing their queues, breaking token/queue
reference cycles. Ancestor checks and graph retirement are iterative. A scoped
input family's effect gate serializes LED submission, input-open publication,
seat-management effects and derived-grant publication against revocation; it does
not cover unrelated kernel work, empty reads or user-copy faults. Resource
preparation precedes effect admission. LED recovery waits for the permanent
driver worker with a deadline, outside short/source/seat locks; no stale desired
mask can be queued after the revoked domain's admission closes.

Kernel recovery drains pending framebuffer work in bounded lock intervals, then
cancels parser fragments, restores regular/default attributes and shows the
cursor, retaining text and cursor position. The shell then synchronizes and starts
a clean prompt line. A backend failure leaves RECOVERY_FAILED with input closed;
explicit supervisor recovery is required. Terminal release/reclaim no-ops do not
repeat reset or revive authority. Application restoration failures still retain
the pager's distinct failure status. Independently authorized background writers
can disturb shared presentation afterward; no output exclusivity is claimed.

## Qualification and debt

`tools/qualify_m15e.py` drives actual init/shell/native programs and captures the
version, pager and restored prompts. The opt-in `/tests/console_probe` coordinates
independent processes through byte IPC and tests background writes/read denials,
release/idempotence, fresh offers/cancellation/acceptance, old endpoint lifetime,
surviving descendants, ancestor exit/release, reclaim/read interleavings, legacy
ambient denial, raw-open denial and physical-allocation exhaustion/rollback.
Launch and OFFER fault sweeps fail each caller allocation in turn, check unchanged
foreground activation generations on pre-admission failure, then require exact
frame/live-slot recovery after reaping. A funded live loan is reclaimed with the
actual frame allocator at zero free frames. A VM-guard barrier proves foreground
recovery and pending-offer cancellation while VM reclamation is blocked. Resource
baselines are sampled after the real shell completion observer is registered.

These scheduling, accounting, allocator and pressure hooks exist only in the
opt-in `console-tests` build (private syscall 0x15e); normal images exclude them.
They neither manufacture input reports nor supply missing guest functionality.
Historical direct-keyboard C/Rust and line-consumer fixtures now receive explicit
diagnostic manager grants and use authorized open-v2 descriptors. Older seat
sharing qualification predates the new recipient-domain/fresh-queue contract;
its [migration gap](../qualification/debt/QUAL-001.md) is recorded and it is not
claimed as M15e evidence. New input-domain payloads exercise explicit
diagnostic grants, revocation and ordinary-client denials on production paths.
Hosted sanitizer tests cover the actual pager/consumer and init parser, including
per-source held-key suppression, autorepeat and preserved physical modifiers.

The follow-up lifecycle/routing fixes do not change syscall layouts or wrapper
signatures. Their authorization, tentative-copy, terminality and completion
behavior agrees with the updated reference and both C/Rust libraries; no further
wrapper change is needed for those implementation fixes.

The founder [reviewed and approved ThinkPad qualification](../qualification/evidence/m15e/physical/founder-confirmation.md)
on 2026-11-17, except the physical OOM probe blocked by VM-002. That probe is not
counted as passed; VM-002 blocks M21 acceptance. Independent milestone acceptance
remains pending. The
implementation does not claim pointer delivery (M16), compositor routing (M17)
or window focus (M18). M17 retains its compositor/client isolation, diagnostic,
retained-handle and compositor-replacement qualification gate; text routing must
be deselected before compositor activation.

HANDLE-001 and ALLOC-002 remain open and due before M17; this implementation
introduces no long-lived input IPC service. API-001 retains legacy console,
open/spawn/startup decoding until its M47b cleanup. PAYLOAD-001's continuing
reference/both-library obligations are applied here. Forced-exit ANSI recovery
and temporary independent pager subscriptions are replaced, subject to independent
review; no debt record is unilaterally closed. Relevant syscall contracts changed,
so the Markdown reference and both language bindings change together.

## Corrective review follow-up

R15E-01 now separates executable membership from reaper membership. Admitted
thread creation increments a process-local count under the membership lock;
each exclusive retirement owner decrements it before enqueueing VM work. The
last retirement closes creation admission, records exit status and leader death,
then queues the funded I/O continuation outside that lock. Reaper membership
continues to pin stacks, mutex cleanup and thread completion. Process completion
still waits for final destruction and the recovery pin. No sleeping cleanup or
allocation is added to scheduler retirement. See [the correction record](M15e-CORRECTIONS.md).

R15E-02 adds controlled native copy/commit, publication and LED races, observed
parked readers, successful shared console READ delegation, next-owner reports,
deselection/reselection, failed reset/retry and explicit session-output withdrawal.
The diagnostic image now has explicit test-only capability bootstrap operations:
seat control over the populated fixture seat, a delegating console alias, console
control and an isolated session. These grant fixture authority; they do not test
whether an ordinary application can acquire it. Production grant, rights, routing,
revocation and copy/commit paths execute after that setup. Normal images exclude
all such bootstrap operations, barriers and failure injection. The focused fixture
boots only the authority service and shell so resource accounting is not racing
unrelated startup jobs; the normal integration profile retains the full startup.
The historical QUAL-001 harness remains unqualified, not silently repaired.

R15E-03 separates extraneous-rights validation from ATTACH busy-state and RECLAIM
identity checks, returning the existing documented EINVAL. Descriptor layouts,
registers and both language-library signatures remain unchanged. The Markdown
reference and C/Rust wrappers already specify/transport that contract; no wire
or wrapper edit is needed. Native assertions exercise both corrected errors.
