# Independent corrective review: M12a — Userspace init and explicit process spawning

Review date: 2026-11-13. Overall verdict: **changes required**.
Architectural verdict: **conformant with observations**, for the approved design;
the implementation's lock-contract departure R12A-03 remains blocking.

## 1. Milestone and source state

- Branch: `milestone_12a_dev`; expected acceptance tag: `milestone_12a`.
- Accepted base: `986e15eb01eb1b24618f4cbb11db22c1113ae1aa` (M11c).
- Reviewed final implementation: `cea8102aa5162a4f88c52f49e57b153fffa5c411`.
  Final guest source is `61e89b3`; `0ae69de` changes the negative-test driver;
  `cea8102` adds handoff/evidence. Corrective commits also include `67f639d`
  and `957c116`. The working tree was clean throughout guest execution.
- Prior rejected submission: `d32d857`; prior independent report: `69b555c`.
  That report remains in Git history and its evidence archive is unchanged.
- Fetched `origin/master`, local `master`, and peeled annotated `milestone_11c`
  agree with the accepted base. Remote lookup found no `milestone_12a` tag.
  Initial sandbox SSH configuration access failed; the approved unsandboxed
  fetch/lookup succeeded. No remote mutation was attempted.
- Complete base-to-submission diff: 1,082 files, 23,122 insertions, 742 deletions,
  predominantly retained qualification evidence. Reviewed the actual process,
  task/reaper, grants, VM startup, ELF plan/cursor, init/parser, ABI/startup
  migration, normal consumers, fixtures and runners. Re-examined the integrated
  implementation as well as the corrective diff. No unrelated source work or
  implementation correction was introduced by this reviewer.

Authorities: VISION.md engineering/development requirements; MILESTONES.md
M10–M12d and M15; git_for_ponderosa.md; docs/ARCHITECTURE.md; the founder-approved
M12a-PREIMPLEMENTATION.md; M6/M8 synchronization and ownership contracts;
M10 loader contracts; SYSCALLS.md; M12a implementation/correction documents;
MILESTONE_HANDOFF.md; prior review and applicable debt records. No applicable
AGENTS.md was found. Physical integration is deferred to M15 by the approved
M11–M14 schedule. OS-version maintenance begins at M12c, not M12a.

## 2. Independent validation

Evidence: [corrective re-review archive](qualification/evidence/m12a-rereview/README.md).
All positive guest runs used clean `cea8102`, without reviewer instrumentation.
The negative regression mutates only an isolated temporary clone. Environment:
QEMU 11.1.3, q35, multithread TCG, qemu64 with NX/FXSR/SSE/SSE2, 128 MiB,
repository OVMF selection; Rust 1.99.0, Clang/LLD 23.1.5. Original per-run
commands, image/firmware hashes, logs, configurations and lossless framebuffer
captures are retained. Image-producing commands ran sequentially; the isolated
negative clone has independent build/image paths.

| Independently executed check | Result |
| --- | --- |
| `just test` | PASS: 22 Rust and 36 Python tests, including parser/keyboard sanitizer checks and counted ELF scans |
| `just fmt`; standalone wrapper/process rustfmt | PASS |
| `just lint`; `init-tests` Clippy; standalone wrapper Clippy with unsafe-documentation lint | PASS |
| `python3 tools/qualify_m12a.py --cpus 1`; `--cpus 4 --no-build` | PASS, exit 33; 21.604 / 12.439 guest seconds |
| `python3 tools/qualify_m12a_negative.py --output /tmp/m12a-review-current/negative` | PASS: defective two-read registration rejected by controlled guest timeout at boundary 7 |
| `python3 tools/qualify_init.py --cpus 1`; `--cpus 4` | PASS: all 37 cases on each CPU count, 74 boots |
| `python3 tools/ponderosa.py qualify --single --cpus 1 --ram 128`; four-CPU counterpart | PASS, exit 33; 60.816 / 41.215 guest seconds |
| `python3 tools/qualify_m11c.py --cpus 1`; `--cpus 4 --no-build` | PASS, exit 33; 33.985 / 35.679 guest seconds |
| `python3 tools/ponderosa.py build`; `qualify_m11c.py --normal --cpus {1,4} --no-build` | PASS; normal image restored; default services and real keyboard editing observed |
| ThinkPad / M12c version consistency | Not due for M12a; neither is claimed as validated |

The inherited SMP run measured actual host vCPU overlap 2.005 and VM overlap
2.468. Expected-fatal init boots were observed and host-stopped; they are not
normal exit-33 runs. Normal guests were likewise stopped after observation.
The reviewer viewed the one-CPU alternative configuration and four-CPU normal
editing framebuffers. The latter shows init-launched filesystem/IPC services,
shared-synchronization success, `hello` and edited `AC`. Concurrent diagnostics
can interleave, as now accurately disclosed. The restored inventory excludes
service_probe; normal build does not enable init-tests.

Mandatory acceptance coverage and assertion review:

- **Native spawn/grants:** real VFS ELF loading; child-local mutex, semaphore,
  endpoint, directory and device-open handles; shared object/open identity;
  independent-open isolation; reduced rights, amplification/invalid/unsupported
  rejection, omitted authority and receiving-program slot rejection. Controlled
  source-close winners, last RECEIVE preservation, parent termination around
  publication, and sibling close/child completion before spawn returns pass.
- **Arguments/rollback:** both C and Rust children inspect zero argc, argv[0],
  sentinel, empty/space/UTF-8/non-UTF-8 strings and large argument/grant arrays.
  Parent input release and post-commit parent exit preserve child strings.
  Allocation-prefix sweeps include 300 grants, RECEIVE authority first, multipage
  descriptor/startup storage and an 8,193-byte argument. Every failed spawn
  asserts no child entry and exact frame/slab/authority recovery. Real exhaustion
  and loader allocation failures also pass.
- **Immutable waits:** controlled completion before/during/after registration,
  distinct simultaneous results, input-index precedence, completion after timeout
  selection, repeated/concurrent observers and duplicate entries pass. Output
  release/remap/final-copy VM exclusion and selected-result cancellation retain
  terminal observability. The 520-entry watcher/signal/timer failure sweep and
  armed-timer cancellation restore exact baselines. Last-thread status and retained
  completion cleanup are covered through public calls.
- **Actual init:** default and alternative guest directories, sorted selection,
  shared binaries, long names, ignored files/directories, schema/authority errors,
  disappeared and unreadable files, measured partial-file cleanup, job-list failure,
  missing/unreadable directory and empty/all-invalid sets pass. Every policy,
  zero/nonzero/crash/OOM outcomes, monitor exhaustion, critical init exit/crash/OOM/
  last-thread exit, minimum/default/long respawn delays, equal/multiple deadlines,
  retained grants and initial/replacement spawn failure pass on one/four CPUs.
  Forced fatal completion before polling, after polling, during construction and
  after publication yields the specified zero/one replacement. Actual prepare-park
  counts establish sleeping zero-child timer waits. Trace assertions prohibit
  overlapping replacements and launches after observed fatality.
- **Preservation:** the inherited pair covers affected VM/demand/commitment/OOM,
  loader/VFS/device, IPC/attachments, synchronization, nested waits and reclamation.
  Focused and normal keyboard runs cover real input, line growth, allocation/loss
  recovery, cancellation/removal and existing user-visible demonstrations.

The correction's criterion-to-command map was checked against
M12a-PREIMPLEMENTATION.md:584–648 and actual fixture/assertion code. Guest injected
EIO/EACCES exercises production init error handling; it is not evidence of a
physical storage failure. Equal-deadline and fatal-order barriers arrange guest
states; actual init executes selection, spawning and policy. None of these host
runners substitutes for guest process functionality.

Submitted evidence audit: all 137 final source fingerprints and 519 archived
checksum entries match. All 74 submitted init results report passing clean-source
runs; final guest source correspondence is valid. Failed intermediate fixtures
remain explicitly historical. This review reran the changed wait-dependent checks
rather than relying on those claims. No additional RAM/CPU matrix or duplicate
standalone IPC run was needed; the inherited pair covers the affected IPC cases.
No mandatory QEMU check remains unexecuted. Passing checks do not resolve the
source-level architecture/interface violation R12A-03.

ABI audit: compared calls 1/7/38/39/40, startup v2, grant ordering, register/memory
locations, sizes, clobbers, error conditions, lifetime and VM-copy requirements
against kernel dispatch, SYSCALLS.md, both wrapper libraries and the common entry
shim. Public C/Rust callers pass; no legacy fixed startup-record reader remains.
The corrective single-load fix changes no ABI, errno or descriptor contract, so
unchanged public reference/wrappers for that fix are justified. Fixture call 0x151
is absent from production builds. PAYLOAD-001 closure does not waive this audit.

## 3. Findings and disposition

### R12A-01 — resolved: completion-registration lost wakeup

The condition-locked single read now chooses complementary outcomes: notify if
complete, otherwise link the watcher. A publisher racing the pending read must
subsequently acquire the condition and notify the link. An already-complete read
increments generation before the park check. This removes the prior gap without
polling or a population cap. Independent indefinite SMP waits pass at boundaries
7–10; timeout boundary 11 and paired publication boundary 12 also pass. Restoring
the second read in a separate clone reaches publication at boundary 7 and hangs
until the harness rejects it at 35 seconds. The regression detects the old defect.

### R12A-02 — resolved: missing approved qualification

The expanded actual guest fixtures and independent executions above cover the
previously omitted grant/wait allocation failures, publication/output races,
argument readers, init errors/OOM and controlled supervision windows. R12A-02 is
resolved for this submitted source. Changes needed for R12A-03 will require the
affected wake/deadline/cancellation checks to run again; unaffected evidence may
be retained with source correspondence.

### R12A-03 — blocking: notifications publish while holding condition locks

`kernel/src/process.rs:74–86` holds `Completion.condition` across the call to
`Signal::notify`. That helper drops only its own signal-state guard, then calls
`WakeBatch::publish` at `process.rs:112`. For an armed blocked waiter, `wake()`
claims a publication token and `publish()` acquires `dest.queue` at
`kernel/src/task.rs:1237`. The timer worker follows the same path while holding
the global `TIMERS` guard (`process.rs:464–471`). Thus queue acquisition and wake
IPIs occur before the outer completion/timer condition is released.

This violates the explicit `WakeBatch` calling contract (`task.rs:1190,1225`)
and the founder-approved [M6 design](docs/M6-DESIGN.md), lines 129–134:
“Publish outside condition locks and do not nest them with run-queue locks.”
M12a's approved parent-state/park/run-queue exception is specifically the bounded
spawn publication transaction (M12a-PREIMPLEMENTATION.md:527–570). It does not
authorize this additional notification nesting. M12a-IMPLEMENTATION.md:127–129
describes the new order but is not approval to change the established invariant.

**Consequence:** scheduler-queue contention and wake IPIs extend the completion
or global timer-list critical section; the shared scheduler interface's lock
precondition is false. No deadlock, lost wakeup or failing ordinary guest is
claimed from this finding. The demonstrated defect is an unapproved lock-graph
and interface-contract departure, not a speculation that tests must hang. It
predates the corrective commits and was overlooked by the previous review.
Passing runtime tests do not authorize that departure.

**Required correction:** claim notifications into a caller-owned WakeBatch under
the protecting locks, release the outer completion/TIMERS guard, then publish
and restore interrupt flags. Keep IF clear from claim through publication and
preserve publication-token ownership. Do not move raw signal-pointer use outside
its lifetime protection. Audit every notify caller and preserve the single-load
registration fix. No new global lock, allocation or polling is needed. Add focused
coverage/assertion for the outer-lock release boundary and rerun affected process,
negative, init deadline/fatal-ordering and cancellation checks. If retaining the
new lock order is proposed instead, it needs explicit founder approval and a
consistent shared contract; this review grants no exception. Corrections belong
to the implementation agent on `milestone_12a_dev`.

### N12A-01 — resolved documentation observation

The handoff/implementation now correctly say that buffering reduces fragmentation
but does not make even a short framebuffer line atomic. Independent captures
continue to show bounded interleaving. No renderer redesign is required here.
Accepted M11c findings remain resolved; no unrelated subsystem redesign is requested.

## 4. Architectural review

Verdict: **conformant with observations** for the approved architecture, subject
to correcting R12A-03 before acceptance. Kernel bootstrap launches only critical
init; userspace owns service policy; public spawn reuses VFS loading, process-local
handles and ordinary reclamation. The native ABI can support M13 without a
parallel shell-only launch mechanism. No broader redesign or new founder decision
is necessary to restore the existing wake-publication contract.

Reviewed parent-state -> caller-park -> run-queue commit admission, private
construction and rollback, grant/RECEIVE lifetimes, immutable results, watcher and
timer cleanup, VM-copy exclusion, critical-init handling and the supervisor state
machine. Fallible preparation precedes publication; no allocation/user copy occurs
between completion-handle linkage and runnable insertion. No new arbitrary
process/argument/grant/wait ceiling or global execution lock was found. The timer
list protects shared timer membership and is scanned preemptibly, with disclosed
population-dependent latency. R12A-03 unnecessarily couples its condition lock to
scheduler publication and must be corrected.

ELF headers are scanned once using a forward cursor; fallible segment nodes and
iterative merge sorting reject overlapping page extents, and mapping reuses the
validated plan. The usize-bit sort bins reflect addressable node counts, not an
arbitrary population cap. The approved 100 ms restart floor and 256-byte console
chunk are deliberate policy/interface bounds. HPET bootstrap, static ELF, no
reload/dependency graph, and deferred seat/raw-input authority remain accurately
bounded. No material departure beyond R12A-03 was identified in this scope.

## 5. Technical debt

ELF-001 is due at M12a. Its scanner/cursor/plan remedy is independently verified
by inspection, counted-read tests and loader/allocation-failure regressions. The
register remains open pending acceptance of M12a; this rejected submission does
not establish an accepted debt closure.

FS-001 remains due before M13; FS-002 before M23; HANDLE-001 and ALLOC-002 before
M17 or their earlier concrete performance/pressure triggers. These runs establish
no earlier trigger. Closed prior debt is not reopened. R12A-03 is a current blocker,
not deferred debt. No new deferred-debt record or other debt-register change is
necessary for this disposition; no blocker is waived to permit publication.

## 6. Overall verdict

**changes required**. The prior lost-wakeup and missing-qualification findings
are resolved, and all independently executed mandatory QEMU checks pass. However,
completion/timer wake publication violates an established approved lock invariant
and the shared scheduler API contract. Return R12A-03 for implementation correction
and resubmission. This is neither provisional acceptance nor authorization to
start M12b. No implementation correction was authored by this reviewer.

## 7. Publication

**Not published.** No integration into master, annotated milestone_12a tag or
remote push occurred. Local and fetched remote master remain accepted M11c at
`986e15eb01eb1b24618f4cbb11db22c1113ae1aa`. There is no accepted M12a mainline
commit or tag to report. This report and its evidence are committed only as local
review records on the implementation branch. The normal image is restored.
