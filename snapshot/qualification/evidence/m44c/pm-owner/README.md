# M44c ACPI PM timer candidate trial series

These captures came from the P16 Gen 2 candidate trial image with SHA-256
`6977f61f359eba66b51569b627fcdd91bd78ee5bef5d689494f61c9a85ae46bf`.
The mounted ext4 volume UUID matches the candidate image's data volume.
The kernel change is commit `3270b760`. The packaged light workload
matches the first baseline workload byte for byte. The raw start and
stop files are retained here as supplied.

| Scenario | Candidate charge | Candidate interval | Candidate energy | Candidate draw | First baseline draw | Difference |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Lit idle | 71% to 51% | 1,201.308 s | 16.790 Wh | 50.32 W | 44.69 W | +5.63 W |
| Lid closed, awake | 46% to 28% | 1,201.583 s | 15.130 Wh | 45.33 W | 42.61 W | +2.72 W |
| Lit Terminal workload | 50% to 47% | 199.933 s | 2.810 Wh | 50.60 W | 47.53 W | +3.07 W |

Energy is the decrease in reported remaining mWh. Average power divides
that energy by the elapsed time between battery samples. All endpoints
report AC disconnected and 84.93 Wh last-full capacity. The closed-lid
sequence stayed at one, with both captures after closure. The selected
level was 54.71% throughout, compared with 24.70% in the
[first baseline series](../baseline/README.md). The candidate began at
lower charge in each scenario. Each image contributes one observation
per scenario, so the differences do not establish the effect of the change.

| Scenario | Candidate CPU busy | Candidate samples/s | USB read calls | USB write calls |
| --- | ---: | ---: | ---: | ---: |
| Lit idle | 0.76% | 2,784.30 | 2,412 | 33 |
| Lid closed, awake | 0.83% | 2,784.30 | 2,411 | 35 |
| Lit Terminal workload | 0.85% | 2,784.29 | 418 | 33 |

The CPU sampling rate and disk activity were similar across images.
Both NVMe devices had zero I/O deltas. This change targets work within
the existing timer interrupts, so the unchanged interrupt rate is expected.

Start the next comparison with lit idle on both packaged images. Use a
brightness that can be reproduced with the Fn keys and verify the exact
`panel_brightness` value before starting, for example the upper limit.
Match the starting charge and keep the boot device, port, graphics
configuration and peripherals fixed. Alternate the images for repeated
runs to measure variation. This separates the clock experiment from the
brightness and charge differences in the first series.
