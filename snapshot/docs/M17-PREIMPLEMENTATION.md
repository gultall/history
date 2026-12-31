# M17 architecture — Userspace compositor

The founder approved this design on 2026-11-17 after revisions addressing
findings #2–#6 and withdrew finding #1. The design builds on the accepted
M15e input-domain and M16 graphics contracts.

## Service and display ownership

Init starts a standalone compositor when it finds a supported graphical head.
The text-only boot keeps its console and shell. A graphical session uses the M16
virtio scanout and retains the VGA text and serial output paths for diagnostics.
The text shell is launched only while text routing is selected. A graphical
development client runs as a separate process using the normal native loader.

As with the init-supervised text shell, initial launch and replacement trust
the contents of the executable at the configured service path. M17 enforces
input and display isolation at the device and capability interfaces under that
assumption.

Restrict graphics opens to bootstrap init, retaining ordinary device enumeration
and metadata access. Init passes the compositor a restricted kind-6 graphics
open through the existing startup grant transaction and closes its own copy after
launch. Reject further startup delegation of that open and continue rejecting
filesystem objects in IPC transport. The compositor owns the presentation lease
on its open. Open, grant and lease admission occur before clients obtain the
compositor endpoint. The normal `pointerdemo` should become a compositor
client or be superseded by the new client and its manual. Direct display access
for transport qualification requires an explicit diagnostic profile.

For each launch, init funds a fresh one-slot start endpoint before deselecting
text. The child receives only RECEIVE on it and waits for START before using its
graphics or seat grants. Init retains the completion handle, acquires the domain
supervisor with call 45 operation 17, then sends START. If supervisor acquisition
or the send fails, init shuts down the empty start endpoint. The waiting child
gets EPIPE and exits. Init closes its start handle after either outcome. This
orders supervisor acquisition before activation using existing spawn and IPC.

After START, the compositor acquires graphics, synchronizes input, creates a
fresh bounded IPC rendezvous and publishes SEND through a session directory grant.
Publication is the readiness signal. Init removes any previous binding before
spawn, checks for the new name with nonblocking OPEN_UNLINK and zero object
rights, and retains the resulting exact-entry handle for cleanup. Until lookup
succeeds, init checks child completion and schedules its next lookup with a
finite process-wait deadline alongside its other jobs. Only then does init
launch ordinary graphical clients. Death racing a successful lookup follows
the same exit path as death during service. Clients receive LOOKUP only. Init
alone supervises replacement and unlinks the old publication before relaunch.
The compositor holds the only RECEIVE handle, so retained client SEND handles
refer to a closed endpoint once the previous compositor exits. Clients rediscover
the service on EPIPE. Replacement inherits neither surfaces nor the display lease.

## Surface ownership and rendering

Use opaque, tightly packed BGRX8888 surfaces and copy through byte IPC. The
compositor owns all retained and pending pixels independently of the client.
There are no shared mappings, mapping protection transitions or client writes
into a display buffer. The server validates a versioned IPC message header and
checked dimensions and offsets before allocating or changing state.

Each private connection owns one surface and may stage one complete replacement
image. BEGIN specifies positive dimensions within the current output geometry.
Check the product `width × height × 4` and fund the entire pending image before
accepting its first byte. DATA carries a nonempty chunk at the exact next byte
offset. COMMIT succeeds only after the declared byte count has arrived. An
unexpected BEGIN, gap, overlap, overrun, short COMMIT or ABORT discards the
pending update. The client can begin again on the same FIFO connection.
Disconnect discards pending work and removes that connection's surface.

COMMIT swaps the complete immutable image into the scene under the scene lock.
A success reply acknowledges that swap. The renderer pins the committed images
it selects under the same lock, then composes outside it. Replacing or removing
a surface releases the scene's reference. Old backing remains charged until the
last rendering reference drops. A rejected update cannot change the committed
surface, including during a redraw triggered by another client or the pointer.

### Service memory budget

Fund the rendezvous, input and rendering workspaces, output frame and cleanup
state before publishing readiness. Account separately for connection overhead
and image backing within a single service budget. Charge a connection before
creating its worker or private queue, including its stack, handles, queue slots
at their configured maxima, receive buffers and bookkeeping. Include the peak
cost of in-flight admission and send staging. Charge images at allocated size,
including page rounding and simultaneous pending, committed and renderer-pinned
versions. Serialize budget reservations across workers. Roll back failed
reservations and release charges as the corresponding resources retire.

Keep idle admission within its overhead allowance so established clients can
still update from the image allowance and the renderer can present. When a
reservation cannot fit, reject CONNECT or BEGIN before publishing a connection
or modifying the scene. A failed rejection reply uses the client's existing
timeout path. Cleanup must work at exhaustion. Document the byte allowances,
queue dimensions and peak-cost calculation against the supported QEMU RAM and
display profile. Measure headroom with two active clients and a frame in flight
before fixing those values.

### Connections

Connect by attaching a SEND-only reply endpoint whose RECEIVE stays with the
client. The compositor returns a SEND/SHUTDOWN capability for a private update
endpoint. The capability, held by the client, authorizes that connection's
surface updates. No update is authorized by an integer surface ID from a public
queue. A client can explicitly close the connection with shutdown. To detect an
aborted client with the existing IPC primitives, the compositor periodically
sends a liveness record on the reply endpoint. EPIPE retires that connection.
EAGAIN indicates pressure on the reply queue and may be retried. A bounded idle
interval covers an unresponsive peer that retains its reply endpoint. The
compositor closes every partially funded record, attachment and endpoint on
failed admission. The client follows the same cleanup rule. The rendezvous
stays independent of presentation and connection progress, so a silent client
cannot park the whole compositor. Serialize presentation in one userspace
renderer. Connection workers wait on their private queues and never hold a
surface lock across a blocking IPC or GPU operation.

Each CONNECT attempt uses a fresh reply endpoint. Before sending CONNECT, the
client funds and arms a watchdog with a finite absolute monotonic deadline and
retains SHUTDOWN on that endpoint. If preparation fails, it sends nothing. The
client serializes acceptance of the private update handle against expiry. Only
a valid reply accepted before the deadline establishes the connection. On expiry
the watchdog marks the attempt abandoned and shuts down its reply endpoint to
wake a blocked receive. Sender exit alone cannot wake that receive. Shutdown can
still deliver a previously queued reply, so the receiver closes every attachment
from an abandoned attempt, including a late update handle. Drain the shut-down
queue through EPIPE using the preallocated reply buffers, then close the endpoint.
The watchdog retains its handle until it finishes and acts only on that attempt.
If its timer wait fails, it abandons the attempt and wakes the receiver immediately.

Use the same deadline and wakeup rule for a required reply on an established
connection. Expiry retires the whole connection. Close its handles, rediscover
with nonblocking LOOKUP and bounded retry delays, then reconnect with a new
reply queue. A heartbeat does not extend the deadline for a required reply.
Document the timeout used by both the native client and its qualification.

M17 uses fixed placement and deterministic stacking. Client content belongs to
the client. The compositor combines opaque rectangles and draws a software
pointer into its private frame. Use a plain compositor background. Desktop
wallpaper, chrome, themes, window movement, focus and input delivery to clients
belong to their scheduled window-management and desktop milestones. The M17
surface protocol does not encode these policies.

### Display invalidation and loss

The renderer submits a complete resident output frame with the generation
returned by GRAPHICS_INFO and keeps its pixels stable through PRESENT. On stale
generation (EAGAIN), stop submitting the old frame and release its lease. Use
one finite monotonic recovery deadline across re-query, reacquisition and the
first successful full repaint. Sleep between attempts while geometry refreshes
or lease retirement returns EBUSY. Check the new BGRX geometry and byte count
and fund the replacement output frame within the service budget. Clip retained
surfaces and clamp the pointer to the new bounds. Recompose from committed
images, even when the refreshed geometry has the same dimensions. Existing
connections survive a successful refresh. The geometry check for new images
resumes when the new geometry is available.

On persistent disconnection, expired recovery deadline, insufficient frame
backing or terminal transport error (including EIO or ETIMEDOUT), the compositor
reports the failure and exits through init's supervised recovery path. The
driver owns DMA retirement and quarantine. A rejected surface update preserves
committed content. Once a frame is submitted, device failure or cancellation can
leave the physical image partially updated, as specified by the M16 graphics ABI.

## Input and replacement

Init deselects the text console with call 45 before starting the compositor.
Use existing spawn-v3 derivation from init's input manager with no manager
operation rights and a fresh rights-4 seat subscription. Init retains the
manager/root subscription and the derived-domain supervisor capability. The
compositor performs initial SYNC, handles overflow by resynchronizing, and uses
complete hardware reports for pointer rendering and local compositor actions.
During SYNC, held buttons supply observed state without injecting activation.
Clients get neither raw-input, seat, console-input nor display authority.

On compositor termination the existing leader lifetime and reaper revoke its
domain. On supervised replacement, explicitly retire the old domain and drain
admitted operations before activating the fresh subscription. Retire the old
discovery binding and let the old graphics lease quiesce before reacquisition.
A selected text console and active graphical input are mutually exclusive.
A graphical launch failure is recoverable by init. Before successful spawn,
close the attempt's private grants and proceed directly to text recovery. After
spawn, a child that cannot acquire the lease, SYNC or publish exits with failure.
Init observes completion before reusing the route, revokes through its retained
supervisor if acquired, and relies on leader-death revocation if acquisition
failed. Remove the exact publication even if the child exited before init saw
readiness, using OPEN_UNLINK after completion in that case. An absent name
finishes cleanup. Retry transient cleanup failures before relaunch.

On failed startup, init selects text with call 45 operation 22. On a failed
reset, report the error through diagnostics and use session recovery before
launching the shell. The shell receives foreground input only after successful
selection and performs fresh SYNC. After a ready compositor exits, init may
attempt one fresh graphical launch. Bound retries for a retiring lease by a
documented startup deadline, then take the same text fallback. An unresponsive
live compositor is outside automatic replacement in M17. Report a readiness
timeout, continue supervising its completion and keep both a second graphical
owner and text input inactive until retirement. Completion grants WAIT only.
Preserve independently authorized diagnostic input domains.

## Qualification

On one and four QEMU CPUs, verify the packaged version in the rendered splash.
Use the real compositor and two native clients to verify changing pixel content,
independent surfaces, peer exit/reconnect, malformed inputs, and memory rollback.
Inject actual keyboard/pointer activity and verify the compositor consumes it.
Verify ordinary processes are denied raw keyboard, pointer and graphics opens
and cannot mint or delegate a seat grant. Inspect device enumeration and exercise
ordinary file operations alongside the denials. Use explicit test diagnostics to
exercise retained handles and pauses at read, SYNC, LED and grant boundaries
across revocation. Restart the actual compositor and verify fresh input delivery,
old handles' denial, old endpoint closure, and the new surface/presentation path.
On both CPU counts, interrupt the real compositor after CONNECT is accepted
and before its reply. The original client must leave its reply wait by its
configured deadline (allowing scheduling latency), reconnect and display new
pixels. Race expiry with a queued success carrying an update handle and verify
abandoned attachments and worker resources are recovered. Repeat with admission
failing before a reply can be sent.

Inject failure before compositor spawn, during post-spawn supervisor acquisition,
and in child startup before publication. Verify init survives, returns text
input to a shell that accepts a command, and continues supervising other jobs.
Exit immediately after publication, including before init has opened the binding.
Verify the old name is retired and either a fresh compositor serves a client
frame or the recovered text shell accepts input. Hold a living child before
readiness past the startup deadline and verify diagnostics, continued supervision,
and exclusive routing through its eventual exit.

On one and four CPUs, pause client A midway through a visibly different image
while B updates and real pointer motion forces redraws. Compare A's unobscured
pixels with the old image during transfer and after a short COMMIT, a bad offset and an
injected BEGIN allocation failure. A valid retry must display the complete new
image. Hold a renderer reference across replacement and disconnect, then verify
its backing is reclaimed only after the renderer releases it.

Keep an established client updating while admitting idle connections with zero
surface bytes until the connection allowance is exhausted. Observe bounded
rejection, continued pixel changes and a working rendezvous. Close the idle
connections, drain workers and deferred cleanup, and compare charged bytes,
free frames and live slots against a quiescent baseline with the same active
client. Admit a fresh connection. Repeat with concurrent admissions and
injected partial funding failures to exercise reservation rollback.

Drive the M16 generation-invalidation and transport-timeout fixtures through
the real compositor with connected clients. During a transfer, invalidate the
lease and verify a full repaint at the reported dimensions and new generation,
including both client patterns and the pointer. A subsequent update from the
same connection must appear. For terminal timeout on a single offline adapter,
observe compositor exit, old endpoint closure and a command accepted by the
restored text shell. Check the driver's existing DMA quarantine diagnostic in
the failed-reset fixture.

Retain a text-only profile for keyboard, shell, pager and diagnostics regressions.
The designated physical graphics and built-in pointer work belongs to M20.

HANDLE-001 and ALLOC-002 are independently approved implementation prerequisites
with unchanged syscall layouts. Use focused existing IPC, attachment, process
and allocation qualification to verify their closure conditions. Extend or
replace the stale historical seat harness with equivalent production-path tests
for QUAL-001 and its existing replacement gate.
