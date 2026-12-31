# CHECKERS-001 — The Checkers board stays the same size when its window is enlarged

**Resolved in [M47a](../../milestones/47/47a.md).** See the [independent review](../../MILESTONE_REVIEW.md) for evidence.

## Reproduction

1. Launch Checkers at its default window size and select a movable piece.
2. Drag a window corner outward to increase both the width and height.
3. Compare the size of the squares before and after resizing.

**Reported result.** The window resizes while the board stays the same size,
leaving more unused space.

**Expected result.** The board grows and shrinks with the available play area
while keeping its squares square and its pieces and highlights aligned. Verify
that clicks still map to the displayed squares after enlarging and shrinking,
and that play resumes in the same position after resizing below the playable
minimum and back up.

## Source inspection

The grid already derives tile size from the client dimensions, with a cap of
48 pixels per tile. The default 480 × 462 client area already reaches that cap,
so enlarging the window from its default size leaves the board at 384 × 384
pixels.
[Grid sizing](../../payloads/board_games/layout.rs#L28) ·
[Checkers default window size](../../payloads/board_games.rs#L596)
