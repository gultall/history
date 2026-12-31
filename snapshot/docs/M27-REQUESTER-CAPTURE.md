# M27 ThinkPad requester capture

The first ThinkPad probe established that DMA translation was disabled at
Gultall entry. This follow-up records which PCI functions already have bus
mastering enabled and which xHCI ports firmware left connected. Linux
observations cannot supply this pre-driver state.

1. On Linux, open the `m27-requester-capture` folder on the transfer drive
   and run `sha256sum -c SHA256SUMS`.
2. Write `m27-requesters.img` to the separate disposable Patriot USB stick.
   Use `just flash-image /dev/sdX /absolute/path/to/m27-requesters.img` from
   a Gultall checkout, or use **Restore Disk Image** in Fedora Disks. Confirm
   the device model and capacity. Keep the transfer drive and internal disks
   out of the destination selection.
3. Boot the Patriot from the right USB-A port using the one-time UEFI menu
   with the same firmware settings as before. Disconnect the transfer drive,
   docks, and other removable USB devices for this boot.
4. Photograph the screen from `M27 REQUESTERS BEGIN` through `M27 PORTS END`.
   If the probe stops earlier, photograph the last screen. After `M27 HANDOFF
   END`, power off with the physical button. Return the photo in chat or put
   it in the `m27-requester-capture` folder on the transfer drive.

The probe performs config-space reads and reads assigned xHCI and VT-d
registers. It neither starts a controller nor issues disk I/O. The photo
will show which other requesters need handling before VT-d is enabled and
which xHCI root port changes with the selected boot medium.
[Previous capture](../qualification/evidence/m27/thinkpad-handoff.md)
