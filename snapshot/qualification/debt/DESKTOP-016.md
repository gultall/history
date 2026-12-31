# DESKTOP-016 — Make parent folder navigation clear in Open and Save dialogs

**Resolution verified on the M40e review candidate.** In the installed Open and Save dialogs, the current folder and clickable ancestors remained visible several levels inside and outside Home. Up and selection of a higher ancestor reached their respective folders. [Independent review](../../MILESTONE_REVIEW.md#2-independent-validation)

The Open and Save sidebar shows Computer, Home, and the current folder’s final path component. In a deeply nested folder, the intervening folders are missing, so the sidebar looks like a tree but gives no way to select those parents. The toolbar has an Up arrow, and the location field shows the full path. [Sidebar rendering](../../payloads/lib/ui/picker/view.rs#L98) · [Navigation toolbar](../../payloads/lib/ui/picker/view.rs#L260)

Evaluate whether the sidebar’s Computer and Home shortcuts provide enough value to keep it. If retained, make parent folders visible and navigable. If the toolbar and location field cover the navigation needs, consider removing the sidebar, giving its space to the file list, and making the parent-folder control easier to find.

Verify in both Open and Save that users can identify the current location, move up one level, and continue to a higher ancestor from a folder several levels deep, both inside and outside Home.
