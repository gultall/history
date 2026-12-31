# KEYBOARD-003 — Terminal can drop the first key after Enter

**Resolved in independent M31a review of 50d7bcb.** The founder authorized QEMU-only validation for M31a. In both the default and staged Rust builds the next command retained its immediate first letter across an ordinary launch in graphical Terminal and at the boot console. Nested shell typeahead also executed in order. This disposition covers the reported first-key defect. R31A-01 concerns explicit SYNC within a partially consumed report.

## Original report and closure criteria

**Open. Blocks M31a acceptance.** Verify the fix in Terminal on the
designated ThinkPad regardless of the chosen shell direction.
[M31a debt gate](../../milestones/31/31a.md)

In Terminal, submit a command with Enter and immediately start typing the
next command. The first letter of the next command sometimes appears to be
missing. The founder observed this during M29a ThinkPad testing. The
commands, exact timing, and keyboard source were not recorded.

## Reproduction and closure

1. In Terminal, run a short external command such as `true`. Immediately
   type `echo next` without waiting for the prompt. Repeat and check
   whether the new line starts with `echo` or `cho`.
2. Compare with a shell builtin such as `cd .` and with input that starts
   after the new prompt appears. Record the booted version and keyboard
   source. Repeat on the local text console to narrow down the affected
   input path.
3. Trace the missing key through input delivery, foreground ownership,
   and the shell's return to the prompt. The original foreground handoff
   discarded queued reports. M31a keeps complete unread reports across
   ordinary foreground loans.
4. Verify that the next command receives its first key at the agreed
   input boundary and that keys meant for an interactive foreground
   process stay with that process. Confirm on the ThinkPad.

[M31a foreground input contract](../../docs/M31a-DESIGN.md#foreground-input-and-presentation)
· [Separate report of keyboard input stopping across applications](KEYBOARD-002.md)
