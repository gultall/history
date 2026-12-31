# M39c corrective qualification — Full-budget transfer and Paint disabled Copy

- **Branch:** `milestone_39c_dev`
- **Accepted base:** `363f64c529eba04eb9a0a1cdff2ae91065e09ee6` (`milestone_39b`)
- **Previously reviewed tip:** `f7237906f4cbb0de21e69c5dd6146dc38c47310c` (review recorded at `99154f1d`)
- **Corrective runtime commits:**
  - `fe212b25` — Enforce disabled menu availability across keyboard, pointer, and shortcuts (R39C-02)
  - `2c2920ac` — Use blocking receive with deadline watchdog for clipboard exchanges (R39C-01)

## Regression evidence

### R39C-01: Repeatable 64 MiB full-budget transfer

`tools/qualify_m39c_fixup.py` exercised three consecutive full-budget transfers of an exact 67,108,816-byte multiline UTF-8 document (total charged size exactly 64 MiB: 8-byte item ID + 16-byte representation header + 24-byte `text/plain;charset=utf-8` MIME name + 67,108,816 payload bytes) between two independently launched Editor windows under KVM (`4 vCPUs`, `1 GiB RAM`), closing the source Editor before pasting over `sentinel` and verifying all 67,108,816 bytes byte-for-byte with `cmp` and `wc -c`:

| Round | Payload bytes | Copy (ms) | Paste (ms) | Byte verification |
| --- | ---: | ---: | ---: | --- |
| 1 | 67,108,816 | 533.4 | 606.4 | `cmp` exact match, `67108816 /tmp/full-target.txt` |
| 2 | 67,108,816 | 530.6 | 642.3 | `cmp` exact match, `67108816 /tmp/full-target.txt` |
| 3 | 67,108,816 | 543.0 | 575.8 | `cmp` exact match, `67108816 /tmp/full-target.txt` |

All transfers completed ~8–9× faster than the 5,000 ms absolute action deadline. [Full-budget Copy](full-budget-copy.png) · [Full-budget Paste](full-budget-paste.png) · [Structured summary](fixup-summary.json)

### R39C-02: Paint disabled Copy

- Host unit tests (`just test-paint`) verify `app_menu::tests::disabled_items_reject_pointer_keyboard_and_shortcut_activation` and `tests::disabled_copy_ignores_menu_keyboard_pointer_and_shortcut` across blank canvas, active selection drag, and completed selection states.
- Installed KVM (`tools/qualify_m39c_fixup.py`) verified that on a fresh blank Paint canvas with no selection, `Ctrl+C`, clicking the disabled **Edit → Copy** row (which keeps the menu open), and `Alt+E` keyboard navigation leave Paint's status strip, canvas, and clipboard untouched. [Paint after disabled Copy](paint-disabled-copy.png)

## Affected regression & version checks

All executed on `build/m39c-fixup-system.img` (`18013070755216caa870c5f7b56cc870757234977ee8a0ea49a84593fa4c54cc`):

- `just fmt` and `just lint`: passed
- `just test-window-policy test-editor-buffer test-paint test-font-viewer test-file-manager test-terminal-grid test-shell-rust test-settings test-shell-prompt`: passed
- `qualify_m39c_clipboard.py --preferences`: passed (KVM)
- `qualify_m39c_transfers.py --workflow images`: passed (KVM)
- `qualify_m39c_transfers.py --workflow files`: passed (KVM)
- `qualify_m39c_textboxes.py`: passed (KVM)
- `qualify_m39c_output.py`: passed (KVM; splash **Milestone 39c**, `fetch` and `/sys/summary` **0.39.3**)

## Boot-time qualification

Five fresh interleaved KVM boots per image comparing accepted M39b (`363f64c5`) and corrected M39c (`2c2920ac`) with identical enrolled data, 4 vCPUs, and 1 GiB RAM:

- **M39b reference median:** 9,324.2 ms (firmware/loader 5,667.8 ms, kernel/services 3,666.3 ms)
- **M39c candidate median:** 9,346.8 ms (firmware/loader 5,666.6 ms, kernel/services 3,680.2 ms)
- **Delta:** +22.6 ms (+0.24%, `within_threshold`)

[Boot summary](boot-summary.json) · [Per-boot records](boot-runs.tar.gz) · [Image fingerprints](images.sha256)

Physical ThinkPad P16 Gen 2 validation was not performed (M39c specifies no physical-hardware gate).
