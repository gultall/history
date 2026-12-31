# M12a R12A-03 wake-publication correction evidence

Branch: `milestone_12a_dev`; accepted M11c base:
`986e15eb01eb1b24618f4cbb11db22c1113ae1aa`. Reviewed submission:
`cea8102aa5162a4f88c52f49e57b153fffa5c411`; independent corrective review:
`7cb2d7e086aaaa0fe0f25d4126ac0518b5169f83`. The review report and all older
archives are unchanged. See the [corrective report](../../../docs/M12a-R12A-03-CORRECTION.md)
for investigation, ownership/locking analysis, interface/debt audit and handoff.

## Exact source correspondence

All 17 command records in `runs/commands.jsonl` succeeded on clean
`5145b05176a7b7e4b6e1bc8bb46aa81a16067ea7`. `runs/source-state.json`
fingerprints 138 actual source/build inputs during that clean execution.
The handoff commit adds documentation/evidence and clarifies only the negative
driver's module docstring. `source-state-handoff.json` records all final input
fingerprints: 137 unchanged, one docstring-only difference; parsed Python ASTs
match with module docstrings removed. Guest binaries, fixtures, assertions,
build inputs and all driver logic match the clean executed correction. No run
is relabeled as execution on a later commit.

`command-runner.py` records exact commands, start times, exit statuses, source
state and ambient main-checkout image/kernel hashes. Negative runs build in
independent temporary clones: their own guest image/firmware hashes and source
mutation are in their `cpu4.json`, patch and `result.json`; ambient hashes in the
outer command record are not their negative guest hashes. The root image was
not mutated by any negative run. Image-producing commands in the main checkout
ran sequentially; only independent negative clones overlapped with init runs.

## Observed results

| Executed check | Result |
| --- | --- |
| `just test` | PASS: 22 Rust / 36 Python tests |
| `just fmt` | PASS |
| `just lint` plus init-tests Clippy | PASS: all configured profiles, warnings denied |
| Public process API, 1/4 CPUs, 128 MiB | PASS: exit 33, 21.534 / 11.846 guest seconds |
| Completion-lock, registration-lock, timer-lock mutations | PASS means rejected: expected notification-condition assertion and guest exit 35 in each clone |
| Existing second-load mutation | PASS means rejected: actual boundary 7 publication followed by 35-second lost-wakeup timeout |
| Actual init, 17 selected cases per CPU count | PASS: 34 boots; complete case/argument lists in commands.jsonl |
| Inherited system qualification, 1/4 CPUs, 128 MiB | PASS: exit 33, 61.371 / 38.620 guest seconds; four-CPU host overlap 1.991, VM overlap 2.699 |
| Full normal image build and 1/4-CPU default-init keyboard demonstrations | PASS: actual completed hello and edited AC, 8.060 / 8.450 guest seconds; normal image restored |
| Physical ThinkPad / M12c version display | Not performed; not due at M12a under the approved schedule |

`process/` contains original public-call results, serial and stderr. Its tests
cover the retained single-read fix at controlled registration boundaries,
immutable result/deadline ordering, timed cancellation and all prior termination
modes, VM output races, partial allocation rollback and exact reclamation.

`runs/negative-{completion,registration,timer}/` contains the patch moving
publication before that outer unlock, expected-failing guest results, raw
captures, driver interpretation and build log. The assertion checks the API
precondition even for an empty WakeBatch; these tests do not claim every mutant
executed a scheduler-queue acquisition or had to deadlock. Before this detector,
the preceding review's positive runs passed the original unapproved nesting;
that prior evidence is preserved separately. `runs/negative-second-load/`
retains the existing controlled lost-wakeup regression and its required timeout.
Expected-negative guest failures are not reported as positive exit-33 passes.

`init/` retains all 34 actual configurations, results, serial/stderr and
framebuffers. Selected cases exercise normal/abnormal terminal results, fatal
observation at all four controlled boundaries, minimum/default/long respawn,
zero-child timer parking, equal/multiple deadlines, retained grants, monitor
exhaustion, replacement failure, and the real alternative configuration.
Expected-fatal init boots were observed and host-stopped. Guest init performs
parsing, selection, service launch and policy; host runners only configure and
observe it. The previous 37-case pair is not represented as rerun here.

`runs/preservation-cpu{1,4}/` retains each full original manifest, result and
log, including source/image/firmware provenance and vCPU measurements. It
exercises shared wake/park/cancel consumers, VM/OOM, nested IPC/VM, attachments,
loader/VFS/device and synchronization preservation with the new assertion enabled.

`normal/` retains default-init real keyboard demonstrations. These normal guests
were observed and stopped by the host; result returncode null is not an exit-33
claim. The four-CPU editing image was visually inspected: hello, AC and service
success appear, alongside the disclosed concurrent diagnostic interleaving.
`normal-image.json` and `runs/normal-payload-inventory.json` identify the restored
normal image, kernel and nine-program inventory, without service_probe.
Normal builds omit both qualification and init-tests instrumentation.

## Preservation and integrity

Log/stderr and decoded framebuffer text bytes are gzip-compressed without modification. All 42 framebuffer
PPMs were converted losslessly to PNG and compared pixel-for-pixel;
`framebuffer-conversions.json` preserves original PPM hashes, dimensions and RGB
hashes. Original results keep their actual build paths; referenced PPMs resolve
to corresponding PNGs here. `runs/environment.json` records tool versions.
`SHA256SUMS` fingerprints all archived files except itself.

Previous wait/publication/cancellation/deadline evidence cannot establish the
corrected implementation and is superseded for those paths by the new runs.
Unchanged parser/error-injection/ABI and unrelated focused keyboard qualification
remain inherited from prior independent review, with unchanged source inputs;
they were not all executed again. No historical archive was overwritten. No
known newly required QEMU check remains unverified; evidence sufficiency,
finding disposition, debt closure and milestone acceptance belong to the
independent reviewer. No physical validation, merge, milestone tag, remote
publication or next-milestone implementation is claimed.
