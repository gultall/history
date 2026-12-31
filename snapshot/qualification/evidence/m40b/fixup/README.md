# M40b corrective qualification (R-M40b-01 and R-M40b-02)

Corrective commits:
- `cd00ba1ed8140c2959524b63777fe130970b1455` — Disable hidden Date and Time Settings pointer targets when undersized (R-M40b-01, plus distinct authorization-modal predicate in `tools/qualify_m40b_clock_settings.py`)
- `0160663bca1c887ce1e1345715b12ee76eb4577b` — Add Call 18 local-receive publication coverage in `payloads/ipc_tests.c` (R-M40b-02)

## Validation executed

- `just fmt` and `just lint`: passed.
- `just test-window-policy`: passed (17 UI, 57 compositor, 26 desktop shell, 12 appearance, and 6 new `date_time_settings` tests covering undersize clicks and mid-gesture resize cancellation).
- Native IPC qualification (`ipc-tests-only` fixture on 1 vCPU / 512 MiB KVM): exited 33 with `M8A_TEST abi PASS`, verifying that on a `PUBLISH`-capable directory a `PONDEROSA_ENDPOINT_LOCAL_RECEIVE` endpoint publishes with `SEND`, returns `EACCES` (`-13`) for `RECEIVE` and `SEND|RECEIVE`, leaves the rejected name absent (`-2`), and recovers all frames (`baseline=125028`).
- `just build-system` and `just qualify-m40b-clock-settings build/ponderosa-system.img build/m40a-vm004-boot-candidate/boot.img build/m40b-fixup-clock --accel kvm`: passed. Verified narrowing below form width hides controls, clicks at former Show date and Apply coordinates leave the preference, preview, status row, and taskbar intact, restoring width resumes editing, and all clock/RTC/DST/reboot checks pass (`now.txt`, `rtc-reboot.txt`).
- Interleaved KVM boot-time qualification against accepted M40a (`03d8f39b0beaed02a5ed155988061464d4f910d5`): 5/5 successes each, 0 retries. M40a median **9,330.14 ms** (kernel/services 3,660.91 ms), M40b corrective median **9,309.86 ms** (kernel/services 3,649.01 ms), delta **−20.29 ms (−0.22%)**, `within_threshold`.

[Undersize window](clock-preferences-undersize.png) · [Restored window](clock-preferences-restored.png) · [Live now](now.txt) · [RTC reboot](rtc-reboot.txt) · [Boot summary](boot-summary.json) · [Boot runs](boot-runs.tar.gz) · [Image digests](images.sha256)
