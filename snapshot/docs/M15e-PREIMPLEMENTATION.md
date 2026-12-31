# M15e console and input architecture proposal

Status: **Founder-approved for implementation.** After the partial approvals
recorded below, the founder explicitly directed: “M15e is approved and ready to
implement”. This releases the implementation hold and approves the recommended
architecture. Detailed ABI and synchronization choices are implementation work
within these contracts; independent acceptance and physical qualification remain
required. Historical references below to draft status and the implementation hold
describe the proposal's earlier state and are superseded by this approval.

Accepted base: `milestone_15d`,
`e3fa98d1b2a2c5e35402d22ec6977e1d49ea4ba1`. Local branch:
`milestone_15e_dev`. A fresh `git fetch origin --tags` confirmed that `master`
and `origin/master` agree with that base. This branch initially contains only
this proposal; the development version remains `Milestone 15d`.

## Recommendation and decisions for discussion

Introduce a handle-addressed kernel console session with revocable foreground
leases. Init establishes the session; the shell lends its foreground to a child
as part of successful process creation. The kernel enforces delivery and
revocation. Init and the shell retain launch and recovery policy. Keyboard
translation, lock toggles, editing and manual layout remain in userspace.

Do not introduce a separate userspace input manager in M15e. Preserve the seat
as the source aggregator and use its existing queues and synchronization
protocol for console delivery. Later, a consumption-only compositor becomes the
authorized seat consumer and routes application input through IPC. M15e does
not implement windows, focus selection or compositor protocols.

## Founder decision on background I/O

During proposal discussion, the founder directed: **allow background writes,
but fail background reads**. Losing foreground input ownership does not revoke
an otherwise valid output capability. A background console input read returns
EACCES (-13), without consuming input, waiting for foreground, stopping the
process or delivering a signal. A blocked read that loses foreground wakes and
returns that error, except for any prefix already committed before handoff.

Gultall currently has no userspace signal delivery/handler API. The private
`Signal` in `kernel/src/process.rs` is wait-set notification machinery, not Unix
signals. This design introduces neither signals nor signal-based job stopping.
This I/O policy and the subsequently reviewed lease/endpoint contract below are
approved. Other architectural choices remain drafts; implementation is on hold.

The main decisions, including that settled policy, are:

| Decision | Recommended policy | Consequence |
| --- | --- | --- |
| Routing placement | Kernel enforces foreground leases; init/shell select owners | No new service or IPC dependency for the text console |
| Background console I/O — founder directed | Allow authorized writes; fail input reads with EACCES | Background output can interrupt a prompt; foreground controls input, not permission to write |
| Foreground creation | Atomic with process spawn | A child cannot run before its authority is installed; preparation failure leaves the parent usable; backend recovery failure is reported |
| Owner death | Permanently revoke that owner's lease subtree; restore the nearest live ancestor | Retained handles and surviving descendants cannot keep input |
| Presentation on transfer | Cancel parser fragments, reset styles, show cursor, preserve text and cursor position | Predictable recovery rather than arbitrary screen/style restoration |
| Legacy calls 0 and 44 | Retain decoding as adapters to an explicitly installed default console endpoint | Existing binaries get no ambient authority; API-001 cleanup remains at M47b |
| M17 enforcement | Bring raw/seat authorization and domain revocation forward | M17 keeps its compositor-specific protection and replacement qualification |

The remaining choices are proposed changes to observable contracts. No runtime
behavior changes through this document. In particular, denying ambient calls and
bringing enforcement forward require express architecture approval.

## Existing contracts and shortcomings

The current [console implementation](../kernel/src/console.rs) mirrors bounded
call-0 output to the framebuffer terminal and serial. Call 44 clears or queries
the global framebuffer without a handle. ANSI parser, style and cursor state
persist in the framebuffer terminal across writers and process exit. Kernel
diagnostic output uses a distinct path, although it shares the framebuffer.

[M12d seats](M12d-IMPLEMENTATION.md) have reference-counted owners, per-source
observed state and independent subscription FIFOs. Sharing a subscription shares
its queue and reservation. SYNC establishes a consumer boundary; closing one
handle does not revoke retained references. Raw opens remain permissive.

[M15d](M15d-IMPLEMENTATION.md) lets the shell create an independent subscription,
grant CONSUME to a child, wait, then SYNC before resuming. This duplicates input
instead of establishing exclusive ownership. A surviving child can retain input;
a fault can leave persistent ANSI state. The design must replace these mechanisms
at the production authorization and event-commit boundaries.

Process spawn already prepares grants privately and atomically publishes a
runnable child and its completion handle. Process completion is published after
quiescence and reclamation. Ordinary parent death does not terminate children.
The proposal preserves these process-lifetime semantics and adds revocation of
I/O authority; revocation does not kill a surviving process.

## Objects and authority

Use the existing process-local object/handle machinery, fallible allocation,
rights reduction and explicit startup grants. There is initially one console
session attached to the firmware text backend. That reflects the current single
display/session scope; it is not a fixed table of possible sessions or clients.
Object IDs remain diagnostic, monotonic and nonreused. No path, executable name,
process ancestry alone or numeric identity reacquires console authority.

| Object or reference | Authority |
| --- | --- |
| Console control | Init owns the session, seat attachment, root lease creation, revocation and shutdown. It can delegate reduced control explicitly. |
| Console endpoint | Holds session output authority and, when granted, a foreground input lease. Independently check WRITE, READ_INPUT, QUERY, PRESENT, INDICATORS, TRANSFER and DELEGATE rights. TRANSFER allows lending only that lease's current foreground to a child. |
| Lease controller | A nondelegable handle retained by the lending leader for a specific child process and immutable parent lease. It permits reclaim of that loan and an offer of a fresh lease to the same live recipient. It cannot activate an unrelated lease or an ancestor. |
| Scoped input authority | A revocable authorization domain for seat management, subscriptions or raw diagnostics, with separately limited permissions. Bootstrap init holds the root authority. |

Allocate new object kind numbers only in the approved ABI specification. The
object roles and independent permission checks above are the proposed contract;
the numeric assignments are not an additional design decision.

A lease has one leader process, an immutable parent relation and a revocation
generation. Handles and operations pin the lease/session memory. They do not
keep the leader alive or prevent revocation. The leader's threads share the
same lease. Explicit grants may share an endpoint with reduced rights and its
same queue; they never duplicate input. DELEGATE is required on the source even
for a zero-rights grant. A child receives no session control or seat SUBSCRIBE
authority by default. TRANSFER does not imply DELEGATE or raw access.

Output authority has a separate lifetime from the foreground input lease.
Authorized shared/delegated writers may outlive the lease leader. Their rights
remain valid until their references close or session/output authority is explicitly
revoked. Ending or reclaiming an input loan alone does not revoke those rights.

All ordinary native foreground commands receive WRITE, QUERY, PRESENT,
READ_INPUT, INDICATORS and TRANSFER on their own lease. INDICATORS permits the
existing userspace keyboard lock policy to update LEDs; READ_INPUT alone does
not. This permits nested foreground
execution, including a shell launched from a shell. A program may ignore input;
no executable-name or command-metadata allowlist selects interactive programs.
Restricting a particular launch to fewer rights is explicit parent policy.

The bootstrap kernel grants init the console control and the existing seat/input
manager authority. Init creates its initial endpoint and starts services with
explicit output grants. It loans foreground to the normal shell after startup.
Ordinary services get neither raw-input authority nor seat controls.

## Lease and endpoint state machines

**Founder-approved contract.** After review of the explicit four-state contract,
endpoint lifetime, nested A/B/C cases and fresh OFFER/ACCEPT regrant semantics,
the founder replied: “this is now approved”. This records approval of those
semantics, not implementation authorization or approval of unspecified wire
layouts and lock/publication protocols.

This section is the normative contract for lease state. RELEASE is
voluntary surrender by its leader; REVOKE is withdrawal by a controlling ancestor,
leader death, session/input-domain retirement or permanent routing teardown. Both
terminate input authority, including the live descendant subtree. Neither closes
an endpoint or implicitly revokes independent output rights.

### Lease identity and state

Each published lease has one immutable session, parent lease (absent for the
root), leader-process identity and unique lease identity. A process may lead at
most one nonterminal lease in a given session at a time. This is an ownership
invariant, not a population limit. All of its threads and endpoints referring to
that lease observe the same state; sharing cannot create a second input queue.

| State | Meaning |
| --- | --- |
| ACTIVE | The selected leaf with exclusive foreground input eligibility. READ still requires successful SYNC and a usable session. |
| SUSPENDED | A live lease temporarily ineligible for input: a lender with a live descendant, or a selected leaf awaiting console selection/recovery. It retains control of its direct loan, if any. |
| RELEASED | The leader voluntarily surrendered this lease. Terminal; it cannot be resumed, lent or repurposed. |
| REVOKED | Authority was withdrawn without voluntary release of this lease. Terminal; it cannot be resumed, lent or repurposed. |

RELEASED and REVOKED differ in recorded cause and idempotent cleanup behavior,
not in their remaining input authority. The first terminal transition wins;
later death, shutdown or repeated ancestor revocation does not replace that
cause. A terminal ancestor makes any still-live descendant effectively REVOKED
at the same authorization boundary, even if iterative bookkeeping finishes later.
Previously terminal descendants retain their original cause.

At steady state with a usable, selected console there is at most one ACTIVE
lease and its live ancestors are SUSPENDED. During a routing/reset transition,
admission is closed; there may temporarily be no ACTIVE lease. Session status
separately reports READY, TRANSITIONING, RECOVERY_FAILED or CLOSED. A live
candidate waiting for recovery remains SUSPENDED, even with no live descendant;
it becomes ACTIVE only after recovery succeeds. Lease state does not replace
queue UNSYNCHRONIZED/SYNCHRONIZED/OVERFLOWED/TERMINAL state. ACTIVE permits SYNC;
it does not assert that a read can proceed without it. Detaching a console from
its seat suspends its selected lease; reselecting it uses the same reset/SYNC
boundary. Session closure instead revokes its live leases.

### Transitions and their effects

| Trigger | State transition | Other effects |
| --- | --- | --- |
| Commit initial root activation | Private construction -> ACTIVE | Requires session control and a live recipient; failed construction publishes no lease. |
| Commit a new loan from A to B | A: ACTIVE -> SUSPENDED; new B: private -> ACTIVE | Install fresh endpoint/queue and controller before recipient execution; invalidate A's unread input. |
| B voluntarily RELEASES | B: ACTIVE or SUSPENDED -> RELEASED | Revoke all live descendants; recover to the nearest eligible live ancestor above B. |
| A RECLAIMS its direct loan B | B and its live descendants -> REVOKED | A: SUSPENDED -> ACTIVE after recovery, if A is still live and eligible. |
| Leader dies, or supervisor/domain revokes B | B and its live descendants -> REVOKED | Recover above B, skipping dead/terminal ancestors. A running descendant does not postpone this transition. |
| Direct child ends while parent remains eligible | Parent: SUSPENDED -> ACTIVE | Reset, discard child-time input and require fresh parent SYNC; more distant ancestors remain SUSPENDED. |
| Console deselected / selected again | Selected leaf: ACTIVE -> SUSPENDED / SUSPENDED -> ACTIVE | Keep its identity and ancestry; selection requires successful reset and fresh SYNC. |
| Reset fails during activation/recovery | Candidate remains SUSPENDED | Session becomes RECOVERY_FAILED; no READ/INDICATORS/TRANSFER admission. Retry may activate the candidate, never a terminal lease. |
| Explicit session close | Every live lease -> REVOKED | Session becomes CLOSED; session output/control authority is also withdrawn. |

RELEASE requires an endpoint naming the caller's own leader lease. The leader
may relinquish its own lease irrespective of the endpoint's reduced I/O mask;
this conveys no authority over an unrelated lease. A borrower, including one
with DELEGATE, cannot RELEASE another process's lease. Only the original lending
leader with its controller and TRANSFER on the parent endpoint may RECLAIM that
direct loan; session control can separately revoke any lease in its session.
Input reads, SYNC/held-state queries and indicator changes always require their
rights as well as ACTIVE state.

RELEASE of an already RELEASED lease returns success without another reset or
generation change. RELEASE of REVOKED returns EACCES. RECLAIM of an already
REVOKED direct loan is likewise a successful no-op for the authorized lender;
RECLAIM of RELEASED is a successful no-op that preserves RELEASED. A no-op never
moves foreground away from a newer loan. Unrelated/unauthorized calls return
EACCES; closed/wrong-type handles return EBADF. First-time release/reclaim commits
the terminal transition even if subsequent backend recovery fails; return a
EIO (-5) for failed backend recovery and preserve its detail in session status.
Descriptor/authority failure before admission makes no state change. Repeating the terminal
operation is not a retry of recovery; the supervisor must request recovery
explicitly. A successful no-op consequently does not assert session readiness.

### Legal operations by lease state

Every I/O or grant operation still requires its applicable handle rights, live
session/domain and usual descriptor/device validation. State/cause query and
handle close remain available after session closure. The table describes authority
admission; normal queue/device/allocation errors still apply.

| Operation | ACTIVE | SUSPENDED | RELEASED | REVOKED |
| --- | --- | --- | --- | --- |
| READ_INPUT, SYNC/live inventory, INDICATORS | Allowed; READ requires synchronized input | EACCES | EACCES | EACCES |
| WRITE, QUERY geometry, PRESENT | Allowed | Allowed | Allowed | Allowed |
| Query own lease state/cause | Allowed | Allowed | Allowed | Allowed |
| TRANSFER to create a new child lease | Allowed | EACCES | EACCES | EACCES |
| RELEASE by this lease's leader | Becomes RELEASED | Becomes RELEASED, revoking descendants | Success, no-op | EACCES |
| RECLAIM a direct child through this lease's controller | No live child to reclaim; terminal child is a no-op | Allowed with TRANSFER; revokes child subtree | EACCES | EACCES |
| Create a regrant offer to an earlier direct recipient | Allowed with controller and TRANSFER | EACCES | EACCES | EACCES |
| ACCEPT a replacement offer as this lease's leader | EBUSY: already leads a live lease | EBUSY: already leads a live lease | Allowed; creates a new lease | Allowed under fresh valid authority; creates a new lease |
| Delegate endpoint | Allowed with DELEGATE | Allowed with DELEGATE | Output/query/presentation rights only | Output/query/presentation rights only |
| Close endpoint handle | Allowed | Allowed | Allowed | Allowed |

Terminal endpoints cannot delegate READ_INPUT, INDICATORS or TRANSFER, even when
those bits remain in a historical rights mask. Existing delegated input handles
fail their state checks. QUERY of own lease cause requires QUERY; it reveals no
live input inventory. RELEASE and terminal RECLAIM no-ops remain possible during
recovery failure if the session is not CLOSED; data operations require a usable
backend. This preserves allocation-free cleanup without claiming successful I/O.

### Endpoint lifetime

An endpoint is an immutable reference to a session/output grant and optionally
one specific lease. It never changes to refer to a replacement lease. A handle
close removes one reference; in-flight pins, other handles and the process's
default-output binding retain their own references. Endpoint storage retires
after its last reference. Last endpoint close alone does not release a live
lease: the leader's kernel association and loan chain retain the recovery record
until RELEASE, revocation or leader death. That record cannot retain its leader's
address space or prevent process completion.

Thus lease terminality and endpoint destruction are independent. A RELEASED or
REVOKED lease can remain observable through old endpoints while those endpoints
continue writing. Explicit session/output revocation denies their writes too;
querying a retained lease's terminal cause and closing handles still work.

### A lends to B and B lends to C

Initially A is SUSPENDED, B is SUSPENDED and C is ACTIVE.

| Event | A | B | C |
| --- | --- | --- | --- |
| C releases | SUSPENDED | ACTIVE after recovery | RELEASED |
| B exits | ACTIVE after recovery | REVOKED | REVOKED, though C may remain alive |
| B explicitly releases while C runs | ACTIVE after recovery | RELEASED | REVOKED, though C may remain alive |
| A reclaims B | ACTIVE after recovery | REVOKED | REVOKED |

After B releases, B cannot lend again or reactivate itself through its old
endpoint. B and C can still write through valid output grants. B can receive a
fresh lease from A if B remains alive and A currently has ACTIVE authority.
This creates B2, with new identity, queue, controller and endpoint; B's old
RELEASED lease and C's revoked lease never change. B2 may subsequently lend to
another recipient under the normal rules. No old descendant is restored.

### Regrant to an existing process

The earlier spawn-only plan cannot regrant to a still-running B. Propose an
explicit OFFER/ACCEPT handshake in addition to spawn, using the controller
created for A's original loan to B. The controller pins stable identity and
completion metadata, not B's address space. It is nondelegable and bound to
the original lending leader and immutable parent lease. A dead recipient or
terminal parent makes new offers fail with EACCES. A numeric PID or WAIT-only
completion handle cannot substitute for this authority.

OFFER requires that the earlier B lease is terminal, B is still alive, B leads
no other live lease in this session, and A is ACTIVE with TRANSFER. It funds a
private prospective lease/endpoint/controller and records the current parent
activation generation, but leaves A ACTIVE. Requested rights cannot exceed A's
current authority. Offers awaiting acceptance are not published live leases.
Permit one pending offer per controller; a conflicting offer returns EBUSY
until cancellation/acceptance. This is one outstanding transaction for that
relationship, not a fixed global resource capacity.

B calls ACCEPT through an endpoint of its earlier terminal lease; the kernel
checks B's leader identity, not merely possession of a delegated endpoint. It
rechecks the funded offer, both process lifetimes, A's activation generation,
rights and B's absence of another live lease. With all return-handle storage
prepared, commit switches A to SUSPENDED, publishes B2 as ACTIVE and returns
a fresh endpoint handle to B without a fallible output copy. B2 starts
UNSYNCHRONIZED. B may explicitly replace its default-output binding; old handles
and the existing binding are never silently retargeted.

The new controller's storage and A-local handle slot are also prepared before
commit and published to A in that transaction. A queries the original offer's
result to retrieve the new controller handle; this does not allocate or retarget
the old controller to B2. Closing the original controller cancels its pending
offer, but closing a controller never releases or revokes a published loan.

If no offer is pending, ACCEPT returns EAGAIN. Concurrent acceptance can publish
only one live lease for B; a conflicting/stale offer returns EBUSY, or EACCES if its authority
has ended. Any intervening source deactivation/transfer invalidates the offer,
even if A later becomes ACTIVE again. Cancellation/leader death discards private
storage. A can cancel through its controller; B can decline through the same
leader-identity check as ACCEPT. Neither needs signals: userspace can coordinate
through existing IPC bytes and explicitly call ACCEPT. No console/input objects
are added to IPC attachment transport. OFFER/ACCEPT use the same reset,
admission, rollback and recovery-error rules as the spawn transaction.

The founder approved these interface semantics with the lease/endpoint contract.
Exact syscall numbers, descriptor layouts and publication protocols still need
to be specified and reviewed; this is not approval of an unspecified wire ABI.
Its purpose is to permit fresh authority for an existing recipient without
reviving terminal leases, retargeting retained endpoints or adding PID-based
authority lookup.

## Foreground transfer and recovery

Keep a dynamically allocated chain of input loans for the session. Only its live
leaf can consume input or change input indicators. Ancestors remain suspended
for input; authorized background writes, including ANSI sequences, remain usable.
QUERY may report stable geometry and lease status without granting input inventory.
Explicit presentation operations depend on PRESENT, not foreground status.
Revocation is permanent for a revoked input lease. Suspension is temporary for
a lender that may regain foreground.

Extend process spawn with an optional console launch plan. A foreground plan
identifies the caller's lending endpoint and the rights for the new endpoint.
Requested endpoint rights must be a subset of the lender's rights; TRANSFER
cannot mint DELEGATE or any missing permission. The plan does not accept an
arbitrary process ID as a target.

1. Snapshot and validate the ordinary spawn inputs, environment and launch plan.
   Load the ELF and fund the child, endpoint, subscription backing, return link,
   startup record and completion handle privately.
2. At commit admission, recheck caller cancellation, endpoint rights, domain
   validity and that the lender is still the active leaf. Concurrent attempts
   cannot both win. A loser returns EBUSY or the applicable revoked-access error.
3. Close admission for the old leaf and drain already admitted bounded effects.
   Establish the routing boundary at a complete source-report boundary; invalidate
   old input reservations and queued data. Perform the presentation reset.
4. Publish the child's lease, startup endpoint/default-output binding and runnable
   process in the existing spawn transaction. No allocation, user copy or fallible
   output copy follows this commit. Only the new leaf admits further foreground
   input operations; authorized background output resumes normally.

Preparation failure leaves the lender, queue and presentation untouched. If the
lender dies during preparation, the transaction loses admission and rolls back.
Cancellation after the routing switch is owned by the transaction: either a
child is published or the pre-funded recovery restores a live ancestor. It must
never leave an unpublished child as the input owner. The implementation design
must spell out the lock/publication protocol before coding this transaction.
If backend reset fails after admission closes, publish no child and report the
recovery failure. Restore the lender as UNSYNCHRONIZED only after a successful
reset; otherwise keep the session unavailable for supervisor recovery. Queue
discard and attempted presentation reset at this stage are not rolled back.

Leader exit/fault/cancellation/last-thread exit and explicit parent reclaim use
the REVOKED transition above. Voluntary RELEASE uses RELEASED for the releasing
lease and REVOKED for its live descendants. Both invalidate shared input authority,
wake blocked operations and recover above the ended subtree. A surviving
descendant cannot postpone recovery; it may continue computing, writing through
valid output authority or using unrelated filesystem/IPC capabilities.

Recovery begins when process termination is committed, without waiting for final
handle destruction. Last-thread exit must mark the leader dead before granting
foreground to another process; observing only final object destruction is too
late. Final process completion is not reported before its console recovery has
reached a terminal success/failure result. Use the existing reaper or a funded
deferred continuation for sleeping cleanup, never an interrupt-context walk.

Closing a borrowed handle does not revoke other references. The leader may
explicitly RELEASE its lease early; otherwise process exit or parent reclaim
ends it. Closing a completion handle does not relinquish a loan. The binding
installed for compatibility output is an owned reference, released on process
teardown, and does not prevent leader-death input revocation.

Reclaim/reset is allocation-free. A missing live ancestor leaves the session
without an ordinary foreground owner and wakes its supervisor; it does not
assign input to a random process. Init can create a fresh root lease and respawn
the shell. A failed backend reset leaves the session in a recovery-failed state:
no new foreground presentation/input is advertised as usable. The supervisor
receives a failure result and can retry or diagnose through its separate serial
authority. Device failure must not strand an unbounded syscall or recovery wait.

## Queue and held-state boundaries

Console endpoints expose the existing seat event records and INFO/SYNC semantics
through typed dispatch. They use a restricted internal seat subscription whose
delivery eligibility is the active lease and routing generation. Applications
cannot extract the underlying subscription or create an independent one.
Retain bounded report buffering, whole-report append, overflow indication and
consumer-owned SYNC. Queue capacity is a finite buffering policy, not a limit
on process, lease or handle populations.

The old owner receives no report committed after the transfer boundary. Discard
its unread queue, split-report continuation and pending SYNC/READ reservation.
Suspended parents collect no child-time typeahead. Their next activation starts
UNSYNCHRONIZED; consumers must successfully SYNC before reading. The shell drops
its partial editor/report state, synchronizes and only then draws a new prompt.
A failed synchronization is diagnosed; init may respawn the shell.

Source state continues to update regardless of who is active. SYNC supplies
observed held keys/modifiers without synthesizing presses. The shared userspace
keyboard consumer suppresses keys held at its new snapshot until their release;
lock toggles remain userspace policy. Reports queued before the consumer's SYNC
boundary are discarded by that established contract. Input loss or membership
change forces resynchronization with no navigation/edit action from a partial
report. Preserve the inherited observed-state limitation after silent virtio
transport loss; this architecture does not claim to fix that driver limitation.

## Revocation and concurrent operations

A capability's rights answer what it permits; its applicable authorization domain
and generation answer whether it is still valid. Input operations additionally
check the foreground lease. Output operations check session/output authority,
without requiring foreground ownership. Strong references preserve memory safety,
never authorization after explicit revocation. A revoked authority returns EACCES;
an unknown, closed or wrong-type handle returns EBADF. Background input operations
return EACCES rather than blocking indefinitely until focus returns. INFO/SYNC
that expose live input state and INDICATORS follow that same foreground rule.

Use per-session transition serialization and per-domain operation admission,
not a global kernel execution lock. Existing source -> seat core -> subscription
condition -> task-park order remains intact. Do not acquire a session transition
lock from an input producer. Pin under process-table locks, release them, then
enter object synchronization. No VM acquisition, allocation, waiting for device
completion or user copy occurs under a short condition/spin lock.

An operation validates/copies input and funds staging before requesting effect
admission. A blocked read holds no effect permit. Once data is ready, it validates
and pins resident output memory, rechecks the generation, then admits one bounded
record/copy commit. Copies prepared before admission are tentative under the
existing SYNC rules and confer no successful delivery after losing the recheck.
Do not read from a new owner's queue into an old request.

For output, serialize one bounded accepted write against transition/reset, not
an entire process execution or application document. Writes queued behind that
serializer must recheck authority on admission. A transition closes admission,
wakes/cancels blocked contenders, and waits outside short locks for already
admitted effects to drain before activating the next input owner. Authorized
background writes resume after that reset boundary; their output authority is
not revoked by the input transition. It never waits for
a blocked empty input read, VM fault, userspace action or process exit. Effects
that committed before revocation remain delivered; the kernel cannot retract
data already read by an application. A delayed return can report only that
earlier committed prefix, never events belonging to the next owner.

The same rule covers input READ, INFO/inventory, SYNC snapshots, LED-output
requests, raw-device opens and reads, seat/control creation and capability
grants. Grants staged before revocation must recheck the source domain before
publication. A grant that already committed remains tied to the revoked domain.
Nonwrapping epochs fail closed on exhaustion.

LED requests carry their domain/generation into controller work. Recheck before
issuing a hardware command and drain/cancel an admitted bounded command before
accepting the new owner's policy. A stale queued request must never overwrite
the replacement's indicators. Preserve bounded i8042 timeout/error handling.
Console reset similarly drains pending framebuffer work before enabling the
replacement; a deferred old clear cannot erase its prompt.

## Preventing raw and seat bypass

Move the general authorization-domain portion of M17's gate into M15e. Protect
input before launching ordinary services. Preserve `/devices` discovery and
unrelated VFS operations; seeing an input device does not authorize opening its
event stream or querying live held state.

Require explicit scoped input authority for direct input opens, including
metadata/control-only opens if they reveal live state or permit device effects.
Extend the versioned open request with an optional authority handle. Existing
open descriptors remain valid for ordinary files and non-input devices; a legacy
input open without authority returns EACCES. Input type/capability discovery that
requires a stream is done by init or an authorized diagnostic.

Bootstrap init's existing manager becomes the root of the protected input
domain. It can derive restricted child domains for an explicit diagnostic or
router. Domains have leader-process lifetime and explicit supervisor revocation;
manager/control/subscription/raw-open references and grants retain that domain.
Derivation cannot enlarge the source profile. A diagnostic can be permitted raw
reads and selected controls without console ownership. Such duplication is an
explicit diagnostic exception, never the ordinary application path.

Seat CREATE, BIND/UNBIND, SUBSCRIBE, output, and startup grant acquisition all
check the domain and their existing rights. A consumed subscription cannot
mint/delegate subscriptions merely because its seat ID is known. Keep rejecting
new console/input capability types in IPC attachments until an approved transport
implements the same authorization and revocation checks. Startup grants are the
required M15e transport. Existing raw-device grants must acquire equivalent
checks, rather than becoming an escape through the filesystem-open type.

Scoped domain derivation and recipient process binding use the same private
spawn preparation/commit mechanism as console loans. An independently running
diagnostic or router receives a fresh domain led by that process; merely sharing
a root manager object must not make it immortal. Supervisor revocation invalidates
all derived domains. No new process-global privilege is inherited by default.

At M17, init grants the compositor a fresh consumption-only seat subscription in
such a domain. Ordinary graphical clients get neither seat nor raw authority;
their console grants must not remain an alternate input path while graphical
routing is active. Session control deactivates/revokes text routing before
compositor activation. Replacement revokes the old compositor domain, drains
in-flight work and creates a fresh unsynchronized subscription. M17 still must
qualify these production paths with actual compositor/client replacement. This
preserves its protection goals and does not claim early compositor acceptance.

## Keyboard and pointer routing contract

Route source events before character translation. A foreground boundary applies
to the whole seat: keyboard, pointer motion, buttons and later typed sources.
Source identity, report boundaries, sequence/loss state and synchronization stay
in the existing input model. No global mouse syscall or separate event subsystem
is introduced. Actual pointer types, capability descriptors and device delivery
are implemented and qualified in M16.

Relative pointer motion accumulated for the old owner is discarded on transfer.
The new owner starts at a fresh boundary; no accumulated jump is replayed.
Observed held buttons are state rather than synthetic button-down or clicks.
A consumer must suppress activation/drag initiation from buttons held at SYNC
until release. Absolute coordinates, where supported later, are observed state;
they do not implicitly choose a window or grant focus. Loss cancels userspace
gestures and requires synchronization. Window focus policy remains at M18.

## Output and presentation

Handle-addressed writes reuse call 30's typed I/O dispatch, with zero offset and
the existing bounded console transfer count. Query, clear and status operations
use call 37 typed ioctl; console lifecycle/loan operations get one versioned
console-control entry point. Reads reuse call 29 and seat INFO/SYNC through the
endpoint. Common close remains unchanged. New descriptors follow the native
little-endian u64, size/version, zero-reserved and checked-range conventions.
No user pointers survive the call. Unknown versions/operations follow the
documented EINVAL/EOPNOTSUPP conventions. Final opcode/field tables must accompany
the approved design before implementation; they are not assigned by this draft.

WRITE accepts the established ANSI stream and therefore can change presentation;
PRESENT separately controls explicit clear/reset operations, but is not a promise
that ANSI writes are text-only. Fine-grained untrusted text sanitization remains
the caller's responsibility, including the manual renderer's existing sanitizing.
QUERY reveals geometry/status, not another owner's input or text contents.

Background output can interleave with foreground output, overwrite a prompt,
or alter shared ANSI state, just as foreground writes can. No automatic TOSTOP
policy or output buffering is introduced. Applications needing coherent
multi-write presentation must coordinate their writers. Explicit session/output
revocation still rejects writes; background status alone does not.

At each transfer/recovery, cancel incomplete parser/UTF-8 state, restore default
foreground/background and regular weight, and show the cursor. Preserve visible
text and the cursor's text position; do not promise an alternate screen or saved
style stack. The returning shell begins a clean prompt line. Successful pager
cleanup still removes its status row using the R15D-01 contract; forced recovery
does not attempt to reconstruct arbitrary application content.

Application cleanup remains checked and allocation-free. Kernel reset is the
fallback after termination or input revocation, so the reset boundary clears a
killed program's hidden cursor, active color or parser fragment. Independently
authorized background writers can change that state again afterward; recovery
does not promise exclusive presentation while they write. Track
operation, application restoration and kernel recovery outcomes separately.
Retain the pager's distinct restoration-failure exit status even if kernel
recovery later succeeds. Reset success is sink acceptance, not display readback;
qualifying screenshots and physical observation remain necessary.

Keep boot splash/early console, kernel panic/diagnostics and serial diagnostics
independent of ordinary endpoints. Kernel messages can still disturb visible
application contents and are not claimed to participate in foreground ownership.
Their framebuffer path must preserve or explicitly reset terminal parser/style
state coherently under its existing device serialization. An explicit privileged
serial-diagnostic endpoint may be granted to init/services; ordinary applications
do not gain it through failed console writes. Normal userspace writes have no
fallback that bypasses console authority.

## Legacy interfaces and native program migration

Keep call 0's register/count semantics and call 44's operation decoding, subject
to authority checks. Each process may have an explicitly installed default
console endpoint. Call 0 uses its WRITE right; call 44 uses PRESENT for clear
and QUERY for geometry. Without that binding, required rights, or with revoked
session/output authority, return EACCES. Background status alone does not deny
these output/control operations. They never select a console by global name or
silently use serial.

Add spawn descriptor version 3, extending the current environment-aware version
2 with the console/domain launch plan. Its default-output selection explicitly
names a console endpoint grant slot, or the endpoint created by the foreground
plan. Pin the same endpoint/rights for legacy output; later source-handle close
cannot substitute another object. Append startup version 4 fields for standard
console role discovery, retaining version 3's environment fields. All sizes,
selectors, rights and reserved-field validation belong in the final ABI table.

Retain spawn versions 1/2 and startup versions 2/3 under API-001, with no implicit
console inheritance for legacy launches. Their filesystem/environment/process
behavior remains supported. A legacy caller can still use an explicitly granted
new handle through the native interfaces; compatibility does not recreate old
ambient privilege. In-tree callers migrate to version 3 and explicit bindings.
Keep old decoder tests, plus denial tests for legacy attempts to bypass protection.
Record this security refinement explicitly in the accepted design and reference;
API-001 does not require preserving an ambient-authority vulnerability.

Migrate init configuration/grants, shell input and external execution, keyboard
fixtures, manual pager/geometry helpers, clear/ANSI commands, all native output
runtimes, and C/Rust examples. Remove the shell's temporary seat-control grant
and per-command independent subscription. `man --plain` continues to perform no
geometry, presentation or input operations; writing plain text still requires
an authorized output endpoint. Missing input may select plain fallback when
output is valid; missing output is an output error.

Update the living syscall reference and both C/Rust libraries together, including
legacy adapters, open/spawn/startup versions, rights, register/memory locations,
clobbers, layouts, failure conditions, prefix results and unsafe obligations.
Command metadata and manuals must describe changed behavior from their existing
shared definitions. Advance `config/version.jsonc` to `Milestone 15e` only after
implementation approval, reusing M12c packaging and the early-boot handoff.

## Ownership and resource exhaustion

Fund endpoint/queue/domain/control records and return links before publishing
authority or suspending the current owner. Allocate by available resources,
without fixed population/depth limits. Use iterative domain/lease retirement;
unbounded recursive destruction is unacceptable. Avoid strong cycles among
session, leases, processes and subscriptions by using stable lifetime pins and
explicit unlinking consistent with the existing reference/reaper foundations.
No process pin should delay its own completion forever.

Active input SYNC may need fallible inventory growth. Allocation failure follows
checked application cleanup and lease recovery; recovery itself needs no growth.
Repeated hotplug/loss may prevent successful input synchronization and must not
produce a falsely usable prompt. Backend timeout/disappearance is an explicit
error, separate from ENOMEM, revocation and overflow. Preserve partial-output
counts and committed read prefixes when effects preceded an error.

HANDLE-001 and ALLOC-002 remain due before M17, or earlier if observed lookup
cost/memory pressure triggers them. The recommendation introduces no new IPC
service, so it does not itself claim those workload triggers are met. Measure
loan/grant stress and memory recovery during implementation; bring remediation
forward if evidence warrants it. API-001 stays open for M47b. PAYLOAD-001's
continuing reference/library obligations apply. No debt is closed by this draft.

## Qualification plan after implementation approval

These are proposed checks, not executed results. Use production paths and force
specific races rather than relying on timing or broad test counts.

| Area | Required evidence |
| --- | --- |
| Actual OS integration | Init boots the shell; manuals page with keyboard input; edited commands work afterward; geometry, ANSI, environment, clock, startup and version remain correct |
| Atomic launch | Every preparation allocation failure; invalid descriptors/rights; competing launches; cancellation before/at commit; no runnable child without authority or abandoned foreground |
| Exclusive routing | Suspended shell and surviving child cannot read next-owner events; unread/split reports, held Enter/Shift, loss, two keyboards and empty seat |
| Background I/O | Background WRITE and ANSI output succeed with valid rights; READ fails with EACCES without consumption or stopping the process; input reclaim preserves output authority; explicit output revocation denies writes |
| Retained authority | Shared/delegated handles, nested loans, ancestor death while descendant owns foreground, leader crash/last-thread exit, early RELEASE and explicit reclaim |
| Lease state machine | Every legal transition and denied operation in all four states; B releases/exits with C alive; terminal idempotence and recovery errors; endpoint close versus lease end; regrant B2 without reviving old handles; OFFER cancellation/acceptance races and allocation rollback |
| Concurrent revocation | Force READ/SYNC copy and commit windows, grant publication, raw opens, LED submission/completion and output/reset; no new-owner effects through old domains |
| Bypass prevention | Legacy call 0/44, raw opens by path, metadata/control-only requests, seat IDs, SUBSCRIBE, unsupported IPC attachments and permissive old configuration; authorized diagnostics remain usable |
| Presentation recovery | Kill/fault after hidden cursor, colors, partial ANSI/UTF-8 and pending clear; failed application cleanup; backend reset failure and retry; subsequent prompt pixels |
| Resources | Exhaust memory during construction and active SYNC; reclaim at zero free frames; exact endpoint/domain/queue/handle recovery after reaping; repeated nested loans without fixed ceilings |
| Native ABI | Both C/Rust libraries, new descriptor validation, retained old decoders and explicit denials; plain mode does no input/control |
| Hardware | ThinkPad built-in keyboard, paging and edited prompt recovery, LEDs, normal boot/clock/version, crash/reclaim recovery and founder physical approval |

Use host tests for state/transaction rollback and native guest tests for kernel
authorization and forced interleavings. QMP only supplies hardware transitions
and observes guest output; it cannot implement routing or cleanup for the guest.
Run focused regressions during implementation, then configured formatting/Clippy,
a normal full-system build and one/multiple-CPU QEMU integration before handoff.
Pointer contracts receive design review here; actual pointer delivery remains
unverified until M16. ThinkPad criteria require physical validation and approval.

## Alternative placement of input policy

A dedicated userspace input manager could consume a privileged seat subscription
and distribute events to text clients and, later, the compositor through IPC.
This makes routing policy replaceable and may serve accessibility/global shortcut
policy later. It also requires a service startup/replacement protocol, funded
per-client queues, crash recovery, IPC backpressure and endpoint revocation now.
It cannot replace kernel checks on raw opens, retained capabilities or in-flight
operations, and creates workload pressure relevant to HANDLE-001/ALLOC-002.

The recommended kernel mechanism is narrower: enforce authorized delivery and
lifetime boundaries while leaving text foreground selection in the shell and
later window focus in the compositor. If we choose a separate manager instead,
revise its exact authority, crash/restart and compositor handoff contracts before
approving implementation. There is no implicit commitment to that service through
the current recommendation.

## Approval sequence

Preserve the approved background I/O and lease/endpoint contracts above while
settling the remaining decision-table items. Then complete the exact ABI tables
and spawn/revocation lock/publication protocol against those choices, and review
them with the founder. If accepted, record the approved scope and any required
M17 wording amendment without weakening its gate. **Begin no implementation until
the founder explicitly gives implementation approval.** Subsequent implementation
still requires independent qualification, ThinkPad approval, acceptance and the
Git integration/tag/publication workflow; design approval grants none of those.
