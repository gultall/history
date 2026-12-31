# M19b echo latency correction

The benchmark sends 14 separated keypresses to one running native shell per
configuration and waits for the new glyph and advancing cursor on QEMU
scanout. Host-side QMP and capture time are included. All four runs used
four TCG CPUs, 128 MiB and the same host. The baseline was the original M19b
qualification image, which adds the opt-in probe. The corrected image used
the normal build. The benchmark used only packaged Terminal and shell
behavior in both images.
[Replay script](../../../../tools/measure_m19b_echo.py)

| Terminal size | Before median | After median | Before maximum | After maximum |
| --- | ---: | ---: | ---: | ---: |
| Windowed | 96.0 ms | 39.0 ms | 341.9 ms | 81.9 ms |
| Maximized | 424.2 ms | 61.0 ms | 703.5 ms | 100.7 ms |

[Before windowed](before-window.json) · [After windowed](after-window.json) · [Before maximized](before-max.json) · [After maximized](after-max.json)

Terminal now wakes on output readiness and sends the changed rectangle
through the managed-surface transaction. The compositor copies the last
image into private storage before applying the update and still publishes
an immutable image. The measurements cover QEMU typing, with physical
latency deferred to M20.

Formatting, configured Clippy, the full build, and all 17 window-policy
and patch-bound tests passed. The two-session Terminal demonstration passed
on one and four CPUs. The M18b window and taskbar scenario and the M17
surface-transaction regression passed on four CPUs.
[One-CPU Terminal](terminal-cpu1.json) · [Four-CPU Terminal](terminal-cpu4.json) · [Window regression](window-regression-cpu4.json) · [Surface transactions](surface-transactions-cpu4.json)
