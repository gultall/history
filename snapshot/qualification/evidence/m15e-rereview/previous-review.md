# M15e independent milestone review

## 1. Milestone and source state

**M15e — Proper console and input handling.** Review date: 2026-11-17.
Implementation branch: `milestone_15e_dev`. Accepted base:
`e3fa98d1b2a2c5e35402d22ec6977e1d49ea4ba1` (annotated `milestone_15d`).
Reviewed submission: `d07aa0cd0c27c507d220681c61546ee2c4c34ee2`.
The initial tree was clean. Successful `git fetch origin --tags` confirmed
master and origin/master still equal that base; `milestone_15e` is absent.
Four design commits and ten implementation/evidence commits follow the base.
Runtime source equals checkpoint `7844eaa`.

Authorities read: VISION.md engineering/development requirements; MILESTONES.md
M15e, M15d prerequisites and M16/M17 obligations; git_for_ponderosa.md;
docs/ARCHITECTURE.md; approved M15e-PREIMPLEMENTATION.md; M15e-IMPLEMENTATION.md
and hardware procedure; MILESTONE_HANDOFF.md; SYSCALLS.md, C/Rust bindings,
previous M15d review and applicable debt.

Review concentrated on console/session/loan state, input domains and queues,
process publication/retirement, handle metadata lifetime, framebuffer reset,
init/shell/pager/runtime migration and supporting tests. The diff inventory
against master contains 183 files, including evidence. This is a rejected review
checkpoint, not a claim that every affected invariant has been qualified. No
unrelated subsystem redesign or production correction was made by the reviewer.

## 2. Independent validation

Commands, transcripts, fingerprints, captures and reproduction details:
[independent evidence](qualification/evidence/m15e-review/README.md).

| Executed check | Result |
| --- | --- |
| `cargo test -p ponderosa-core` | 47 passed |
| Python suites: man, keyboard consumer, init config, version, M15d capture assertions | 26 passed |
| `just test-shell test-shell-history test-environment test-shell-variables` | Passed, including sanitizer-backed failure checks |
| `just fmt` | Passed |
| `just lint` | Passed, including console-tests feature |
| `just qualify-m15e` | Passed on retry: fixture 1-CPU virtio, fixture 4-CPU PS/2/no HPET, normal 4-CPU virtio |
| `python3 tools/qualify_m12a.py --cpus 4` | Passed, QEMU exit 33 |
| `python3 tools/qualify_m12a.py --cpus 4 --ipc` | Passed, QEMU exit 33 |
| Reviewer last-thread-exit reproduction, 4 CPUs | **Failed required recovery invariant; R15E-01 reproduced** |
| Submitted evidence manifest | All 104 entries match |
| Submitted runtime versus final submission | No runtime/config/tool changes after code checkpoint |
| `git diff --check` | Passed |

The first QEMU attempt failed before boot because the sandbox denied its Unix
QMP socket. It is retained as an infrastructure failure. The permitted retry
completed all three profiles with exit 0. QEMU used q35, TCG, OVMF and 128 MiB;
exact commands and tool versions are archived.

The guests boot real init/shell and execute native programs through VFS, process,
console and input interfaces. QMP supplies key transitions and observes output;
it does not implement guest authority, routing or rendering. Observed successes
include nested shells, editing, environment isolation, clock, plain manuals,
pager navigation/return, no replay in the exercised typeahead burst, background
output/input denial, retained terminal endpoints, fresh offers, ancestor
exit/release, explicit process-termination recovery, launch/OFFER allocation
sweeps, zero-frame reclaim, real QEMU OOM and exact resource recovery in the
submitted scenarios. Expected UD2 recovery and immediate prompt/status pixels
passed. Successful examples do not establish the missing races below.

config/version.jsonc and packaged build/version.jsonc both identify **Milestone
15e**. Pixel assertions passed in all three profiles. The reviewer visually
inspected the new normal splash and post-pager prompt. The development label is
consistent; it is not evidence of acceptance.

Physical evidence is the founder's recorded ThinkPad approval in
qualification/evidence/m15e/physical/founder-confirmation.md. Its explicit
exception for `/tests/console_probe oom` is accepted as a founder-authorized
qualification change, also recorded in MILESTONES.md. Physical OOM is **not
passed**; VM-002 remains due before M21 acceptance. No new physical run, per-step
transcript, image readback or photograph was obtained by this reviewer. Existing
approval does not preapprove the forthcoming lifecycle correction.

Remaining mandatory gaps are R15E-02. Historical native M12d seat qualification
was not run because it uses incompatible authorization assumptions. Unrelated
full-system matrices and the exact USB-wrapper smoke were not independently
rerun at this rejected checkpoint. Their implementation reports are not
relabeled independent results. Further acceptance execution is deferred pending
corrections and usable focused coverage. No mandatory check is waived.

## 3. Findings

### R15E-01 — Blocking: last-thread exit still depends on VM reclamation

Locations: kernel/src/task.rs:897 (call 7), :431 (`destroy`), :1202
(`reaper_entry`); kernel/src/threads.rs:190 (`complete`), :256 (last member).
The approved design explicitly includes last-thread exit in leader-death
revocation and requires recovery when termination commits, independently of
final destruction (docs/M15e-PREIMPLEMENTATION.md:368).

Call 1 and faults call `Process::terminate`, mark `Life` dead and enqueue funded
I/O recovery immediately. Call 7 only records status and retires the task.
Last-member detection, `Life=false` and `recover_process` occur in
`Process::complete`, reached by the VM reaper **after** `remove_thread_stack`.
An unrelated retired task holding up that reaper therefore prevents an already
exited foreground leader from losing its lease and prevents ancestor recovery.
Retained/delegated authority also continues to observe a live leader until that
delayed bookkeeping executes.

The independent reproduction extends only the diagnostic C payload; kernel and
production libraries are unchanged. Using the existing VM-guard/sibling barrier,
terminate the original victim and verify its recovery, then spawn another
foreground child which announces readiness and exits its sole thread via call 7.
For a one-second observation interval the parent's lease remains SUSPENDED.
Release the unrelated VM-reaper barrier: the child completes and the parent's
lease becomes ACTIVE. Captured guest output:

```text
REVIEW last-thread recovery before VM reaper FAIL: parent still SUSPENDED
REVIEW last-thread recovery after releasing VM reaper PASS
CONSOLE C FAIL line=193
```

This is a controlled dependency failure, not a throughput claim. The guest
returns to shell after releasing the barrier. The patch, artifact hashes, QEMU
command and serial transcript are archived. The temporary payload edit was
restored byte-for-byte; it is not a production fix.

**Required correction:** track thread exit admission sufficiently early to
commit leader death when the last executable thread exits, and enqueue funded
I/O recovery without waiting for VM reaping. Preserve races with thread creation,
simultaneous exits and process-wide termination, completion ordering, and
allocation-free interrupt-safe scheduling. Do not move sleeping cleanup into
interrupt context or report process completion before teardown. Add the
blocked-reaper regression and multiple-thread/creation-exit coverage. The
implementation agent owns this correction.

### R15E-02 — Blocking: mandatory authority/transition qualification is incomplete

Locations: tools/qualify_m15e.py; payloads/console_probe.c;
payloads/input_authority_probe.c:32; kernel/src/console_tests.rs;
qualification/debt/QUAL-001.md. Compare the approved qualification table in
M15e-PREIMPLEMENTATION.md and MILESTONES.md's M15e demonstration.

The submitted suite has useful production-path coverage, but omits required
checks:

- Console loans carry rights 63. The probe checks denial of a zero-right grant
  without DELEGATE; it does not successfully delegate a READ-bearing console
  endpoint and verify withdrawal of that retained shared authority on handoff.
- The diagnostic-domain probe creates an **unbound seat**. It checks post-revoke
  denial and parent independence, but supplies no input to that subscription and
  forces no READ/SYNC copy/commit windows. Sending `ready` before a read does not
  establish that the read parked before revocation.
- No M15e test drives existing input copy/commit checkpoints around revocation,
  or coordinates revocation with raw-open/grant publication and LED work. The
  new hooks coordinate VM/allocation pressure, not those authority windows.
  Compiling historical race hooks is not execution.
- Deselection/reselection, explicit session-output withdrawal and backend
  recovery failure/retry have no executed cases in the submitted matrix. These
  are approved current transitions, not M17-only compositor requirements.

Thus the ordinary demonstration does not establish the required retained/
delegated authority, in-flight revocation and failure-boundary invariants.
R15E-01 also demonstrates why process termination cannot stand in for every exit.

**Required correction:** supply focused native tests with real populated queues
and controlled production commit windows. Exercise shared console endpoints,
stale READ/SYNC across handoff, raw/seat revocation during publication and LED
work, and specified session/recovery failure states. Assert no next-owner
consumption, documented prefix/errors, no stale effects, correct reset/admission
and exact cleanup. Run on one/multiple CPUs and relevant LED backend. Migrating
the old suite is an option, not a prescribed implementation. Record remaining
mandatory gaps rather than treating QUAL-001 as a waiver. Independently rerun
this coverage before acceptance.

### R15E-03 — ABI consistency: undocumented errors for extraneous fields

Locations: kernel/src/console_session.rs ATTACH and RECLAIM validation;
docs/SYSCALLS.md call-45 descriptor contract. The reference promises EINVAL for
extraneous fields. ATTACH with nonzero rights instead returns EBUSY through its
combined check; RECLAIM with nonzero rights returns EACCES through its combined
identity/rights check. This is established by source inspection, not a separately
executed guest case. Rust descriptor tests cover version/reserved fields, not
these operation-specific fields.

Correct the checks or document justified precedence, and add focused payload
assertions. Keep both libraries consistent. This is a local discrepancy needing
no architectural decision, but the mandatory living-reference consistency check
is not yet satisfied. Resolve before acceptance with the blocking work.

Previous R15D-01 restoration remains intact in independent post-pager capture
assertions. No prior finding is silently reopened or closed by implementation
claims.

## 4. Architectural review

Architectural verdict: **conformant with observations** for the selected design;
the implementation remains unacceptable because of the findings above.

Approved kernel routing placement is followed. Session/endpoint/controller
roles, stable leader records, scoped domains, immutable parentage, explicit
output bindings and loans provide a reasonable foundation for M16/M17. Legacy
decoding remains under API-001 while ambient authority is intentionally removed.
The pointer contract covers whole-seat boundaries, discarded relative motion and
held-button suppression; delivery remains M16 work. No consequential new design
departure requiring founder approval was identified in the reviewed scope.
R15E-01 needs implementation of the existing contract, not a new decision.

Construction is fallible and largely funded before publication. Queues reuse
the established bounded transport; no arbitrary global process/lease/domain
ceiling was added. Session serialization protects shared presentation and
foreground state; input-family gates do not serialize all kernel execution.
Reader-owned registrations and metadata-only return slots address concrete
cycle/VM-lifetime hazards. The separate I/O worker is justified by independence
from VM teardown, but call-7 admission currently defeats that property. Passing
zero-frame recovery and allocation sweeps establish only the tested paths.

Shared retirement changes justify the independent process/IPC regressions.
Corrections require corresponding concurrency review; a global execution lock or
arbitrary live-thread ceiling is unsuitable. Existing handle scans remain
relevant to HANDLE-001. No new scaling guarantee or earlier debt trigger was
established by these tests.

Syscall review compared open/spawn/startup/console layouts, rights and dispatch
with Markdown and both bindings. Register/clobber conventions remain the native
ABI. C/Rust construction sizes agree with kernel 56/128/96/64-byte forms; native
payloads exercise both languages. Implementation-only retirement changes need no
new wire structure. This does not waive R15E-03 or R15E-02 behavior coverage;
PAYLOAD-001's ongoing maintenance obligation remains after its historic closure.

## 5. Technical debt

VM-002's founder-approved physical OOM exception and M21 deadline remain intact.
HANDLE-001/ALLOC-002 remain due before M17 or earlier measured-pressure triggers;
FS-002 before M23; ENV-001/002/003 before M27; API-001 before M47b. No measured
earlier trigger or relevant reopened closed debt was established.

QUAL-001 accurately identifies obsolete qualification assumptions. Deferring that
historical harness is acceptable only with equivalent mandatory coverage; it
cannot defer R15E-02. Restore it before relying on its results again; resolve its
remaining input-authority/replacement coverage gap no later than M17 acceptance,
consistent with that existing qualification gate. The register is clarified.

R15E-01–03 are current corrections, not accepted deferred debt. No blocking defect
is deferred to permit publication. No debt is closed and no additional
speculative debt record is needed.

## 6. Overall verdict

**changes required**. Standard integration and selected regressions pass;
existing founder physical approval includes an explicit OOM exception. However,
independent execution demonstrates a last-thread-exit recovery failure, and
mandatory authority/failure qualification and ABI consistency remain incomplete.
Return R15E-01–03 to the implementation agent on milestone_15e_dev. Review new
commits and rerun affected checks before reconsidering acceptance. No production
correction or next milestone is undertaken by this reviewer.

## 7. Publication

**Not accepted; not integrated; not tagged; not published.** Master and fetched
origin/master remain `e3fa98d1b2a2c5e35402d22ec6977e1d49ea4ba1`.
There is no milestone_15e tag. This local review/evidence checkpoint is not an
accepted milestone and must not be pushed. No remote write was attempted.
