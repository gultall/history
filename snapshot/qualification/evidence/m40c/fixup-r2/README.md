# M40c second corrective qualification

- **Branch** `milestone_40c_dev`
- **Accepted reference** `milestone_40b` at `10138cb9c08034cc713bcf181e8913a9f8511e84`
- **Previously reviewed commit** `9989efd86995b1864a2fd1a7fe13586a4447b61f` (review record at `548cf79c`)
- **Corrective runtime commit** `365089f4` (with documentation fix at `a9895c19`)

## Corrections verified

- **R-M40c-03 (DESKTOP-027):** Updated both user-guide passages in `README.md` (`#use-the-graphical-clipboard` and `#undo-edits-and-insert-emoji`) to document **Ctrl+X** for Cut in Editor, File Manager, Paint text drafts, and dialog text fields, and **Ctrl+Z** for Editor Undo. Audited `docs/M39c-IMPLEMENTATION.md`, `docs/M40c-DESIGN.md`, and application manuals under `payloads/commands/definitions/` for consistent bindings.
- **R-M40c-04 (PAINT-002):** Replaced untyped `state.action` queueing for Paint clipboard commands with `PendingClipboard` (`action`, `target`, `epoch`, `text_range`) and `Paint::take_clipboard_command()` in `payloads/paint.rs`. Every state-changing input (`key`, `WINDOW_BUTTON` down, `WINDOW_RESET`, `WINDOW_CLOSE`, `begin_form`, `handle_action`, `open`, `submit`, and non-clipboard menu actions) calls `bump_clipboard_epoch()`, advancing `clipboard_epoch` and clearing `pending_clipboard`. Before starting any clipboard job, `take_clipboard_command()` validates `pending.epoch == self.clipboard_epoch`, verifies the initiating target (`Text` vs `Canvas`) still matches `self.form`, and for text Cut/Copy verifies the selection range is unchanged. Added regression test `queued_clipboard_commands_retire_on_cancel_replace_or_edit_before_dispatch` covering pre-dispatch Escape cancellation, Escape + replacement draft, intervening edits for Cut/Copy, canvas Paste followed by draft open, and benign `WINDOW_CONFIGURE` preservation.

## Builds and tests

| Check | Result |
| --- | --- |
| `just fmt` | Passed. |
| `just lint` | Passed with zero warnings across payloads and all kernel feature configurations. |
| `just test-paint` | Passed (17 UI/dialog tests + 23 Paint tests, including `queued_clipboard_commands_retire_on_cancel_replace_or_edit_before_dispatch`). |
| `just build-system` | Passed; produced `build/ponderosa-system.img` (`36f5b75b...`). |
| `just qualify-m40c build/ponderosa-system.img build/m40a-vm004-boot-candidate/boot.img build/m40c-fixup2-guest --accel kvm` | Passed on KVM (splash, release, Editor Undo/Tab repeat, picker clipboard, graphemes, clipboard bytes, Terminal emoji/flags/Ctrl+Z, and Paint text clipboard). |
| `python3 tools/qualify_m39c_transfers.py build/ponderosa-system.img build/m40a-vm004-boot-candidate/boot.img build/m40c-fixup2-images --workflow images --accel kvm` | Passed on KVM (Paint canvas image Copy/Paste and `Ctrl+Z` Undo). |

## Preserved prior evidence

Only `README.md` and `payloads/paint.rs` changed after `548cf79c`. Kernel, init, compositor, shell, greeter, Editor, Terminal, File Manager, JSON Editor, emoji atlas, and version configuration are unchanged. Prior boot-time comparison (`../fixup/boot-summary.json` and `../review-corrective/boot-summary.json`), File Manager move-confirm, and recovery-shell job-control evidence remain valid and preserved unmodified. [Image hashes](images.sha256)
