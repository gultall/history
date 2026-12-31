# M39c corrective qualification — Distinguishable file move confirmations (R39C-04)

- **Branch:** `milestone_39c_dev`
- **Accepted base:** `363f64c529eba04eb9a0a1cdff2ae91065e09ee6` (`milestone_39b`)
- **Previously reviewed tip:** `4ad5340c66dae9297f0c2e67ab8fdf740f66e935` (review recorded at `c85a8a46`)
- **Corrective runtime commit:** `c0dd051128af1a156a32210b016619e94c6be498` — Show complete wrapped source and destination paths in move confirmation

## Regression evidence

### R39C-04: Move confirmation shows complete source and intended destination paths

- **Host unit regressions (`just test-file-manager`):** Added three tests in `payloads/file_manager/dialogs.rs` (`move_confirmation_distinguishes_long_shared_prefix_paths_and_shows_target`, `move_confirmation_preserves_and_scrolls_very_long_and_non_utf8_paths`, and `move_confirmation_defaults_to_no_and_preserves_cancel_and_reset_semantics`; 24/24 passing in `file-manager-test`). Verified zero silent truncation past the old 160-byte `Line` limit, pixel-accurate line wrapping within the viewport, distinct visible text for long shared-prefix names (`first` vs `second`) and intended destination target paths, full scrolling for >400-byte and non-UTF-8 (`\xFF`) paths, safe `No` default, `Left`+`Enter` acceptance, `Esc`/`WINDOW_CLOSE` cancellation, and `WINDOW_RESET` clearing an armed `Yes` press.
- **Installed KVM regression (`tools/qualify_m39c_transfers.py --workflow move-confirm`):** Exercised on `build/ponderosa-system.img` (`7caeb75c03fcfea511173c4edbaafed6903fcf318e125aa73da59a23200b4a3e`):
  1. **Shared-prefix replacement pair:** Cut `autumn-field-notes-autumn-field-notes-autumn-field-notes-first` and `...-second` from `~/harvest` into `~/archive` where both targets already existed with distinct contents. Both `(560, 296)` confirmation dialogs displayed the complete wrapped `From` and intended replacement `To` paths and were visually distinct (`crop_first.tobytes() != crop_second.tobytes()`).
  2. **Cancellation and offer preservation:** Pressing `Esc` on the first confirmation preserved both `~/harvest/...-first` (`src-first`) and `~/archive/...-first` (`dst-first`) and kept the clipboard Cut offer alive for a second `Ctrl+V` confirmation.
  3. **Acceptance:** Confirming the second move (`Left` + `Enter`) replaced `~/archive/...-second` with `src-second`, removed `~/harvest/...-second`, and left the first pair untouched.
  4. **Long legal native name scrolling:** Cut a 216-byte filename (`very-long-archive-record-...-tail-alpha`, >240-byte full paths) into `~/archive`, confirmed the scrollbar appeared, scrolled to the bottom with `End` to reveal the complete `To` tail (`crop_top.tobytes() != crop_bottom.tobytes()`), and canceled with `Esc` leaving both files intact.

[First confirmation](move-confirm-first-dialog.png) · [Second confirmation](move-confirm-second-dialog.png) · [Long path top](move-confirm-long-top-dialog.png) · [Long path scrolled to bottom](move-confirm-long-bottom-dialog.png)

## Affected regression & version checks

All executed on `build/ponderosa-system.img` (`7caeb75c03fcfea511173c4edbaafed6903fcf318e125aa73da59a23200b4a3e`):

- `just fmt`, `just lint`, `git diff --check milestone_39b..HEAD`: passed
- `just test-window-policy test-editor-buffer test-paint test-font-viewer test-file-manager test-terminal-grid test-shell-rust test-settings test-shell-prompt`: passed
- `qualify_m39c_transfers.py --workflow move-confirm`: passed (KVM)
- `qualify_m39c_transfers.py --workflow files`: passed (KVM)
- `qualify_m39c_output.py`: passed (KVM; splash **Milestone 39c**, `fetch` and `/sys/summary` **0.39.3**)

## Boot-time qualification

Five fresh interleaved KVM boots per image comparing accepted M39b (`363f64c5`) and corrected M39c (`c0dd0511`) with identical enrolled data, 4 vCPUs, and 1 GiB RAM:

- **M39b reference median:** 9,327.5 ms (firmware/loader 5,663.8 ms, kernel/services 3,647.8 ms)
- **M39c candidate median:** 9,381.2 ms (firmware/loader 5,675.7 ms, kernel/services 3,716.0 ms)
- **Delta:** +53.7 ms (+0.58%, `within_threshold`)

[Boot summary](boot-summary.json) · [Per-boot records](boot-runs.tar.gz) · [Image fingerprints](images.sha256)

Physical ThinkPad P16 Gen 2 validation was not performed (M39c specifies no physical-hardware gate).
