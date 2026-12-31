# BOOT-002 — Retire the legacy RAM-root boot profile

**Resolved at M38c acceptance.** Independent review verified disk-backed production and fixture launches, kernel reuse after payload edits, writable RAM scratch and the system-volume recovery shell with data absent. [Independent review](../../MILESTONE_REVIEW.md)

Production already launches init and other userspace programs from ext4.
The legacy profile embeds a second payload inventory in the kernel and seeds
a writable RAM root at boot. Edits to ordinary userspace programs therefore
invalidate the production kernel build. Affected qualification tools also
rely on the legacy profile's writable paths and optional fixture mounts.

Retire the RAM-root image, loader fallback and embedded seed inventory.
Use GPT images for the standard build and run path and for qualification.
Preserve the assertions made by allocation and VFS probes, including
operations on RAM-backed scratch files. Keep normal `/tmp` and data-loss
recovery from the system volume. Verify launches from the ext4 root and
verify that the retired root has no fallback in the production kernel.

[M38c scope](../../milestones/38/38c.md)
