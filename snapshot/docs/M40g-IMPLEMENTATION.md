# M40g Checkers and Minesweeper

Checkers and Minesweeper are independent native programs with embedded
manuals, per-window icons and ordinary launcher registrations. The common
window code uses negotiated fitted surfaces, standard pointer events and the
shared M36b menu bar. **App → Exit** and the title-bar close request terminate
only that process. The compositor owns focus, window geometry and menu
capture. The game continuation owns all board, selection, timer, painting and
score state. The existing desktop-client watchdog handles transport expiry.
No kernel, syscall, descriptor or wrapper contract changes.

## Checkers

The board implements English draughts on the dark squares of an 8×8 board.
Men move and capture forward, kings may move and capture in either direction,
and reaching the far rank ends the turn and crowns the man. Captures take
precedence across the entire board. A further capture by the same piece is
mandatory. If there is a choice, the player may select any legal jump. A side
without a legal move loses. A third occurrence of the same position with the
same side to move, or 40 turns per side without a capture or any man
advancing, draws the match. Repetition tracking holds exact positions only
within the current reversible interval, with space derived from that draw rule.

The computer uses the same move generator. It prefers promotion, then a
capture of a king, then the center. It completes its mandatory jumps before
control returns to the player. High Scores presents the five leading
completed matches by outcome and then fewest turns. A turn may contain
several jumps.

## Minesweeper

Each difficulty uses its usual dimensions and mine count. The first reveal
places mines by shuffling all eligible squares with the shared game
pseudorandom generator. The selected cell and all its neighbors are reserved
as safe. Revealing an empty region uses an iterative work list with at most
one entry per tile. The largest available board determines both array bounds.

Right-click toggles a flag on an unrevealed tile. Left-click on a revealed
number chords when its adjacent flag count matches. An incorrectly flagged
chord may hit a mine. The timer measures elapsed monotonic seconds from the
first reveal and freezes on a win or loss. The counter subtracts flags from
the initial mine count and may be negative. A win reveals all safe squares
and flags the remaining mines. Best Times shows the fastest win at each
difficulty.

## Score storage

The signed-in user's native VFS authority opens the home directory score
paths. Checkers stores outcome and turn count in each four-byte record.
Minesweeper stores whole seconds in each record, with a file per difficulty.
Both games use the M36b append and streaming leaderboard code. They keep the
visible ranking bounded while retaining every completed match or timed win on
disk. One VFS append publishes a record, including when several game
instances share a home. A reader scans a captured file-length prefix. The
games refresh the ranking when the score view opens. Storage or score-queue
allocation failure leaves play available and appears in the score view.
Startup and surface allocation failures return through the existing desktop
client cleanup path.

## Playfield artwork and resizing

Both games embed authored straight-alpha RGBA8888 sprites from
`payloads/board_games/art/` (`payloads/board_games/sprites.rs`) and alpha-composite
them at the active tile size with fixed-point bilinear scaling:

- Checkers (`48×48` sprites): light and dark board squares (`checkers-light.rgba`,
  `checkers-dark.rgba`), ordinary and crowned pieces for both sides
  (`checkers-ivory.rgba`, `checkers-ivory-king.rgba`, `checkers-crimson.rgba`,
  `checkers-crimson-king.rgba`), selection frame (`checkers-selected.rgba`),
  and legal-destination target marker (`checkers-legal.rgba`).
- Minesweeper (`32×32` sprites): raised covered tile (`mines-covered.rgba`),
  recessed open tile (`mines-open.rgba`), detonated mine tile
  (`mines-detonated.rgba`), flag (`mines-flag.rgba`), wrong-flag marker
  (`mines-wrong-flag.rgba`), and naval mine (`mines-mine.rgba`). Numbered clues
  render over `mines-open.rgba` using `layout::mines_number_px`.

`payloads/board_games/layout.rs` enforces minimum playable tile sizes
(`CHECKERS_MIN_TILE = 16`, `MINES_MIN_TILE = 14`, corresponding to `444×302` px
minimum client size for Expert Minesweeper). Whenever the client window is
smaller than the active board's playable floor, both rendering and pointer hit
testing suspend the grid: the window displays a resize notice with the required
dimensions while preserving the active game state, timer, and menu commands
until the window is enlarged or a smaller difficulty is selected.

## Qualification

`just test-board-games` checks the rule engines, layout resize boundaries, and
embedded sprite blitting. `just qualify-m40g` drives the two installed
applications via QEMU input, verifying authored pieces and crowns for both sides
in Checkers, both sides of the Expert Minesweeper resize boundary, covered/open/flag/mine
states, exposed digits, and the recorded best time after a relaunch.
`just qualify-m36b … --summit-only` reads the starting Summit Stacks tableau
from scanout and uses its normal clicks to set up and visibly transfer a
two-card run. The search plans a short setup from the observed deal, including
the option to build the pair or move obstructing cards aside.
