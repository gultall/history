# Independent review: M12d — Seats and init input ownership

## 1. Milestone and source state

Review date: 2026-11-14. Implementation branch: `milestone_12d_dev`.
Accepted base: `321ed1b8db54b64989245352b63907e317111880` (`milestone_12c`).
Initial submitted tip: `eba03f2f2a64179a95614b29eb2c8f521da25df6`;
runtime inputs at `205bed9`. The initial working tree was clean. Escalated fetch
and remote inspection confirmed master, origin/master and the peeled published
M12c tag equal the accepted base; no M12d tag was published.

Reviewed the complete base-to-submission diff: proposal/approval/lifetime
amendments, seat ownership and fanout, source integration, task park preparation,
handle grants, read/ioctl dispatch, bootstrap manager, init discovery and service
policy, consumer layout/state, C/Rust libraries, syscall reference, build/tooling,
qualification payloads, evidence and handoff. The changes are scoped to M12d.

References: VISION.md engineering requirements; MILESTONES.md M11–M13/M15/M17;
git_for_ponderosa.md; docs/ARCHITECTURE.md; M11b input and M11c consumer contracts;
M12a spawn and prior corrections; M12c startup/version contracts;
docs/M12d-PREIMPLEMENTATION.md, docs/M12d-IMPLEMENTATION.md, docs/SYSCALLS.md;
MILESTONE_HANDOFF.md and qualification/debt/.

The founder-approved reference-counted lifetime amendment supersedes explicit
seat deletion/deletion-wakeup requirements. Raw-input enforcement and domain
revocation are explicitly deferred to M17. Neither exception is inferred from
the passing demonstration or development version label.

## 2. Independent validation

[Independent commands and evidence](qualification/evidence/m12d-review/README.md)
include source hashes, guest logs, result files, toolchain/platform and actual
framebuffer captures. Initial executions used the submitted source, rechecked
unchanged after all checks. QEMU q35/multithreaded TCG, 128 MiB, one/four CPUs.

| Required capability | Initial independent result |
| --- | --- |
| Init discovers two keyboards and grants consumption-only default seat | PASS on 1/4 CPUs; real virtio devices and guest startup grants |
| Correct cross-source modifiers, deferred echo and editing | PASS on 1/4 CPUs; AB and hello framebuffer glyphs |
| Direct readers independent; source/control close preserves subscribed lifetime | PASS native checks on 1/4 CPUs |
| Unbind/disappearance withdraw state; later source reassignment | PASS sequential native checks on 1/4 CPUs |
| Rights/type checks and shared startup queue identity | PASS existing C/Rust/native cases; expanded grant-state checks pending R12D-01 |
| Whole-report overflow and selected SYNC/READ copy races | PASS existing native cases on 1/4 CPUs; complete required race matrix pending R12D-01 |
| Constructor/bind rollback; multipage inventory; terminal counters | PASS existing allocation sweeps, 70-source snapshots and terminal checks |
| Cancellation and exact resource reclamation | PASS 1/16/64 readers with allocations disabled; forced boundary coverage pending R12D-01 |
| Real init respawn and empty seat | PASS on 1/4 CPUs; retained-old-reference coverage pending R12D-01 |
| Version configuration/package/kernel splash agreement | PASS on 1/4 CPUs: config/version.jsonc, packaged snapshot and exact Milestone 12d glyphs |
| Defined API and both libraries | Reviewed against dispatch, layouts, rights, errors, safety and clobbers |
| Approved deterministic concurrency/negative matrix | INCOMPLETE: R12D-01 |

`just test` passed 23 Rust and 40 Python tests. Workspace and standalone wrapper/
probe formatting, configured Clippy and seat-tests-only Clippy passed. Four-CPU
M11b/M11c/M12a/IPC regressions all passed with guest exit 33 and inspected results.
Selected M12c delay/failure boots passed, preserving real reporting, version
checks and visible failure diagnostics; the default full image was restored.
Normal filesystem and shared IPC services also passed inside the real console
boots. The reviewer visually inspected the captured four-CPU console and splash.

The initial combined one-CPU M12d command passed native checks then failed at QMP
socket startup under the sandbox. The three graphical modes were subsequently
run with required socket access and passed. The failed combined command is
retained and is not described as a complete pass. No production fix was made by
the reviewer.

Full inherited CPU/RAM qualification, every init scenario and every M12c version
variant were not repeated because unaffected behavior retains accepted evidence.
Physical ThinkPad execution was not performed or claimed: the founder-approved
M11–M14 QEMU-only schedule retains physical integration at M15. Missing mandatory
controlled schedules are explicitly listed below; ordinary concurrent runs and
source-level reasoning do not substitute for their execution.

## 3. Findings

### R12D-01 — Required controlled race and negative qualification is incomplete

**Blocking; returned to implementation for correction.**
Authority: docs/M12d-PREIMPLEMENTATION.md:635–686 explicitly requires these focused
checks, including both race winners and named park/publication boundaries.
Affected tests: payloads/seat_probe.c:56–110, payloads/seat_service.c,
kernel/src/seat.rs:863–1049 and tools/qualify_m12d.py.

The submitted suite establishes useful results but does not execute the full
approved set. Concrete examples:

- The 32-reader test waits for an accumulated registration count then posts input.
  It does not force or observe each before-registration, linked-before-trap and
  BLOCKED schedule. The cancellation helper similarly observes the counter,
  rather than both handshake/commit winners. Reservation-release and terminal
  notification schedules are not individually forced. Existing task hooks are
  not armed by this seat suite.
- Assignment/binding/unbinding/disappearance/last-reference retirement are mostly
  sequential. There is no controlled two-seat assignment race, nor both report/
  binding publication orders and removal-before-capture coverage. The held-Shift
  test opens its binding handle before posting Shift, unlike the required
  no-open-reader starting-state case.
- SYNC tests pause after capture for a later report or overflow; READ tests pause
  around copy/commit for unbind. They do not cover the specified SYNC membership/
  removal and terminal transitions on both sides of commit, explicit overlapping
  shared READ/SYNC ownership, or cancellation at commit admission.
- The spawn test shares an already synchronized queue. It does not prove delayed
  child startup preserves UNSYNCHRONIZED/OVERFLOWED state or sweep spawn failure
  with the new seat object kinds. Generic M12a grant sweeps do not exercise the
  new ownership edges. Actual respawn exits the old consumer without retaining
  a diagnostic old subscription reference.
- Allocation-disabled process cancellation passes, but does not establish the
  separately specified successful zero-memory read/unbind/last-close paths.

Consequence: important new fanout, lifetime, reservation and scheduler integration
boundaries lack mandatory validation evidence. This is a demonstrated coverage
gap, not a claim that an unobserved deadlock or memory defect has occurred.

Required correction: add focused production-path probes and safe timing hooks,
map the entire approved test list to actual assertions/results, and execute the
missing schedules on one/four CPUs as applicable. Hooks must not wait while
holding short locks or with interrupts disabled. Observe park states, committed
prefixes, generations, retained references, exact reclamation and runnable
publication, rather than merely adding PASS strings. Independently re-review
new commits and rerun affected cases. Unaffected expensive regressions need not
be repeated. Requirements may only be reduced by explicit founder approval.

No additional demonstrated production defect was found in the initial source
review. Previous M12a notification/publication corrections remain intact, and the
focused process/IPC regressions passed. Existing non-atomic multi-CPU console
line interleaving remains the previously disclosed diagnostic limitation.

## 4. Architectural review

Verdict: **conformant with observations**, subject to completing R12D-01.
No consequential architectural departure requiring a founder decision was found
within seat capability management, aggregation, init ownership and affected APIs.

Owner/core/queue separation avoids a source-to-owner reference cycle. Controls
and subscriptions retain owners; cores retain queue backing, not readers. Reader
retirement unlinks before owner release. Final owner teardown detaches source
links, permitting reassignment without reviving a retired owner. In-flight pins
preserve concurrent-close semantics. Existing fallible slab and segmented storage
are reused, with iterative retirement and no new source/reader population cap.

The management serializer is private to an owner and precedes source -> core ->
queue condition -> task park. Holding it through unbind is a reasonable concrete
implementation of stable binding ownership; producers never acquire it. Unrelated
seats are not globally serialized. Source/core work is preemptible; short queue
steps are bounded by funded capacity. Wake publication follows condition unlock.
Copy/allocation occurs outside source/core serialization. SYNC commits while
holding VM ownership and reacquiring core/queue; no reverse core-to-VM acquisition
was found. Tests must still substantiate the required boundaries.

The 64-record queue is the approved buffering policy matching the maximum report,
not an arbitrary population limit. Whole-report admission and latched invalidation
retain backing while reserved; SYNC discards only through the captured boundary.
An exclusive active reservation and queue position encode operation ownership
without requiring a separately exposed token. Monotonic identities and generations
avoid reuse/ABA. Inventory and userspace buffers grow fallibly.

Management, subscription creation, consumption and delegation are checked
separately. There is no numeric-seat lookup. Bootstrap manager authority is not
recreated by executing init. Shared grants preserve identity and reduced rights;
IPC export rejects these kinds. Ordinary raw opens remain permissive, so this
milestone does not establish input isolation. The M17 design identifies raw-open,
retained/shared grant, revocation/commit and compositor-replacement obligations.
No general ACL or multi-user mechanism is required early.

M13 can consume the same seat stream. Pointer/touch drivers will extend the common
event/source model; the current keyboard inventory flags do not claim those
classes already work. Linked traversal has population-dependent cost, including
repeated notification scans; no present workload establishes an unacceptable cost
or an earlier existing debt trigger. No additional indexing architecture is
required for this milestone without evidence.

Calls 29/37/38/42 were compared with the living reference and C/Rust libraries:
registers, descriptor sizes/fields, returned counts/handles, tentative output,
rights/type checks, error conditions and copy-exhaustion mappings agree in the
reviewed paths. Existing raw syscall wrappers preserve RCX/R11, memory and flags
clobber contracts. Rust wrappers state lifetime/exclusive-output obligations.
The remaining concern is focused execution coverage, recorded in R12D-01.

## 5. Technical debt

FS-001 remains due before M13; HANDLE-001 and ALLOC-002 before M17; FS-002 before
M23, with their documented earlier workload triggers. Initial M12d checks do not
establish those triggers. DEVICE-001, PAYLOAD-001, ELF-001 and other resolved
records retain their dispositions. The standing syscall-reference/both-library
obligation was applied independently of PAYLOAD-001 closure.

Raw authority/revocation has an explicit approved M17 gate in the milestone and
seat design. It is not an undisclosed deficiency or a new postponement. R12D-01
is blocking now and is not deferred as technical debt. No relevant debt-register
change is currently necessary; no existing deadline is weakened.

## 6. Overall verdict

**changes required** at the initial submission. Core demonstrations and selected
regressions pass, but R12D-01 leaves mandatory validation incomplete. An
implementation agent is preparing corrections; this report does not accept that
unreviewed work. Final corrected commit review and independent execution remain
required before any acceptance decision.

## 7. Publication

M12d has **not been published**. No integration, milestone_12d tag or push has been
performed. Accepted master remains M12c. Only a fully reviewed and accepted
corrected implementation, together with the finalized review report, may be
fast-forwarded, annotated and atomically published under git_for_ponderosa.md.
