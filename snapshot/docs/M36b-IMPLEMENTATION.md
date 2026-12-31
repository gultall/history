# M36b application menus and graphical games

Pine Pairs, Summit Stacks and Scopa are separate native executables and launcher
registrations with separate 24×24 icons. Applications use the managed window and
surface interfaces, the ordinary signed-in user's VFS access, and the existing
text library. Deal, selection, score and menu state belong to each window.
The desktop shell discovers their registrations alongside the existing programs.
Their embedded manuals describe the same controls as the shipped commands.

## Application menus

The shared menu component in [app_menu.rs](../payloads/app_menu.rs) handles
keyboard mnemonics, selection, shortcuts, pointer hit testing and painting.
Each application provides nonempty static menu entries and binds actions to
its own command handlers. The menu occupies the top of the normal client
surface. Each client draws the menu after its document or board.
If the dropdown cannot fit below the bar, it shows as many complete rows as
fit and supplies clickable up and down arrows. The wheel also scrolls the
open menu. At minimum client height, the dropdown can cover the bar to make
room for a row. Keyboard navigation brings its selection into view. Painting
and hit testing use the same row viewport, and a resize consumes any pending
menu click without applying it to the relocated rows.

The compositor owns focus and the outside-click gesture. A managed peer can
send `WINDOW_MENU_STATE` (19) with `a` 0 or 1, `b` 0 and no body. The peer
worker applies the request under the scene mutex only while its window is
active and shell or switcher capture is idle. Incorrect fields, unmanaged
peers or requests during a staged surface update return EINVAL. A focus
change or input reset expires the active capture. An outside press clears it
and sends `WINDOW_MENU_DISMISS` (20) with both fields zero to that peer's
ordered event mailbox. The compositor consumes its button sequence. Clicks
inside the surface are handled by the shared component. Focus resets also
dismiss client menus and clear held shortcut state. Shell and Security
capture and the Alt+Tab switcher retain their existing priority.

App → Exit uses the same handler as the title-bar Close request in Editor,
Terminal, Find and the games. Alt+F4 requests that same ordered Close from the
compositor. Launch and sign-in dialogs retain their dedicated controls, and the
instrumented surface demos retain their sample-specific clients.

Editor adds New, Open, Save and Save As. New, Open and Close preserve a modified
buffer until the user confirms discard. Editor's **App → Settings** dialog
accepts an explicit tab width from 1 to 32. **Use inherited** loads the
inherited value, and **OK** saves the change. Both
graphical and command-line updates use the existing personal settings writer.
The setting affects rendering and caret geometry. The stored document keeps
its literal tabs. Terminal's Clear Screen resets the visible grid and cursor
while keeping scrollback and the live session, stream parser, shell and
foreground job. Find's normal controls retain their document-relative
coordinates below the shared bar.

## The three games

- Pine Pairs starts with a 44-card tableau tapering to two top cards. A pair
  disappears only when both cards are exposed and have the same rank. The
  generator supplies a valid removal order for every deal. A different
  removal order can leave the player stuck. Completed deals rank by fewest
  pair attempts.
- Summit Stacks starts with eight tableau columns and four holding cells.
  Any ace can start an empty foundation, which then builds upward in that
  suit. Click a tableau card to select it and the ordered run below it. A
  column-to-column run can contain up to (free cells + 1) × 2 to the power
  of the number of empty staging columns. An empty destination is excluded
  from the staging columns. Cells and foundations take one card per move.
  Completed deals rank by fewest moves.
- Scopa plays a scored deal of 36 turns with three cards to each player at a
  time and four initial face-up cards. A click plays the chosen card.
  An exact rank takes priority over sums and resolves multiple exact matches
  in suit order, starting with denari. A single legal sum captures
  automatically. Multiple sums open a separate managed window with every
  legal combination, paginated. Cancelling leaves the board intact.
  Both hands animate card placement and collection using monotonic time.
  Scopa eases motion, staggers capture cards, and uploads only the changed
  rectangle when it can retain the last committed frame. Its board opts
  into 64 KiB IPC packets, single-request patches, and acknowledged
  upload bursts. Wider changes and a missing comparison buffer use a
  full upload. A valid sweep
  animates a broom across the felt. Final-play table clears
  earn no sweep point and the last capturer collects remaining cards.
  The computer evaluates legal plays using visible captures, the settebello,
  denari and the risk of leaving an immediate sweep. Public-domain Neapolitan
  faces show traditional pips and full-figure courts. The felt table centers
  both hands and the playable cards, with stock and capture piles at the sides.
  The stock indicator shows a single card back while cards remain.
  [Scopa layout reference](https://www.solitalian.it/scopa)
  [Base rules](https://www.sisal.it/content/dam/new-dam/italy/canali/sisal-it/doc-pdf/giochi-di-carte/regolamenti-giochi/scopa.pdf) ·
  [Napola rules](https://www.digitalmoka.com/game/regole-della-scopa) ·
  [Neapolitan deck suits](https://shop.dalnegro.com/prodotto/carte-napoletane-ntp-pvc/)

The two solitaire games load the same CC0 French-suited deck. The system
installs both decks in `/usr/share/cards/`. Each window reads one bounded
asset on startup. If that read fails or the size is invalid, the application
logs the asset error and exits. [Artwork credits and format](../vendor/playing-cards/README.md)

Restart reconstructs the starting layout and the initial player from the
current deal seed. Scopa's score window shows points for cards, denari,
settebello, primiera, napola and scope, with prior and current match totals.
Napola counts contiguous denari from the ace if at least the first three
are captured. Continue carries that total into the next deal and alternates
the starting player. A match ends after a deal when one player has at least
11 points and leads. Ties at or above 11 continue. New Deal starts a fresh
match. Restart This Deal retains points from earlier deals.

Scopa opens its auxiliary window as an owned modal over a second managed
connection. The compositor places and stacks it with the board, blocks
board input and restores group focus after dismissal. The board and
dialog share one task entry.
[Owned window protocol](M18a-IMPLEMENTATION.md#owned-modal-windows)

The board negotiates bulk uploads through the common desktop client.
The dialog uses the ordinary managed connection.
[Bulk upload protocol](M18a-IMPLEMENTATION.md#managed-bulk-uploads)

The game continuation serializes requests on both connections. While the dialog owns input, it services the parent with a
periodic acknowledged request and honours parent Close. The score window
can be reopened from the finished board. An allocation or connection
failure cancels the selection and leaves the board available when the
parent connection is still live. Animation holds one candidate board
snapshot; if a turn is interrupted by closing the game, the pending
snapshot is discarded.
The game continues to track key transitions while an animation or dialog
blocks gameplay and menu commands, so released modifiers cannot affect the
next shortcut.

A completed deal adds at most one high-score record even when replayed.
The five best results are per-account, per-game individual deals. Old
records remain readable. Each record is one four-byte native VFS append.
Writers share no lock in userspace. Readers retain five entries and read a
snapshot of the file length, with any later append picked up on refresh.
A storage failure leaves play available and is shown in the scores view.

## Graphical lock keys and indicators

Init gives the trusted compositor and boot and unlock greeters explicit
CONSUME and OUTPUT rights on their respective revocable seat subscriptions.
The shell process and applications receive no physical output authority.
The ordinary text shell keeps the accepted M14 behavior. The compositor
aggregates fresh transitions across devices and submits changed indicator
masks outside its scene mutex. Focus and shell replacement retain the
graphical state. Seat resynchronization and transitions through sign-in or
unlock start a fresh off state. Driver errors preserve input.

A managed window opts in with CONNECT field b=1. Active WINDOW_RESET
messages carry the current mask in b and WINDOW_LOCK_STATE (21) carries a
changed mask in a with b=0. Unfocused resets and all resets on existing
connections keep b=0. The compositor orders state updates before subsequent
keys. Editor, Terminal and Find opt in. The shell receives the mask in bits
3–4 of the private KEY modifier word.

Terminal transports the state using console HOST_SET_LOCKS, which tags
future virtual reports for the active reader without synthesizing keystrokes.
The shell and C console input helper consume the metadata after startup,
focus and resynchronization. The existing raw/seat descriptor layouts and
physical lock policy remain unchanged. The syscall addition and virtual
input flags are documented in the living reference and both wrapper
libraries. [Syscalls](SYSCALLS.md#call-45-console-session-operations)

## Qualification

Run `just fmt`, `just lint`, `just test-card-games`, `just test-window-policy`,
`just test-editor-buffer` and `just test-terminal-grid`. Build the production
image and supply an enrolled native-ACL fixture to the installed guest driver.

```sh
just qualify-m36b SYSTEM_IMAGE ENROLLED_DISK OUTPUT_DIRECTORY --accel kvm
just qualify-m36b SYSTEM_IMAGE ENROLLED_DISK WINDOWS_OUTPUT --accel kvm --windows-only
```

For the PS/2 command path, build a diagnostic image with
`GULTALL_LED_TESTS=1 GULTALL_M19B_TESTS=1`. The production image uses
the same command path and omits the ACK trace.

```sh
just qualify-m36b-locks DIAGNOSTIC_IMAGE ENROLLED_DISK GRAPHICS_OUTPUT --accel kvm --led-trace --host-probe build/terminal_probe.elf
just qualify-m36b-locks DIAGNOSTIC_IMAGE ENROLLED_DISK TEXT_OUTPUT --accel kvm --text
```

The [KEYBOARD-001 acceptance gate](../qualification/debt/KEYBOARD-001.md)
also requires observation on the designated ThinkPad.
