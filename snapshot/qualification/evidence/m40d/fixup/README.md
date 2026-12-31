# M40d corrective evidence (BOOT-004, BOOT-005, SYSCALLS.md)

## Source and image fingerprints

- Base commit (`master`): `f2b55aa12782fa064d7b41c3876594dc04c97443`
- Accepted reference (`milestone_40c`): `a92bf12edecf8dfb30b951181bacd4f5da2311ff`
- Previously reviewed commit: `29a4392040a2f575274d9bc060afe89962e15a94` (review record `46fd6139`)
- Corrected runtime commit: `4b1ec4f538b585db046f970f54067a62c6fe8513`
- Enrolled data partition SHA-256 (equal on reference and candidate):
  `addc5bca5e50dc037795a1195518b1bfe3d8fa59bc30c1d4307ddc54dc653922`
- Production system image (`build/m40d-fixup-system.img`) SHA-256:
  `e960ca336857760de65fb4f0c835e6cc41df8dcab302a9220de3f0434672a769`
- Installed timing image (`build/m40d-fixup-installed/boot.img`) SHA-256:
  `d967122b695589e87feec62d3a5b5c4bbc05fdc702bc0ec99d2593ab8ddfc4f9`
- Production host debug ELF (`build/m40d-fixup-kernel.debug.elf`) SHA-256:
  `bd51719292e41bc26a5591e05185d03003489e0f3a865f6001ee359999d10ff6`

## BOOT-004 — ACPI PM timer wrap and scheduling-delay fix

`kernel/src/pm_timer.rs` previously checked `a <= b && b <= c && c.wrapping_sub(a) < 35795`
(non-wrapping, unmasked, 10 ms ceiling) and permanently latched `s.failed = true`
if the triple-read retry loop failed. Under 4-vCPU KVM, the 24-bit PM timer wraps
every 4.687 s (with the second wrap at ~9.374 s, coinciding with graphical sign-in)
and PIO VM exits can experience host scheduling or BQL delays exceeding 10 ms.

`ponderosa_core::counter::verified_sample` now verifies three reads in modular
arithmetic (`ab <= ac && ac <= mask / 2`), tolerating both 24-bit/32-bit wraps
and scheduling delays up to half a counter period while rejecting out-of-order
chipset ripple glitches. `pm_timer::now_ns` no longer latches `s.failed` on a
transient triple-read failure; `s.failed` remains latched only if `Counter::sample`
rejects a sample. `pm_timer::register` also initializes its baseline through
`verified_sample`.

### Boot-time comparison (4 vCPUs, 1 GiB RAM, KVM, fresh snapshots)

Ran `python3 tools/qualify_boot_time.py build/m40c-review-r3-installed/boot.img build/m40d-fixup-installed/boot.img build/m40d-fixup-boot-time --reference-commit a92bf12edecf8dfb30b951181bacd4f5da2311ff --candidate-commit 4b1ec4f538b585db046f970f54067a62c6fe8513 --accel kvm`.
Five of five reference boots and five of five candidate boots reached graphical
sign-in on their first attempt (zero retries, zero panics).

| Median, milliseconds | Accepted M40c | Corrected M40d |
| --- | ---: | ---: |
| Firmware and loader | 5667.76 | 5666.58 |
| Kernel and services | 3653.58 | 3641.08 |
| vCPU start through sign-in | 9322.99 | 9306.05 |

Delta: −16.94 ms (−0.18%), `within_threshold`.
[Summary](boot-summary.json) · [All ten attempts and serial logs](boot-runs.tar.gz)

## BOOT-005 — Bounded kernel panic traces

- Added `-C force-frame-pointers=yes` to `.cargo/config.toml` for `x86_64-unknown-none`
  while keeping `panic = "abort"`.
- Implemented bounded, lock-free, allocation-free frame-pointer validation in
  `ponderosa_core::backtrace::walk` (`MAX_FRAMES = 16`), checking 8-byte alignment,
  active stack bounds, strict forward progress, and kernel `.text` return addresses
  before every dereference.
- Updated `kernel/src/main.rs` and `kernel/src/arch.rs` to capture RIP, RSP, and RBP
  at panic-handler entry (`capture=panic-handler`), identify the CPU lock-free via
  `IA32_GS_BASE` validated against `CPUS` (or `cpu=early` before SMP), bound walks
  to the active CPU, task, or early-boot stack, and emit `PANIC_TRACE`, `PANIC_FRAME`,
  and `PANIC_TRACE_END` over `serial::emergency`.

### Guest verification (4 vCPUs, 1 GiB RAM, KVM)

All four scenarios passed and were symbolized with `llvm-addr2line -f -C -e <debug.elf>`
against the matching host debug ELF ([raw serial logs](panic-traces.tar.gz)):

1. **Known non-inlined call chain (`panic-trace=chain`)**:
   `PANIC_TRACE capture=panic-handler cpu=0 apic=0 rip=0xffffffff8014d8f7 rsp=0xffffc00000004e00 rbp=0xffffc00000004e40`
   -> `frames=7 stop=end`, resolving to `core::panicking::panic_fmt`,
   `ponderosa::panic_trace_inner`, `ponderosa::panic_trace_middle`,
   `ponderosa::panic_trace_outer`, `ponderosa::panic_trace_test`, `cpu_main`, `cpu_stack_entry`.
2. **Frame limit (`panic-trace=limit`)**:
   20-deep non-inlined recursion stopped cleanly at `frames=16 stop=frame-limit`,
   with caller frames resolving to `ponderosa::panic_trace_recurse`.
3. **Rejected frame (`panic-trace=rejected`)**:
   Corrupted saved RBP `0xdeadbeefcafebab1` preserved the panic message, CPU/RIP/RSP/RBP,
   and valid frames (`panic_fmt`, `panic_trace_rejected`, `panic_trace_test`), then stopped
   without faulting at `frames=3 stop=rejected-unaligned rejected=0xdeadbeefcafebab1`.
4. **Early-boot diagnostic (`boot-panic-test`)**:
   Preserved `FATAL panicked at kernel/src/main.rs:302:5: intentional early-boot diagnostic test`
   before `BOOT 3`, emitted `PANIC_TRACE capture=panic-handler cpu=early` with frames resolving
   to `core::panicking::panic_fmt`, `ponderosa::early_boot_test`, and `_start`, and halted cleanly.

## Additional verification

- `cargo test -p ponderosa-core`: 98/98 passed (including new `counter` and `backtrace` tests).
- `just fmt`, `cargo clippy --release --target x86_64-unknown-none -p ponderosa-kernel -- -D warnings`
  (production, `panic-trace-test`, and `boot-panic-test`), and `cargo clippy -p ponderosa-core --tests -- -D warnings`: passed.
- `just test-file-manager test-window-policy`: all suites passed.
- `python3 tools/ponderosa.py qualify --single --cpus 4 --ram 512`: passed on KVM (host vCPU overlap 1.913).
- `just qualify-m40d build/m40d-fixup-system.img build/m40a-vm004-boot-candidate/boot.img build/m40d-fixup-guest --accel kvm`: passed.
  [Installed serial](installed-serial.log.gz) · [fetch](fetch.txt) · [System summary](sys-summary.json)
