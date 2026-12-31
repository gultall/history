# M39f corrective qualification evidence

- **Milestone:** M39f — File and directory quarantine
- **Branch:** `milestone_39f_dev`
- **Accepted M39e base (peeled):** `c5f156337a7785b801082247a6a6c52390685aac`
- **Independent review return:** `106992a009e7d41a254c6dcef302b6f37d143b97` (reviewed `d21b417eb19635d37baf8a861891d2589c8d0c3d`)
- **Final executable commit:** `f85c35284f3e7fe5b5ebfea04889b0765566bbc1`
- **Final code/harness commit before handoff:** `b0eeec1fe7089421a5a1d8ba702567eae429d8e3`

## Tested images (`images.sha256`)

- `build/m39f-fixup-system.img` (`dc8d87f6a73ae815bb0187c507cdd7394f6246dc3e0ca1c505377efc2efcb239`) — rebuilt from `f85c35284f3e7fe5b5ebfea04889b0765566bbc1`
- `build/m39f-fixup-boot-cand/boot.img` (`b7eeb6e17c3806931b72689ddc1c23ae7efbe78b4455ee8712fb11763fb90deb`) — installed candidate image enrolled with `build/m39c-fixup5-installed/boot.img` (`enrolled.img` SHA-256 `addc5bca5e50dc037795a1195518b1bfe3d8fa59bc30c1d4307ddc54dc653922`)
- `build/m39f-boot-ref/boot.img` (`f95d2b171d57c7876075795a4f414109ff1e23b44ff92803ba56fbe79465f6b4`) — accepted M39e reference image (`c5f156337a7785b801082247a6a6c52390685aac`) with matching `enrolled.img`

## Commands executed

1. `just fmt && just lint` — PASS
2. `cargo test -p ponderosa-core` — PASS (92 passed, 0 failed, 1 ignored external trackpad replay)
3. `git diff --check master HEAD -- ':!qualification/evidence/**'` — PASS
4. `python3 tools/ponderosa.py build --system --system-image build/m39f-fixup-system.img` — PASS
5. `python3 tools/qualify_m39f.py --system /ARCHIVE/checkout/build/m39f-fixup-system.img --enrolled /ARCHIVE/checkout/build/m39c-fixup5-installed/boot.img --output /ARCHIVE/checkout/build/m39f-fixup-qualify --accel kvm` — PASS (host KVM, 4 vCPUs, 1 GiB RAM, OVMF, virtio-blk ext4, virtio-fs; includes R-M39f-01 `empty-attr` 4100-byte read/stat/list/edit-refusal and guest/host fsck, R-M39f-02 256-byte ext4 `-2` vs virtio-fs `-36` lookup, R-M39f-04 same-volume and cross-volume shebang launch acceptance, strict late-page probe timeout, File Manager copy, reboot persistence, and orphan recovery)
6. `PYTHONPATH=tools python3 build/m39f-review-paging.py /ARCHIVE/checkout/build/m39f-fixup-system.img /ARCHIVE/checkout/build/m39c-fixup5-installed/boot.img /ARCHIVE/checkout/build/m39f-fixup-paging --ext4 --accel kvm` — PASS (`M39d installed paging and virtio-fs passed (kvm, ext4=True, injection=False)`)
7. `python3 tools/qualify_boot_time.py --reference-commit c5f156337a7785b801082247a6a6c52390685aac --candidate-commit f85c35284f3e7fe5b5ebfea04889b0765566bbc1 --accel kvm /ARCHIVE/checkout/build/m39f-boot-ref/boot.img /ARCHIVE/checkout/build/m39f-fixup-boot-cand/boot.img /ARCHIVE/checkout/build/m39f-fixup-boot-time` — PASS (`within_threshold`: M39e median **9,335.667 ms**, M39f median **9,318.800 ms**, delta **−16.867 ms / −0.181%**)
