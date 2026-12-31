# M40e corrective qualification — R40E-01 overlapping file-association edits

The corrected runtime is `cee050fc88dfdfe5657e51042158d7ca891db94a` on
`milestone_40e_dev`, based on accepted M40d
`7c6ffde6b7d0acaed9e4fb82ab9aac0eaaf02b4b` and independent review return
`d2ea7915`.

## Commands executed

```sh
just fmt
just lint
just test-settings
just test-file-manager
python3 tools/ponderosa.py build --system --system-image build/m40e-fixup-system.img
just qualify-m40e build/m40e-fixup-system.img build/m40a-vm004-boot-candidate/boot.img build/m40e-fixup-mappings --mappings --accel kvm
just qualify-m40e build/m40e-fixup-system.img build/m40a-vm004-boot-candidate/boot.img build/m40e-fixup-regression --accel kvm
python3 tools/qualify_boot_time.py build/m40e-timing-reference/boot.img build/m40e-fixup-installed/boot.img build/m40e-fixup-timing --reference-commit 7c6ffde6b7d0acaed9e4fb82ab9aac0eaaf02b4b --candidate-commit cee050fc88dfdfe5657e51042158d7ca891db94a --accel kvm
```

## Results

- Formatting, full configured Clippy (`just lint`), `just test-settings`
  (15 tests), and `just test-file-manager` (18 shared-UI, 29 Find, and 48
  File Manager tests, including 6 new R40E-01 baseline/conflict unit tests)
  passed.
- `qualify-m40e --mappings` passed on 4-vCPU, 1 GiB KVM:
  - Sequential custom MIME creation, editing, extension reassignment,
    **Ask each time** cancellation, and removal passed.
  - Disjoint overlapping edits across two open File Associations windows
    (Window 1 editing only JPEG's display name to `Reviewer JPEG` while
    Window 2 reassigned `jpeg` to `image/png` and saved first) preserved both
    changes (`types["image/jpeg"] == "Reviewer JPEG"` and
    `extensions["jpeg"] == "image/png"`).
  - Genuine same-mapping conflict across two open windows editing Bitmap's
    display name reported the conflict banner without overwriting
    `Second Bitmap`, and resubmitting Save applied `First Bitmap` while
    preserving `extensions["jpeg"] == "image/png"`.
  [Conflict banner](same-mapping-conflict.png) ·
  [Mapping serial](mappings-serial.log.gz)
- Default `qualify-m40e` passed on 4-vCPU, 1 GiB KVM: File Manager, Find,
  desktop shortcut, and `open` CLI honored the JPEG default, cross-account
  isolation, legacy exception precedence and reset, unavailable/unknown/long
  paths, splash **Milestone 40e**, and `fetch`/`/sys/summary` **0.40.5**.
  [Regression serial](regression-serial.log.gz) ·
  [fetch](fetch.txt) ·
  [/sys/summary](sys-summary.json) ·
  [Image SHA-256](images.sha256)
- Prior `--pickers` and `--recovery` evidence from the review run remains
  valid because the correction only touches `association_config.rs`,
  `associations.rs`, `association_editor.rs`, and `association_settings.rs`.
- Boot-time qualification (5 fresh interleaved KVM boots per image, 4 vCPUs,
  1 GiB RAM, QEMU 11.1.3, OVMF, identical enrolled data): accepted M40d
  median **9,334.83 ms**, corrected M40e median **9,309.30 ms**
  (**−25.52 ms / −0.27%**, `within_threshold`).
  [Boot summary](boot-summary.json) ·
  [Individual runs](boot-runs.tar.gz)
