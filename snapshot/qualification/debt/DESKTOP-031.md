# DESKTOP-031 — Improve icon quality inside User Manager

**Resolved in [M47a](../../milestones/47/47a.md).** See the [independent review](../../MILESTONE_REVIEW.md) for evidence.

The founder reports that icons inside User Manager look pixelated and
low quality. Jagged silhouettes and indistinct details make account
and action icons harder to recognize.

The [main window](../../payloads/user_manager.rs#L276) and
[dialogs](../../payloads/user_manager/dialogs.rs#L560) use the shared
[person and symbol drawing routines](../../payloads/user_manager/dialogs.rs#L100)
at sizes from 16 to 53 pixels. The Control Panel launcher uses separate
artwork. Changing that asset alone would leave the in-app icons unchanged.

## Closure criteria

- Improve the toolbar, user and group lists, selected account portrait
  and dialog icons. Keep silhouettes clean and badges legible at each
  displayed size, with distinct add and remove actions.
- Open User Manager from Control Panel, select an account and open
  account and group dialogs. Inspect the small and large icons at native
  display size for jagged edges, clipping and alignment with nearby text.
  Retain before-and-after screenshots for independent review.
