# M40c corrective qualification

- **Branch** `milestone_40c_dev`
- **Accepted reference** `milestone_40b` at `10138cb9c08034cc713bcf181e8913a9f8511e84`
- **Previously reviewed commit** `d62d9fa6cbf734a14db3b07e5e57442ea353b730` (review commits through `dd4ab13d`)
- **Corrective candidate commit** `73c91e037b38ec6c0373d5d71e24d880519dd907` (runtime through `cf3a06ee`)

## Corrections verified

- **R-M40c-01:** `payloads/terminal_grid.rs` tracks unpaired regional-indicator state (`ri_pending`) independently of catalog artwork availability across reads and reflow. `🇦🇦🇺🇸` renders two fallback cells followed by the US flag (matching standalone `🇺🇸` pixel-for-pixel and distinct from `🇦🇺`). [Flags witness](emoji-terminal-flags.png)
- **R-M40c-02:** `payloads/lib/emoji_picker.rs` implements `modal::Dialog` textbox clipboard methods (`text_selection`, `text_select_all`, `text_focus_at`, `text_replace`) and refreshes results after replacement. Pasting `evergreen` filters to the evergreen tree, `Ctrl+X` cuts the field, `Ctrl+V` restores it, and `Esc` leaves Editor's selection and document isolated. [Pasted search witness](emoji-search-pasted-tree.png)
- **DESKTOP-027:** Graphical Undo uses `Ctrl+Z` and graphical Cut uses `Ctrl+X` in Editor, File Manager, shared textboxes, and Paint text drafts, with aligned menu labels, manuals, and qualification drivers. Verified Editor `Ctrl+Z` (leaving clipboard intact) and `Ctrl+X`, dialog textbox `Ctrl+X`, File Manager `Ctrl+X` file move, Paint and JSON Editor `Ctrl+Z` Undo, and Terminal foreground job suspension (`Ctrl+Z` -> `$? == 148`).
- **PAINT-002:** `payloads/paint.rs` and `payloads/paint/label.rs` add active text draft selection (`Shift` + arrows/Home/End, `Ctrl+A`, visual selection highlight) and clipboard `Cut` (`Ctrl+X`), `Copy` (`Ctrl+C`), and `Paste` (`Ctrl+V`) with confirmed Cut and stale-epoch/cancel/replace protection. Verified multiline multibyte UTF-8 transfers between Editor and Paint active text drafts, confirmed Cut, `Esc` draft cancellation preserving canvas pixels and `Ctrl+Z` Undo, and preserved canvas image Copy/Paste. [Paint draft selection witness](paint-draft-selected.png)

## Builds and tests

| Check | Result |
| --- | --- |
| `just fmt` and `just lint` | Passed with zero warnings. |
| `just build-system` | Passed; produced `build/ponderosa-system.img` (`83ba932e...`). |
| `just test-editor-buffer` | 11 passed. |
| `just test-terminal-grid` | 17 passed (includes `unsupported_regional_indicator_pair_preserves_following_flag_across_reads_and_reflow`). |
| `just test-paint` | 22 passed (includes `text_draft_selection_cut_copy_paste_and_stale_cancellation`). |
| `just test-file-manager` | 71 passed (17 dialog, 18 Find, 36 File Manager). |
| `just test-window-policy` | 119 passed. |
| `just test-json-editor` | 40 passed (17 dialog, 23 JSON Editor). |
| `just qualify-m40c build/ponderosa-system.img build/m40a-vm004-boot-candidate/boot.img build/m40c-fixup-final --accel kvm` | Passed on KVM (4 vCPUs, 1 GiB). |
| `python3 tools/qualify_m39c_transfers.py --workflow move-confirm ... --accel kvm` | Passed (`Ctrl+X` File Manager move confirmation). |
| `python3 tools/qualify_m39c_transfers.py --workflow images ... --accel kvm` | Passed (Paint canvas image Copy/Paste and `Ctrl+Z` Undo). |

## Installed boot comparison

Interleaved five-boot comparison on Linux x86-64, KVM, QEMU 11.1.3, OVMF, 4 vCPUs, 1 GiB RAM, matching enrolled data partition:

| Median | Accepted M40b (`10138cb9`) | M40c fixup (`73c91e03`) | Delta |
| --- | ---: | ---: | ---: |
| Total to graphical sign-in | 9,309.44 ms | 9,313.24 ms | +3.80 ms (+0.04%) |
| Firmware and loader | 5,666.85 ms | 5,667.01 ms | +0.16 ms |
| Kernel and services | 3,642.60 ms | 3,644.90 ms | +2.31 ms |

Status: `within_threshold` (`potential_regression: false`), 5/5 successes on first attempt for both images. [Boot summary](boot-summary.json) · [Individual boots](boot-runs.tar.gz) · [Image hashes](images.sha256)
