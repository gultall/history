# Independent M15e review evidence

Reviewed submission: d07aa0cd0c27c507d220681c61546ee2c4c34ee2.
Verdict: changes required; see ../../../MILESTONE_REVIEW.md from this directory
(or repository-root MILESTONE_REVIEW.md). No production fix is included.

## Execution

From /ARCHIVE/checkout on 2026-11-17:

```sh
cargo test -p ponderosa-core
python3 -m unittest discover -s tools -p test_man.py
python3 -m unittest discover -s tools -p test_keyboard_consumer.py
python3 -m unittest discover -s tools -p test_init_config.py
python3 -m unittest discover -s tools -p test_version.py
python3 -m unittest discover -s tools -p test_qualify_m15d.py
just test-shell test-shell-history test-environment test-shell-variables
just fmt
just lint
just qualify-m15e
python3 tools/qualify_m12a.py --cpus 4
python3 tools/qualify_m12a.py --cpus 4 --ipc
just build
```

The first `just qualify-m15e` failed to bind a sandboxed Unix QMP socket;
qualification.log preserves that failure. The permitted retry is
qualification-retry.log: all three profiles passed. Other command output is in
core/man/keyboard-host/init/version/pager-evidence/shell/fmt/lint/process-4/ipc-4
logs. Final `just build` restores the normal artifact after diagnostic builds;
it is not a second normal guest run. No physical test was performed here.

The 1-virtio, 4-ps2 and normal-4-virtio directories preserve fresh independent
commands, result JSON, QEMU arguments, serial output and captures, copied before
the reproduction could overwrite build outputs. All are against the submitted
unmodified runtime. PPM images, serial logs, core.log and last-thread-run.log are compressed losslessly.
process/ contains raw process/IPC regression output and artifact-bearing results.
environment.json records tool versions and Git bases. evidence-verification.json
records verification of all 104 implementation archive entries and final-source
comparison; only later documentation differs from its source fingerprint.

Version captures were checked by the qualification script and the normal splash
was visually inspected by the reviewer. The normal restored-man capture was
also visually inspected. All host sanitizer runs use their configured settings;
no LeakSanitizer scan is claimed.

## R15E-01 independent reproduction

last-thread-reproducer.patch changes only payloads/console_probe.c, extending
existing diagnostic code. No kernel, scheduler, wrapper or production console
code is changed. Its sole-thread child sends a byte-IPC readiness marker and
executes the real call 7. The parent observes its own lease for one second while
the preexisting VM-guard/sibling fixture holds up the unrelated VM reaper. It
then releases that barrier and proves that recovery succeeds afterward.

Actual build/run sequence (the patch was generated from the temporary edit):

```sh
# With the archived patch applied to the reviewed console_probe.c:
PONDEROSA_M15E_TESTS=1 PONDEROSA_INIT_CONFIG=build/m15e/config python3 tools/ponderosa.py build
# Restore console_probe.c byte-for-byte before executing the already-built image.
python3 tools/qualify_m15e.py --cpus 4 --no-build
```

build/m15e/config was created by the standard fixture qualification. It contains
copies of config/init/*.jsonc plus input-authority.jsonc with version 1,
path /tests/input_authority_probe, args [input_authority_probe], wait once,
startup completed, grants [] and input_authority 25. Recreate those inputs if
replaying from a fresh checkout; do not substitute a normal build.

The reproduction exited 1 because the assertion of timely recovery failed.
last-thread-run.log.gz contains the assertion transcript; last-thread-4-virtio/
contains the complete serial log, version capture and emulator command. The
qualifier writes successful result JSON only after completion, so absence of a
result.json here is expected. This is not a passing milestone run.
reproducer-artifact.json pins the instrumented payload source, image and kernel
hashes; reproducer-build.log records the build. Repository HEAD/cleanliness alone
must not be used to label this image unmodified: source was restored before its
execution. The patch is the exact source delta for the diagnostic binary.

Observed markers:

```text
REVIEW last-thread recovery before VM reaper FAIL: parent still SUSPENDED
REVIEW last-thread recovery after releasing VM reaper PASS
CONSOLE C FAIL line=193
```

This test proves dependence on the VM reaper, not an arbitrary permanent hang or
physical latency measurement. The barrier is released and the guest returns to
shell. No production correction was made. Do not infer missing revocation races
from this reproduction or from successful ordinary guest runs.

## Limits and resubmission

The existing founder physical approval and VM-002 exception are retained in the
implementation evidence; neither is a new reviewer-operated physical test.
R15E-02 lists mandatory coverage still missing. Historical seat qualification,
full unrelated matrices and the USB-wrapper smoke were not independently run.
Re-run the corrected lifecycle and newly supplied authority cases; broaden tests
when correction scope warrants it. Retain unaffected evidence rather than
repeating it indiscriminately. No acceptance, integration, tag or remote write
was performed.
