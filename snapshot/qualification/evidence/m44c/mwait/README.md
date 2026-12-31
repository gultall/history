# M44c first HLT and MWAIT pair

These are the two lid-closed runs from the same P16 diagnostic image
at `ee1f077c`. The raw start and stop files were copied byte for byte.
Both intervals were on battery with selected brightness 24.70% and
lid-close sequence one. HLT started at 95% charge and ended at 93%.
MWAIT started at 99% and ended at 98%.

| Entry | Battery interval | Energy used | Battery draw | CPU package | Arc package | Remainder |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| HLT | 121.115 s | 1.390 Wh | 41.32 W | 9.30 W | 10.60 W | 21.42 W |
| MWAIT | 121.165 s | 1.240 Wh | 36.84 W | 7.87 W | 10.56 W | 18.40 W |

The 4.47 W (10.8%) difference uses unrounded values. CPU package draw
fell by 1.42 W and Arc package draw by 0.04 W. The remainder fell by
3.01 W. Each average uses its own endpoint timestamps. The power
difference comes from one pair at different charge levels, so
repeatability and the contribution of residual loads remain unverified.

| Entry | MWAIT CPUs | Idle requests during trial | Package C2 | Package C3 |
| --- | ---: | ---: | ---: | ---: |
| HLT | 0 | 0 | 0% | 0% |
| MWAIT | 28 | 712,035 | 7.37% | 3.02% |

Both package residency deltas use the calibrated TSC frequency and
the approximately 120.045-second hardware sampling window. The other
recorded package states did not advance. Each arm delivered about
2,784 periodic samples per second across the CPU package and the
USB drive completed approximately two reads per second. This verifies
that the deeper-idle request ran on the P16 with the existing timer
policy. The later [idle-tick arm](../../../../docs/M44c-POWER-ATTRIBUTION.md#idle-tick-experiment)
was withdrawn after a physical responsiveness regression.
