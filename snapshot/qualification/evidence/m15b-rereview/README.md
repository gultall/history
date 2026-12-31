# Independent M15b corrective review evidence

Reviewed source: `7bf99a5339c69b68d860af7ae5947067639a5ef1`.
Commands, scope, acceptance mapping and finding dispositions are recorded in
`MILESTONE_REVIEW.md`. No implementation changes were made during this review.

- `host-metadata.log`: 14 metadata/parser/generated-entry tests, five hosted
  production-man tests and stale-result invalidation across six failure cases.
- `cmp-original-reproduction.log`: original independent cmp allocation reproducer
  now returns 2 with no file opens. Generated-entry tests separately cover all
  17 cmp cases, including normalized argv failure and failed diagnostic writes.
- `host-regressions.log`, `build-tools.log`, `fmt.log`, `clippy.log`: selected
  shell/environment/utility/build/version and formatting/lint checks.
- `build-test.log`: independent fresh test-image build. `source-state.json`
  records source/base, host and test/normal image SHA-256 values; inventories
  distinguish test fixtures from the normal image.
- `guest-4.log`: initial confined QMP startup failure, not a passing run.
  `guest-4-permitted.log`, `guest-1.log` and `console-{1,4}/`: passing complete
  final-source runs, 92 commands each, with preserved statuses and output.
- `ansi-ps2.log` and `ansi-ps2/`: independent one-CPU PS/2 ANSI/console regression.
  Result hashes identify original PPM captures; archived PNGs preserve pixels.
- `normal-4.log` and `normal-4/`: rebuilt normal-image manual/version/prompt smoke.
  Inventory excludes command/fault/shell probes. Actual splash/manual/final
  screenshots were visually inspected alongside the automated assertions.
- `remote-before.txt`: remote base/tag preflight before acceptance integration.

Serial `.log` files normalize newlines and strip trailing line whitespace for
Git; companion `.raw.json` strings retain decoded serial text, including controls
and the final prompt space. Screenshots are lossless PPM-to-PNG conversions.
`manifest.json` fingerprints these evidence files. The independent initial review's
unaffected full M13c guest regression remains in `../m15b-review/`; its failed M15b
sequence is historical evidence and is superseded by this review's complete runs.

Physical hardware was not exercised and is not required for M15b. LeakSanitizer
was disabled under the established ptrace limitation; explicit allocation/handle
accounting and ASan/UBSan were active. No unrelated historical kernel matrix was
run. Publication results are recorded separately after the immutable report is
committed and tagged; this evidence directory makes no advance push-success claim.
