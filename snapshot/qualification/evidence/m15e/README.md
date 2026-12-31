# M15e implementation evidence

Code/tooling checkpoint: `7844eaace2af6137bb734ad04ae8d510ac7fde09`.
Accepted base: `e3fa98d1b2a2c5e35402d22ec6977e1d49ea4ba1` (`milestone_15d`).
This is implementation evidence, not independent milestone acceptance.
**ThinkPad physical qualification was reviewed and approved by the founder on
2026-11-17, except the OOM test blocked by VM-002.** See
[the confirmation](physical/founder-confirmation.md). This is not a physical OOM pass.

| Actually executed | Result | Evidence |
| --- | --- | --- |
| Core tests | 47 pass | host-tests.log |
| Curated Python suite | 47 pass | host-tests.log, keyboard-host.log, line-host.log |
| Shell parser/expansion, history, environment, foreground/variable failure tests | Pass, ASan/UBSan | host-tests.log |
| Formatting and configured Clippy checks | Pass | fmt.log, lint.log, finalization-clippy.log, payload-clippy.log |
| Full M15e fixture build, 1-CPU/two-virtio-keyboard guest | Pass | final-1.log, 1-virtio/ |
| Same image, 4-CPU PS/2/no-HPET guest | Pass | final-4.log, 4-ps2/ |
| Full normal build, 4-CPU virtio guest | Pass | normal.log, normal-4-virtio/ |
| Exact prepared normal USB image, 2-CPU PS/2/no-HPET | Pass | usb.log, normal-usb/, usb_smoke.py |
| Process/ELF/grant/wait/rollback/environment regressions, 1 and 4 CPUs | Pass, QEMU exit 33 | process-1.log, process-4.log, process-regressions/ |
| IPC FIFO/cancellation and nested VM/graph waits, 4 CPUs | Pass, QEMU exit 33 | ipc-4.log, process-regressions/ipc-cpu4.* |
| Migrated real-keyboard C/Rust regressions, 1 CPU | Pass, QEMU exit 33 | keyboard-1.log, keyboard-regression/ |
| Migrated line consumer growth/loss/removal/cancellation, 4 CPUs | Pass, QEMU exit 33 | line-4.log, line-regression/ |
| Physical ThinkPad qualification | **Founder approved, except OOM blocked by VM-002** | physical/founder-confirmation.md |

Final milestone/normal runs use the clean code checkpoint above, recorded in each
result. Earlier subsystem runs retain their actual commit and dirty-state fields;
they ran during development. Later source edits are fixture retirement accounting,
Rust diagnostic ABI-equivalent reference/safety annotations and host pacing/render
synchronization. Source hashes, image/kernel hashes, platform and actual QEMU
commands are preserved rather than describing every run as the final commit.

## Reproduction

Commands actually executed (subsystem builds were serialized):

```sh
cargo test -p ponderosa-core
python3 -m unittest discover -s tools -p test_man.py
python3 -m unittest discover -s tools -p test_init_config.py
python3 -m unittest discover -s tools -p test_command_metadata.py
python3 -m unittest discover -s tools -p test_markdown.py
python3 -m unittest discover -s tools -p test_qualify_m15d.py
python3 -m unittest discover -s tools -p test_version.py
python3 -m unittest discover -s tools -p test_keyboard_consumer.py
python3 -m unittest discover -s tools -p test_qualify_m11c.py
just test-shell
just test-shell-history
just test-environment
just test-shell-variables
just fmt
just lint
rustfmt --edition 2024 payloads/keyboard.rs payloads/console_probe.rs
cargo clippy -p ponderosa-kernel --target x86_64-unknown-none --all-targets --features qualification -- -D warnings
clippy-driver --edition=2024 --crate-type=staticlib --crate-name console_probe --target x86_64-unknown-none --extern ponderosa_syscall=build/libponderosa_syscall.rlib payloads/console_probe.rs -o build/console_probe_lint.a -D warnings -D clippy::undocumented_unsafe_blocks
clippy-driver --edition=2024 --crate-type=staticlib --crate-name keyboard_probe --target x86_64-unknown-none --extern ponderosa_syscall=build/libponderosa_syscall.rlib payloads/keyboard.rs -o build/keyboard_probe_lint.a -D warnings -D clippy::undocumented_unsafe_blocks
python3 tools/qualify_m12a.py --cpus 1
python3 tools/qualify_m12a.py --cpus 4 --no-build
python3 tools/qualify_m12a.py --cpus 4 --ipc
python3 tools/qualify_m11b.py --cpus 1
python3 tools/qualify_m11c.py --cpus 4
python3 tools/qualify_m11c.py --cpus 4 --no-build
python3 tools/qualify_m15e.py --cpus 1
python3 tools/qualify_m15e.py --cpus 4 --ps2 --no-build
python3 tools/qualify_m15e.py --normal --cpus 4
python3 build/m15e/usb_smoke.py
```

`usb_smoke.py` is archived here for replay from the repository root. It boots
`build/m15e/thinkpad.img`. Both wrappers were produced with
`tools/flash_ponderosa.py`'s existing `usb_image()` function. No physical disk was
selected or written. `just qualify-m15e` reproduces the final fixture and normal
matrix. The current `build/ponderosa.img` is the normal development volume.

## What the guest proves

The actual init/shell/native paths exercise foreground publication and return,
background writes/read denials, nested shells, surviving descendants, ancestor
release/exit, fresh OFFER/ACCEPT generations, cancellation, retained terminal
endpoints, reclaim against a reader, explicit diagnostic-domain revocation and
ordinary legacy/raw bypass denial. Native allocation sweeps fail each caller
allocation in launch and OFFER preparation, verify unchanged foreground generations
on failure, and require exact free-frame/live-slot recovery after reaping.
Userspace also exhausts real VM allocation. A pre-funded active loan is reclaimed
with the actual allocator at exactly zero free frames.

A victim holds its VM guard while a retired sibling blocks the VM reaper. Its
parent terminates it, regains input, verifies completion is still unavailable,
and verifies an outgoing offer is already cancelled before releasing the VM
barrier. A separate case cancels an incoming offer against an older endpoint
when its still-live recipient finally exits. These are actual guest processes
and kernel lifecycle paths, coordinated by ordinary byte IPC.

Private scheduling/allocation/accounting/pressure hooks are compiled only with
`console-tests`; they do not manufacture input reports, render the demo, or
replace missing guest functionality. The normal inventory excludes the three
private probes, and its kernel excludes the feature. The normal source-volume
and prepared USB hashes differ because the USB wrapper adds an EFI partition and
updates FAT hidden-sector metadata.

Each profile checks the Milestone 15e splash using actual glyph pixels. Pager
checks assert status-row disappearance and default prompt/cursor pixels after q;
normal editing, environment isolation, clock and filesystem/IPC startup remain
working. Fixture profiles additionally fault a foreground program after colored
output, hidden cursor and incomplete CSI; vector 6 is explicitly expected and
the returned prompt is checked. All ordinary waits still reject unexpected faults.
The 47 hosted Python tests include production pager failure/short-write/allocation
sweeps, per-source held-key/autorepeat suppression and prior R15D-01 negative
captures. ASan/UBSan ran; no LeakSanitizer scan is claimed.

## Failed attempts and limits

Earlier development attempts found and corrected a startup-v4 normalization copy
that retained only the old prefix, an old C environment fixture's hard-coded
startup version, and resource checks that sampled before a shell observer was
funded or before final test-held process references were reaped. Guest launch/
OFFER sweeps and exact resource checks pass after these corrections. An intermediate
Rust fixture used an unavailable helper; the build failed, the check was written
against actual startup metadata, and subsequent builds/Clippy passed.

The keyboard fixture initially left an ambient open in its allocation-sweep
branch; that descriptor now uses explicit authorization. IPC/keyboard exact
baseline checks initially omitted deferred final process destruction; their
final passing runs include it. None of those failed runs is claimed as passing.

The old line-growth driver sent bursts fast enough to produce unintended real
queue loss before reaching its allocation boundary. Paced batches now reach that
boundary; deliberate overflow still runs behind the guest barrier. Two captures
sampled in-progress long-line scrolling and failed strict glyph decoding. Pixel
checks now retry the same predicates for a bounded interval until accepted output
finishes rendering. Failed result records are retained in
`line-initial-result.json`, `line-render-attempt.json` and
`line-growth-render-attempt.json`. The final line run passes all prior predicates
and exact teardown. This is not an input-throughput benchmark.

An earlier pager run timed out on q after a rapid typeahead burst containing
Space, a navigation command that causes another repaint. The bounded no-replay
burst now has no navigation key. Final runs pass on both transports; this does
not claim that an overflowing finite queue preserves every key.

The historical M12d native sharing profile has not been migrated or executed as
M15e evidence; [QUAL-001](../../debt/QUAL-001.md) records that maintenance gap
without waiving acceptance criteria. M17's full compositor-domain/replacement
qualification is still required. No pointer delivery, arbitrary screen restoration,
output exclusivity, silent-transport-state reconstruction or physical LED/display
qualification is inferred from QEMU. Subsequent founder physical approval, with
the OOM exception, is recorded separately; independent milestone acceptance remains
pending. Capture-time JSON hardware fields retain their historical values.

PPM captures and large serial logs use lossless gzip. `manifest.json` hashes
archived evidence; `environment.json` pins source/tool versions. Result JSON pins
actual tested binaries and emulator commands. Documentation/evidence edits after
the code checkpoint do not alter the tested runtime.
