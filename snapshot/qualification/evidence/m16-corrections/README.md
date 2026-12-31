# M16 corrective qualification

The runtime source commit is `ce8d3e4859141da75850044fbab5b022ea4a2548`
and its tree is `de95cdc8d5d191ddb857014639335a0d13c6de2e`. The later handoff
commit changes only documentation and evidence. [Environment and image fingerprints](environment.json)

| Check | Profiles and result |
| --- | --- |
| Full normal image, formatting, configured Clippy, core tests, host validators | Pass. 49 core tests and both validator tests passed. |
| Pointer scene logic, shell, and manual paging | Focused host tests passed. |
| Normal graphics and text-only boots, versions, shell editing and pager restoration | Pass on 1 and 4 CPUs. Actual scanout pixels verified the scene, held-button suppression, movement, click, clipping and splash label. Both keyboards exited the scene. Text-only images returned ENODEV from graphics discovery. |
| Interactive SDL frontend | Pass on 4 CPUs with XTest input on a private Xwayland display. The VGA window launched the command. The graphics window received mouse movement, click and Escape. VGA then accepted and echoed a fresh shell command. QMP only inspected the scanout. |
| Lease funding, handoff, concurrent calls, independent adapters, unmap, retirement and crash | Pass on 1 and 4 CPUs. Both profiles returned ENOMEM through budgets 0–39 with zero frame and slot deltas. Budget 40 succeeded. Explicit release at zero free frames passed. |
| Resize, malformed completion and timeout | Pass on 1 and 4 CPUs. Malformed completion reset and reclaimed its DMA backing. Timeout took the adapter offline and quarantined 98,304 bytes on each profile. |
| Bootstrap fault matrix | All 12 sites passed on both CPU counts. Site-1 baselines were 27,985 free frames and 1,240 live slots on one CPU, and 27,909 free frames and 1,240 live slots on four CPUs. The 24 results each returned exact zero deltas, omitted the graphics node, and reached a usable shell. |
| Constrained input vector rollback | Pass on 1 and 4 CPUs. With four vectors available, a failed fourth input registration left enough vectors for both working keyboards, the mouse, and GPU. The desktop demonstration then passed. |
| Pointer authority and supplemental native probes | Pass on 1 and 4 CPUs. Revocation, real reports, overflow, SYNC faults, fresh motion after handoff, owner exit under zero-frame pressure, and independent lease reacquisition passed. |
| Keyboard, process and IPC regressions | Focused QEMU regressions passed. |

[Commands and output](validation.log) · [Per-guest commands and results](guest-results.json) ·
[Serial captures](serial) · [Evidence SHA-256 manifest](sha256.json)

## Direct observations

The normal kernel disassembly shows six ordered `movl` stores at common-config
offsets `0x20` through `0x34`, followed by the `movw` at `0x1c` that enables
the queue. Both device drivers use this path. The version manifest matches its
packaged bytes, and both normal guest profiles matched the splash pixels.
[Disassembly](mmio.txt) · [Splash pixels](splash-label.png)

SDL keyboard, button and motion events came from XTest directed at the QEMU
windows. The replay uses the same script and private Xwayland/Weston session
used by the independent reviewer. The archived launcher uses the temporary
paths from this run, which can be adjusted for another checkout and display.
[Launcher](sdl-session.sh) · [Probe](sdl-probe.py) · [Scene](sdl-scene.png) ·
[Motion](sdl-motion.png) · [Clicked](sdl-clicked.png)

The supplemental native run reapplies the reviewer's payload-only changes to
the corrected source in a scratch checkout. The graphics hunk uses updated
context because the bootstrap role moved out of the graphics probe.
[Payload patch](supplemental.patch.gz) · [Supplemental driver](../m16-review/supplemental-probes.py)

## Negative checks and repeats

- The lease validator rejects missing and duplicate funding records, skipped
  budgets, wrong errno, changed frame or slot totals, and a mismatched success
  budget. It accepts a valid first record prefixed with terminal state codes.
  An initial corrective run exposed that prefix in real serial output and the
  final test covers it.
- An actual site-8 boot evaluated against an intentionally incorrect slot
  baseline was rejected without a success record. Site 1 and the formerly
  inconsistent sites 8 and 11 also passed on both CPU profiles in a repeat
  using the same fingerprinted images as the final matrix.
- In a scratch build of `b46f8fc`, removing just the private reservation's
  release produced the injected input failure followed by GPU omission with
  `Exhausted`. The vector regression rejected the run. That build has its own
  fingerprint and serial transcript.

The historical implementation and independent review packages are preserved.
This package contains new evidence for the changed transport, activation and
rollback paths. No physical hardware run was required for M16.
