# Independent M13a review evidence

Reviewer-owned evidence, 2026-11-15. Accepted base `254846e35e2dd06c48e47a6d3852626f4a0755be`;
initial submission `06d20392d6dfcd443e229b037d044e87b324cdb7`; corrected implementation
`5ec96c1e5dc22093877bcda4cc46f3652609fa05`. Corrections were committed by a separate
implementation agent after the reviewer's actual-source reproductions. See
`initial-findings.md` and the authoritative root `MILESTONE_REVIEW.md`.

Environment: Rust 1.99.0, Clang 23.1.5, QEMU 11.1.3, q35/TCG multi, 128 MiB,
repository-pinned OVMF, one/four vCPUs. Kernel manifests retain exact commands,
tool versions, firmware/image hashes and host CPU affinity. `source_dirty=true`
reflects reviewer report/evidence files; runtime sources match the final committed
implementation. Initial/final source and normal artifact fingerprints are in
`initial-source.json` and `final-source.json`.

## Independently executed commands

| Command | Result and files |
| --- | --- |
| `just test test-shell test-shell-history test-command-errors` | PASS: initial 27 Rust/41 Python, parser/history ASan/UBSan and write/cp failures; `host.log` |
| `just qualify-m13a` | First confined attempt failed at QMP socket startup (`guest.log`). Authorized rerun passed both CPU counts, native/interactive commands, startup, echo, history, all nine clock cases (`guest-authorized.log`, `initial-guest/`, `clock/`). |
| Reviewer actual-source cmp tests (commands in initial-findings.md) | Three reproduced failures on initial source; `cmp-{short-read,read-error,output-error}.log`, `cmp_review.c` |
| `just --tempdir /tmp test-cmp` | PASS all 12 ASan/UBSan cases independently, `cmp-corrected-tests-tmp.log`. Plain `just test-cmp` failed before executing due read-only recipe directory (`cmp-corrected-tests.log`). |
| Recompile reviewer cmp adapter against corrected cmp, run no argument / `read-error` / `output` | PASS expected 0/2/2, `cmp-corrected-review.log` |
| Actual RTC decoder compiled with rustc and input `[0,0,0,1,1,150,19,6,128]` | Initial invalid date accepted; final correctly None. `rtc-invalid-year.log`, `rtc-corrected-year.log` |
| `just test` on final corrected implementation | PASS 28 Rust/41 Python, `final-host.log` |
| `just qualify-shell-startup` | PASS one/four-CPU initial/respawn prompt, four-CPU delayed required work/fatal required failure, normal rebuild; `startup.log`, `final-guest/` |
| `python3 tools/qualify_init.py --cpus 4 --case parse_order all_completed respawn_zero` | PASS three actual supervision regressions, `init-regressions.log`, `init/` |
| `python3 tools/ponderosa.py qualify --single --cpus 1 --ram 128` | PASS guest exit 33; `kernel1.log`, `kernel1-serial.log`, `kernel1-manifest.json` |
| `python3 tools/ponderosa.py qualify --single --cpus 4 --ram 128` | PASS guest exit 33, concurrent vCPU execution; `kernel4.log`, `kernel4-serial.log`, `kernel4-manifest.json` |
| `python3 tools/qualify_m12d.py --cpus 4 --mode normal` | PASS retained two-keyboard echo application, `echo-regression.log`, `echo/` |
| `just lint` | PASS configured freestanding payload/Clippy matrix, `lint.log` |
| `cargo clippy -p ponderosa-kernel --target x86_64-unknown-none --all-targets --features seat-tests-only -- -D warnings` | PASS, `seat-lint.log` |
| `rustfmt --edition 2024 --check payloads/lib/ponderosa.rs payloads/example.rs`; `just fmt` | PASS, `standalone-fmt.log`, `final-fmt.log` |
| `python3 tools/qualify_m13a.py --cpus 4` | PASS rebuilt corrected cmp and RTC kernel, all native/interactive command checks; `corrected-guest.log`, `final-guest/console-4/` |
| `python3 tools/qualify_m13a.py --cpus 4 --normal-smoke` | PASS final default-image build, twenty separate utilities, omitted optional probe, actual version/help/write/cat/now/empty command; `final-default.log`, `final-guest/default-4/`, `final-payload_inventory.json`, `final-version.jsonc` |
| `python3 tools/qualify_m13a_clock.py` on final default image | PASS all nine cases on final normal image; `final-clock.log`, `final-clock/` |

Kernel qualification was selected because this milestone changes shared segmented
heap/VFS traversal and syscall dispatch. Its inherited assertions cover allocation,
VM, concurrency, process creation/grants/waits, IPC, filesystem cancellation/races,
rollback and exact reclamation; the one/four-CPU runs also observe the 4/8/16/34
FS-001 traversal counts. It is not a full CPU/RAM matrix. Final cmp correction was
checked both through direct failure tests and real guest command execution.
The subsequent RTC field guard did not alter shell/init/heap code; final guest and
clock checks revalidate the affected time path without repeating unaffected tests.

The reviewer visually inspected actual initial/final version screenshots, initial
startup prompt, and final clear/home capture. Automated checks additionally compare
exact glyph pixels, prompt placement, editing behavior and blank cleared rows.
Compressed PPMs retain captured guest pixels: `gzip -dc capture.ppm.gz > /tmp/view.ppm`.
Host `zoneinfo` cross-checks of the accepted exact DST vectors are in
`time-vectors.txt`; these do not substitute for the controlled RTC guest boots.

No physical run, complete CPU/RAM matrix, every historical init/input scenario,
serial-only clear boot or live combined history/input-loss/OOM injection is claimed.
ASan/UBSan used `detect_leaks=0`; explicit live allocation/handle counts verify
cleanup. QMP requires authorized local socket access; fetch/remote inspection
also required the execution environment outside confinement. No automatic-review
rejection occurred. Remote snapshots here are prepublication observations only.
Postpublication results belong in the final reviewer handoff, not this tagged tree.

## RTC reproducer

```rust
#[path="/ARCHIVE/checkout/core/src/civil.rs"] mod civil;
fn main() {
    println!("{:?}", civil::rtc_epoch([0,0,0,1,1,150,19,6,128]));
}
```

Compiled independently with `rustc --edition=2024 /tmp/m13a-rtc-review.rs` against
the initial and corrected actual module. The fuller core test vectors are in
`core/src/civil.rs` and were independently run with `just test`.
