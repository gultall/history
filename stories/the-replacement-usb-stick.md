# The replacement USB stick

[M44](../snapshot/milestones/44/44.md) was supposed to put a battery indicator on the ThinkPad. Then a replacement USB stick landed the machine in a recovery shell.

[![Two dmesg searches show a failed cache flush and an ext4 journal error.](../photos/usb-flush.jpg)](../photos/usb-flush.jpg)

The system had already read enough from the stick to start a shell. The trouble came when it tried to mount the writable data partition. Preparing the ext4 journal required a way to ensure that writes would survive a loss of power.

The image passed a filesystem check on the host. It mounted in QEMU over both virtual USB and virtio. On the ThinkPad, the drive rejected the command to flush its write cache. The driver tried a second form of the command. The stick rejected that one too.

Fedora supplied the clue. It reported that write caching was disabled on this drive.

Gultall learned to ask the drive about its cache when both flush commands came back unsupported. An explicit answer that caching was off let the driver treat completed writes as persistent. If caching was on or the answer was missing or invalid, the error stood.

The founder confirmed that the Cruzer Blade booted and kept its files. Unplugging the laptop changed the tray icon. The battery charge still read unknown.

[Investigation and retest](../snapshot/docs/M44-IMPLEMENTATION.md?plain=1#L214-L276) · [A different USB mystery](the-blinking-usb-stick.md)

[All stories](README.md) · [Photo album](../photos/README.md)
