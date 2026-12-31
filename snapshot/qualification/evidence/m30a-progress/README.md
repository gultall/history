# M30a progress and safe-stop qualification

QEMU 11.1.3 used host KVM, four vCPUs and 1 GiB of guest RAM on Linux
7.3.3-300.fc45.x86_64. The sandbox did not expose KVM. The escalated device
check and the escalated QEMU runs succeeded. Qualification drove the native
application through QMP, checked guest scanout pixels and inspected
disposable disk images offline.

## Image fingerprints

| Artifact | SHA-256 |
| --- | --- |
| `build/m30a-progress/installer.img` | `ca7eefa645be83c9cef4fbbae43862d33977b5792de5f324750c14f0afecede9` |
| `build/m30a-progress/replacement.img` | `f989a3b54721837696584f12e717ab045788c23f68d7ca63c0c06a64ac48d76e` |
| `/bin/bitblast` extracted from each live root | `e48059d2a3e46ee085b663154cb68fdb1a730b51f7f1dc18ec6ccb0456d79739` |

Both images were built from the runtime source in commit
`dcb586526cf7726f26cc2679866cc58b231abb7b`. The production image's packaged version configuration matched
`config/version.jsonc` byte for byte. The detached guest boots passed the
pixel checks for **Milestone 30a** and **Milestone 30a Reinstall**.

## Reproduce

Use fresh output directories on a filesystem with room for the guest images
and offline filesystem copies. The KVM runs below used host shared memory.
The replacement version JSONC contains `{"version": 1, "label": "Milestone 30a Reinstall"}`.

```sh
mkdir -p build/m30a-progress
printf '%s\n' '{"version": 1, "label": "Milestone 30a Reinstall"}' > build/m30a-reinstall-version.jsonc
python3 tools/ponderosa.py build --system --system-image build/m30a-progress/installer.img
PONDEROSA_VERSION_CONFIG=build/m30a-reinstall-version.jsonc python3 tools/ponderosa.py build --system \
  --system-image build/m30a-progress/replacement.img
python3 tools/qualify_m30a.py --image build/m30a-progress/installer.img \
  --replacement build/m30a-progress/replacement.img --output /dev/shm/ponderosa-30a-progress-full --accel kvm
python3 tools/qualify_m30a_corrections.py --image build/m30a-progress/installer.img \
  --output /dev/shm/ponderosa-30a-progress-final --accel kvm
```

## Guest evidence

All nine cases in the corrective driver passed. The earlier cases rechecked
explicit DOS-map replacement, cloned GPT rejection, both release snapshot
boundaries, and the native C file and ESP ABI. [Corrective transcript](corrections.log)

The same screen assertions were run separately against the reviewed image
`a4008ec7012b96ac1ab3bf0cf2b3d93529b746b4cc83715fc62ddb86e0095498`.
`--case stop-split` rejected the missing `/dev/vd2` subtitle.
`--case stop-same` rejected the report after the operator requested a stop
during root transfer. Each produced the expected assertion failure.

- **R30A-05.** The split case checked the active subtitle while data was
  writing to `/dev/vd2` and while root was writing to `/dev/vd1`.
  The same-disk case also checked the root device.
  [Split data](split-active-data.png) · [Split root](split-active-root.png)
- **R30A-06.** A stop requested during root transfer displayed the operator
  request, verified GPT, data and root, and the pending EFI write. The whole
  EFI span was zero in both layouts. Offline `e2fsck -fn` passed for both
  ext4 roles and the release archives matched types, modes, file contents
  and link targets. [Same-disk stop](stopped.png) · [Split stop](split-stopped.png)
- **I/O negatives.** An injected second-disk GPT flush failure named its stage,
  device and error `-5`, reported the boot GPT verified, and showed the
  second map unavailable. An injected data-population write failure named
  its stage, device and error `-5`, retained the transfer percentage and
  reported both GPTs verified. Root and EFI spans stayed zero in both
  fault cases. [GPT failure](gpt-failure.png) · [Data failure](data-failure.png)
- **Install and reinstall.** Both fresh installs booted with the installer
  detached, reached the desktop and used the expected writable `/data`.
  The installed Menu omitted Installer. The same-disk guest preserved the
  spare disk and read its file through the external mount. Cancelling
  either reinstall preserved both whole disks. The confirmed reinstalls
  preserved the existing data GPT entry and bytes before first boot, and
  the replacement desktop read the original user's file. The same-disk
  installed guest received a new record in `dmesg -w` and cancelled follow
  when its window closed.

| Data placement | SHA-256 before and after confirmed reinstall, before first boot |
| --- | --- |
| Boot disk | `a6594dcbd5864dacab703e4446d88d1e701b96db49010017a94875bedddc1373` |
| Second disk | `d26cc0a1983aa49715181dba092204f5520ca32ceeebeda731f9565444c380b6` |

Prior [GUI evidence](../m30a-installer-gui/README.md) and
[corrective evidence](../m30a-corrections/README.md) retain their original
image fingerprints. The new images and captures supersede their affected
progress, stop and end-to-end workflow observations. The kernel reservation,
storage ABI and held-key implementation are outside the corrected diff.

The designated ThinkPad was unavailable. The prior physical installation,
persistence and key-repeat report remains historical. The corrected USB install,
USB-free cold boot with backing partition identities, data persistence and
per-application release and focus-transfer checks remain open.
[Physical procedure](../../../docs/M30a-INSTALLER-TEST.md)
