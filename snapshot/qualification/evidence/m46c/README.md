# M46c implementation evidence

The production system image built successfully. The four-vCPU KVM
recovery run verified the Milestone 46c splash and release `0.46.3` in
`/sys/summary` and `fetch`. It also passed native PIE startup, hosted
descriptors, TLS churn and rollback, loader introspection, dependency
cycle handling, direct image admission and protection fault tests.

```sh
PONDEROSA_M46A_TESTS=1 python3 tools/ponderosa.py build --system --system-image LOADER_FIXTURE
python3 tools/qualify_m46a.py LOADER_FIXTURE OUT --cpus 4 --release 46c --recovery-only
```

Kernel formatting and Clippy passed for production and for the
qualification builds with the M46c diagnostics enabled. The ten focused
ELF host tests passed.

## Clean image frames

Editor, a separately packaged Paint, and JSON Editor independently mapped
the installed UI library on four KVM vCPUs. Their resident sample contained
72 eligible leaves backed by 35 clean frames and seven private frames for
the remaining resident library pages. The previous private-page policy
would have required one frame for each of those 72 eligible leaves.

The guest probe exercised PROT_NONE and re-enabled read access on a clean
UI page, checked its bytes, and unloaded that view. With the desktop
applications still running, it requested eviction of UI pages and the
replacement fixture page through the normal revocation path. Editor opened
its file picker again after eviction. The original inode's two mappings
shared a frame before the rename, then refaulted the original bytes after
a remote TLB acknowledgement and final pin release. A new process saw the
replacement bytes, and the old processes retained their distinct writable
state. Both ext4 inode numbers were free after the last mappings and names
were released. [Selected trace and disk checks](replacement.txt)

The forced eviction fixture selects only the two exercised workloads. An
earlier diagnostic attempted a full sweep while tracing every mapping and
closed the guest's application windows. Production reclaim sizes each
batch to the allocator's shortfall, skips busy roots, and retries later
through the normal allocation path. The opt-in tracing build has no
production syscall or wrapper changes.

```sh
PONDEROSA_M46C_TESTS=1 python3 tools/ponderosa.py build --system --system-image IMAGE
just qualify-m46c IMAGE ENROLLED OUT
```

The scoped qualification image SHA-256 was
`4fd04ab9b616153cace56804174c44f7bf8910533f8159bb317dd2ac2811ef26`.
The desktop exercise used the KVM fixture.

## Eager anonymous allocation

Each trial used four KVM vCPUs, 2 GiB of guest RAM and the same q35 and
qemu64 CPU settings on an AMD Ryzen AI 9 HX PRO 370 running Fedora Linux
7.3.9. One thread eagerly backed 1,024 regions of 1 MiB each. Both probes
checked all bytes for zero outside the timed allocation and release phases,
and released the regions in reverse order. Linux 7.3.10 used a minimal
initramfs, 4 KiB pages and `mmap` plus `MADV_POPULATE_WRITE`. Linux used
direct kernel boot, and Ponderosa used the recovery shell with ext4. The
working set left headroom on both guests.

| Image | Allocation median (ms) | Release median (ms) |
| --- | ---: | ---: |
| M46b | 295.129 | 4.808 |
| M46c | 96.765 | 5.434 |
| Linux | 207.508 | 22.567 |
| M46c final repeat | 87.532 | 5.323 |

| Image | Trial | Allocation (ns) | Release (ns) |
| --- | ---: | ---: | ---: |
| M46b | 1 | 654493797 | 4814858 |
| M46b | 2 | 291828711 | 4786921 |
| M46b | 3 | 301675213 | 4808432 |
| M46b | 4 | 295129130 | 4845588 |
| M46b | 5 | 291211593 | 4760661 |
| M46c | 1 | 536465109 | 5419125 |
| M46c | 2 | 205407950 | 5943214 |
| M46c | 3 | 96764533 | 8190147 |
| M46c | 4 | 86112620 | 5118807 |
| M46c | 5 | 93227212 | 5433931 |
| Linux | 1 | 701299401 | 21154759 |
| Linux | 2 | 292173796 | 22859495 |
| Linux | 3 | 207508245 | 22777490 |
| Linux | 4 | 180621352 | 22567444 |
| Linux | 5 | 124921664 | 21443352 |
| M46c final repeat | 1 | 499928622 | 5258210 |
| M46c final repeat | 2 | 84663832 | 5322743 |
| M46c final repeat | 3 | 87531795 | 5324419 |

The instrumented three-trial series measured the phase medians below. The
page scrub dominated, so M46c replaces the byte-oriented clear with
`rep stosq` over the exclusive per-CPU frame alias. The allocator clears
each frame before publishing its leaf.

| Image | Frame funding (ms) | Zeroing (ms) | Table preparation (ms) | Leaf publication (ms) |
| --- | ---: | ---: | ---: | ---: |
| Before scrub change | 53.971 | 310.279 | 17.629 | 20.527 |
| After scrub change | 53.834 | 136.633 | 17.646 | 20.515 |

The fixed-size and profiling series are separate from pressure validation.
The four-vCPU, 512 MiB M21 VM fixture reached zero free frames and checked
failure rollback, eager zero-fill, exact frame recovery and SMP invalidation.

```sh
just bench-m46c-vm OUT --image IMAGE --runs 5
just bench-m46c-vm LINUX_OUT --linux-kernel VMLINUZ --runs 5
PONDEROSA_M46C_VM_PROFILE=1 python3 tools/ponderosa.py build --system --system-image PROFILE_IMAGE
python3 tools/qualify_m21_vm.py --cpus 4 --ram 512
```

The measured production images have these SHA-256 fingerprints.

| Image | SHA-256 |
| --- | --- |
| M46b | `563a50d8644b7c947f57fea624376e935ee2c509e49264e7a0c3d9bf07243e25` |
| M46c | `119c3705a8deb73b0cc2cdc8a6715219ae654532e4c05aa1f084978fd0eb211d` |
| M46c final repeat | `1afcb9e469cf102786570971076879e3a86d1cdb8220af6f2a1eba65b540ab71` |

## Corrective validation (`R46C-01`, `R46C-02`, `R46C-03`)

Following the independent review at `43a44eff`, commits `5c47aee7`, `8a9e8708`,
and `f04db6e3` on `milestone_46c_dev` resolved `R46C-01` (blocking), `R46C-02`,
and `R46C-03`, and added four `stay_active` worker threads in
`payloads/qualification/m46c_image.c` so the replaced executable's root stays
active on remote vCPUs during `0x16d` revocation. All behavioral kernel edits
are gated under `#[cfg(feature = "m46c-image-tests")]`; `core/`, `docs/`,
`payloads/lib/`, and non-`m46c-image-tests` kernel paths are functionally
unchanged, so the prior M46a loader, M21 VM pressure/race, and VM-003 phase
profile kernel evidence remains valid.

### Updated image fingerprints (`f04db6e3` / `8a9e8708` kernel)

| Image (`build/m46c-fixup1/`) | SHA-256 |
| --- | --- |
| `test.img` (`PONDEROSA_M46C_TESTS=1`) | `d5585245e94f1b979ca79a0a546a1a07e6fd745f95ba97d238ff63e822e30965` |
| `prod.img` (clean production build) | `6912d9a5fa62361e2fc002492919f79af31ac54ab403f0f22b1aef840e492d63` |

### Repeatable KVM desktop qualification (`just qualify-m46c`)

Three consecutive 4-vCPU KVM runs (`build/m46c-fixup1/run1`, `run2`, `run3`)
against `build/m46c-fixup1/test.img` and `build/metrics46b/candidate/boot.img`
passed end-to-end:

- Resident UI sample (matched by `(mount=1, inode=182)` across live mappings):
  `roots=3`, `shared_leaves=68`, `clean_frames=33`, `shared_offsets=33`,
  `private_frames=7` (including distinct writable private frames per root).
- Targeted eviction (`0x16d` selected-mapping accounting):
  `M46C RECLAIM mount=1 inode=182 ui_leaves=68 ui_frames=33 probe_leaves=2 probe_frames=1`
  on all three runs, with remote SMP TLB shootdown acknowledgements
  `remote=1`, `remote=2`, and `remote=2`.
- Negative in-guest probe checks passed: non-`m46c_image` processes received
  `-13` (`-EACCES`), an unmatched selector after anonymous alloc/unmap returned
  `0`, and repeating eviction on `IMAGE_PROBE_VA` before resuming old children
  returned `0`.
- Post-eviction Editor `Ctrl+O` refault correlation: `ui_refaults=32` on all
  three runs, matching revoked `(root, va)` UI addresses to subsequent fills at
  the same `(mount=1, inode=182, offset)`.

### Linux and Ponderosa VM benchmark reliability (`R46C-02`)

```sh
just bench-m46c-vm build/m46c-fixup1/linux-bench --linux-kernel /lib/modules/7.3.10-300.fc45.x86_64/vmlinuz --runs 5
just bench-m46c-vm build/m46c-fixup1/ponderosa-bench --image build/m46c-fixup1/prod.img --runs 3
```

- Linux 7.3.10 direct-boot control: 5/5 runs passed with zero `Kernel panic`
  lines in `linux-0.log`..`linux-4.log` (median `444.823 ms` allocation,
  `22.939 ms` release).
- Ponderosa `prod.img` sanity series: 3/3 runs passed (median `117.880 ms`
  allocation, `5.197 ms` release).
