# M27 ThinkPad trackpad log capture

1. On Linux, open the `m27-aml-session` folder on the transfer drive and
   run `sha256sum -c SHA256SUMS`. Copy any file you want to keep off the
   disposable Patriot before replacing its contents.
2. Flash `gultall-system.img` to the separate Patriot USB stick with
   **Restore Disk Image** in Fedora Disks or
   `just flash-image /dev/sdX /absolute/path/to/gultall-system.img` from a
   Gultall checkout. Confirm the USB device model and size.
3. Boot the Patriot from the right USB-A port on the ThinkPad. Try trackpad
   motion and click at the desktop.
4. Open Terminal with the TrackPoint if needed. Maximize it and run
   `dmesg`. The log starts at early kernel entry. Drag Terminal's right
   scrollbar to see the earlier pages if needed. Photograph the lines
   mentioning `AML trackpad parent`, `AML TPD0`, `ELAN`, or
   `/devices/relmouse-elan`. Confirm
   whether the same lines appear in `cat /devices/klog` and it returns
   to the prompt.
5. Send the output photo and report whether trackpad motion, clicking and
   two-finger scrolling work. Keep the current session running long enough
   to collect the log.
