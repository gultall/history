# Independent M10 validation evidence

Reviewed `milestone_10_dev` at `9c846cfb83d52900d217e5cb465701c7313c43b9`,
base `96d6eb6fccaf57a0224e8fd6fcda51a99db0b20d`. All 91 submitted executable/build
fingerprints matched before tests were archived. Reviewer modifications are
reports, evidence and debt disposition only; no implementation corrections.

Environment: pinned Rust 1.99.0, LLVM 23.1.5, Python 3.15.0, QEMU 11.1.3,
pinned OVMF/Limine, q35 multithreaded TCG, 128 MiB, one/four CPUs. Exact QEMU
commands, timings and artifact hashes are in the copied manifests. Qualification
manifest was emitted by the four-CPU command; the separate one-CPU JSON preserves
that run. Only these new runs are claimed, not old build/qualification files.

Executed from repository root:

```sh
just test
just fmt
just lint
just qualify-m10
rustc --edition=2024 -O qualification/evidence/m10-review/parser_probe.rs -o /tmp/m10-review-parser
/tmp/m10-review-parser
just build
python3 tools/demo_m1.py --expect-filesystem --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 1 --ram 128 --seconds 0 --output build/m10-review-normal-1
python3 tools/demo_m1.py --expect-filesystem --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 4 --ram 128 --seconds 0 --output build/m10-review-normal-4
python3 qualification/evidence/m10-review/capture_boot.py
python3 tools/check_framebuffer.py build/m10-review-boot/framebuffer.ppm build/m10-review-boot/serial.log
```

All passed. Host tests: 20 Rust and 27 Python. Clippy passed all configured
variants with warnings denied. Independent parser probe tested upper-bound BSS,
reserved collision and 100,000 deterministic mutations with a checked Reader;
466 accepted mutations satisfied independently asserted range/permission/entry/
overlap invariants. This bounded mutation check is not exhaustive fuzzing. Its
counted-reader scaling check establishes ELF-001. The initial standalone compile
warned that Reader::is_empty was unused; the final probe exercises it and builds
without warnings. Production source did not change.

Guest qualification exited 33 in 42.47 seconds (one CPU) and 25.78 seconds
(four CPUs). Four-CPU measured overlap: 1.998 parallel workers, 2.608 VM workers.
Inspected guest logs include all M10 markers, 42 allocation-failure sites, exact
recovery and M0_GUEST_PASS. Both runs also exercise migrated ownership, VM/TLB,
commitment/demand, allocator, filesystem, synchronization and IPC/attachment checks.

Normal guest serial assertions passed on both CPU configurations. Both archived
runtime screenshots were visually inspected; console wrap has replaced early
boot text. One CPU retains semaphore completion/A/B/C; four CPUs retains C/Rust
filesystem, IPC, synchronization, commitment and demand results. Separately timed
four-CPU boot capture was visually inspected and passes the pixel checker:
245,760 pixels, zero mismatch. PNGs are lossless conversions of QMP PPM captures;
manifest hashes refer to original PPMs in build/. No image generation/editing was
used. Normal image contains seven /bin ELFs; qualification contains 76 total
(7 /bin plus 69 /tests), preserved in the inventories.

Physical execution was not performed. During review the founder explicitly
answered **“accept QEMU only validation”** for M10. This is the sole basis for
waiving M10 physical preservation, not evidence that ThinkPad execution passed.
The unchanged wider hardware/RAM matrix was not repeated.

Repository checks: fetched origin refs using sandbox escalation (the default
sandbox makes .git read-only). Remote master and peeled milestone_09d matched
the accepted base; milestone_10 was absent. A default-sandbox ls-remote failed
because SSH rejected the sandbox view of system configuration; the same read-only
check succeeded with escalation. Neither failure changed remote history. Actual
publication outcome belongs in the final handoff, after verification.
