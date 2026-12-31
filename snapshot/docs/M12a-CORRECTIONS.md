# M12a corrective implementation

This records the earlier R12A-01/R12A-02 correction. Independent re-review at
`7cb2d7e` resolved those findings and raised R12A-03. See the
[latest corrective report](M12a-R12A-03-CORRECTION.md) and its separate evidence
archive for that continuation. The historical results below are preserved.

This continues **M12a — Userspace init and explicit process spawning** on local
`milestone_12a_dev`, based on accepted M11c
`986e15eb01eb1b24618f4cbb11db22c1113ae1aa`. The reviewed submission is
`d32d85780f188622a16cbcc177d02a69d898795f`; independent review is preserved at
`69b555c`. Neither the review findings nor their disposition have been changed.
Executable correction/evidence commit identities and observed results are recorded
in the [correction archive](../qualification/evidence/m12a-corrections/README.md).
The original handoff and both original evidence archives remain historical records.

## R12A-01: completion registration

Root cause: `finish` release-publishes COMPLETE before taking the condition lock.
Two independent COMPLETE reads in registration allowed pending/complete outcomes
to skip both notification and watcher linkage. The condition now protects a
single observation and complementary outcomes: notify the signal if complete;
otherwise link an unlinked watcher. A publisher that races the pending read must
subsequently acquire that condition and notify the link. A publisher that wins
the read causes a generation increment before the park check. Existing generation,
arming and scheduler park/cancellation protocols are unchanged. No polling, new
execution lock, population limit, ABI or terminal-result ordering was introduced.

`process_tests::registration` provides opt-in guest barriers before the read,
between the read and linkage, after linkage while locked, and after unlocking.
Real child exits and the production reaper publish completion. The parent uses
a non-reaper home CPU and children use different CPUs, allowing publication while
the condition masks local interrupts. These are actual indefinite public waits,
not an extracted host model. A fifth barrier forces completion after timeout
selection: that call must time out and the next call must observe completion.
A paired release outside the condition lock waits for two distinct completions
before the next decision and asserts input-index precedence. Waiting for that
second publication while holding the first completion's condition would stall
the single reaper when it drains the first list; an intermediate fixture did
that and was corrected, with the failed clean-source run preserved. Existing already-ready/expired-deadline tests
remain. `qualify_m12a_negative.py` reintroduces the second read in a temporary
local clone and requires the controlled guest fixture to be rejected by timeout.
It does not change this checkout or the independent review reproduction.

## R12A-02: missing qualification

Root cause: the initial allocation sweep had no grants, wait allocations were
not injected, and available timing examples did not force the approved event-loop
windows. The added tests use production construction, VFS, allocators, grants,
waits, terminal publication and init policy. The host supplies configuration and
observes output; it does not implement policy or terminal outcomes.

Process qualification now sweeps every failing allocation prefix with 300 grants
and an 8193-byte argument. RECEIVE authority is installed first, followed by 299
mutex grants. Both descriptor and child grant arrays span pages. Every failure
asserts ENOMEM, no child entry, exact frames/live-slots/slabs after reap, and the
original endpoint's receiver-authority count. Success is reaped and checked too.
A separate 520-entry duplicate wait sweep reaches input backing, signal, every
watcher and timer allocation; every error preserves exact baselines and immutable
completion. Timed cancellation with/without a child exercises armed timer removal.

Additional public-call cases force child completion and sibling handle close
before spawn returns, retain a selected completion across parent cancellation,
release/remap output before final validation, and block a sibling's VM release
behind the actual final-copy VM guard. C and Rust children independently inspect
argc zero, argv[0], sentinel, empty/UTF-8/non-UTF-8 strings and multipage/many
arguments; parent input is released after copying and before publication, and a
parent exits after commit with string arguments. Receiving-program tests reject
missing/extra/wrong-type/overprivileged slots. Device grants separately exercise
read authority and WRITE|CONTROL authority; the existing read-only ioctl denial
is retained.

Init failure tests execute `scan`, `read_service`, `parse_service`, `free_service`
and the actual guest VM allocator. Opt-in wrappers inject allocation failure after
partial per-file storage and at job-array growth; the per-file test measures exact
mapped-byte and kernel frame/slab recovery before a later valid service launches.
A disappeared file is actually unlinked after enumeration. Unreadable candidate
and directory cases inject EIO/EACCES at the guest filesystem syscall boundary;
the ramfs permission model cannot naturally create an unreadable file for init.
These are injected read failures, not claims of physical-device read errors.

`init-tests` is an opt-in normal-boot kernel fixture feature, separate from the
qualification controller. It provides syscall 0x151 only in fixture images:
barriers retain a completion pin, release a gated real child, wait for production
publication, expose actual prepare-park counts, inject one read/open failure, or
compare allocator baselines. Production images omit the feature and all init
fixture macros. The four fatal/restart cases force publication before polling,
after polling, during private replacement construction, and after publication.
They assert zero or one permitted replacement respectively and no launch after
fatal observation. Equal deadlines are injected once into the real supervisor's
job records; selection and name-order tie breaking still execute production code.
Separate unequal deadlines use real configured delays. Default/minimum/longer
restart intervals, retained grant validation, OOM, normal monitor exhaustion and
replacement lookup failure have explicit assertions. Kernel prepare-park deltas
verify zero-child timer waits actually sleep. Every supervisor trace is checked
for a previous instance's observation before its next launch.

## Criterion-to-command/assertion map

Run commands sequentially because image paths are shared. `P1/P4` mean
`python3 tools/qualify_m12a.py --cpus 1` and `--cpus 4 --no-build` after that build.
`I1/I4` mean `python3 tools/qualify_init.py --cpus 1` and `--cpus 4`; a single
case can be selected with `--case NAME`. These rows cover the approved list at
M12a-PREIMPLEMENTATION.md:584–648, including preexisting evidence and additions.

| Approved criterion group | Command and guest/host assertion |
| --- | --- |
| All grant types, reductions, shared identity, omitted/duplicate authority, masks/types/errors | P1/P4: `objects`, `closed_mutex`, `closed_endpoint`, `device_control`, 300 duplicate mutexes; real messages, locks, semaphore and directory/device operations; invalid/amplified/unsupported requests; Rust caller |
| Source close before/after acquisition, last RECEIVE, parent admission/commit | P1/P4: stages 1–4 and cancellation modes 1/2; exact child-entry counts and final global frame/slab baseline |
| Partial grant/argument/startup/ELF-plan allocation failure, multipage arrays and real pressure | P1/P4: allocation-prefix loops, receiver count 1, no failed-child entry, exact post-reap counts; real exhaustion marker; no fixed population cap |
| Published completion closed by sibling, child exits before spawn returns | P1/P4: stage 4, sibling waits terminal then closes captured handle; returned ID is stale/EBADF |
| C/Rust argument readers, argc zero, argv[0], empty/space/UTF-8/non-UTF-8, sentinel, many/pages | P1/P4: C and Rust `strings`/`many`/zero-argc children, input-release stage 3, parent-exit mode 6; I1/I4 `arguments`: actual JSON Unicode escape decoding and receiving reader |
| Bad pointers/overflow/NUL/copy-allocation failure and no launch | P1/P4: invalid descriptor/path/vector/string cases, ENOMEM prefix sweeps and child-entry counters |
| Receiving rejection and explicit device capability; same binary/different identity; unknown source/amplification | P1/P4: four `closed_mutex` rejection variants and `device_control`/`objects`; I1/I4 `parse_order` malformed/unknown/amplified/disabled entries and alpha/beta |
| Counted ELF header scaling/distant offsets and structural regression | `just test`: actual core counted reader 64–1024 headers; inherited 1/4-CPU qualification: unordered/overlap/permissions/reservations/snapshots/loader rollback |
| Real normal/alternative config, selection, names/order, ignored files/directories, long names | I1/I4 `parse_order`: 185-byte basename, sorted alpha/beta/long/z_hold, ignored .txt and actual guest subdirectory; normal keyboard demos use default six-service config |
| Malformed/schema/unreadable/disappeared files, per-file recovery, overall job allocation, missing/unreadable dir, empty/all-invalid | I1/I4 `parse_order`, `all_invalid`, `unreadable`, `disappeared`, `file_allocation`, `job_allocation`, `missing_directory`, `unreadable_directory`, `empty`: named errors, exact recovery where required, valid continuation or expected fatality |
| All policies, zero/nonzero/crash/OOM, exhausted monitors, critical init | I1/I4 `once_crash`, `once_nonzero`, `once_oom`, `nonzero_zero`, `fatal_zero`, `nonzero_bad`, `nonzero_crash`, `service_oom`, `respawn_zero`, `respawn_oom`, `all_completed`, `init_exit`, `init_crash`, `init_oom`, `init_last_thread`; ignored entry in parse_order |
| Wait-before/during/after-registration, ready-result/expired-timeout ordering, distinct simultaneous completions | P4 controlled stages 7–11, paired release; P1/P4 repeated/concurrent observers, duplicate entries, ready+expired result, post-timeout retry; negative clone must fail at stage 7 |
| Output preflight/release/remap/final-copy exclusion, selected EFAULT/ECANCELED remains observable | P1/P4 output actions 1/2/6 and stage 12 VM contention; cancellation mode 5 retains immutable completion after parent reap; stale handle close stage 5 |
| Process-wide final thread, status propagation/ABI/errors, exact retained-completion reclamation | P1/P4 `threads`, `fault`, C/Rust entry returns/wrappers, invalid wait descriptors/types/mappings, exact controller baseline; init fatal last-thread/exit/OOM cases |
| Wait watcher/timer ENOMEM and timeout/cancellation cleanup | P1/P4 520-entry allocation sweep, finite empty wait, modes 7/8 armed timer cancellation and exact global baseline |
| Minimum/default/longer respawn; zero-live timer sleeps; no overlap; grants retained; initial/replacement failure | I1/I4 `respawn_zero/default/long`, `retained_grant`, `spawn_failure`, `replacement_failure`: intervals, actual park_delta > 0 with handles=0, trace state transitions and grant validation; 99ms rejected in parse_order |
| Multiple/equal deadlines and controlled fatal observation windows | I1/I4 `multiple_deadlines`, `equal_deadlines`, `race_before/after/construct/publish`: exact selection/order and permitted launch count; no later launch after observed fatality |
| Loader, IPC attachments, device, keyboard and whole-system preservation | Inherited `gultall.py qualify --single --cpus {1,4} --ram 128`; focused `qualify_m11c.py --cpus {1,4}`; full normal build and actual keyboard normal demos; rustfmt/Clippy/host tests |
| Syscall reference and both language libraries | Implementation-only wakeup repair: compare calls 38/39/40, descriptor layouts, errno/deadline/ownership guarantees with SYSCALLS.md and C/Rust wrappers. Public ABI is unchanged; fixture syscall is deliberately outside it. No reference/wrapper change is needed. |

## N12A-01 and engineering assessment

The implementation document now says that buffering reduces fragmentation but
one syscall does not make a framebuffer line indivisible. Long and short records
can interleave during bounded rendering. The review's original screenshot is
preserved. No console-lock or renderer redesign was introduced.

Ownership, per-completion locking, immutable terminal state, reference pins,
allocation-free registration removal, VM-copy exclusion and the original park
handshake remain the architectural foundation. The only production behavior
change repairs completion notification. The new global controls serialize only
opt-in test scenarios and do not impose production serialization. Their busy
barriers are fixture coordination, not idle-supervision or production polling.

ELF-001 remains open for independent verification; its scaling and rollback
properties are preserved. FS-001/FS-002/HANDLE-001/ALLOC-002 keep their approved
triggers. No debt closure, requirement change or founder decision is claimed.
M11–M14 are QEMU-only; ThinkPad integration remains unverified until M15, and
version-display checks do not apply before M12c. The reviewer owns acceptance,
integration, tagging and publication.

## Executed validation and handoff

All final validation commands passed. Host checks ran 22 Rust / 36 Python tests,
configured formatting and Clippy, standalone wrapper/process formatting, the
init fixture profile and standalone wrapper unsafe-documentation lint. Public
process guests passed on one/four CPUs (exit 33), including exact partial-grant
and wait-allocation rollback, all six controlled observation/publication points,
selected-result cancellation/output races and timed cleanup. All 37 init cases
passed at each CPU count, 74 real guest boots total. Expected-fatal boots were
observed and host-stopped; they are not reported as normal guest success exits.
The defective two-load registration timed out at the forced boundary-7
publication in an isolated clone and was correctly rejected.

Inherited whole-system qualification and focused keyboard qualification passed
on one/four CPUs, as did normal default-init boot and real keyboard input/editing.
The full normal image is restored. Complete original results, commands, source
and image fingerprints, lossless captures and failed attempts are in the
[archive](../qualification/evidence/m12a-corrections/README.md). Earlier
wait-dependent qualification is superseded for corrected-source claims; historical
results and review evidence remain intact. No applicable mandatory M12a QEMU
check remains unverified. Physical checks are unavailable/not due under this
milestone's approved QEMU-only schedule; no hardware result is inferred.

Guest source ends at `61e89b3009289f0b177763dd45dcff8737e523da`;
`0ae69de8a59cd24c93e0f80a2105c7a3c63cc532` subsequently fixes only the host
negative driver's source selector. Both clean source snapshots are archived and
differ in that one tool only; no guest validation is relabeled as execution on a
later commit. The final handoff commit adds documentation/evidence only. Local
corrective sequence: `67f639d`, `957c116`, `61e89b3`, `0ae69de`, then the final
handoff/evidence commit identified in the submission response. The accepted base
and reviewed submission are recorded at the start of this document.

There are no disputed findings or matters awaiting founder decisions. The
implementation appears ready for independent re-review. The reviewer must
validate the corrections, resolve findings/debt disposition and decide acceptance.
No acceptance, integration, milestone tag, remote publication or next milestone
is authorized or claimed. The intended handoff leaves a clean working tree.
