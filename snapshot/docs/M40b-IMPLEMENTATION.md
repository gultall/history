# M40b desktop status and session controls

The desktop shell draws the clock and app-owned tray icons at the right edge
of the taskbar. An application can register an icon without opening a window.
Left click invokes its primary action. Right click opens the application's
menu. Use the pointer or the arrow keys and Enter to choose an enabled item.
Escape or an outside press dismisses it. When the taskbar fills, the visible
icons use up to half the space between Menu and the clock. Scroll over the
icons to reach the others. Task buttons and Quick Launch retain the rest of
the available space. The clock follows the [system time policy](TIME-POLICY.md).

## Clock settings and system time

The clock opens a shell-owned calendar and analog clock. The flyout and the
settings window share embedded clock-face artwork and overlay live hands.
The arrows browse months without applying any system change. The settings
link opens a normal managed window. Taskbar Clock saves one `taskbarClock`
object in `$HOME/etc/clock.jsonc` with boolean fields `showDate`,
`showWeekday`, `showTime`, `showSeconds` and `use24Hour`. Apply updates the
active tab. The date appears above the time when both are visible. At least
one is visible. Weekday abbreviations are enabled by default and appear only
when the date is visible. Seconds are effective when time is visible. The
shell's existing settings worker notices replacement of the preference file
and repaints. Each account has its own file. In M43a, **Use inherited**
stages a restore that takes effect on Apply or OK. Saving edits or restoring
inheritance preserves other keys in the personal preferences file.

The embedded `clock-face.rgba` is a 112 × 112 straight-alpha raster derived
from the built-in image generator. Both surfaces composite it locally. It
requires no image decoder or file reads while painting.

Enter civil date and 24-hour time in Date & Time. The editor verifies both
Denver UTC offsets by round-tripping through the same recurrence used by
`now`. A DST gap has no candidate. A repeated time offers the standard and
daylight offsets for explicit selection. Invalid, skipped and out-of-range
input leaves the RTC untouched. The prevailing timezone is informational
until M43.

The window sends operation 22 to init's authenticated account-management
endpoint using the existing 292-byte credential packet. The name field
contains eight little-endian UTC epoch bytes. The current-password field
contains the fresh password and the new-password field is empty. The app
and service scrub the secret buffers. Init checks the direct installed owner
against the protected account store, verifies the current password and
rechecks liveness. The privileged kernel operation revalidates the installed
session and sender before touching the RTC. Requests admitted before logout
may complete. A lost reply is reported as an unknown result in the editor.

The kernel bounds and serializes CMOS I/O, preserves firmware's data and
hour modes, and verifies all written fields before publishing the new UTC
anchor. Readers see a coherent UTC and monotonic anchor through a short
lock. Crash timestamp pairing uses the same sampling boundary. The update
does not change monotonic time or timers. If verification fails, the kernel
attempts to restore the old RTC fields. The running anchor remains in force
on failure. It reports uncertain persistence if it cannot verify the
rollback or restore the RTC's mode. An unavailable/unsupported RTC returns
a visible error. [Login operation](SYSCALLS.md#call-53-local-login-control)

Date and Time Settings opts into initial placement entirely inside the
work area with desktop CONNECT option 128 (`CONNECTION_FIT_INITIAL_WINDOW`).
This option requires `CONNECTION_SERIAL`. Later moves and resizing use
normal compositor behavior.

Menu Lock uses [M34d session locking](M34d-IMPLEMENTATION.md). A locked
session retains its tray connections. Logout retires the compositor, shell,
clients and session directory. Shutdown and Restart use the existing
[authenticated power policy](M26-IMPLEMENTATION.md).

## Public tray protocol

Open `gultall.tray` with SEND in the active session's IPC directory. The
directory comes from an existing startup LOOKUP grant or login operation 7.
Each connection publishes one icon. Processes needing multiple icons open
independent connections. An application can use
[the Rust tray client](../payloads/tray_wire.rs) or the ordinary message
syscalls. The wire header is the existing desktop v1 format of four
little-endian u64 words `{version, operation, a, b}`. Message bodies contain
only data. Endpoint rights travel through IPC attachments.

Send CONNECT (1, a=b=0) with one SEND attachment for a reply endpoint made
with `ENDPOINT_LOCAL_RECEIVE`. It must hold at least a 32-byte packet
and support one attachment. The kernel validates that the caller owns its
receive right. The compositor replies with REPLY (6, a=signed status,
b=CONNECT), carrying SEND and SHUTDOWN on the private request endpoint on
success. Use independent reply queues for independent connections.

| Request or event | a and b | Body and behavior |
| --- | --- | --- |
| PUT (34), client to server | Both zero | Replace the entire icon and menu atomically. The first success creates the registration. |
| REMOVE (35), client to server | Both zero | Empty. Remove the icon and menu. Repeating succeeds. The connection remains usable. |
| HEARTBEAT (7), both directions | Both zero | Empty. The server expires a connection after five seconds without client traffic. Send client heartbeats while idle and drain server heartbeats while awaiting replies. |
| INVOKE (36), server to client | a is the action ID, b is zero | Empty. ID zero means primary activation. A positive ID references one enabled item in the menu revision clicked by the user. |
| REPLY (6), server to client | a is signed errno or zero, b is PUT or REMOVE | Empty. Invocation and heartbeat records can interleave. Finish one mutation before submitting another if reply correlation matters. |

PUT starts with 256 straight-alpha ARGB u32 pixels in row-major order for a
16 × 16 icon. Zero alpha leaves the shell background visible. The remainder
is zero to twelve menu rows. Each row consists of a nonzero, unique u64
action ID, one byte enabled flag (0 or 1), one byte UTF-8 label length
(1–36), six zero padding bytes, and the label. The shell validates labels
with its window-title text rules. Supply a single-level menu, and keep each
action ID's meaning stable while earlier events may be in flight. An update
or removal dismisses the old open menu. Invalid records return EINVAL.
Allocation failure returns ENOMEM and leaves the previous icon and menu
published. An ordinary client can explicitly close the request endpoint.

## Ownership and concurrency

The compositor keeps registration state in the authenticated session's
connection slots. It assigns nonreused IDs and revisions and publishes changes
under the scene mutex. It decodes and funds replacement state before taking
the mutex, and releases retired allocation backing afterwards. The shell
paints a copied snapshot and uses the exact ID, revision and current input epoch
for each invocation. The compositor verifies all three and the enabled action
before enqueueing. This prevents a click on a replaced menu or reused slot from
reaching a different registration. A click admitted before a mutation can
still be in flight. Each connection has one pending invocation while its IPC
reply queue is full. The existing nonblocking event worker handles delivery,
and a second click reports the application busy while that slot is occupied.

The reply queue's only receive right stays in the creating process. Its last
receive closure makes sends fail with EPIPE. The compositor's maintenance
heartbeat detects closure, shuts down the private request queue, and retires
the icon. Send capabilities held elsewhere cannot keep the registration alive.
The desktop shell never receives app handles. Replacing the shell reads a new
snapshot of the registrations still alive in the compositor. No allocations,
IPC waits or transfers occur under the compositor scene mutex during action
delivery. The menu and icon budgets bound a single packet by explicit UI
limits. The number of connections follows fallible memory funding.
[Endpoint policies](SYSCALLS.md#calls-2426-message-handle-attachments-version-1)

## Installed qualification

Build the opt-in native tray fixture and use an enrolled two-account disk.
The fixture connects through the production rendezvous. It uses no private
shell grants. Use the ordinary production image for the clock and power run
and the boot-time comparison.

```sh
GULTALL_M40B_TRAY_TESTS=1 python3 tools/gultall.py build --system \
    --system-image build/gultall-m40b-tray-probe.img
just qualify-m40b-tray build/gultall-m40b-tray-probe.img ENROLLED OUTPUT --accel kvm
just qualify-m40b-status build/gultall-system.img ENROLLED STATUS_OUTPUT --accel kvm
just qualify-m40b-clock-settings build/gultall-system.img ENROLLED CLOCK_OUTPUT --accel kvm
```
