# KEYBOARD-001 — ThinkPad Caps Lock and Num Lock indicators stay dark

**Open. Assigned to [M58a](../../milestones/58/58a.md).**
Complete the remaining ThinkPad local text-console evaluation. The founder
released the M36b acceptance gate during corrective review.

During M28b hardware validation on the designated ThinkPad, the founder
reported that neither the Caps Lock nor the Num Lock indicator lit when
pressed. Caps Lock appeared to change letter case. Num Lock appeared to
have no effect on typing. The exact key sequence and console context were
not recorded. The cause of each symptom remains open.

The original M36b gate required both console paths on the designated ThinkPad.
The final review disposition below narrows the remaining physical check. [M36b debt gate](../../milestones/36/36b.md)

## Reproduction and closure

1. On the built-in keyboard, toggle Caps Lock while typing letters in
   graphical Terminal and at the local text console. Record the visible
   case and indicator separately. Repeat with Shift and check that holding
   Caps Lock does not cause repeated toggles.
2. Toggle Num Lock in both paths and exercise the ThinkPad's supported
   keypad or numeric key sequence. Record the emitted behavior and the
   indicator separately. Confirm the key sequence and indicator support on
   the same hardware under the reference OS if either is unclear.
3. Verify that each supported physical indicator follows the active input
   state when toggled independently and when both locks are on. Verify that
   case and keypad behavior match the active lock state through focus or
   session changes and after leaving a session. Exercise both text and
   graphical modes on the ThinkPad before closing the debt.
4. Capture any `I8042 LED commands disabled until reboot` diagnostic from
   `/dev/klog`. Trace key delivery, lock policy, LED requests, and controller
   acknowledgments as needed. Preserve ordinary typing if LED output fails.
   A QEMU acknowledgment can exercise the command path. Physical indicators
   require observation on the ThinkPad.

[Existing physical indicator procedure](../../docs/M14-HARDWARE-TEST.md#caps-lock-and-num-lock-indicators-r7-onward) · [Input and LED contract](../../docs/M14-IMPLEMENTATION.md#approved-led-output-extension-2026-11-16)

The M36b candidate grants explicit output authority to the trusted graphical
seat owners and supplies a single graphical lock state to clients. In KVM,
two Terminal windows followed fresh Caps and Num transitions across focus
changes. The installed text fallback also preserved case, keypad translation
and repeat policy. Both PS/2 profiles observed command acknowledgments for
masks 0, 2, 3, 1 and 0. Physical indicators and supported keypad behavior
still require the designated ThinkPad in graphical and text modes.
[M36b contract](../../docs/M36b-IMPLEMENTATION.md#graphical-lock-keys-and-indicators) · [Guest evidence](../evidence/m36b/)

During independent M36b review the founder observed Caps Lock and Num Lock
change both typing and their physical indicators in graphical Terminal and
Editor on the ThinkPad. Shift with Caps produced lowercase, held keys worked,
both locks worked together, and indicators persisted across applications.
The reviewer verified both console paths in PS/2 KVM. During corrective work
the founder also reported that both physical indicators went off after
Sign Out and after Ctrl+Alt+Esc from the graphical session. The physical
local text-console check remains outstanding.

The corrective diagnostic image `build/gultall-m36b-text-console.img`
offers the existing **Gultall trackpad diagnostics** boot entry for the
local shell. The same image booted into the local shell in KVM and echoed
`Aa7` using Caps Lock, Shift and Num Lock. Record the ThinkPad's visible
indicators and typing using the reproduction steps above.
[Diagnostic entry](../../docs/M20-IMPLEMENTATION.md#pointer-failure-diagnostics) ·
[Corrective KVM transcript](../evidence/m36b-corrective/text-console.log.gz)

At final review the founder directed that physical local text-console behavior would be evaluated separately and authorized proceeding fully on the evidence already supplied. The graphical and session-transition observations satisfy the revised M36b gate. Complete steps 1–4 on the physical local console at that separate evaluation before closing this record. Its results remain outstanding.
