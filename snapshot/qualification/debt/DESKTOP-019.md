# DESKTOP-019 — Use file associations for the Find dialog’s Open button

**Resolution verified on the M40e review candidate.** Find opened the selected image and UTF-8 text with their current handlers and opened a directory in File Manager. Selecting the Bitblast executable offered Open With. [Independent review](../../MILESTONE_REVIEW.md#2-independent-validation)

The **Find — Files or Folders** dialog shows an **Edit** button that sends the selected regular file to Editor. Replace it with **Open** and route it through the same action Find already uses for double-clicking a result. That action uses the file’s association, offers the existing **Open With** chooser when needed, and opens directory results in File Manager. [Find buttons](../../payloads/find_window/view.rs#L469) · [Find open action](../../payloads/find_window.rs#L275)

Verify that **Open** launches the associated app for both an image and a text file, that an unassociated file invokes the chooser when available, and that opening a directory launches File Manager. The hard-coded Editor launch is also the source of the related executable-as-text report. [EDITOR-003](EDITOR-003.md)
