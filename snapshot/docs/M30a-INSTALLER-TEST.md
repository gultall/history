# Test the Gultall Installer on the ThinkPad P16 Gen 2

## Prepare the live USB

Use the prepared whole-disk image `build/m30a-progress/installer.img`. Use a USB drive whose contents can be erased. From the repository on a Linux host, identify it by model, size and serial, unmount its partitions, then substitute its whole-device path for `/dev/sdX`.

```sh
sha256sum build/m30a-progress/installer.img
lsblk -o NAME,TRAN,SIZE,MODEL,SERIAL,MOUNTPOINTS
just flash-image /dev/sdX build/m30a-progress/installer.img
```

The prepared USB image is 269,500,928 bytes. Its SHA-256 is
`ca7eefa645be83c9cef4fbbae43862d33977b5792de5f324750c14f0afecede9`.
Match that digest and the USB identity at the erase prompt. The flashing tool verifies the written image by readback. Boot the USB from the ThinkPad's F12 UEFI boot menu and choose **Gultall**. The recorded P16 Gen 2 configuration uses Secure Boot disabled.

## Exercise the four screens

1. Open **Menu → Installer**. Read **Welcome** and select **Continue**. Use the pointer or Tab and Enter. On **Storage and Partitions**, compare the displayed model, PCI location and capacity with the intended NVMe. **Choose disk** also shows its serial.
2. For a fresh install, select the system disk for EFI and root. Select the same disk for a separate data partition, or select a second expendable NVMe for split data. Set root and data sizes to suit the intended installation. **Use free space** requires a verified GPT with enough space. Click **Use free space** to switch that disk to **Replace partitions**. This authorizes a new map for that disk, which removes access to its existing partitions. Back up anything you need before selecting it. **Custom partitioning** lets you add partitions, set their sizes, and assign EFI, root and data roles.
3. Select **Review layout**. Check both disk identities, mount assignments, sizes, and every planned deletion or format. Use **Down** or the wheel to see additional entries. For a dry run, check the acknowledgement, select **Cancel**, then **Back**. Check the acknowledgement and select **Install Gultall** once. Bitblast shows progress in the same window, or reports the stage and the disposition of the targets.
4. During installation, compare **Active target** with the reviewed device for each write stage. Follow the transfer progress in the checklist. **Stop at safe point** lets the active stage finish verification. The stopped screen reports the operator request, verified changes, and whether EFI writing is pending. Already committed changes persist. Wait for **Installation complete** before powering down and removing the USB. If installation stops with an error, record the stage, error and reported layout.

## Verify the installed hardware

Cold boot the selected NVMe with USB removed. Open Terminal, run `disk list`, `df /`, `df /data` and `dmesg`. Record the target models and partition identities, the root mount and the read-write data PARTUUID. Compare them to the chosen same-disk or split layout. The installed Menu should omit Installer.

```text
cd ~
write installer-check thinkpad-persistent
cat installer-check
```

Power off and cold boot again. Run `cat /data/home/root/installer-check` and check for `thinkpad-persistent`. For a distinguishable keep-data reinstall, flash `build/m30a-progress/replacement.img` to the USB using the same procedure. Its SHA-256 is `f989a3b54721837696584f12e717ab045788c23f68d7ca63c0c06a64ac48d76e` and its splash reads **Milestone 30a Reinstall**. Boot the USB, choose the original system disk and select **Find existing Gultall**. The review lists the existing GPT disk GUIDs, partition UUIDs and LBA ranges. Record these and match them to the device names and ranges from the USB-free boot. Verify which EFI and root partitions will be overwritten and which data partition will be retained. Read the compatibility warning. Cancel once, then repeat and install. After booting without USB, verify the same data PARTUUID and file contents. Exercise the alternative layout only with disks designated for that test.

For a same-disk install with a known file on a spare ext4 disk, use `disk list` to identify its partition, then `disk mount /dev/DEVICE /mnt/spare` and read the file through `/mnt/spare`.

For M30a's input and logging gates, hold a letter in Terminal and Editor, release it, then change focus while holding it. Check that input repeats while focused, stops on release and does not leak into the newly focused window. In one Terminal run `dmesg -w`. In another run `remount-root` and verify the follower displays the new remount record. Reboot restores the normal read-only root.
