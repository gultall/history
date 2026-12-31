# DESKTOP-015 — Use common error dialogs across desktop apps

**Resolved in [M47a](../../milestones/47/47a.md).** See the [independent review](../../MILESTONE_REVIEW.md) for evidence.

When Image Viewer encounters an unsupported image format, it displays the error in a label at the bottom of the window. Show it in a common error dialog owned by Image Viewer, with the supported formats listed in the message. Route other image loading and playback errors through the same dialog. [Image loading errors](../../payloads/image_viewer.rs#L312) · [Playback errors](../../payloads/image_viewer.rs#L342) · [Inline error label](../../payloads/image_viewer.rs#L596)

Audit all desktop apps for in-window labels that report errors. Replace them with the shared error dialog, including for failures reported by background operations. Keep ordinary status and progress text in the window. [Shared dialog helpers](../../payloads/ui_dialogs.rs#L133)

Verify that opening an unsupported image shows one error dialog with the supported formats and that dismissing it returns control to Image Viewer. For each other converted error path, trigger a representative failure and verify that the dialog belongs to the affected window and the in-window error label is gone.
