# Initial independent M13a findings

Reviewed submission: `06d20392d6dfcd443e229b037d044e87b324cdb7`.
These findings were returned to a separate implementation agent for local correction.
The reviewer did not implement the corrections.

## R13A-01 — cmp mistakes short reads for EOF (blocking)

`payloads/commands/cmp.c`, initial lines 19–36, compares the lengths of two
individual call-29 reads and reports EOF whenever they differ. The established
read contract explicitly permits a positive committed prefix before a later
error (`docs/SYSCALLS.md:470`, `kernel/src/filesystem.rs:412`). A positive short
read does not establish EOF. This can falsely report different contents and can
hide a later read error behind status 1 instead of required status 2.

The reviewer compiled the actual utility with its existing syscall-test adapter.
`cmp_review.c` supplies equal eight-byte inputs with first reads of three/eight
bytes: observed status 1 rather than 0, with only two reads. Its read-error mode
adds an error on the next read of the first input: observed 1 rather than 2,
again without attempting that read. This is a controlled unit reproduction of
the documented interface, not a claim that QEMU injected this failure.

Required correction: compare independent buffered prefixes or fill bounded
blocks until zero/error, preserving positional offsets and first-difference
reporting; test asymmetric short reads, true EOF and late errors. Do not add a
file-size ceiling or read the whole file into memory.

## R13A-02 — cmp maps output failure to difference status (blocking)

The initial final `return finish(status)` invokes the common helper which
converts failed console output to status 1. M13a requires cmp status 2 for errors.
The reviewer supplied differing inputs and a zero console-write result (allowed
by call 0); observed 1 rather than 2. This misclassifies an output failure as a
successful difference report. Keep the correction local to cmp's error policy
and cover zero/negative output results plus handle cleanup.

Reproducer commands (each failing case intentionally exits 1):

```sh
clang -DPONDEROSA_SYSCALL_TEST -Dpayload_main=utility_main -c payloads/commands/cmp.c -o /tmp/m13a-cmp.o
clang -DPONDEROSA_SYSCALL_TEST qualification/evidence/m13a-review/cmp_review.c /tmp/m13a-cmp.o -o /tmp/m13a-cmp-review
/tmp/m13a-cmp-review
/tmp/m13a-cmp-review read-error
/tmp/m13a-cmp-review output
```

Initial results are retained in `cmp-short-read.log`, `cmp-read-error.log` and
`cmp-output-error.log`. The final report records correction review and reruns.

Nonblocking documentation observation: the startup section of
`docs/M13a-IMPLEMENTATION.md` still calls SHELL-002 unimplemented despite the
later submitted history implementation. Reconcile that stale present-tense claim.

## R13A-03 — invalid binary RTC year becomes a valid date (blocking)

`core/src/civil.rs::rtc_epoch` decodes the year/century fields and validates only
their combined value. A binary year field of 150 with century 19 is interpreted
as 2050 instead of rejected. The RTC year field represents 0–99; accepting a
malformed source as a valid date violates M13a's invalid-source requirement.
The actual decoder returned `Some(2524608000)` for
`[0,0,0,1,1,150,19,6,128]` (second/minute/hour/day/month/year/century/B/D).
See `rtc-invalid-year.log`. This is an actual-source host reproduction, not
physical RTC evidence. Require per-field validation before combining the year,
focused binary boundary/invalid vectors, and independent final clock revalidation.
