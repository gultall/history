# M13b independent review evidence

Reviewed source: `164711a54efd8036a228dda2e7ae5ff81adda64e`, local
`milestone_13b_dev`; accepted base `68168950154993bc2915f53196d7bd4f17113d62`.
No production or test source was changed during this review. Dirty flags in
new guest manifests reflect this evidence directory, later joined by the report.

Environment: Linux x86-64, Rust 1.99.0, Clang 23.1.5, QEMU 11.1.3,
OVMF `/usr/share/edk2/ovmf/OVMF_CODE.fd`, q35, multithreaded TCG, 128 MiB.
Exact environment guest commands, image/kernel/firmware hashes and exit statuses
are in cpu1.json and cpu4.json. Other guest drivers use the same platform with
virtio keyboard/QMP observation. No physical hardware execution is claimed.

| Independently executed command | Result and evidence |
| --- | --- |
| `just --tempdir /tmp test test-environment test-shell test-shell-history fmt` | PASS: 28 Rust, 41 Python tests; C environment/parser/history sanitizers; formatting; host.log |
| `python3 tools/qualify_m13b.py --cpus 1` | PASS: exit 33, all environment/process checks; guest-command.log, cpu1.log/json/stderr |
| `python3 tools/qualify_m13b.py --cpus 4 --no-build` | PASS: same image, exit 33, SMP and controlled races; guest-cpu4-command.log, cpu4.log/json/stderr |
| `just --tempdir /tmp lint` | PASS: configured variants and standalone runtime; lint.log |
| `python3 tools/qualify_m13a.py --cpus 4` | Image built; confined QMP startup failed before guest test; shell-sandbox-attempt.log |
| `python3 tools/qualify_m13a.py --cpus 4 --no-build` | PASS with local QMP access; shell-command.log, shell-result.json, shell-serial.log |
| `python3 tools/qualify_init.py --cpus 1 --case arguments respawn_zero replacement_failure` | PASS all three; init-command.log and init-*-configuration/result/serial files |
| `python3 tools/qualify_m13a.py --cpus 4 --normal-smoke` | PASS: final normal build, inventory, boot, shell, filesystem and clock display; normal-command.log, normal-result.json, normal-serial.log |
| `git diff --check master -- ':!qualification/evidence'` | PASS: source/documentation whitespace; captured serial retains firmware CR and prompt spaces |

ASan/UBSan use detect_leaks=0 as configured for tracing; explicit live-allocation
counters and guest frame/slab-slot/commitment checks validate recovery. The
replacement_failure boot intentionally observes fatal service-spawn failure.
Expected user-fault probes in process tests are checked outcomes, not hidden failures.

Actual final framebuffer captures are retained as version-13b.png and
normal-console.png (lossless conversions from QMP PPM). The reviewer visually
inspected the splash; the harness also checks exact label glyphs. Authoritative
config/version.jsonc and build/version.jsonc were compared byte-for-byte, both
identify Milestone 13b, and build/version.rs derives that label. Packaging source
includes those same bytes at /etc/version.jsonc. manifest.json records final
source and normal artifact hashes. No test image remains as the normal image.

The 270-entry four-CPU measurement reproduces free-frame values 29256 baseline,
28968 at index overlap, 28972 after index release and 28928 with child startup.
These samples establish phase overlap and the ENV-003 baseline, not continuous
peak sampling. Frame/slab-slot/commitment recovery assertions run after quiescence.

No full unrelated historical suite or physical test was repeated. The approved
M13b acceptance scope is covered by native environment tests, affected process
regressions, real init/shell boots and normal-image verification. See the root
MILESTONE_REVIEW.md for findings, architectural disposition and acceptance.
Publication confirmation belongs in the separate final reviewer handoff.
