# M15b correction evidence

Corrective implementation evidence for independent re-review, not acceptance.
The complete correction analysis and invalidated-evidence assessment is in
[the handoff](../../../docs/M15b-CORRECTIONS.md). `manifest.json` fingerprints
this directory and identifies tested native sources and harness revisions.
Historical implementation and independent-review evidence remains untouched.

## Host verification

- `final-host-metadata.log`: 14 metadata/runtime/generated-entry tests, five
  production-man tests and one harness test (six build/boot failure combinations)
  pass. ASan/UBSan cover actual cmp/man and parser/ELF/manual libraries. Generated
  cmp runs all 17 cases, including parser and argv allocation, syntax and
  negative/zero diagnostic output failures, asserting no side effects and exact
  live-allocation recovery. `r01-tests.log` also records the original 12 direct
  cmp regressions. `r02-tests.log` records shared source/wire/runtime policy cases.
- `r01-negative.log`: the same generated cmp regressions with the previous entry
  header fail precisely the four new failure cases (12, 13, 15, 16).
- `r02-negative.log`: prior Python validation accepts explicit null where the
  C runtime rejects it. The new shared regression fails on that old behavior.
- `r03-negative.log`: the previous qualification harness retains success
  artifacts in all six injected build/boot failure cases. `r03-tests.log` is the
  first corrected result/command cleanup test; `final-host-metadata.log` reruns
  the final regression including Guest's actual final.ppm artifact.
- `host-regressions.log`: shell parsing/expansion, variable/export/snapshot scopes,
  exhaustive allocation rollback, 12 direct cmp cases, write/cp incomplete I/O,
  ENOMEM and cleanup, 22 build-tool tests and two version tests pass.
- `fmt.log`: `just fmt` passes both workspace and standalone Rust checks.
- `clippy.log`: core all-target and normal kernel-target all-target Clippy pass
  with warnings denied. Unchanged kernel qualification profiles and the unrelated
  historical kernel matrix are not repeated.

## Guest/build evidence

`build-test.log` records `PONDEROSA_M15B_TESTS=1 PONDEROSA_SHELL_TESTS=1 just build`.
All native payloads compile with warnings denied and post-link metadata validation.
`test-image.json` records its native source commit, image SHA-256 and flags;
`test-inventory.json` records packaged programs. No kernel fault interface is added.

`guest-4.log` is the confined launch failure before boot (QMP socket binding was
not permitted). `guest-4-permitted.log` and `console-4-initial/` preserve the first
successful full four-CPU run at harness commit `1fd5991` (92 commands). The final
screenshot cleanup filename was subsequently corrected to match Guest's PPM output.
`guest-1.log` and `console-1-interrupted/` preserve a one-CPU run externally
terminated with exit 143 before its final assertions; it is not counted as passed.
No stale success result survived that incomplete run.

`guest-4-final.log`/`console-4/` and `guest-1-final.log`/`console-1/`
record passing full runs against final harness `72d3246`, 92 commands each,
on the same test image. The interrupted one-CPU run was retried separately;
only these complete runs establish the final one/four-CPU result. Both source
and packaged version bytes agree; exact Milestone 15b splash pixel checks pass.
The archived four-CPU ls manual and final recovery screenshots were visually
inspected in addition to the output assertions.

Full guest checks retain all malformed/identity/allocation assertions. They test
child-visible exported PATH after the intentional unset case, seven man allocation
budgets (0, 3, 4, 6, 7, 8 and successful 12), generated parsing and constraints,
manual aliases/applets/fallback/selection rules, native cmp 0/1/2 semantics,
head/wc/sleep behavior, environment, Mountain clock, version and final shell recovery.
The host types QEMU keyboard events and inspects genuine guest output; it does not
supply manual inspection or rendering. Source and packaged version match and exact
splash pixels identify Milestone 15b. Screenshots are losslessly converted from
Guest's PPM captures to PNG for archival. Serial `.log` views normalize line
endings and strip trailing whitespace; sibling `.raw.json` strings preserve exact
UTF-8 serial bytes, including firmware controls and the final prompt space.

`normal-4.log` and `normal-4/` record a rebuilt normal four-CPU image with no
M15b fault/parser fixtures or shell probe (asserted in `normal-inventory.json`).
The ls/cat/echo manuals, version pixels and final prompt recovery pass. Normal
image SHA-256: `32ab3eeec12ca8aa71e534fc66f1ce82f3ee9eae89b17a71e6cb513838b79df1`.

LSan is disabled under the existing ptrace restriction; no LSan pass is claimed.
Physical hardware is unverified, and not mandatory for M15b under the founder's
QEMU-only decision. No architecture decision, finding withdrawal or debt closure
is claimed. The reviewer determines acceptance.
