# M39c corrective qualification — Pre-dispatch Copy To and Move To transfer error reporting (R39C-07)

- **Branch:** `milestone_39c_dev`
- **Accepted base:** `363f64c529eba04eb9a0a1cdff2ae91065e09ee6` (`milestone_39b`)
- **Previously reviewed tip:** `7922a5e928f007cb05b2bd9c74ea5c655c72a76a` (review recorded at `7ba6a5c8`)
- **Corrective runtime commit:** `301f3c2f613f2a9e4ed7627f8b5aef1f4400bae1` — Route pre-dispatch Copy To and Move To preparation errors through transfer error dialog

## Regression evidence

### R39C-07: Copy To and Move To preserve source and destination and present the shared transfer-error dialog on pre-dispatch failure

- **Host unit regression (`just test-file-manager`):** Added `picked_transfer_preparation_failure_preserves_operation_and_paths` in `payloads/file_manager/dialogs.rs` (28/28 passing in `file-manager-test`). Verified that when destination resolution returns `Err(-12)` after folder selection for both Copy To and Move To, `prepare_picked_transfer` returns the owned source buffer and error code, `TransferFailure` normalizes trailing slashes on the selected destination without allocating a duplicate path buffer, `transfer_target_paths` computes the intended child path, and `TransferErrorDialog` displays the expected title (`Copy failed` / `Move failed`), cause (`Out of memory (-12)`), and complete `From` and `To` paths. Also verified normal preparation moves `source` and resolves `destination` cleanly.
- **Fault-injected KVM guest verification:** Built a disposable copy of `file-manager` injecting `-12` on the picked-transfer destination resolver (`prepare_picked_transfer`) for the first two context-menu transfers (with subsequent allocations available) and booted it in a disposable installed disk copy:
  1. Right-clicked `~/m39a/settings.jsonc` (`{"candidate":42}`), chose **Copy to…**, and selected `/data/home/alice/m39a/backup`.
  2. File Manager displayed the `(560, 316)` owner-modal `Copy failed` dialog with `Out of memory (-12)`, `From /data/home/alice/m39a/settings.jsonc`, and `To /data/home/alice/m39a/backup/settings.jsonc`. Dismissing with `Esc` returned to the folder.
  3. Repeated with **Move to…** and the same destination `/data/home/alice/m39a/backup`: File Manager displayed the `(560, 316)` owner-modal `Move failed` dialog with `Out of memory (-12)` and both full paths, and dismissed cleanly with `Esc`.
  4. Verified File Manager remained usable after dismissal (navigated to `/data/home/alice` and back to `/data/home/alice/m39a`, observing both rows) and verified via `debugfs` disk readback that `/home/alice/m39a/settings.jsonc` retained `{"candidate":42}` and `/home/alice/m39a/backup/settings.jsonc` was absent.

[Copy To OOM dialog](copy-to-oom-dialog.png) · [Move To OOM dialog](move-to-oom-dialog.png)

## Affected regression & version checks

All executed on `build/ponderosa-system.img` (`ddd99a16088eb590bbbcd245969389a28937c603c43fb3995c7f4c6f58e90985`):

- `just fmt`, `just lint`, `git diff --check milestone_39b..HEAD`: passed
- `just test-window-policy test-editor-buffer test-paint test-font-viewer test-file-manager test-terminal-grid test-shell-rust test-settings test-shell-prompt`: passed (239 Rust tests including 28 in `file-manager-test`, plus native shell prompt check)
- `qualify_m39c_transfers.py --workflow files`: passed (KVM)
- `qualify_m39c_transfers.py --workflow partial-copy`: passed (KVM)
- `qualify_m39c_transfers.py --workflow move-confirm`: passed (KVM)
- `qualify_m39c_output.py`: passed (KVM; splash **Milestone 39c**, `fetch` and `/sys/summary` **0.39.3**)

## Boot-time qualification

Five fresh interleaved KVM boots per image comparing accepted M39b (`363f64c5`) and corrected M39c (`301f3c2f`) with identical enrolled data, 4 vCPUs, and 1 GiB RAM:

- **M39b reference median:** 9,312.961 ms (firmware/loader 5,674.615 ms, kernel/services 3,636.817 ms)
- **M39c candidate median:** 9,317.016 ms (firmware/loader 5,652.696 ms, kernel/services 3,672.130 ms)
- **Delta:** +4.055 ms (+0.044%, `within_threshold`)

[Boot summary](boot-summary.json) · [Per-boot records](boot-runs.tar.gz) · [Image fingerprints](images.sha256)

Physical ThinkPad P16 Gen 2 validation was not performed (M39c specifies no physical-hardware gate).
