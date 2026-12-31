# M13c implementation evidence

Implementation submission on local `milestone_13c_dev`, from integration base
`5aafad5d6e6e589b9a99fbf99b6c18a44235b919`. Runtime implementation is `247d801`;
test-probe packaging correction and policy documentation are `6daf83e`.
Independent acceptance is not claimed. All tests below actually executed and
passed; logs and guest-generated output are retained here. Raw serial logs
preserve firmware CR bytes and meaningful trailing spaces in prompts/variable
values; source whitespace checks exclude these raw transcripts.

| Execution | Evidence/result |
| --- | --- |
| `just --tempdir /tmp test-shell test-shell-variables test-shell-history test-environment` | `focused.log`: actual C lexer/parser/expansion, variables/export/unset, scope isolation and exhaustive allocation rollback, history and environment runtime tests pass under ASan/UBSan. Multipage values and exact allocation recovery are asserted. |
| `just --tempdir /tmp test` | `host-core.log`: 28 core Rust tests and 41 Python tests pass. |
| `just --tempdir /tmp fmt lint` | `fmt-clippy.log`: workspace/payload rustfmt, freestanding C/Rust payload compilation, standalone runtime Clippy and complete configured host/kernel feature matrix pass with warnings denied. |
| `just --tempdir /tmp build` | `normal-build.log`: full normal system image builds. |
| `python3 tools/qualify_m13c.py --cpus 4` | `console-4.log` and result: keyboard-driven guest environment/PATH and native command assertions pass on four CPUs, 128 MiB. |
| `python3 tools/qualify_m13c.py --cpus 1 --no-build` | `console-1.log` and result: same final image/scenarios pass on one CPU, 128 MiB. |
| `python3 tools/qualify_m13a.py --cpus 4 --no-build` | `m13a-regression-4.log` and result: native command probe, interactive utilities, quoting/status/errors, clear/home pixel checks, live echo, Ctrl+D and exit/respawn pass. Help expectation now reflects PATH. |
| `python3 tools/qualify_m13a.py --normal-smoke --cpus 4` | `default-build-smoke.log`, `default-4.log`, result and screenshots: rebuilt normal image without optional probes boots through filesystem/IPC services, shell/help, file I/O, status and actual wall clock. |

M13c scenarios cover startup PATH export, local/exported/empty/missing variables,
ordered assignment expansion, export/unset, named/full printenv, invalid names,
transaction rollback, literal dollars, quote-aware field splitting and explicit
empty arguments, unsupported expansions before execution, temporary external and
builtin scopes, HOME/cd side effects, child environment mutation with real nested
modified/empty child snapshots, shell isolation, PATH order/change, relative/empty/
unset values, explicit paths, builtin precedence, continuation past invalid ELF,
126/127 failures, ordinary command probes, and fresh environment after respawn.

`version-13c-{1,4}.png` and `version-13c-default.png` are actual guest framebuffers.
All three exact splash glyph checks passed for `Milestone 13c`. The four-CPU
capture was also visually inspected. Source config, packaged bytes and early
handoff use the existing single-source version pipeline. `console-default.png`
shows the final normal interactive image.

`guest-source.json` records the integration image/kernel/payload SHA256 values,
then-current commit and dirty diff. The only code diff at that point was the
subsequently committed test-probe packaging gate; config README prose was also
pending. `default-source.json` records committed `6daf83e` source/artifact hashes
and the final normal inventory, including separately linked `/bin/printenv` and
excluding both optional test probes. Later evidence/handoff changes contain no
runtime code. These are implementation observations, not independent review.

An initial confined QEMU attempt failed to create its QMP socket. The permitted
run with local socket access succeeded. An added child probe initially failed
with ENOENT because its generated ramfs record retained a qualification-only gate;
this packaging defect was corrected in `6daf83e`, and the complete one/four-CPU
M13c cases then passed. No automatic approval rejection occurred. ASan/UBSan and
explicit allocation counters ran; LeakSanitizer is disabled under tracing as in
the existing test recipes.

No physical testing occurred. M13c is QEMU-only under the approved subdivision;
ThinkPad shell/clock integration remains M14. Unrelated full historical CPU/RAM,
device fault, RTC-transition and M13b process-exhaustion suites were not rerun.
The kernel, ABI and runtime implementations are unchanged; runtime host tests,
real environment-bearing nested spawns, normal init/services and shell regressions
cover the changed caller integration. No debt closure is asserted; see the
[implementation contracts](../../../docs/M13c-IMPLEMENTATION.md).
