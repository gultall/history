# M8a publication-aware handle unlink evidence

The founder approved handle-only unlink in the implementation conversation. This
supersedes the pre-amendment name-based API/evidence under ../m8a. Final executable
source commit is `c1d79f8`; source-state.json records all executable source hashes
and verifies that every file matches that commit. Subsequent work is handoff and
evidence only. No independent acceptance, integration, push or tag is claimed.

## Actual checks

| Command/check | Result |
| --- | --- |
| `just fmt lint test` | PASS: rustfmt, all configured warning-denied Clippy variants, 16 Rust tests, 19 Python tests |
| `rustfmt --edition 2024 --check payloads/lib/ponderosa.rs payloads/example.rs payloads/binding.rs` | PASS |
| `rustc --edition=2024 --target x86_64-unknown-none --crate-type=rlib -D warnings payloads/lib/ponderosa.rs -o /tmp/m8a-handle-unlink.rlib` | PASS |
| `python3 tools/ponderosa.py qualify --single --cpus 1 --ram 128` | PASS, exit 33, 36.16 s, baseline 31250 |
| Same with `--cpus 4` | PASS, exit 33, 18.31 s, baseline 31174; actual CPU overlap 2.008 and independent VM overlap 2.591 |
| `just build` | PASS; normal image restored |
| `python3 tools/demo_m1.py --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 4 --ram 128 --width 1600 --height 1200 --capture-splash --seconds 0 --output build/m8a-handle-unlink-normal4` | PASS |
| Same demonstration with 1 CPU, default 1280x800, no splash capture, output build/m8a-handle-unlink-normal1 | PASS |
| `python3 tools/check_framebuffer.py build/m8a-handle-unlink-normal4/framebuffer.ppm build/m8a-handle-unlink-normal4/serial.log` | PASS, 307200 boot-row pixels, zero mismatches |
| Visual inspection of normal4 framebuffer and splash | PASS; real IPC sum 338350, VM/demand, mutex, semaphore and A/B/C visible |
| ThinkPad testing | UNVERIFIED |

The raw serial logs, result JSONs and manifests contain exact QEMU commands,
platform pins, artifact hashes and observed guest markers. PNGs are lossless QMP
PPM conversions for viewing. The larger normal4 capture preserves boot rows while
all demonstrations execute; normal1 retains the default display geometry.

## Focused guest assertions

The real C payload checks publication handles, rights/type/anonymous/stale errors,
lookup-only OPEN_UNLINK denial, ordinary-handle unlink denial, alias selection,
replacement safety, and two runnable threads concurrently unlinking the same
binding (exactly one succeeds). The Rust binding payload publishes/opens through
the production library, obtains SEND plus independent unlink authority, closes its
directory handle, and pauses. The driver exhausts real managed RAM; the Rust guest
then unlinks using only its retained handle and receives the previously queued
record without allocation. Both languages execute the modified ABI.

Kernel assertions inject every publish name/entry/output-handle allocation failure
(three sites) and open allocation failures, with exact frame recovery and no
partial publication or transient receiver closure. They exercise 5000-byte names,
unlink at namespace revision exhaustion, stale bindings after republication of
the same endpoint, and authorized opens pinned before unlink/replacement.

Each paused producer/consumer reservation is unlinked at zero free frames before
its cancellation cleanup is released. One/two-slot rings, copies across chunks,
preemption/migration, shutdown and reclamation retain the existing coverage.
Session teardown with a retained binding returns ECANCELED, preserves object
handles and reclaims exact baselines. Inherited VM/TLB, commitment/OOM, process
isolation, mutex/semaphore, parking and reaper regressions also passed.

The initial failed guest is retained in initial/wakeup-reclamation-assertion.log.
A test incorrectly expected the free count to remain zero after waking an open
waiter; that continuation can legitimately free its staging/handle pages. The
post-wakeup equality was removed, while real exhaustion before teardown, status
checks, allocation-free unlink cases and exact final recovery remain. Initial
Rust assert linkage and Clippy borrow issues were also corrected before final
checks. No failed attempt is counted as a pass.

One-CPU qualification predates the local implementation commit and has a dirty
source flag; its executable files match the recorded final hashes. Four-CPU
qualification and normal demonstrations run the committed executable sources.
Dirty flags also reflect evidence/docs being prepared. Physical qualification and
independent acceptance remain outstanding.
