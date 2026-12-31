# M6 implementation evidence

These are implementation-agent observations, not independent acceptance. Source
commit `989884f3534ded9bf13a6b4ab007e4edf1186122` contains all executable changes.
The handoff/evidence commit only changes documentation and archived artifacts.
`source-state.json` pins build inputs. Manifest dirty flags refer to evidence and
handoff artifacts, not changes to executable inputs.

`checks.log` records `just fmt lint test`: rustfmt, every configured Clippy variant,
16 Rust tests and 17 Python tests passed. `qualification.log` records
`just qualify-m6`: one and four CPUs, 128 MiB, both passed with QEMU exit 33.
Per-case JSON preserves exact commands, elapsed times and actual host vCPU/VM
execution overlap. The aggregate qualification manifest is replaced by each
invocation and therefore covers the final four-CPU case. All M6 markers and exact
frame baselines are present in each serial transcript. A NUL immediately before
the mode-6 report is the real console copy of a zeroed committed byte.

The normal image was restored with `just build` (`normal-build.log`). Guest demos:

```sh
python3 tools/demo_m1.py --expect-mutex --expect-commit --expect-demand --capture-splash --cpus 1 --ram 128 --seconds 0 --output qualification/evidence/m6/normal1
python3 tools/demo_m1.py --expect-commit --expect-demand --cpus 1 --ram 128 --seconds 0 --output qualification/evidence/m6/early1
python3 tools/demo_m1.py --expect-mutex --expect-commit --expect-demand --cpus 4 --ram 128 --seconds 0 --output qualification/evidence/m6/normal4
```

All serial assertions passed. The new result is native guest output:
`MUTEX: threads=8 counter=800 joined=8 PASS`. `normal1`/`normal4` contain it visibly
in `framebuffer.png`, followed by continuing A/B/C. On one CPU the existing
circular console has wrapped the boot rows by counter completion. `early1`
captures CPU/RAM, COMMIT, VM, all demand progress and sparse release before that
wrap. `normal4` retains boot diagnostics and all earlier reports alongside MUTEX.
SMP glyph interleaving is visible and remains the established console behavior.
`normal1/splash.png` shows the actual Ponderosa splash before the textual transition.
All four final PNGs were visually inspected.

Pixel checks actually executed before lossless PNG conversion:

```sh
python3 tools/check_framebuffer.py qualification/evidence/m6/early1/framebuffer.ppm qualification/evidence/m6/early1/serial.log --check-vm
python3 tools/check_framebuffer.py qualification/evidence/m6/normal4/framebuffer.ppm qualification/evidence/m6/normal4/serial.log
```

Both passed: 389,120 and 245,760 pixels respectively, zero mismatches. The JSON
results are retained beside the captures. Raw QMP P6 captures were converted to
PNG with byte-for-byte decoded RGB equality asserted before removing PPM files;
`png-conversion.json` records original PPM hashes, also retained in each original
capture manifest. To repeat a pixel check, reconstruct a temporary PPM from its
PNG with Pillow, then pass that PPM and the archived serial log to the checker.
The normal manifests include exact QEMU commands, source identity and image,
kernel, firmware and original capture hashes.

The handoff discloses intermediate failures: the initially broadcast TLB protocol
exceeded a previous M3 SMP stress deadline; targeted membership fixed it under
unchanged deadlines. An intermediate late one-CPU boot-row pixel comparison failed
after normal circular-console wrap. Those intermediate logs/captures were not
substituted for the final evidence. No ThinkPad, USB medium or high-memory matrix
was tested for M6. Physical preservation remains unverified without an exception.

Verify archived files from this directory with `sha256sum -c SHA256SUMS`.
