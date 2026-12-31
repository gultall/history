# M12d implementation evidence

Runtime tip `205bed9`, accepted M12c base
`321ed1b8db54b64989245352b63907e317111880`. Local branch `milestone_12d_dev`.
No acceptance, tagging or publication is claimed. Manifest fingerprints all
tracked runtime/build/configuration inputs and the restored default image.
Raw serial logs retain firmware CRLF bytes; whitespace verification recognizes
CR at line ends rather than rewriting captured evidence.
Environment is the pinned platform in platform.json, QEMU q35/TCG, 128 MiB,
one/four CPUs. Guest assertions execute in the OS through production APIs.

Executed and inspected:

| Check | Result and evidence |
| --- | --- |
| M12d native, CPUs 1/4 | PASS, guest exit 33, native-1/4.log: rights and invalid operations, pre-bind held state, attribution, aggregate modifiers, direct-reader independence, unbind/removal, overflow retention, SYNC suffix/EAGAIN, invalidated reads and committed prefixes, EFAULT/overlap rejection, 32-reader wakeup, shared startup identity/reduced rights/forbidden zero-right delegation, control/source close lifetime, final detachment, allocation rollback, sequence/generation exhaustion, 70-source segmented inventory and partial-funding rollback, C/Rust bindings, allocation-disabled 1/16/64-reader cancellation, exact frame/slab reclamation |
| Real consoles, CPUs 1/4 | PASS, normal-1/4.log and aggregate-console.png: init discovers two real virtio keyboards; held Shift across sources, releasing one of two Shifts, deferred newline echo, Backspace; actual glyph checks for AB and hello; existing filesystem and IPC services complete |
| Actual init respawn, CPUs 1/4 | PASS, respawn-1/4.log: first consumer leaves a partial report unread and exits, replacement's first read is EOVERFLOW, consumer SYNC captures still-held Shift, first new report is its release; no inherited partial old report |
| Empty default seat, CPUs 1/4 | PASS, empty-1/4.log: zero keyboards, consumer SYNC/read blocks, init and other services complete |
| Restored normal image | PASS, build.log and restored-image.log: default config restored, version snapshot agrees; version.png is actual Milestone 12d splash; console.png shows real cross-source Caps Lock output aA; glyphs verified and images visually inspected |
| M11b focused, CPU 4 | PASS, m11b-4.log/json: real direct keyboard delivery, loss, transport, lifetime, C/Rust, cancellation and rollback |
| M11c focused, CPU 4 | PASS, m11c-4.log/json: direct consumers, held state, layout/editing, line growth/allocation failure, loss/recovery, removal/survivor, framebuffer output and exact cleanup |
| M12a focused, CPU 4 | PASS, m12a-4.log/json: real spawn/grants/wait, publication/termination races, allocation sweeps and exact rollback |
| IPC focused, CPU 4 | PASS, ipc-4.log/json: cancellation and nested VM/GRAPH wait/FIFO regressions, exact cleanup |
| M12c selected delay/failure, CPU 4 | PASS, startup-delay/failure.log/json: native C/Rust reporting and descendant authority, real delayed/failing startup, packaged version checksum/pixels, retained failure diagnostics; startup-failure.png |
| Host tests | PASS, tests.log: 23 Rust and 40 Python tests, including actual parser consume-only seat policy |
| Formatting and lint | PASS, format.log, lint.log, seat-lint.log: workspace fmt, standalone Rust wrapper/probe rustfmt, configured just lint feature matrix, explicit seat-tests-only Clippy with -D warnings |
| Full normal system build | PASS, build.log: just build; final packaged version is Milestone 12d |

Reproduction:

```
python3 tools/qualify_m12d.py --cpus 1
python3 tools/qualify_m12d.py --cpus 4
python3 tools/qualify_m11b.py --cpus 4
python3 tools/qualify_m11c.py --cpus 4
python3 tools/qualify_m12a.py --cpus 4
python3 tools/qualify_m12a.py --cpus 4 --ipc
just test
just fmt
just lint
cargo clippy -p ponderosa-kernel --target x86_64-unknown-none --all-targets --features seat-tests-only -- -D warnings
just build
```

M12c selected scenarios were invoked via `qualify_m12c.scenario(root, 4,
'delay')` and `scenario(root, 4, 'failure', failure=True)` with root
`build/m12d/startup`. The restored-image observation booted the final normal
image via `qualify_m11c.Guest`, checked version glyphs using
`qualify_m12c.label_pixels`, toggled Caps Lock on the other keyboard and checked
framebuffer_lines for aA. PNG files are lossless conversions of QMP screendumps.

Tests were selected by changed boundaries. Native suites were repeated after
retirement/snapshot corrections; final native logs include the 70-source and
counter-exhaustion cases. Final real consoles ran on both CPU counts after the
segmented change; final empty/respawn checks ran on four CPUs. The one-CPU empty/
respawn evidence predates that private storage change; final native coverage and
the final one-CPU real console exercise the revised snapshot implementation.
The restored normal image additionally includes the final init path-prefix growth
fix; its rebuild and actual input/version observation passed. A forced long-name
enumeration growth case was not executed. The inherited direct-input/process/IPC
regressions ran before the final seat-only
storage/diagnostic changes; their shared paths did not change afterward. No
full inherited CPU/RAM matrix, full init policy suite or full M12c variant suite
was repeated. Their unchanged cases retain accepted predecessor evidence.

Early attempts exposed test issues: an insufficient firmware wait for splash
capture, stale barrier rearming, an incomplete marker, an overflowing invalid
pointer testing EINVAL rather than the intended EFAULT, and a missing test-ELF
inventory gate. These were corrected; only successful final logs are archived.
The first sandbox QMP launch was blocked by socket restrictions; QEMU checks then
ran with the needed sandbox escalation. The combined regression shell session
returned 143 after its child programs had emitted successful results; each
child's fresh log, exit 33 and result JSON was separately inspected. That wrapper
is not reported as a successful combined command.

The initial single-page snapshot allocation was found during self-review and
replaced before handoff. The multipage regression specifically exceeds that
accidental 32-entry limit and proves partial allocation cleanup. No fixed source
population limit remains.

Physical ThinkPad testing was not performed. The approved schedule retains the
M15 physical integration gate. Raw-open isolation and domain revocation are
explicitly deferred to M17; no security isolation claim is made here. Independent
review must establish acceptance and disposition of any findings.
