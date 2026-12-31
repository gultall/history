# M38c reservation-close and syscall-reference corrections

The working branch is `milestone_38c_dev` on accepted M38b
`bf4a90b4f85b178278573e55e9ad573f3b1ec55e`. The independent reviewer examined
`9e8f92ba3569873d979b9ae896b7f56bc20db2db` and recorded R38C-10 and R38C-11 at
`fea27927b905f027472a2f2f6e4b65b810230ac3`. Subsequent commits on the branch:

- `885f67f8` / `290a5702`: founder-requested parallel clean host build follow-up.
- `f017a218`: **R38C-10** — order installer handle close against reviewed reservation publication (`kernel/src/block/admin/install.rs`, `kernel/src/threads.rs`, `docs/ARCHITECTURE.md`). This is the final production runtime commit.
- `84b54d33`: **R38C-11** — document Call 59 (`install_review`) errors by operation (`docs/SYSCALLS.md`).
- `eabed8f9`: opt-in `m38c-install-close-test` and `close-race` / Submit-error regression coverage (`kernel/Cargo.toml`, `kernel/src/block/admin/install.rs`, `kernel/src/block/admin/install/review.rs`, `kernel/src/threads.rs`, `kernel/src/vfs.rs`, `payloads/bitblast/execute.rs`, `tools/ponderosa.py`, `tools/qualify_m38c_installer.py`).

## Finding resolutions

- **R38C-10 (reservation close ordering).** Previously `InstallOpen::close` checked `self.active` before calling `review::close`. If a sibling closed the handle after `InstallOpen::reserve` revalidated it under the review and disk gates, but before `self.active` became true, `close` skipped `review::close`, waited on the per-disk gate, and released only that single disk—leaving the other target disk reserved and the review pointing at the closed open. `threads::close` now passes `&Process` to `InstallOpen::close`, which unconditionally takes `review::close` (review gate before disk gates) whenever `process.installer_review` is set, while preserving the per-disk `installing` fallback for scoped storage fixtures (`m38c-storage-fixture`).
  - **Regression coverage:** Opt-in `close-race` fixture (`PONDEROSA_M38C_INSTALL_REVIEW_TEST=close-race`, kernel feature `m38c-install-close-test`) pauses `reserve` on the second disk after handle revalidation while holding both gates until a sibling thread detaches the handle and queues on a gate. On KVM, the guest logged `installer close test: detached while waiting on review gate`, completed both syscalls without abort/write/exit, and independently rescanned both disks with `boot=Ok(0) data=Ok(0)` while preserving both target disk SHA-256 digests.
  - **Scoped fixture preservation:** Built `storage-fixture.img` (`PONDEROSA_M29B_TESTS=1`) and ran `qualify_m29b.run_abi_probe` on KVM; `M29b storage ABI and input isolation PASS` and unchanged target digest verified.
- **R38C-11 (Call 59 ABI documentation).** Updated `docs/SYSCALLS.md#call-59--local-installation-plan-review-m38c` to remove the non-existent `ENOTTY` error and document `Submit`, `Confirm`, and `Abort` errors by operation, matching kernel dispatch (`EBADF` for absent/wrong-kind handles, `EINVAL` for wrong descriptor sizes or non-install filesystem handles, `EOPNOTSUPP` for unsupported versions/flags/GPT edit modes, `ESTALE` for revision/GPT mismatch during capture, and `ECANCELED` for login retirement/termination/wait cancellation during capture). Both `payloads/lib/ponderosa.h` and `payloads/lib/ponderosa.rs` forward operands and raw `RAX` unchanged and needed no wrapper edits.
  - **Regression coverage:** `check_submit_errors` in `payloads/bitblast/execute.rs` (executed during the `close-race` KVM run) verified `-22` (short review/disk/plan descriptors and partition handle), `-95` (version 2 and nonzero flags), `-116` (mismatched revision), and `-9` (semaphore handle).

## Qualification and boot timing

All guest runs executed on Linux x86-64 with QEMU 11.1.3, OVMF, and KVM (`/dev/kvm` accessible).

| Boot median (5 fresh snapshots/image, 4 vCPUs, 1 GiB, KVM) | Accepted M38b (`bf4a90b4`) | Candidate M38c (`f017a218`) |
| --- | ---: | ---: |
| Firmware and loader | 5.713 s | 5.670 s |
| Kernel and services | 3.379 s | 3.671 s |
| Total to graphical sign-in | 9.105 s | 9.329 s |

Total median delta is **+224.1 ms (+2.46%)**, below the 10% and 250 ms confirmation threshold (`status: within_threshold`). [Boot summary](boot-summary.json) · [Boot runs](boot-runs.tar.gz) · [Image fingerprints](images.sha256) · [Guest logs](guest-runs.tar.gz)

| Check | Result |
| --- | --- |
| `tools/qualify_m38c_installer.py ... --case close-race --retain ... --accel kvm` | Passed: `detached while waiting on review gate`, `boot=Ok(0) data=Ok(0)`, Submit error assertions passed, both target digests unchanged. |
| `tools/qualify_m38c_installer.py ... --case approve --verify-boot --accel kvm` (fresh split) | Passed: cold boot mounted data PARTUUID `ARCHIVE-ID-065` and admitted newly enrolled owner. |
| `tools/qualify_m38c_installer.py ... --case approve --retain ... --verify-boot --accel kvm` (keep-data split) | Passed: preserved GPT maps and data disk bytes; cold boot mounted PARTUUID `ARCHIVE-ID-059`, read retained home file, reported `0.38.3`, flushed storage on shutdown. |
| `tools/qualify_m38c_installer.py ... --case cancel --retain ... --accel kvm` | Passed: preserved both target disk digests. |
| `qualification/evidence/m38c/guest-proof.py` on installed candidate | Passed: splash pixels (`Milestone 38c`), `fetch`/`/sys/summary` (`0.38.3`), native launch, config read, writable `/tmp`, clean shutdown. |
| `qualify_m29b.run_abi_probe` on `storage-fixture.img` (`PONDEROSA_M29B_TESTS=1`) | Passed: scoped storage fixture ABI and isolation check passed with target disk unchanged. |
| Host checks (`just fmt`, `just lint`, feature/fixture Clippy, `git diff --check`, 91 `ponderosa-core` tests, 18 init + 1 settings tests, 3 cache + 3 boot-time + 28 ponderosa tests) | All passed. |

Physical ThinkPad P16 Gen 2 validation of the corrected live image (`a80666e3b156d6ede1ba19b7a4f4f28d1aafd63f82a460a831bf91b238772359`) remains unavailable in this environment and is still required under the physical-hardware gate.
