# KEYBOARD-004 — Shift capitalization in `disk edit` on the ThinkPad

**Resolved in independent M31a review of 50d7bcb.** The founder authorized QEMU-only validation for M31a. Both Shift keys produced the intended uppercase letters, released back to lowercase, and produced shifted punctuation in Terminal and at the boot console. The GPT name survived graphical write and offline readback. The text editor staged a shifted positive resize and exited without writing. Physical recurrence remains unmeasured.

## Original report and closure criteria

**Open. Blocks M31a acceptance.** Verify the editor on the designated ThinkPad
regardless of the chosen shell direction.
[M31a debt gate](../../milestones/31/31a.md)

The founder narrowed the report to `disk edit`. Shift appears to work
elsewhere in the ThinkPad UI. The exact editor field, build, and Shift key
side remain unverified.

The editor reads foreground seat key events. Its keyboard decoder applies
Shift before the editor folds uppercase letters to lowercase for shortcuts,
size units, types, and PARTUUIDs. Shifted punctuation still passes through.
The GPT name field preserves case. QEMU qualification submitted a shifted
`+` in a resize and persisted the mixed-case name `Edited ESP`.
[Input handling](../../payloads/commands/storage_input.h) ·
[GPT editor](../../payloads/commands/disk_editor.h) ·
[Guest qualification](../../tools/qualify_m29c.py)

## Reproduction and closure

1. On the built-in keyboard with Caps Lock off, open `disk edit` on a
   disposable disk. In the GPT name field, type unshifted letters and letters
   with each Shift key. Verify that the displayed and staged name preserves
   that mix and that releasing Shift restores lowercase. Repeat at the boot
   console and in graphical Terminal. Quit without writing.
2. Check that a shifted `+` works in the resize field and that a size such
   as `12 GB` is accepted even though its units appear in lowercase.
   Record the build and exact field. If the observation is limited to the
   case-insensitive fields and both name and punctuation checks pass, record
   that result for independent closure. Fix any reproduced loss of Shift
   in the case-preserving field or in shifted punctuation.
