# M27 ThinkPad shutdown and persistence

1. On Linux, open `m27-poweroff-debug` on the transfer drive and run
   `sha256sum -c SHA256SUMS`. Save any files you want to keep from the
   separate disposable Patriot USB stick before flashing it.
2. Flash `gultall-system.img` onto the Patriot with **Restore Disk Image**
   in Fedora Disks or the repository's
   `just flash-image /dev/sdX /absolute/path/to/gultall-system.img` command.
   Confirm the Patriot by model and capacity.
3. Boot the Patriot from the right USB-A connector with the ThinkPad's
   one-time UEFI menu. Disconnect the transfer drive and other removable
   USB devices first. In Terminal, run `dmesg` and verify
   `ACPI power: S5=true reset=true`. Run `cat /devices/klog` and check
   that it reports the same line and returns to the prompt. If S5 is
   reported as false, photograph the ACPI lines before trying shutdown.
4. Open **Editor**, enter a distinctive line, and press **Ctrl+S**.
   Save to `/m27-poweroff-note.txt`. In Terminal, run
   `cat /m27-poweroff-note.txt` to check the saved line, then run
   `shutdown`. Check that the ThinkPad actually powers off.
5. Power on and boot from the same Patriot. Verify the saved line again
   with `cat /m27-poweroff-note.txt` and report the results. If shutdown
   leaves the machine running, photograph the final screen, including
   any `S5 AML access failed` or `Power transition` message.
