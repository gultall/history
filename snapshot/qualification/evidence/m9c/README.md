# M9c implementation evidence

Local branch `milestone_09c_dev`, accepted M9b base
`1d172d6bee64e62d633f69db55e7f0cd40efcb93`; final executable source
`a5ad97ed560bc1fcecfedb4420474dedbfbedd42`. This is implementation evidence,
not milestone acceptance or physical qualification.

Executed checks and reproduction:

```sh
just fmt
rustfmt --edition 2024 --check payloads/filesystem.rs payloads/lib/ponderosa.rs
just lint
just test
python3 tools/ponderosa.py qualify --single --cpus 1 --ram 128
python3 tools/ponderosa.py qualify --single --cpus 4 --ram 128
python3 tools/ponderosa.py build
python3 tools/demo_m1.py --expect-filesystem --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 1 --ram 128 --seconds 0 --output build/m9c-demo-1
python3 tools/demo_m1.py --expect-filesystem --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 4 --ram 128 --seconds 0 --output build/m9c-demo-4
python3 tools/demo_m1.py --expect-filesystem --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --capture-splash --width 1600 --height 1200 --cpus 4 --ram 128 --seconds 0 --output build/m9c-demo-4-large
python3 tools/check_framebuffer.py build/m9c-demo-4-large/framebuffer.ppm build/m9c-demo-4-large/serial.log
```

All final commands above passed. `m9c-lint.log` and `m9c-host-tests.log` retain
configured checks (16 core and 24 Python tests). Qualification logs/JSON, commands,
timings, host overlap and source/tool/artifact identities are under `qualification/`.
One/four-CPU runs exited 33 in 43.67/21.85 seconds; four-CPU host parallel/VM overlap
was 1.997/2.681. Both used identical ELF hash
`d5e3c670842245661d26a70954fb31a44b5cdea344d78b9d39737aeee2e83856`.
The one-CPU dirty flag records untracked evidence only; source fingerprints prove
the final executable/build input contents. Subsequent edits are documentation
and evidence only. Full qualification preserves inherited subsystem regressions.

Guest applications use production filesystem calls and C/Rust wrappers. Private
0x14a hooks inject failure, control race/cancellation timing, measure actual frame
recovery and observe completion. They never supply guest filesystem behavior.
Required rows cover real C/Rust demonstration, descriptors/rights/pointers/aliasing,
9,000-byte paths, positive partial-copy progress, rollback/short-write/retry,
zero-free close/truncate, cwd/close races, cancellation and process retirement.
Guest checks require exact recovery and multiple observed caller CPUs on SMP.
Host unit tests reject missing or contradictory evidence.

`normal1`, `normal4`, `normal4-large` retain actual serial logs, QEMU diagnostics,
artifact manifests and lossless PNG conversions of guest captures. Original PPMs
remain in ignored build directories; PNGs are format conversions without pixel
changes. The final normal build is left at build/ponderosa.img. The larger four-CPU
splash and runtime images were visually inspected: CPU/RAM diagnostics, both
filesystem callers and inherited runtime demonstrations are visible.
`framebuffer-large.json` records exact agreement of all 307,200 boot-summary pixels.

The earlier optional 1280×800 comparison **failed**: the circular console had
already wrapped runtime output over the boot rows. `framebuffer-wrapped.json`
and `normal4/framebuffer.png` preserve it. Increasing the capture dimensions
retained the rows and yielded the passing comparison; no kernel rendering change
was needed. The checker covers boot-summary rows, not arbitrary runtime text.

During development, inherited allocator assertions assuming an empty heap failed
after permanent VFS owners were introduced. Tests now measure their baseline and
use a separate class for controlled empty-slab races, preserving refill/reuse and
zero-frame assertions. A stale race-hook generation also caused a development
wait; stage-specific synchronization corrected it before final passing runs.
Overlapping intermediate runs were discarded; final evidence uses sequential,
independent executions with intact logs. No final failure is hidden or deferred.

Designated ThinkPad preservation is unverified. Previous hardware exceptions do
not waive M9c. Review, acceptance, integration, tagging and publication are pending.
