# M39d corrective qualification (R-M39d-01, R-M39d-02)

Requalified the corrective runtime commit `8874cf33c0c064938d0be4c49d9af3f8ed116d99`
on `milestone_39d_dev` using QEMU 11.1.3 and host KVM with four vCPUs, 1 GiB
RAM, writable ext4 on virtio-blk, and a real virtio-fs export.

- [Production ext4 result](production-native.txt) covers ETXTBSY on already-open
  and append descriptors, atomic replacement, old (17) and replacement (23)
  children, two-thread lazy page-in, pipe read into an untouched lazy ext4
  `.bss` page (with read-only failure atomicity and EOF, verified with the
  `arch::preemptible()` assertion in `Space::fill_disk`), write restoration
  after exit, and eager virtio-fs execution.
- [Injected ext4 result](injected-native.txt) and
  [pager trace](injected-pager.log) cover single-read coalescing on the
  two-thread lazy page, page-table allocation failure and rollback, failed disk
  page read (`reason=executable-io`), and an injected crash-digest delay
  (`CRASH_DIGEST_DELAY_START id=1` through `CRASH_DIGEST_DELAY_END id=1 retired=2`)
  during which two distinct process roots (`0x3e8ab000` and `0x3e860000`)
  retired on the global reaper independently before the exact old and
  replacement SHA-256 digests were persisted in
  [injected-crashes.jsonl](injected-crashes.jsonl).
- [Ramfs and virtio-fs result](ramfs-native.txt) passed on the production
  kernel.
- Orphan recovery verified the unlinked old inode remained
  [allocated with zero links](orphan-held.txt) before power cut, was
  [reclaimed after reboot](orphan-released.txt) while the replacement remained
  intact, and passed [read-only e2fsck](orphan-e2fsck.txt).
- The 4-vCPU / 512 MiB disk-backed regression (`ponderosa.qualify_case(4, 512)`)
  passed with host vCPU overlap 1.773.
- Splash pixel check recognized **Milestone 39d**; [fetch](fetch.txt) and
  [/sys/summary](sys-summary.json) reported release **0.39.4**.
- [Image SHA-256 fingerprints](images.sha256) identify the tested production,
  instrumented, and installed timing images.

Five fresh interleaved KVM boots per image compared accepted M39c
(`47f8dbfce5e4a83800d6cbe9cac82777aa78bad9`) and candidate
`8874cf33c0c064938d0be4c49d9af3f8ed116d99` on byte-identical enrolled data:
M39c median **9,479.823 ms**, M39d candidate median **9,443.216 ms**
(**−36.607 ms / −0.386%**, `within_threshold`).
[Boot summary](boot-summary.json) · [Per-boot records](boot-runs.tar.gz)
