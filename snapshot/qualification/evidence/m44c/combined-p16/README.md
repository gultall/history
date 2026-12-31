# P16 combined power measurements with the USB port active

The ThinkPad P16 Gen 2 booted the default Power saving entry of
`051457bb`. Both runs used battery power and 24.70% selected
brightness. The lid-close sequence was one at both closed-lid
endpoints and zero throughout the lit trial. The captured profile
requests MWAIT, deadline-driven idle, NVMe APST, and PCIe link
reporting. The ext4 and desktop USB read fixes were enabled, with
USB selective suspend disabled.

| Scenario | Charge | Battery interval | Energy used | Battery draw | CPU package | Arc package | Package C2 | Package C3 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Lid closed, awake | 98–96% | 119.058 s | 1.060 Wh | 32.05 W | 6.02 W | 10.56 W | 18.19% | 58.74% |
| Panel lit, idle | 100–98% | 119.054 s | 1.170 Wh | 35.38 W | 6.06 W | 10.54 W | 18.18% | 58.64% |

The battery, package energy, and Arc readings use their own sampling
intervals. Residency uses the approximately 120.04 s hardware interval
and calibrated TSC frequency. C6–C10 showed no measured residency. Each
trial recorded 18 USB reads, 33 USB writes, zero NVMe I/O, and MWAIT
on all 28 logical CPUs. The [boot log excerpt](boot-power.log) confirms
the one-shot deadline service and that both NVMe drives accepted the
APST configuration. It records the retained PCIe link controls, not
link or drive power-state residency.

The closed-lid result was 4.79 W lower than the
[earlier MWAIT run](../mwait/README.md), with CPU package draw
1.85 W lower, Arc draw essentially unchanged, and C3 up from 3.02%.
The [HLT run with the USB read fix](../usb-reads/README.md) at the same
reported charge range drew 41.02 W, a difference of 8.96 W.
[Fedora](../fedora/README.md) drew 21.88 W closed and 33.27 W lit.
The combined build measured about 10.17 W and 2.11 W higher,
respectively. Fedora's starting charge and test conditions differed.
Each result is one short observation. The captures cannot isolate the
individual savings of the timer, MWAIT, NVMe policy, or other changes.

The raw start and stop files are retained in the
[lid-closed](hardware-lid-1/) and [panel-lit](hardware-lit-1/)
directories. These files contain no USB selective suspend retest.
