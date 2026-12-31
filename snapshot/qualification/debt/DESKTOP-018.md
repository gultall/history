# DESKTOP-018 — Enable file type filtering in Open dialogs

**Resolution verified on the M40e review candidate.** Image Viewer accepted a JPEG filter with the mouse, kept the child folder visible, retained the filter after navigation and restored the extensionless entry when All Files was selected with the keyboard. [Independent review](../../MILESTONE_REVIEW.md#2-independent-validation)

The shared Open dialog displays **All Files (*.*)** in the **Files of type** field. The field is read-only and offers no way to filter the list. Let apps supply filters for the formats they can open and let users select them with the mouse or keyboard. Keep **All Files** available. [Type field rendering](../../payloads/lib/ui/picker/view.rs#L370)

Apply the selected filter to the file list across folder navigation and keep folders visible so users can still browse. Verify in Image Viewer that selecting a supported image filter hides unrelated files, that the filter stays active after navigating to another folder, and that switching to **All Files** restores the full list, including extensionless files.
