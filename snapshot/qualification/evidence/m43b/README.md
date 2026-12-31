# M43b Control Panel and Hardware corrections

These are lossless captures of the installed guest at 800×600 with four
vCPUs and 1024 MiB. Compare the [full panel study](../../../gui_mockups/m43/home.png)
with the [grouped directory](panel-groups.png) and [narrow window](panel-narrow.png).
The [Hardware tree](hardware-expanded.png) shows a class fallback for
1234:1111 alongside a database name for 1af4:1050. See also the
[collapsed category](hardware-collapsed.png) and [input nodes](hardware-end.png).

## Reproduction and results

These captures supersede the smaller artwork in 3e50b742. The build
uses the production changes through 58dc457f. The Hardware host decoder
test was finalized separately while the image built.

- Linux 7.3.8-300.fc45.x86_64, QEMU 11.1.3, KVM on the host. Each phase used
  its own installed copy of the enrolled data.
- `just build-system` passed with existing AWK parser warnings. Saved the
  production GPT image at `build/r43b5/system.img`, SHA-256
  `fa1b1e767695e5aa1985cf164465c800726f75e48793c2227c18c3b4959cff6f`.
  Checked the three partitions and compared packaged /etc/version.jsonc
  and /usr/share/licenses/pci-ids/LICENSE byte for byte with their sources.
  The installed /usr/share/hwdata/pci.bin matched the generated 862,551
  bytes. Neither /bin/system-properties nor /bin/lspci contained that blob.
- `just fmt lint`, `just test-window-policy` (169 passing tests) and
  `just test-command-metadata` (24 passing tests) passed. Coverage includes
  wrapping, keyboard and wheel navigation, target geometry, missing or empty
  inventories, PCI name matching, unknown IDs and index integrity.
- The following phases passed on this image. Use fresh output directories.

```sh
just qualify-m43b build/r43b5/system.img build/m42d-installed-final/boot.img build/r43b5/panel --phase panel --accel kvm
just qualify-m43b build/r43b5/system.img build/m42d-installed-final/boot.img build/r43b5/hardware --phase hardware --accel kvm
just qualify-m43b build/r43b5/system.img build/m42d-installed-final/boot.img build/r43b5/desktop --phase desktop --accel kvm
just qualify-m43b build/r43b5/system.img build/m42d-installed-final/boot.img build/r43b5/lspci2 --phase lspci --accel kvm
just qualify-m43b build/r43b5/system.img build/m42d-installed-final/boot.img build/r43b5/pci-missing2 --phase pci-missing --accel kvm
```

The framebuffer checks compared opaque pixels at native 48×48 for all
nine panel icons and the first Hardware category and device. The panel
phase checked selection and launched all nine entries
by keyboard and double-click. It narrowed the window and opened Font Viewer
from a wrapped row. The hardware phase checked the numeric IDs and selected
model text, toggled a group by pointer, Enter and Space, and checked Home,
End and wheel navigation. The desktop phase included System, Filesystem
Properties, Resource Monitor, input applets, Appearance, a second account
and reboot. System and fetch showed 2 CPUs and 754.6 MiB managed on a
768 MiB guest, then 4 CPUs and 1010.5 MiB managed on a 1024 MiB guest.
The splash showed Build M43b and the running release was 0.43.2.

All three command modes listed the same 11 addresses as /sys/pci. Help
and the installed manual were readable. Compare [normal lspci -nn](lspci-nn.txt)
with [the missing database run](lspci-missing.txt). Numeric-only output was
byte-identical. The [Hardware fallback](hardware-fallback.png) retained
the Virtio graphics description and numeric identity. The first test
expected class 0300 for the virtio GPU. The fixture reports 0380 for
that function and 0300 for the VGA adapter. Both phases passed after
correcting the assertion.

A host-side comparison with the [saved ThinkPad inventory](../thinkpad-hardware/pci.txt)
matched 29 of 33 functions. The four unmatched functions were 8086:a729,
8086:4fa1 and two instances of 8086:4fa4. The UI retains the numeric IDs,
location and class fallback for these devices. Physical qualification of
the touchpad predates the UI corrections. The revised windows were exercised
in QEMU only.
