# M39g qualification evidence

The production system image was built from the runtime at
`7157ba11c9ac0c2db3483614e4f913c4f5adfee5`. Its SHA-256 is
`531772abb206f710bbae17c3bcf754655926c9f8245bfe0522634a6fd9c26dc3`.
The installed KVM guest used QEMU 11.1.3, OVMF, four CPUs, 1 GiB of RAM,
and virtio-blk ext4. The runnable fixtures were seeded into a disposable
copy of the enrolled data volume.

- [Installed results](installed-results.tar.gz) contain the argument
  witness, redirected stdout, user-visible version, allocation and
  directory-admission statuses, graphical captures, and the one-shot
  quarantine query I/O fault.
- [Paging regression](paging-regression.txt) covers the previously accepted
  M39d executable identity, demand read and reclamation paths on this image.
- [Boot summary](boot-summary.json) and [per-boot evidence](boot-runs.tar.gz)
  contain five successful boots per image, in interleaved order. The data
  volume for both installed timing images had SHA-256
  `addc5bca5e50dc037795a1195518b1bfe3d8fa59bc30c1d4307ddc54dc653922`.
- [Removable results](removable-results.tar.gz) contain the native USB and
  NVMe classification checks and the corresponding File Manager and Image
  Viewer captures. The separate build with `PONDEROSA_TRACKPOINT_TESTS=1`
  supplied a standard PS/2 mouse for QEMU's USB-root firmware desktop.
  Its system image SHA-256 was
  `20ee0e9e18df006e48db06385e0cc532ab38e7b5a0e7bdf1ce9fbd7197535bd6`.
