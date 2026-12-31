# Desktop surface and presentation design

**Approved design.** M36i delivers Paint, frame pacing and bulk IPC. M36j adds negotiated shared surface buffers. Its VM qualification and workload measurements govern the choice of default transport.

The [M36i implementation](M36i-IMPLEMENTATION.md) documents the copied baseline and its qualification commands.

The desktop client library exposes one model to Paint, Terminal, Editor, image viewers and animated clients. An application updates its content and publishes a complete window revision with damage. The compositor retains the latest accepted content, routes input, and composes visible damage for the active output. The kernel controls memory access and the display lease. Changing how pixels reach the compositor or how the display signals completion preserves the application model.

## Commit, release and presentation

* **Commit** atomically publishes one window's image and damage. In M36i, a successful copied COMMIT or PATCH_COMMIT reply confirms that publication. WINDOW_CONFIGURE supplies width and height only. BEGIN_PATCH clones the current image, and commit_image checks completeness and peer lifetime before the swap. An upload begun at size A can therefore publish after A → B → A. The reply gives no configure-freshness guarantee. [Configure delivery](../payloads/compositor/window.rs) · [Copied patch and publication](../payloads/compositor.rs)
* **Release** returns a particular shared buffer to the producer after its last reader drops it. A compositor that copies a revision into private storage can release the buffer early. A compositor that reads it directly can retain it across frames, including while another window uncovers it. Release carries the buffer identity and submission generation so a delayed notification cannot release a later submission.
* **Output completion** belongs to one nonempty batch of damaged regions on one output generation. Capture the output identity, generation and sampled window revisions with the batch. Emit one success timestamp immediately after its final region returns successfully for that generation. GOP completion measures framebuffer writes, and virtio completion measures fenced transfer/flush. Physical panel timing requires a separate observation.

### Output accounting and mode recovery

Snapshotting drains pending damage for the renderer. Record an empty snapshot as **empty**, a revision replaced before sampling as **superseded**, and a batch whose submissions stop on failure or generation change as **interrupted**. Record how many regions succeeded before interruption: their writes may have reached the old output. None of these outcomes produces a successful batch timestamp. On reacquisition, fully repaint the new generation from the current scene, including edits committed during recovery. A commit arriving after the recovery snapshot leaves damage pending for the following batch. Keep each generation's completion records distinct. [Snapshot, regional submission and mode recovery](../payloads/compositor.rs)

### Commit outcomes and recovery

The publication point is the scene swap under the scene lock. The server wakes the renderer before the worker attempts its bounded reply. The client library must distinguish these outcomes for any request that can publish, on both copied and shared transports. Classify by the send and reply path; the same error code can originate locally or in a server reply. [Scene swap and worker reply](../payloads/compositor.rs) · [Client send, watchdog and close handling](../payloads/desktop_client.rs)

| What the caller observes | What the caller can rely on |
| --- | --- |
| A matching success reply accepted before the watchdog expires | The server published the revision atomically with its damage. Sampling and output completion are separate events. An acknowledgment for staging bytes only confirms staging. |
| A matching, explicit server rejection of the publication request | This request left the published revision and its damage intact. The renderer can still consume previously pending damage. |
| The publication request was sent, but the client lost the outcome through timeout, disconnect or a close event before accepting a matching reply | Publication is uncertain. The renderer may already have sampled the submitted revision. A local failure known to precede sending the publication request is distinguishable from this case. |

Paint applies each logical edit and records its undo action once in application state. On an uncertain outcome, retire the connection and its pending submissions. If the window should remain open, establish a new connection and publish a full image from the current document, using the replacement window's configure serial when negotiated. This rebuilds the display without replaying the stroke or adding another undo action. Honor an accepted user close through the normal document-close path. For shared buffers, abandon the uncertain grant and let teardown and reader pins govern reclamation. Use fresh backing on the replacement. A queryable submission ID is a future option if a caller needs to resolve ambiguity while keeping its connection.

## Negotiated configure serials in M36j

Negotiate serial-aware configure and submission independently of buffer transport. The compositor issues an initial configure before the first acquire or upload. Under the scene lock, each new size configuration gets a fresh per-window serial, including a return to an earlier size. Store it as current when the configuration takes effect, before queuing the event. Deliver serial, width and height together, including when intermediate notifications coalesce. A client may skip intermediate configures and answer the latest one it has received.

Acquire names the configure serial the client intends to draw for, and the compositor binds the returned buffer to it. Shared submission echoes that serial. For copied fallback, provide serial-bearing variants of the full and patch upload requests for both bulk and ordinary packet sizes. Latch the serial when a transaction begins and retain it through DATA and COMMIT. A one-request patch carries its own serial. Once negotiated, every publication on the window requires this check; an untagged request is a protocol error. A legacy connection continues to use the M36i contract.

At publication, under the same scene lock used for configure changes, compare the submission serial with the window's current serial, validate the extent against that configure, and swap the image and record damage in that critical section. A patch also requires a published base for that serial. A stale submission returns a distinguishable stale-configure error, discards pending work, and leaves the published image and damage intact. A rejected shared submission returns its buffer through the ownership recovery path. The preceding image remains available for exposure until a full replacement for the current serial succeeds.

### Copied transport encoding

A managed client requests the serial option (bit 3 of CONNECT's options).
The option can be combined with bulk packets or negotiated on its own.
When a shared connection offer is rejected, the client retries with the
configure option and ordinary copied transport. For
a serial-aware connection, WINDOW_OPEN carries the desired client extent
as two packed unsigned 32-bit sizes in its second argument, width first.
The compositor clamps this request through its window geometry policy.
Before acknowledging OPEN it sends WINDOW_CONFIGURE_SERIAL, with the
serial in its first argument and the actual packed extent in its second.
Subsequent configure notifications use this same layout. A client retains
the largest serial received on the connection so an event racing the
opening response cannot replace newer geometry.

BEGIN_SERIAL, BEGIN_PATCH_SERIAL, and PATCH_COMMIT_SERIAL keep the legacy
header arguments and prefix the packet body with the serial as one
little-endian 64-bit word. Staged DATA and COMMIT use their original
encoding and the serial latched at BEGIN. A one-packet PATCH_COMMIT_SERIAL
requires bulk negotiation. Invalid packet shape, mismatched negotiated
operation and wrong current extent return EINVAL. A different current
serial or a missing base for that serial returns ESTALE. The compositor
checks again during the scene swap, and rejects without updating image or
damage if the configure changed during staging. Legacy connections retain
the original OPEN, configure and upload encodings.

Paint tracks the configure serial with its last acknowledged surface. It
sends a full revision after a new configure, including a round trip back to
the same extent, and retains its authoritative canvas through a stale
rejection or lost reply. The M36i fault builds still exercise the legacy
protocol.

## Scheduling and damage

Dispatch input promptly. A commit that wakes an idle output can start repaint immediately. During continuous work, advance a monotonic target from the prior target, skip expired slots, and keep one pending repaint with accumulated damage. If presentation is slow, take the newest scene on the next turn. Coalescing visual revisions must preserve all committed state changes and ordered input transitions. Maintenance, input dispatch and peer retirement continue independently of display submission.

Put the software deadline arithmetic in common code. Animated clients advance their model from elapsed time. The long-term client interface includes an optional one-shot request for the next useful drawing opportunity. The compositor can suppress that callback while the surface is hidden and resume it on exposure. Interactive edits may commit at any time. Existing clients continue to work with copied commits and local timing. The callback is a scheduling hint, separate from release and output completion.

Damage is relative to the immediately preceding published revision. Serial-aware clients establish each configure with a full revision. Legacy clients send a full revision on initial paint and when they observe a change of extent. If the renderer skips revisions, take the union of their damage through the revision it samples. Preserve disjoint regions where economical, with bounded metadata and a full-damage fallback. Translate and clip to output coordinates during composition. Window movement also damages the old and new bounds. Backend submission costs determine when to merge output regions.

## M36j shared storage

Negotiate support on the authenticated, window-scoped connection. The initial format is the desktop's existing packed BGRX. Allocate zero-initialized, size-bounded backing through the kernel and validate dimensions, stride, byte extent and damage using checked arithmetic. Bind buffer identities to the window and configure serial. Charge resident bytes, bound outstanding buffers and submissions, and reject admission failures before disturbing the current image.

1. **Acquire.** The library names the configure serial and obtains an exclusively writable buffer with a starting-content hint: either a known published revision for this window and configure serial, or **unknown**. Capture the hint before granting write access. Once write access is granted, the old revision ceases to be a valid label for a future acquisition. A known starting revision permits incremental repair from the application's authoritative image using damage accumulated since that revision. Unknown contents or expired history require rebuilding the entire buffer from authoritative state before submission. Commit damage still describes the visible change from the preceding publication. Repairing an entire spare can therefore accompany a small damage rectangle.
2. **Publish.** Submit the buffer, configure serial and damage together. The compositor validates the request and acquires a stable read reference before the scene swap. For direct composition, use kernel-enforced transfer of write ownership. All writable aliases and writable translations on other CPUs must be quiescent before publication. Serialize handoff with mapping, cancellation and teardown. A producer must never be able to alter a published snapshot while another process reads it. The client library may also use shared staging and a private compositor copy, with validated metadata and a private publication. Measure that path separately from direct composition.
3. **Retain and release.** The scene and in-flight renderer pin the backing they read. Consumers such as a switcher preview either hold a bounded pin or take a private copy. When the last reader finishes, notify a still-authorized producer that the buffer is available for reuse. Keep a successfully published buffer labeled with that revision only while its pixels are preserved. Grant write access on the next acquire so the starting-content hint and write grant describe the same instant. If the producer has exited or its grant has been revoked, retire its buffer instead. Keep forward progress possible when the current image is still retained. A client can draw into a second funded buffer, coalesce work until one becomes available, or use the copied path to publish a replacement. Input handling must continue while waiting.
4. **Recover.** A size change advances the configure serial. Keep the previous valid image available until replacement and retire old buffers after their pins drain. Cancelling a writable acquisition or receiving an explicit submission rejection returns a retained spare with unknown contents, even if the client reports no damage. Discarding the spare is also safe. Only successful publication of a complete, repaired image establishes a new revision label. This rule requires no tracking of individual client writes. For an outcome lost after send, retire the connection and recover from application state as described under [commit outcomes](#commit-outcomes-and-recovery). On disconnect, compositor failure or logout, revoke access for the departing owner, discard pending work and reclaim backing after readers finish. A replacement session receives fresh capabilities. When shared admission is unavailable, keep the negotiated configure serial on bulk or ordinary copied uploads. Reestablish a full base revision when switching paths.

Generation-checked copied submissions begin in M36j. Settle backing ownership and qualify the VM write handoff before approving direct composition. Compare copied uploads, shared staging and qualified direct composition on real workloads on KVM and the ThinkPad before choosing a default. Start with CPU-rendered shared buffers above both display backends. Keep pixel storage out of the display lease API. The same buffered window can feed GOP today and a future synchronized output. A separate private snapshot cache is an implementation option to compare against direct composition; its cost includes any full-window copies shifted to the client.

### Kernel backing lifetime and write revocation

The M36j backing object owns the physical frames and their resident charge. Each mapping holds a backing reference until its translations have retired. Each scene or renderer pin holds an independent reference through its last read. Closing a handle, removing a mapping, process exit, and address-space destruction each drop only the references they own. Keep the charge attributable to the backing even after the producer exits. The final reference returns the frames and releases the charge exactly once.

Today, private dynamic mappings own their leaves. In `unmap_batch`, clearing an owning entry transfers the leaf frame to the batch returned to the allocator after shootdown. A live nonzero `store_entry` reloads the root locally. Those operations serve the current private-mapping contract. M36j needs a distinct shared-leaf removal path in explicit unmap, teardown and partial-construction rollback. It detaches the translation and retires its mapping reference after shootdown. Detached page-table pages retain their own reclamation rules. [VM removal, live updates and shootdown](../kernel/src/memory.rs) · [First-consumer VM scope](../milestones/16/16.md)

The proposed first implementation removes the restricted producer mapping during submission and remaps it on the next writable acquire after release. The kernel pins the backing and closes admission to new writers, including writable aliases, faults that could reinstall the mapping, and in-flight kernel writes on the producer's behalf. It drains previously admitted writes and detaches all producer-writable leaves under the affected VM locks. For each affected root it completes the cross-CPU shootdown and activation protocol, ordering earlier stores before the read pin is handed to the compositor. A CPU entering the address space during handoff must observe the removal. Only then may the compositor take the scene lock, recheck peer lifetime and configure serial, and publish. Keep the scene lock out of shootdown waits. A stale submission or a cancellation that wins before publication preserves the old scene and follows the ownership recovery path. Cancellation observed by the client after send follows the commit outcome rules. Keep writer admission closed through the last reader. An in-place permission downgrade would require the same remote completion guarantee.

### Development transport

In the M36j development implementation, CONNECT option bit 4 enables
shared submissions and requires the independent configure option. An
acquire request carries the configure serial, one of two spare slot
indices, and one little-endian u64 submission generation in its body.
The compositor accepts one pending shared submission per peer and requires
increasing generations on that connection.
The producer must acquire the kernel writer before drawing and either
cancel or seal it. A commit supplies the damage in the legacy rectangle
encoding and a 32-byte payload containing four little-endian u64 words
for the configure serial, slot index, submission generation, and path
(0 staging, 1 direct). A
zero position and extent denotes full damage. The request carries exactly
one sealed read grant as an IPC attachment. The server verifies the grant
has the exact mapped length for the current configure. The same scene-swap
check applies after staging or direct map admission.

Staging drops the read mapping after copying into a private compositor
image. Direct mode keeps that mapping inside the refcounted scene image,
which also pins each in-flight composition. The kernel permits a new
writer after the last immutable handle or mapping retires. The development
client detects reuse through writer acquisition. It tracks the last
acknowledged starting revision of each spare and clears that hint on
every acquisition. Paint repairs a known canvas region from its authoritative document when
the spare matches either of its two latest shared revisions and intervening
damage is known. It rebuilds the whole spare for an unknown revision, a
configure or transport change, or damage requiring the rest of the window. Copied publication remains available under the negotiated serial
when the client cannot fund a shared buffer or both spares are held.
The production image selects direct composition for Paint on both display
backends. The client first offers shared surfaces with configure serials.
If the compositor refuses shared admission, the client retains serials as
it negotiates copied uploads. On a shared connection, a refused direct
commit or unavailable spare also permits configure-checked copied publication.
The measured KVM and ThinkPad workloads informed this selection.
[Comparison and default decision](../MILESTONE_REVIEW.md#2-independent-validation)

At build time, `GULTALL_M36J_SURFACE` can select `copied`, `staging` or
`direct`. Trace and comparison builds retain their original copied control
when the selector is absent. Production builds omit per-publication transport
logging.
[Kernel capability contract](SYSCALLS.md#call-56-shared-desktop-surface-backing)

## Evidence for accepting the implementation

M36i establishes the copied baseline with real Paint and animated clients. Record first update after idle, sustained frame gaps and input-to-output completion, including p50 and p95, with buffered instrumentation. M36j compares that baseline with shared staging and direct use of a shared surface. Include a maximized editor caret, scrolling text, large image replacement, window move/expose, and foreground typing under background animation. Count bytes copied on each side, resident bytes per window, idle wakeups and coalesced frames. Use the existing full-repaint comparison to check composition across skipped revisions. For buffer repair, compare the exposed client area pixel-for-pixel against an independently maintained authoritative application image. Both branches of the compositor comparison sample the same published client image and can agree even when it contains abandoned pixels. [Full-repaint comparison](../payloads/compositor.rs)

**Latency denominator.** For a visible cumulative Paint workload, associate every delivered edit input with its effect in the authoritative canvas history. Measure from the input report timestamp to the first successful output batch showing that effect or a later accumulated canvas state that incorporates it. Several inputs may share one completion timestamp. Report delivered inputs, matched inputs, distinct completed frames and p50/p95 over matched inputs. Drain outstanding work at the end and identify any unmatched inputs explicitly. Compute frame gaps between successful batches on the same output generation and report recovery interruptions separately. The anchored 1080p GOP brush proxy produced 110 distinct frames for 200 motion reports. The Scopa transport replay measured inter-commit gaps. These establish comparison methods; actual Paint behavior and physical ThinkPad latency remain to be measured. [Brush and Scopa evidence](../qualification/evidence/m36i-spikes/README.md)

**Interrupted regional output.** Arrange two disjoint damaged regions and let the first submission succeed. Force a mode change at the second submission, then commit a recognizable further edit during recovery before the new generation takes its snapshot. Verify the old batch records one successful region and an interruption, with zero successful batch completions. On the reacquired output compare all pixels against a full repaint of the latest scene, including the additional edit, and verify the completion names the new generation and sampled revisions. Separately exercise a sampled scene with zero output regions and verify an empty record with zero submissions and zero successful completions.

**Abandoned spare.** Start with a spare known to contain published revision 8. Acquire it, write a distinctive preview in one corner without changing the authoritative document, and cancel. Force reacquisition of the same buffer identity and require the unknown hint. Make a committed document edit in the opposite corner, repair the entire spare from the document, and submit with damage limited to the real edit. Cover and expose the whole surface so the renderer samples both corners. Compare every exposed client pixel with the independent document image: the preview corner must have its original pixels and the opposite corner must show the edit. Repeat with an explicit malformed-submission rejection after the preview write. Separately reuse an older successfully published spare to verify incremental repair from a known revision.

**Lost publication reply.** Start with a known canvas and undo history. Apply one identifiable stroke, allow the server to swap the image and wake repaint, and hold the matching reply. Observe the renderer sample that stroke on the original connection, then let the client watchdog expire. Verify an uncertain outcome, retirement of the original connection, and a full publication on its replacement. Compare the recovered pixels and history with the expected single edit. One Undo must restore the exact pre-stroke canvas and preceding history. Also deliver a close event during the reply wait and verify that the client honors the close decision while treating publication as uncertain. Qualify the copied path in M36i and repeat on shared submission and negotiated copied fallback in M36j.

**Explicit rejection.** Independently hold repaint with known pending damage, submit a malformed patch and receive its matching negative reply. Verify the published revision, pixels and pending damage are unchanged before releasing repaint. Check that the renderer then consumes the original damage.

**Resize across a pending upload.** Publish a recognizable image at A and hold a second submission drawn for that serial before publication. Resize A → B → A. Resume the held submission and require a stale-configure rejection. Cover and expose the window and verify the preceding valid image, then publish a distinct full replacement for the latest A serial and verify it on exposure. Repeat with shared buffers, serial-aware bulk fallback and serial-aware ordinary copied fallback. On a legacy connection run the same sequence with a complete, otherwise valid copied upload. Verify atomic image and damage publication on success; the original A upload may succeed after the resize round trip.

**Remote writer at handoff.** On SMP, run a producer thread on another CPU, warm its writable translation and keep that address space active while submitting. Use a qualification barrier to delay remote acknowledgment. Check that the old scene remains current during the delay. After handoff, verify a write through the formerly writable address is denied and the published pixels stay stable through the reader's final access. Include address-space switch and reentry during revocation.

**Producer exit with a renderer pin.** Pin a known committed image in the renderer and pause it before its final read. Terminate the producer, complete address-space teardown, and drop the scene and other references so the renderer pin alone retains the backing. Allocate and fill other pages under pressure while the pin is held. Verify the original checksum and full resident charge during this interval, and verify that none of the pinned frames entered the allocator. Resume the reader and drop its final pin. Check that the identified frames and charge return exactly once, with accounting restored to baseline after the pressure allocations are released.

Exercise both interfaces with legacy clients, slow readers, memory pressure, invalid submissions, window close during composition, resize with old buffers in flight and session teardown. Verify isolation between windows and sessions and reclamation after failures. Run the common software path on virtio KVM, firmware KVM and the designated ThinkPad. Record the actual boot mode and distinguish software output completion from physical panel timing. [KVM spike evidence](../qualification/evidence/m36i-spikes/README.md) · [Existing software compositor](M19d-IMPLEMENTATION.md) · [Shared graphics VM dependency](../milestones/16/16.md)

### Mixed workload trace export

Build with `GULTALL_M36J_COMPARE=1` for all three paths. For copied
publication omit `GULTALL_M36J_SURFACE`. Set it to `staging` or `direct`
for the other two images. Each run records the path Paint actually used,
and the compositor records which published images retained a shared
mapping. Comparison builds suppress the per-publication and per-release
console messages. The native renderer and Paint buffer measurements and
write them using the signed-in account's existing filesystem authority.

Generate the common inputs with `python3 tools/m36i_graphics.py inputs DIR`.
On the designated ThinkPad, copy both files from DIR into the test account's
home. Use the same display mode, pointing device and power conditions for the
three boots. Start each run with fresh trace files. Draw an uninterrupted
zigzag after idle and keep its result visible before opening
`m36j-workload.png` in Paint. Scroll it, make a sparse edit, undo it, and move
the window so its content is exposed again. Open `m36j-workload.txt` in Editor,
maximize, scroll the text and move the caret. Play a card in Scopa, then type
`echo pace` in the foreground Terminal while Scopa is still animating. Record
whether the text appeared during animation. The first Paint open, New or Undo
action bounds the cumulative stroke timing.

After the timed stroke has reached the screen, press **Ctrl+Alt+F12** to
flush compositor records. Repeat after the mixed workload while the desktop
is idle. The diagnostic shortcut writes the buffered records in the current
session. The compositor keeps the records in memory during the measured stroke.

Retrieve `.gultall-m36i-paint-trace` and
`.gultall-m36j-output-trace` from that account's home. Both files use
exclusive creation. Archive them before another run, and keep the raw
records together with the production image SHA-256, profile, resolution and
output backend. A filesystem readback supplies the records on a machine
without serial capture. Analyze the pair with
`python3 tools/m36i_graphics.py analyze PAINT_TRACE OUTPUT_TRACE --backend 'GOP framebuffer writes' --path PATH`.
Use `--case comparison --comparison-path PATH` with `tools/qualify_m36i.py`
to seed and exercise a disposable installed KVM image. `--firmware` selects
the firmware framebuffer profile.

The byte counters cover the Paint document-to-viewport and scratch-to-packet
copies and the compositor's ingest and snapshot clones. Kernel IPC staging,
PNG decoding, Undo document snapshots, and desktop frame composition and
scanout are outside these counters. Resident records sample page-rounded
application scratch, spare backing, bulk packet mappings, and the compositor's
published image. Shared pages viewed from both processes count once toward
physical residency. Temporary allocations and retired images pinned by a
renderer can increase peak residency above these samples.
