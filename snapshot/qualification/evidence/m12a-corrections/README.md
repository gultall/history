# M12a corrective qualification evidence

Corrective branch: `milestone_12a_dev`. Accepted base M11c:
`986e15eb01eb1b24618f4cbb11db22c1113ae1aa`. Reviewed submission:
`d32d85780f188622a16cbcc177d02a69d898795f`; review commit: `69b555c`.
The independent report and original evidence archives are unchanged.
See [the corrective report](../../../docs/M12a-CORRECTIONS.md) for the
criterion-to-command/assertion map, root causes and fixture boundaries.

## Source correspondence

- `67f639d`: single-observation registration repair, SMP boundaries and allocation sweeps.
- `957c116`: expanded public-call and normal-boot init qualification.
- `61e89b3009289f0b177763dd45dcff8737e523da`: final guest executable/fixture source;
  paired publication barrier is outside the condition lock. Process and all 74
  init runs used this **clean** commit. `source-state.json` has 137 fingerprints.
- `0ae69de8a59cd24c93e0f80a2105c7a3c63cc532`: corrects only the host negative
  driver's mutation selector and adds explicit boundary-7 assertions. Relative
  to the prior source snapshot, the only changed source is
  `tools/qualify_m12a_negative.py`; all guest code/build inputs are identical.
  `source-state-final.json` has 137 fingerprints for this **clean** commit.
  Negative, inherited, keyboard and normal boots ran after this correction.
- The final handoff/evidence commit changes documentation/evidence only. It is
  not relabeled as an execution commit. Both snapshots were checked against the
  handoff source, permitting only the documented negative-driver change.

## Observed checks

All 18 final command invocations in `commands.jsonl` exited zero. The earlier
negative-driver host assertion is retained under `attempts/negative-driver/`;
no guest ran in that failed attempt. QMP socket denial and fixture development
failures/intermediate passes are preserved under `attempts/`, including the
clean 957c116 paired-barrier timeout. They are not final passes.

| Executed check | Result |
| --- | --- |
| `just test` | PASS: 22 Rust tests / 36 Python tests, including real parser/consumer sanitizer tests |
| `just fmt`; standalone wrapper/process rustfmt | PASS |
| `just lint`; init-tests profile; standalone wrapper Clippy with unsafe-documentation lint | PASS |
| Process public API, CPUs 1/4, 128 MiB | PASS; guest exit 33; 21.210 / 12.060 seconds |
| Real init supervisor, CPUs 1/4 | PASS: 37 cases each, 74 total, including expected-fatal boots |
| Isolated two-load negative guest | PASS means defect rejected: controlled boundary 7 published, indefinite wait hung, runner timed out at 35 s and returned failure as required |
| Inherited system qualification, CPUs 1/4, 128 MiB | PASS; guest exit 33; 60.368 / 38.912 seconds; four-CPU host vCPU overlap 2.012 |
| Focused keyboard regression, CPUs 1/4 | PASS; guest exit 33; real input, loss/allocation recovery, removal/cancellation and exact cleanup |
| Full normal image build and real keyboard demonstrations, CPUs 1/4 | PASS; normal VMs host-stopped after 7.751 / 7.874 seconds of observation |
| ThinkPad / M12c version display | Not due under approved M12a QEMU-only schedule; no physical validation claimed |

`process/` retains immutable wait and grant assertions, exact allocation/authority
rollback, timed cancellation, final-copy VM contention, source/publication-close,
parent-exit arguments and final SMP barrier traces. `init/` retains every actual
configuration, serial/stderr, result and framebuffer. Expected-fatal cases verify
kernel INIT_FATAL and no subsequent launch; these are host-observed halts, not
normal guest exit-33 demonstrations. Restart samples and actual prepare-park
deltas are retained. Read/open failures are injected at the guest syscall
boundary, per-file allocation failure uses real guest storage, disappearance is
an actual VFS unlink, and all service policy executes in init.

`negative/` retains the mutation patch, defective source hash, build/runner log,
original failed guest result and positive negative-test interpretation. The log
reaches both `registration barrier enter boundary=7` and `registration published
boundary=7` with no final registration PASS. No source in the implementation
checkout was mutated by that negative test.

`preservation/` retains independent one/four-CPU manifests, original logs and
results. `keyboard/` contains focused and default-init demonstrations. The normal
four-CPU completed-line screenshot was visually inspected: `hello`, filesystem
success, IPC/attachment/shared-synchronization success and init launch/exit output
are visible. The four-CPU alternative parse_order capture was also viewed; long
records visibly interleave with child output. One syscall does not imply an
atomic framebuffer line. The independent review's older capture is preserved too.

Logs are gzip-compressed without changing original bytes. The 100 PPM screenshots
were converted losslessly to PNG and compared pixel-for-pixel; original PPM and
RGB hashes/sizes are in `framebuffer-conversions.json`. Original result files keep
their original build paths; `.ppm` entries resolve to the corresponding PNG here.
`normal-image.json` identifies the restored final image/kernel and inventory:
only nine normal executables, with real init/default configuration and no
service_probe or test-controller image. `environment.json` records tool versions;
per-run manifests retain commands, image/kernel/firmware hashes and provenance.
`SHA256SUMS` fingerprints the archive, excluding itself.

The wakeup change invalidates old wait-dependent qualification as evidence for
the corrected implementation; the above reruns replace those claims without
altering history. All newly required failure/order checks have corresponding
assertions in the correction map. No applicable mandatory M12a QEMU check remains
unverified. Broader RAM/CPU matrices and physical checks were not run. The
independent reviewer determines sufficiency, finding disposition and acceptance.
No merge, milestone tag, push or next-milestone work was performed.
