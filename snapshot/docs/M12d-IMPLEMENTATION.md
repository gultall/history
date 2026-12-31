# M12d — Seats and init input ownership

Implementation follows the founder-approved [seat contract](M12d-PREIMPLEMENTATION.md).
It adds call 42 and kinds 8–10 to existing process-local handles and startup
grants; reads/ioctls reuse calls 29/37. See [the ABI reference](SYSCALLS.md#managed-seats-call-42-file-read-29-ioctl-37-m12d).

`seat.rs` separates the source-retaining owner from its delivery core. Controls
and subscriptions retain owners; physical source fanout retains only cores, and
core subscriber links retain only FIFO backing. Final subscription retirement
unlinks its FIFO before releasing its owner. Final owner retirement detaches
bindings one source at a time. No registry or lookup by diagnostic seat ID exists.
A control close cannot cancel a subscriber that still retains the owner. Final
close reclaims bindings; blocked operations retain their objects until task
cancellation or completion. Iterative reference retirement handles subscriber
edges; source/core retirement walks lists iteratively.

A per-owner sleeping management lock serializes bind/unbind bookkeeping. It
precedes source -> core -> subscription condition -> task park; producers never
acquire the management lock. This private serialization also keeps binding pins
stable during unbind, without reversing source/core order. Different seats and
sources do not share execution locks. No VM work or allocation occurs under a
short subscription condition. Notification pins one FIFO at a time after source/
core serialization is released, then wakes one continuation per short step.
Core subscriber IDs are monotonic and links ordered, permitting allocation-free
notification without stale pointers. Retirement uses cancellation-insensitive
sleeping cleanup locks.

Each subscription funds 64 40-byte records. This is a finite buffering policy,
not a population ceiling. Whole reports append atomically or are rejected in
full, latching loss and advancing a nonwrapping generation. Reservations retain
backing and exclusive consumption, while producers continue. SYNC captures state
and a boundary, copies outside serialization, then verifies both membership and
loss generations before committing. Its FIFO discard retains precisely the
post-capture suffix. READ rechecks validity at every record commit; failures
return only any earlier committed prefix. Cancellation admission uses task park
arbitration, including the updated preparation check for cancelled/closed tasks.

Input source state is continuously maintained even without readers. BIND copies
that state under source serialization and installs fanout at the same boundary.
Each source-attributed transition updates the seat's per-source state and OR of
physical modifiers. Direct readers have separate queues. Membership change and
source disappearance withdraw state and require synchronization; empty seats
remain usable. Kernel-observed state can still be stale after silent virtio
transport loss, as accepted in M11b. Lock toggles remain userspace policy.

Bootstrap init receives an additional manager grant, discovers keyboard candidates
through `/devices`, opens READ|METADATA|CONTROL, binds a default seat and retains
source/control handles. Construction failures clean partial ownership and stop
startup; disappeared candidates are diagnosed/skipped. No keyboard is supported.
Services selecting `default-seat` must request rights 4. Each launch/respawn gets
a new UNSYNCHRONIZED subscription; init retains delegation but grants only consume,
never SYNCs and never reads it. Consumers establish their own boundary. Existing
service ordering, supervision and startup reporting remain in use.

The normal keyboard program requires exactly one kind-10 rights-4 grant. It
validates complete reports and inventory, tracks per-source keys, uses aggregate
modifiers and shared lock-toggle policy, edits/grows lines fallibly, and echoes
only completed lines. The direct-reader program remains built for M11c focused
qualification. `config/version.jsonc` advances to `Milestone 12d`; M12c's snapshot,
packaging and splash handoff are reused unchanged.

Raw device opens (including CONTROL) and raw-device grants remain permissive.
M12d does **not** claim input isolation or revoke old retained subscriptions on
service replacement. M17 must enforce bootstrap raw authority, delegation and
revocable domains before ordinary graphical clients start, as specified in the
approved design. Physical hotplug policy and pointer drivers are later work.
FS-001 remains due before M13, HANDLE-001/ALLOC-002 before M17 and FS-002 before
M23; current evidence does not trigger their earlier-performance clauses. No
recorded debt is declared closed. PAYLOAD-001's living reference and both wrapper
libraries are updated together for all changed calls.

Reproduce focused qualification with `python3 tools/qualify_m12d.py --cpus 1`
and `--cpus 4`. Native guest assertions use production syscalls; qualification
hooks inject source reports, allocation failure and timing only. Normal boots
use actual two-device QMP key injection and framebuffer glyph verification, plus
an empty-seat boot, and actual init respawn with unread old input and held Shift. These mechanism fixtures do not substitute for the real
keyboard/console demonstration. Evidence and exact executed checks are recorded
in the milestone handoff. Independent review and M15 physical qualification remain
separate requirements.


R12D-01 independent-review corrections add the missing forced qualification
schedules and real held-before-binding demonstration. See the
[correction coverage map](M12d-CORRECTIONS.md) and
[executed evidence](../qualification/evidence/m12d-corrections/README.md).
Production ABI and seat behavior are unchanged; independent re-review is required.
