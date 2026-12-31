# QUAL-018 · Bootstrap table audit capacity

**Open. Assigned to [M62](../../milestones/62/62.md).**
Resolve earlier if qualification reaches 128 GiB guests or any other
configuration that exhausts the audit buffer.

The M44d qualification build records bootstrap table frames in a
[512-entry array](../../kernel/src/memory.rs#L162). Each metadata
leaf table covers 2 MiB. With 32 bytes of metadata per 4 KiB frame,
128 GiB of managed memory needs 512 such tables, plus upper levels and
the 31 shared VA seeds. The recorder asserts on overflow. This is a
source-derived limit. The M44d review exercised guests up to 6 GiB.

The array is absent in production. The required qualification matrix
fits, allowing deferral. Derive storage from actual bootstrap needs or
use the allocation history to recover table ownership without a fixed
cap. Preserve the independent backing check and verify startup and
ownership accounting across the old boundary.
