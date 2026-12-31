# Nine rounds of firmware fixes

A reviewer changed a name in a firmware table from `WINDTEST` to `ADebTabl`. The computer stopped shutting down.

This was a controlled test during [M45h](../snapshot/milestones/45/45h.md), the milestone that taught Gultall to run more of the instructions a computer’s firmware supplies through ACPI. Both test cases described a valid shutdown path. Only one name made the kernel insist on finding an optional debugging facility. The shutdown code didn’t even use it.

## How did a name get a vote?

Earlier code recognized particular Lenovo firmware tables and used those matches to decide which operations to allow. That could make a firmware update change the kernel’s behavior even when the hardware interface stayed the same.

After the initial review, the founder spelled out the rule. A machine with compatible interfaces and drivers should work without anyone adding its model or auditing its particular BIOS. A workaround for a demonstrated hardware quirk could stay, limited to the operation that needed it.

The first correction removed the original profile checks. That’s when the reviewer tried renaming the table. The next round passed the generic shutdown tests.

## What was left by round nine?

A different problem, on a different ThinkPad. The power button on the AMD machine still did nothing. The touchpad driver owned pin 8. The firmware needed pin 0 for the button. The eighth fix rejected pin 0 because its interrupt was enabled.

The ninth revision let the driver sample the input while still checking ownership. On the laptop, two presses produced two events. The founder confirmed that the power dialog and touchpad both worked.

The [acceptance report](../snapshot/MILESTONE_REVIEW.md?plain=1#L7110-L7149) records a separate decision. The team still couldn’t demonstrate the Intel machine detecting a move onto someone’s lap. Even the Fedora comparison recorded no transition. The founder deferred that question as [ACPI-003](../snapshot/qualification/debt/ACPI-003.md).

Follow R45H-01 through the [initial finding](../snapshot/MILESTONE_REVIEW.md?plain=1#L8438-L8478), [table rename](../snapshot/MILESTONE_REVIEW.md?plain=1#L8252-L8265) and [retest](../snapshot/MILESTONE_REVIEW.md?plain=1#L8105-L8114). For R45H-09, compare the [ninth handoff](../snapshot/MILESTONE_HANDOFF.md?plain=1#L2654-L2674) with the [physical retest](../snapshot/MILESTONE_REVIEW.md?plain=1#L7208-L7233).

[All stories](README.md)
