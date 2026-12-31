# QUAL-013 — File-mapping frame observations on larger workloads

**Closed by independent M46g review.** The KVM diagnostic run in
`build/r46gi/coherence/serial.log` paired all 132 private data frames and
three table frames without trace loss. The verifier rejects reported loss,
missing returns and mismatched address-space lifetimes. The observer
allocates by live workload and logs returns before allocator reuse.

**Original gate.** (Open at M39e acceptance.) The optional mapping probe has 64 global watch slots. Its frame-return observer buffers 16 records per batch, while production unmap can return up to 128 leaves and three table frames per batch. Either diagnostic limit can panic the instrumented kernel. The M39e scenarios enable tracking around individual page fills. Their raw traces account for every watched frame, and production builds omit the observer.

Before using this observer to qualify larger resident mappings or concurrent workloads that can exceed either bound, provide loss-aware tracing or allocator observations whose capacity follows the workload. Make trace loss invalidate the evidence without panicking the guest. Correlate lifetimes within each scenario when allocator reuse can repeat an address-space root or a frame address. This condition also applies if M45a cache qualification reuses the observer. [Watch slots](../../kernel/src/mapping_tests.rs) · [Batch retirement](../../kernel/src/memory.rs) · [Trace verifier](../../tools/qualify_m39e.py)

## M46g submission

The observation index now allocates by live workload. Returns are recorded
before allocator reuse, without a fixed-size intermediate batch. Allocation
or observation failure emits a trace-loss marker and invalidates the evidence.
The verifier pairs allocations and returns by frame lifetime and associates
scenario events with address-space lifetime IDs. The M46g guest probe exercises
a single unmap of 132 resident data pages and their page tables. The independent
reviewer owns the disposition.
