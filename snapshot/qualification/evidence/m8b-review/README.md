# Independent M8b review evidence

See ../../../MILESTONE_REVIEW.md for source scope, commands, acceptance mapping,
findings and the founder's explicit M8b QEMU-only exception. Original submitted
evidence under ../m8b is unchanged. This directory records newly executed checks.

- fmt/lint/test/wrappers/diff-check logs: successful local checks (empty logs mean
  the successful command emitted nothing).
- q1/q4 logs, cpuN-ram128 logs/results and qualificationN manifests: independent
  guest runs, exit 33, with exact platform, command and artifact identities.
- build.log: complete normal OS build.
- normalN logs, serial logs and manifests: sequential one/four-CPU production demos.
- normalN PNGs: lossless conversions of the QMP PPM captures. Four-CPU splash and
  console were visually inspected; framebuffer-check.json records exact boot rows.
- source-state.json: reviewed/base commits, tool versions and all 67 verified
  submitted source fingerprints. Dirty flags only reflect review artifacts.
- evidence-sha256.json: hashes of the other files in this directory.

No physical-hardware execution is claimed. Publication status is reported
separately after remote verification; these artifacts do not claim a push occurred.
