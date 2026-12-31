# M38a ThinkPad measurements

## Prepare and boot

Use `build/m38a-corrective-thinkpad.img`. This image includes the native
`/tests/m38a_probe` collector. Its SHA-256 is
`67bdd8340bdb3d060e57b15f0f36424e40acccca50203c47e8c4852cff26e193`.

From Linux in the Gultall repository, identify a spare USB stick:

```sh
lsblk -o PATH,TRAN,SIZE,MODEL,PARTLABEL,MOUNTPOINTS
sha256sum build/m38a-corrective-thinkpad.img
just flash-image /dev/sdX build/m38a-corrective-thinkpad.img
```

Replace `/dev/sdX` with the whole USB device. Unmount its partitions first.
The flash command displays the model, serial and image hash before asking
you to confirm the erase. Boot that USB from the ThinkPad's UEFI boot menu.
Use the live desktop on the stick. There is no installation step.

## Collect from Gultall Terminal

Run `fetch` and note the number shown as online. In the commands below,
replace `28` with that number. Leave the desktop idle while the collector
runs the idle, single-worker and distributed load phases. Each phase
includes a five-second measurement interval.

```sh
fetch > ~/m38a-fetch.txt
cat /etc/version.jsonc > ~/m38a-version.txt
/tests/m38a_probe measure 28 > ~/m38a-cpu.txt
dmesg > ~/m38a-boot.txt
runas Administrator /bin/cat /sys/iomem /sys/ioports /sys/interrupts > ~/m38a-maps.txt
cat ~/m38a-fetch.txt ~/m38a-version.txt ~/m38a-cpu.txt ~/m38a-boot.txt ~/m38a-maps.txt > ~/m38a-thinkpad.txt
```

Use the signed-in account's password if the trusted delegation prompt
appears. The stock live `user` account uses the public password `password`.
The Administrator command captures the physical memory, port and
interrupt inventories. The boot log supplies the initial usable bytes,
loader bytes reclaimed and CPU startup diagnostics for reconciliation with
the report. Check that the file contains `M38a CPU measurements complete`.
If any command reports an error, send the file and the exact error text.

## Return the evidence

Run `cd ~` and `pwd` to note the login name. Shut down
Gultall normally, then boot Linux. Use `lsblk -o PATH,TRAN,SIZE,PARTLABEL`
to identify the USB partition labeled `Gultall data`. It is partition 3
on the prepared image. Copy the file from a read-only mount, substituting that
partition and the login name:

```sh
sudo mkdir -p /mnt/gultall-m38a
sudo mount -o ro,noload /dev/sdX3 /mnt/gultall-m38a
sudo cat /mnt/gultall-m38a/home/LOGIN/m38a-thinkpad.txt > m38a-thinkpad.txt
sudo umount /mnt/gultall-m38a
```

Share `m38a-thinkpad.txt`, the image SHA-256 and the ThinkPad's configured
RAM if known.
