# Independent M15d corrective re-review evidence

Reviewed tip: d55a342955a0c66aa2608242c00014429c9a5a51.
Runtime correction: 01b6c579324fabd1d94ce4353c6e5fb96aa6d006.
Accepted base: 4bb1d85f1810ba80816071edf294107e511bd100.
Only review documentation/evidence was changed by the reviewer. Original review
and failing screenshots remain under m15d-review and in commit 7f0ed9a.

Commands independently executed in this re-review:

```sh
 git fetch origin --tags
 PYTHONPATH=tools python3 -m unittest test_man test_keyboard_consumer test_init_config test_qualify_m15d test_markdown test_command_metadata test_qualify_m15b test_qualify_m15c test_version
 just test-shell-variables test-shell test-shell-history test-environment
 just fmt
 just lint
 rustfmt --edition 2024 --check payloads/filesystem.rs
 just qualify-m15d
 python3 qualification/evidence/m15d-review/check_status_cleared.py build/m15d/1-virtio/long-manual-restored.ppm
 python3 qualification/evidence/m15d-review/check_status_cleared.py build/m15d/4-ps2/long-manual-restored.ppm
 python3 tools/qualify_m15d.py --cpus 4 --normal
 PYTHONPATH=tools python3 qualification/evidence/m15d-corrections/usb_smoke.py
 git diff --check
 git ls-remote origin refs/heads/master refs/tags/milestone_15c 'refs/tags/milestone_15c^{}' refs/tags/milestone_15d
```

Host suite: 47 tests pass. Shell/environment, formatting, lint and standalone
filesystem formatting pass. QEMU fixture matrix exits 0 with 60 commands each
on 1-CPU virtio and 4-CPU PS/2/no-HPET. Independent original reviewer assertions
find no residual status. Fresh normal image and exact normal USB artifact are
qualified separately; their results/transcripts are retained alongside the logs.
QEMU requires permitted local QMP sockets; Git requires metadata/network access.

Host production-code tests use ASan/UBSan and live resource counters; LSan is
disabled and no LSan pass is claimed. Guest fault adapters inject selected
read/SYNC/output failures; actual active allocation failures run in host tests.
QMP sends hardware transitions, never guest seat reports or rendered manuals.
Captured PPMs are losslessly gzip compressed; PNGs are direct framebuffer
conversions for visual inspection. Version and immediate post-quit images were
visually inspected in addition to exact pixel assertions. All-row residual-status
assertions run immediately before subsequent commands can hide the defect.

provenance.json independently checks all 91 submitted corrective evidence files,
changed source fingerprints and both corrected USB image hashes. It does not
relabel implementation test results as reviewer execution. environment.json pins
tool versions. physical-confirmation.md records the founder's current-session
confirmation and its limits separately from reviewer QEMU observations.

Earlier core/kernel qualification remains applicable: no kernel/core source
changed in M15d, and the correction changes only the userspace recovery control
byte and associated tests/docs. Unrelated IPC/VM/scheduler matrices were not
repeated. Review doc/evidence changes do not change packaged runtime inputs.
manifest.json hashes the files in this directory except itself.
