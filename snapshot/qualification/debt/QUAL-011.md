# QUAL-011 — Summit Stacks qualification depends on the opening shuffle

**Resolved in M40g independent review.** In M36b corrective review the installed desktop demonstration read 24 valid opening tableaus and exhausted its search for an immediately movable two-card run. The driver then stopped before the later Editor and Terminal checks. Its card-recognition assertions passed on each layout. This outcome gives no verdict on the game's ability to move a legal run.

Before relying on this combined demonstration as an unattended regression gate, make the run setup reproducible through supported guest actions, or find a legal sequence that creates a movable run. Retain the framebuffer check of the two cards at their destination. Deferral is acceptable for this review because the reviewer can distinguish an exhausted search from a failed move, and require an observed successful transfer for acceptance. [Guest observer](../../tools/qualify_m36b.py)

M40g implementation uses the observed tableau to plan a legal sequence
of single-card setup moves before transferring the pair. The driver
recognizes the moved cards at their destination and can run Summit Stacks
on its own with `--summit-only`. Independent review owns disposition.

Independent review verified legal setup paths for 1,024 separately chosen
opening deals. In the installed guest the observer parked one card, built a
pair and saw both cards at their new destination. This satisfies the assigned
Summit Stacks gate. The separate Editor observer issue remains in QUAL-016.
[Independent transfer](../evidence/m40g/review/summit-pair.png) ·
[Installed run](../evidence/m40g/review/summit.log)
