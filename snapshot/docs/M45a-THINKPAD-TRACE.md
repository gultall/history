# M45a ThinkPad USB activity and power capture

Use the combined desktop image on the P16 Gen 2. Boot from the usual
USB port with VT-d enabled. Leave USB selective suspend off. Use the
same secondary stick and port as before if possible. Record drive models,
ports, BIOS settings, brightness, AC status, approximate battery charge
and any visible activity light pattern. For battery readings, disconnect
AC before the first sample and keep brightness fixed and the lid open.
If on AC, the activity trace is still useful. This run measures I/O and
collects power context. The short intervals and trace overhead make it
unsuitable for the [POWER-003 battery comparison](../qualification/debt/POWER-003.md).

## Capture

1. Leave the secondary drive unplugged. After reaching the desktop, open
   Terminal and start a continuous log in RAM. Leave this Terminal running
   throughout the test. Use a second Terminal for the remaining commands.

   ```sh
   dmesg -w > /tmp/usb.log
   ```

2. In the second Terminal, run the following command. Leave the desktop
   idle until the prompt returns. The helper reads uptime, per-disk
   counters, battery, power, CPU and power attribution. Unsupported
   counters may be null. Each interval uses separate start (1) and end (2)
   files because the guest shell does not support stdout append (`>>`).

   ```sh
   shell /etc/trace > /tmp/base1 && sleep 120 && shell /etc/trace > /tmp/base2
   ```

3. Plug in the secondary exFAT stick. Wait for mounting to settle.
   Keep File Manager closed. Record the disk layout and repeat the idle
   measurement. Keep the same two Terminal windows throughout.

   ```sh
   disk list > /tmp/disks
   shell /etc/trace > /tmp/closed1 && sleep 120 && shell /etc/trace > /tmp/closed2
   ```

4. Open the stick in File Manager. Leave the directory unchanged and
   visible, then run the following in the second Terminal.

   ```sh
   shell /etc/trace > /tmp/open1 && sleep 120 && shell /etc/trace > /tmp/open2
   ```

5. Use disposable files. Start the action interval with the first command
   below. Copy a few small files to the stick, create a folder, select only
   the files and drag a selected row onto the folder. Check the original
   listing and the folder contents. If practical, repeat with a name already
   present in the target and verify it is preserved. Record filenames,
   sizes, any delay, unexpected refresh, error text and approximate action
   times. End the interval with the second command.

   ```sh
   shell /etc/trace > /tmp/actions1
   shell /etc/trace > /tmp/actions2
   ```

6. Close File Manager and leave the drive attached for the last interval.

   ```sh
   shell /etc/trace > /tmp/after1 && sleep 120 && shell /etc/trace > /tmp/after2
   ```

7. Stop the first Terminal with Ctrl+C. Check for USB command records.

   ```sh
   grep M45A_BOT /tmp/usb.log > /tmp/hits
   tail -n 2 /tmp/hits
   ```

   Save the full log even if the check returns no records. Report any
   eviction or write errors. In File Manager, copy these 12 files from
   /tmp to a fresh folder on the stick.

   - `usb.log` and `disks`
   - `base1` and `base2`
   - `closed1` and `closed2`
   - `open1` and `open2`
   - `actions1` and `actions2`
   - `after1` and `after2`

   Verify the copies before safe eject. RAM files disappear at reboot.
   Return the files with your notes. The log may contain
   drive serial numbers, so share it privately.

## Build and interpretation

```sh
GULTALL_M44C_IO_TRACE=1 GULTALL_M44C_ATTRIBUTION=1 python3 tools/gultall.py build --system --firmware-desktop --system-image build/m45a-fixup7/thinkpad.img
```

Compare per-port command tags, operations, LBAs and bytes in the interior
of each uptime interval. Exclude snapshot and command startup activity.
Check for evictions and tag gaps. M44C_IO reads may duplicate M45A_BOT
commands. Use the partition layout and disk counters to cross-check
attribution. This desktop test does not capture a separate quiet greeter
interval, establish power savings, or exercise storage failure.
