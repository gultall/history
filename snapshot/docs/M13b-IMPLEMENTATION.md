# M13b: Process environments

Implementation is on local `milestone_13b_dev`, based on accepted M13a
`68168950154993bc2915f53196d7bd4f17113d62`. The subsequent milestone assignment
supersedes the earlier implementation hold. The [approved design](M13b-PREIMPLEMENTATION.md)
and [living ABI reference](SYSCALLS.md#process-environments-m13b) define the
observable contract. This is an implementation submission, not acceptance.

## Integration and compatibility

`kernel/src/process.rs` extends the existing syscall-38 private spawn transaction.
It selects the exact descriptor length from the header, recopies and revalidates
that header, and never reads an extension from a legacy descriptor. Version 1
(72 bytes) still yields startup version 2 (64 bytes) with an empty environment.
Version 2 (88 bytes) yields startup version 3 (80 bytes), with counted environment
entries, child-owned NUL-terminated strings and a null-terminated envp array.
Bootstrap/internal launches in `task.rs` also produce version 3, explicitly empty.
The C entry shim uses the updated dual-version validator. Rust accessors accept
both exact layouts without reading beyond a legacy record.

All ordinary in-tree spawn callers use the extended descriptor. Only named
compatibility tests retain legacy calls; old types, wrappers and kernel decoding
remain usable until independently reviewed API-001 cleanup at M47b. No call
numbers, register clobbers, grant ordering/rights, publication locks, lifecycle
rules or completion semantics change. The reference and both language libraries
were updated together under the continuing PAYLOAD-001 obligation.

`payloads/lib/environment.h` and `environment.rs` provide matching explicitly
owned C/Rust runtime instances. Each instance stores ordered NUL-terminated
entries in eager VM storage, grown geometrically from one page. Empty instances
allocate nothing. Lookup distinguishes missing from present empty. Replacement
retains position, insertion appends, removal preserves survivors, and missing
removal allocates nothing. Import rejects duplicates and malformed entries.
Names are ASCII identifiers, values arbitrary non-NUL bytes. All changes build
private replacement storage before committing, including C self-borrowed inputs;
errors preserve the original instance. Runtime import copies rather than taking
ownership of startup mappings. Clear/drop releases only runtime allocations.

C callers synchronize each shared instance and borrowed strings; Rust uses
shared/exclusive borrows and requires a lock for shared mutation. There is no
kernel dictionary or implicit process-global environ. Spawn helpers borrow the
selected current/replacement instance through return, including explicit empty.
Kernel validation remains mandatory regardless of runtime validation.

Init imports its explicitly empty startup environment and passes its instance
to every service launch/respawn. Existing JSONC configuration stays unchanged.
The shell imports its startup instance, exits unsuccessfully on import failure,
and passes that instance to external commands. Init retains delayed shell
respawn. Other programs need not allocate an instance just to accept startup.
M13a grammar, commands, status, history and fixed `/bin` lookup are unchanged.
Shell variables, exports, expansion and PATH remain M13c.

Rust payload builds now use static-library output, linking needed native runtime
and core objects with the existing C entry shim. Section garbage collection
removes unreachable archive sections. The old object-only approach depended on
low-level wrappers being inlined and could not link ordinary runtime functions.
This build change applies to every Rust payload, rather than only the new probe.

## Funding, validation and concurrency

The kernel snapshots the environment descriptor array and entry bytes using
existing fallible segmented storage. It validates names/NULs while scanning and
builds a separately funded name index containing pointers into the immutable
snapshot. An iterative bottom-up merge sort gives O(N log N) name comparisons,
without adversarial hash collisions or quadratic population scans. The run-head
array has one slot per address bit (64 here), sufficient for every addressable
population; it is not an entry limit. Name comparison uses sequential segment
cursors, including across page boundaries. Index and snapshot ownership chains
have iterative allocation-free destruction, independent of sorting links.

The descriptor array is dropped before index allocation; the index is dropped
before child construction/startup allocation. Child startup is written directly
from snapshot bytes, then snapshots are dropped before publication. At peak
there are two kernel/child string copies, rather than an extra intermediate
child buffer. All copying, sorting, allocation and destruction are preemptible,
with no environment lock across processes and no new global execution lock.
The existing commit remains the sole handle/child publication point. Every
failure unwinds private buffers and discards an unpublished child through the
existing reaper. Reaper-owned memory remains funded until quiescence.

Concrete native metadata sizes are 72 bytes per environment entry (128-byte slab
class) and 64 bytes per temporary index node (64-byte class). Each nonempty
snapshot string owns ceil(bytes/4072) frames: each segmented frame has a 24-byte
header. Descriptor staging uses ceil(16N/4072) frames. The index needs N funded
nodes plus its fixed 512-byte run-head array; it holds no string copy. Child
startup adds `80 + 8(argc+1) + 24*grants + 8(N+1) + argument_bytes+argc + B+N`
bytes before page rounding, with B total environment entry bytes. Page tables,
slab headers/rounding, task/ELF/completion ownership and runtime caller storage
are additional physically funded resources.

The 270-entry guest sample records separate baseline, index overlap, snapshot
and child overlap measurements in the qualification transcript. In the final
four-CPU run, free frames were 29256 / 28968 / 28972 / 28928 respectively;
commitments were 8 / 8 / 8 / 12 pages. Thus the index was released before the
child's startup commitment. These phase samples measure those ownership points,
not an assertion that every instruction's global high-water mark was sampled.
Concurrent attempts and other allocator users share the managed frame pool;
no quota, fairness, minimum-free reserve or pressure isolation is promised.

## Tests and remaining work

`just test-environment` runs the actual C runtime under ASan/UBSan with allocation
failure and explicit allocation recovery checks. LeakSanitizer is disabled under
the traced execution environment, as in the existing sanitizer targets.
`just qualify-m13b` drives actual C/Rust guest assertions on one/four CPUs:

- Ordered mutation/import, empty versus missing, non-UTF-8/equals values,
  invalid identifiers/duplicates/NUL, count/size/version/flags overflow/errors
  and invalid input mappings.
- Inherited/replacement/empty children and semaphore/endpoint-synchronized parent,
  child and sibling isolation; C-to-Rust and Rust-to-C transfer.
- Legacy C/Rust startup, including a 72-byte descriptor at a mapping boundary.
- Exhaustive environment-bearing spawn and C/Rust runtime allocation sweeps,
  including multipage values, preserving old state and rejecting failed-child
  execution. Recovery compares free frames, slab/live slots and commitments.
- A controlled preemptible reaper stall retains a failed child's funded mappings
  while another allocation fails, then verifies exact recovery after release.
- 270 entries spanning descriptor pages, 8193-byte values, a late duplicate,
  and concurrent independent large environments with repeated failed spawns.
- Inherited M12a process/grant/wait/reduction/real-exhaustion regressions and
  controlled termination/publication/registration races.

Formatting, configured Clippy, standalone runtime Clippy, core/host tests and
shell parser/history sanitizer tests are part of the handoff. Normal image,
interactive shell/utility, init/respawn and actual splash-version checks are
recorded with their executed results in the evidence directory.

The runtime deliberately uses linear lookup and copies the instance on mutation;
imports validate against preceding entries, so runtime import is quadratic in
entry count. Kernel duplicate validation is O(N log N). Snapshot storage reuses
the existing per-string page-backed segmented allocator, which wastes space on
small entries. These policies have no fixed count/byte ceiling and remain
fallible; no compact-storage/per-process memory-isolation claim is made.

The founder subsequently required three blocking debt items for M27:
[ENV-001](../qualification/debt/ENV-001.md) (runtime lookup),
[ENV-002](../qualification/debt/ENV-002.md) (runtime import), and
[ENV-003](../qualification/debt/ENV-003.md) (snapshot page overhead). All must be
resolved and independently verified before M27 acceptance. This schedule does
not change the M13b implementation or its acceptance criteria.

No debt is declared closed. PAYLOAD-001 maintenance is satisfied; API-001 remains
open for M47b. FS-002 remains due at M23; HANDLE-001 and ALLOC-002 remain due at M17.
The measured environment construction does not establish IPC payload pressure or
unacceptable handle-lookup costs that would activate their earlier deadlines.
Prior blocking FS/SHELL/ELF debt was independently resolved in accepted history.
No new blocking architectural conflict is known. Hardware testing is unverified
and intentionally deferred to M15 under the approved QEMU-only M13 schedule.
