# DESKTOP-035 — Removable volume icons on the desktop

**Resolved in [M45d](../../milestones/45/45d.md).** Independent KVM tests verified volume visibility, placement, Open, Terminal cwd, busy errors and retry, removal and reconnect. See the [independent review](../../MILESTONE_REVIEW.md).

## Original issue

The [desktop shell](../../payloads/desktop_shell/icons.rs) should
offer a setting to show mounted external removable volumes. Users should
be able to browse and safely unmount a volume directly from the desktop.

## Closure criteria

- With the option enabled, show one icon per mounted volume, including
  volumes already mounted at sign-in. Remove the corresponding icon on
  unmount or disconnect. Turning the option off hides the icons without
  unmounting anything.
- Double-click or choose **Open** from the right-click menu to open File
  Manager at the volume root. **Open Terminal Here** starts a terminal
  with that root as its working directory.
- **Unmount** requests a safe unmount. If it fails, show a visible error
  dialog identifying the volume and reason. Keep the icon while mounted
  and allow retry. Verify with a busy volume, then release it and retry.
- Test two volumes with identical labels and reconnect one. Each action
  must target the correct current mount even as [mount naming](FS-016.md)
  changes.
