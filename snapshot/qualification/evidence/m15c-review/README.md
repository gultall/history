# Independent M15c review evidence

Reviewed implementation: c03a5d7b871dccc30ec9934a109aed2db345a0e4, based on
b50fc090a928a57578d4cf67bb7cb0ab0f3c8680. These are fresh reviewer executions,
not copies of the implementation agent's evidence. Runtime sources were unchanged.

Environment: Linux x86_64 7.3.3-300.fc45; Rust 1.99.0; Clang 23.1.5;
QEMU 11.1.3, TCG multi-thread, qemu64 with NX/FXSR/SSE/SSE2, 128 MiB RAM.
Guest harness supplies keyboard events and observes serial/framebuffer output.
Actual inspection, parsing, layout, syscall execution and rendering occur in Ponderosa.

Commands and evidence:

- `PYTHONPATH=tools python3 -m unittest test_markdown test_man test_command_metadata test_qualify_m15b test_qualify_m15c test_version`: 31 pass, host.log.gz.
- `cargo test -p ponderosa-core`: 46 pass, core.log.gz.
- `just lint`: all configured checks pass, lint.log.gz.
- `cargo fmt --all -- --check`, `rustfmt --edition 2024 --check payloads/console_geometry.rs payloads/example.rs`, `git diff --check master`: pass, no diagnostics.
- `python3 tools/qualify_m15c.py --cpus 1`: full fixture build and 68 guest commands pass; guest1.log.gz, 1-virtio/.
- `python3 tools/qualify_m15c.py --cpus 4 --ps2 --no-build`: 68 commands pass, HPET absent; guest4.log.gz, 4-ps2/.
- `python3 tools/qualify_m15c.py --cpus 1 --restoration-only --no-build`: immediate restored-prompt pixels pass; restoration.log.gz, restoration-1/.
- `python3 tools/qualify_m15c.py --cpus 4 --normal`: normal build and all 29 commands pass; normal.log.gz. The outer command session later reported 143 although the completed result and PASS line existed. A clean no-build repetition is recorded separately; no source change was made.
- `python3 tools/qualify_m15c.py --cpus 4 --normal --no-build`: normal-rerun.log.gz and 4-virtio-normal/ record the confirmation run.
- `python3 qualification/evidence/m15c-review/additional_render.py`: 56 extra ASan/UBSan render cases pass; additional.log.gz. An initial exploratory fixture used a single pipe for a two-column empty row; the parser correctly rejected its column count. The retained fixture uses explicit edge pipes and both empty cells.
- `python3 qualification/evidence/m15c-review/supplemental_guest.py`: separate normal guest checks rich manual, edited command, clock, exported PATH and C/Rust filesystem boot results; supplemental.log.gz, supplemental/.

Second-resolution-attempt.log.gz records an optional experiment that requested
640x480 through VGA. Limine selected the configured 1920x1080 mode instead;
the assertion stopped that experiment. No second-resolution guest pass is claimed.
Host production-parser tests exercise widths 1 through 200, including narrow
vertical tables, independently of this attempted guest variation.

Screenshots/logs are losslessly gzip-compressed; raw ANSI and carriage returns
are preserved. result.json records image hashes. normal-payload-inventory.json
verifies the normal image excludes manual fault adapters and geometry probes.
The version screenshot was visually inspected, including a magnified label;
exact glyph checks additionally verify Milestone 15c and actual style/cursor pixels.

ASan/UBSan runs disable LeakSanitizer's unavailable ptrace exit scan and assert
tracked allocation/handle cleanup. No LSan or physical ThinkPad pass is claimed.
The sandbox initially denied writing .git/FETCH_HEAD; the permitted fetch succeeded.
QEMU runs used permitted local sockets. No automatic approval rejection occurred.

MILESTONE_REVIEW.md is the authoritative verdict. Publication confirmation belongs
in the reviewer's final handoff, outside the immutable tagged report.
