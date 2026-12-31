# DESKTOP-005 — Windows key does not open Menu

**Resolved for the standalone tap in independent M34a review.**

The founder reports that pressing and releasing the Windows key on the
Gultall desktop leaves Menu closed. A standalone tap of the Windows key
(also known as Super or Meta) should open the desktop Menu. The M34a
implementation handles a standalone release in the compositor. The keyboard
decoder already delivered the left and right Super transitions.
[M34a debt gate](../../milestones/34/34a.md)

For closure, test through real guest keyboard input in QEMU and on the
designated ThinkPad. With Menu closed, tap the Windows key first on the
desktop and then with a window focused. Verify that Menu opens once, works
from the keyboard, and restores ordinary window input when dismissed.
Check that holding the key does not repeatedly activate Menu and that the
taskbar button and Ctrl+Escape still open it.

## Independent M34a disposition

On candidate `3b8fec6`, the independent four-vCPU KVM guest passed the
desktop and focused-Terminal checks above. In direct response to the same
physical checklist, the founder confirmed that the candidate works as
intended on the designated ThinkPad. This resolves the reported standalone
tap defect. The reviewer also observed Menu opening when the pointer button
was already held before Super. That separate chord error is blocking
finding R34A-04. Requalify affected input paths when it is corrected.
[Independent review](../../MILESTONE_REVIEW.md)

The founder subsequently confirmed that validation of the corrected M34a image worked on the designated ThinkPad in response to the physical checklist, including both pointer/Super chord orders. The independent guest checks and that operator confirmation close the corrected-build gate.
