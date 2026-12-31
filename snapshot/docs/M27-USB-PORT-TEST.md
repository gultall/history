# M27 ThinkPad USB boot across connectors

1. On Linux, open `m27-usb-ports` on the transfer drive and run
   `sha256sum -c SHA256SUMS`. Save files you want to keep from the separate
   disposable Patriot USB stick before flashing it. Write `gultall-system.img`
   to the Patriot using **Restore Disk Image** in Fedora Disks or
   `just flash-image /dev/sdX /absolute/path/to/gultall-system.img`. Confirm
   the Patriot by model and capacity before restoring.
2. Disconnect the transfer drive, docks, and other removable USB devices.
   Boot the Patriot from the right USB-A connector using the one-time UEFI
   menu. In Gultall Terminal, run `cat /devices/klog`. Confirm that it prints
   the boot log and returns to the prompt. Record the number in `USB: selected
   root port`. In graphical Editor, save a distinctive line to
   `/port-check.txt`. Run `shutdown` in Terminal and verify actual power-off.
3. With the ThinkPad off, move the Patriot to the other USB-A connector.
   Power on and boot the same Patriot from the one-time UEFI menu. Confirm
   that `cat /port-check.txt` prints the original line. Record the selected
   root port from `dmesg` and confirm that it differs from the first run.
   Edit the file in Editor, save it, run `reboot` from Terminal, and verify
   the edited contents after rebooting with the stick in this connector.
4. If firmware cannot see the Patriot or Gultall fails to reach the desktop,
   record which connector you used and photograph the last visible screen.
