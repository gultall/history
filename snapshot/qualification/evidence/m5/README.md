# M5 implementation evidence

Source: `651d51362c5c04afd47970cbdbc81cbc485f5b11`, clean before evidence.
Accepted base: `5d421266fb19fbbd762cfa7cc56ca6b46f0b1a03`.
This is implementation evidence awaiting independent validation, not acceptance.

`commands.json` records exact final commands, logs, exit status and elapsed time.
`checks.log` contains rustfmt, all four configured Clippy targets/configurations,
16 Rust tests and 16 Python tests, all passing. `qualify-m5.log` contains the
one/four-CPU 128 MiB runs; `high-memory.log` contains four CPUs/2560 MiB.
`guest/` includes per-case results, serial logs and low/high-memory manifests
with source state, platform pins, hashes and host execution measurements.
The low-memory manifest records the final four-CPU invocation; the per-case JSON
and serial files retain the preceding one-CPU result from the same source.
The full nine-case matrix was not run; the selected configurations cover the
changed allocator, boot ownership and commitment boundaries.

`normal1/` and `normal4/` preserve real normal guest output after `just build`.
Both required committed and sparse-demand reports and A/B/C progress. The
one-CPU run captured the splash as well. `pixels1.json` covers all boot, COMMIT
and VM rows (348,160 pixels); `pixels4.json` covers boot through CPU online
(245,760 pixels). Both have zero mismatches. Visual inspection confirmed splash,
COMMIT, demand progress and ongoing workloads. Four-CPU glyph interleaving is
the inherited documented behavior, not evidence of missing pixels.

Raw QMP PPM captures were converted losslessly to PNG, asserting identical RGB
bytes. Original PPM hashes remain in the capture manifests and
`image-conversion.json`; PNGs and decoded RGB hashes are retained. The original
PPMs remain in the ignored build directory. The host did not render guest output.
`cpu-stack-entry.txt` confirms root/stack pivot before calling `cpu_main`.
`source-state.json` pins executable source hashes for the evidence commit.
`SHA256SUMS` covers every archived file except itself.

Reproduce:

```sh
just fmt lint test
just qualify-m5
python3 tools/ponderosa.py qualify --single --cpus 4 --ram 2560
just build
python3 tools/demo_m1.py --expect-commit --expect-demand --capture-splash --cpus 1 --ram 128 --seconds 0 --output build/m5-recheck1
python3 tools/check_framebuffer.py build/m5-recheck1/framebuffer.ppm build/m5-recheck1/serial.log --check-vm
python3 tools/demo_m1.py --expect-commit --expect-demand --cpus 4 --ram 128 --seconds 0 --output build/m5-recheck4
python3 tools/check_framebuffer.py build/m5-recheck4/framebuffer.ppm build/m5-recheck4/serial.log
```

No physical hardware was available or written. ThinkPad preservation is unverified;
M4's physical exception has not been assumed to extend to M5. The independent
reviewer owns acceptance and BOOT-001 closure, integration, tagging and publication.
