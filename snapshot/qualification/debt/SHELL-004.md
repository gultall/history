# SHELL-004 — Terminal arrow keys do not move the command-line cursor

**Resolved in independent M31a review of 50d7bcb.** Terminal framebuffer readback on the default and staged Rust images verified cursor motion, insertion, deletion, both endpoints, history recall and a wrapped edit. The submitted and recalled commands produced abcd and abxd. The founder authorized QEMU-only validation for M31a.

## Original report and closure criteria

**Open. Blocks M31a acceptance.** Verify command-line cursor movement in
Terminal regardless of the chosen shell direction.
[M31a debt gate](../../milestones/31/31a.md)

The founder reports that the arrow keys do not move the cursor within the
current command in Terminal. This makes it hard to edit recalled commands.
The affected build, keyboard source, and root cause are unverified.

## Reproduction and closure

1. In Terminal, type `echo ac` without submitting it. Press Left, type
   `b`, press Right, and type `d`. Verify that the cursor follows each
   movement, the line reads `echo abcd`, and Enter prints `abcd`.
2. Press Up to recall that command. Press Left, Backspace, and type `x`.
   Verify that the edited line reads `echo abxd` and Enter prints `abxd`.
3. Verify that Left and Right stop at the ends of the editable command line
   and that Up and Down still navigate command history. Record the tested
   build and keyboard source for independent review.

[Existing command history contract](../../docs/M13a-IMPLEMENTATION.md#command-history-and-escape-shell-002)
