# M12a implementation evidence

This archive supports independent review, not milestone acceptance.
Executable source is `d6544931fb13ae58317fa682e93ea3e5b11c20d2` on local
`milestone_12a_dev`, based on accepted M11c `986e15e`.
[The handoff](../../../MILESTONE_HANDOFF.md) records scope, results and limitations.

## Runs and source correspondence

- `process/`: final clean-source native C/Rust process API runs, one/four CPUs,
  128 MiB, status passed and QEMU exit 33. Includes last-thread completion,
  publication/termination races, immutable concurrent waits and exact failure rollback.
- `init/`: 14 actual-guest supervision/configuration boots per CPU count. Every
  `result.json` reports passed. Each directory includes the packaged configuration,
  unmodified serial bytes and actual guest framebuffer capture. Expected-fatal
  cases pass by observing the correct guest terminal cause; a host stop afterward
  is not mistaken for guest success. Respawn results retain guest start_ns values
  proving the minimum interval for successful rapid exits.
- `preservation/`: full inherited one/four-CPU, 128 MiB qualification on clean
  `c004980`, both exit 33. The manifest is from the final four-CPU invocation;
  the one-CPU run immediately preceded it on the same clean source. Old unrelated
  build-directory matrix results were deliberately not copied. Original 120-second
  deadlines and SMP/VM overlap assertions remain.
- `ipc/`: focused four-CPU inherited cancellation/progress regression pass.
- `keyboard/`: focused keyboard regression and final normal boot/input on one/four
  CPUs. Normal VMs continue running until stopped by the observing host; null
  returncode is expected. Text snapshots accompany captured rendered output.
- `host/`: final formatting, 22 Rust/36 host tests, all configured Clippy profiles,
  normal full-system build, and standalone Rust wrapper format/Clippy checks.
  Empty wrapper/format logs mean successful silent commands; their exit codes
  were inspected as zero before archival.

`source-correspondence.json` records final source/artifact hashes and proves that
kernel/core/build tooling/default configuration did not change after the inherited
pair. It does not rewrite per-run provenance. Earlier init runs truthfully record
a parent commit and dirty tree: CPU1 predates diagnostic buffering; CPU4 contains
final init/service buffering. Their supervisor, parser and kernel behavior is
unchanged in final source. The later keyboard-only buffering change has its own
focused and normal one/four-CPU evidence. Focused keyboard results include matching
source hashes despite preceding the commit. Final normal results describe the
restored image's exact hash; rebuilding image containers can change their hash.

The six const-only entry corrections produced byte-identical binaries before and
after the correction; see `entry-const-correspondence.json`. The subsequent new
process fixture checks final-thread status and is covered by final clean-source
native runs. No historical run is represented as a rerun of later source.

Serial `.log.gz` and framebuffer `.txt.gz` files preserve original bytes, including
firmware CR sequences and captured blank display rows;
use `gzip -cd` to read them. PNGs are lossless format conversions of QMP PPM
captures, with identical decoded RGB bytes verified. `framebuffer-conversions.json`
records original PPM and RGB hashes. These are guest images, not reconstructed
illustrations. Result paths retain original build-directory names.

## Failures and their corrections

`attempts/` is additive historical evidence:

- `cpu4-ram128.*`: inherited qualification timeout while waiting for a transient
  IPC survivor-at-head state. The guest could already remove that survivor.
  `ipc-debug*` records a follow-up debugger examination: cancelled task retired,
  admission membership cleared, service/success counters progressed. A rejected
  debugger expression for an endpoint field is also retained and supplies no
  evidence. The valid task/state/counter observations support the diagnosis;
  they are not an assertion that every raw stack word is a frame.
  The test now checks stable removal of the cancelled head while preserving actual
  FIFO identity, expected completions and exact reclamation. Focused IPC and full
  inherited one/four-CPU passes follow the correction.
- `parse-order-interleaving-cpu4.*`: guest diagnostic fragments from concurrent
  services broke the strict complete-launch-record observation. Init and fixture
  writers now assemble short records without heap allocation, emitting one native
  console call per short line. All 14 four-CPU cases subsequently passed.
- `keyboard-diagnostic-interleaving-cpu1.*`: analogous startup record interleaving
  under concurrent init launches. The actual keyboard program now uses the same
  bounded writer; focused and normal one/four-CPU passes follow. Host regular
  expressions were not weakened.

Dynamic startup mappings also exposed two inherited fixture assumptions: a low
address hole had shrunk, and eager startup commitment was omitted from the demand
survivor baseline. Those fixtures now measure/account for the actual mappings;
production VM behavior and failure assertions remain intact. No failure or skipped
hardware run is relabeled as a pass.

## Reproduction

From the milestone branch, with the repository's documented toolchain, OVMF,
QEMU and QMP access:

```sh
just fmt
just test
just lint
rustfmt --edition 2024 --check payloads/lib/ponderosa.rs payloads/example.rs
clippy-driver --edition 2024 --target x86_64-unknown-none \
  --crate-name ponderosa_syscall --crate-type rlib payloads/lib/ponderosa.rs \
  -o /tmp/m12a-ponderosa-syscall.rlib -D warnings \
  -D clippy::undocumented_unsafe_blocks
python3 tools/ponderosa.py qualify --single --cpus 1 --ram 128
python3 tools/ponderosa.py qualify --single --cpus 4 --ram 128
python3 tools/qualify_m12a.py --ipc --cpus 4
python3 tools/qualify_m12a.py --cpus 1
python3 tools/qualify_m12a.py --cpus 4 --no-build
python3 tools/qualify_init.py --cpus 1
python3 tools/qualify_init.py --cpus 4
python3 tools/qualify_m11c.py --cpus 1
python3 tools/qualify_m11c.py --cpus 4 --no-build
python3 tools/ponderosa.py build
python3 tools/qualify_m11c.py --normal --cpus 1 --no-build
python3 tools/qualify_m11c.py --normal --cpus 4 --no-build
```

Tools package fixtures and observe actual guest execution; no host parsing,
launching, supervision decision or synthetic payload output substitutes for guest
functionality. The final build is normal, with real init and default configuration.
All guest runs here use QEMU q35/TCG with HPET and 128 MiB. Other platforms, a broader
RAM/CPU matrix and real ThinkPad execution are unverified; M15 retains the approved
physical integration requirement. ELF-001's remedy remains submitted for independent
closure, not self-certified closure.
