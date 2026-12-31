# M40a implementation qualification

The production candidate uses the M40a runtime at `d99c30f4`. Installer
and supplemental volume captures used `3c89d3aa`, before the File
Manager sidebar pointer-state correction. The installed
qualification disk combines that system with a disposable copy of the
accepted M39g enrolled data. The reference boot image was built at the M39g
runtime commit `0d2dc908`, which is the runtime of annotated acceptance
`babd5050`. Image and shared data fingerprints are in
[images.sha256](images.sha256).

The boot comparison used four vCPUs, 1 GiB RAM, OVMF, and KVM. Each attempt
uses a fresh QEMU snapshot and ends at graphical sign-in. See the
[summary](boot-summary.json) and [per-boot records](boot-runs.tar.gz).

| Guest evidence | Captured observation |
| --- | --- |
| [Default desktop](default-desktop.png) | Trash, Home, and Filesystem in the enrolled profile |
| [Programs context menu](program-context.png) | Add to Desktop and Add to Quick Launch |
| [Restore picker](restore-elsewhere.png) | Standard folder picker after a collision at the original path |
| [Shift+Delete](shift-delete-confirms.png) | Confirmation before permanently deleting an item in ordinary File Manager |
| [Desktop comparison](desktop-comparison.png) | Approved mockup beside the guest wallpaper, icons, File Manager, and launcher |
| [Appearance](appearance-toggles.png) and [sign-in again](layout-persisted.png) | The Trash setting and free positions persisted for Alice while the other profile retained its defaults |
| [Reattached volume](reattached-trash-item.png) | The item returned to the Trash view at the new mount path |
| [Trash unavailable](trash-unavailable.png) | The foreign root rejected provisioning and left the item available for a separately confirmed deletion |
| [Installer completion](installer-complete.png) | Fresh split installation followed by cold boot and enrollment |
| [Startup label](version.png) | Milestone 40a |
| [Icon arrangement](arrange-by-name.png) | Arrange by Name applied after creating a new desktop directory |

[Guest check results](guest-checks.txt) include the complete scenario and
focused follow-up checks. The installed workflow is driven by
`tools/qualify_m40a_desktop.py`.
Its `--volume-only` case qualifies provisioning a foreign ext4 volume
and refreshing Trash as that volume detaches and reattaches under a
different mount path. The `--volume-denied` case checks both confirmation
steps when the foreign root rejects provisioning. The
[`--volume-full` capture](restore-volume-full.png) shows the restore error
with a full destination. The test checks the retained item byte for byte and
verifies that no destination or staging file remains.
`tools/qualify_m40a_storage.py` checks packaged
volumes and the native formatter independently of the graphical session.
