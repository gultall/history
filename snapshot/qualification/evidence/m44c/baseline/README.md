# M44c first physical baseline series

The founder supplied one start and stop pair per scenario from the
ThinkPad P16 Gen 2 used in the [pilot](../pilot/README.md). The files and
two guest scripts here are byte-for-byte copies. The reports identify
28 online CPUs, an i7-13850HX, a roughly 8 GB USB device, two NVMe devices,
and a battery reporting 84.93 Wh at last full charge. Selected panel
brightness was 24.70%. AC was disconnected at every endpoint. Exact USB
model and port, peripheral list, graphics setting and external-clock
timing have yet to be recorded for this series.

| Scenario | Charge at start and stop | Battery interval | Energy used | Average draw | Sampled CPU busy |
| --- | --- | ---: | ---: | ---: | ---: |
| Lit idle | 97% to 79% | 1,200.343 s | 14.900 Wh | 44.69 W | 0.71% |
| Lid closed, awake | 78% to 61% | 1,199.766 s | 14.200 Wh | 42.61 W | 0.84% |
| Lit Terminal workload | 59% to 56% | 199.963 s | 2.640 Wh | 47.53 W | 0.91% |

The lid sequence stayed at zero during lit idle and at two throughout
the closed-lid trial. The workload file repeats the read-and-sleep command
20 times. Using battery timestamps, average draw is energy in Wh divided
by elapsed hours. Using CPU timestamps, each interval accrued about
2,784 local APIC timer samples per second across all online CPUs.
Sampled CPU utilization uses the deltas of busy and total samples and
describes scheduler state.

| Scenario | USB read calls | USB read bytes | USB write calls | USB write bytes |
| --- | ---: | ---: | ---: | ---: |
| Lit idle | 2,413 | 9,877,504 | 35 | 131,072 |
| Lid closed, awake | 2,411 | 9,869,312 | 34 | 126,976 |
| Lit Terminal workload | 422 | 1,722,368 | 35 | 131,072 |

Both NVMe reports had zero I/O deltas. USB reads continued at around
two per second through both idle runs. The compositor and desktop shell
periodically read settings files, which are possible contributors.
These counters cover successful block I/O and do not identify the owning
process or the device's power state.

The first comparison candidate removes duplicate periodic ACPI PM I/O.
Each local APIC tick had been reading the same platform counter under
one lock. The bootstrap CPU already handles this maintenance during SMP
startup. Its 10 ms timer now continues to do so alone at runtime. The
shortest supported half-wrap interval is about 2.34 seconds and clock
callers continue to serialize direct reads. Scheduler ticks, deadlines,
device service and the CPU accounting cadence retain their existing
paths. With the PM timer registered, this cuts interrupt-driven
maintenance from about 2,784 calls per second to about 100 on this
machine. The battery impact needs a matched physical comparison.

The three initial scenarios ran at different charge levels and each has
one observation. Repeat the [measurement procedure](../../../../docs/M44c-BATTERY-BASELINE.md)
at matching charge, brightness and firmware settings across images to
quantify variation. For short diagnostic runs of the same workload,
use the included 20-iteration script for both images.

The firmware-desktop candidate image is
`build/m44c-pm-owner/p16-system.img` with SHA-256
`062759524736b17ab34c4e5e049cd99c39764d6ef9d9dea678a5f862c10d217c`.
The ordinary system image from the same source passed the KVM Power
applet, sign-in isolation and reboot persistence regression. It displayed
the Milestone 44c splash and reported kernel release 0.44.3 through
`fetch` and `/sys/summary`. With HPET disabled, one- and four-vCPU
KVM guests used the 24-bit ACPI PM timer, tracked an 11-second host wait
across multiple counter wraps, and completed a six-second guest sleep.
Kernel Clippy, the modulo-counter tests and the panel-policy tests passed.
