# DESKTOP-045 — File Manager sort key and direction

**Resolved in [M47e](../../milestones/47/47e.md).** See the
[independent review](../../MILESTONE_REVIEW.md) for guest and host evidence.

Add File Manager settings for sorting by **Name**, **Size** or **Date**
in ascending or descending order. Default to **Name, A to Z**.

## Closure criteria

- Save both choices per account. Check all six combinations with known
  names, sizes and dates. Label the timestamp used for Date and define
  predictable ordering for ties and unavailable metadata.
- Check [Show folders first](DESKTOP-043.md) both on and off, including
  descending order. Recheck after refresh, opening another tab and signing
  back in.
- Apply ordering to List and the automatic Icons grid. Preserve selected
  items and explicit icon placements when changing the order.
