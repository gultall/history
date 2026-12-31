# M7 implementation evidence

Implementation evidence, not independent acceptance. The authoritative handoff is
[the root report](../../../MILESTONE_HANDOFF.md); contracts and reproduction are
[in M7-IMPLEMENTATION.md](../../../docs/M7-IMPLEMENTATION.md).

Final guest qualifications `cpu1-ram128.{json,log}` and
`cpu4-ram128.{json,log}` both pass (QEMU exit 33). Their manifests preserve
commands, tool/platform pins, kernel/image hashes, revision and dirty state.
The final two qualification runs used identical kernel ELF SHA256
`1efb06070372cf5b2e0a01ae8d422d2e45f3e58d432b4a2d4e81cc77fd9c0a33`.
The one-CPU build predates the commit of its bounded-release source refinement;
its executable source content matches `1751cfe`, which the subsequent four-CPU
build also exercises. `source-state.json` binds executable source content to the
submitted implementation; later changes are capture-only tooling and documentation.
Dirty evidence flags reflect work/evidence in progress, not accepted history.

`lint.log`, `test.log`, `capture-tests.log`, `wrapper-checks.json` and
`normal-build.log` preserve the actually executed checks. `normal4` contains
a complete normal-image splash and console capture with CPU/RAM, prior VM/mutex
reports, new semaphore progress/result and A/B/C; `normal4-pixels.json` passes
all 245760 boot-summary pixels. `normal1` passes normal serial checks and visibly
shows the new result, but its boot-summary pixel check fails because continuous
B/C output wrapped the circular log. Do not use that capture as boot-row evidence.

Original PPM files were losslessly converted to PNG for storage and visual
inspection, checking identical RGB bytes; `png-conversion.json` preserves both
hashes. Demo manifests/pixel-check command lines retain original PPM names. To
recheck normal4 pixels, convert its PNG to PPM and run the recorded checker, or
produce a fresh capture with the documented command.

Initial failures: `initial-parking-timeout.log` records the fixed IF-clear test
hook timeout; the original failed serial/JSON were overwritten by final passing
qualification and are not represented as retained here. `normal1-initial-timeout`
and its command log preserve real halfway progress followed by the old 45-second
capture limit. The final normal1 capture uses the corrected 90-second observation
budget. An early capture concurrent with a rebuild was invalid and discarded.
No failed or invalid run is counted as a passing observation.

No physical ThinkPad validation, independent acceptance, integration, tagging or
publication is established by these artifacts. All development commits stay local.
