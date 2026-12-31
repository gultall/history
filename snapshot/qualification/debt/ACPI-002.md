# ACPI-002 · Handle the ThinkPad power button

**Resolved during independent M44 review of b8f314b5.**

The founder verified the Security dialog, cancellation, repeat press,
locked-session concealment, owner authentication and preservation of
unsaved Editor text on the P16 Gen 2. The reviewer independently exercised
the fixed-button path in KVM. See the [review](../../MILESTONE_REVIEW.md).

M34d left the physical power button unbound. Linux identifies the designated
ThinkPad P16 Gen 2's power button as the ACPI control-method device
`PNP0C0C:00`. Gultall's shutdown-only ACPI executor supplies no runtime
notification path for a short press.
[M34d trigger evaluation](../../docs/M34d-IMPLEMENTATION.md#trigger-evaluation) ·
[ThinkPad input inventory](../evidence/thinkpad-hardware/input-devices.txt)

Deliver the short-press event through the runtime ACPI service required by
[ACPI-001](ACPI-001.md). In a signed-in, unlocked graphical session, one short
press opens the existing Gultall Security dialog. The dialog's actions retain
their existing session and power checks. While locked, a short press must
leave the session concealed and still require authentication.

Verify on the designated ThinkPad that a short press opens the dialog and
keeps the session running. Cancel and verify that the same windows and
unsaved work remain accessible. Press again to verify the event path still
works after cancellation. Repeat while locked and verify that owner
authentication is still required.
[M44 gate](../../milestones/44/44.md)
