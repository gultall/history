# M39d ext4 paging qualification

The full installed replacement probe ran on QEMU 11.1.3 and KVM with four
vCPUs, 1 GiB RAM, writable ext4 on virtio-blk and a real virtio-fs export.

- [Production native result](production-native.txt) covers write and truncate
  denial on an already-open descriptor, denial through an append handle,
  atomic replacement, the old and new child results, and restoring write
  access after exit.
- [Injected result](injected-native.txt) and [pager trace](injected-pager.log)
  cover an untouched ELF syscall-output buffer, two threads reading the same
  late ext4 page with one backing read, failed page-table allocation,
  rollback, and a failed backing read delivered as a process-local page
  fault. The [persisted crash records](injected-crashes.jsonl) include the old
  and replacement image digests.
- The power-cut run found the original inode [allocated with zero links](orphan-held.txt)
  while both old processes were parked. After restarting the guest it found
  [the old inode released and its replacement present](orphan-released.txt).
  The recovered data filesystem passed [read-only e2fsck](orphan-e2fsck.txt).
- The [ramfs and virtio-fs probe](ramfs-process-regression.txt) passed on the
  updated kernel. The [four-vCPU fixture regression](regression-512.json)
  reached M0_GUEST_PASS at 512 MiB, including ELF rollback, COW, sparse
  cleanup, process wait and shebang. [Guest serial log](regression-512.log.gz)
- A [separate NVMe smoke boot](nvme-boot.log.gz) discovered an emulated NVMe
  namespace, mounted system and data from it, launched init, and reached
  graphical sign-in. The [smoke driver](nvme-smoke.py) uses Ponderosa's
  native Q35 configuration with xHCI, VT-d and firmware display. An initial
  attempt using the standard virtio guest topology stopped before storage
  initialization.
- [fetch](fetch.txt) and [/sys/summary](sys-summary.json) reported release
  0.39.4. The release configuration and packaged version matched byte for
  byte on the final build.

The final boot comparison used the accepted M39c reference and the ext4
candidate on byte-identical enrolled data. [Boot summary](boot-summary.json) ·
[Per-boot records](boot-runs.tar.gz)
