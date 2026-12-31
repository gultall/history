# M15b implementation evidence

Implementation evidence for independent review; this is not milestone acceptance.
No ThinkPad execution or publication is claimed.

The implementation is described in [M15b contracts](../../../docs/M15b-IMPLEMENTATION.md).
`manifest.json` records the accepted tag/base, image identity and SHA-256 of the
captured evidence. The final normal image is `build/ponderosa.img`, SHA-256
`039d42538f3eab1ac2034456c4c94dcb5ff468c08a96f1a80a84d0f1d444d75c`.
Its build/guest log is `normal-build.log`; `normal-inventory.json` excludes the
M15b fault/parser fixtures and shell probes.

## Inspected results

- `metadata-tests.log`: 12 strict-schema/generated-parser/runtime tests and
  five actual-man host tests pass under ASan/UBSan. Cases include defaults versus
  presence, conflicts/dependencies, checked numbers, repeated options, policies,
  nested parent scopes, identity/appset selection, malformed UTF-8/JSON/schema,
  depth limits, missing/escaping prose paths, extended ELF section numbering,
  malformed ELF extents/overlaps, hostile prose and large fallible preparation.
  Failure sweeps assert exact native allocation and handle recovery. Positive
  short reads/writes, zero output and failed reads/output are injected. LSan is
  disabled because the execution environment uses ptrace; exact allocator/handle
  accounting remains asserted. No LSan success is claimed.
- `host-regressions.log`: shell lexer/parser/expansion, variable/export/temporary
  scopes and allocation rollback, all 12 cmp I/O/error cases, and write/cp
  incomplete-I/O/ENOMEM/cleanup cases pass. `test_ponderosa.py` (22 checks) and
  `test_version.py` (two checks) also ran and passed; their outputs were inspected
  in the implementation session rather than saved to this directory.
- `console-1`: earlier successful full one-CPU M15b integration transcript and
  command observations. `console-4`: final full four-CPU integration including
  nested manual synopses; `m15b-integration.log` records its success. Guest cases
  cover actual ls/cat/ponderosasay manuals from init's shell, defaults/explicit
  constraints, subcommands, applets/aliases, PATH/explicit paths, external-only
  manuals, malformed bundles, identity mismatch, no fallthrough after selection,
  native utility/status behavior, environment, clock and shell resumption.
- `allocations-1` and `allocations-4`: successful guest fault-injection checks on
  one/four CPUs. Production man and all its libraries are linked with a guest
  syscall adapter that returns -12 at selected allocation counts. Other native
  operations reach the kernel unchanged. Errors happen before manual output,
  return status 1, and are followed by successful manuals and a usable shell.
  The successful budget returns 0. This is injected failure, not a claim that
  the physical allocator or complete system was exhausted.
- `shell-regression.log` and `shell-regression-serial.log`: the complete M13c
  shell/environment/PATH regression passes at four CPUs, including child
  environments, scopes/quoting, status, executable precedence and init respawn.
- `ansi-regression.log` and `ansi-regression-serial.log`: M15a native ANSI/font,
  cursor, scrolling, fragmented parsing/recovery and shell regression passes at
  one CPU. The test now reads the authoritative version label so it remains an
  applicable regression after M15a.
- `normal-4`: final normal build passes a focused four-CPU guest check of embedded
  ls/cat/echo manuals, prompt recovery and the version splash. `version.png` and
  `final.png` are actual QEMU captures, also visually inspected. Exact splash
  label-pixel assertions pass; source and packaged version bytes agree.
- `lint.log`: repository Rust formatting, standalone wrapper Rust formatting,
  core all-target Clippy and kernel normal-target all-target Clippy pass with
  warnings denied. Every normal and guest test C payload also compiled with
  `-Wall -Wextra -Werror`. Complete branch whitespace checking passes.

The full integration and regression image preceded the documentation-only echo
option annotation and guest allocation-fixture additions. Those changes leave
normal executable behavior unchanged; focused allocation runs and the final
normal-image run cover their resulting artifacts. A trailing blank line in man's
source prose was removed after the branch whitespace check; the final normal
image was rebuilt and booted afterward. No production parser/reader/renderer
change followed the final full four-CPU integration.

## Reproduction

```sh
just --tempdir /tmp test-command-metadata
just --tempdir /tmp test-shell test-shell-variables test-cmp test-command-errors
python3 -m unittest discover -s tools -p test_ponderosa.py
python3 -m unittest discover -s tools -p test_version.py
PONDEROSA_M15B_TESTS=1 PONDEROSA_SHELL_TESTS=1 python3 tools/ponderosa.py build
python3 tools/qualify_m15b.py --cpus 1 --no-build
python3 tools/qualify_m15b.py --cpus 4 --no-build
python3 tools/qualify_m15b.py --cpus 1 --allocations-only --no-build
python3 tools/qualify_m15b.py --cpus 4 --allocations-only --no-build
python3 tools/qualify_m13c.py --cpus 4 --no-build
python3 tools/qualify_m15a.py --cpus 1 --no-build
python3 tools/qualify_m15b.py --cpus 4 --smoke-normal
cargo fmt --all -- --check
rustfmt --edition 2024 --check payloads/lib/ponderosa.rs payloads/environment.rs payloads/process.rs
cargo clippy -p ponderosa-core --all-targets -- -D warnings
cargo clippy -p ponderosa-kernel --target x86_64-unknown-none --all-targets -- -D warnings
```

The normal smoke command builds without M15b or shell test fixtures. All guest
functionality is supplied by guest code; the host sends real keyboard events and
inspects native output/pixels. No broad historical kernel qualification matrix or
new physical validation was executed: no kernel mechanism or syscall changed.

Human-readable `.log` files normalize trailing line whitespace and blank EOF
lines for repository whitespace checks. Each serial log also has an accompanying
`.log.raw.json` string preserving its original captured contents exactly.
