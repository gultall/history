# M40f corrective qualification — R40F-01

Runtime commit: `80127364c186ba5ceb453e8356bcc82f50dd50d0` (on `milestone_40f_dev`,
base `5f7637115b9732d1b62a3742643f714606c3a636`).

## Summary

- **R40F-01:** `Builder::flush` in `payloads/lib/markdown_preview.rs` now wraps
  non-verbatim lines using `Builder::wrap_point`, which shares `advance_column`
  and `line_start_x` (indentation + active list marker width) with
  `Builder::line`, expanding tabs to 4-column stops during measurement as well
  as placement and allowing line breaks at both `' '` and `'\t'`.
- Verbatim `Face::Code` and `Face::Table(_)` rows retain their unwrapped layout
  and horizontal scrollbar panning.

## Verification

- `just fmt`, `just lint`, `just test-editor` (18 UI, 1 text raster, 23 Editor
  including two new tab-wrapping regressions), `just test-editor-buffer` (11),
  and `just test-manual-rendering` (17) passed.
- Both new unit tests (`tab_expanded_prose_wraps_within_pane_columns_and_preserves_trailing_link`
  and `tab_wrapping_accounts_for_indentation_markers_and_headings_while_keeping_code_verbatim`)
  were verified to fail before the fix and pass after it.
- Built `build/m40f-fixup-system.img` and `build/m40f-fixup-installed/boot.img`
  ([SHA-256](images.sha256)).
- Passed `just qualify-m40f build/m40f-fixup-system.img build/m40a-vm004-boot-candidate/boot.img build/m40f-fixup-demo --accel kvm --build-date 2026.12.08`:
  - Verified splash **Milestone 40f** (`2026.12.08`), `fetch` and `/sys/summary`
    **0.40.6**, README byte-for-byte save (`d193844df751d9dc4263752c6df1b62b25b16be32bda0fb35a097a2258908e1d`),
    wide-table horizontal panning ([wide-table-panned.png](wide-table-panned.png)),
    unfinished code fence, Undo, save/reopen, and the new R40F-01 tab-paragraph
    regression on open ([tab-paragraph-open.png](tab-paragraph-open.png)) and
    after narrowing resize ([tab-paragraph-resized.png](tab-paragraph-resized.png)).
- Passed KVM boot-time qualification comparing accepted M40e
  (`5f7637115b9732d1b62a3742643f714606c3a636`) and corrected M40f
  (`80127364c186ba5ceb453e8356bcc82f50dd50d0`) across 5+5 fresh interleaved
  boots (`9,333.02 ms` vs `9,303.51 ms`, `-29.51 ms / -0.32%`, `within_threshold`).
  [Boot summary](boot-summary.json) · [Individual runs](boot-runs.tar.gz) · [Guest serial](desktop-serial.log.gz)
