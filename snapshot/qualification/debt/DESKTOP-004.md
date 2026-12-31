# DESKTOP-004 — Held keys do not repeat in the GUI

**Resolved in M30a.**

The founder reports that holding `a` in the graphical Editor inserts only
one `a`. To reproduce, launch Editor from Menu, focus the document, and
hold the key long enough for normal repeat to start. A tap should insert
one character. A hold should start repeating after a delay and stop on
release. This report does not establish which layer loses or fails to
generate the repeats. [Graphical input contract](../../docs/M19b-IMPLEMENTATION.md)

For closure, exercise a continuous key hold and release through the guest
input path in Editor and Terminal on QEMU and the designated ThinkPad.
Verify that repeat stops on release and does not continue in another
window after a focus change. Preserve single-tap behavior and ensure held
modifiers and shortcut keys do not cause unintended repeated actions.

## M30a corrective review

The founder confirmed that key repetition worked on the ThinkPad installation
with root and data on the smaller NVMe. The earlier independent QEMU run
observed a held key repeat in Terminal and Editor, release stopping Terminal
repeat, and focus transfer suppressing further Editor key input in Terminal.
The physical report did not describe release or focus transfer in each
application. Record those observations to complete the physical gate.
[Independent M30a review](../../MILESTONE_REVIEW.md)

## Independent closure

The founder confirmed that the prior installer passed the ThinkPad key-release
and focus-transfer checks and waived a physical rerun on the final build.
The prior guest tests exercised repeat through Editor and Terminal. The final
corrections changed Bitblast reporting and left the repeat implementation
intact. All 25 window-policy tests passed on the submitted tree, including
focus-bound repeat and shortcut handling. This completes the physical and
guest evidence for DESKTOP-004. [Final review](../../MILESTONE_REVIEW.md)
