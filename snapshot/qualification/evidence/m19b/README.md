# M19b implementation evidence

The integration image boots the normal desktop with one opt-in native probe
under /tests. Only the probe is added to that image. The host drives QEMU key
and pointer input and captures the actual guest display. The harness decodes
Terminal cells against 95 distinct printable-ASCII cell rasters sampled from
the bundled font in the live guest. It also checks the focused cursor and the
version label against individual pixels.
[Replay harness](../../../tools/qualify_m19b.py) · [Native probe](../../../payloads/terminal_probe.c)

The one- and four-CPU runs passed using QEMU TCG with 128 MiB. Both exact
splash comparisons read Milestone 19b. The second shell made a directory,
changed into it, wrote a file and read it while the first shell's child
awaited input. Both started at 48 columns by 11 rows. Resizing the second
to 56 by 15 preserved a wrapped command. Backspace edited that command
before execution. The first child received A only when its window was
focused again and reported its original geometry. Closing that window with
a second child blocked left the other shell usable. The surviving session
exercised native clear, scrolling, history, plain man output and shell exit.
[One-CPU result](terminal-cpu1.json) · [Four-CPU result](terminal-cpu4.json) · [Splash](version.png)

[Independent geometry](independent-geometry.png) shows the two live
windows before the child receives input.
[Child resumed](child-resumed.png) shows its output in the first session.

The guest probe checked invalid geometry and key codes, endpoint/control
type checks, held-modifier release, independent queues, EFAULT without
consumption, clear ordering, empty drain, zero-byte output, and writer
backpressure. A prefilled FIFO held a foreground writer until drain. A
released borrower remained live until the host closed its session, then the
kernel reported termination. Closing a second host handle revoked its
endpoint. These assertions ran in both CPU configurations.

The normal image built separately without the probe. Window-state and
taskbar scenarios and the normal Font Demo scenario passed on four CPUs.
A separate framebuffer boot on four CPUs displayed the M19b splash,
ran a foreground echo, opened the interactive man pager and restored the
shell after Q. The normal-image SHA-256 appears in the desktop regression
results. The Font Demo run checked the M19b version with the same splash
pixel helper used by the historical Font Demo harness.
[Window regression](m18b-cpu4.json) · [Font Demo regression](m19a-cpu4.json)

Formatting, configured Clippy, command metadata, shell parser and history,
manual and input helpers, desktop policy, and ponderosa-core terminal and
framebuffer tests passed. The implementation did not run the full historical
qualification matrix, an exhaustive allocation-failure injection campaign
for the new host objects, or ThinkPad integration. Physical qualification is
scheduled for M20.
