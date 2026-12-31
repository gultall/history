# EDITOR-004 — Holding Tab in Editor inserts only one tab

**Resolved in the independently reviewed M40c runtime, 2026-12-05.**

## Reproduction

1. Open a blank document in graphical Editor and focus the document pane.
2. Hold unmodified Tab beyond the keyboard repeat delay, then release it.
3. Save the document and inspect its bytes.

**Reported result.** The held key inserts one tab.

**Expected result.** A tap inserts one literal tab (`0x09`). A hold inserts
one literal tab for the press and one for each repeat until release. Repeated
insertions use the ordinary M40c undo history. Verify that Tab focus navigation
still works in Editor dialogs.

## Initial diagnosis

Editor maps key code 15 to a tab byte, and the compositor's key repeat
allowlist omits that code. The diagnosis is based on source inspection.
[Editor key handling](../../payloads/editor.rs#L599) ·
[Compositor repeat policy](../../payloads/compositor/window.rs#L1380)

## M40c implementation

Editor opts in to Tab repeat on its document connection. Owned dialogs and other
applications retain their own input policy. Each delivered Tab repeat enters the
same undo history as an ordinary Tab press. In the independent installed KVM run, a 650 ms hold appended eight literal tab bytes. One Undo removed exactly the last tab. Holding Tab in the owned Settings dialog advanced focus once. The window-policy test also verified repeat cancellation on focus transfer. This resolves the debt gate.
[M40c design](../../docs/M40c-DESIGN.md)
