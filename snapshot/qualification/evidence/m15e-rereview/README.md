# Independent M15e corrective review evidence

Reviewed implementation: `d8cc9efae0b0c6e382221f6f7f4ab3dd8649bb75`.
Accepted base: `e3fa98d1b2a2c5e35402d22ec6977e1d49ea4ba1`.
Executed 2026-11-17 in `/ARCHIVE/checkout`. See environment.json for
platform/tool versions. Verdict: **blocked** on corrected ThinkPad physical
validation/approval; software findings R15E-01–03 are resolved. No publication.

## Commands and results

```sh
git fetch origin --tags
just qualify-m15e
just test-manual-paging test-shell test-shell-history test-environment test-shell-variables fmt
python3 -m unittest discover -s tools -p 'test_qualify_m15e.py'
cargo test -p ponderosa-core
python3 -m unittest discover -s tools -p 'test_version.py'
python3 tools/qualify_m12a.py --cpus 4
python3 tools/qualify_m12a.py --cpus 4 --ipc
just lint
python3 qualification/evidence/m15e-corrections/usb_smoke.py
just build
git diff --check
```

The focused Cargo/Python commands select affected tests from the wider project
recipes; they do not claim a complete `just test` or system-wide matrix run.
All listed checks completed successfully. The first combined process/IPC/lint/
build shell ended with status 143 after both guest regressions passed and lint
printed its first payload-build command. Its lint.log is retained as interrupted,
not passed; no cause or lint failure is inferred. The standalone `just lint`
retry completed with exit 0 (lint-retry.log); `just build` then completed with
exit 0 and restored normal artifacts. The normal integration run had already
completed before diagnostic process/IPC builds; final kernel hash equals that
normal run and the submitted USB-tested kernel.

Initial fetch was denied by the filesystem sandbox's read-only `.git/FETCH_HEAD`.
The authorized escalated fetch succeeded. QMP-based runs used an approved sandbox
override for local sockets. No automatic approval rejection or remote write
occurred. Process/IPC qualification ran without QMP. Builds were serialized;
host-only tests ran alongside the first milestone guest matrix. USB smoke uses
the separate prepared wrapper, not a concurrently rebuilt image.

## Evidence inventory

- qualification.log and 1-virtio/, 4-ps2/, normal-4-virtio/: actual full matrix,
  commands, emulator arguments, result JSON, artifact hashes, serial and pixels.
  Each milestone result records reviewed HEAD and a clean source tree.
- process.log, ipc.log and process/: native SMP process/IPC checks, exit 33,
  clean-source result JSON and raw guest transcripts.
- core.log.gz: 47 core tests. host.log: 24 manual/input/init/pager tests, four
  sanitizer-backed shell/history/environment suites, formatting, three corrective
  evidence-validator tests. version.log: two version tests. Configured sanitizer
  settings are preserved; no extra LeakSanitizer run is claimed.
- usb.log and normal-usb/: independent execution of the exact existing corrected
  normal USB wrapper on two CPUs, PS/2, without HPET. Boot, version, manual pager,
  restored prompt, clock and environment passed. Image SHA-256 is
  `66de3d0baa2a71baa41d95573a115c1f71d78ea3790ac8003fc0bc542d3b9816`.
- final-artifacts.json: final normal image/kernel and version fingerprints,
  packaged/source version equality and absence of diagnostic hook strings.
- verification.json: all 176 submitted corrective archive hashes and 327 final
  source hashes independently match; no mismatch was ignored.
- changed-files.txt/corrective-files.txt: full base-to-submission and corrective
  change inventories. previous-review.md preserves the superseded rejected review.

PPM captures and serial logs are losslessly gzip-compressed. The reviewer visually
inspected the newly captured normal version splash and restored-man frame in
addition to executed pixel assertions. Current kernel/source/packaged label is
Milestone 15e. manifest.json fingerprints this archive, excluding itself.

## Scope and limits

The new controlled tests operate on real kernel/input paths. Their hooks pause
continuations or grant diagnostic fixture capabilities; they neither manufacture
reports nor implement foreground routing. Normal images exclude those hooks.
The PS/2 transcript includes two forced pending-LED drains and final ACK mask zero.
Last-thread cases retain the VM-reaper barrier until parent foreground recovery
has passed, then check completion and exact frame/slot cleanup.

No physical device was flashed and no ThinkPad test was performed. Earlier founder
physical approval predates the corrections; no renewed confirmation arrived during
this review. The existing VM-002 physical OOM exception remains intact. The USB
test is QEMU packaging evidence only. Historical M12d seat qualification remains
unrun under QUAL-001; unchanged prior keyboard/line evidence is historical support,
not a new execution claim. Unrelated comprehensive qualification was not run.

No runtime source was edited. The archive and report were added after the main
clean-tree guest runs. To resume acceptance, resolve R15E-04 with corrected
physical evidence/approval; rerun software checks only if subsequent changes
invalidate their evidence. Follow git_for_ponderosa.md before integration/publication.
