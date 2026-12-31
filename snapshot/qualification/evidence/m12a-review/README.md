# Independent M12a review evidence

Reviewed submission: `d32d85780f188622a16cbcc177d02a69d898795f` on
`milestone_12a_dev`, accepted base `986e15eb01eb1b24618f4cbb11db22c1113ae1aa`.
See the root MILESTONE_REVIEW.md for findings and disposition. These are review
records, not acceptance or publication. Guest runs used the clean submission.
No production source was modified or instrumented by this reviewer.

## Contents and limits

- `process/`: native public C/Rust process tests on one/four CPUs, with original
  serial bytes, return codes, source commit and image/kernel/firmware hashes.
- `init/`: all 14 supplied configuration/supervision cases at each CPU count.
  Configuration, serial output, run provenance and real QMP captures are retained.
  Expected-fatal boots are observed then stopped by the host, not reported as a
  normal guest success exit. These 28 passes do not cover all approved cases.
- `preservation/`: independent inherited qualification on one/four CPUs, with
  the corresponding manifest saved immediately after each run. Both exit 33.
- `keyboard/`: actual keyboard regression and normal boot/input demonstrations.
  The host supplies key transitions through virtio devices; the guest performs
  discovery, translation and console output. Normal VMs are host-stopped after
  observation. Source/image hashes remain in original result files.
- `host/`: host checks, build/lint logs, toolchain/source fingerprints and exact
  sequential regression commands/results. The source-state record was captured
  before review documentation was added. `remaining-results.json` records command
  exit codes and includes build time; per-guest JSON gives guest-run duration.
- `host/reproduce_wait_race.py`, `host/wait_race.rs`, `host/wait-race.log.gz`:
  deterministic lost-wakeup reproduction. The Python script extracts actual
  Completion::finish, unlink and registration code, adding only a rendezvous
  between registration's two flag loads. Host mutex/notification scaffolding
  substitutes for the IRQ-safe lock and scheduler. This proves the bad interleaving;
  it is not a guest reproduction and does not substitute for the requested guest
  regression. It prints the source hash and asserts COMPLETE with no registration
  and no generation change. Exit zero means the defect was reproduced.
- `framebuffer-conversions.json`: raw PPM SHA256 and decoded RGB hashes. PNG
  conversions are lossless and were compared pixel-for-pixel to source captures.
- `SHA256SUMS`: hashes of the archived files, excluding itself.

The reviewer visually inspected the four-CPU parse_order capture and normal
keyboard editing output. The parse_order framebuffer shows interleaving of a beta
launch line with service output; serial whole-record matching still passes.
This supports nonblocking N12A-01, not framebuffer-line atomicity.

`.log.gz`, `.stderr.gz` and `.txt.gz` preserve original bytes, including firmware
control characters and framebuffer text snapshots. Use `gzip -cd` to inspect.
Result files retain original build paths; image hashes are per-run identities,
not claims that the final restored normal image equals qualification images.
The sandbox initially denied QMP socket binding; that failed host attempt is
retained under `host/`. The approved retry enabled local sockets and ran the
unmodified guest harness. No guest pass is inferred from the failed attempt.

## Reproduction commands

Use the pinned repository toolchain, OVMF and QEMU, with permission to bind a local
Unix QMP socket. Run image-generating commands sequentially:

```sh
just test
just fmt
rustfmt --edition 2024 --check payloads/lib/ponderosa.rs payloads/example.rs
clippy-driver --edition 2024 --target x86_64-unknown-none \
  --crate-name ponderosa_syscall --crate-type rlib payloads/lib/ponderosa.rs \
  -o /tmp/m12a-review-ponderosa.rlib -D warnings \
  -D clippy::undocumented_unsafe_blocks
python3 tools/qualify_m12a.py --cpus 1
python3 tools/qualify_m12a.py --cpus 4 --no-build
python3 tools/qualify_init.py --cpus 1
python3 tools/qualify_init.py --cpus 4
python3 tools/ponderosa.py qualify --single --cpus 1 --ram 128
python3 tools/ponderosa.py qualify --single --cpus 4 --ram 128
python3 tools/qualify_m11c.py --cpus 1
python3 tools/qualify_m11c.py --cpus 4 --no-build
just lint
python3 tools/ponderosa.py build
python3 tools/qualify_m11c.py --normal --cpus 1 --no-build
python3 tools/qualify_m11c.py --normal --cpus 4 --no-build
mkdir -p /tmp/m12a-review
python3 qualification/evidence/m12a-review/host/reproduce_wait_race.py
```

The last command is specific to the reviewed source shape and intentionally
fails if the defect's extracted code no longer matches. Adapt the regression
alongside the implementation fix; do not mistake loss of the reproduction for
validation of a correction without reviewing its new synchronization protocol.

Missing mandatory scenarios are enumerated in R12A-02, not silently treated as
passes. Physical hardware is unverified under the approved M11–M14 QEMU-only
schedule. No next-milestone work, integration, tag or push occurred.
