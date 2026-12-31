# M15d R15D-01 corrective evidence

Runtime and validation source: `01b6c579324fabd1d94ce4353c6e5fb96aa6d006`.
Accepted base: `4bb1d85f1810ba80816071edf294107e511bd100`.
Previously submitted implementation: `545e58ef6437d60df9a8cdc8c4773835c2cf53ef`;
independent review checkpoint: `7f0ed9a`. This is corrective implementation evidence,
not independent acceptance. Original implementation and review evidence are retained.

| Actually executed | Result | Evidence |
| --- | --- | --- |
| Selected Python suite below | 47 pass | host.log |
| just fmt | pass | fmt.log |
| just lint | pass, all configured targets/features | lint.log |
| Full opt-in fixture build | pass; first sandboxed guest startup failed | fixture-build-attempt.log.gz |
| 1-CPU virtio fixture guest | exit 0, 60 commands pass | guest1.log.gz, 1-virtio/ |
| 4-CPU PS/2, HPET absent, fixture guest | exit 0, 60 commands pass | guest4.log.gz, 4-ps2/ |
| Full normal build and 4-CPU virtio guest | exit 0, 22 commands pass | normal.log.gz, 4-virtio-normal/ |
| Normal USB wrapper, 2-CPU PS/2, HPET absent | exit 0, boot/version/paging/absent-status and prompt pixels pass | usb-smoke.log.gz, usb-smoke/ |
| Corrected ThinkPad physical restoration | **pending**, no physical access | hardware-artifact.json, docs/M15d-HARDWARE-TEST.md |

Executed commands:

```sh
PYTHONPATH=tools python3 -m unittest test_man test_keyboard_consumer test_init_config test_qualify_m15d test_markdown test_command_metadata test_qualify_m15b test_qualify_m15c test_version
just fmt
just lint
python3 tools/qualify_m15d.py --cpus 1
python3 tools/qualify_m15d.py --cpus 1 --no-build
python3 tools/qualify_m15d.py --cpus 4 --ps2 --no-build
python3 tools/qualify_m15d.py --cpus 4 --normal
PYTHONPATH=tools python3 qualification/evidence/m15d-corrections/usb_smoke.py
```

The first guest invocation completed the fixture build but could not create its
QMP socket in the sandbox. The three subsequent guest executions and USB smoke
ran with permitted local sockets and completed with exit 0. No exit-143 success
is claimed for these corrective runs. The first fixture build ran before the
runtime commit was created; tested production source bytes match that commit.
Subsequent edits affect documentation/evidence only. The environment record pins
the relevant source hashes and compiler/emulator versions.

The production cleanup replaces LF with CR before absolute status-row positioning
and erasure. Both controls occupy one byte, so the existing 12-byte cleanup fault
adapters remain effective without modification. Host sweeps exercised preparation
and active-growth allocation failures, short/error/zero writes, failed cleanup,
resource accounting and status 3. ASan/UBSan are enabled by test_man; leak-scanner
exit scanning remains disabled as before, with no LSan claim.

The strengthened guest assertion checks all framebuffer rows for the blue bold
`man rows ` prefix, in addition to default prompt/cursor styling. Checks run
immediately after q or an active error, before any status command can scroll the
screen. Four retained review captures (quit and read failure on both backends)
are negative regression cases: the previous prompt-only validator accepts all
four, while the corrected validator rejects them. Newly captured quit, read/SYNC
error, output error and short-write paths pass. Failed restoration intentionally
returns status 3 and is followed by explicit recovery; disappearance is not
claimed for output that rejects cleanup.

The full guest commands also retain shell editing/typeahead, environment, clock,
filesystem startup, plain manual, metadata/fallback and exact Milestone 15d splash
checks. No kernel or ABI behavior changed, so unrelated kernel/IPC/VM matrices
were not repeated. Normal and fixture inventories and USB/source-volume hashes
are recorded separately; wrappers were prepared without flashing a physical disk.

Previous m15d and m15d-review files remain historical evidence. Their restoration
claims do not qualify this corrected runtime, and the old physical confirmation
cannot establish corrected status disappearance. Fresh mandatory physical
confirmation remains outstanding. No requirement or finding is waived.

PPM captures and raw serial logs use lossless gzip. JSON command transcripts
contain actual guest output. manifest.json hashes all archived files except itself.
