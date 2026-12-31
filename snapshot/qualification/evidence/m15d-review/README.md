# Independent M15d review evidence

Reviewed implementation: 545e58ef6437d60df9a8cdc8c4773835c2cf53ef.
Runtime source remained unchanged. See MILESTONE_REVIEW.md for disposition.

Executed commands:

```sh
PYTHONPATH=tools python3 -m unittest test_man test_keyboard_consumer test_init_config test_qualify_m15d test_markdown test_command_metadata test_qualify_m15b test_qualify_m15c test_version
just test-shell-variables test-shell test-shell-history test-environment
cargo test -p ponderosa-core
just fmt
rustfmt --edition 2024 --check payloads/filesystem.rs
just qualify-m15d
just lint
git diff --check
python3 qualification/evidence/m15d-review/check_status_cleared.py build/m15d/1-virtio/long-manual-restored.ppm
python3 qualification/evidence/m15d-review/check_status_cleared.py build/m15d/4-ps2/long-manual-restored.ppm
```

Host, shell, core, formatting and lint logs record successful checks. The QEMU
recipe rebuilt a fixture image, then completed 60 commands/assertions on each of
one-CPU virtio and four-CPU PS/2 without HPET. Both guest results say passed; the
outer tool returned 143 after completion. Do not describe the recipe as exit-0.
The two reviewer status assertions intentionally **fail on the submitted code**:
the blue pager status survives at row 65. Existing prompt assertions miss it.

Each guest directory preserves actual transcripts, raw serial, lossless PPMs,
image hash and result. R15D-01-restored.png is a lossless conversion of the
one-CPU immediate post-quit PPM. Reproduce the assertion on archived evidence by
expanding long-manual-restored.ppm.gz to a temporary .ppm path and passing it to
the script. No host-rendered image substitutes for a guest framebuffer.

Environment versions are in environment.json. Initial fetch needed sandbox
escalation because .git is read-only; the authorized fetch succeeded. QEMU used
an escalated execution for local QMP socket access. Implementation evidence hashes
were checked independently (95 files, zero mismatches), but those older runs are
not represented as independently executed. No new physical hardware execution
was performed; the prior founder report is considered separately in the review.

No normal-image rerun was performed after the blocker was established. No
production source, test harness or fixture was corrected by the reviewer.
