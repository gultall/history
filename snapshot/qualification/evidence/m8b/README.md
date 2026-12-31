# M8b implementation evidence

Local branch `milestone_08b_dev`, accepted base
`9c0534a635ba577eaabbf5f16cf278d1946143e3` (M8a). Executable source
`8646d2ad87c921384e1812cbb21703ca4f51657a`; see `MILESTONE_HANDOFF.md` at repository
root for architecture, coverage, limitations and independent-review status.
No milestone acceptance, ThinkPad qualification or publication is claimed.

## Executed commands and outcomes

- `just fmt`: pass.
- `just lint`: pass, including payload builds, host Clippy and freestanding normal,
  qualification and boot-panic-test Clippy with warnings denied.
- `just test`: 16 Rust core tests and the then-existing 19 Python tests passed.
- `python3 -m unittest discover -s tools -p 'test_*.py'`: all 20 tests passed after
  adding rejection of incomplete M8b/SMP evidence.
- `rustfmt --check --edition 2024 payloads/lib/ponderosa.rs payloads/sync_binding.rs`:
  pass. The new payload was separately formatted before compilation.
- `python3 tools/ponderosa.py qualify --single --cpus 1 --ram 128`: pass, exit 33.
  Raw guest/result: `cpu1-ram128.log/json`; manifest:
  `qualification1-manifest.json`. This run occurred before the executable-source
  commit and reports that prior commit plus dirty state. Its kernel SHA-256 is
  identical to the committed final four-CPU run.
- Same qualification with `--cpus 4`: pass, exit 33. Raw guest/result:
  `cpu4-ram128.log/json`; stdout: `qualify4.log`; manifest:
  `qualification4-manifest.json`. Actual vCPU overlap 1.999 and VM-phase overlap
  2.434; this is concurrent TCG evidence, not deterministic scheduling.
- `python3 tools/ponderosa.py build`: full normal build passed; `build.log`.
- `python3 tools/demo_m1.py --expect-ipc --expect-semaphore --expect-mutex
  --expect-commit --expect-demand --cpus N --ram 128 --seconds 0
  --output build/m8b-final-demo[1]`, N=1 and N=4: both passed. `demo1/4.log`,
  `demo1/4-serial.log`, `demo1/4-manifest.json`. Actual ring-3 transactions=100,
  sum=338350, plus prior IPC/VM/commitment/mutex/semaphore/A/B/C behavior.
- `python3 tools/demo_m1.py --capture-splash --expect-ipc --cpus 4 --ram 128
  --seconds 0 --output build/m8b-early`: pass; `early4.log`, serial and manifest.
- `python3 tools/check_framebuffer.py build/m8b-early/framebuffer.ppm
  build/m8b-early/serial.log`: pass; `framebuffer-check.json`, all 245760 pixels
  in the 12 boot-summary rows match. Does not claim arbitrary-screen pixel checks.
- `git diff --check`: pass before commits. Source fingerprint verification:
  all 67 kernel/core/payload/tool/build inputs match `source-state.json`.

Manifests preserve exact QEMU commands, platform pins and artifact hashes. The
qualified 1/4-CPU kernel SHA-256 is
`eaf62ddd6a3b1efb8810f41c4aeb2d1b55463070be1bd777797971fa06e019bf`.
Source-dirty flags in later runs reflect untracked evidence and documentation;
no executable changes follow the stated executable commit.

`early4-framebuffer.png`, `early4-splash.png` and `demo4-framebuffer.png` are
lossless Pillow conversions of QMP PPM captures. All three were visually inspected.
The early capture shows CPU/RAM diagnostics, IPC and SHARED_SYNC PASS, commitment,
VM and sparse-demand progress through 256 pages. The splash is intact. The later
capture shows the semaphore/mutex and earlier transaction reports, but circular
console wrap has overwritten some boot rows. An earlier late-capture boot-pixel
comparison failed for that reason; only the fresh early comparison is a pass.

## Scope and failed intermediate attempts

Guest assertions require both supported sync types, immutable/reduced rights,
stale/wrong-type errors, each publication/open allocation rollback, exact frame
recovery, FIFO contention, cancellation with surviving peers, publisher/owner
lifetime, consumed-permit death accounting, zero-frame operations, Parking and
Blocked publication, cancelled-source release, directory teardown and retirement
admission. Four CPUs additionally require both actual handoff/retirement orderings.
The unscheduled candidates in the last mechanism tests are explicitly synthetic;
they supplement C/Rust userspace ABI probes and the real application workflow.
The inherited qualification also ran IPC, VM/TLB/OOM, commitment and reaper tests.

Intermediate compiler/lint failures were corrected. The first expanded normal
workflow failed unlink on synchronization publication handles due to an overlooked
endpoint-only check; this is fixed and all bindings are now unlinked by the demo.
The first expanded SMP run failed the exactly-once publication assertion. Analysis
identified the Woken reset after IF restoration; moving it before interrupt
restoration fixed the window. Subsequent final 1/4-CPU qualification passed.
These failed attempts are not counted as passes and their transient build logs
are not supplied as final evidence.

No physical hardware was accessible. M8b has no assumed hardware exception;
ThinkPad preservation remains unverified and must be resolved for acceptance.
No broad nine-case RAM/CPU qualification matrix was run. The targeted 1/4-CPU
128 MiB integration points exercise real exhaustion and inherited regressions.
