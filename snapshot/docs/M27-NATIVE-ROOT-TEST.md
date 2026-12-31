# M27 ThinkPad USB-root and reboot check

1. On Linux, open the `m27-native-root` folder on the transfer drive and
   run `sha256sum -c SHA256SUMS`.
2. Flash `gultall-system.img` to the separate disposable Patriot USB stick
   with **Restore Disk Image** in Fedora Disks or
   `just flash-image /dev/sdX /absolute/path/to/gultall-system.img` from a
   Gultall checkout. Confirm the destination by model and size. This replaces
   the Patriot's existing contents. Keep the transfer drive and internal
   disks out of the destination selection.
3. Insert the Patriot in the ThinkPad's right USB-A port. Disconnect the
   transfer drive, docks, and other removable USB devices. Use the one-time
   UEFI boot menu with the same firmware settings as the probe. Record the
   `Milestone 27` splash and whether the graphical desktop appears. If the
   boot stops, photograph the last screen with any error text and report
   where it stopped.
4. Open **Editor** from Menu, type a distinctive line, and press **Ctrl+S**.
   Enter `/m27-thinkpad-note.txt` as the filename and press **Enter**.
   Open **Terminal** from Menu and run `cat /m27-thinkpad-note.txt` and
   `cat /devices/klog`. Record the file contents, whether the log command
   returns to the prompt, and whether the built-in keyboard and pointer work.
5. Run `reboot` in Terminal. If the firmware returns to the boot menu
   or to another system, select the same Patriot again without reflashing
   it. Open Terminal and run `cat /m27-thinkpad-note.txt` again. Report
   whether the reboot occurred and whether the saved line survived.

This run covers USB boot and orderly reboot. The physical shutdown test
follows the ThinkPad firmware power-off changes.
