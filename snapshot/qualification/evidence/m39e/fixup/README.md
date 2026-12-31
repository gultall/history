# M39e corrective qualification (R-M39e-01, R-M39e-02, R-M39e-03, R-M39e-04)

Qualified the corrective `milestone_39e_dev` tip `1eaa2a1421d454c1c20adb4c5624f0b75e19af1e`
(accepted M39d base `4da05274f512c91473632fccd523a5688d9e86ea`, review return `93e335df`)
on x86-64 Linux using QEMU 11.1.3, OVMF, host KVM, four vCPUs, 1 GiB RAM,
writable ext4 on virtio-blk, and a real virtio-fs export.

- **R-M39e-01 (graphics build and dispatch):** `just fmt` and `just lint`
  (including `graphics-tests`) passed, along with Clippy for
  `m39e-mapping-tests` and combined `graphics-tests,m39e-mapping-tests`. The
  shared-surface `render_probe` ran end-to-end on KVM via
  `PONDEROSA_M36J_SESSION_PIN=1` and
  `tools/qualify_m36i.py --accel kvm --case session-retirement --version-label "Milestone 39e"`
  (`kvm: M36i session-retirement passed.`).
- **R-M39e-02 (UTF-8 BOM text classification):** In the production guest run,
  [Toybox parity output](parity.txt) matched host Toybox 0.8.12 byte for byte
  across `late.elf`, `plain text.txt`, `utf8-bom.txt` (`UTF-8 text`), and
  `image sample.png`, and [piped stdin BOM classification](bom-stdin.txt)
  matched host Toybox 0.8.12 (`UTF-8 text`). Host-share ELF
  [refusal output](refusal.txt) and [stderr diagnostic](error.txt) (`error -95`,
  status 1) preserved subsequent operand classification.
- **R-M39e-03 (attributable physical-frame reclamation):** In the instrumented
  guest run (`--inject`), [injected ext4](injected-ext.txt),
  [ramfs](injected-ram.txt), [triple wait](injected-triple.txt),
  [secondary mount](injected-mount.txt), [inode/block reclamation](reclaimed.txt),
  [read-only e2fsck](reclaimed-fsck.txt), and the
  [kernel trace](injected-trace.log) passed all assertions, including exact
  `M39E FRAME_ALLOC` / `M39E FRAME_RECLAIMED` matching with zero leaks across:
  - explicit `munmap` (`root=0x3ea0d000`: data `0x3ed3c000` + table `0x3ed19000`),
  - failed installation `TABLE_OOM` rollback (`root=0x3e9fc000`: table `0x3ed5b000` + data `0x3e9e6000`),
  - failed page-in `file-mapping-eof` (`root=0x3e9e5000`: data `0x3eaa3000`),
  - process exit teardown without `munmap` (`root=0x3ed5d000`: data `0x3ea0d000` + table `0x3ed86000`),
  - discarded stale fill (`root=0x3ed6f000`: data `0x3ed75000`).
  Five positive and negative verifier unit tests in `tools/test_qualify_m39e.py`
  passed.
- **Version and release:** Splash pixel verification recognized **Milestone 39e**;
  [fetch](fetch.txt) and [/sys/summary](sys-summary.json) reported **0.39.5**.
- **Fingerprints:** [Image SHA-256 manifest](images.sha256) records the tested
  production, instrumented, installed candidate, and M39d reference images.

Five fresh interleaved KVM boots per image compared accepted M39d
(`4da05274f512c91473632fccd523a5688d9e86ea`) and candidate
`1eaa2a1421d454c1c20adb4c5624f0b75e19af1e` on identical enrolled data:
M39d median **9,297.918 ms**, M39e candidate median **9,320.860 ms**
(**+22.942 ms / +0.247%**, `within_threshold`).
[Boot summary](boot-summary.json) · [Per-boot records](boot-runs.tar.gz)
