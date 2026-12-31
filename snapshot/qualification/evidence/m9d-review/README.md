# Independent M9d validation evidence

Reviewed branch milestone_09d_dev, final submitted commit
31e644b8aa7d7799cdb091f7349a495d57ae34f3; accepted M9c base
e20eb39cd3f4c4c95704138a3c0f29c7be90baba. All executable inputs match the
implementation's source-inputs.sha256 (91 entries). Review changes are documents
and evidence only. Manifests' dirty flags reflect these review artifacts.

Environment: Rust 1.99.0, Python 3.15.0, QEMU 11.1.3, q35 multithreaded TCG,
pinned Limine/OVMF, 128 MiB, one/four CPUs. JSON manifests retain exact QEMU
arguments, tool/platform identities, affinity and artifact fingerprints. The
qualification manifest is the final four-CPU invocation; separate case JSON/logs
retain both runs. Only cases executed in this review are included.

## Independently executed commands

```sh
just fmt
rustfmt --edition 2024 --check payloads/lib/ponderosa.rs
just lint
just test
sha256sum -c qualification/evidence/m9d/source-inputs.sha256
just qualify-m9d
just build
python3 tools/demo_m1.py --expect-filesystem --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 1 --ram 128 --seconds 0 --output build/m9d-review-demo1
python3 tools/demo_m1.py --expect-filesystem --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --capture-splash --width 1600 --height 1200 --cpus 4 --ram 128 --seconds 0 --output build/m9d-review-demo4
python3 tools/check_framebuffer.py build/m9d-review-demo4/framebuffer.ppm build/m9d-review-demo4/serial.log
```

All passed. Host tests: 16 Rust, 26 Python. Clippy covers all configured normal,
qualification and boot-panic variants with warnings denied. Qualification exits
33: one CPU 42.89 s, four CPUs 22.43 s. Four-CPU measured execution overlap is
2.015 (parallel workers), 2.529 (VM workers). Qualification kernel SHA-256 is
`a294b99fba499576be2d56e44282dbf1913f2f9a1cea8a8dc4c5a2068c148da3`, identical to
implementation evidence. No final check failed or needed a retry.

Normal demonstrations passed C/Rust filesystem and inherited IPC, shared sync,
delegation, VM, commitment, demand, mutex, semaphore and A/B/C checks. Captures
were independently viewed. Four-CPU splash and runtime show the expected output;
boot-summary comparison covers 307200 pixels with zero mismatches. The one-CPU
screen wrapped to later B/C and semaphore output; no retained boot-summary claim
is made for that capture. PNGs are lossless conversions of guest PPMs; manifests
hash original PPMs retained in build/.

## Independent M9c baseline reconstruction

```sh
git clone --shared --no-checkout /ARCHIVE/checkout /tmp/ponderosa-m9d-review-baseline
cd /tmp/ponderosa-m9d-review-baseline
git switch --detach 9453472
git apply /ARCHIVE/checkout/qualification/evidence/m9d/m9c-backing-probe.patch
just qualify-m9c
```

The isolated checkout has no production modifications: planning commit 9453472
has exactly accepted M9c executable/build inputs. Inspected probe adds only the
controlled population and its driver call. The patch includes the new untracked
ipc_storage_tests.rs. Both baseline runs passed: one CPU 41.97 s, four CPUs
23.76 s. `baseline/` preserves their logs, manifests and case JSON. The original
submitted observation patch remains under ../m9d/ for reproduction.

| 32-record population | M9c frames, both CPUs | M9d frames, both CPUs |
| --- | ---: | ---: |
| Endpoints, two slots, object wrappers and ordinary handles | 224 | 71 |
| Batches with two prepared grants each | 96 | 5 |
| Directories and entries including one-byte name buffers | 96 | 34 |
| Total | 416 | 110 |

Independent reduction: 306 frames, 73.56%. Incremental costs include retained
payload/name pages and depend on preexisting slab occupancy. Guest assertions
check packed addresses, alignment and exact frame/live-slot recovery, not only
printed totals. Four workers exercise 40 cycles of 24 handles and 48 prepared
grants, with distinct CPU participation required on SMP. Inherited tests inspect
rollback, zero-frame receive, close, death, cancellation, cycle rejection and
iterative depth-384 destruction through production mechanisms.

## Scope and exception

The founder replied **“accept QEMU only validation”** to the review's explicit
M9d ThinkPad-evidence question. No physical test or flashing occurred. This
exception applies to M9d only. M12c version maintenance does not yet apply;
the observed legacy splash says MILESTONE 02 as expected at this stage.

The unchanged wider device/RAM matrix was not repeated. The affected allocator,
process, VM, IPC, attachment, synchronization and filesystem guest regressions
were executed because Shared/handle backing crosses those ownership boundaries.
`remote-before.txt` records preflight master and M9c at the accepted base, with
M9d absent. Publication results belong in the final reviewer handoff, not in a
post-publication edit to the tagged report.
