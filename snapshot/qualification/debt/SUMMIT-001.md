# SUMMIT-001 — Add double-click moves and automatic finish to Summit Stacks

**Resolved in [M47a](../../milestones/47/47a.md).** See the [independent review](../../MILESTONE_REVIEW.md) for evidence.

Summit Stacks is Gultall's FreeCell game. Players currently select a card
and its destination separately, including for the final moves of a deal.
[Card input](../../payloads/card_games.rs#L413) ·
[Move and win rules](../../payloads/card_games/summit.rs#L91)

## Closure criteria

- Double-click an exposed tableau card or a card in a holding cell to move it
  to a legal foundation. If no foundation can accept an exposed tableau card,
  move it to an empty holding cell. If neither move is available, leave the
  board and move count unchanged. Verify that a double-click moves at most one
  card and that ordinary selection and manual moves still work.
- When the game verifies a legal sequence that sends every remaining card to
  its foundation from the current position, perform that sequence automatically
  and show the normal win result without further input.
  Verify a finish that uses cards from both the tableau and holding cells, and
  a position with some legal foundation moves that still requires player input
  to finish.
