# M11c corrective implementation evidence

Local branch `milestone_11c_dev`; accepted base `ed17e02c168d22626f9afe6c4aacfb15bd3fd7c8`.
Previously reviewed implementation `6c0b7c3`, review record `9d9d144` and the
founder-confirmed five-file scrolling patch are preserved. This directory adds
new evidence; it does not replace the historical `m11c` or `m11c-review` results.
Independent acceptance and finding disposition remain the reviewer's responsibility.

## R11C-01: composed failure recovery

The `lost:` path reset `discard` even when allocation failure had established an
obligation to discard through Enter. Recovery now clears only pending report/text;
synchronization still restores held keys and resets lock history. An observed
Enter alone clears discard. A lost Enter is conservatively not counted.

`tools/keyboard_failure_test.c` executes the actual consumer through mocked syscall
boundaries, with Address/UB sanitizers. It rejects 8192-byte growth after 4097 taps,
then exercises EOVERFLOW or a wrong-source report, another overflow, snapshot-held
Shift/Caps/Num, key transitions while discarding, an observed Enter, a subsequent
`A7` line, successful 4100-byte growth and exact allocation cleanup. Neither a
suffix nor an extra empty line may appear. `checks/consumer-before.log` shows this
same test rejecting the original reset restored in a temporary copy. The corrected
consumer passes (`consumer-after.log` and the final `test.log`). This host probe
is state-machine evidence, not a substitute for driver integration.

The real-keyboard harness now pauses the consumer after its actual allocation
failure, overflows its actual subscription using QMP down/up transitions, holds
Shift/lock keys across resynchronization, and releases the barrier with reader 2.
`Ba` remains suppressed through Enter; a completion checkpoint prevents observing
the screen before that boundary was processed. Subsequent 4100-character growth,
separate partial-report loss, held-key/lock recovery (`AaA7`), disappearance and
surviving-reader progress still run. Negative host validator tests reject missing,
duplicate or incomplete recovery evidence. Guest frame/slab cleanup remains exact.
The checkpoint is qualification-only; no new production ABI is introduced.

## R11C-02: measured console cost and continuation

At the original byte-copy timeout, GDB stopped the driver at panic before emergency
output changed the console. `diagnosis/gdb.log` identifies queued demand worker
1897, label J, saved RIP `framebuffer::write + 176`. Its process's page tables were
walked through the shared direct map to inspect its saved stack: symbol candidates
include console formatting, `Space::demand_page_locked` and `page_fault_dispatch`.
This scan is explicitly not a stack unwind. The shared output was unlocked, with
an unfinished scroll at text row 49 and copy position `(592,276)`. Together with
fault progress through 16 pages and the driver's demand wait, this establishes
slow diagnostic continuation during scrolling, not a demonstrated VM corruption.
The production demand diagnostic runs before returning from the locked VM operation.

The diagnostic clone used the reviewed source plus the preserved scrolling patch;
only the consumer's already-corrected discard behavior differed from the review,
and no keyboard consumer is launched in this inherited configuration. The commands
and debugger helpers are retained. Two initial saved-context inspection attempts
are preserved as `initial-*` and `second-*`; they failed respectively on Rust's
atomic wrapper and on interpreting a process-private virtual stack in the driver's
root. The final walk uses the worker's root and succeeds. A redundant GDB print of
an atomic as a pointer still reports an error; it does not affect that inspection.
An initial normal-image diagnostic launch was stopped without a guest result;
`ponderosa.py build --qualification` does not select the qualification kernel, so the
actual diagnostic image was built with `ponderosa.build(qualification=True)`.

`benchmark/` records a quiescent one-CPU, 1280x800x32 boot measurement: warm the
console to its bottom, then time eight scrolling newlines using ordered TSC reads.
The temporary instrumentation is retained as a patch and is absent from submitted
source. All variants copy the same visible area with the same bounded lock steps:

| Copy path | TSC units, eight lines | Relative to original |
| --- | ---: | ---: |
| Reviewed volatile bytes | 353128300 | 1.00 |
| Intermediate aligned volatile words | 85549640 | 0.242 |
| Final aligned REP MOVSQ spans | 27876900 | 0.079 |

The final measured copy is about 12.7 times faster than the original in this QEMU
configuration. TSC units are local comparative measurements, not a physical-display
or portable latency guarantee. The first wider-access candidate passed one-CPU
preservation but still failed four-CPU demand qualification; those exploratory
logs/results are retained. The final copy removes that failure without adjusting
any deadline, skipping output, suppressing scrolling or omitting a workload.

`Surface::copy_span` defaults to bounded forward byte copies; the x86 device uses
aligned REP MOVSQ with volatile byte fallback/tails. Every normal lock scope still
covers at most one 12x16 cell, including clipped right-edge spans. Direction,
source/destination order, mapping bounds and inline-assembly effects are documented.
No allocation, shadow screen, cache-policy change or new lock-order edge is added.
Renderer tests cover repeated scrolls, interleaved output, clipped cells, one-row
screens, 16/24/32-bit formats, odd pitches, padding and incomplete bottom rows.

## Final executed validation and provenance

Final results and commands are in `checks/`, `preservation/` and `keyboard/`.

| Check actually executed on final executable source | Result |
| --- | --- |
| `just test` | PASS: 21 Rust / 31 Python, including sanitizer and negative validator cases |
| `just fmt`; standalone Rust wrapper formatting | PASS |
| `just lint` | PASS: core, all six kernel variants, C/Rust qualification payloads |
| Inherited preservation, 1 CPU | PASS, exit 33, 46.896 s |
| Inherited preservation, 4 CPUs | PASS, exit 33, 26.825 s; vCPU/VM overlap 2.002/2.555 |
| Real keyboard focused qualification, 1/4 CPUs | PASS, exit 33, 34.094/34.213 s |
| Normal build and keyboard/framebuffer demos, 1/4 CPUs | PASS, 8.347/8.346 s; host terminates after observation |
| Normal four-CPU boot without keyboards | PASS, 7.277 s; visible zero count/error |

Actual final captures visually inspected: focused-cpu1/allocation-loss-boundary.png
(no rejected suffix), focused-cpu4/recovered-line.png (long-line scrolling and
`AaA7`), normal-cpu4/editing.png (`hello`, `AC`, finite workload completion), and
normal-cpu4-absent/no-keyboard.png (zero count/error). All captures also underwent
the harness's actual-font and pre-Enter pixel assertions.


Source fingerprints are in `source-sha256.json`; `source-state.json` identifies
the corrected code commit and the qualification ELF hash. The final handoff
records the observed results and elapsed times. Normal images and qualification
images share a path, so runs/builds were sequential and outputs archived before
subsequent builds could overwrite them. The last image is normal Ponderosa.

The successful four-CPU preservation manifest predates the REP commit and reports
parent `3a00775` plus a dirty tree. It executed the final REP source; its exact
release ELF hash is recorded and compared with the rebuilt corrected-commit
qualification ELF. The one-CPU final run identifies the corrected code commit.
Only evidence/documentation subsequently change. Focused/normal run manifests
identify that code commit and record image/consumer/firmware hashes. Full source
fingerprints include the framebuffer inputs omitted by the older focused manifest.

Historical circular-console evidence cannot qualify the scrolling addition, and
previous consumer failure tests did not cover failure composition. Corrected
consumer and console evidence is supplied here. Accepted M11b queue/lifetime tests
remain applicable to unchanged source; inherited preservation reruns cover their
integration. No unrelated comprehensive hardware matrix was rerun.

Captured PNGs are lossless conversions of actual QMP P6 screendumps; decoded text
comes from the actual font. Pre-Enter pixel equality and post-Enter glyph checks
remain harness assertions. Raw PPM hashes are retained alongside the PNGs; raw
captures remain in `build/m11c`. Raw serial firmware CR/ANSI bytes and reproduction
patch context are retained verbatim and excluded from source whitespace checks.

The first focused launch could not bind its local QMP socket under the sandbox;
it produced no guest result. The same image was rerun with local-socket access.
No ThinkPad execution is claimed. The approved M11–M14 schedule is QEMU-only, with
physical integration at M15. Existing US-ASCII/source/transport-loss limitations
and debt deadlines remain unchanged. No finding or debt is independently closed.

## Reproducing the diagnostic clone and benchmark

Create an isolated local clone in `/tmp/m11c-scroll-diagnosis`; retain the working
milestone branch in the primary checkout. In that clone, restore the five scrolling
files from review commit `9d9d144` and apply
`qualification/evidence/m11c-review/submitted-scrolling.patch` to reproduce the
original byte-copy implementation. Build with:

```
PYTHONPATH=tools python3 -c 'import ponderosa; ponderosa.build(qualification=True)'
```

Run `diagnosis/run.py` from the primary checkout; it targets that clone's image
and debug ELF. Its final saved-task helper is `diagnosis/tasks.py`. Debugger stops
before emergency output/exit, then the host terminates the diagnostic VM; this is
a captured original guest assertion, not a passing preservation result.

For comparative boot cost, apply `benchmark/instrumentation.patch` in the clone,
build normal Ponderosa, and run `benchmark/run.py NAME` from the clone's working
directory. For the final variant, restore core/kernel framebuffer sources from
`b0dcfa6` before applying the same instrumentation. The original/intermediate
measurements were in the primary checkout before their respective implementation
commits; the final REP measurement was in this isolated clone. No instrumentation
remains in submitted production source. These measurements do not substitute for
the separately executed final preservation runs.
