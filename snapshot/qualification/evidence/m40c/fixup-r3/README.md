# M40c third corrective qualification

- **Branch** `milestone_40c_dev`
- **Accepted reference** `milestone_40b` at `10138cb9c08034cc713bcf181e8913a9f8511e84`
- **Previously reviewed commit** `f8dae4e08972064d41f941c906a3728021347783` (review record at `ee218b9e`)
- **Corrective runtime commit** `6625b21a`

## Corrections verified

- **R-M40c-05:** Replaced bare `clipboard_action: Option<Command>` queueing in `payloads/editor.rs` with `PendingClipboard { command, revision, selection }`, `Editor::queue_clipboard`, `Editor::take_clipboard_action`, and `Editor::finish_clipboard`. `Editor::supersede_selection()` now advances `self.revision` and clears `self.clipboard_action`, retiring any queued clipboard command before dispatch. `queue_clipboard()` validates `Mode::Edit`, `self.focused`, and non-empty selection for Cut/Copy, advances `self.revision`, and captures the initiating revision and selection range. `take_clipboard_action()` verifies `request.revision == self.revision` and `self.selection() == request.selection` before starting a clipboard worker, and `finish_clipboard()` verifies both the captured revision and selection range before applying Cut or Paste. Added `just test-editor` with five focused regression tests covering menu and shortcut `Cut`/`Paste`/`Copy` superseded by `Undo` before dispatch, in-flight `Cut`/`Paste` superseded by `Undo` before completion, acknowledged `Cut` followed by `Undo`, benign `WINDOW_CONFIGURE` resize preservation, and retirement on navigation or focus loss. Added an installed guest check in `tools/qualify_m40c.py` exercising `Edit → Cut` immediately followed by `Ctrl+Z` in a single QMP batch and ordinary menu `Edit → Cut` + `Ctrl+Z`.

## Builds and tests

| Check | Result |
| --- | --- |
| `just fmt` | Passed. |
| `just lint` | Passed with zero warnings across payloads and all kernel feature configurations. |
| `just test-editor` | Passed (17 dialog/UI tests + 18 Editor tests, including 5 new R-M40c-05 regression tests). |
| `just test-editor-buffer` | Passed (11 buffer/history/Unicode 17 grapheme tests). |
| `just build-system` | Passed; produced `build/ponderosa-system.img` (`009d56f9...`). |
| `just qualify-m40c build/ponderosa-system.img build/m40a-vm004-boot-candidate/boot.img build/m40c-fixup3-guest --accel kvm` | Passed on KVM (splash, release `0.40.3`, Editor Undo/Tab repeat, R-M40c-05 menu `Edit → Cut` + immediate `Ctrl+Z`, picker clipboard, graphemes, clipboard bytes, Terminal emoji/flags/`Ctrl+Z`, and Paint text clipboard). |

## Preserved prior evidence

Only `payloads/editor.rs`, `justfile`, and `tools/qualify_m40c.py` changed after `ee218b9e`. Kernel, init, compositor, shell, greeter, Paint, Terminal, File Manager, JSON Editor, emoji atlas, and version configuration are unchanged. Prior boot-time comparison (`../review-final/boot-summary.json`), Paint image transfer, File Manager move-confirm, and recovery-shell job-control evidence remain valid and preserved unmodified. No syscall or kernel ABI changed; the living syscall reference and C/Rust wrapper libraries remain consistent without modification. [Image hashes](images.sha256)
