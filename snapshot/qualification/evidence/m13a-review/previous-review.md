# Independent review: M12d — Seats and init input ownership

## 1. Milestone and source state

Review date: 2026-11-14. Implementation branch: `milestone_12d_dev`.
Accepted base: `321ed1b8db54b64989245352b63907e317111880` (`milestone_12c`).
Initial submission: `eba03f2f2a64179a95614b29eb2c8f521da25df6`, runtime at `205bed9`.
Final implementation: `5996f01aa7aa223eef4d92e8b2c54a082db1ad10`.
The initial worktree was clean. Fetch and refreshed remote inspection confirmed
master, origin/master and published peeled M12c equal the accepted base; M12d
was absent. The final implementation is a descendant of that exact base.

Reviewed the complete base-to-final diff: approved proposal/lifetime amendments,
seat ownership/fanout, input integration, task park preparation, handle grants,
read/ioctl dispatch, bootstrap manager, init discovery/service policy, consumer
state/layout, both libraries, syscall reference, build/tooling, guest probes,
reported evidence and handoff. Correction `5996f01` was authored by the separate
implementation agent following R12D-01; the reviewer made no implementation fixes.
Only reviewer report/evidence remained uncommitted after corrected resubmission.
No unrelated source changes were found.

References: VISION.md; MILESTONES.md M11–M13/M15/M17; git_for_ponderosa.md;
docs/ARCHITECTURE.md; M11b input/M11c consumer contracts; M12a spawn and prior
corrections; M12c startup/version handoff; docs/M12d-PREIMPLEMENTATION.md,
docs/M12d-IMPLEMENTATION.md, docs/M12d-CORRECTIONS.md, docs/SYSCALLS.md;
MILESTONE_HANDOFF.md and qualification/debt/.

The founder-approved reference-counted lifetime amendment supersedes explicit
seat deletion/deletion-wakeup requirements. Raw-input enforcement and domain
revocation are explicitly deferred to M17. Neither exception is inferred from
the passing demonstration or development version label.

## 2. Independent validation

[Commands, results and evidence](qualification/evidence/m12d-review/README.md)
include original/final source fingerprints, guest logs, result files, toolchain,
artifact hashes and actual framebuffer captures. Environment: Rust 1.99.0,
Clang 23.1.5, QEMU 11.1.3, q35/multithreaded TCG, 128 MiB, one/four CPUs and
repository-selected OVMF. Final sources were rechecked unchanged after execution.

| Mandatory criterion | Independent result |
| --- | --- |
| Init discovers two keyboards, creates/binds default seat, grants consumption only | PASS on 1/4 CPUs through real virtio devices and guest startup grants |
| Source-attributed aggregation, cross-keyboard modifiers, deferred echo/editing | PASS native assertions and real AB/hello framebuffer checks on 1/4 CPUs |
| Held state before BIND/open; report/binding boundary | PASS exact observed source sequence, both transaction orders, routed suffix; real pre-bind held Shift produces A on other keyboard |
| Direct readers independent; caller-open/control close preserves subscribed lifetime | PASS native production-path checks on 1/4 CPUs |
| Unbind/removal withdraw state; failed binding is transactional | PASS before/after unlink, removal before capture, ENODEV/empty inventory, both competing-seat winners |
| Final-reference retirement, source reassignment and cleanup | PASS report/retirement overlap, EBUSY until unlink, fresh delivery, exact frame/slab recovery |
| Discovery does not grant input; management/subscription/consumption/delegation separation | PASS type/right/invalid-operation checks, reduced manager/control/subscription grants, zero-right delegation denial; no numeric lookup exists |
| Shared grants preserve queue and initial/lost state | PASS shared consumption and pre-grant UNSYNCHRONIZED/OVERFLOWED count/generation preservation with delayed child SYNC |
| Whole-report admission, independent loss, recovery and prefixes | PASS 50+20 rejection preserves backing, fast reader continues, exact-fit 64, repeated loss while already invalid, fitting report cannot clear loss, READ prefix winners |
| SYNC boundary/commit correctness | PASS exact suffix, membership/removal/terminal/cancellation before-versus-after commit, output fault/overlap, multipage funding rollback |
| Blocking/wakeup/cancellation/reservation integration | PASS 13 controlled schedules with actual park states and exact runnable publications; real READ/SYNC contention; queue/reservation cleanup |
| Resource exhaustion and no-allocation operations | PASS create/bind/subscribe/seat-grant spawn sweeps, 70-source snapshots, successful read/unbind/final retirement with allocation disabled, 1/16/64-reader cancellation |
| Init replacement and no-keyboard behavior | PASS actual respawn/partial old input/held Shift and empty boots on 1/4 CPUs; separate authorized-manager fixture retains old subscription across fresh consumer SYNC |
| Version configuration/package/kernel splash agreement | PASS config/version.jsonc and packaged snapshot agree; exact Milestone 12d glyphs on 1/4 CPUs; final restored snapshot checked |
| Defined interfaces and both wrapper libraries | PASS source/reference/library comparison and real C/Rust guest probes |

Final committed correction was independently executed with
`python3 tools/qualify_m12d.py --cpus 1` and `--cpus 4`. All five modes per CPU
passed: native (guest exit 33), held-before-bind, normal two-keyboard console,
actual init respawn and empty seat. Final `just test` passed 23 Rust and 40 Python
tests; `just fmt`, configured `just lint`, explicit seat-tests-only Clippy with
`-D warnings`, and `just build` passed. Standalone Rust wrapper/probe formatting
passed during initial review; those files are unchanged by the correction.
The reviewer visually inspected final four-CPU held-input and version captures;
the harness independently checked exact version and console glyph pixels.

Four-CPU M11b, M11c, M12a and IPC regressions passed independently on the initial
submission with guest exit 33: direct input/transport/loss/lifetime, consumer
editing/growth/removal, spawn/grants/rollback/publication, and nested VM/GRAPH
wait/cancellation/FIFO. Selected M12c delay/failure boots passed with actual C/Rust
reporting, version checks and retained failure diagnostics. Normal filesystem and
shared IPC services also passed in the final real-console boots. Correction adds
opt-in hooks/tests, a test-only init gate, documentation and equivalent explicit
SYNC guard release; it invalidates none of those preserved regression results.

The initial combined one-CPU command passed native checks then failed at sandboxed
QMP startup. The three graphical modes subsequently passed with socket access.
That failed combined command is retained and not claimed as a complete pass.
Implementation-side failed fixtures were inspected and disclosed: unsigned thread
exit-status comparison, pausing with VM ownership, insufficient test stack, wrong
inherited errno expectation and a Clippy issue. Final independent execution uses
the committed corrected fixtures, not those failed attempts.

The [required-check map](docs/M12d-CORRECTIONS.md#required-coverage-map) was checked
against actual assertions and independently observed results. Native injection
controls timing/source reports/allocation through production mechanisms; real
QEMU keyboard demonstrations separately establish the user-visible capability.
The retained-old-reference test is a production-API manager fixture, not a claim
that the consumption-only init service can delegate its handle. The actual init
respawn demonstrates its own fresh-subscription behavior. Fixed fixture populations
and a funded test-thread stack do not impose production resource ceilings.

Full inherited CPU/RAM qualification, every init scenario and every M12c version
variant were not repeated because unchanged cases retain accepted evidence.
No physical ThinkPad execution is claimed: the founder-approved M11–M14 QEMU-only
schedule retains physical integration at M15. Raw-input protection/revocation is
not claimed before M17. No mandatory M12d criterion remains unverified.

## 3. Findings

### R12D-01 — Missing required controlled qualification: resolved

Initially **blocking**. The [initial review](qualification/evidence/m12d-review/initial-review.md)
records exact missing coverage and locations: payloads/seat_probe.c:56–110,
payloads/seat_service.c, kernel/src/seat.rs qualification and tools/qualify_m12d.py.
The approved design's required-test section expressly called for controlled park,
assignment, lifetime and commit schedules. Aggregate waiter-count and sequential
checks did not establish them. Missing seat-grant rollback, pre-start stream-state
and allocation-disabled successful-operation coverage also left required evidence
incomplete. This was a demonstrated validation gap, not an asserted runtime defect.

Returned to a separate implementation agent. Commit `5996f01` supplies the focused
fixtures and coverage map. The reviewer inspected the new hooks, assertions,
reported failures and final diff, then independently reran all updated M12d modes
and required host checks. Both CPU counts passed the new schedules and exact
reclamation checks. **R12D-01 is closed; no blocking finding remains.**

Review feedback corrected fixture issues before resubmission: no wake publication
under the queue condition, isolate reservation contention after releasing VM,
assert exact BIND source sequences and routed suffix, preserve already-overflowed
state across grant publication, and cover all three new grant kinds. These are
implementation-agent changes, independently reviewed here.

The malformed-read fixture prompted explicit documentation of inherited call-29
errors. Unsupported flags/version remain EOPNOTSUPP; nonzero offset or non-record-
multiple length is EINVAL. This preserves the design's specific reuse of the
existing read descriptor, clarifying its broader generic error summary. It does
not change the kernel ABI or require wrapper edits. No founder decision is needed.

No additional demonstrated production defect or consequential nonblocking defect
was found. Previous M12a publication corrections remain intact and the focused
process/IPC regressions passed. Existing multi-CPU console line interleaving remains
the previously disclosed diagnostic limitation; it did not prevent input/version
pixel validation.

## 4. Architectural review

Verdict: **conformant with observations**. No consequential architectural departure
or decision requiring founder approval remains within seat capability management,
aggregation, init ownership, shared parking and affected interfaces.

Owner/core/queue separation avoids a source-to-owner cycle. Controls and
subscriptions retain owners; cores retain FIFO backing, not readers. Reader
retirement unlinks before owner release. Final owner teardown detaches source
links before reassignment; in-flight pins preserve concurrent-close semantics.
Existing fallible slab/segmented storage and iterative retirement are reused.
There is no new source/reader population limit.

The management serializer is private to an owner and precedes source -> core ->
queue condition -> task park. Holding it through unbind provides stable binding
ownership; producers never acquire it. Unrelated seats are not globally serialized.
Source/core traversal is preemptible; short queue steps are bounded by funded
capacity. Wake publication follows condition unlock. Allocation and user copy
occur outside source/core serialization. SYNC retains VM ownership while
reacquiring core/queue for commit; no reverse core-to-VM acquisition was found.
Qualification observes these boundaries without changing normal admission policy.

The 64-record queue is the approved buffering policy matching the maximum report,
not an arbitrary population ceiling. Whole-report admission and latched
invalidation retain backing while reserved; SYNC discards only through its captured
boundary and preserves the complete suffix. Exclusive reservation ownership and
queue position encode the operation state without an exposed token. Monotonic
identities/generations prevent reuse/ABA. Inventory and consumer buffers grow
fallibly. Linked scans have population-dependent cost, including repeated
notification scans; current workloads establish no unacceptable cost or earlier
debt trigger requiring a different index for this milestone.

Management, subscription creation, consumption and delegation are distinct checks.
There is no numeric-seat lookup or named-object publication path for these kinds.
Bootstrap manager authority is not recreated by executing init. Shared startup
grants preserve object identity/reduced rights; IPC export rejects the new kinds.
Raw opens remain permissive, so this milestone does not establish input isolation.
The approved M17 plan covers raw authority, retained/shared handles, deactivation
versus data-copy/commit, grant publication and fresh compositor replacement.
Checking only future opens would not satisfy that gate. General ACLs/login are
not prematurely required.

M13 can reuse the same seat stream. Pointer/touch drivers extend the common event
model; keyboard inventory flags do not claim those classes already work. No
material unjustified departure from established engineering practice was found
within the reviewed scope, and no unrelated subsystem redesign is required.

Calls 29/37/38/42 were compared with the living reference and C/Rust libraries:
registers, descriptor layouts, counts/handles, tentative output, rights/type checks,
error conditions and copy-exhaustion mappings agree. Existing wrappers preserve
RCX/R11, memory/flags clobbers and Rust lifetime/exclusive-output requirements.
Calls 13/27 and existing raw-input operations retain their established contracts;
new routing/ownership uses them without changing those wrapper layouts.

## 5. Technical debt

FS-001 remains due before M13; HANDLE-001 and ALLOC-002 before M17; FS-002 before
M23, with their documented earlier workload triggers. Reviewed workloads establish
none of those earlier triggers. DEVICE-001, PAYLOAD-001, ELF-001 and other resolved
records retain their dispositions. The standing syscall-reference/both-library
obligation was applied independently of PAYLOAD-001 closure.

Raw authority/revocation has an explicit approved M17 gate in the milestone/seat
design. It is not an undisclosed deficiency or a new postponement. R12D-01 was
resolved now rather than deferred as debt. No blocking debt is due; no new debt
record or relevant debt-register change is necessary. Existing deadlines are not
weakened. No remaining blocker exists.

## 6. Overall verdict

**accepted**. The final implementation satisfies the amended milestone contract,
mandatory demonstrations and controlled validation. The blocking evidence gap is
resolved by independently reviewed and executed corrections. Relevant regressions
pass, required approvals are recorded and applicable debt obligations are met.
This accepts M12d only; it claims neither physical qualification nor M17 security
enforcement, and does not begin the next milestone.

## 7. Publication

This report is finalized before integration, tagging and publication. The accepted
mainline commit will be the review-record commit containing this report and
independent evidence, fast-forwarded from milestone_12d_dev to master with no
implementation changes. Annotated tag `milestone_12d` must identify that exact
accepted commit. Existing tags must remain unchanged.

Remote publication has not occurred at report finalization. Publish only master
and milestone_12d atomically, then verify remote master, annotated tag object and
peeled target, plus the absence of unintended ref changes. Record the exact
accepted commit/tag and remote result in the final reviewer handoff outside this
immutable report. Do not amend or retag the milestone to append push status.
