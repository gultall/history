# QUAL-017 — Programs selection in the historical File Manager driver

**Open. Assigned to [M62](../../milestones/62/62.md).**

During an installed 800×600 KVM regression,
the [Programs helper](../../tools/m36_launcher.py#L49) observed File Manager
at the bottom of the scrolled list. Its click opened Font Viewer and the
[M39a driver](../../tools/qualify_m39a.py#L221) timed out waiting for File
Manager. The helper clicks the first matching capture without rechecking the
row after pointer movement. The exact cause of the changed selection is
unconfirmed. [Programs](../evidence/m42a/acceptance/menu-row.png) ·
[Window after selection](../evidence/m42a/acceptance/menu-result.png)

The M42a demonstration and the separate permission editor check used the
native Properties command through Terminal. Before relying on the scrolled
Programs launch as an unattended File Manager gate, verify the hovered
entry at click time, check that the intended window actually opens and
exercise repeated launches with the target at the bottom of the list.
