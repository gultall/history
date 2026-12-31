# M39b redesigned dialogs

These installed KVM guest captures use runtime commit `932e1b4f46ca93458d3d72f972a274b82a56752d`.

- [Open File](editor-open.png)
- [Save As](editor-save-as.png)
- [Browse for Folder](find-browse-success.png)
- [Confirm Overwrite](editor-confirm-overwrite.png)
- [Permission error](editor-save-denied.png)
- [Paint New confirmation](paint-new-close.png)
- [Resource Monitor confirmation](monitor-end-default.png)

The qualification driver exercised Back and Forward, folder selection and
cancellation, exclusive first save, overwrite and ACL denial, document readback,
and safe dismissal of Paint and Resource Monitor confirmations.

The boot comparison uses fresh snapshots of M39a and the visual correction,
both in installed mode and with byte-identical starting data. The summary
identifies the images, host and VM settings. The archive retains the individual
checkpoints, commands and logs. [Boot summary](boot-summary.json) ·
[Per-boot records](boot-runs.tar.gz)
