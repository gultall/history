# Independent M11c review evidence

Review date: 2026-11-13. Verdict: **changes required**, not published.
See [the review report](../../../MILESTONE_REVIEW.md) for findings R11C-01/02/03.

## Source and environment

All execution used the isolated clone `/tmp/ponderosa-m11c-review`, initially detached
at `6c0b7c361aa67507a4c08a3ad51001d775154fa8`, accepted base
`ed17e02c168d22626f9afe6c4aacfb15bd3fd7c8`. It has no publication role; its origin
is the local workspace. The authoritative workspace/branch was not switched or
reset. Remote refs there were fetched successfully; master/base/M11b agree.

The founder confirmed the five uncommitted scrolling files belong to M11c.
`submitted-scrolling.patch` preserves them exactly. `source-sha256.json` records
executable/build inputs **with that patch**. Committed-tip runs and later control
runs use the unmodified 6c0b7c3 source. The implementation's 116 source and 88
evidence hashes were independently verified against the committed files.

Pinned QEMU 11.1.3; q35, multithread TCG, qemu64, 128 MiB, one/four CPUs;
Clang/LLD 23.1.5; repository Rust toolchain; OVMF SHA-256
`b603daad98d0945a82d1d94e275f60308e069c7f73548525b941bebcfa34fbce`.
Runtime JSON records exact commands and available artifact hashes. Source
fingerprints/patch supplement the focused harness's narrower hash set.
The initial sandbox launch could not bind QMP; approved socket access enabled
actual runs. No denied launch is counted as a guest pass/failure.

## Executed commands and results

Run from the clone root unless stated otherwise:

```sh
just test
just fmt
just lint
python3 tools/qualify_m11c.py --cpus 1 --no-build
python3 tools/qualify_m11c.py --cpus 4 --no-build
```

The first build was performed by the initial `--cpus 1` invocation before its
QMP socket denial. Host checks pass (20 Rust/30 Python, all Clippy variants).
`m11c-committed/` preserves committed-tip focused results and serial output:
1/4 CPUs pass, exit 33, 33.207/33.214 seconds. The scroll patch was copied into
the clone while the already-built committed image was running; no rebuild or
image mutation occurred until both runs finished. Hence dirty metadata can
include the intended overlay, but these two runtime results qualify only the
committed image, not scrolling.

After applying the intended scrolling patch:

```sh
just test
just fmt
just lint
python3 tools/qualify_m11c.py --cpus 1
python3 tools/qualify_m11c.py --cpus 4 --no-build
python3 tools/qualify_m11c.py --normal --cpus 1
python3 tools/qualify_m11c.py --normal --cpus 4 --no-build
python3 tools/qualify_m11c.py --normal --cpus 4 --no-keyboard --no-build
python3 tools/ponderosa.py qualify --single --cpus 1 --ram 128
python3 tools/ponderosa.py qualify --single --cpus 4 --ram 128
```

Host checks pass (21 Rust/30 Python; all Clippy variants). All focused and normal
runs pass, with actual framebuffer checks. Focused 1/4-CPU results: exit 33,
35.778/36.321 seconds. Normal 1/4-CPU results: 7.826/8.303 seconds; no-keyboard:
7.432 seconds. Normal VMs are stopped by the host after observation, not expected
to exit 33. See `m11c/` for result manifests, serial, decoded pixels and PNGs.

Both inherited scrolling-inclusive regressions fail with guest exit 35:

- 1 CPU: 25.033 seconds, `M4 guest deadline` at demand_tests.rs:29, after sparse
  progress through 16 pages.
- 4 CPUs: 21.251 seconds, `M3 guest deadline` at vm_tests.rs:197, during VM stress.

`scroll-regression/` preserves each failed guest log, stderr and JSON. Host
`regression1.log` / `regression4.log` preserve the invoking command's result.
No successful aggregate manifest exists for those failures; do not substitute a
previous manifest. Failure JSON has commands/results; the intended source state
is identified by the patch and source manifest, not a claimed final commit.

For causal comparison only, removed exactly `submitted-scrolling.patch` from the
isolated clone and reran the same one/four-CPU qualification commands. Both pass:
46.324/25.535 seconds, exit 33. `control-regression*-manifest.json`,
`control-regression*.log`, and root `cpu*-ram128.{json,log,stderr}` preserve this
**committed-tip** control evidence. Four-CPU execution/VM overlap: 2.006/2.560.
The control validates the committed keyboard change and isolates the regression
to the added scrolling patch; it does not qualify the intended combined state.

## R11C-01 reproducer

From the repository root:

```sh
clang -std=c11 -Wall -Wextra -Werror -fno-builtin \
  -fsanitize=address,undefined -Ipayloads \
  qualification/evidence/m11c-review/loss_after_oom.c -o /tmp/m11c-loss-after-oom
ASAN_OPTIONS=detect_leaks=0 /tmp/m11c-loss-after-oom
```

`loss_after_oom.c` includes the real, unchanged keyboard consumer and intercepts
its syscall wrappers. It supplies 4097 `a` taps, fails the 8192-byte allocation,
returns EOVERFLOW, then supplies `b` and Enter followed by device removal.
`loss_after_oom.log` shows both failure diagnostics and a standalone `b` line.
Expected behavior is no `b` echo: allocation-failure discard mode should persist
through that Enter. The probe exits normally and sanitizers are quiet; this is
**successful reproduction of incorrect behavior**, not a passing correctness test.
It is a host state-machine probe, not a substitute for real-keyboard qualification.
The original QEMU tests cover each failure separately, not this composition.

## Framebuffers and limits

PNG files are lossless conversions of QMP P6 captures. The harness checks actual
pixels against the repository font and compares before-typing/before-Enter pixels.
`raw-framebuffer-sha256.json` records the original PPM hashes, retained under the
clone's build/m11c directory. Text files are glyph-decoding results. Representative
scrolling-inclusive images actually viewed by the reviewer:

- focused-cpu1/held-complete.png (`Aa` and both source identities).
- focused-cpu4/recovered-line.png (long-line scroll, reset diagnostic, `AaA7`).
- normal-cpu4/editing.png (`hello`, `AC`, finite filesystem/IPC workloads).
- normal-cpu4-absent/no-keyboard.png (zero count and explicit error).

No ThinkPad test was required or performed; M15 owns physical integration.
No source correction was made by the reviewer. All original dirty implementation
files remain intact. No waiver, debt deferral, milestone tag, integration or push.
