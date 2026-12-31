# BITBLAST-004 — Bitblast skips the interruptible boot menu on installed disks

The current policy is `timeout: 1` for fresh Bitblast installs, generated
system images and hardware USB images. Verify the installed ESP setting and
boot the target with the installation medium detached. On one boot, press
Down during the countdown and then Enter to start Gultall. On another,
verify that the default entry starts unattended. Older EFI partitions retain
the countdown written when they were created.

```sh
python3 tools/qualify_m38c_installer.py build/gultall-system.img build/loader-menu --verify-boot-menu
```

**Resolved in the combined debt qualification, 2026-12-05.** A fresh
Bitblast install wrote `timeout: 5` to the target EFI partition. With the
installation medium detached in QEMU, Limine booted the default entry
after its five-second countdown. On a second boot, Down canceled the
countdown and Enter started Gultall. The unattended run reached the
first kernel log at 7.56 seconds from QEMU launch, including the menu delay.

Before the original correction, Bitblast wrote `timeout: 0` to the installed EFI System Partition’s
`limine.conf`. On an unattended boot, Limine immediately selects Gultall,
giving the operator no countdown in which to interrupt automatic boot. The
system-image builder already emitted `timeout: 5` for its normal volume-backed
image. [Bitblast configuration writer](../../payloads/bitblast/execute.rs#L838) ·
[System-image configuration](../../tools/gultall.py#L813)

## Original correction and verification

Have Bitblast write `timeout: 5`. Verify the value in the EFI System Partition
produced by a fresh Bitblast install. With the installation medium detached,
boot the target and observe that the menu accepts input during the countdown.
On an unattended boot, verify that the default Gultall entry starts after
five seconds. Include that intentional delay when reporting installed boot time.
