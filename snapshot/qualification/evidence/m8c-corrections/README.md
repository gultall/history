# M8c implementation corrections requested by independent review

R8C-01: the production syscall boundary omitted the documented retirement drain.
R8C-02: whole-`BatchData` references aliased fields with independent lock owners.
Both are corrected on local `milestone_08c_dev`; acceptance remains the reviewer's
responsibility. The reviewer did not author the corrections.

## Red regression

`python3 tools/ponderosa.py qualify --single --cpus 1 --ram 128` ran with the new
resident ring-3 create/close test but the original missing-drain dispatcher and
original batch access implementation. It exited 35 after a guest assertion:
31003 free frames versus the 31195-frame baseline, a loss of 192 frames after
64 extended queue create/close pairs. The assertion precedes child exit and
any explicit test cleanup. `red/` records the actual command, failed result,
guest transcript and build/run output. This is the intended regression failure,
not a passing qualification result. The top-level qualification manifest is
not included for that failed run because the tool retained an earlier manifest.

## Green qualification

After restoring the syscall drain and correcting shared-phase batch field
accesses, the following commands ran successfully:

- `just fmt`.
- `just lint`: payload builds and all configured host/kernel Clippy variants.
- `just test`: 16 Rust core tests, 21 Python tests.
- `just qualify-m8c`: one/four CPUs, 128 MiB; both exit 33.

`checks.log` and `green/` preserve outputs, per-run commands/results and the final
manifest. The guest executes the repeated-close/queued-grant regression and the
new stage-9 pending-output/neighbor-table-mutation case, plus all inherited M8c,
M8b, M8a, synchronization, VM, OOM, retirement and SMP checks. Both new evidence
lines are mandatory in the host validator. Normal image demonstrations are left
to the independent reviewer; no physical qualification is claimed here.

The manifests report the pre-correction commit and dirty tree because these runs
preceded the correction commit. `source-fingerprints.json` binds executable
source inputs to the committed correction contents; subsequent edits contain
only documentation/evidence. Both corrections preserve the documented syscall
ABI and errors, so the reference and C/Rust wrappers need no edits. The C test
uses existing public wrappers and inherited Rust binding coverage still passes.
