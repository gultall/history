# Independent M13c validation — 2026-11-15

Reviewed source: `f6a0b8dfd42800ae7f989c00fa5ecd4a07aae633`, based on
`5aafad5d6e6e589b9a99fbf99b6c18a44235b919`. Runtime is unchanged from
`6daf83e`. No implementation edits were made during review.

Environment: Rust 1.99.0, Clang 23.1.5, QEMU 11.1.3; pinned OVMF;
q35, qemu64 with NX/FXSR/SSE/SSE2, multithreaded TCG, 128 MiB RAM,
one/four vCPUs. Guest harnesses provide real virtio keyboard transitions and
observe guest serial/framebuffer output. They do not implement shell behavior.

Independently executed commands:

- `just --tempdir /tmp test-shell test-shell-variables test-shell-history test-environment test`
  — passed actual C modules under ASan/UBSan, all injected transaction allocation
  failures and cleanup checks, 28 Rust core tests, 41 Python tests (`host.log`).
- `just --tempdir /tmp fmt lint` — passed configured formatting, payload builds,
  standalone runtime lint and kernel feature matrix (`lint.log`).
- `python3 tools/qualify_m13c.py` — built the full image; confined launch failed
  to create QMP socket. Retried the same built image with local socket permission
  using `python3 tools/qualify_m13c.py --no-build` (one/four CPUs).
- `python3 tools/qualify_m13a.py --cpus 4 --no-build` — passed native command
  probe and interactive regression (`regression-4.log`, result and run log).
- `python3 /tmp/m13c_extra.py` — passed reviewer-written additional cases;
  retained here as `extra.py`, with guest transcript and result. Covers local-only
  PATH (lookup works while child printenv reports absent), trailing empty PATH
  component versus absent cwd search, quoted empty word boundaries, ordered
  repeated assignments, empty HOME failing without cwd mutation, and `--`.

ASan/UBSan ran with LeakSanitizer disabled under tracing, as specified by the
existing recipes. Explicit live-allocation accounting verifies recovery.
The initial confined Git fetch also required permission to write `.git/FETCH_HEAD`;
permitted fetch succeeded and confirmed origin/master equals the recorded base.
No automatic approval rejection occurred.

`guest-source.json` binds the test image and runtime artifacts to the reviewed
commit. Its kernel/shell/printenv hashes match the implementation evidence;
filesystem-image bytes vary with packaging metadata. Review evidence is additive
and does not change runtime source. Final normal-image evidence is recorded
separately after rebuilding without optional shell probes.

Physical hardware was not run: the approved M13c contract is QEMU-only; M14 owns
ThinkPad integration. Unchanged historical memory, device fault, process
exhaustion and RTC transition matrices were not repeated. Source inspection,
focused runtime rollback, nested real environment spawns, existing shell
regression and normal services cover the affected boundaries.

Final results: both M13c CPU runs passed (`console-1/4` logs and results).
`guest-run.log` records completion. Exact version glyph checks passed in both
runs; `version-1.png` was independently viewed and reads Milestone 13c.
`python3 tools/qualify_m13a.py --normal-smoke --cpus 4` rebuilt without optional
probes and passed normal services, file I/O, shell status, clock and version
(`normal-run.log`, `normal-4.log`, result and version screenshot).
`normal-source.json` records final normal artifact hashes. No mandatory check
remains unverified.
