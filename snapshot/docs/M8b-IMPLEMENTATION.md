# M8b implementation contracts

Local implementation; independent review and physical preservation pending.

Calls 18/19 now publish/open mutexes (type 1) and semaphores (type 3) through the
existing directories, immutable rights ceilings and publication bindings. No new
syscalls or descriptor/register layouts are introduced. Both language libraries
expose the supported types and acquire/release rights. Calls 9–16 retain their
layouts and error meanings; the living reference describes cross-process use.

Mutex/semaphore state and wait queues use one IRQ-safe condition lock per object.
Completion state remains under the owning process lock. Handle lookup pins the
object, then drops the process lock before any condition operation. Conditions reuse M8a's always-enabled depth/VM-order assertions. No condition
lock spans VM access, allocation, sleeping or runnable publication. Acquire/release
locking preserves application memory ordering; unrelated objects remain concurrent.

Mutex owner identity is a pinned live Task, unique system-wide. Each ownership
retains an object reference; its intrusive link is separate from condition data
and protected by the owner's short ownership lock. Acquisition takes condition,
then ownership, then park. Handoff detaches the old owner before taking the new
owner's locks and commits list linkage and identity under the new owner's park
lock. Cancellation is recorded per member under that same park lock; grants skip
ineligible candidates rather than testing the releasing process's state.

Before draining owned mutexes, retirement permanently closes admission under the
park lock, even without prior cancellation. It selects/pins an object under the
ownership lock, drops that lock, takes the condition and revalidates ownership,
then detaches under ownership. No inverse ownership-to-condition edge exists.
The drain restores interrupts between objects and finishes before completion is
published. Ownership references cannot escape the final drain. Park handshake
resets never clear cancellation/admission closure. Semaphore grants use the same
eligibility interlock; an earlier grant consumes a permit even if cancellation
subsequently wins. Death never manufactures semaphore permits.

Names/handles/waits/ownership retain independent references. Unlink, closing a
publisher handle, publisher death and directory teardown cannot revoke a peer's
object. Mutex death is terminal abandonment; republishing a new object is the
recovery mechanism. Pinned synchronization waits have no endpoint-style last-handle
shutdown. Resources remain bounded by fallible page allocation and handle identity
space, without new population ceilings. Acquire/release/abandonment allocate no
memory; publication/open reuse M8a's transactional provisioning and rollback.

Qualification and observed results are recorded in `qualification/evidence/m8b/`.

The normal coordinator pipelines two jobs and checks distinct transaction IDs,
every squared result and the exact sum. Workers acquire the named mutex, acquire
the named service permit, exchange request/acknowledgement/result through ordinary
M8a endpoints, then unlock and return the permit. The next mutex owner may wait
for its predecessor's permit release. Userspace performs all application
coordination; no shared mappings, kernel transactions or host-generated work.

M8b's exactly-once publication instrumentation exposed a nearby parking window:
`park` used to reenable interrupts before consuming Woken. A timer could republish
that already resumed continuation. Woken is now cleared under the park lock with
IF still masked, before restoring caller flags. The same intrinsic park protocol
is retained; cancellation and grant qualifications cover both publication paths.

Qualification includes C probes in independent processes and a focused Rust
named-object wrapper payload, exact-frame publication/open rollback, reduced
rights/types/stale errors, zero-frame acquisition/release, FIFO peers with one
cancelled process, Parking cancellation and repeated termination, cancelled
releasers granting live peers, publisher death with peer ownership, owner-handle
close/death with a foreign waiter, reopened abandonment, consumed semaphore
permits across death, and directory teardown with pinned waits.

Deterministic retirement tests complete an unscheduled candidate with/without a
prior ownership grant and no cancellation request, then reject direct, lock and
try-lock admission. On SMP, an actual unlock pauses after old-owner detachment
before attachment while a second CPU completes the synthetic, unscheduled
candidate through the real reaper completion path. The opposite ordering pauses
after attachment, lets retirement close admission, then releases the condition
so retirement must drain the committed ownership. These are mechanism tests,
separate from the real ring-3 demonstration; synthetic candidates are retained
by the test until both CPUs finish and are never resumed. Every drain checks
empty ownership and no late owner, and teardown restores exact frame baselines.

Linked-in payloads/private startup grants remain existing M0/M8a scaffolding until
the ELF loader/spawn milestones. ELF command metadata/manual generation starts
at M14, so no command-definition artifact exists to update. No timeout, robust
mutex recovery, shared user mapping or message attachment API is introduced.
BOOT-001, VM-001, FB-001 and PAYLOAD-001 remain independently resolved; their
relevant regressions and standing reference/both-library obligations are retained.
The M6/M7 sharing restriction is removed here; no new debt closure is claimed.
