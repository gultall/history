# M12d R12D-01: deterministic qualification completion

Status: implementation correction submitted for independent review. This document
neither accepts M12d nor waives any approved check. Base reviewed implementation:
`eba03f2f2a64179a95614b29eb2c8f521da25df6`.

The independent reviewer found that aggregate waiter-count tests and sequential
lifetime demonstrations did not establish the specifically required schedules in
M12d-PREIMPLEMENTATION.md. The existing passing native/console checks remain useful,
but do not stand in for the missing interleavings.

## Changes and fixture boundaries

`payloads/seat_races.h` adds production-call assertions. The family runs on an
explicitly funded 16 KiB thread stack; it does not enlarge the bootstrap stack or
change runtime stack policy. `seat_probe.c` adds child roles for fresh/reduced
startup grants. The existing native driver still checks exact final frame/slab
reclamation, and the host requires the new individual PASS markers.

Qualification-only hooks mark before/after BIND and UNBIND, before owner retirement,
READ commit, SYNC capture/commit, and queue admission/parking. Waiting barriers are
outside short conditions. The linked-before-park window uses an immediate action,
not a waiting barrier with IF clear. The report fixture exclusively controls its
source/core; no other reporter or manager contends for those sleeping serializers.
Unexpected contention would trip the existing nested-parking assertion. The
cancellation action under the queue condition only records cancellation: it never
publishes a wake while that condition is held. After linkage, the normal cancel,
wake-claim and publication protocol is used.

The reservation-release window fixture acquires a real `Queue::reserve` guard and
retains the Reader while holding that reservation. It transfers the guard's drop
obligation into fixture storage, then reconstructs/drops that same ownership
through production `Reservation::drop` at the selected window. It never creates a
second concurrent reservation. A separate actual READ/SYNC syscall contention
case establishes the caller-level integration. Actual BLOCKED state is observed
under the queue condition, which pins the waiter; runnable publications are counted
at both scheduler publication paths. Every completed case checks no waiter or
reservation remains.

Source reports in native mechanism fixtures use production `Source::report`;
source disappearance uses production `Source::disconnect`. Synthetic sources are
used only for repeatable removal cases. These are disclosed mechanism fixtures,
not claims of physical hotplug. Normal and held-before-bind demonstrations use
real QEMU virtio keyboards and QMP key transitions.

The held-before-bind image defines `INIT_SEAT_HELD` only for qualification. Init
prints a gate and waits on a real timed process wait before ordinary seat setup.
The host presses Shift on keyboard A before init opens/binds sources, waits for
the actual consumer to synchronize, then types on B and checks framebuffer `A`.
Init never manufactures or consumes input state. Normal builds omit this gate.

No production syscall number, descriptor layout, rights, lifetime or error behavior
changes. Explicit SYNC guard drops expose an after-commit observation point and
preserve the original release order. The living reference now spells out inherited
call-29 descriptor errors: unsupported version/flags return EOPNOTSUPP, size and
alignment errors EINVAL. Both wrapper libraries remain consistent without edits;
the new tests use their existing calls. The broader proposal's generic flags-error
summary must not override call 29's deliberately preserved descriptor contract.

## Required coverage map

All names below are executable cases, not source-review substitutes. Existing
checks are retained; exact commands and results are in the correction evidence.

| Approved obligation | Executable evidence |
| --- | --- |
| Create/bind/subscribe allocation rollback | Existing `seat_probe` operation sweep with frame/slab baseline checks |
| SYNC partial funding/multipage rollback | Existing 70-source inventory and failed page-funding cases |
| Seat startup-grant rollback | New `seat_grant_races` fails every parent allocation until successful spawn, waits/reaps child and checks exact baseline |
| No-allocation successful read/unbind/close/final retirement | Both global frame allocation and current-task frame/slab allocation disabled; real operations succeed; whole native run restores exact baseline |
| Invalid descriptors/ranges/types/rights | New malformed size/output/argument/handle/pointer/ioctl/flags/offset/alignment/range cases; existing overlap, wrong-kind and insufficient-rights cases |
| Empty-reader/report ordering | Before predicate, linked-before-trap, and observed BLOCKED; returned bytes, exact runnable publications and empty waiter/reservation state |
| Reservation-release and terminal notifications | Same three schedules; fixture-owned real reservation drop and production terminal transition; separate actual READ/SYNC syscall contention |
| Cancellation before/after preparation and commit | Before admission, immediately before prepare, linked-before-trap, BLOCKED; READ and SYNC both sides of commit, correct prefix/queue preservation |
| Two-seat assignment | BIND paused before and after its transaction; each winner forced, loser EBUSY |
| Held state before binding open | Source Shift report precedes opening binding handle; snapshot key bitmap/modifiers and no replay asserted; real QEMU held-before-bind `A` demonstration |
| Report/BIND boundary | Release before capture and after publication; exact source sequence; existing subscriber consumes post-publication release before later SYNC |
| Report/UNBIND boundary | Release before unlink consumed; after unlink absent; rebind captures exact current source state |
| Report/final retirement/reassignment | Close paused before final unlink; competitor remains EBUSY; source reports cannot revive owner; after close replacement binds and receives reports |
| Removal/BIND boundary | Physical source disconnected after bind preparation but before capture; ENODEV with empty inventory and no partially published report |
| SYNC membership/removal/terminal boundaries | Forced before versus after commit; EAGAIN/ENODEV versus earlier success; subsequent READ invalidation and withdrawn source/modifier state |
| SYNC post-capture suffix | Existing paused SYNC accepts later complete report; exact event order retained |
| Repeated loss while already OVERFLOWED | New full second-source report during paused recovery invalidates it; EAGAIN without queue advancement |
| Full-report admission and independent loss | Hash/count prove 50 old records unchanged when incoming 20 rejected; independent fast reader consumes both reports; later fitting report does not clear loss; exact-fit 64 report includes terminator |
| READ loss before/after first commit | Forced overflow gives no prefix or exactly one prior record, then repeated EOVERFLOW; no post-loss record commit |
| Shared READ/SYNC exclusion | Real READ retains reservation after releasing VM; competing SYNC reaches BLOCKED; READ release wakes it and subsequent suffix is correct |
| Initial and pre-grant stream states | Fresh and already-overflowed subscriptions have records before spawn; count/generation/EOVERFLOW preserved across grant publication; delayed child performs first SYNC with no replay |
| Reduced rights/delegation for all new kinds | Manager/control children receive MANAGE-only/SUBSCRIBE-only; creation allowed within rights, amplification/delegation denied including zero-right grants; existing subscription child receives CONSUME only |
| Shared queue identity | Existing granted child consumes first report from same queue; parent reads second; no implicit reader creation |
| Retained old versus fresh replacement | Authorized manager fixture retains old partial subscription while a fresh child synchronizes; old terminator/queue retained independently. Separate actual init respawn retains its existing partial-input/held-Shift demonstration |
| Direct reader/source-close/subscriber lifetime | Existing native source reader independence, source-close preservation, final-control-close live delivery, final subscriber detachment and reassignment |
| Empty seat and cancellation cleanup | Existing real empty boots; native 1/16/64-reader cancellation with disabled frame allocation and exact reclamation |
| C/Rust ABI and version/startup preservation | Existing native language probes and normal-image version pixels/services, plus unchanged reference/library consistency rationale above |

These fixtures force winners at public transaction boundaries; they do not claim
to enumerate every machine-instruction interleaving. The source/core/condition
ordering proof remains necessary alongside them. No physical validation is claimed;
M15 retains that obligation. Raw-input protection/revocation remains at the explicit
M17 gate. No debt disposition is changed by this correction.
