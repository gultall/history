# M15d implementation evidence

Accepted base: `4bb1d85f1810ba80816071edf294107e511bd100`, annotated
`milestone_15c`, verified against fetched origin/master and remote tag dereference.
Runtime implementation: `a4083d8c981dfc53d8b920af7d8ef3043785f144`, following
`07d8d2589c1cfb1843a41ab6663c8291359105f8`. Subsequent changes contain only
implementation/hardware documentation and evidence. This is not acceptance.

| Executed check | Result/artifact |
| --- | --- |
| Selected Python suite (listed below) | 46 pass, `host.log.gz` |
| `cargo test -p ponderosa-core` | 46 pass, `core.log.gz` |
| `just test-shell-variables` | Variables plus foreground subscribe/spawn/wait cleanup pass, `shell-unit.log.gz` |
| `just test-shell test-shell-history test-environment` | Parser/rollback, history and environment pass, `shell-regressions.log.gz` |
| `just fmt`; standalone filesystem rustfmt check | Pass, `fmt.log.gz` |
| `just lint` | All configured payload/wrapper/core/kernel feature checks pass, `lint.log.gz` |
| Additional filesystem Clippy safety check | Pass, `filesystem-clippy.log.gz` (empty successful output) |
| Full opt-in fixture build | Pass, `fixture-build.log.gz` |
| One-CPU virtio guest | 60 commands pass, `1-virtio/`, `qualify-1.log.gz` |
| Four-CPU PS/2 guest, HPET absent | 60 commands pass, `4-ps2/`, `qualify-4-ps2.log.gz` |
| Full normal build and four-CPU virtio guest | 22 commands pass, `4-virtio-normal/`, `qualify-normal.log.gz` |
| Wrapped normal USB artifact, two QEMU CPUs, PS/2, HPET absent | Boot/version/paging/restoration pixels pass, `usb-smoke/`, `usb-smoke.log.gz` |
| ThinkPad physical validation | **Subsequently confirmed by the founder; [report and limits](physical/founder-confirmation.md)** |

Exact principal commands executed:

```sh
PYTHONPATH=tools python3 -m unittest test_man test_keyboard_consumer test_init_config test_qualify_m15d test_markdown test_command_metadata test_qualify_m15b test_qualify_m15c test_version
cargo test -p ponderosa-core
just test-shell-variables
just test-shell test-shell-history test-environment
just fmt
rustfmt --edition 2024 --check payloads/filesystem.rs
just lint
clippy-driver --edition=2024 --crate-type=staticlib --target x86_64-unknown-none -C panic=abort --extern ponderosa_syscall=build/libponderosa_syscall.rlib payloads/filesystem.rs -o build/filesystem_lint.a -D warnings -D clippy::undocumented_unsafe_blocks
PONDEROSA_M15B_TESTS=1 python3 tools/ponderosa.py build
python3 tools/qualify_m15d.py --cpus 1 --no-build
python3 tools/qualify_m15d.py --cpus 4 --ps2 --no-build
python3 tools/qualify_m15d.py --cpus 4 --normal
PYTHONPATH=tools python3 /tmp/m15d-usb-smoke.py
```

`usb_smoke.py` preserves the last executed script; the normal and fixture USB
wrappers were prepared through `flash_ponderosa.usb_image`, without selecting or
writing a physical disk. `hardware-artifact.json` contains their paths/hashes,
underlying volume hashes and inventories. Both inventories are also standalone
JSON files. `environment.json` records compiler/emulator versions and runtime
commit/tree. PPM images and raw serial logs are compressed losslessly with gzip;
JSON transcripts preserve actual ANSI output. `manifest.json` hashes every
archived file except itself.

The fixture runs use volume SHA-256
`c95a82ea44531fee42980c884b29eb11d1faf9a6a2db05516188140bff40a3ac`.
The normal run uses
`880d1f1d667bb31155d73f53656a32506564101b34cf1fbb4ae4b59b05e6e1a5`.
The normal inventory has no manual error adapters, command fixtures or geometry
probes. The wrapper preserves the existing FAT32 contents except the documented
hidden-sector BPB adjustments; its separate hash appears in the USB smoke result.

Coverage includes actual init-started manuals, forward/back page and row movement,
both boundaries, exact page-back pixel equality, status colors/bold, q, default
prompt/cursor pixels after normal/error completion, long/plain manuals, shell
editing and child-time typeahead discard. Native C/Rust geometry probes,
metadata/applet/malformed-bundle behavior, filesystem startup, environment, clock
and exact **Milestone 15d** splash glyphs are checked. Startup/version values are
observed from the built image, not inferred from process exit or a source literal.

Host tests run production code under ASan/UBSan with tracked live allocations and
handles. They cover preparation allocation sweeps, held-key suppression, source
inventory/suppression growth failures, malformed/stale report boundaries, output
short/zero/error writes and failed restoration, including an active allocation
failure whose cleanup also fails. LeakSanitizer's ptrace scan is disabled;
no LSan pass is claimed.

Guest fault adapters inject only selected failures. EOVERFLOW recovery uses a
real subsequent SYNC and real QMP-delivered hardware keys. The guest active
memory case injects ENOMEM at the SYNC boundary; actual active buffer-growth
allocation failures and reclamation are established by host production-code
tests, not represented as a real guest system-wide OOM. Host tools never supply
manual rendering, key records or missing OS functionality.

Initial exploratory checks exposed harness assumptions: a short first version
of the native manual did not move at its boundary, and generated-entry allocation
failure says `allocation failed` rather than `insufficient memory`. The final
native manual documents the paging/input behavior in enough detail to span pages;
the harness accepts both existing clean allocation diagnostics. A focused host
report test needed a valid startup argv sentinel and the actual history module.
The supplemental Rust safety check found missing existing safety documentation,
which was added in the affected example. These exploratory failures are not
reported as passing runs. The first sandboxed QEMU attempt could not bind its
local QMP socket; authorized executions passed. Final evidence above is passing.

The founder subsequently reported “verified on ThinkPad” after receiving the
physical checklist and image hashes. [The report](physical/founder-confirmation.md)
preserves that confirmation and distinguishes prescribed artifact hashes from
independent physical measurements, which were not supplied. Original preparation
and QEMU JSON records retain their capture-time unverified/false fields. No new
automated checks were run for this documentation-only update.

Shared ANSI state after forced termination and independent-subscription input
exposure remain approved M15e limitations. No debt is declared closed, and no
independent milestone acceptance/tag/publication is claimed.
