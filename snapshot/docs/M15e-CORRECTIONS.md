# M15e corrective implementation

Branch: `milestone_15e_dev`. Accepted base: `e3fa98d1b2a2c5e35402d22ec6977e1d49ea4ba1`.
Reviewed submission: `d07aa0cd0c27c507d220681c61546ee2c4c34ee2`; independent review
checkpoint: `27d1ddd`. Existing implementation and independent review evidence
are preserved. The reviewer owns MILESTONE_REVIEW.md and finding disposition.

## R15E-01

Root cause: last-member detection occurred after stack removal in the VM reaper.
`threads.rs` now tracks admitted executable tasks separately from retained task
membership, serializing creation, last exit and process termination with the
existing process lock. `task.rs` commits exit admission on each exclusive
retirement path before enqueueing VM work. The last exit marks Life dead and
closes creation admission; only funded interrupt-safe recovery scheduling occurs
there. Sleeping cleanup and completion stay on their existing workers.

`console_probe.c` retains the reviewer's blocked-reaper reproduction, extends it
with both sole-thread call 7 and a 16-successor creation/exit cascade, and keeps
the final sibling executable behind byte IPC. The parent must remain suspended
while that sibling lives, regain foreground before the blocked reaper is released,
and observe no process completion until reclamation. Controllers and completions
are explicitly closed; final frame/live-slot counts must match exactly.

## R15E-02

Root cause: prior qualification covered ordinary examples and post-revoke errors,
without controlling mandatory production commit boundaries. The new opt-in hooks
pause one selected task outside short locks, observe queue-pinned BLOCKED state,
fail framebuffer reset at its real error boundary, and read completed i8042 state.
Fixture-only capability setup is documented in M15e-IMPLEMENTATION.md. It does
not claim ordinary applications can obtain those diagnostic capabilities.

The input probe executes 19 cases: raw SYNC before/after tentative copy, seat
SYNC before/after copy and after commit, raw/seat READ before/after a committed
record, raw-open and derived-grant publication on both sides of admission,
raw/seat LED work before/after submission, and confirmed parked raw/seat readers.
It uses init's populated seat, native derived domains/fresh queues, real QMP
keyboard reports, and parent-domain independence checks. Only grant-publication
cases receive a delegating profile; other children retain consumption-only
subscriptions and RAW-only manager authority, with the earlier seat-creation,
subscription-minting and onward-delegation denial checks preserved. Revocation rejects
uncommitted effects; committed read prefixes remain exactly 40 bytes. Published
opens stay revoked, successful child publications are reaped, and LED replacement
policy is checked after real ACK completion on PS/2. A separate driver-worker
barrier forces accepted raw/seat LED work to remain pending. A native revoker
thread must close admission yet remain blocked until that worker is released;
only then is replacement mask 0 submitted and checked before/after the old
requester resumes. Exact resources are required.

The console probe successfully delegates a READ-bearing shared endpoint via
native spawn. Five controlled READ/SYNC windows cross an actual foreground
launch. Stale calls return EACCES, the earlier 40-byte prefix, or a previously
committed SYNC success as appropriate. The new owner reads a fresh real report;
the restored parent still requires SYNC. A retained delegated reader loses READ
and SYNC while WRITE succeeds. Additional cases cover selection identity,
unsynchronized reactivation, repeated recovery failure, terminal RELEASE with
failed reset, idempotent terminal no-op without implicit retry, successful explicit
recovery, and session closure denying output while retaining cause queries.

The host checker rejects the historical incomplete transcript that the previous
`INPUT authority PASS` assertion accepted. It also invalidates stale success
records before a failed build/boot. QUAL-001 remains open; the old harness is not
claimed as executed. Pointer delivery and compositor integration remain M16/M17.

## R15E-03

Root cause: combined checks conflated extraneous rights with busy state (ATTACH)
and ownership (RECLAIM). `console_session.rs` now returns EINVAL for those fields
before the respective state/identity check. Native payload assertions cover both.
The living reference and C/Rust libraries already specify this contract and need
no layout, wrapper or error-contract change. This is an implementation correction.

## Evidence and limits

Fresh commands, results, source/artifact fingerprints and limitations are recorded
in [corrective evidence](../qualification/evidence/m15e-corrections/README.md).
Earlier runtime qualification results describe the earlier implementation; shared
retirement, milestone integration and the changed authority fixture require fresh
evidence. Historical records remain intact. No new physical run is available;
existing founder approval predates these corrections and does not qualify the
changed lifecycle. VM-002's physical OOM exception remains unchanged. No debt is
closed, requirement changed or milestone accepted by this implementation report.
