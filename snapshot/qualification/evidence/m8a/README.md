# M8a implementation evidence

Historical pre-amendment record. The founder subsequently approved handle-only
unlink; current API/evidence is in [../m8a-handle-unlink](../m8a-handle-unlink/README.md).
The pending decision described below records the earlier submission only.

Final executable source commit: `992fbb2`. `source-state.json` records every
tracked kernel/core/payload/tool/config source hash and verifies equality with
that commit. Later changes are documentation, evidence and the justfile recipes.
The initial working tree contained the founder's suffix-support edit to justfile;
it was preserved and included with the new qualify-m8a target.

No acceptance, publication or physical hardware result is claimed. The pending
zero-frame unlink contract is explained in M8a-IMPLEMENTATION.md and the handoff.

Executed final checks:

- `just fmt lint test`: PASS, all configured Clippy configurations, 16 Rust tests,
  19 Python tests. Raw output is checks.log.
- `rustfmt --edition 2024 --check payloads/lib/ponderosa.rs payloads/example.rs`: PASS.
- `rustc --edition=2024 --target x86_64-unknown-none --crate-type=rlib -D warnings payloads/lib/ponderosa.rs -o /tmp/m8a-wrapper.rlib`: PASS.
- `python3 tools/ponderosa.py qualify --single --cpus 1 --ram 128`: PASS, QEMU exit 33.
- Same qualification with 4 CPUs: PASS, exit 33. Actual vCPU overlap 1.982,
  independent VM overlap 2.741. Guest logs, result JSONs and manifests are retained.
- `just build`: PASS; restores the normal three-process IPC image alongside A/B/C.
- `python3 tools/demo_m1.py --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 4 --ram 128 --seconds 0 --capture-splash --output build/m8a-normal4`: PASS.
- Same normal demonstration with 1 CPU, without splash capture and output
  build/m8a-normal1: PASS. Both real guests report IPC sum 338350, committed/demand
  VM, mutex counter 800, semaphore sum 500500, and continuous A/B/C.
- Same 4-CPU demonstration with `--width 1600 --height 1200`, no splash capture,
  output build/m8a-boot-rows: PASS.
- `python3 tools/check_framebuffer.py build/m8a-boot-rows/framebuffer.ppm build/m8a-boot-rows/serial.log`:
  PASS, 307200 pixels, zero mismatches. This validates boot rows, not every runtime
  row or physical framebuffer configuration.
- Visual inspection of final normal4 framebuffer and splash: PASS. The framebuffer
  visibly contains actual IPC verification, VM/demand progress, mutex/semaphore
  results and A/B/C. PNGs are lossless conversions of QMP PPM captures for viewing.

The final 1280x800 normal4 boot-row pixel comparison was also executed and failed
(21656 mismatches) because the circular console overwrote its first rows; visual
inspection confirmed wrapping. It is not cited as a pass. The larger final capture
retains those rows and passes the same checker. The default runtime capture is
kept as useful visible IPC evidence.

An earlier 4-CPU qualification failed a test assertion expecting EAGAIN while a
second slot remained free. `initial/test-assumption-failure.log` preserves it. The
corrected test asserts successful independent append and preservation of both
records through the consumer's cancellation. Intermediate lint failures (comment
placement/unused mut) were corrected; final lint output is retained.

One-CPU final qualification was captured before the `992fbb2` commit, with a dirty
source flag; its executed executable files match the final source hashes. Four-CPU
qualification and all final normal captures run the committed executable files.
Dirty flags in manifests also include documentation/evidence in progress. The final 1/4-CPU runs used identical kernel ELF SHA256
`a8d0b2da282533b933c10ae3427aa414d2c2b739c78c27294b382f1181d64b97`. Exact
QEMU commands, platform pins and artifact hashes are recorded by the harness.
The no-push rule is unchanged.
