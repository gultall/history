# M30a installer GUI qualification

The [four-phase contact sheet](four-phases.jpg) shows the native installer running in a four-vCPU, 1 GiB QEMU/KVM guest. The full scanouts show [Welcome](phase0.png), [Storage and Partitions](phase1.png), [Review & Confirm](phase2.png), [Installing Ponderosa](phase3.png), and [verified completion](complete.png). The storage and review captures show a split layout. The green stage bar reports the worker's current transfer fraction. Overall progress weights each applicable stage equally.

| Image | SHA-256 |
| --- | --- |
| `build/ponderosa-m30a-installer-usb.img` | `a4008ec7012b96ac1ab3bf0cf2b3d93529b746b4cc83715fc62ddb86e0095498` |
| `build/ponderosa-m30a-installer-reinstall.img` | `899e653dfd54b01ba511ac1e6f5cd3c7c398cb6c4976dba877a26ce7b9dc14fb` |

The second image carries the **Milestone 30a Reinstall** version label and is usable as a replacement USB. Both images contain the same installer machine code. The Menu label is **Installer**, the window title is **Ponderosa Installer**, and the executable and manual identifier remain `bitblast`. The installer ships only on the live system. The welcome banner and mountain rail use decorative crops from the supplied phase 0 artwork. The app renders its controls, partition maps, text, and progress from native state.

## Reproduce the graphical checks

Choose a new output directory for each run. The qualification driver creates and writes its own disposable image files. It supplies keyboard and pointer input through QMP, checks guest-rendered pixels at each step, removes the installer medium for boot checks, and inspects the resulting disks offline.

```sh
just qualify-m30a --image build/ponderosa-m30a-installer-usb.img \
  --replacement build/ponderosa-m30a-installer-reinstall.img \
  --output build/m30a-gui-local --accel kvm
python3 tools/qualify_m30a_corrections.py --image build/ponderosa-m30a-installer-usb.img \
  --output build/m30a-gui-local-corrections --accel kvm
```

The delivery runs used separate output directories for `--layout same` and `--layout split` on host shared memory. An earlier run exhausted the host's per-user `/tmp` quota during offline extraction of the 1 GiB root. Use a filesystem with room for both the temporary partition copies and the captured screens.

## Installation and replacement results

Both layouts passed fresh installation, detached desktop boot, cancellation and confirmed replacement. The same-disk run installed a 1 GiB root, preserved the spare disk byte-for-byte, and read its existing file through an external mount. Each installed desktop omitted the live installer. Each replacement boot displayed the distinct version splash and read `m30a-persistent-data` from the original user's file. [Split replacement review](reinstall.png) · [Detached replacement readback](replacement-readback.png)

| Data placement | SHA-256 of the data partition before and after reinstall, before first boot |
| --- | --- |
| On the boot disk | `16e6e31006c497d1a6678e3e227bebadbb55ed07526e5b82dd0cd30497e89322` |
| On the second disk | `dda91baf860c43052d64777b9606ab89bbd65b61cc2657964d8d172f1984f5ba` |

Cancellation preserved both whole disks in both layouts. Successful replacements preserved the GPT entries, data identity and boundaries. The detached same-disk guest received a new kernel record in `dmesg -w` and cancelled the follower by closing its Terminal.

## Additional checks

- Custom partitioning accepted a 36 MiB EFI volume, 72 MiB root and 80 MiB data partition. Cancelling the acknowledgement preserved the target hash. Confirming installed those three exact sizes and assigned roles.
- A resized storage window restored successfully. Stopping during release preparation showed the stopped state and preserved the full disk hash.
- The DOS-table and cloned-GPT cases blocked unsafe plans. Explicit DOS-map replacement installed successfully. Mutation of release files before reservation and after target writes exercised the two source-snapshot boundaries.
- Injecting a second-disk GPT flush failure and a data-population write failure produced stopped screens. The boot disk’s root and EFI spans remained entirely zero in both cases. The native file ABI probe passed. [Stopped stage and observed disk layout](stopped.png)
- The formatted root and data filesystems passed offline `e2fsck -fn`. Their 71 root and 12 data archive entries matched the release for contents, type, modes, and link targets. The three live release artifacts matched their manifest.
- A separate KVM boot of the delivery image used emulated USB mass storage and VT-d. Its console identified the live USB partitions mounted at `/` and `/data`, both NVMe namespaces, and the live installer executable.
- On a detached installation, a single held Terminal key produced 12 characters and stopped on release. Editor saved 13 repeated characters from a single hold. Moving focus while the key was held produced no repeats in Terminal.
- Repository formatting, configured Clippy, both release builds, 25 window-policy tests, and 14 command-metadata tests passed.

Physical testing of this image remains open. The [ThinkPad test instructions](../../../docs/M30a-INSTALLER-TEST.md) cover USB flashing, device identity, cancellation, installation, USB-free cold boots, data persistence and the physical input gate.
