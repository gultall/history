# M40e implementation qualification

The accepted reference is `7c6ffde6b7d0acaed9e4fb82ab9aac0eaaf02b4b`.
The [configurable mappings follow-up](configurable/README.md) records the
latest review runtime. The evidence below is for the original M40e runtime,
`b7d0162e852222301b2fa3054ef952f55170e1ec`, using the implementation driver
from that revision. The driver uses an installed, two-account enrolled data
fixture. It injects ordinary guest input and checks rendered windows, native
files and shell exit statuses.

```sh
python3 tools/ponderosa.py build --system-image build/m40e-review-system.img
just qualify-m40e build/m40e-review-system.img build/m40a-vm004-boot-candidate/boot.img build/m40e-review-complete --accel kvm
just qualify-m40e build/m40e-review-system.img build/m40a-vm004-boot-candidate/boot.img build/m40e-review-pickers --pickers --accel kvm
just qualify-m40e build/m40e-review-system.img build/m40a-vm004-boot-candidate/boot.img build/m40e-outcomes --open-outcomes --accel kvm
just qualify-m40e build/m40e-install.img build/m40a-vm004-boot-candidate/boot.img build/m40e-install-recovery --recovery --accel kvm
```

## Installed guest evidence

The full association scenario passed on the review runtime.
[Installed serial log](installed-serial.log.gz)

- Set a personal JPEG default in File Associations. File Manager opened a
  `.jpg` in Editor, and Terminal opened the literal relative operand
  `photo with spaces.jpeg`. The application stayed open after the command
  returned. Find and the desktop shortcut used the same association.
  [Settings](association-selected.png) · [File Manager result](jpg-opens-in-editor.png) · [Terminal result](jpeg-with-spaces-opens-in-editor.png)
- Logged in under two accounts and returned to the original account. The
  second account used Image Viewer and the original account kept its
  preference. The installed image showed the authoritative splash and
  reported release 0.40.5 in both version commands.
  [Splash](version.png) · [fetch](fetch.txt) · [/sys/summary](sys-summary.json) · [Embedded manual](open-man.txt)
- The legacy `.jpg` exception opened JSON Editor before reset. Resetting
  the exception restored the MIME default for the alias. Resetting the
  JPEG default restored Image Viewer. Find's Open button opened a JPEG,
  a text file and a directory. For the Bitblast executable it offered
  Open With. Explicitly opening the binary in Editor displayed the UTF-8
  diagnostic. [Find chooser](find-bitblast-chooser.png) · [Editor diagnostic](editor-invalid-utf8.png)
- The shell returned status 1 after dismissing the chooser for an unknown
  extension or missing saved handler. Open Once launched Image Viewer
  with status 0 and left preferences untouched. A missing path and a
  directory returned status 1. A native pathname of 4,252 bytes opened
  in Editor with status 0.
  [Missing handler](unavailable-handler-chooser.png) · [Open Once](open-once-launches-image-viewer.png) · [Long pathname](long-native-path-opens-in-editor.png) · [Guest exit statuses](shell-statuses.txt)
- Verified current folder and ancestor navigation inside and outside Home
  in Open and Save, the Editor and Paint extension behavior and overwrite
  prompts, and JPEG filtering across folder navigation in Image Viewer.
  [Open ancestors](open-home-deep.png) · [Save ancestors](save-outside-ancestor.png) · [Editor overwrite](editor-confirm-auto-suffixed-destination.png) · [Paint overwrite](paint-confirm-auto-suffixed-destination.png) · [Filter in child](filter-retained-in-child.png) · [All Files](all-files-restores-extensionless.png) · [Serial](picker-serial.log.gz)
- The recovery shell returned status 1 with the unavailable-session diagnostic
  and status 2 on incorrect usage. The later Editor-only fix does not affect
  these command paths. [Recovery serial](recovery-serial.log.gz)

## Boot-time comparison

Rebuilt M40d from its accepted source archive and prepared both installed
images with the same enrolled data and automatic login disabled. The enrolled
partition SHA-256 on both images was
`addc5bca5e50dc037795a1195518b1bfe3d8fa59bc30c1d4307ddc54dc653922`.
Fresh snapshots, KVM, four vCPUs, 1 GiB, QEMU and OVMF matched. The summary
includes individual phase medians and both installed image hashes.
[Boot summary](boot-summary.json) · [QEMU commands, timings and serial logs](boot-runs.tar.gz)

| Median in milliseconds | Accepted M40d | Review M40e |
| --- | ---: | ---: |
| Firmware and loader | 5,714.59 | 5,699.97 |
| Kernel and services | 3,777.41 | 3,765.70 |
| vCPU start to graphical sign-in | 9,491.99 | 9,459.51 |

Five attempts completed per image. The total median decreased 32.48 ms
(0.34%), within the regression threshold.
