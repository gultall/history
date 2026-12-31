# ALLOC-002: page-granularity small IPC payload buffers

Status: resolved by independent M17 review of source `a62af90` on 2026-11-17.
Subsystem: `kernel/src/ipc.rs`, `Bytes` queue payload backing and send staging.

M9d packs IPC control records, handles and queue metadata into slabs, but retains
page-backed payload chains. An endpoint with a one-byte maximum reserves one
4 KiB payload frame per queue slot. Sending one byte also temporarily acquires
a separate 4 KiB staging frame. Small-message populations therefore consume
substantially more memory than their configured payload capacity requires.

This is allocation waste, not a demonstrated message-size or lifetime defect.
Messages can span pages, endpoint capacity is fully funded before creation
succeeds, and receive/cleanup remain allocation-free. M9d explicitly permits
retaining payload pages; this record is separate from ALLOC-001 and does not
change its scope or independent closure requirements.

**Deadline: resolved before M17 (Userspace compositor) acceptance.** The compositor
introduces a long-lived IPC service serving independent clients. Bring resolution
forward if M11–M16 workloads demonstrate significant payload memory pressure.
M10 executable loading does not require this change.

Closure requires:

- Use the existing fallible allocator for small queue payload and send staging
  buffers, choosing backing appropriate to requested capacity. Retain support for
  larger multi-page messages without a new arbitrary message/population ceiling
  or a second allocator. Document the resulting layout and ownership policy.
- Fully provision queue capacity before endpoint publication. Preserve
  allocation-free receive, rollback, close, cancellation and retirement, including
  at zero free frames. Partial construction and failed sends must release all
  private storage without changing queued messages or leaking slots/references.
- Preserve descriptor validation, endpoint maxima, FIFO and reservation ordering,
  attachment transactions, rights, queued RECEIVE authority and cycle cleanup.
  Preserve name operations that share the current `Bytes` implementation.
- On one/multiple CPUs, measure frame savings for controlled small-message queue
  populations and staging, including one-byte messages. Test allocator size-class
  and page boundaries, multi-page messages, concurrent reuse, injected partial
  failures, zero-memory receive/cleanup and exact frame/live-slot recovery through
  production interfaces. Re-run affected IPC/attachment and normal regressions.
- Maintain the living syscall reference and both C/Rust libraries for any changed
  contract, or verify and document their unchanged-contract rationale.

Independent review verifies closure. This record authorizes the debt schedule;
it supplies no buffer implementation, milestone acceptance or hardware exception.

## Independent M17 disposition

The queue funds each slot before publication. Small payloads and staging use the existing fallible allocator, with page chains for larger spans. On one and four QEMU CPUs, 128 one-byte slots consumed eight frames versus 264 for page-spanning slots. Thirty-two small staging owners consumed one additional frame. Native size-class/boundary, failed construction/send, zero-memory receive, attachment rollback, concurrent reuse and exact balance checks passed. See the [review evidence](../evidence/m17-review/results.json).
