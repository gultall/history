# M39c corrective qualification — Identifiable partial-copy errors and recoverable move preparation (R39C-05, R39C-06)

- **Branch:** `milestone_39c_dev`
- **Accepted base:** `363f64c529eba04eb9a0a1cdff2ae91065e09ee6` (`milestone_39b`)
- **Previously reviewed tip:** `54e4e8b57a37132a8cc4d94cab567164cc254944` (review recorded at `526ca383`)
- **Corrective runtime commit:** `bc548321e504006ecc51ff36452c9e15013eee25` — Show complete wrapped transfer-error paths and keep move preparation recoverable

## Regression evidence

### R39C-05: Partial-copy and transfer errors show complete source and intended destination paths

- **Host unit regressions (`just test-file-manager`):** Added two tests in `payloads/file_manager/dialogs.rs` (`transfer_error_distinguishes_long_shared_prefix_partial_copy_destinations` and `transfer_error_preserves_advice_claim_state_scrolling_and_dismissal`; 27/27 passing in `file-manager-test`). Verified complete escaped `From` and intended `To` (`model::child(destination, basename(source))`) paths without 160-byte truncation, distinct wrapped visible lines for long shared-prefix destinations ending in `-west/records` vs `-east/records`, preserved cause, partial-copy advice, and claimed-move advice, keyboard/wheel scrolling for >240-byte non-UTF-8 paths, and dismissal/`WINDOW_RESET` behavior.
- **Installed KVM regression (`tools/qualify_m39c_transfers.py --workflow partial-copy`):** Exercised on `build/ponderosa-system.img` (`c54fbfeec0a90cef9e4b3829472df2b1e2ff97081cc526c60c3c36a0137b2eb6`):
  1. Copied `~/source/records` (containing a regular file `note.txt` and an unsupported symbolic link `link -> note.txt`) once and pasted into two writable long shared-prefix destinations ending in `-west` and `-east`.
  2. Both `(560, 316)` error dialogs displayed `Unsupported operation (-95)`, `Inspect the destination for a partial copy.`, the complete `From` source path, and the complete wrapped intended `To` child path (`...-west/records` vs `...-east/records`), and were visually distinct (`crop_west.tobytes() != crop_east.tobytes()`).
  3. Confirmed both distinct partial directories existed on disk, the source remained readable, and File Manager remained usable after dismissing each dialog with `Esc`.

[Partial-copy error (west)](partial-copy-west-dialog.png) · [Partial-copy error (east)](partial-copy-east-dialog.png)

### R39C-06: Recoverable move confirmation preparation failure preserves File Manager and unclaimed Cut

- **Host unit regression (`just test-file-manager`):** Added `move_confirmation_error_classification_distinguishes_local_vs_parent_failure` in `payloads/file_manager/dialogs.rs`, verifying that local preparation errors (`Err(-12)`) and modal allocation/layout errors with a live parent connection map to recoverable `MoveConfirm::LocalError(code)` before claiming the offer, while a destroyed parent connection propagates as a terminal error and a cleanly closed parent cancels.
- **Fault-injected KVM guest verification:** Built a disposable copy of `file-manager` injecting a single `-12` on the first `escape_path` call during move confirmation preparation and booted it in a disposable installed disk copy:
  1. Cut `~/from/doc.txt` (`src-bytes`) and pasted into `~/to` (with existing `~/to/doc.txt` = `dst-bytes`).
  2. File Manager remained open and displayed the `(560, 316)` pre-dispatch error dialog (`Out of memory (-12)` with `From /data/home/alice/from/doc.txt` and `To /data/home/alice/to/doc.txt`, without partial-copy or re-cut advice).
  3. Dismissing with `Esc` left File Manager usable and both files intact (`src-bytes` and `dst-bytes`).
  4. Pasting a second time (`Ctrl+V`) opened the `(560, 296)` move confirmation using the preserved unclaimed Cut offer, and confirming (`Left` + `Enter`) replaced `~/to/doc.txt` with `src-bytes` and removed `~/from/doc.txt`.

[Pre-dispatch OOM error dialog](move-prep-oom-dialog.png)

## Affected regression & version checks

All executed on `build/ponderosa-system.img` (`c54fbfeec0a90cef9e4b3829472df2b1e2ff97081cc526c60c3c36a0137b2eb6`):

- `just fmt`, `just lint`, `git diff --check milestone_39b..HEAD`: passed
- `just test-window-policy test-editor-buffer test-paint test-font-viewer test-file-manager test-terminal-grid test-shell-rust test-settings test-shell-prompt`: passed (238 Rust tests including 27 in `file-manager-test`, plus native shell prompt check)
- `qualify_m39c_transfers.py --workflow partial-copy`: passed (KVM)
- `qualify_m39c_transfers.py --workflow move-confirm`: passed (KVM)
- `qualify_m39c_transfers.py --workflow files`: passed (KVM)
- `qualify_m39c_output.py`: passed (KVM; splash **Milestone 39c**, `fetch` and `/sys/summary` **0.39.3**)

## Boot-time qualification

Five fresh interleaved KVM boots per image comparing accepted M39b (`363f64c5`) and corrected M39c (`bc548321`) with identical enrolled data, 4 vCPUs, and 1 GiB RAM:

- **M39b reference median:** 9,313.7 ms (firmware/loader 5,660.7 ms, kernel/services 3,649.4 ms)
- **M39c candidate median:** 9,349.6 ms (firmware/loader 5,672.5 ms, kernel/services 3,701.1 ms)
- **Delta:** +35.9 ms (+0.39%, `within_threshold`)

[Boot summary](boot-summary.json) · [Per-boot records](boot-runs.tar.gz) · [Image fingerprints](images.sha256)

Physical ThinkPad P16 Gen 2 validation was not performed (M39c specifies no physical-hardware gate).
