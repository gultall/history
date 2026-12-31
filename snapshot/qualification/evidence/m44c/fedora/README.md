# M44c same-machine Fedora reference

Fedora Xfce Live 45, kernel `7.2.11-300.fc45.x86_64`, ran on the
same ThinkPad P16 Gen 2 with BIOS 1.55. The raw files are copied
byte for byte. Both intervals report discharge, with no suspend
according to the recorded monotonic and boottime clock offsets.
The blanked trial reports zero backlight at both endpoints. The lit
trial reports 190 of 800 brightness steps. The Ponderosa lit trial
used a selected brightness of 24.70%, and neither run measured
panel luminance. Fedora's charge was 64–63% blanked and 62–61% lit,
above the corresponding Ponderosa windows. Both operating systems
booted live images. The logs establish no exact match of boot
media and peripherals.

| OS and scenario | Battery draw | CPU package | Arc package | Difference |
| --- | ---: | ---: | ---: | ---: |
| Ponderosa, lid closed | 44.89 W | 9.51 W | 10.73 W | 24.65 W |
| Fedora, lid closed | 21.88 W | 3.39 W | 10.39 W | 8.10 W |
| Ponderosa, lit idle | 48.15 W | 9.57 W | 10.73 W | 27.85 W |
| Fedora, lit idle | 33.27 W | 4.79 W | 10.92 W | 17.56 W |

The Fedora battery deltas were 0.730 Wh over 120.111 seconds blanked
and 1.110 Wh over 120.096 seconds lit. Arc readings use the separate
hwmon interval and CPU readings use the turbostat `PkgWatt` column.
Turbostat's platform `SysWatt` was 21.63 W blanked and 31.68 W lit.
That is consistent with the direction and approximate magnitude of
the independent battery readings.

Fedora recorded 89.63% package C3 residency blanked and 51.72% lit,
versus zero measured in Ponderosa. Fedora's package C2 was 6.04%
blanked and 44.37% lit. The trace shows `intel_idle`, the `menu`
governor, firmware's `C3ACPI` hint `0x60`, and a locked but
unlimited package C-state limit. The Arc stayed in D0 and its measured
package draw remained near 10–11 W across all four trials.

In the blanked pair, about 6.12 W of the observed 23.01 W difference
was in the CPU package and 0.34 W was in the Arc package. The other
16.54 W is the difference of the residuals. Device state, power
conversion, display-path behavior, counter coverage and the unmatched
conditions above remain possible contributors. The evidence warrants
an isolated idle-state experiment under the same Ponderosa configuration.
[Ponderosa DG2 series](../dg2/README.md)
