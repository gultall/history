# M16 implementation evidence

Implementation checkpoint `d9aa1a0ca7710f6d9de9e35e5bd76a51af803228`.
Accepted base `f628ce6f86b66aa9aa29fb40597c02a690f7e2e1` (`milestone_15e`).
The final source run started with a clean checkout of `milestone_16_dev`.
QEMU 11.1.3 and the locked OVMF firmware were used.
[Platform lock](../../../tools/platform.lock.json)

## Executed validation

| Check | Environment | Result |
| --- | --- | --- |
| `just fmt` and `just lint` | Host, configured Rust library, payload and kernel profiles | Passed |
| `cargo test -p ponderosa-core` | Host | 49 passed, including native relative input parsing and validation |
| `just test-pointerdemo test-manual-paging test-shell test-shell-history test-environment test-shell-variables` | Host, AddressSanitizer and UndefinedBehaviorSanitizer on affected C tests | Passed |
| Python `test_ponderosa.py`, `test_qualify_m15e.py`, and `test_version.py` | Host | 27 passed |
| `just qualify-m11b` | One and four QEMU CPUs | Both native keyboard profiles passed with exit 33 |
| `python3 tools/qualify_m12a.py --cpus 4` and the same command with `--ipc` | Four QEMU CPUs | Native process/grant/wait and IPC regressions passed with exit 33 |
| `just qualify-m16` | One and four QEMU CPUs | Graphics leases, pointer authority, graphical pixel tests and text-only fallback all passed |
| `python3 tools/qualify_m16_boot.py` | Twelve boot-failure boundaries, each on one and four QEMU CPUs | 24 passed with matching free-frame and live-slab counts per CPU profile |
| GTK frontend | Four QEMU CPUs, X11 keyboard and mouse events through GTK | Passed on the earlier diagnostic image. The final normal-image GTK repeat did not receive the injected X11 keyboard input. |

ASan leak detection was disabled for the C host checks because the local sandbox
disallows LeakSanitizer's tracing requirement. The QEMU resource tests used
kernel frame and slab counters. The boot-failure matrix ran before the final
native fixture added an assertion for the blocked unmap. Both runs used the same
GPU bootstrap, rollback and production graphics path.

## What was observed

- The boot artwork displays `Milestone 16`. Both graphical hosts rendered
  the scene, updated the pointer and panel from real QEMU events, and clipped
  the pointer at both edges. QMP targeted the VGA and virtio display heads
  explicitly and checked the two keyboard source IDs and the mouse source ID.
  Shell line editing, the manual pager and `man --plain pointerdemo`
  remained usable after return.
- The GTK window began on `display0`. X11 events typed `pointerdemo`, switched
  to `display1`, moved the software pointer, clicked the panel and used
  Escape and the text tab to return to the shell. A fresh shell command
  completed there. The GTK window captures show the selected output tabs.
  QMP recorded the guest pixels and serial logged pointer source 3 and
  exit keyboard source 2. These captures are from the successful diagnostic
  build before the final command-publication interlock. Normal-image GTK
  repeats reached the shell but did not receive the injected X11 keyboard
  input. The final normal-image QMP profiles passed independently.
- The lease fixture used two GPUs at 160 by 120 and native C and Rust entry
  points. It covered independent and shared opens, missing rights, malformed
  descriptors, exact lengths, stale generation, partial input copy failure,
  a blocked unmap during VM copy, early VM release before the device wait,
  concurrent same-open submissions, and progress on the independent adapter.
  It tested reacquisition after cancellation and process exit, last-close
  cleanup, and explicit release at zero free frames. A deliberate foreground
  userspace invalid-opcode fault restored the shell and a fresh demo.
- A diagnostic display event crossed a real in-flight transfer. The next
  acquire returned EBUSY through retirement. It then rendered a new frame.
  The stale open was released and closed while that frame remained visible.
  The replacement lease presented a second recognizable frame.
- The malformed-response fixture forced EIO and confirmed quiesced reset
  with zero DMA bytes retained. The timeout fixture withheld acceptance of the
  completion and reset acknowledgment. ETIMEDOUT took the adapter offline and
  quarantined 98,304 bytes in the tested geometry. The fixtures alter observed
  outcomes at the driver boundary while ordinary submit uses the real queue.
- A real relative report was paused after REL_X and left-button down. The
  next foreground owner synchronized before SYN_REPORT. Commit forced a
  second SYNC carrying the held button and left the scene unchanged. Fresh
  motion and a fresh click worked after button release. The pointer authority
  probe repeated 19 READ/SYNC and delegation checks with the current grants
  and real motion records, exercised whole-report overflow and SYNC EFAULT,
  and received only the fresh tagged motion after recovery.
- At each of 40 lease funding failure positions, the native fixture verified
  ENOMEM and exact frame recovery before trying the next position. At each of
  12 boot funding or publication boundaries, the GPU was omitted, the text
  shell booted, and the result matched that CPU profile's baseline inventory.
  The archived bootstrap matrix contains both measurements per site.

The timeout, geometry and interleaving controls exist only in the explicit
diagnostic image. QEMU supplies input and the guest renders every test frame.
ThinkPad validation was unavailable. Native ThinkPad graphics and pointing-device
qualification is scheduled for M20. This is implementation evidence for
independent review.

[Recorded validation commands and artifact hashes](final-validation.log) ·
[Bootstrap measurements](bootstrap-matrix.json) ·
[Evidence hashes](sha256.json)

## GTK mouse capture follow-up

The rebuilt normal image explained how to capture the relative mouse in its
guest prompt and embedded manual. A four-CPU GTK run launched and exited
`pointerdemo` through QMP. X11 input selected `display1` and clicked inside
the scene. The GTK window title then showed its input grab. The guest recorded
mouse source 3 after host mouse movement, and the next host left-click changed
the panel from teal to orange. The captured [initial scene](gtk-capture/scene.png),
[motion](gtk-capture/moved.png) and [click](gtk-capture/clicked.png) show the
guest output at those steps. The one-CPU QMP regression also passed, including
the capture guidance in the embedded manual.

[GTK capture run](gtk-capture/result.json)

## Display geometry recovery follow-up

A GTK window resize changed the normal image's actual virtio scanout from
640×480 to 820×564 after the mouse had changed the panel to orange. QMP sent
the next relative event to `display1`. The demo reacquired the display on the
resulting stale-generation error and painted the scene at the new size with
the orange panel. Escape returned to the shell. The QMP launch and exit used the
ordinary guest keyboard path. [GTK run](display-refresh/gtk-result.json) ·
[Before resize](display-refresh/clicked.png) · [After resize](display-refresh/refreshed.png)

The `refresh` fixture invalidated the lease during the first mouse-driven GPU
transfer on one and four CPUs. It verified the moved pointer and changed panel
on the first refreshed frame, continued motion and clicks, and shell recovery.
The normal QEMU graphics suite passed on both CPU profiles. Formatting,
configured Clippy, the pointer unit tests and the full normal build also passed.
[One-CPU fixture](display-refresh/1-cpu.json) · [Four-CPU fixture](display-refresh/4-cpu.json)
