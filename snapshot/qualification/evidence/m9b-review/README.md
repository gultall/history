# Independent M9b review evidence

Reviewed f37bf5168697be1eafe26fa94ac2d85f4db33a3f on milestone_09b_dev,
base e83fc9b9eab646a6d2f30226bf6c039231a2d0f7. See MILESTONE_REVIEW.md for
acceptance and architectural analysis. The founder explicitly said “accept QEMU
only validation for this milestone” during review; no ThinkPad test is claimed.

Executed sequentially:

```sh
just fmt
just lint
just test
just qualify-m9b
just build
python3 tools/demo_m1.py --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 1 --ram 128 --seconds 0 --output build/m9b-review-normal1
python3 tools/demo_m1.py --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 4 --ram 128 --seconds 0 --width 1600 --height 1200 --capture-splash --output build/m9b-review-normal4
python3 tools/check_framebuffer.py build/m9b-review-normal1/framebuffer.ppm build/m9b-review-normal1/serial.log
python3 tools/check_framebuffer.py build/m9b-review-normal4/framebuffer.ppm build/m9b-review-normal4/serial.log
python3 tools/demo_m1.py --cpus 1 --ram 128 --seconds 0 --width 1600 --height 1200 --capture-splash --output build/m9b-review-early1
python3 tools/check_framebuffer.py build/m9b-review-early1/framebuffer.ppm build/m9b-review-early1/serial.log
```

All build/lint/test and guest demonstrations passed. Qualification recipe runs
one/four CPUs at 128 MiB, with real production VFS/ramfs guest assertions and
inherited regressions. Both exited 33 in 41.45/20.90 seconds. Final qualification
ELF hash matches the implementation's recorded hash. The first manifest was
copied before the second command overwrote the build-directory manifest.

The optional normal1 late boot-summary comparison FAILED with 79720 mismatches:
continuing B/C output wrapped the small console and overwrote the original boot
rows. Its capture and failure JSON are retained. This is not a pass. Inspection
confirmed later guest output; unchanged Text::newline wraps modulo screen rows.
Both normal4 and the focused early1 capture passed exact comparisons of 307200
pixels each. Normal4 splash/runtime and normal1 runtime PNGs were visually
inspected. Normal1/normal4 serial assertions independently cover all workloads;
early1 checks only early preservation and does not replace those demonstrations.

PNGs are lossless Pillow conversions of QMP P6 captures. Original PPM hashes are
in manifests; originals remain in ignored build/. Logs retain firmware CR bytes
and inherited guest NUL bytes without normalization. Full git diff --check flags
firmware CR as trailing whitespace; source/docs checks pass excluding raw evidence.

source-fingerprints.json records all 80 tracked executable/build inputs and was
verified identical to the submitted implementation fingerprints. source-state.json
records source/base and the founder exception. Qualification manifests include
tool versions, platform pins, hashes, commands, timing and guest results. Normal
manifests record exact artifacts and command lines. Dirty states reflect reviewer
evidence only. SHA256SUMS covers these evidence files, excluding itself.

No wider hardware/RAM matrix was repeated: hardware discovery/mappings did not
change. No mandatory criterion remains missing under the explicit exception.
Remote preflight: fetched origin/master and ls-remote master/peeled milestone_09a
both equal the base; milestone_09b absent. prior-tags.txt records immutable tag
objects for comparison before publication. Publication is recorded separately in
the final reviewer handoff; these files do not preclaim a successful push.
