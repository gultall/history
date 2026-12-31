# DESKTOP-003 · Terminal soft wraps across the scrollback boundary

**Resolved in [M47a](../../milestones/47/47a.md).** See the [independent review](../../MILESTONE_REVIEW.md) for evidence.

Originally deferred at M21 review. Affects Terminal grid reflow on resize.

When the last history row continues into the live grid, reflow terminates that row and starts the live content on a new row. An independent host check of the production grid printed `abcdefghijkl` into four columns by two rows, then widened to eight columns. The resulting rows were `abcd`, `efghijkl` and a blank row. The original logical line fits as `abcdefgh`, `ijkl`. The byte stream survives, but the extra visual break depends on where the history boundary happened to fall. [Reflow implementation](../../payloads/terminal_grid.rs)

M21 specifies a line-scrolling viewport and the implementation documents separate history and live reflow. Scrolling to either end, the live cursor, and ordinary input and output work. Deferral is acceptable for that scope. Resolve before exposing Terminal operations that need continuous logical lines across scrollback and the live grid, such as selection/copy of wrapped lines or search across the boundary. At that point preserve soft-wrap continuity, styles and cursor position under narrowing and widening, including history eviction.
