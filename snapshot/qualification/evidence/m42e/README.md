# M42e performance, attribution, and wrap/pressure evidence

Collected on Linux x86-64 with host KVM, QEMU 11.1.3, 4 vCPUs, 1 GiB RAM,
raw virtio-blk (`cache=writeback`, host flushes enabled), one outstanding write.

## Source and fixture identities

- Source commit: `f82a8d4f94db8ee9b0ea6e95ff78c8129049695f`
- Benchmark image (`PONDEROSA_M42B_PROFILE=1`):
  `build/m42e-fixup/bench.img` SHA-256 `73bea8fc27c3472c615f71d422bf9c8dd5234d75159bcb7202371c61f5a4875b`
- Qualification/attribution image (`PONDEROSA_M23_TESTS=1`):
  `build/m42e-fixup/test.img` SHA-256 `a7cdcae9db4e82716e37f05a1ad7524be9bb560972484c6e7e308bfa50990cc4`
- Enrolled fixture:
  `build/m42d-installed-final/boot.img` SHA-256 `b4e2273e56965f6d8f9886ea50cee1f243beb9284bdb1dd26551a27714daa14f`

## Archive contents (`raw-trials.tar.gz`)

- `bench-paced/`: three byte-verified runs of
  `python3 tools/profile_m42b.py ... --mode bench --suite io --runs 3`
  (raw `io.txt`, `timing.json`, `serial.log`, and `metadata.json`).
  - 4 KiB growth p50 / p95: `15.20 / 81.56`, `16.71 / 83.41`, `15.43 / 64.20` ms (median **15.43 ms**).
  - 4 KiB overwrite p50 / p95: `15.30 / 49.30`, `15.33 / 49.71`, `16.59 / 51.97` ms (median **15.33 ms**).
  - Full I/O suite QMP deltas: `3172 / 1307`, `3174 / 1311`, `3160 / 1300` writes / flushes.
- `attrib/batched-{1,2,3}.csv` and `attrib/unbatched-{1,2,3}.csv`:
  three matched 64-op growth + 64-op random-overwrite runs varying only
  contiguous journal batching (`write_log_batch` on vs. off) with rolling
  checkpoint timing held constant, driven by `run_attrib.py`.
  - 4 KiB growth: batched median **15.44 ms** (228 log writes, 264 flushes) vs.
    unbatched median **16.97 ms** (614 log writes, 268 flushes) — batching
    cuts log write requests by 62.9% and median latency by 1.53 ms.
  - 4 KiB overwrite: batched median **16.01 ms** (221 log writes, 250 flushes)
    vs. unbatched median **16.09 ms** (411 log writes, 246 flushes) — batching
    cuts log write requests by 46.2%.
- `attrib/pressure-events.csv`:
  138 synchronous 4 KiB growth writes with background checkpointing held to
  isolate steady-state, foreground checkpoint pressure, and ring-wrap events:
  - Steady state (n=49): median **16.63 ms**, 3 log writes/op, 3 flushes/op.
  - Checkpoint pressure (n=89): median **32.41 ms** (max 43.13 ms), 4 log writes/op, 5 flushes/op.
  - Journal ring wrap (op 137, n=1): **43.13 ms**, 5 log writes, 5 flushes.
