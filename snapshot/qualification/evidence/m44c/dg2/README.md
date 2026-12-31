# M44c physical Arc package energy

The founder supplied these endpoints from the designated P16 Gen 2
running the DG2 trial build from `d2129552`. The mounted ext4 UUID
matched the data partition in `build/m44c-dg2/p16-trials.img`.
Both trials were on battery at a selected brightness of 24.70%.
The lit trial ran from 55% to 53% battery charge, and the lid-closed
trial ran from 53% to 51%. The lid sequence remained zero and one,
respectively, throughout the two intervals.

| Scenario | Battery interval | Battery used | Battery draw | CPU-package draw | DG2-package draw | Unattributed |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Lit idle | 121.119 s | 1.620 Wh | 48.15 W | 9.57 W | 10.73 W | 27.85 W |
| Lid closed, awake | 121.109 s | 1.510 Wh | 44.89 W | 9.51 W | 10.73 W | 24.65 W |

Both package counters used a scale of 2⁻¹⁴ joules per tick, over
roughly 120.042 seconds in each case. The CPU package used 1,148.88 J
lit and 1,141.18 J blanked. The Arc package used 1,287.68 J lit and
1,288.18 J blanked. Whole-system average power uses the independent
battery timestamps. The residual is the difference between the
three average readings and includes other loads, conversion losses,
and differences in the sampling windows. In particular, devices and
memory outside the reported GPU package remain in that residual.

Both endpoints reported the Arc in PCI D0. The near-identical Arc
measurements show that panel blanking did not meaningfully reduce Arc
package draw in this pair. The 3.27 W difference between battery
averages occurred mostly outside the two measured packages. The trial
pair alone does not isolate panel power or run-to-run variation.

Sampled CPU busy stayed below 0.80%. All recorded CPU-package C2–C10
counters remained zero, as in the [earlier series](../attribution/README.md).
The USB drive completed 256 and 257 reads, respectively. NVMe I/O
counters were unchanged. The
[Fedora comparison procedure](../../../../docs/M44c-POWER-ATTRIBUTION.md#fedora-reference)
adds an independent test on the same hardware.
