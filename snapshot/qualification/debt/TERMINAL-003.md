# TERMINAL-003 — Ctrl+Shift+K shortcut for Clear Screen

**Resolved in the combined debt qualification, 2026-12-05.** In the installed
QEMU guest, the menu displayed Ctrl+Shift+K and the chord cleared the display
while a foreground process was reading input. The process recorded the
plain Ctrl+K press and release and accepted a subsequent key. It received no
K transitions from Ctrl+Shift+K.

Graphical Terminal exposes Clear Screen through its Terminal menu. Bind **Ctrl+Shift+K** to the same command and display the shortcut beside the menu item.

With Terminal focused and the menu closed, start a foreground program that reads input, then press Ctrl+Shift+K. Verify that the visible terminal display clears, that the program continues to receive input, and that the chord itself never reaches the program. Check that plain Ctrl+K retains its existing behavior.

[Terminal menu](../../payloads/terminal.rs)
