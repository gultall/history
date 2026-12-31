# M4 implementation evidence — 2026-11-08

Local implementation branch `milestone_04_dev`, accepted base
`6d3b78966075336595d11c650b39b4451b165bff`. Implementation commits are `1850d68`
(mechanism/entry) and `1fb4071` (demonstration/qualification). This evidence does
not constitute independent milestone acceptance or physical qualification.

## Executed final checks

| Command | Observed result |
| --- | --- |
| `just qualify-m4` | PASS: 1/4 CPUs, each 128 MiB |
| `just fmt lint test` | PASS: rustfmt; all configured core/kernel Clippy variants with `-D warnings`; 16 Rust tests and 14 Python tests |
| `just build` | PASS: normal full-system UEFI image |
| `python3 tools/demo_m1.py --expect-demand --capture-splash --cpus 1 --ram 128 --seconds 0 --output build/m4-final-normal1` | PASS serial assertions; splash and console visually inspected |
| `python3 tools/demo_m1.py --expect-demand --cpus 4 --ram 128 --seconds 0 --output build/m4-final-normal4` | PASS serial assertions; console visually inspected |
| `python3 tools/check_framebuffer.py build/m4-final-normal1/framebuffer.ppm build/m4-final-normal1/serial.log --check-vm` | PASS: 266,240 exact pixels, 13 boot/VM rows |
| `python3 tools/check_framebuffer.py build/m4-final-normal4/framebuffer.ppm build/m4-final-normal4/serial.log` | PASS: 225,280 exact pixels, 11 boot rows |

The 1-CPU demand worker phase serviced exactly 256 faults including its retirement
worker, observed 118 timer interrupts inside fault continuations, and recovered
the 18,411-frame baseline. The 4-CPU phase serviced exactly 640 faults, observed
158 such timers and 80 forced migrations, passed the cross-CPU rendezvous, and
recovered the 18,232-frame baseline. That guest's inherited parallel phase reached
1.996 host execution overlap and its VM phase 2.563. These measurements are
execution evidence, not a throughput benchmark.

Both guests passed four injected demand-fault allocation failure sites, five
console-copy failure sites, sparse release/retirement, permissions, neighbor
preservation, zero reuse, real zero-free-frame exhaustion, and userspace survivor
progress. Full guest checks and inherited M0/M3 assertions are in `guest/*.log`;
the two deliberate zero bytes from a console-copy test are expected. Use `rg -a`
when searching those logs. No final guest test failed or was skipped at these
two configurations. Larger-memory/CPU matrices were not executed for M4.

Normal A reserved 1 TiB and verified 256 sparse data pages. Hardware-fault and
resident reports grew through 1, 2, 4, ..., 256 pages, ending at 1,048,576 data
bytes. It released the entire region and continued with B/C. Counters come from
actual successful kernel population; host scripts only inspect/capture the guest.
The 4-CPU framebuffer exhibits permitted per-glyph B/C interleaving inside some
report text; the serial reports remain intact. The exact pixel checks above cover
only the stated boot/VM rows, not every demand row. Visual inspection confirmed
the demand counts, final success, original diagnostics and A/B/C in the captures.

## Provenance and reproduction

Logs, QEMU commands, results, firmware/image/kernel hashes and actual tool versions
are retained in the JSON manifests and check/build logs. The qualification ran
before the coherent `1fb4071` checkpoint: its manifest honestly records parent
`1850d68` with a dirty tree. `guest/source-increment.patch` records that committed
increment, including the qualification source; final module-header comment edits
do not affect the tested behavior. The normal captures ran on `1fb4071` with only
untracked evidence present. No executable code changed afterward.

The raw P6 captures remain in the ignored `build/m4-final-normal{1,4}/` directories.
Archived PNG files are lossless RGB encodings of those captures, without resizing
or pixel changes. Original manifests retain raw PPM hashes; `SHA256SUMS` identifies
the archived artifacts. To reproduce, run the commands above with the pinned tools.
Continuous A/B/C output eventually wraps and reuses console rows; `--seconds 0`
captures after demand completion before that expected overwrite.

Early development checks caught installed-tool pin mismatches (Clang/LLD 23.1.5,
mtools 4.0.50), an assembly length-immediate syntax error, and a test that expected
copy failure after enough allocations to succeed on an existing table path.
The pins/syntax were corrected; the copy test now crosses a new PML4 path and
checks all five failure sites, including a partially populated copy. Subsequent
final checks above passed. QEMU 11.1.3 and the pinned OVMF hash are unchanged.

Physical ThinkPad boot/preservation and the new demand demonstration remain
**unverified**. No attached hardware was available. BOOT-001 remains due before
M5; VM-001 remains independently resolved by M3; FB-001's accepted checker was
reused. No new correctness debt was identified. Independent review, acceptance,
integration, tagging and remote publication remain outstanding.
