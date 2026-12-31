# M44c physical battery telemetry pilot

The founder captured these files on the designated ThinkPad P16 Gen 2,
type `21FACTO1WW`, with BIOS `N3TET55W` 1.55. The capture accompanied
the firmware-desktop baseline image built from the code in `602ad75d`
(SHA-256 `bff44f92fab5ea784a702bb4afd00f8af67152c0dc066e347db977ddf652d90a`).
The files were copied byte for byte from the Ponderosa data volume.

| Reading | Sample time since boot (s) | AC | Remaining (mWh) | Last full (mWh) | Reported charge |
| --- | ---: | --- | ---: | ---: | ---: |
| Plugged in | 126.853 | Connected | 84,930 | 84,930 | 100% |
| First on battery | 174.548 | Disconnected | 84,720 | 84,930 | 100% |
| Second on battery | 297.709 | Disconnected | 83,230 | 84,930 | 98% |

Both power reports tracked the AC disconnect. The two battery samples
span 123.162 seconds and show a decrease of 1.490 Wh, equivalent to
43.55 W averaged over the pilot interval. Selected brightness was
24.70% in all three power reports and the lid-close sequence stayed
at zero. The raw capacities agree with the rounded percentages.

This interval establishes that firmware reports changing capacity in
energy units. Longer runs are needed to characterize gauge granularity,
run-to-run variation, scenario-specific power, and usable battery life.
Use the [repeatable-run procedure](../../../../docs/M44c-BATTERY-BASELINE.md)
for the baseline and record the boot media, firmware settings,
peripherals, starting charge window, and elapsed time with each series.
