# M39g corrective qualification evidence (R-M39g-01 through R-M39g-03)

The corrective production system image was built from final production runtime
commit `50236530b926cbc9c50981cd19cddd9dacf77e2a` (following kernel/ABI
correction `34df526c` and review return `ed773b0a`). Image digests are recorded
in [images.sha256](images.sha256):

- Production system image (`build/m39g-fixup-system.img`):
  `e013cbd93a993cceb593e9cb2189b8430e514eff928384f44c83658b0a274a50`
- PS/2 removable-media test image (`build/m39g-fixup-usb-ps2.img`,
  `PONDEROSA_TRACKPOINT_TESTS=1`):
  `63b535c22a3b018e7b55ba59b4fe4cf77bd5c5adbf86574b4c24a80007154b13`
- Enrolled data volume SHA-256 (identical for reference and candidate):
  `addc5bca5e50dc037795a1195518b1bfe3d8fa59bc30c1d4307ddc54dc653922`

All installed guest runs used Linux KVM, QEMU 11.1.3, OVMF, four vCPUs, and
1 GiB RAM on disposable disk copies.

- [Installed results](installed-results.tar.gz) contain the CLI witnesses,
  new R-M39g-01 directory-manifest browsing (`dir-manifest-browsed-always.png`,
  `dir-manifest-open-contents.png`, `dir-manifest-cli-status`), R-M39g-02 and
  R-M39g-03 native probe results (`guard-probe-status`, `memory-probe-status`),
  album captures, OS release (`Milestone 39g` / `0.39.7`), quarantine query I/O
  fault capture, and removable USB/NVMe statuses and serial logs.
- [Paging regression](paging-regression.txt) records the passing M39d writable
  ext4 paging and virtio-fs regression on the corrective image.
- [Boot summary](boot-summary.json) and [per-boot records](boot-runs.tar.gz)
  compare accepted M39f (`9bd041136884818fc164a024f395d0059b41b209`) against
  `50236530b926cbc9c50981cd19cddd9dacf77e2a` across five interleaved KVM boots
  each: medians **9,366.862 ms** vs **9,337.259 ms** (**−29.603 ms /
  −0.316%**, `within_threshold`).
