# M17 implementation — Userspace compositor

This document records the accepted M17 behavior. The [M18a managed extension](M18a-IMPLEMENTATION.md) supplies windows and launcher policy for the current desktop.

`/bin/compositor` and `/bin/surfacedemo` are freestanding Rust programs. Init
configures one compositor service and two client instances on the graphical
QEMU profile. The VGA console and serial remain available for diagnostics.
Without a graphical adapter, init starts the text shell.

## Activation, authority and recovery

Bootstrapped init discovers the first connected M16 graphics device through
the existing device directory and graphics INFO. It owns the sole privileged
graphics open path. A startup grant shares its exact open description through
call 38. Init closes its local copy after spawn. Delegation by the compositor
returns EACCES. Ordinary processes can enumerate the display and open it for
filesystem metadata using METADATA alone. Raw keyboard and pointer opens
still require a live diagnostic input authority. The graphics open policy
adds no syscall number or descriptor. See [the syscall contract](SYSCALLS.md#m17-graphics-open-and-startup-grants).

Init allocates a start endpoint and subscription before deselecting text.
Each child receives a fresh derived domain, a consumption-only seat, and
RECEIVE on the private start endpoint. It waits for START while init acquires
the domain supervisor. A failed acquisition or START send shuts down the empty
start endpoint. The compositor acquires graphics and paints the first frame,
synchronizes its seat, then publishes the client rendezvous. Init observes the
publication with a rightless OPEN_UNLINK handle. The pre-funded input and
rendezvous threads wait on a semaphore until publication succeeds. On failure
before readiness, the workers stay parked for process teardown. A five-second
readiness deadline leaves a living stalled child under supervision with text and client
activation suspended. No completion handle grants termination authority.

On completion the leader-death boundary removes authority. Init also revokes
through its retained supervisor and unlinks the exact publication. When no
readiness handle was seen, init checks for an abandoned publication after
completion. It retries cleanup before another launch. A ready compositor can
be replaced once per graphical session. Failed startup or a second exit
restores the text session and admits the shell only after selection and recovery.
The compositor consumes complete source reports. Relative motion is not
replayed after loss or SYNC. A held button or Escape in the observed snapshot
does not generate a new press. The current local compositor actions are pointer
motion, pointer color change, and Escape exit. Client event routing and focus
follow in M18a.

## Surfaces and protocol

The session directory name is `gultall.compositor`. The service exports SEND
and only init and the compositor hold publication rights in this path. Wire
headers are four little-endian u64 fields, `version=1, operation, a, b`.

| Operation | Fields and authority |
| --- | --- |
| 1 CONNECT | `a=b=0`, with one SEND attachment for the client reply endpoint |
| 2 BEGIN | `a=width, b=height` for one replacement image |
| 3 DATA | `a=next byte offset, b=0` with 1–992 bytes immediately after the header |
| 4 COMMIT | `a=b=0`, complete pending image required |
| 5 ABORT | `a=b=0`, releases pending backing |
| 6 REPLY | `a=signed status, b=request operation`; successful CONNECT also attaches SEND and SHUTDOWN on the private update endpoint |
| 7 HEARTBEAT | `a=b=0`; tests liveness without extending a required reply deadline |
| 8 START | `a=b=0`, on init's private launch endpoint only |

Each connection can publish one rectangular BGRX8888 surface. DATA is
pipelined; an invalid DATA discards the pending image and its COMMIT then
fails. BEGIN and COMMIT check dimension arithmetic, order, coverage and
lifetime. A valid COMMIT atomically replaces the scene image before replying.
If sending the reply fails, loss of the connection eventually clears its
surface. An invalid operation, short commit, malformed offset or failed
allocation leaves the existing scene image intact.

Each private connection owns its update queue and worker. The server closes
them after explicit shutdown, reply-peer disappearance or five seconds without
requests. The native client funds a watchdog before sending any CONNECT.
It serializes reply acceptance against a two-second monotonic deadline. On
expiry it closes the reply endpoint to wake a blocked receive, drains queued
attachments and schedules rediscovery. Each retry uses a fresh reply FIFO.
The same deadline protects established required replies. An old SEND grant
still names its original queue and cannot reach a replacement service.

Only the renderer writes the resident output buffer. It takes reference count
pins under the scene lock, releases that lock, then composites and presents
the full frame against its sampled generation. Workers can replace or discard
a surface while the renderer holds the previous image. Pending, committed and
render-pinned mappings stay charged until the last owner releases them.
Fixed tiles start at (24, 24) with 180-pixel horizontal and 140-pixel vertical
spacing. Composition clips each opaque surface, then draws a software pointer.
Application content and visual semantics belong to the clients. Decorated
windows, theme assets, alpha composition, scaling and desktop policy are
outside this milestone.

On generation loss the renderer suspends BEGIN admission, releases its old
lease and retries acquisition and full repaint with a single five-second
deadline. It clips the retained images and clamps the pointer to the new
output. The device worker retains responsibility for DMA fencing, reset and
quarantine. A terminal transport failure exits through init's supervised path.

## Budget and qualification

The fixed connection and aggregate surface allowances below describe the M17
profile. M26 replaces them in production with fallible allocations. The
opt-in budget fixtures retain the original limits for their recovery checks.
[M26 window admission](M26-IMPLEMENTATION.md#window-admission)

The fixed service allowance is 17 MiB, including a frame of at most 16 MiB,
64 KiB of seat inventory plus control workspaces, the eight-slot CONNECT FIFO,
and the renderer, input and listener continuations. The seat queue uses its
existing 64-record buffering policy. Surface mappings have a separate 16 MiB
allowance, with the header and payload charged by page-rounded mapped length.
Connection overhead has a 768 KiB allowance at 64 KiB per reservation. The
reservation covers the 8 KiB userspace worker stack, kernel stack, mappings and
table metadata, the four-slot 1,024-byte update FIFO, staging and handle
overheads. It implies twelve simultaneous connections on this profile.
The four-entry client reply queue and client-side staging are funded by the
client. One listener admits at a time and includes one additional received
request in its fixed workspace. Connection credit stays held until worker
completion and owned handles have been released. Image credit is independent,
so idle connections cannot consume it.

Run `just qualify-m17` for native QEMU checks and use `--case` and `--cpus` for
individual scenarios. The host drives real hardware inputs through QMP and
captures guest pixels. Opt-in fixture builds can pause native continuations,
measure allocations and inject faults. They retain production display and input
authority. A separate explicit M16 diagnostic build retains the earlier
direct-display test program for transport checks. Normal M17 images expose
neither diagnostic profile. Physical ThinkPad graphics and pointing device
qualification is scheduled for M20.
