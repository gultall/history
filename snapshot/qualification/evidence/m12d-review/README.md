# Independent M12d review evidence

Initial submission: `eba03f2f2a64179a95614b29eb2c8f521da25df6` on
`milestone_12d_dev`, accepted base `321ed1b8db54b64989245352b63907e317111880`.
This directory contains reviewer executions, not copies of the implementation
agent's submitted evidence. `source-sha256.json` fingerprints the initial runtime,
payload, build and configuration sources. They were checked unchanged after all
initial executions below. Review documentation was the only working-tree addition.

Environment: see `platform.json` and `rustc.txt`; QEMU q35, multithreaded TCG,
128 MiB, one/four CPUs, repository-selected OVMF. QMP injects real key transitions;
guest code performs discovery, grant use, synchronization and line editing.
Native fixtures inject source reports/timing/allocation failures into production
kernel paths; they do not substitute for real two-device demonstrations.

## Initial independent executions

All commands ran from the repository root:

| Command | Observed result |
| --- | --- |
| `python3 tools/qualify_m12d.py --cpus 1` | Native PASS/exit 33; subsequent sandboxed graphical start failed at QMP socket startup. Combined command failed; retained in m12d-review-1.log. |
| `python3 tools/qualify_m12d.py --cpus 1 --mode normal` | PASS after socket access escalation; two keyboards, AB/hello glyph checks and M12d version pixels. |
| `python3 tools/qualify_m12d.py --cpus 1 --mode respawn` | PASS: partial old report and replacement initial SYNC with held Shift. |
| `python3 tools/qualify_m12d.py --cpus 1 --mode empty` | PASS: zero keyboards, startup/other services continue. |
| `python3 tools/qualify_m12d.py --cpus 4` | All four modes PASS, native exit 33. |
| `just test` | PASS: 23 Rust and 40 Python tests. |
| `just fmt` | PASS. |
| `just lint` | PASS configured feature matrix. |
| `rustfmt --check payloads/lib/ponderosa.rs payloads/seat.rs` | PASS. |
| `cargo clippy -p ponderosa-kernel --target x86_64-unknown-none --all-targets --features seat-tests-only -- -D warnings` | PASS. |
| `python3 tools/qualify_m11b.py --cpus 4` | PASS, exit 33; direct keyboard/loss/transport/lifetime/cancellation coverage. |
| `python3 tools/qualify_m11c.py --cpus 4` | PASS, exit 33; direct consumer/editing/growth/loss/removal/reclamation. |
| `python3 tools/qualify_m12a.py --cpus 4` | PASS, exit 33; spawn/grants/rollback/termination/publication. |
| `python3 tools/qualify_m12a.py --cpus 4 --ipc` | PASS, exit 33; nested VM/GRAPH wait and cancellation/FIFO. |

The first sandboxed graphical socket startup failed before a guest result; the escalated retry passed. Git
fetch likewise needed escalation because `.git` is read-only in the sandbox;
remote queries needed escalation for the host SSH configuration. The escalated
fetch and remote query succeeded. Remote master and peeled M12c were exactly the
accepted base; M12d was absent. No publication command was issued.

The M12c regression invocation was:

```python
# PYTHONPATH=tools python3; cwd repository root
from pathlib import Path
import qualify_m12c as q
import os
root = Path('/ARCHIVE/checkout/build/m12d-review-startup')
q.scenario(root, 4, 'delay')
q.scenario(root, 4, 'failure', failure=True)
for name in ['PONDEROSA_INIT_CONFIG', 'PONDEROSA_SERVICE_TESTS', 'PONDEROSA_VERSION_CONFIG']:
    os.environ.pop(name, None)
q.ponderosa.build()
```

Both scenarios and the restored default full-image build passed. The failure
case is an expected negative guest outcome, not a failed test. Its retained
framebuffer is `startup-failure.png`. Normal `version.png` and `console.png` are
lossless conversions of the newly captured four-CPU PPMs, visually inspected
by the reviewer; pixel assertions also checked Milestone 12d, AB and hello.
Serial/log/result files record actual guest output. Version packaging uses the
single config/version.jsonc snapshot, independently compared by the harness.

Host tests/lint overlapped early QEMU execution; they did not alter tracked
sources or write the disk image. All guest image builds/demonstrations were
serialized. Original source fingerprints were rechecked afterward. No test was
reclassified as passed based only on an implementation-agent claim.

## Limits and correction request

These passes do not establish the missing controlled schedules documented as
R12D-01 in the review. In particular an aggregate waiter counter does not prove
which side of the park transition received a wake. Original fixtures do not
force the required two-seat assignment and complete lifecycle/commit race matrix.
The implementation agent was asked to supply corrections and a coverage matrix;
independent corrected execution remains necessary before acceptance.

The full inherited CPU/RAM matrix and all init/version variants were not rerun:
unchanged cases retain prior accepted evidence. Physical ThinkPad execution was
not performed; the founder-approved M11–M14 QEMU-only schedule retains that gate
at M15. Raw-open isolation and domain revocation remain explicitly due at M17.

## Corrected independent execution and final disposition

The earlier limits above describe the initial review, preserved in
`initial-review.md`. R12D-01 was corrected separately by the implementation agent
in `5996f01aa7aa223eef4d92e8b2c54a082db1ad10`. The reviewer inspected that complete
diff and mapped docs/M12d-CORRECTIONS.md to the actual assertions. No implementation
correction was authored by the reviewer.

Final reviewer commands ran sequentially, without another build process:

```
python3 tools/qualify_m12d.py --cpus 1
python3 tools/qualify_m12d.py --cpus 4
just test
just fmt
just lint
cargo clippy -p ponderosa-kernel --target x86_64-unknown-none --all-targets --features seat-tests-only -- -D warnings
just build
```

Every command passed (combined shell exit 0). Both CPU counts passed all five
modes: expanded native (exit 33), held-before-bind, normal, respawn and empty.
Host tests again passed 23 Rust / 40 Python cases. Final source hashes were
verified unchanged after execution. The full default image was restored, and
its packaged version bytes were compared with config/version.jsonc.

`corrected/` contains final source/commit identity, serial logs, command logs,
result files, final image/kernel/version hashes and freshly converted screenshots.
The reviewer visually inspected held-console.png (actual A) and version.png
(actual Milestone 12d). Pixel assertions also independently checked A, AB, hello
and the version label. Original unaffected regression evidence remains applicable:
correction changes opt-in tests/hooks and documentation, with equivalent explicit
SYNC guard release and an init gate omitted from normal builds.

Observed native results include all 13 controlled report/release/terminal/cancel
wait schedules, exact runnable publication counts, actual BLOCKED inspection,
READ/SYNC commit winners and queue preservation, competing seats, exact BIND
source sequence/routed suffix, UNBIND/removal/retirement boundaries, independent
loss/whole-report retention and exact fit, all new grant kinds, pre-grant loss
preservation, retained-old/fresh subscription separation, seat spawn allocation
rollback, no-allocation successful operations and exact final frame/slab recovery.

The final report closes R12D-01 and accepts M12d. No mandatory criterion remains
unverified. Physical execution remains explicitly deferred to M15 and raw-input
isolation/revocation to M17. Publication is a subsequent operation; this evidence
records no remote success in advance. `remote-before.txt` and `tags-before.txt`
preserve the prepublication ref state. Remote results belong in the final reviewer
handoff, without rewriting this tagged evidence.
