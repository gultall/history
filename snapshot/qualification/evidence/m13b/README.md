# M13b implementation evidence

Submitted locally on `milestone_13b_dev`, accepted base
`68168950154993bc2915f53196d7bd4f17113d62` (`milestone_13a`). The branch already
contained four founder-approved planning commits, ending at `478d8de` with design
approval/implementation hold. The subsequent implementation assignment superseded
that hold. Implementation commits:

- `b8b1605`: extended native spawn/startup, owned C/Rust environments, init/shell
  propagation, ordinary caller migration and living ABI documentation.
- `0f01643`: native qualification, separate temporary index lifetime, Rust static
  library linking, configured runtime checks and implementation contracts.
- The subsequent evidence-only commit adds this record and captured results.

The [implementation contract](../../../docs/M13b-IMPLEMENTATION.md) describes
ownership, concurrency, validation, memory funding, compatibility, limitations
and debt. This is ready for independent review, not an acceptance report. No
integration, milestone tag or remote publication was performed.

## Executed checks

| Command | Observed result | Evidence |
| --- | --- | --- |
| `just test-environment` | PASS, actual C runtime ASan/UBSan and allocation-count recovery | `environment-host.log` |
| `just test` | PASS, 28 core tests and 41 Python tests | `core-host.log` |
| `just test-shell test-shell-history` | PASS, actual parser/expansion/history and rollback under sanitizers | `shell-unit.log` |
| `just fmt` | PASS, workspace and affected standalone Rust files | `fmt.log` |
| `just lint` | PASS, configured normal/qualification/subsystem kernel variants, core targets, standalone runtime Clippy, warnings denied | `lint.log` |
| `python3 tools/qualify_m13b.py --cpus 4` | PASS, QEMU exit 33 | `environment-cpu4.log/json` |
| `python3 tools/qualify_m13b.py --cpus 1 --no-build` | PASS, same image, QEMU exit 33 | `environment-cpu1.log/json` |
| `python3 tools/qualify_m13a.py --cpus 4` | PASS, built image, native command probe, interactive utilities/grammar/status/cwd/EOF/respawn, framebuffer checks | `shell-command.log`, `shell-serial.log`, `shell-result.json` |
| `python3 tools/qualify_init.py --cpus 1 --case arguments respawn_zero replacement_failure` | PASS for all three cases; last case is an expected fatal service replacement failure | `init-command.log`, `init-*-result.json`, serial/configuration captures |
| `python3 tools/qualify_m13a.py --cpus 4 --normal-smoke` | PASS, final normal full-system build and boot, default inventory, shell/commands and actual splash version pixels | `normal-build-smoke.log`, `default-serial.log`, `default-result.json`, `version-13b.png` |

Raw serial transcripts retain firmware CR characters and the specified prompt
trailing space. Git whitespace checking therefore flags those captured bytes;
the source/documentation diff passes whitespace checking. Logs were not trimmed
to make that check pass.

All results were inspected. The final normal image remains at `build/ponderosa.img`;
its hashes, version bytes and inventory are in `manifest.json`. The image and
kernel binaries are generated build artifacts, not committed evidence. The source
manifest refers to `0f01643`; this evidence-only addition changes no source.
Earlier environment runs were made against uncommitted changes based on
`b8b1605`; their JSON truthfully retains that HEAD/dirty state and binary hashes.
The source was then committed as `0f01643`. Later changes before normal tests
were documentation/safety comments and inclusion of runtime lint in the check
recipe, not behavioral changes to the environment implementation tested there.

Native guest assertions cover inherited/replacement/empty snapshots, ordered
mutation, C/Rust runtime transfer, synchronized parent/child/sibling isolation,
legacy startup and a descriptor ending at a mapping boundary, invalid names/NUL/
duplicates/counts/versions/mappings, multipage values and descriptor populations,
concurrent large environments, repeated failed construction, every allocation
site in an environment-bearing spawn, C/Rust mutation funding failures and no
failed-child execution. A controlled reaper stall proves that another failed
allocation unwinds correctly while the first unpublished child still owns RAM.
Recovery checks compare free frames, slab/live slots and completed commitments
after reaper quiescence. Existing native process/grant/wait/real-exhaustion and
controlled cancellation/registration/publication regressions run in the same VM.

For 270 entries (one 8193-byte value), measured four-CPU free-frame samples are:
29256 baseline; 28968 index overlap; 28972 after index release; 28928 child
startup overlap. Entry/index metadata are 72/64 bytes, in 128/64-byte slab classes.
Commitment samples are 8/8/8/12 pages. These measurements show the specified
phases, not a claim to sample every instruction's high-water mark. Physical
admission is finite; per-process pressure isolation/fairness is not promised.

## Corrected initial attempts and scope limits

`initial-attempts/` retains the first guest fixture failures (an 8193-byte local
buffer exceeded the established one-page initial stack; a replacement-child check
incorrectly assumed only one entry during concurrency), the tuple-complexity
Clippy failure, and the sandbox QMP-start failure. The buffer is now static,
the child checks the required entry, accounting has a named structure, and the
QMP-driven tests ran successfully with sandbox escalation. No automatic approval
review rejected an action. LeakSanitizer cannot operate under tracing here;
ASan/UBSan run with `detect_leaks=0`, with separate explicit allocation counters.

Hardware validation is **unverified**, deferred to M15 by the approved QEMU-only
M13 subdivision. No unrelated comprehensive matrix was run. No command syntax
changed, so existing command metadata/manual definitions remain applicable.
The syscall reference and both language libraries were updated together.
No debt is declared closed or deferred: API-001 remains due at M47b; FS-002 at
M23; HANDLE-001/ALLOC-002 at M17 unless their earlier measured-pressure triggers
are reached. These tests did not establish such IPC/handle pressure. Linear
runtime lookup/full-copy mutation, quadratic runtime import duplicate checks and
per-string segmented snapshot page overhead are disclosed implementation limits.
There are no known unresolved acceptance blockers under the approved scope;
independent review/approval/integration/tagging/publication remain outstanding.


## Subsequent founder-directed debt schedule

After this handoff, the founder explicitly required blocking debt records for
[ENV-001](../../debt/ENV-001.md) (linear runtime lookup),
[ENV-002](../../debt/ENV-002.md) (quadratic runtime import), and
[ENV-003](../../debt/ENV-003.md) (snapshot page overhead). Each must be resolved
before M27 acceptance. The historical test results and source manifest above
remain unchanged; this follow-up records future acceptance gates and implements
no remedy. These deadlines do not add an M13b acceptance blocker.
