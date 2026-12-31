# DESKTOP-013 — Share the Computer icon between file dialogs and File Manager

**Resolved in the combined debt qualification, 2026-12-05.** Installed
QEMU captures showed matching Computer icon pixels in File Manager, Open,
and Save As. The File Manager label and disclosure control fit beside the
icon in both expanded and collapsed states.

The Computer entry in the Open and Save dialog sidebars uses a different icon from the Computer row in the File Manager tree. Use the existing dialog icon in both places by sharing the `style::computer` renderer. Allow enough space in the File Manager row for the icon and label. [Dialog sidebar](../../payloads/lib/ui/picker/view.rs#L98) · [Dialog icon](../../payloads/lib/ui/style.rs#L112) · [File Manager tree rendering](../../payloads/file_manager/view.rs#L426)

Verify visually that File Manager, Open, and Save As all show the existing dialog icon beside Computer, with no clipping or overlap with the label or tree expander. Check the File Manager row both expanded and collapsed.
