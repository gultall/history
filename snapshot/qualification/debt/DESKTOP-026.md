# DESKTOP-026 — Lock the desktop with Ctrl+Alt+L

**Resolved in the combined debt qualification, 2026-12-05.** In the installed
QEMU guest, holding Ctrl+Alt+L locked once. Unlocking restored the same
Editor window and unsaved text. Releasing the held L after unlock preserved
ordinary L input, and Ctrl+Alt+Delete still opened session actions.

Add Ctrl+Alt+L as a desktop-wide shortcut for **Menu → Lock** in a signed-in
graphical session. Route the chord through the existing session lock action
and its authorization rules. Consume the triggering L press, repeats, and
release so the focused application does not act on the shortcut. Holding the
chord should trigger a single lock.

Verify the shortcut with an application focused. Unlock and verify that the
same session and windows are restored. Check that ordinary L input and
unrelated shortcuts still work.
