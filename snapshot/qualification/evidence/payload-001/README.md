# PAYLOAD-001 implementation evidence

Local branch: `payload_001_dev`. Accepted base:
`d7d8cda349c97c1f9c6e5873c164163dde69c324` (`milestone_06`). This debt
remedy is separate from M7 and changes no production kernel syscall behavior.

Implemented all 14 production calls in freestanding C and no_std Rust wrappers,
fixed-width descriptor bindings, minimal process entry/link support, two examples,
the living `docs/SYSCALLS.md` contract and qualification integration. Existing
founder-provided maintenance requirements in IMPL_AGENT.md and REVIEW_AGENT.md
are retained with this delivery. No assembly test migration is required.

Observed passing commands:

```
python3 tools/ponderosa.py payloads --qualification
python3 tools/ponderosa.py qualify --single --cpus 1 --ram 128
python3 tools/ponderosa.py qualify --single --cpus 4 --ram 128
python3 -m unittest discover -s tools -p 'test_*.py'
cargo fmt --all -- --check
rustfmt --edition 2024 --check payloads/lib/ponderosa.rs payloads/example.rs
rustc --edition=2024 --target x86_64-unknown-none --crate-type=rlib -D warnings payloads/lib/ponderosa.rs -o build/wrapper-check.rlib
python3 tools/ponderosa.py build
just lint
cargo test -p ponderosa-core
```

Both saved guest logs contain `PAYLOAD C PASS` and `PAYLOAD Rust PASS`.
The harness additionally checks exact frame reclamation after each language
process. Existing M6, VM, demand, commitment, cancellation and OOM qualification
passed on both CPU configurations. The 4-CPU measured host overlap was 2.010.
Host-tool tests: 17 passed. JSON files record commands, hashes and results;
paths inside them refer to the original build directory.

During implementation the initial Rust object used assert macros, which required
unlinked core panic/format routines. Explicit checks now report failure through
production console/exit calls and keep the standalone examples freestanding.
The host evidence fixture initially lacked the new language tokens; it was
updated and now tests rejection when either is absent.

No physical hardware run or independent review was performed. PAYLOAD-001 remains
open pending independent validation of the reference, wrappers and observed
results. The accepted M6 review/handoff and milestone tags are unchanged. No push
or milestone acceptance is part of this implementation. The small flat RX
payload loader remains bootstrap scaffolding until M10; writable globals are
rejected by this example linker script and should use stack/VM storage.
