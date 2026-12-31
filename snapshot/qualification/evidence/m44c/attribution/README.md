# M44c physical hardware attribution

The founder recorded these endpoints on the P16 Gen 2 with the
first attribution image from `9a2d122a`. The mounted ext4 UUID
matched the image's data volume. Both trials were on battery with
the selected level at 24.70%. The lid sequence stayed at zero for
the lit trial and at one for both endpoints of the blanked trial.

| Scenario | Battery interval | Battery used | Battery draw | CPU-package draw | Difference |
| --- | ---: | ---: | ---: | ---: | ---: |
| Lit idle | 120.851 s | 1.630 Wh | 48.56 W | 9.72 W | 38.84 W |
| Lid closed, awake | 121.145 s | 1.490 Wh | 44.28 W | 9.65 W | 34.63 W |

Battery power uses the battery sample interval. CPU-package power
uses the separate 120.045 s lit and 120.043 s blanked intervals and
the reported RAPL scale of 2⁻¹⁴ joules per tick. Package energy was
1,166.41 J lit and 1,158.65 J blanked. The package accounted for about
20% and 22% of the respective battery averages. The difference
includes the Arc, panel, memory, storage, and other platform loads and
conversion losses. The trials represent one observation per scenario.

Sampled CPU busy was 0.83% in both runs. Package C2, C3, C6, C7, C8,
C9 and C10 read zero at both endpoints. This is consistent with the
package spending no measurable time in those states during the runs.
The Arc reported PCI D0 at each endpoint. The integrated graphics
function's state was unavailable. Neither PCI state reports engine
idle residency or power. USB recorded 258 reads lit and 256 reads
blanked. NVMe I/O counters were unchanged.

The [DG2 follow-up](../../../../docs/M44c-POWER-ATTRIBUTION.md) adds a
direct energy counter for the Arc package. Run the same two capture
procedures to estimate how much of the remaining draw is accounted for
by the DG2 package.
