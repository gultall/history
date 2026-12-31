# M34c Find files or folders

Open **Menu → Find → Files or Folders…**. **Start in** defaults to the
session home. A relative root uses the Find process's inherited working
directory. **Name pattern** matches the entire basename using the case-sensitive
M31b `find` byte glob. A blank pattern is equivalent to `*`. Press Enter in
either field or choose **Find** to start. The root itself can match. A trailing
slash requires a directory. The walk skips symbolic link targets and can
continue through accessible siblings after an error. Find shows the first
operation error alongside the count when the search is incomplete. Submitting
a search clears the previous results and selection. An empty start directory
or failure to start the worker reports an incomplete search with zero matches
and disables both result actions.

Each row shows the basename, absolute path and kind. Select a row to see its
basename, containing folder and kind below the table. Use the list scrollbar
or the wheel to browse results. Shift+wheel or Left/Right with the list focused
pans across long paths. Select-all, Home, End, Delete and cursor movement work
in the fields. **Stop** requests cancellation and preserves the matches already
found. Use **Alt+F4**, the title-bar **X**, or **Close** to dismiss Find,
including during a search.

Select a regular file to enable **Edit** and **Open Terminal Here**. Select a
directory to enable **Open Terminal Here**. Double-clicking invokes Edit for a
regular file or Open Terminal Here for a directory. A Terminal opened on a
regular file starts in its containing directory. Applications open the path
under the session's ordinary permissions when they launch, so a change to the
filesystem during or after the search can still cause an open to fail.

Starting in M39a, double-click uses the associated application for a regular file and opens a directory in File Manager. The result’s context menu offers Open With and retains the existing explicit actions. [M39a file Open policy](M39a-IMPLEMENTATION.md#file-open-action)

M40e routes the **Open** button through the same action as double-click.
Use **File Associations** to manage defaults and extension exceptions.
[File association design](M40e-DESIGN.md)

## Process and pathname contracts

The compositor queues the Find launch on its existing shell worker. Find is a
managed window in a separate signed-in process with session-directory lookup
rights. The dialog owns input, selection, rendering and the retained results.
The native worker uses the same matcher and depth-first walker as `find`, with
bounded cancel checkpoints between traversal steps. The walker borrows each
absolute pathname during its callback and closes all outstanding directory
handles on exit. Filesystem calls use the process's normal ACL context.

The worker publishes batches of owned, counted byte strings and type codes
through one release/acquire handoff slot. The main continuation drains a batch
at a time and owns the growing result buffers. The size of a batch bounds
handoff work. The total number of results is limited by available memory.
Allocation failures preserve the stored prefix and surface an incomplete
search. Stop drains published matches and the final batch. Closing shuts down
the compositor update endpoint, abandons any unpublished results and joins the
worker before freeing its shared state. An admitted filesystem call can finish
before cancellation takes effect.

Launching Terminal or Editor passes the selected bytes in an ordinary native
argument after `--` and transfers session-directory lookup rights. Terminal
sets its own working directory before creating the usual hosted shell. Editor
uses its normal Open path and displays an error if loading fails. The dialog
escapes control and invalid bytes for display while retaining the exact bytes
for actions. Find's fields and Editor's prompted and retained paths grow
fallibly without a fixed byte limit. Find limits horizontal panning to the
longest rendered result path, including escapes. Editor retains the counted
path after a successful open and uses those same bytes for Save. Its current
title-bar character set may substitute a glyph or clip the caption. A path
input allocation failure leaves the typed prefix and asks the user to edit
or cancel before submitting it.

The compositor protocol and kernel syscall ABI are unchanged. The
implementation uses existing documented calls for directory traversal,
thread ownership, spawning, working-directory changes and managed rendering.
The syscall reference and both wrapper libraries remain consistent.

## Qualification

```sh
just test-find-window
python3 tools/gultall.py build --system --system-image build/m34c.img
just qualify-m34c build/m34c.img PATH-TO-ENROLLED-DISK build/m34c-qualification --accel kvm
```

Use a disposable copy of an enrolled M33 Bitblast fixture with Alice. The
driver observes the version splash, exercises the dialog through graphical
input, checks the duplicate paths and action states in scanout, and verifies
the destinations produced by Terminal, Editor and the CLI search utilities.
It also submits an empty root after selecting a match, and pans, opens,
edits, saves and re-searches a pathname longer than 4 KiB.
