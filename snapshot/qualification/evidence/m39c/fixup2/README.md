# M39c corrective qualification — Paint pointer ownership on input reset (R39C-03)

- **Branch:** `milestone_39c_dev`
- **Accepted base:** `363f64c529eba04eb9a0a1cdff2ae91065e09ee6` (`milestone_39b`)
- **Previously reviewed tip:** `efe5d340b604e1ac62704c40dabba4c9819bbcb5` (review recorded at `cec2043c`)
- **Corrective runtime commit:** `7d2e5427c906d9dddd9904313ef3605989b13d1c` — Clear Paint selection and image-draft pointer ownership on input reset (R39C-03)

## Regression evidence

### R39C-03: Paint clears pointer ownership across input reset

- **Host unit regressions (`just test-paint`):** Added `tests::selection_drag_stops_on_input_reset` and `tests::image_draft_drag_stops_on_input_reset` in `payloads/paint.rs`. Both tests failed against `cec2043c` (reproducing the retained `selecting` flag and `image_draft.grabbed` offset across `WINDOW_RESET`) and passed after `7d2e5427` (21/21 passing in `paint-test`). Both also verify document pixels and previous Undo preservation.
- **Installed KVM regression (`tools/qualify_m39c_transfers.py --workflow paint-reset`):** Exercised both gestures in installed Paint on `build/ponderosa-system.img` (`a2d238ef1759468d3ab205893e7bf6e6856509396ce919b2deb6ec4c39ec9b7e`):
  1. **Select Rectangle:** Dragged from `(20, 20)` to `(45, 48)`, switched to Terminal via `Alt+Tab`, released the left button in Terminal, returned to Paint via `Alt+Tab`, and hovered unpressed at `(105, 90)` and `(140, 120)`. The dashed selection outline stayed stationary at `(20, 20)..(45, 48)`.
  2. **Pasted PNG image draft:** Pasted `/data/m39c-alpha.png` copied from Image Viewer, dragged the draft to `(45, 48)`, switched to Terminal via `Alt+Tab`, released the button there, returned via `Alt+Tab`, hovered unpressed at `(105, 90)`, and pressed `Enter`. Saved `reset-commit.png` matched all six expected composited pixels at `(45, 48)` while `(105, 90)` remained pure white `(255, 255, 255)`. `Ctrl+Z` restored a pure-white canvas (`reset-undo.png`).

[Selection after focus return](paint-select-after-return.png) · [Selection after unpressed hover](paint-select-after-hover.png) · [Image draft after unpressed hover](paint-draft-after-hover.png) · [Committed PNG](reset-commit.png) · [Undone PNG](reset-undo.png)

## Affected regression & version checks

All executed on `build/ponderosa-system.img` (`a2d238ef1759468d3ab205893e7bf6e6856509396ce919b2deb6ec4c39ec9b7e`):

- `just fmt`, `just lint`, `git diff --check milestone_39b..HEAD`: passed
- `just test-window-policy test-editor-buffer test-paint test-font-viewer test-file-manager test-terminal-grid test-shell-rust test-settings test-shell-prompt`: passed
- `qualify_m39c_transfers.py --workflow paint-reset`: passed (KVM)
- `qualify_m39c_transfers.py --workflow images`: passed (KVM)
- `qualify_m39c_output.py`: passed (KVM; splash **Milestone 39c**, `fetch` and `/sys/summary` **0.39.3**)
- `qualify_m39c_fixup.py --rounds 1`: passed (KVM; Paint disabled Copy passed; 67,108,816-byte Editor Copy 547.8 ms, Paste 623.0 ms, `cmp` verified)

## Boot-time qualification

Five fresh interleaved KVM boots per image comparing accepted M39b (`363f64c5`) and corrected M39c (`7d2e5427`) with identical enrolled data, 4 vCPUs, and 1 GiB RAM:

- **M39b reference median:** 9,406.1 ms (firmware/loader 5,663.8 ms, kernel/services 3,729.0 ms)
- **M39c candidate median:** 9,372.2 ms (firmware/loader 5,669.9 ms, kernel/services 3,702.3 ms)
- **Delta:** -33.9 ms (-0.36%, `within_threshold`)

[Boot summary](boot-summary.json) · [Per-boot records](boot-runs.tar.gz) · [Image fingerprints](images.sha256)

Physical ThinkPad P16 Gen 2 validation was not performed (M39c specifies no physical-hardware gate).
