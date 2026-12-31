# Independent M11a evidence — 2026-11-12

Reviewed and tested clean implementation `99fa86b0015e644526438f0b72567d64ac5e2a79`
on local `milestone_11a_dev`, based on accepted M10
`e1c8ecac894c093abf0852831b0e5fcd302acb4d`. No runtime code was changed by the
reviewer. All 99 submitted source fingerprints match `source-sha256.json`.
Review documentation and DEVICE-001 were added after execution.

Environment: repository-pinned Rust/LLVM/QEMU/OVMF/Limine, q35 multithreaded TCG,
128 MiB. Exact invocations, pins, hashes and host execution samples are in the
focused JSONs, full4-manifest.json and normal manifests. Both full runs used the
same clean source; the standard harness overwrites its aggregate manifest, so
only the last aggregate manifest is retained. Each CPU's own result/log is saved.

Independently executed commands, all successful:

```sh
git fetch origin --tags
just test
just fmt
rustfmt --edition 2024 --check payloads/device.rs payloads/lib/ponderosa.rs
just qualify-m11a
just lint
python3 tools/ponderosa.py qualify --single --cpus 1 --ram 128
python3 tools/ponderosa.py qualify --single --cpus 4 --ram 128
just build
python3 tools/demo_m1.py --expect-filesystem --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 1 --ram 128 --seconds 0 --output /tmp/m11a-review/normal1
python3 tools/demo_m1.py --expect-filesystem --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --capture-splash --cpus 4 --ram 128 --seconds 0 --output /tmp/m11a-review/normal4
python3 qualification/evidence/m11a/capture_boot.py
python3 tools/check_framebuffer.py build/m11a-boot/framebuffer.ppm build/m11a-boot/serial.log
git ls-remote origin refs/heads/master refs/tags/milestone_10 'refs/tags/milestone_10^{}' refs/tags/milestone_11a
```

Results: 20 Rust and 28 Python tests; all configured Clippy variants; focused
guests exit 33 in 10.73/9.85 s; full guests exit 33 in 46.62/28.16 s at 1/4 CPUs.
Four-CPU host overlap is 1.988 for parallel workers and 2.570 for VM workers.
The full runs retain intentional isolation-fault probes and their validators.
No failed guest run or retry was discarded.

Normal serial assertions pass for filesystem, IPC, shared synchronization,
mutex counter 800, semaphore sum 500500, commitment, sparse demand and A/B/C.
PNG captures are lossless conversions of QMP PPMs and were visually inspected.
The one-CPU console has wrapped; semaphore completion and A/B/C remain visible.
The four-CPU capture shows the broader demonstrations with permitted interleaving.
The splash shows the legacy MILESTONE 02 label; M12c's version obligation is not
yet applicable. A separate early capture verifies CPU/RAM boot rows: 245760
pixels, zero differences. No late wrapped capture is used to prove boot rows.

Normal inventory contains seven real VFS ELF programs and no qualification
payloads. Mock construction/registration is qualification-only. Test hooks control
timing, removal and allocation failures; production syscalls deliver every record.

The initial sandboxed fetch could not write FETCH_HEAD; the authorized escalated
fetch succeeded. Remote master and peeled milestone_10 matched the accepted base;
milestone_11a was absent. `git diff --check` reported only preserved firmware CRLF
lines in submitted raw serial evidence, not source whitespace defects.

Physical hardware and the unrelated expanded RAM/CPU matrix were not executed.
M11a's contract explicitly requires QEMU only. Publication is recorded in the
reviewer's final handoff after remote verification, not asserted by this evidence.
