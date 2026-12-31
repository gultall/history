# M17 corrective qualification

The corrected guests and host checks were run from clean source commit
`007d740553333671b246fd6f29b9e32c8f22abd1`. QEMU 11.1.3 used q35, TCG, OVMF,
128 MiB and one or four virtual CPUs. The qualification manifest records the
Git tree, firmware, kernel, disk image and packaged-version SHA-256 hashes.
Guest records include the QEMU command used by each profile. The packaging
comparison and every selected M17 guest's splash check verified Milestone 17.
The authority guest also read the version through the ordinary filesystem path.
[Run manifest](results.json) · [File fingerprints](sha256.json)

| Check | Result |
| --- | --- |
| `just fmt`, `just lint`, `just build`, `cmp config/version.jsonc build/version.jsonc` | Passed |
| `cargo test -p ponderosa-core` | 49 passed |
| `PYTHONPATH=tools python3 -m unittest test_version test_init_config test_command_metadata test_ponderosa` | 47 passed |
| `python3 tools/qualify_m17.py`, selected cases listed below | Passed on 1 and 4 CPUs |
| `python3 tools/qualify_m16_input.py` | Pointer authority, report overflow and recovery passed on 1 and 4 CPUs |
| `python3 tools/qualify_m12a.py` with `--cpus 1 --timeout 45` and `--cpus 4 --timeout 55 --no-build` | Both guests exited 33 and passed native spawn, reduced grants, cancellation and exact partial-funding rollback |
| `python3 tools/qualify_m12a.py --ipc` with `--cpus 1` and `--cpus 4 --no-build` | Both guests exited 33 and passed IPC, attachment, allocator, handle-index and teardown checks |

Re-run the selected desktop cases with the following command. It uses a fresh
build per case. During the recorded run, normal and text used the same normal
image. Each selected case ran with both CPU counts.

```sh
python3 tools/qualify_m17.py --case authority --case normal --case text \
    --case input-virtio --case input-ps2 --case pre-spawn --case supervisor \
    --case early-exit --case refresh --case timeout
```

The `authority` guest verifies PRESENT before ACQUIRE, ordinary version-1 and
version-2 metadata with ENOTTY, denied direct access and redelegation, two
animated surfaces, hardware pointer and keyboard delivery, compositor
replacement, stale endpoint EPIPE, domain retirement and shell restoration.
The raw-input guests exercise explicit diagnostic grants, revocation during
in-flight operations, grant windows, blocked reads and PS/2 drain. The fault
cases cover startup funding, supervisor acquisition, publication cleanup,
geometry invalidation and terminal DMA quarantine.

The negative run used the kernel at review checkpoint `beedbde` with only
the attached payload and driver patch. The driver checks the same PRESENT
result before ACQUIRE. Init acquired the version-2 lease and the child logged
`M17 child PRESENT before ACQUIRE result -13`. The host exited 1 at the
assertion. Use a standalone source export of `beedbde`, apply the patch with
`git apply`, and run `python3 tools/qualify_m17.py --case authority --cpus 1`
to reproduce it. The sandbox initially rejected QEMU's local QMP socket.
The reported negative and corrected guest executions used local socket
permission. [Negative run manifest](red/result.json)

The first combined runner carried the pointer fixture's environment into the
process build. Limine reported a high-memory allocation failure before kernel
entry at 128 MiB. The same diagnostic image completed on one CPU at 256 MiB.
The process and IPC results in the table come from separate clean checkouts
using their standard build profiles at 128 MiB.
[Diagnostic record](boot-probe/result.json)

Serial logs and process/IPC manifests are retained with this evidence.
Independent evidence for the reviewed source remains in its original directory.
The historical M12d seat suite was excluded. No physical hardware was used.
[Corrective handoff](../../../docs/M17-CORRECTIONS.md) · [Historical independent result](../m17-review/results.json)
