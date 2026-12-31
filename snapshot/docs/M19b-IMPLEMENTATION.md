# M19b Graphical Terminal

For current ANSI presentation and foreground recovery, see [M19c](M19c-IMPLEMENTATION.md).

The desktop shell registers Terminal alongside the demonstration apps. Each
Menu activation starts a fresh /bin/terminal with a LOOKUP-only session
directory grant. The process opens a managed window through the existing
desktop client transport, then launches /bin/shell on a fresh foreground
console lease. The shell receives the standard input and output startup
roles. Its existing process spawn, wait, history, environment and editor code
also operates in a Terminal window. The initial PATH is /bin, as in init's
text-shell launch. Each window and its children share the ordinary filesystem
namespace and use their own standard endpoints and process state.

## Input and foreground ownership

The compositor routes key codes, repeats and focus/reset boundaries to the
client using the managed window protocol. The client forwards keys only
while focused. On reset it releases the virtual held keys through ordinary
input reports. This keeps an unfinished line intact across routine focus
changes. Existing compositor rules suppress physical keys that straddle the
boundary. Since M30a, the compositor supplies graphical repeats from the
original press after 400 ms and at 35 ms intervals. Raw hardware repeats are
ignored on this route. Release, focus transfer, menu transitions and input
recovery clear the pending key. Enter, modifier keys and Ctrl, Alt or Meta
chords do not repeat. The virtual keyboard has a private source and seat, with no
device registration or physical input or LED authority. The application
holds the only host control handle. The kernel routes its virtual reports
through the existing seat queue and enforces M15e foreground ownership.
The returning shell performs the same resynchronization as on the
framebuffer. A saturated input queue uses the existing explicit loss and
SYNC behavior.

The hosted console keeps M15e's spawn-time transfer and recovery. A program
in the foreground can make a nested foreground launch. Hosted sessions
support neither device attachment nor detached offer/accept transfers.
Choosing another window changes routing in the compositor without revoking
the first window's child or waking its empty read. Querying another process
or session by a numeric ID grants no rights.

## Output, geometry and presentation

Calls 0 and 30 enqueue ordinary console bytes into the per-session FIFO.
Native clear/home enqueues an ordered control record. Writes park when all
16 records are occupied. The queue funds one 4 KiB data page plus metadata
and bounds outstanding output to sixteen 256-byte writes. Drain validates
its resident destination before reserving the head. It copies outside the
condition lock and commits consumption under the condition lock. Cancellation
or closure after a tentative copy leaves the record unconsumed. Draining
wakes writers. All waits and synchronization are local to the session or the
existing seat and process objects. Empty writer waits and user copies do
not retain the session lock.

The application drains bounded batches. A dedicated continuation waits for
console output readiness and sends a local notification on the application's
existing desktop reply queue. The renderer acknowledges each notification after
draining and the worker checks readiness again. At most one wake is outstanding.
Window events and console output can both wake the renderer. The compositor
heartbeat continues to support keepalive and session-exit detection. Closing the
host wakes a parked output waiter. The application wakes the acknowledgment
wait and joins the worker before releasing its handles.

The renderer compares the new pixels with its last committed surface and
uploads the bounding rectangle of the changes. First frame and resize use the
full-frame transaction. If memory cannot fund the comparison buffer the
application uses full-frame presentation. The compositor retains the existing
immutable-image publication and memory accounting.
[Rectangle upload protocol](M18a-IMPLEMENTATION.md#rectangle-uploads-for-managed-clients)

The shell gets usable rows and columns from the attached endpoint. Terminal funds a replacement frame and
grid before updating the geometry and switching local storage. On allocation
pressure it retains the old state and retries. A tiny viewport still reports
positive dimensions and clips its cells. Each dimension is queried separately.

The 16 ppem JetBrains Mono NL Regular face is opened through the VFS using
M19a's text library on a 128 KiB userspace thread. Terminal derives width
from the rounded fixed advance and the baseline and cell height from rounded
ascent/descent. On the bundled font the cells are 10 by 22 pixels. Each
glyph is clipped to its cell and the image boundary. An underline shows the
focused cursor, including the last cell during pending wrap. The grid
supports printable ASCII, tabs to the next eight-column stop, LF, CR,
destructive Backspace and native clear/home. Other high bytes use the
missing-character glyph. Soft wraps reflow into the new width. The viewport
retains the newest rows that fit and scrolls by advancing its row ring.
There is no scrollback in M19b. The existing bounded parser filters escape
sequences while printing their ordinary text actions. LF and clear recover
plain output from an incomplete sequence. ANSI styling, positioning,
visibility and erase sequences are scheduled for M19c. The feature query
lets man use plain output on this backend while retaining framebuffer paging.

## Teardown

The Terminal accepts Close and tears down its hosted console. A completed
shell also closes its window. Loss of the compositor connection ends the
session with the application. Closing the control handle, explicit close
or owner death closes output and terminates the session's foreground-spawned
processes, including a child that released its input lease and continued
running. Backing for the membership link is funded before process admission.
The session lock serializes publication with close and with unlink during
foreground process I/O recovery. Close detaches the list before terminating
its members. Process execution is independent after ordinary spawns without
a foreground lease. No process, lease or window population cap was added
to the kernel. Existing compositor reservations and actual backing memory
still constrain the number of simultaneous windows.

Calls 0, 29, 30, 37, 38, 44 and 45 retain their register and descriptor layouts.
The two native libraries expose the added operations and feature bit.
[Syscall reference](SYSCALLS.md#m19b-hosted-consoles)
