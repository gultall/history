# M44c ThinkPad battery baseline

Use the designated ThinkPad P16 Gen 2. The measurement build starts from
accepted M44b and exposes raw battery capacity through the existing power
worker's samples. Use the same procedure on the before and after builds.

## Pilot

Boot the firmware-desktop measurement image from the usual Gultall boot
device. Use an approved test device and the
[existing USB procedure](M27-NATIVE-ROOT-TEST.md), or preserve the existing
data volume through the usual system-volume replacement procedure.
Sign in, allow five minutes for startup activity to settle, and open
Terminal. With AC connected, then again 15 seconds after unplugging it, run:

```sh
cat /sys/battery
cat /sys/power
cat /sys/hardware
```

Save both sets of output. Check that `sampled_at_ns` advances, that
`ac_connected` follows the plug, and that raw capacity agrees with the
tray percentage. Repeat the battery read after two minutes on battery.
If the report uses `mAh`, is unknown, or is too coarse for a repeatable
energy estimate, use an independent battery-side energy measurement.

The [P16 pilot evidence](../qualification/evidence/m44c/pilot/README.md)
records a 1.490 Wh decrease over 123.162 seconds with AC disconnected.
Use the firmware energy report for the initial repeatable runs.

## Repeatable runs

The trial images include `~/m44c/START-HERE.txt` and ready-to-run
scripts in the live user's home. Open the instructions with
`cat ~/m44c/START-HERE.txt`. The packaged light workload uses the same
20 cycles as the first physical series. Give each run a unique name.
The following manual procedure also works on images without the files.

To create a trial copy of a combined M44c system image, run
`python3 tools/prepare_m44c_trials.py INPUT.img OUTPUT.img` on the host.
The preparer checks the resulting ext4 data volume and creates a fresh
output image with the same boot and system partitions.

Record the source commit and image hash, BIOS and graphics mode, boot
device and port, attached peripherals, brightness from `/sys/power`,
ambient conditions, and battery charge range. Keep these conditions
comparable across runs, and use the same account and Terminal size.
Disconnect AC throughout the measured interval. Check the actual
elapsed time against an external timer.

Create the snapshot script in Terminal:

```sh
write ~/m44c-snapshot 'cat /sys/battery && cat /sys/power && cat /sys/cpu/summary && cat /sys/disk/*/stats'
```

Confirm it prints the relevant disk stats. For a lit idle run, execute
the following in Terminal and leave the machine alone:

```sh
sleep 30 && shell ~/m44c-snapshot > ~/m44c-start && sleep 1200 && shell ~/m44c-snapshot > ~/m44c-end
```

For an awake blanked run use the same command. Disable **Lock on lid
close** for the test account for all scenarios. Close the lid during
the first 30 seconds, then leave it closed for at least 21 minutes.
After reopening, verify both snapshots exist and show the same lid-close
sequence, one higher than the reading before closing.

For the lit light-desktop run, generate a deterministic workload of
periodic process launches, file reads and visible Terminal repaints:

```sh
awk 'BEGIN { for (i=0; i<120; i++) print "cat /etc/version.jsonc && sleep 10 || exit 1" }' > ~/m44c-light
sleep 30 && shell ~/m44c-snapshot > ~/m44c-start && shell ~/m44c-light && shell ~/m44c-snapshot > ~/m44c-end
```

Keep Terminal in the foreground and verify the second snapshot completes.
Save each pair under a unique name after the run so an interrupted run
cannot be mistaken for a previous one. Start with three
runs per scenario per build. Rotate the scenario order. If the pilot
shows coarse quantization, extend the interval for all runs and scale the
workload iteration count to match, or use independent metering.

Subtract ending `remaining` from starting `remaining` for pairs with
`unit: "mWh"` and `ac_connected: false`. Divide the difference in Wh
by the difference in sample timestamps in hours to get average watts.
Retain each raw pair and report the energy, duration, median and range
for each scenario. Estimate runtime by dividing usable battery energy
in Wh by average watts. Document the reserve and assumed usable fraction
if deriving usable energy from `last_full`.

## Attribution

Use the CPU busy and total sample deltas and the per-device I/O deltas
to select follow-up measurements. From `/sys/cpu/summary`, divide the
change in `busy_samples` by the change in `cpu_samples` for sampled
utilization. Divide the change in `cpu_samples` by elapsed seconds for
the aggregate sampling tick rate. Each online CPU has a nominal 10 ms
APIC timer, which also runs while the CPU is idle. The interrupt route
report supplies routing and mask state. It has no event counters.
Use separate diagnostic runs for
fine-grained tracing and polling so the main trials include the same
instrumentation overhead. Collect hardware core and package residency,
wakeup sources, repaint and GPU activity where instrumentation permits.
Scheduler samples describe software busy and idle time. Compare against
a same-machine Linux baseline if available, with comparable settings,
charge range and workload.
