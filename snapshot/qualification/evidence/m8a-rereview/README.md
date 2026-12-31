# Independent M8a re-review evidence

Reviewed submission: 7f4c943; executable/configuration source ef6356f.
Accepted base: fdceea44afd87324365a25c04cf788c2de44284a.
See ../../../MILESTONE_REVIEW.md for the acceptance verdict, exact commands,
coverage, resolved findings and publication procedure.

- checks.log: independent `just fmt lint test`, all passing.
- q1/q4.log, cpu1/cpu4-ram128.log/json, qualification1/4-manifest.json:
  independent one/four-CPU 128 MiB qualification, exits 33, all checks passing.
- build.log: independent complete normal image build.
- normal1/4.log, corresponding serial logs and manifests: independent normal
  guest demonstrations. QEMU commands and artifact hashes are in the manifests.
- normal1/4-framebuffer.png, normal4-splash.png: lossless conversion of QMP
  captures; four-CPU console and splash visually inspected.
- framebuffer-check.json: exact boot-summary pixel comparison, all 307200 match.
- source-state.json: all 64 implementation fingerprints independently verified
  before/after runs, reviewed commit, clean initial tracked diff and prior tag refs.
- Separate payload rustfmt check and warnings-denied freestanding Rust wrapper
  compilation passed without output; exact commands are in the report.

No production or test implementation was modified by this reviewer. Source-dirty
manifest flags reflect untracked evidence. Raw guest logs preserve original bytes.
The developer's negative descriptor experiment was inspected, not rerun. Prior
independent review evidence remains in ../m8a-review; current runs supersede the
changed behavior's old qualification. No ThinkPad run is claimed; the prior review
records the founder's explicit M8a QEMU-only exception.

This evidence was recorded before publication. The final reviewer handoff records
actual publication identifiers/results separately without changing the tagged report.
