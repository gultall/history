# M15e corrective evidence

This archive preserves corrective execution separately from the rejected
submission and independent review evidence. No acceptance or physical validation
is claimed. Finding analysis is in `docs/M15e-CORRECTIONS.md`.

`dabed6f/` records a clean-tree three-profile qualification against that exact
corrective checkpoint: one CPU/virtio, four CPUs/PS/2 without HPET, and normal
four-CPU/virtio. All passed. Each profile retains actual result JSON, image/kernel/
firmware hashes, QEMU command, command transcript and losslessly compressed serial
logs and framebuffer captures. The log is the actual `just qualify-m15e` output.
The later pending-LED fixture strengthens this coverage; these results are not
relabeled as having run that additional barrier.

`validator-input.log.gz` is the real input-probe prefix from the subsequent
four-CPU PS/2 development run with both pending-LED barriers passing. Its actual
parent commit, dirty state, artifact hashes and runtime source hashes are in
`validator-input-origin.json`. This is a validation fixture, not a clean-tree
qualification claim. The host negative tests remove required boundary markers or
replace the final completed mask with stale mask 3, then require rejection. They
also reject the historical incomplete M15e transcript that the old checker
accepted and remove stale result files before failed builds/boots.

## Kernel-correction checkpoint results

Runtime/source checkpoint: `fc6f863eee2f6879048f4384888e51bbbbe71369`.
All three final milestone profiles and both process/IPC profiles record that
commit with `dirty=false`. Subsequent handoff changes contain only documentation
and evidence. `source.json` fingerprints 327 runtime/config/tool/build files;
all matched when that checkpoint was archived. A subsequent test-only change
restores consumption-only negative assertions; its fresh execution and source
fingerprint are recorded separately at final handoff. Production kernel/config
source is unchanged by that additional test check.

| Executed check | Result / evidence |
| --- | --- |
| `just qualify-m15e`: 1 CPU virtio, 4 CPU PS/2 without HPET, normal 4 CPU virtio | All PASS; `qualification.log`, `fc6f863/` |
| SMP native process API/grants/waits/publication rollback | PASS, QEMU exit 33; `process4.log`, `process/cpu4.*` |
| SMP IPC nested waits/cancellation/reclamation | PASS, QEMU exit 33; `ipc4.log`, `process/ipc-cpu4.*` |
| `cargo test -p ponderosa-core` | 47 PASS; `core.log` |
| `just test-manual-paging` | 24 host tests PASS; `host.log` |
| `just test-shell test-shell-history test-environment test-shell-variables` | All PASS, configured ASan/UBSan checks; `host.log` |
| Corrective evidence validator | 3 tests PASS, including historical incomplete evidence and missing/stale boundary negatives; `validator.log` |
| `just fmt`, `just lint` | PASS, configured all-targets/features including console-tests; `fmt.log`, `lint.log` |
| Prepared corrected normal USB wrapper, 2 CPU PS/2/no HPET | PASS, boot/version/pager/restoration/clock/environment; `usb.log`, `normal-usb/`, replay `usb_smoke.py` |
| Configured/packaged version and normal kernel hook exclusion | PASS; `hardware-artifact.json` |

The authority transcript has 19 passing native cases and two observed BLOCKED
readers. On PS/2 it also has two forced pending-controller-work revocations and
real ACK 3 -> 0 replacement sequences; these are mandatory checker assertions.
Console transcripts have five stale READ/SYNC handoffs with new-owner report
consumption, positive delegated READ withdrawal, failure/retry transitions, sole
and concurrent last-thread recovery while the VM reaper is blocked, launch/OFFER
allocation sweeps, zero-free-frame reclaim, real OOM rollback and exact recovery.
The expected UD2 fault is checked separately from fatal failures. Captures pass
version and restored-prompt/status-row pixel assertions. The normal profile uses
normal startup configuration and excludes private fixtures/hooks.

The final process commands were `python3 tools/qualify_m12a.py --cpus 4` and
`python3 tools/qualify_m12a.py --cpus 4 --ipc`, selected from the process/IPC
qualification paths. These and `just qualify-m15e` were serialized to avoid image
replacement races. The standalone USB replay adapts the preserved original
wrapper smoke only to use `build/m15e/thinkpad-corrected.img`; preparation used
`tools/flash_ponderosa.py`'s existing `usb_image()` and wrote no physical disk.
`hardware-artifact.json` pins both source volume and USB wrapper. Tool versions
are in `environment.json`; `manifest.json` hashes the archived evidence.

Shared retirement changes invalidate use of the previous submitted runtime's
console/process/reclamation qualification as proof of this corrected runtime.
The final profiles regenerate those results and artifact fingerprints. Host
manual/editor/environment logic is unchanged; its focused checks were rerun.
Historical original/reviewer evidence is preserved unchanged, including the
failing last-thread reproduction. No unrelated comprehensive suite or historical
M12d seat harness is claimed as run for these corrections.

## Remaining mandatory limitations


Physical validation of the changed lifecycle remains unavailable. The original
founder approval and VM-002 physical OOM exception are historical evidence, not
approval of this correction. QUAL-001 remains open and does not waive any current
mandatory authority test. Pointer delivery/compositor integration remain M16/M17.

## Latest preservation checkpoint and final handoff

`be8bd64/` and `final-qualification.log` record another clean three-profile
`just qualify-m15e` PASS against `be8bd64`, with consumption-only negative checks
preserved in the expanded input probe. Only cases testing grant publication have
a delegating manager/subscription. Other diagnostic children receive RAW-only
manager rights 16 and subscription rights 20; seat creation, subscription minting
and onward delegation must fail before the controlled race is admitted.

`final-source.json` fingerprints the latest 327 source/config/tool/build files
and records that the only difference from `fc6f863` is
`payloads/input_authority_probe.c`. All source hashes matched the final tree.
`final-fmt.log` and `final-validator.log` pass. Configured Clippy and core/host,
process/IPC and USB results above remain applicable: their production source is
unchanged. The latest normal kernel SHA-256 equals the USB-tested kernel exactly:
`fa9351095d777987b822ef0c619f41e18422fa339a739928489875a21ead21f8`.
The rebuilt source-volume hash changes with image packaging; each actual run's
JSON retains its actual artifact hash. The existing prepared USB wrapper remains
the boot-tested `fc6f863` artifact, not a claimed new physical image execution.
The final normal image again passes version/restored-prompt pixel assertions,
and its packaged version matches configuration with private hook strings absent.

No code changed after the latest clean runtime checkpoint. Final handoff commits
add only this report and archived execution/fingerprints. The original submission,
independent review, debt records and both earlier corrective execution checkpoints
remain intact. Physical validation/approval of the corrected lifecycle remains
mandatory and unavailable; no acceptance or publication is claimed.
