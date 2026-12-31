# BOOT-005 — Print a bounded kernel panic trace

**Closed in M40d.** Independent qualification at runtime commit `df7ce703` verified the bounded raw reader and entry-chain termination. Five KVM fixtures preserved the original panic and register context. The known callers symbolized correctly, the limit stopped recursion, and both invalid links stopped safely. [Final review](../../MILESTONE_REVIEW.md) · [Serial logs and symbolized frames](../evidence/m40d/review-final/panic-traces.tar.gz)

The kernel panic handler prints the panic site and message to the framebuffer
and serial console. The BOOT-004 log stops at the monotonic-clock panic, leaving
the caller chain unavailable for postmortem diagnosis.
[Panic handler](../../kernel/src/main.rs#L300) · [BOOT-004](BOOT-004.md)

## Required work

- Build the x86-64 kernel with frame pointers in production and qualification
  builds. Keep abort-on-panic behavior.
  [Kernel build flags](../../.cargo/config.toml)
- On panic, print the CPU identifier, instruction pointer (RIP), stack pointer
  (RSP), and a bounded list of kernel return addresses to the emergency serial
  stream. Identify the capture point for RIP and RSP. The trace must work
  without allocations, ordinary locks, or a debugger.
  [Emergency serial writer](../../kernel/src/serial.rs#L60)
- Validate frame alignment, stack bounds, and forward progress before
  dereferencing a frame. Stop at the frame limit or when the chain cannot
  be followed safely. Early boot and invalid frames must still yield the
  original panic diagnostic and whatever register information is available.

## Closure criteria

Trigger an intentional panic through a known, non-inlined call chain in a
guest. Verify that the serial log includes the CPU, RIP, RSP, and return
addresses that resolve to the expected callers using the matching host debug
ELF. Exercise the frame limit and a rejected frame, and verify that the
early-boot panic diagnostic still completes. The BOOT-004 investigation
remains covered by its own acceptance gate.
[Early-boot panic fixture](../../kernel/src/main.rs#L296) ·
[Host debug ELF](../../tools/gultall.py#L962) ·
[M40d acceptance](../../milestones/40/40d.md)
