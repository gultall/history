# M12d R12D-01 correction evidence

Local implementation correction from `eba03f2`; no acceptance or publication is
claimed. The reviewer owns the separate `m12d-review` record. The complete required
coverage map and fixture limits are in `docs/M12d-CORRECTIONS.md`.

The pinned platform is recorded in platform.json and checked by every build.
QEMU used q35, multithreaded TCG, 128 MiB, one/four CPUs, OVMF and two virtio
keyboards (zero for the explicit empty-seat mode). Native mechanism assertions
run inside Ponderosa; graphical checks inject real QMP keys and inspect guest pixels.

Executed successfully:

- `python3 tools/qualify_m12d.py --cpus 1`: native exit 33, held-before-bind A,
  normal two-keyboard AB/hello/version, actual init respawn, empty seat.
- `python3 tools/qualify_m12d.py --cpus 4`: the same five modes passed. Native
  logs include each required new schedule marker and exact resource reclamation.
- `just test`: 23 Rust and 40 Python tests passed.
- `just fmt` and `rustfmt --check payloads/lib/ponderosa.rs payloads/seat.rs` passed.
- `just lint` and explicit seat-tests-only Clippy with `-D warnings` passed.
- `just build` restored the default normal image.

`all-1.log`/`all-4.log` retain actual runner results, `native-1.log`/`native-4.log`
retain guest assertions, and named serial/result files cover real boots. Captures
are lossless conversions of QMP framebuffer dumps. The held-console images show
uppercase A produced by keyboard B while Shift was already held on A before
init's ordinary discovery/open/bind. Version/console captures are from the normal
four-CPU mode and include Milestone 12d plus actual AB/hello output.

Failure history is retained and not counted as passing evidence:

1. The first thread fixture returned negative read errors through the unsigned
   32-bit thread exit status. The kernel correctly returned ECANCELED; the fixture
   compared the widened exit status with -125. It now stores the i64 syscall result
   separately and exits the thread with status zero. The diagnostic retry is in
   `attempt-thread-status.log`; the preceding run failed at the same assertion.
2. The initial shared READ/SYNC fixture paused READ while holding its process VM
   guard. Its controller/competing syscall needed that same guard, so the fixture
   timed out. It now pre-creates the contender and pauses after VM release while
   retaining the actual reservation. `attempt-reservation-fixture.log` records it.
3. Growing the test family caused compiler inlining to exceed the bootstrap
   probe's one-page stack. `attempt-fixture-stack.log` records the user guard fault.
   The family now runs on an explicitly funded ordinary 16 KiB thread stack.
4. A new malformed-read test expected EINVAL for nonzero flags; the existing
   unchanged generic file descriptor contract correctly returns EOPNOTSUPP.
   The test/reference clarification preserves that ABI. See
   `attempt-flags-expectation.log`.
5. The first Clippy pass rejected a let-then-return expression in a qualification
   metadata query. `attempt-lint.log` is retained. The direct-expression cleanup
   passed the rerun. Native runs precede that syntax-only cleanup; no runtime
   behavior or test assertion changed. The reviewer will execute the final commit.

The malformed-descriptor marker was added to the host's required-marker list
between the CPU1 and CPU4 runs; its guest assertion already passed in CPU1.
Earlier successful native iterations informed fixture development but are not
substitutes for the archived final all-mode runs.

The reviewer independently ran original-tip M11b/M11c/M12a/IPC and startup
regressions before this correction. They are not repeated or claimed as correction-
agent execution: this change adds opt-in qualification coverage and a doc
clarification, with no new production behavior. No physical ThinkPad execution,
raw-input isolation or revocation is claimed. Those remain M15/M17 obligations.
