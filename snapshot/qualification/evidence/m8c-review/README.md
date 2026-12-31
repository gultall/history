# Independent M8c validation evidence

Reviewer execution against original submission 9af79c2 and corrected implementation
301d5ffae9e16f986962b94956e6e4160feff914. See MILESTONE_REVIEW.md for findings,
coverage, architectural verdict and the founder's explicit M8c QEMU-only exception.

- `fmt.log`, `lint.log`, `test.log`, `original-qualification.log`, `original-guest/`:
  independently reproduced original checks, all passed. Original one/four-CPU
  guest execution took 39.04/19.20 seconds, exit 33. These passes did not excuse
  the syscall-cleanup and unsafe-aliasing findings discovered in source review.
- `final-fmt.log`, `final-lint.log`, `final-test.log`, `final-qualification.log`,
  `final-guest/`: independently executed corrected checks. Formatting, configured
  Clippy variants, 16 Rust tests, 21 Python tests, and both required 128-MiB guest
  cases pass. One/four-CPU runs took 39.49/21.31 seconds, exit 33, exact final
  frame baselines 31223/31147. Four-CPU worker/VM overlap: 2.007/2.587.
- `wrappers.log`: successful standalone format and warnings-denied compile,
  with no diagnostics. Exact commands are in the review report.
- `build.log`, `normal-artifacts.json`: successful `just build` and SHA-256 of
  the normal kernel/image used by both demonstrations.
- `normal1/`, `normal4/`, `normal1-observer.log`, `normal4-observer.log`:
  successful normal guest demonstrations. Exact QEMU commands are in manifests;
  observer commands are in the review report. `normal4/*.png` are lossless
  conversions of QMP captures, independently viewed for guest splash and reports.
- `pixels.json`: 307200 checked boot-summary pixels, zero mismatches. This checks
  boot rows; later report rows were visually inspected and required in serial.
- `source-fingerprints.json`: final executable inputs; source did not change
  during final qualification or normal demonstrations. Dirty manifests include
  reviewer evidence/debt/report edits. The source commit was finalized while
  reviewer checks began; fingerprints disambiguate those metadata differences.
- `base-refs.txt`: local master, fetched origin/master and peeled milestone_08b
  match the accepted base. Direct remote queries also verified that state.

Commands: `just fmt`, `just lint`, `just test`, `just qualify-m8c`, `just build`;
standalone wrapper checks, normal observer and framebuffer commands are recorded
in MILESTONE_REVIEW.md. Environment: Rust 1.99.0, Python 3.15.0, QEMU 11.1.3,
q35/multithreaded TCG, one/four CPUs, 128 MiB, repository-pinned OVMF/Limine.

Implementation-agent red/green evidence resides separately in
`qualification/evidence/m8c-corrections/`. The reviewer inspected its red failure
but does not claim to have executed that run. No physical test was executed.
Remote publication is recorded separately after verification, never inferred
from a local test, report, commit or tag.
