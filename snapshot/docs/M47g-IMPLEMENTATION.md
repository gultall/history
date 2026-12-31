# M47g · Window actions on the taskbar

A right click on a window button opens the shell's regular window menu.
Optional application commands come first. One rule separates those commands
from Restore, Minimize, Maximize and Close. An empty list leaves the original
menu unchanged. Keyboard traversal includes application rows.

Editor uses its New Tab handler for **New Document**. It withdraws the
command while an owned dialog is open and republishes it when the dialog
returns. It also ignores invocations during dialog setup so a pending Save
keeps its original document. Terminal uses the same
New Window and New Tab handlers as its own menu, including the current tab's
working-directory preference. File Manager launches a separate process with
the user's home path or the existing `--trash` argument. A task action does
not activate or restore the source window. Newly launched windows follow the
ordinary placement and activation policy.

## Application interface

Use [Client::set_task_actions](../payloads/desktop_client.rs) after opening
a top-level window. Pass an empty slice to clear it. Pick one or two common,
non-destructive commands that are useful from outside the application.
Avoid recent files, menus, checkboxes and duplicates of window controls.
The wire represents only labels and IDs. Applications own the command
semantics and must follow these guidelines.

| Public desktop v1 message | a | b | Body |
| --- | --- | --- | --- |
| WINDOW_SET_ACTIONS (52) | Strictly increasing nonzero revision | 0 | Zero to three consecutive rows |
| WINDOW_INVOKE_ACTION (53) | Action ID | Revision | Empty |

Each row holds a nonzero little-endian u64 ID, a u8 byte count and 1–36 bytes
of printable UTF-8 under the window title rules. No padding. IDs must be
unique. Labels must be trimmed, unique and distinct from the standard
commands, ignoring ASCII case. Publish only between image updates. The
ordinary REPLY acknowledges an atomic replacement. EINVAL rejects a bad
list, stale revision or ineligible connection and leaves the last accepted
list in place. The connection identifies the target window. Neither a
window ID nor an endpoint may be supplied by the publishing client.

## Routing and lifetime

The compositor validates the bounded list outside the scene lock and
publishes a copy in the peer under that lock, advancing the window snapshot
revision. For a registered window a private TASK_ACTIONS (122) follows its
WINDOW record with the stable window ID, action revision and encoded rows.
Even clearing publishes a new revision. Shell restart rebuilds this state.
Replacement, removal or disconnect dismisses any open menu for the retired
identity. Painting, hit testing and selection use the same row geometry.

The private INVOKE_TASK_ACTION (123) carries window ID, action ID and two
little-endian u64s for the current input epoch and captured action revision.
The compositor checks all four values and session state under the scene lock.
A valid choice enters that window's ordered input mailbox. A full mailbox
returns EBUSY. Standard operations remain independent, including Close's
reserved delivery. Neither compositor nor shell waits for an application to
handle the action. The event worker performs IPC outside the lock. An event
already in flight retains its old revision. The shared client drops stale
events, and raw clients should check the revision before resolving the ID.
Registration storage is inline and retires with the peer.

## Reproduction

Use a fresh output directory per run. Each case boots a disposable disk
copy at 1024 × 768. The normal cases exercise all five actions and
Calculator. The opt-in probe uses the desktop client and also submits two
invalid requests directly to the compositor. It replaces a list while a
button is held, reuses an ID with a new meaning, clears the list and stops
reading input. The shell still minimizes the window and dismisses its menu on exit. No test client is added to the normal build.

```sh
just test-window-policy test-editor test-file-manager
just build-system
just qualify-m47g build/gultall-system.img build/g-terminal terminal
just qualify-m47g build/gultall-system.img build/g-editor editor
just qualify-m47g build/gultall-system.img build/g-files folders
GULTALL_M47G_ACTION_TESTS=1 just build-system
just qualify-m47g build/gultall-system.img build/g-probe probe
```
