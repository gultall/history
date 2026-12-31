# M12a R12A-03 corrective implementation

This is a corrective continuation of **M12a — Userspace init and explicit process
spawning**, on local `milestone_12a_dev`. Accepted M11c base:
`986e15eb01eb1b24618f4cbb11db22c1113ae1aa`; reviewed submission:
`cea8102aa5162a4f88c52f49e57b153fffa5c411`; independent review record:
`7cb2d7e086aaaa0fe0f25d4126ac0518b5169f83`. The reviewed implementation,
previous correction commits, review report and historical evidence are preserved.
The initial working tree was clean, with no subsequent correction or ambiguous
changes. After fetching, local master, origin/master and peeled milestone_11c
still agreed with the accepted base. No merge, tag, push or next-milestone work
was performed.

## Finding R12A-03

Root cause: Signal::notify owned and immediately published its local WakeBatch.
Its completion-finish, already-complete registration and deadline-worker callers
retained their outer Completion.condition or TIMERS guard across that call.
Dropping only the signal-state guard could therefore acquire a scheduler queue
and send wake IPIs inside the outer critical section, contrary to the approved
M6 rule and WakeBatch precondition. This was a lock-contract violation; ordinary
guest failures or deadlock were not required to establish it.

Correction commit `5145b05176a7b7e4b6e1bc8bb46aa81a16067ea7` changes all three
callers in kernel/src/process.rs. Each owns a stack-local WakeBatch, disables
interrupts before acquiring the outer condition, claims notifications under the
outer condition and signal lock, drops the outer guard, publishes the batch,
and only then restores IF. Signal::notify now only increments generation and
claims into its caller's batch. The condition-locked single COMPLETE observation
from R12A-01 is preserved. tick already followed the required split and is unchanged.

Signal pointers and Watch/TimerNode storage are accessed only under their
existing lifetime-protecting lock. No raw signal or node pointer is carried
outside it. After unlock, the batch exclusively owns any claimed task publication
token. Cancellation cannot enqueue that token independently. No fallible step,
blocking, allocation, new execution lock or polling intervenes before publication.
The per-wait signal, immutable completion, timeout decision, allocation and cleanup
rules are unchanged. Notification traversal remains preemptible between bounded
steps; production bookkeeping adds no persistent resource or population limit.

Fixture images track the three outer notification-guard lifetimes with an IRQ-
protected per-CPU depth (kernel/src/arch.rs and process.rs). WakeBatch::publish
(kernel/src/task.rs) asserts IF is clear and depth is zero before publication,
including empty batches. The real lock/RAII guard still provides exclusion and
restoration. All depth storage and checks are omitted from production images.
This focused detector tracks notification sites, not every kernel condition.

The negative driver now supports completion-lock, registration-lock and timer-lock
mutations, each moving publication across precisely that outer unlock in a
separate temporary clone. They reproduce the forbidden edge and must trigger
the detector, even when a particular batch has no quiescent waiter. The previous
independent review already established that the old positive suite accepted
source containing these edges; this detector supplies explicit negative evidence
without claiming the original defect had to hang. The existing second-load
mutation continues to require a controlled boundary-7 lost-wakeup timeout.

## Interfaces, architecture and debt

The implementation contract in docs/M12a-IMPLEMENTATION.md now specifies claim,
unlock, publish and IF restoration, including raw-pointer and publication-token
lifetimes. Reviewed calls 38/39/40 against docs/SYSCALLS.md and both
payloads/lib/gultall.h and gultall.rs: layouts, registers, errno, rights, terminal
ordering, finite deadlines, VM-copy guarantees and wrapper safety obligations
remain consistent. This is an internal locking correction; no public reference
or wrapper edit is required. Both language callers are exercised by the process
suite. Fixture calls remain absent from production builds.

R12A-01 and R12A-02 were resolved by independent review at 7cb2d7e; their fixes
remain present and relevant regressions are rerun. N12A-01's documentation stays
accurate: buffering does not make framebuffer lines atomic. MILESTONE_REVIEW.md
is untouched; only the independent reviewer can change finding disposition.
ELF-001's submitted remedy remains pending acceptance/independent disposition;
no debt is independently closed. FS-001, FS-002, HANDLE-001 and ALLOC-002 retain
approved triggers; this correction establishes no earlier trigger or new debt.
There is no disputed finding or founder decision outstanding.

## Executed verification and qualification impact

All final runs used clean correction commit `5145b05`. The separate
[evidence archive](../qualification/evidence/m12a-r12a03/README.md) retains
17 successful command records, original results and source/image fingerprints.
Expected-negative guest failures are successful negative tests, not positive
guest passes. Expected-fatal init boots and normal demonstrations were observed
and host-stopped; neither is reported as an exit-33 qualification run.

| Actually executed | Result |
| --- | --- |
| `just test` | PASS: 22 Rust / 36 Python tests |
| `just fmt` | PASS |
| `just lint`; additional `init-tests` Clippy profile | PASS, all configured warnings denied |
| `tools/qualify_m12a.py --cpus 1`; `--cpus 4 --no-build` | PASS, exit 33; 21.534 / 11.846 guest seconds |
| `tools/qualify_m12a_negative.py` default and each of the three `--defect ...-lock` modes | PASS: second-load timeout at published boundary 7; each forbidden publication detected by its expected assertion and guest exit 35 |
| `tools/qualify_init.py --cpus {1,4} --case ...` | PASS: 17 selected cases each, 34 actual guest boots |
| `tools/gultall.py qualify --single --cpus {1,4} --ram 128` | PASS, exit 33; 61.371 / 38.620 guest seconds |
| `tools/gultall.py build` | PASS: full normal image restored |
| `tools/qualify_m11c.py --normal --cpus {1,4} --no-build` | PASS: default-init services and real input/editing, 8.060 / 8.450 guest seconds |

All Python tools above were invoked with `python3`. Exact arguments/timings are
in the archive, including the complete selected-case list: parse_order,
fatal_zero, nonzero_crash, service_oom, all_completed, respawn_zero,
respawn_default, respawn_long, equal_deadlines, multiple_deadlines, race_before,
race_after, race_construct, race_publish, restart_fatal, retained_grant and
replacement_failure. These cover ordered fatal observation, terminal outcomes,
zero-child timer sleeping, minimum/default/long restart deadlines, simultaneous
and unequal deadlines, retained authority and replacement failure. Public process
tests additionally rerun controlled registration boundaries, simultaneous/input-
order results, post-timeout completion, output/VM races, all termination modes,
armed timer cancellation, allocation failure and exact reclamation. The inherited
pair covers affected scheduler wake/park/cancel, nested IPC/VM waits, attachment,
loader, VFS/device and synchronization invariants. Actual four-CPU vCPU overlap
was 1.991 and VM overlap 2.699. The normal four-CPU editing capture was visually
inspected: default service output, hello and AC appear, with the already disclosed
concurrent diagnostic interleaving.

Old wait/publication/deadline/cancellation results are superseded for corrected-
path claims by these reruns. Prior immutable archives remain historical. Unchanged
parser/error-injection, argument/startup ABI and unrelated keyboard-device coverage
from the preceding independently verified submission is retained; the entire
37-case init suite and unrelated focused keyboard suite were deliberately not
rerun. Their source inputs are unchanged. This is a selective qualification
continuation, not a claim that every historical command ran again.

No known newly required QEMU check remains unverified. The reviewer determines
evidence sufficiency and acceptance. Physical ThinkPad validation was unavailable
and not performed; the approved M11–M14 QEMU-only schedule defers it to M15.
M12c version-display maintenance is not due at M12a. Existing timer population-
dependent latency, scheduler granularity and diagnostic interleaving remain
limitations; this correction changes none of those contracts.

## Repository handoff

Local corrective sequence: `5145b05` (production correction, detector, negative
modes and contract documentation), then the final handoff/evidence commit
identified in the submission response and branch tip. That final commit changes
documentation/evidence plus the negative driver's docstring only; all executable
guest code and test-driver logic match the clean execution commit. Both execution
and handoff fingerprints are retained, with the one docstring-only difference
identified explicitly. The intended final state is a clean working tree on
`milestone_12a_dev`, with accepted master still at M11c.

The correction appears ready for independent re-review. R12A-03's formal
resolution, milestone acceptance, integration, tagging and remote publication
remain exclusively the independent reviewer's responsibility. No next milestone
is started.
