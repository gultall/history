# M39f corrective qualification evidence (R-M39f-05)

- **Milestone:** M39f — File and directory quarantine
- **Branch:** `milestone_39f_dev`
- **Accepted M39e base (peeled):** `c5f156337a7785b801082247a6a6c52390685aac`
- **Independent review return:** `38f672c48eb155ea5e1b5f56b905b1d5d1ebeb9e` (reviewed `35c2aaecc2753c5d4b30efe0ab01dd5c42d5861c`)
- **Final executable commit:** `9a0e27f18dc32ba509999ba3230b0f33d8ea50b7`
- **Final code/harness commit before handoff:** `a9ccd7fcb22517d5732f11df3bcf188952efd354`

## Tested images (`images.sha256`)

- `build/m39f-fixup2-system.img` (`eda44ea539945c87ed894c49e8a0373058e668cfaa95eb88048484bc2688dc21`) — rebuilt from `9a0e27f18dc32ba509999ba3230b0f33d8ea50b7`
- `build/m39f-fixup2-boot-cand/boot.img` (`3e780113d482d9d5e3e65ab496ac9b296f8e5085d0dbb0c8e88744b86b8bce46`) — installed candidate image enrolled with `build/m39c-fixup5-installed/boot.img` (`enrolled.img` SHA-256 `addc5bca5e50dc037795a1195518b1bfe3d8fa59bc30c1d4307ddc54dc653922`)
- `build/m39f-boot-ref/boot.img` (`f95d2b171d57c7876075795a4f414109ff1e23b44ff92803ba56fbe79465f6b4`) — accepted M39e reference image (`c5f156337a7785b801082247a6a6c52390685aac`) with matching `enrolled.img`
- `build/m39c-fixup5-installed/boot.img` (`9047e52c092ff22956413c962e9ccd8a84b4b2766584e215e409addd813ab9f2`) — enrolled data source

## Commands executed

1. `just fmt && just lint` — PASS
2. `cargo test -p ponderosa-core` — PASS (92 passed, 0 failed, 1 ignored external trackpad replay)
3. `git diff --check master HEAD -- ':!qualification/evidence/**'` — PASS
4. `python3 tools/ponderosa.py build --system --system-image build/m39f-fixup2-system.img` — PASS
5. `python3 tools/qualify_m39f.py --system /ARCHIVE/checkout/build/m39f-fixup2-system.img --enrolled /ARCHIVE/checkout/build/m39c-fixup5-installed/boot.img --output /ARCHIVE/checkout/build/m39f-fixup2-guest --retain-fixture /ARCHIVE/checkout/build/m38c-independent-r4/keep --accel kvm` — PASS (host KVM, 4 vCPUs, 1 GiB RAM, OVMF, virtio-blk ext4, virtio-fs; includes the full M39f demonstration, new sparse eager-staged ext4 launch denial regression, and Bitblast keep-data reinstall verification for both `marked` and `unmarked` `/state/runas.jsonc` with preserved data disk and clean host `e2fsck -fn`)
6. `PYTHONPATH=tools python3 build/m39f-review-paging.py /ARCHIVE/checkout/build/m39f-fixup2-system.img /ARCHIVE/checkout/build/m39c-fixup5-installed/boot.img /ARCHIVE/checkout/build/m39f-fixup2-paging --ext4 --accel kvm` — PASS (`M39d installed paging and virtio-fs passed (kvm, ext4=True, injection=False)`)
7. `python3 tools/qualify_boot_time.py --reference-commit c5f156337a7785b801082247a6a6c52390685aac --candidate-commit 9a0e27f18dc32ba509999ba3230b0f33d8ea50b7 --accel kvm build/m39f-boot-ref/boot.img build/m39f-fixup2-boot-cand/boot.img build/m39f-fixup2-boot-time` — PASS (`within_threshold`: M39e median **9,343.628 ms**, M39f median **9,371.420 ms**, delta **+27.792 ms / +0.297%**)
