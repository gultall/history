# DESKTOP-025 — Find stays open when the pointer moves down the desktop Menu

**Resolved in the combined debt qualification, 2026-12-05.** In the installed
QEMU guest, moving straight down closed Find and highlighted the visible
Lock and Log out rows as the main menu scrolled. Moving across the Find row
into its submenu kept it open and allowed a Find command to launch.

Open the desktop **Menu**, hover **Find** until its submenu opens, then move
the pointer straight down the main menu toward **Lock** and **Log out**.
The reported behavior is that the menu scrolls to reveal the session actions
while **Find** can remain highlighted and its submenu stays open.

When the pointer moves down the main menu, close the Find submenu and update
the highlight to reflect the visible row under the pointer. Verify both the
scrolling case and direct movement from Find into its submenu, where the
submenu should remain open and usable.
