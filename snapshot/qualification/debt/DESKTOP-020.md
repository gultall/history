# DESKTOP-020 — Refresh File Manager when the current folder changes

**Resolution verified on the M40d candidate at 29a43920.** In an installed four-vCPU KVM guest, shell create, rename, move and removal updated the displayed entries. Navigation switched the observed directory, a write after metadata-right revocation appeared, and leaving the second volume released the watch for unmount. [Independent review](../../MILESTONE_REVIEW.md) · [Guest evidence](../evidence/m40d/review/guest-witnesses.txt)

Original finding and closure criteria follow.

File Manager refreshes on request and after some of its own operations. Changes made by a shell command, another app, or another File Manager window can leave the current folder listing stale. Refresh the listing automatically when its directory entries change. [Refresh handling](../../payloads/file_manager.rs#L361) · [Manual Refresh action](../../payloads/file_manager.rs#L673)

Prefer a filesystem change notifier for the displayed directory. Evaluate whether the VFS can supply those notifications and avoid periodic polling wherever notifications are feasible. Update the watch on navigation, release it when the window closes, and ignore events from a previous folder that arrive after navigation.

With a folder open in File Manager, create, rename, move, and delete entries from another process. Verify that the listing updates without using Refresh. Navigate to a second folder and verify that changes there update its listing while changes in the first folder leave the current view alone.
