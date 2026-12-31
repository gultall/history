# M19d responsive software composition and damage tracking

## Scheduling

The compositor's seat thread blocks on the existing seat subscription and
consumes complete reports with the existing overflow synchronization. It wakes
a separate event dispatcher after publishing changes to window mailboxes.
The dispatcher sends at most one reply queue's worth of events per visit to a
peer. A productive pass with pending events schedules another fair pass
after a one-millisecond yield. Zero-progress peers back off independently
at 1, 2, 4, 8, 16 and 32 ms and then await a fresh notification from input or
maintenance. A notification arriving while the dispatcher drains work
reactivates those peers. Dispatch
records the receiving peer's handle alongside the mailbox sequence, and only
acknowledges the matching peer and sequence after a successful send. Window
input, configure and close retain their existing ordering.

Binary semaphores coalesce notifications for event delivery, the renderer
and the launcher. Publishers mutate state under the scene mutex and signal
after releasing it. The sole renderer captures one snapshot and drains
the pending damage under that mutex. Any mutation during painting or
display submission belongs to a later snapshot and leaves a wake pending.
The event dispatcher and input thread continue while a frame is composing or
the display worker is waiting on the device. Per-peer workers retain the
existing bounded request and response FIFOs. Both the desktop and legacy
qualification renderer use a pre-funded stack for scene snapshots. Failure
to fund it follows init's startup failure path.

Independent maintenance wakes every 250 ms for heartbeat, peer retirement,
event retry and display probing. An idle renderer submits no pixels. The
virtio 2D backend exposes fenced transfer/flush completion. It supplies
backpressure and does not expose a vblank time. The first frame after a quiet
interval can begin immediately. Continuous frame starts are limited by a
16.667 ms monotonic fallback interval, and a slow submission naturally lowers
that rate without a frame backlog. Display acquisition and mode recovery keep
their existing bounded retries and transport error handling.

## Client commits and composition

Managed clients can use the shared desktop client's `patch` method on the
last committed image. It sends a nonempty in-bounds rectangle and dense
row-major BGRX data through the existing BEGIN_PATCH/DATA/COMMIT transaction.
A missing base image, malformed rectangle or incomplete data rejects the
transaction and leaves the last publication intact. First paint, new geometry
and large updates use the existing full-surface transaction. Legacy surface
clients can keep their original protocol. All clients continue to use copied
buffers.

Terminal keeps a private raster image and caches the cell style, byte and
cursor coverage last painted at each location. It rerasterizes changed cells,
including the old and new cursor cells, and uploads their bounding rectangle.
Scrolling, erasure, reflow and ANSI updates use the same path. Dirty pixels
remain pending after a failed upload. A cache allocation failure uses full
rasterization and upload. Teal and Amber Demo reuse the same patch method
for marker and animation-stripe changes with an unchanged palette. Each animated
connection owns a monotonic deadline worker. It wakes the existing event
queue after 90 ms and waits for an acknowledgment before starting the next
interval. A single tick can be pending across the queue and renderer state.
A due tick may give one render turn to a simultaneous marker change, then
advances the animation even if input continues. Palette or geometry changes
use full updates. Teardown stops and joins the deadline worker before releasing
the reply endpoint and its acknowledgment semaphore.

Terminal and Demo check local readiness and view changes after each
transaction. A notification already consumed while waiting for a reply
can therefore initiate another render pass without a further queue wake.

A patch still clones the prior complete server image before applying its
rows. The pending image is private to one connection worker. COMMIT swaps
the immutable image and records its damage together under the scene mutex.
The renderer pins immutable image references only while consuming a snapshot
and releases them before presentation. Failed allocation or validation leaves
the previous image intact. Image staging, pending and pinned images share
the M17 byte budget, which M26 replaces with fallible memory allocation.
Repeated commits to a slot coalesce into one local
bounding rectangle until the renderer takes it.

From the retained scene, each frame damages the previous and new cursor
bounds, changed window bounds and the affected shell chrome. Comparisons cover
geometry, visibility, stacking, title state and focus. Client rectangles
translate through current window content coordinates and clip to the viewport
and work area. Removing old bounds exposes content from the current scene.
The software painter rebuilds each output rectangle in normal layer order
and clips every write, including glyph blends and the pointer.

Up to eight disjoint output rectangles are retained per frame. Overlaps
merge and excessive fragmentation or at least two-thirds screen coverage
uses one full repaint. These work bounds reflect the cost of one fenced
transfer and flush per rectangle. First paint and mode invalidation also use
full repaint. A geometry failure during a group of submissions reacquires
the lease and paints the current scene in full. A transport failure follows
the existing compositor supervisor recovery. Presentation can be visible
rectangle by rectangle. Client image publication is atomic within the compositor.

## Display contract

GRAPHICS_PRESENT_REGION adds a rectangle to the copied graphics lease ABI.
The renderer supplies a stable full-stride source. Admission still validates
generation and ownership, and the kernel completes the selected user copy
before the device worker can see it. A partial or failed copy cannot update
the device. The worker copies those spans to its private DMA backing and uses
the same rectangle for virtio transfer and flush. Each rectangle uses the
existing command deadlines and fence checks. Full PRESENT remains available
through its existing descriptor. The same compositor damage calculation and
retained image can feed a future UEFI framebuffer backend at M20.
[Graphics ABI](SYSCALLS.md#graphics-device-ioctls-m16) · [Virtio 1.2 GPU specification](https://docs.oasis-open.org/virtio/virtio/v1.2/virtio-v1.2.html)

## Qualification

Build with `GULTALL_M19D_VERIFY_DAMAGE=1` to compare the entire retained output
against a fresh full repaint from the exact same pinned snapshot. This check
uses a second private frame and also checks snapshots yielding empty damage.
Build with `GULTALL_M19D_TRACE=1` for diagnostic stage timings and copy counts.
Trace output is synchronous and changes guest scheduling. Run the host visible
latency benchmark on standard builds. Keep the two observations separate.
