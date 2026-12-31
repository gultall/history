# Independent M9a review evidence

Reviewed source: cbcee6abbe374019a66bb3862a8c586c1ffc98a3 on milestone_09a_dev.
Accepted base: 8d520a5bf8f3003d1e549f52dc1b0dd20be8dc85. See the root
MILESTONE_REVIEW.md for the acceptance analysis and founder's M9a QEMU-only exception.

Executed sequentially from the repository root:

```sh
just fmt
just lint
just test
just qualify-m9a
just build
python3 tools/demo_m1.py --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 1 --ram 128 --seconds 0 --output build/m9a-review-normal1
python3 tools/demo_m1.py --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 4 --ram 128 --seconds 0 --width 1600 --height 1200 --capture-splash --output build/m9a-review-normal4
python3 tools/check_framebuffer.py build/m9a-review-normal4/framebuffer.ppm build/m9a-review-normal4/serial.log
git diff --check master..HEAD -- . ':!qualification/evidence'
```

All passed. fmt/lint/test/build and normal observer logs are stored here.
Qualification expands to one/four-CPU 128 MiB runs. Both returned 33 and passed
all host assertions: 40.66/20.75 seconds, exact final baselines 31214/31138 frames,
real exhaustion at 468210/467070 objects. cpuN JSON stores exact QEMU commands and
parsed results; matching serial/stderr files retain actual guest output.
The four-CPU qualification manifest stores platform pins, tool versions and
image hashes. Both runs used the same executable source and build configuration.
source-fingerprints.json contains all 79 independently checked executable inputs.
Its hashes match the submitted implementation evidence and current source.

normalN manifests store normal-image/capture hashes and exact commands. Serial
and QEMU output are copied unchanged. Framebuffer/splash PNGs are lossless
conversions of the observed PPMs; original PPMs remain in build/m9a-review-normalN.
The four-CPU splash and console were visually inspected; pixels.json confirms
307200 matching boot-summary pixels. Continuous glyph interleaving in runtime
rows is expected. The manifest's dirty state records review evidence additions,
not an executable source difference. No hardware test is claimed.

Remote preflight used git fetch origin --tags and git ls-remote for master,
milestone_08c and milestone_09a. Publication outcome is deliberately separate
from this immutable pre-publication evidence.

Raw serial logs preserve firmware CRLF and ANSI output. A staged whole-tree
whitespace check flagged those original CR bytes; source/documentation checks
exclude raw evidence and pass. The logs were not normalized or altered.
