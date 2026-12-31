# M39d corrective qualification (R-M39d-03, R-M39d-04)

Requalified the documentation and qualification-only corrections on
`milestone_39d_dev` (`7df78266` and `363bd114`), leaving the production kernel
and system image from `8874cf33c0c064938d0be4c49d9af3f8ed116d99` unchanged.

- Verified `build/m39d-fixup-system.img` and
  `build/m39d-fixup-timing-installed/boot.img` match the previously reviewed
  SHA-256 fingerprints in `qualification/evidence/m39d/fixup/images.sha256`.
  Built a fresh instrumented probe image `build/m39d-fixup2-probe.img`
  (`PONDEROSA_M39D_PAGING_TESTS=1`); see [images.sha256](images.sha256).
- Executed two independent instrumented ext4 KVM runs
  (`tools/qualify_m39d.py ... --accel kvm --ext4 --inject`) on QEMU 11.1.3 with
  four vCPUs, 1 GiB RAM, writable ext4 on virtio-blk, and a real virtio-fs
  export. Both passed, exercising both scheduling orders:
  - [Run 1 native result](injected-run1-native.txt) and
    [trace](injected-run1-trace.log): replacement (`0x3e984000`) and pinned old
    (`0x3e91b000`) children both paged in, retired, and completed causally
    between `CRASH_DIGEST_DELAY_START id=1` and
    `CRASH_DIGEST_DELAY_END id=1 retired=2`.
  - [Run 2 native result](injected-run2-native.txt) and
    [trace](injected-run2-trace.log): faulting victim (`0x3ea04000`) and
    replacement (`0x3e9ff000`) both retired and completed causally between
    `CRASH_DIGEST_DELAY_START id=1` and
    `CRASH_DIGEST_DELAY_END id=1 retired=2`.
- Re-ran the production ext4 KVM check (`--accel kvm --ext4`) with the updated
  native controller against the unchanged production image:
  [production-ext4-native.txt](production-ext4-native.txt).
- Passed `just fmt`, `just lint`, kernel Clippy for default,
  `m39d-paging-tests`, and `qualification,m39d-paging-tests`, and `just test`
  (92 core tests, 1 ignored external trackpad replay; 107 Python tool tests
  including 5 new positive and negative verifier tests in
  `tools/test_qualify_m39d.py`).
- Boot-time timing, ramfs, orphan-recovery, and disk-backed fixture evidence
  from `qualification/evidence/m39d/fixup/` remain applicable because the
  production kernel and system image are unchanged.
