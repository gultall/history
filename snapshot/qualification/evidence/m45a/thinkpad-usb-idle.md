# M45a ThinkPad USB activity and power observations

The founder supplied ten files on VOLUME-B after the seventh fixup.
All ten local copies matched their SHA-256 digests. Raw captures and the
analysis script remain local in build/m45a-fixup7/physical because the
disk inventory includes serial numbers. The 1,089,356-byte usb.log has
SHA-256 b70a2f8fcc36f6ef9551eaa55bf4dc0f79b7080871c65ac75385a858623aa11d.
The recording does not identify the exact boot image hash.
[Capture procedure](../../../docs/M45a-THINKPAD-TRACE.md)

## USB activity

Count M45A_BOT commands between the last uptime in each starting snapshot
and the first uptime in its ending snapshot. Exclude duplicate M44C_IO
events. Port 18 has consecutive tags 1343–3758 and port 1 has 1–3688.
No eviction messages or internal gaps appeared. The log begins during
startup. Port 18 is the USB boot disk and port 1 the secondary drive,
published at 308.598 s with one mounted partition. The operator reports
that the stick has no indicator light.

| Phase | Uptime (s) | Boot disk | Secondary disk |
| --- | --- | --- | --- |
| Baseline | 99.015–219.034 | 6 reads, 24 KiB | Absent |
| File Manager closed | 325.427–445.443 | Quiet | Quiet |
| USB directory open | 469.766–589.790 | 4 reads, 16 KiB | Quiet |
| File operations | 618.001–685.791 | 300 reads, 70 writes, 24 flushes | 2,198 reads, 1,424 writes, 6 control commands |

The idle reads all hit the system partition within 15 ms of interval
start. Excluding five seconds at either end gives zero commands on
both ports in every idle interval. Secondary tags 47 and 48 bracket
the closed interval. Tags 60 and 61 bracket the open interval, with
174.02 seconds of silence between them. Both NVMe disks had unchanged
counters. Boot disk operation and byte deltas match the command log.
The snapshots omit usb1, so its counts rely on the command log.

The previous fourth-round capture showed 78 secondary reads in 15 seconds
with File Manager open. This run shows no recurring polling, consistent
with the new FAT watch path. The previous disk listing had three mounted
partitions, so the comparison does not isolate the code change.

During actions the secondary transferred 2,076,160 read bytes and
1,814,016 written bytes, all inside usb1p1. LBA 2631 alone accounted for
881 reads and 533 writes. Both synchronize-cache variants were rejected.
Sense and mode queries succeeded and the kernel reported disabled write
cache at 630.168 s. All recorded data commands succeeded. The trace cannot
establish the outcome of a drag, file contents, or per-operation latency.

## File Manager drag and drop

On 2026-12-20 the founder confirmed that dragging the selected files
into a newly created folder on the same exFAT stick moved all of them
as intended. The earlier unsupported-operation error (-95) did not
recur. This is the operator's observation for R45A-14 and R45A-15.
Collision handling and cross-window refresh were not separately reported.

## Power context

All samples report battery operation, brightness 7471 and unchanged lid
sequence. Divide remaining capacity loss in mWh times 3.6 by elapsed
battery sample seconds. For CPU and Arc, divide modular energy differences
by 16384 and the respective sample durations.

| Phase | Whole system (W) | CPU package (W) | Arc (W) | Busy samples |
| --- | ---: | ---: | ---: | ---: |
| Baseline | 50.78 | 9.24 | 10.55 | 0.82% |
| Closed | 54.09 | 9.28 | 10.57 | 0.82% |
| Open | 55.91 | 9.28 | 10.58 | 0.97% |
| File operations | 51.91 | 9.37 | 10.60 | 1.46% |

No measured package C2–C10 counter advanced. Arc reported D0.
Short single trials cannot attribute the battery differences to USB or
File Manager. No after-close pair, separate quiet sign-in interval or
suspend/resume trial was supplied. Retain this evidence for FS-010 and
POWER-003 review without closing either item.
