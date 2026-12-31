# M18b R18B-01 corrective qualification

The production image was built with `just build` from the source in
`a124258b45b1bc6d4150fff0df4dbdfda9ae6434`, tree
`6ef1ae6c9e3074e4a1d3b50ad5affc32da681743`. All four corrected guest runs
used image SHA-256
`cecf503b2d17bdaebb11aed3d3d9b3e4f7648cc655965c0da9e4dea0314fe6a3`.
QEMU 11.1.3 used q35, TCG, OVMF, VGA splash and virtio graphics and input.
[Archive checksums](SHA256SUMS)

| Executed check | Result |
| --- | --- |
| `python3 tools/qualify_m18b.py --no-build --crowded-only` | Four CPUs, 256 MiB, 320×240. The thirteenth launch returned `-12`. The guest drew both words of `Launch failed` in the Menu slot, and the task strip's RGB bytes were identical before and after the error. All twelve task buttons activated their corresponding windows. The final task minimized and restored during the error. Exiting it freed a slot. The next successful launch restored the `Menu` label. [Result](crowded-cpu4.json) |
| `python3 tools/qualify_m18b.py --no-build --cpus 1 --cpus 4` | Both 128 MiB, 1280×800 desktop runs passed, including window-state transitions, task switching, geometry restoration, window close and client exit. The VGA splash matched the exact `Milestone 18b` glyph raster on both boots. [One CPU](desktop-cpu1.json) · [Four CPUs](desktop-cpu4.json) |
| `python3 tools/qualify_m18a.py --no-build --cpus 4 --output build/m18b-r18b01-m18a` | Four CPUs, 128 MiB, 1280×800. Menu, ordered focus and Close input, resize, compositor replacement and recovery to an interactive shell passed. [Result](m18a-cpu4.json) |
| `just test-window-policy` | All 15 passed. The 400×240 regression introduces a launcher failure between a task press and release, then checks that the rectangle stays fixed and the intended window gains focus. |
| `just build`, `just fmt`, `just lint`, `git diff --check`, and `cmp config/version.jsonc build/version.jsonc` | Passed. The generated boot label reads `Milestone 18b`. |
| `PYTHONPATH=tools python3 -m unittest test_version test_init_config test_command_metadata test_ponderosa` | All 50 passed. |

## Negative control

The crowded regression was first run against the reviewed production image
SHA-256 `4e0f87b24827f081ed0e8e7c9d69cafd7575dd901b0e419bdd51dc15032cbb40`.
After detecting twelve buttons and serial `compositor: launch failed -12`,
the scanout assertion timed out with `no expected pixels for launch-failed`.
The full taskbar raster SHA-256 before and after the failure was
`d110b7dbaf6537861a2cfb30318dcb45fa81b4da315af4806395c5197ab751ca`.
The task-center sampling was later corrected to use the top bevel row for
activation checks. The failure text assertion was identical in both runs.
[Independent review probe and captures](../m18b-review/)

## Scanouts

- [Twelve tasks before failure](crowded-windows-12.ppm.gz) and
  [failure with all tasks present](crowded-launch-failed.ppm.gz).
- [First task activated](crowded-activate-task-1.ppm.gz) and
  [last task activated](crowded-activate-task-12.ppm.gz).
- [Last task minimized](crowded-minimize-task-during-failure.ppm.gz),
  [restored](crowded-restore-task-during-failure.ppm.gz), and
  [successful retry](crowded-successful-retry.ppm.gz).

Prior desktop evidence is retained under its original image fingerprints.
The host Wayland session and M17 fixture matrix were outside this rerun.
The ThinkPad was unavailable for this run. M18b has no physical acceptance
check, and physical desktop qualification remains scheduled for M20.
