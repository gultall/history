# M15c implementation evidence

Accepted base: `b50fc090a928a57578d4cf67bb7cb0ab0f3c8680` (`milestone_15b`).
Implementation commits: `34422e5` geometry/version/bindings, `cefe5e8` semantic
manuals and checked restoration. Subsequent handoff changes strengthen observation
of existing guest pixels and document existing test-payload unsafe assumptions;
they do not change the tested OS behavior. Independent acceptance is pending.

| Evidence | Executed result |
| --- | --- |
| `host.log.gz` | 31 focused tests PASS: Markdown, real man under ASan/UBSan, metadata/parser/identity, stale-result invalidation and version |
| `core.log.gz` | 46 core tests PASS, including reserved-row geometry and existing terminal rendering |
| `fmt.log.gz` | Configured `just fmt` PASS; new/changed standalone Rust payloads also passed rustfmt |
| `lint.log.gz` | Complete configured `just lint` PASS, including qualification payload compilation, wrapper Clippy and all configured kernel feature checks |
| `payload-lint.log.gz` | Additional strict Clippy of geometry and example Rust payloads PASS (empty output on success) |
| `fixture-build.log.gz` | Full fixture image build PASS |
| `1-virtio/` | 68 commands PASS on one CPU and virtio keyboard |
| `4-ps2/` | 68 commands PASS on four CPUs, PS/2 keyboard and HPET absent |
| `restoration-1/` | Prompt/default-style/visible-cursor pixels PASS immediately after recovery/render errors and positive short writes |
| `4-virtio-normal/` | 29 commands PASS on four CPUs without manual test adapters |
| `normal-build-and-run.log.gz` | Normal full build and guest run PASS |
| `pixel-checks.log.gz` | Additional pinned-glyph checks of scrolling tail, bottom prompt and visible cursor PASS |

Full guest runs include native rich/plain ls/cat/ponderosasay/man, nested style colors,
hostile controls and Unicode, tables, long-output scrolling, applet/identity/parser
regressions, late/early preparation allocation failures, injected recovery/render/
restoration failures, short writes, explicit status 3, C and Rust geometry bindings,
PATH/explicit paths, shell environment, clock, ANSI recovery and startup/version.
The C probe compared geometry against actual framebuffer dimensions (160 columns,
67 rows) and checked ignored RSI/RDX and unsupported operations. No host tool
supplies guest manual lookup, parsing, layout or output. Test adapters intercept
only the specified failure; accepted writes and all other operations use the
production syscall.

The normal inventory has no man_alloc/man_output/console_geometry/command_fixture
entries. Its image SHA-256 matches `4-virtio-normal/result.json`:
`403433df3180edc1e1da4e57bee716a3a764f4beab090672dd358f5966abfad5`.
The packaged authoritative version is copied here. Version pixels were checked
while the real splash was displayed, and ordinary prompt pixels after completion.

PPM screenshots and raw logs are gzip-compressed without changing their contents.
Serial logs preserve protocol carriage returns, table padding and prompt spaces.
`manifest.json` hashes the evidence files. Run transcripts preserve raw ANSI bytes
as emitted through the production mirrored console.

An initial QEMU start failed because the sandbox disallowed the QMP Unix socket;
authorized unsandboxed runs passed. Early observation assertions used the wrong
cursor column and omitted two echo-status rows when locating the scrolling tail;
these harness assertions were corrected and actual archived pixels were checked.
They were not OS failures. Supplemental Clippy found missing safety comments in
the existing example's failure paths; those comments were supplied and checks
passed. No failing final qualification result is represented as passing evidence.

Physical ThinkPad execution was not performed. M15c permits QEMU-only acceptance;
physical integration remains required at M15d. Persistent ANSI state after forced
termination and interference from concurrent writers remain known limitations.
LeakSanitizer's ptrace scan is unavailable in this sandbox; ASan/UBSan and explicit
live-allocation/handle counters were used. No milestone tag or publication occurred.
