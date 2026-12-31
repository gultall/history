# M40d second corrective evidence (BOOT-005 unsafe reader & entry chains, M14 clock note)

## Source and image fingerprints

- Base commit (`master`): `f2b55aa12782fa064d7b41c3876594dc04c97443`
- Accepted reference (`milestone_40c`): `a92bf12edecf8dfb30b951181bacd4f5da2311ff`
- Previously reviewed commit: `d88192ea283eeb92de28dd2a7b90a265ec88848e` (review record `85ddf8ef`)
- Corrected runtime commit: `df7ce703bfec1a0a58e16c8c3328315b0a7e3dbc`
- Documentation follow-up commit: `fa2b08c7848e7917677b9cf72e25045bc377c880`
- Enrolled data partition SHA-256 (equal on reference and candidate):
  `addc5bca5e50dc037795a1195518b1bfe3d8fa59bc30c1d4307ddc54dc653922`
- Production system image (`build/m40d-fixup-r2-system.img`) SHA-256:
  `981d71bc1125854018f5beb6a029ffcc50b07184c7c9cfb768b75a30aaddc4fc`
- Installed timing image (`build/m40d-fixup-r2-installed/boot.img`) SHA-256:
  `5e9eba6c065538327afe9a4a3022df6e5c3796e39414fe2685661a006a6dc994`
- Production host debug ELF (`build/m40d-fixup-r2-kernel.debug.elf`) SHA-256:
  `221e7e4edd7854344265716820ec2840a1d58d96fa56a8467e13687bfe60143f`

## BOOT-005 — Architecture-level stack reader and entry frame termination

- Replaced typed Rust `ptr::read::<u64>` calls in `kernel/src/arch.rs` (`emit_panic_trace`)
  with `read_stack_frame_words`, which uses inline x86-64 `mov` instructions
  (`options(readonly, nostack, preserves_flags)`) to load raw architectural machine
  words from the verified mapped stack extent `[fp, fp + 16)`. This avoids Rust
  typed-read initialization preconditions when a damaged saved frame link lands on
  uninitialized stack storage or struct padding.
- Terminated kernel frame chains (`xor rbp, rbp`) after `save_regs` at all privilege
  and stack transitions in `kernel/src/entry.S`:
  - `syscall_save` before `call syscall_dispatch` (user RBP saved in trap frame).
  - `interrupt_common` CPL3 `#PF` path before `call page_fault_dispatch`.
  - `interrupt_common` scheduler-stack switch (`mov rsp, gs:[24]`) before `call interrupt_dispatch`.
- Documented the address-bounds-only contract of `ponderosa_core::backtrace::walk` in
  `core/src/backtrace.rs` and added unit test
  `rejects_aligned_in_stack_non_frame_after_valid_frame`.
- Added the `panic-trace=aligned` diagnostic case in `kernel/src/main.rs` and
  `kernel/src/boot.rs`, redirecting a frame link to an 8-byte aligned, strictly
  advancing in-stack `AlignedNonFrame` containing `MaybeUninit<u64>` in word 0 and
  non-kernel sentinel `0x0000_0000_0040_1234` in word 1.

### Guest verification (4 vCPUs, 1 GiB RAM, KVM)

All five scenarios passed and were symbolized with `llvm-addr2line -f -C -e <debug.elf>`
(subtracting 1 for call-site attribution) against the matching host debug ELF
([raw serial logs and symbol lists](panic-traces.tar.gz)):

1. **Known non-inlined call chain (`panic-trace=chain`)**:
   `PANIC_TRACE capture=panic-handler cpu=0 apic=0 rip=0xffffffff800de167 rsp=0xffffc00000004e00 rbp=0xffffc00000004e40`
   -> `frames=7 stop=end`, resolving to `core::panicking::panic_fmt`,
   `ponderosa::panic_trace_inner`, `ponderosa::panic_trace_middle`,
   `ponderosa::panic_trace_outer`, `ponderosa::panic_trace_test`, `cpu_main`, `cpu_stack_entry`.
2. **Frame limit (`panic-trace=limit`)**:
   20-deep non-inlined recursion stopped cleanly at `frames=16 stop=frame-limit`,
   with caller frames resolving to `ponderosa::panic_trace_recurse`.
3. **Rejected unaligned frame (`panic-trace=rejected`)**:
   Corrupted saved RBP `0xdeadbeefcafebab1` preserved the panic message, CPU/RIP/RSP/RBP,
   and valid frames (`panic_fmt`, `panic_trace_rejected`, `panic_trace_test`), then stopped
   without dereferencing at `frames=3 stop=rejected-unaligned rejected=0xdeadbeefcafebab1`.
4. **Rejected aligned in-stack non-frame (`panic-trace=aligned`)**:
   Redirected saved RBP to an aligned in-stack `AlignedNonFrame` (uninitialized word 0,
   invalid return address `0x0000000000401234` in word 1), preserving the panic message,
   CPU/RIP/RSP/RBP, and valid frames (`panic_fmt`, `panic_trace_aligned_inner`,
   `panic_trace_aligned_rejected`), reading through `read_stack_frame_words`, and stopping
   cleanly at `frames=3 stop=rejected-invalid-return rejected=0x0000000000401234`.
5. **Early-boot diagnostic (`boot-panic-test`)**:
   Preserved `FATAL panicked at kernel/src/main.rs:302:5: intentional early-boot diagnostic test`
   before `BOOT 3`, emitted `PANIC_TRACE capture=panic-handler cpu=early` with frames resolving
   to `core::panicking::panic_fmt`, `ponderosa::early_boot_test`, and `_start`, and halted cleanly.

## Nonblocking documentation note

- Updated `docs/M14-IMPLEMENTATION.md` (`Shared monotonic clock`) to reflect the M40d
  BOOT-004 policy: exhausted triple-read retries return a transient error for that call
  without permanently latching source failure, while an extension failure still latches.

## Re-run of invalidated qualification checks

### Boot-time comparison (4 vCPUs, 1 GiB RAM, KVM, fresh snapshots)

Ran `python3 tools/qualify_boot_time.py build/m40c-review-r3-installed/boot.img build/m40d-fixup-r2-installed/boot.img build/m40d-fixup-r2-boot-time --reference-commit a92bf12edecf8dfb30b951181bacd4f5da2311ff --candidate-commit df7ce703bfec1a0a58e16c8c3328315b0a7e3dbc --accel kvm`.
Five of five reference boots and five of five candidate boots reached graphical
sign-in on their first attempt (zero retries, zero panics).

| Median, milliseconds | Accepted M40c | Corrected M40d |
| --- | ---: | ---: |
| Firmware and loader | 5672.97 | 5674.13 |
| Kernel and services | 3680.69 | 3343.10 |
| vCPU start through sign-in | 9353.60 | 9018.39 |

Delta: −335.21 ms (−3.58%), `within_threshold`.
[Summary](boot-summary.json) · [All ten attempts and serial logs](boot-runs.tar.gz)

### Additional verification

- `cargo test -p ponderosa-core`: 99/99 passed (1 ignored ELAN replay).
- `just fmt`, `cargo clippy -p ponderosa-core --tests -- -D warnings`, and
  `cargo clippy --release --target x86_64-unknown-none -p ponderosa-kernel -- -D warnings`
  (production, `panic-trace-test`, and `boot-panic-test`): passed with zero warnings.
- `python3 tools/ponderosa.py qualify --single --cpus 4 --ram 512`: passed on KVM
  (host vCPU overlap 1.733), re-verifying syscall/interrupt entry and native filesystem ABI.
- `just qualify-m40d build/m40d-fixup-r2-system.img build/m40a-vm004-boot-candidate/boot.img build/m40d-fixup-r2-guest --accel kvm`:
  passed (`kvm: installed File Manager drag, transfer outcomes and refresh passed`).
  [Installed serial](installed-serial.log.gz) · [fetch](fetch.txt) · [System summary](sys-summary.json)
- Unaffected host suites (`just test-file-manager test-window-policy`) and prior
  transfer/ABI/window-policy evidence remain applicable because neither File Manager,
  compositor, nor syscall ABI changed.
