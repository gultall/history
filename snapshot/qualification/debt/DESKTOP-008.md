# DESKTOP-008 — Print Screen does not save a screenshot

**Open for remaining ThinkPad checks. Assigned to [M62](../../milestones/62/62.md).**
The founder accepted M36h with the
installed KVM evidence and deferred the physical check. During M34a ThinkPad validation, the founder reported that pressing Print Screen in the graphical desktop produced no screenshot. M36h introduces the session screenshot capability and owns the fix.

With a recognizable window visible, press Print Screen. The signed-in user should find a full-desktop PNG directly in their home directory with a recognizable name, for example `Screenshot-2026-11-26-162700.png`. Press the key again in quick succession and verify both images can be opened, contain the expected desktop, and have distinct names. Repeat under a second account to check the destination. [M36h Screenshot](../../milestones/36/36h.md)

The [M36h preview qualification](../../docs/M36h-IMPLEMENTATION.md#qualification)
verified two rapid Print Screen captures, decoded desktop contents and account
isolation on an installed KVM guest. On the ThinkPad P16 Gen 2, the founder confirmed that pressing the physical
Print Screen key saved a PNG and that the file opened in Image Viewer.
The founder also confirmed that two quick presses produced two files with
distinct names. The remaining physical checks are to open both rapid captures
and verify their desktop contents, then confirm that a capture under a second
account lands in that account's home directory.
