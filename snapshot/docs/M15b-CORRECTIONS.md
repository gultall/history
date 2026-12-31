# M15b corrective implementation handoff

M15b — Command definitions and plain manuals. Corrective implementation only;
independent review, acceptance and publication remain outstanding. The independent
record in `MILESTONE_REVIEW.md` is preserved unchanged.

## Repository and scope

- Branch: `milestone_15b_dev`.
- Accepted integration/design base: `af53b41f9e4c2b1407f7228f71399142401118e9`.
  Previous accepted milestone: M15a, `d20d19a25fa44dcb9ba0da5eacfa18fbb10b4034`.
- Previously submitted implementation: `740eb90a40e10c91be250e1b6faecdafabcbd40c`.
  Review/evidence commit: `1bc3c8a`; clean initial tree, no intervening corrections.
- Corrective sequence: `6958a3e` (R15B-01), `c021528` (R15B-02),
  `4f0037d` (R15B-03), `1fd5991` (related manual-prose cleanup), `72d3246` (match Guest screenshot
  cleanup to its actual PPM filename), followed by
  the evidence/handoff commit containing this file. That final commit is
  discoverable with `git log -1`; no source change follows `72d3246`. Native image sources last changed at
  `1fd5991`; the subsequent commit changes only host qualification cleanup.
- Original implementation commits and all historical evidence remain intact.
  No reset, rebase, master integration, milestone tag, push or publication.

## Finding corrections

### R15B-01: native entry status

Root cause: `command_entry.h` used parser-library allocation status 1 and forced
failed diagnostics to status 1, imposing that status on every utility. For cmp,
1 records a completed comparison with different contents, while errors require 2.

`payloads/commands/common.h` now supplies a native consumer's constant
`command_failure_status` (default 1); cmp defines `GULTALL_COMMAND_FAILURE_STATUS=2`
before including it. `command_entry.h` uses that constant for construction and
diagnostic-output failures. Syntax errors remain 2. The reusable parser's 0/1/2
API and successful command-body statuses are unchanged. The process-local result,
normalized argv ownership, cleanup and environment/grant preservation are unchanged.
Authoring documentation describes the consumer contract. No metadata schema field
or syscall was added.

`tools/cmp_unit.c` and `tools/test_command_metadata.py` now link actual cmp,
its generated definition/entry and production parser. All 17 cases pass: the
original 12 equal/different/short-read/I/O/output/close cases plus parser allocation,
normalized-argv allocation, invalid invocation and negative/zero diagnostic writes.
Every failure before execution asserts zero file opens, and every case checks
zero live allocations. Linking the same tests with the previous entry header
fails precisely cases 12, 13, 15 and 16; see `r01-negative.log`. Direct-body cmp
regressions also pass. Guest full qualification adds equal/different/missing-file
and invalid-invocation cmp status checks. The cmp manual's established 0/1/2
contract is preserved rather than redefined.

### R15B-02: optional policy validation

Root cause: Python's `get('policy')` conflated absence with explicit JSON null.
`tools/command_metadata.py` now validates every present policy, including null,
as well as requiring policy for generated parsers. Runtime C validation already
had the correct behavior and needs no change.

The shared fixture test exercises omission, a valid policy, null, boolean,
number, string, array, empty object and an invalid field across source, wire and
production C validation. Omission and valid objects remain accepted; all invalid
present values are rejected. The test fails on null with the old Python validator
(`r02-negative.log`) and passes with the correction. Source compilation and
post-link validation share this corrected function. No schema expansion or
architectural decision is needed.

### R15B-03: guest qualification setup and stale results

Root cause: after testing unset PATH, `PATH=/bin` restored only a shell-local
variable. Child man correctly received no PATH, so later allocation checks failed
at lookup rather than the intended allocation stage.

`tools/qualify_m15b.py` now uses `export PATH=/bin`, checks child visibility with
`/bin/printenv PATH`, and retains malformed-metadata, allocation-message, status,
no-partial-manual and final prompt assertions. It removes prior `result.json`,
`commands.json` and `final.ppm` before building or constructing Guest, for full,
allocation-only and normal-smoke runs. Historical evidence is archived separately;
only reusable build-output slots are invalidated.

`tools/test_qualify_m15b.py` injects build and boot failures for all three modes.
All six combinations remove stale success artifacts. The old harness fails all
six negative controls (`r03-negative.log`). The regression is part of
`just test-command-metadata`. Full guest reruns are recorded below.

## Validation and evidence

New evidence is isolated under `qualification/evidence/m15b-corrections/`; its
manifest records tested source, image identities and SHA-256 fingerprints.
Earlier `m15b/` and `m15b-review/` evidence is retained without alteration.

The final host selection passes: 14 metadata/parser/entry tests, five production-man
tests, the six-case harness failure regression, direct cmp and shell/environment/
write/cp regressions, 22 build-tool tests, two version tests, `just fmt`, core
all-target Clippy and normal kernel-target all-target Clippy. Warnings are denied.
Both full guest runs pass all 92 commands against harness `72d3246`, including
all seven allocation budgets and final native/environment/clock recovery checks.
Test image SHA-256: `6f008a2e748cb754aaa2e440f0decddd3f5bbf21e344e11777a8070168632087`.
The first one-CPU attempt was externally terminated (exit 143) before completion;
its partial transcript is retained, and only the complete retry is counted as passed.
Validation commands, logs and fingerprints are recorded in that directory's README
and manifest.
The confined four-CPU QEMU launch failed before boot because its QMP Unix socket
could not bind; the separate permitted rerun is the guest execution evidence.
This was an environmental failure, not a test pass or automatic approval rejection.

Previous full qualification and normal-image fingerprints do not qualify these
changed executables, embedded prose or harness. Updated builds, metadata/entry
regressions, full guest manual/lookup/parser/allocation checks and normal-image
smoke replace the affected results. Existing independent M13c shell/PATH and M15a
ANSI preservation results remain applicable to their unchanged mechanisms; focused
host shell/environment regressions are repeated. No unrelated kernel matrix is
required by these userspace/harness changes.

Physical ThinkPad execution remains unverified and is not mandatory for M15b
under the founder's QEMU-only decision. No physical-hardware result is claimed.
ASan/UBSan ran with LSan disabled under the established ptrace restriction;
explicit live-allocation and handle assertions remain active.

## Engineering assessment and handoff

These are local contract-preservation fixes, with no architecture, ABI, kernel,
rights, foreground input, synchronization or ownership redesign. All entry
allocations remain fallible and cleanup allocation-free. Utility-specific failure
mapping is a native consumer contract; the parser library still exposes its own
status vocabulary. The constant adds no mutable state or concurrency requirement.
The existing single-threaded native-entry result and independent-instance caller
synchronization rules remain unchanged.

No syscall or wrapper contract changed: console output, eager allocation/release,
handle close, filesystem operations and version-3 startup/environment retain their
existing C/Rust bindings and `SYSCALLS.md` descriptions. No edit to those artifacts
is needed. ALLOC-002/HANDLE-001 remain due before M17, FS-002 before M23,
ENV-001/002/003 before M27, API-001 before M47b; no earlier pressure trigger was
observed and no debt is independently closed. PAYLOAD-001's maintenance duty
continues. No new blocking debt or founder decision was identified.

Related nonblocking prose observation is corrected for true/false/clear/gultallsay.
The broader observation about compressed C validation formatting remains a
maintainability limitation; this correction does not reformat unrelated validators.
Global ANSI state/forced-termination recovery remains assigned to M15e. M15c/M15d
implementation remains on hold. No finding is disputed or silently deferred.

The final normal image also passes the four-CPU manual/version/prompt smoke;
its inventory excludes M15b parser/fault fixtures and shell probes. Its SHA-256 is
`32ab3eeec12ca8aa71e534fc66f1ce82f3ee9eae89b17a71e6cb513838b79df1`. No mandatory M15b QEMU check remains
unverified in this corrective submission; unrelated historical matrices were not
repeated. No ThinkPad result is claimed or required here.

All intended corrections, tests, evidence and documentation are committed locally;
the final working tree is clean. The corrected implementation appears ready for
independent re-review. It is not accepted. The independent reviewer owns finding
disposition and milestone acceptance.
