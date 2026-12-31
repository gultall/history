# PAYLOAD-001: assembly-only test payloads lack C/Rust syscall wrappers

Status: resolved by independent review (2026-11-09), implementation through
79250b9f2a8114287066f026b2a5b6be0076d497. The founder authorized subsequent
publication as `fix_payload_001`; the review handoff records its result. Original
finding and submitted evidence are retained below.

Accountability: Codex implementation agent (self-reported finding against its
test-payload implementation).

Affected subsystem: user-mode qualification payloads under `payloads/` and their
build integration in `tools/gultall.py`.

## Finding and consequences

Current payload sources (`print.S`, `tests.S`, `vm.S`, `demand.S`, and `threads.S`)
are assembly, and the payload builder compiles these assembly sources directly.
Tests manually encode syscall numbers, argument registers, and result handling;
for example, `threads.S` repeats these sequences throughout its thread and mutex
qualification cases. The implementation agent has not provided a minimal syscall
wrapper library or a supported build path for writing these tests in C or Rust.
This makes higher-level test logic harder to write and maintain and duplicates
knowledge of the syscall ABI across tests.

## Required remedy and scope

Provide a minimal Gultall syscall wrapper library usable from both freestanding C
and `no_std` Rust, with build integration and small example qualification payloads
in each language. Shared low-level stubs with language bindings or separate thin
wrappers are both acceptable. Document syscall numbers, argument/result types,
descriptor layouts, register and memory clobbers, error returns, and any unsafe
Rust calling obligations against the existing Gultall ABI. Include only the minimal
entry/link support needed to run these payloads.

Deliver a living Markdown syscall reference covering every Gultall syscall, not
only those used by the example payloads. For each syscall, document:

- Its name, syscall number, and purpose.
- Every input, its meaning and type, and the register or memory location used to
  pass it, including pointed-to descriptor fields and their layouts.
- Every output, its meaning and type, and the register or memory location where
  it is returned or written; explicitly identify calls that do not return.
- Every possible error code, its symbolic name and numeric value, how it is
  returned, and the specific conditions that cause it. Explicitly state when a
  syscall cannot return an error.

Keep this reference in the repository and update it alongside syscall additions
or changes to the ABI, semantics, or error behavior. It must describe the actual
kernel contract and remain consistent with the C and Rust wrappers.

This does not require a full libc, a general-purpose Rust library, a standard
library port, an allocator, or migration of every existing assembly test.
Assembly remains appropriate for tests that deliberately exercise machine-level
entry behavior or register state.

## Deferral and resolution condition

Deferral is acceptable because existing assembly payloads still exercise the
kernel ABI; this finding concerns test authoring and maintenance, not a demonstrated
kernel correctness failure. Resolve before the next expansion of higher-level
syscall qualification payloads, so new test logic can be authored in either C or
Rust without hand-writing syscall sequences.

Closure requires reproducible build/run instructions and representative payloads
in both languages that invoke production Gultall syscalls through the wrappers,
check successful results and expected error returns, and run through the existing
qualification harness. Closure also requires the living Markdown reference with
complete per-syscall input, output, and error coverage. Independent review must
verify the reference against the kernel implementation, wrapper ABI correctness,
and the observed results before marking this debt resolved.

PAYLOAD-001 can be closed once these first versions of the Markdown reference,
C/Rust syscall libraries, and payload programs are delivered and independently
validated against the syscalls present at closure. Future syscall development
does not keep this finding open. Ongoing maintenance is a standing implementation
and review obligation recorded in `IMPL_AGENT.md` and `REVIEW_AGENT.md`: every
new or modified syscall must have corresponding reference and C/Rust library
updates in the same change.

## Implementation submitted (2026-11-09)

Initial reference and both wrapper libraries and example programs are delivered
on `payload_001_dev`; see [authoring instructions](../../payloads/README.md),
[syscall reference](../../docs/SYSCALLS.md), and
[implementation evidence](../evidence/payload-001/README.md).
Both language payloads passed the existing qualification harness on 1 and 4
CPUs with 128 MiB. Status remains open pending the independent validation
required above; implementation evidence does not constitute debt closure.

## Independent resolution

The reviewer compared all 14 production syscall contracts and both language
bindings with kernel dispatch, descriptor parsing, VM validation and entry/return
code. Register/result layouts, clobbers, errors, nonreturning calls and unsafe
memory/lifetime obligations agree. Independent qualification on 1/4 CPUs at
128 MiB and 2 CPUs at 512 MiB executed both real language examples, checked
success and ordinary error returns, and restored exact frame baselines. The
complete C migration retained the existing guest assertions and machine probes;
the normal C image preserved commitment, sparse VM, mutex and A/B/C demonstrations.
Writable data/bss linker rejection was independently exercised.

See `MILESTONE_REVIEW.md` and `qualification/evidence/payload-review/` for commands,
results and scope. The initial-delivery closure condition is satisfied. Future
syscall changes remain subject to the standing documentation, both-library and
focused-coverage obligations in IMPL_AGENT.md and REVIEW_AGENT.md. No physical
hardware validation or remote publication is claimed.
