# M18a window management and Menu launcher

Init starts the existing userspace compositor on a supported graphical head.
It retains ownership of seat and graphics authorization, readiness,
replacement and text fallback. The compositor process hosts two policy
modules. Window management owns z-order, focus, geometry, grabs and
decoration. The desktop shell owns the taskbar, Menu, the two-entry
application registry and launch state. They share the existing scene mutex.
The rendering module draws the shell and window chrome from a snapshot.
Applications supply client pixels, titles and their own input and Close
semantics. No kernel mechanism, syscall, capability rule or VM permission
transition changes.

## Launch and lifetime

The shell opens Menu by pointer or Ctrl+Escape. Starting with M21, it opens\nwithout an application selected. Arrow keys select an entry,
Enter launches it, and Escape or an outside click dismisses it. While Menu
is open it consumes keyboard and pointer input, including the dismissal
click. Teal Demo and Amber Demo each start a new native process with the
corresponding palette argument. Nothing launches automatically on a normal
graphical boot. Launcher failures during spawn or when all connection
reservations are in use appear in the taskbar. One launch preparation runs
at a time on a separate userspace continuation. It calls the existing
process-spawn interface with a trusted packaged path and a LOOKUP-only
session-directory grant. It releases the returned WAIT handle immediately.
The kernel owns process reclamation. Launch-in-progress admission and display
updates are independent.

A managed connection owns one window and one committed surface. A valid
title followed by the first full image commit creates the window. The
same process can use independent connections for additional windows. The
private update and reply endpoints define ownership. Neither a public
numeric ID nor a taskbar widget can operate another connection's window.
Clicking Close and releasing inside its button sends a request to the
client. It can keep the window, shut down the connection or exit. The demos
accept Close by shutting down their connection and exiting. Pressing Q
exits a focused demo directly, using normal kernel teardown. Death of the
last reply receiver or update shutdown removes the window, its focus and
grabs and all staging and committed images. The old image survives while a
renderer pin exists. A client that retains its endpoints without sending
requests is retired after the existing five-second idle interval.

On compositor replacement all old windows and input state are lost. A live
demo rediscovers and reconnects with fresh endpoints and a fresh initial
window. A demo gives up after five seconds without initial admission or ten
seconds without readmission after losing its connection. The recovery chord
Ctrl+Alt+Escape exits the compositor. Init can replace it once before
returning to the text shell. Ordinary clients still receive no seat or
display grant.

## Focus, geometry and input

Clicking a window raises it and focuses it. New windows normally take focus.
An open Menu or an existing grab retains input ownership. When the active
window goes away, the top surviving window takes focus. Clicking bare desktop
leaves focus where it was. Interior pointer events belong to the active
window. A press in its client area captures subsequent motion and button
transitions until the last delivered button is released, even over another
window or the taskbar. Title-bar and border drags capture the pointer for
the window manager. The Close button consumes both halves of its click.

Each border and corner resizes its corresponding edges. Moving the title
bar permits partial off-screen placement, with a reachable portion kept in
the work area. Resize changes the outer rectangle immediately and sends the
new client dimensions. The last complete image is clipped to the new area.
Newly uncovered client area uses the frame background until the application
commits an appropriately sized image. The demos redraw at the reported size.
No image scaling or partial image publication is required. The taskbar
clips windows at its top. Small modes clip chrome and preserve positive
content dimensions. The dark beveled frame, two-band title shading and
classic teal desktop use opaque pixels. Chrome uses the original Gultall
bitmap glyphs at 2× pending M19a's userspace TrueType renderer.

Input is delivered from complete, validated seat reports. Relative motion
updates the software pointer before button transitions in the same report.
Keyboard codes and the left, right and middle pointer buttons are aggregated
across sources. Wheels retain their horizontal or vertical axis. Key presses
are delivered only to the active client, except for shell shortcuts.
Focus changes, seat resynchronization and event overrun cancel held input
and grabs as applicable. Keys and buttons already held across an input
boundary do not synthesize presses. Releases or repeats with no delivered
press are suppressed. The first motion within an active interior reports
the pointer location. There is no hover or leave notification.

The renderer drains events with nonblocking sends outside the scene mutex.
Per-window storage is one 24-record input ring, with adjacent motion
coalescing, plus recovery reset, latest configure and one pending Close.
Normal focus and Menu transitions append a WINDOW_RESET boundary behind
earlier input for that connection. Close records its position in the
same order and coalesces repeated requests until delivery. Configure
continues to report the latest geometry independently of input order.
On input overrun or seat resynchronization the affected ring is cleared,
and a recovery reset precedes any pending Close and later input. A record
already admitted to IPC can precede that reset. The sampled mailbox
sequence prevents an old input acknowledgement from consuming a new record.
An in-flight Close acknowledgement still consumes the same pending request
across recovery. A slow client
does not block input, rendering or event sends to other windows. An already
accepted message stays queued under the prior IPC semantics. The existing
connection allowance funds one window per reservation. The roughly 8 KiB
of total mailbox state and one launcher continuation fit the fixed service
reserve. Existing charged image and connection allowances remain in force.

## Desktop IPC v1 managed extension

Use the existing little-endian four-u64 header and private IPC channels
described in [the M17 contract](M17-IMPLEMENTATION.md#surfaces-and-protocol).
Managed CONNECT uses `a=1, b=0` with the reply SEND attachment. The existing
`CONNECT a=0, b=0` still accepts an M17 fixed-placement surface. In normal
images the renderer places those surfaces behind managed windows and the
taskbar. They receive the M17 transaction replies and heartbeats.
Server window events have no attachments or body and can interleave with
transaction replies. An event or heartbeat never extends a required reply
deadline. Clients should consume them both while awaiting replies and while
idle. Update replies and events use the same reply FIFO. Clients can send
an occasional valid HEARTBEAT on the private update channel to stay connected
while static. A client heartbeat has no reply.

| Operation | Direction and fields |
| --- | --- |
| 9 WINDOW_OPEN | Client request. Required before BEGIN and accepted once per connection. The body carries the title and optional PNG as described below. Invalid, duplicate, or out-of-sequence requests return EINVAL. |
| 10 WINDOW_RESET | Server event. `a=1` for active input focus, `a=0` otherwise, and `b=0`. Discard held key, button and capture state in either case. |
| 11 WINDOW_CONFIGURE | Server event. `a=client width, b=client height` in pixels. Intermediate sizes may be coalesced. |
| 12 WINDOW_CLOSE | Server event. `a=b=0`. Application decides how to respond. |
| 13 WINDOW_KEY | Server event. `a=evdev code, b=0 release, 1 press, 2 repeat`. |
| 14 WINDOW_MOTION | Server event. `a=position, b=0`. |
| 15 WINDOW_BUTTON | Server event. `a=position`, low 32 bits of `b` are the evdev button code and high 32 bits are 0 release or 1 press. |
| 16 WINDOW_WHEEL | Server event. `a=position`, low 32 bits of `b` are the evdev wheel axis and high 32 bits are the signed delta. |
| 18 WINDOW_SET_TITLE | Client request. `a=b=0`, followed by the complete replacement title. See the decoration contract below. |
| 22 OWNED_CONNECT | Managed client request. `a=0`, `b` is a bitmask of `CONNECTION_LOCK_STATE (1)`, `OWNED_PLAIN_CHROME (4)`, `CONNECTION_SERIAL (8)`, and `OWNED_CLOSE_CHROME (32)`, with an empty body and one new child reply endpoint attachment with SEND. Send on the mapped owner’s updates queue. Receive the normal CONNECT reply on the child endpoint. |
| 52 WINDOW_SET_ACTIONS | A top-level client publishes a [taskbar action list](M47g-IMPLEMENTATION.md#application-interface) with increasing revision in `a` and `b=0`. Empty lists clear it. |
| 53 WINDOW_INVOKE_ACTION | Server event. `a` is the selected action ID, `b` the publication revision. Discard superseded revisions. |

Positions pack signed i32 client-relative x in the low 32 bits and y in
the high 32 bits. Capture permits coordinates outside the client rectangle.
BEGIN, DATA, COMMIT and ABORT keep the existing transactional validation
and memory charging. The last valid image remains in use after a failed
update. Use `just test-window-policy` for local geometry, grab and mailbox
invariants and `just qualify-m18a` for real QEMU input and display checks.

## Rectangle uploads for managed clients

Operation 17 BEGIN_PATCH starts a replacement image based on the last
committed surface. Argument a packs unsigned x in the low 32 bits and
unsigned y in the high 32 bits. Argument b packs width and height in the
same order. There is no request body. The frame must already exist and
the nonempty rectangle must fit inside it. Unmanaged clients and invalid
rectangles receive EINVAL. An unavailable display returns EAGAIN and a
failed allocation returns its ordinary error.

DATA offsets start at zero and count bytes in the dense row-major rectangle.
COMMIT requires all rectangle bytes. The worker copies the old immutable
image to private, charged backing and scatters the incoming rows into it.
COMMIT publishes the new complete image atomically. ABORT and malformed
updates preserve the previously published image. Renderer pins, image
commitment, and the existing whole-image BEGIN contract retain their
ownership and charging rules.


## Window decoration metadata

M34b preserves the original WINDOW_OPEN form with `a=b=0` and a title-only
body. To include an icon, set `a` to the title byte count and keep `b=0`.
Place the counted title first, then the PNG in the remaining bytes of the
packet. The entire request is at most 1024 bytes including the 32-byte header.
Titles contain 1–36 bytes of UTF-8 consisting of printable ASCII and the em
dash. The optional PNG is decoded with the launcher artwork's size bounds.
Missing artwork, a failed decode or exhausted icon memory uses generic artwork
without failing WINDOW_OPEN. Invalid title contents or a count outside the
body returns EINVAL. The worker copies the title and retains its own decoded
image. Clients may release the original packet after sending it.

WINDOW_SET_TITLE replaces that connection's title after WINDOW_OPEN, outside a
surface transaction. It succeeds before or after the first COMMIT and changes
the title in chrome, the taskbar and the switcher together. Calls on unmanaged
or unopened connections, nonzero arguments, invalid titles and calls during
a surface transaction return EINVAL. Neither operation has an attachment or
returns a handle. Both use the ordinary REPLY status. Window decoration is
client-supplied display data and is independent of the launcher's registration
or any application identity used for authorization.

## Owned modal windows

A managed client holding SEND on a mapped window's private updates
queue may create an owned modal connection with OWNED_CONNECT.
`OWNED_PLAIN_CHROME` gives the dialog a draggable title bar with no frame
buttons or pointer resize targets. The compositor still routes the usual
keyboard close request to the dialog. The default owned connection retains
the existing frame controls. `OWNED_CLOSE_CHROME` retains only Close and disables
frame resizing and maximize gestures. It is exclusive with plain chrome.
`CONNECTION_SERIAL` enables an initial
requested content size and serial-aware publication on the child, using
the same configure contract as a top-level managed window.
`CONNECTION_LOCK_STATE` delivers lock state to editable child controls.
The service's public listener accepts root CONNECT. A caller
selects the owner by possessing its updates capability. A managed
updates queue can carry one attachment. Other updates use byte
messages.

On success the child's reply endpoint receives REPLY for CONNECT and
the new updates capability with SEND and SHUTDOWN. The child opens and
paints through the ordinary operations. The child and owner have
separate queues and heartbeats. Serialize synchronous requests when
using the same desktop client watchdog. An unmapped or invalid owner
or a connection attempt during a pending upload returns EINVAL on the
child reply endpoint. Malformed commands without a valid child
endpoint receive an error on the owner endpoint where a reply is
possible. Admission and resource errors use the child endpoint.
If the owner disappears before the child's COMMIT, COMMIT returns
EPIPE while the child remains connected. Owner removal hides all
descendants immediately. Maintenance retires their connections and
releases compositor resources.

The scene mutex covers the immutable links to nonreused owner identities,
placement, stacking and focus. A dialog centers over its owner and fits
within the work area. The group raises together and its newest visible
window takes client input. Clicking a blocked window raises its modal
and consumes the click. The taskbar and switcher represent the root.
Minimizing hides the group and restoring activates its visible modal.
Closing the focused dialog restores focus within the group. Dismissing
a background dialog preserves the current focus. Other groups stay
interactive. The root's task Close remains a normal close request.

## Managed bulk uploads

A root managed client may set bit 1 (`CONNECTION_BULK = 2`) in
CONNECT's options word, independently of the lock-state option. A
successful reply grants the ordinary per-window updates capability.
Bulk admission funds four update slots of up to 65,536 bytes each and
one receive buffer. Failure to fund the connection returns ENOMEM
without granting an updates endpoint. The reusable client also funds
one upload buffer and can retry ordinary CONNECT after ENOMEM or
rejection of the option. Owned modal connections use ordinary packets.

Bulk connections accept these pixel operations.

| Operation | Request | Reply |
| --- | --- | --- |
| 23 PATCH_COMMIT | Same position and extent as BEGIN_PATCH, followed by the entire dense BGRX rectangle. Maximum pixel body is 65,504 bytes. | Success after atomic publication. |
| 24 DATA_ACK | Same offset and byte body as DATA. It belongs to an active BEGIN or BEGIN_PATCH transaction. | Success after staging the bytes. All earlier FIFO chunks have been consumed. |

DATA, DATA_ACK and PATCH_COMMIT can use the larger packet envelope.
All control requests and the existing reply format retain their
original bounds. The client sends up to four chunks per burst and
uses DATA_ACK for the last chunk of each burst, including a short
final burst. It waits for the reply before starting the next burst.
COMMIT still publishes a staged update and rejects incomplete uploads.
A fitting patch can use one PATCH_COMMIT request without a preceding
BEGIN_PATCH.

A bulk-only operation on an ordinary connection, malformed rectangle,
wrong byte count or out-of-order chunk returns EINVAL and discards any
pending upload. A patch may return EAGAIN while image admission is
paused, ENOMEM for image backing, or EPIPE when the window connection
is retiring. The last committed snapshot survives a failed update.
Window lifetime, input routing and snapshot ownership follow the
ordinary managed-client rules. Acknowledging a burst reports staging
progress. Only a successful COMMIT or PATCH_COMMIT publishes pixels.
