# M40c implementation qualification

- **Branch** `milestone_40c_dev`
- **Accepted reference** `milestone_40b` at `10138cb9c08034cc713bcf181e8913a9f8511e84`
- **Candidate image source** `13e8b8ebc58ccb2bfc12614d7e017ba9610655fc`

## Implementation

Editor routes ordinary typing, repeat, deletion, clipboard edits and picker insertion through one reversible document operation. Each undo step restores the previous caret and selection. Save records the current history revision as clean. The Editor continuation owns the gap buffer and history, and allocation refusals before an edit preserve the earlier buffer and history. The shared Unicode 17 catalog and bounded userspace artwork cache render supported emoji in Editor and graphical Terminal. Terminal matches split output across reads and preserves one column and eight bytes per displayed cell. [Design and limits](../../../docs/M40c-DESIGN.md)

Editor uses Alt+Backspace for Undo. Ctrl+Z remains the M39c Cut action. The compositor repeats Tab only for opted-in document windows. `EDITOR-004` is addressed in implementation and awaits independent disposition. The syscall reference and C and Rust wrappers were checked against the existing userspace ABI. Emoji, Undo and Tab repeat use existing native operations. [Debt record](../../debt/EDITOR-004.md)

## Builds and tests

| Check | Observed result |
| --- | --- |
| `just build-system` | Production GPT and ext4 packaging passed. |
| `just fmt` and `just lint` | Passed Rust formatting and the configured userspace and kernel Clippy checks. The modified vendored grapheme source also passed a separate `rustfmt --check`. |
| `just test-editor-buffer` | 11 passed. Includes allocation refusal, save checkpoint, bounded and oversized inverse history, CRLF and Unicode 17 extended grapheme conformance across every scalar-aligned gap position. |
| `just test-terminal-grid` | 16 passed. Includes split UTF-8 and joined emoji across reflow, presentation forms, ANSI style, overwrite, erasure, scrolling and allocation failure. |
| `just test-window-policy` | 119 passed across UI, compositor, launcher, appearance and clock suites. Includes opted-in Tab repeat and single-press Tab in owned dialogs. |
| `PYTHONPATH=tools python3 -m unittest test_qualify_boot_time test_build_cache` | 6 passed. |
| `just qualify-m40c build/ponderosa-system.img build/m40a-vm004-boot-candidate/boot.img build/m40c-submission --accel kvm` | Passed the installed graphical demonstration on 4 vCPUs and 1 GiB. |

The installed guest showed **Milestone 40c** on its splash and reported **0.40.3** in both `/sys/summary` and `fetch`. Undo restored the saved checkpoint and allowed the document to close directly. Holding Tab delivered eight literal tabs in the observed document run, each eligible for Undo. Settings moved focus one step while Tab was held. [Splash crop](version.png) · [`/sys/summary`](sys-summary.json) · [`fetch`](fetch.txt) · [Tab bytes](repeated-tabs.hex) · [Settings focus](tab-dialog-single-focus-step.png)

Editor displayed the tested modifier, flag, keycap and joined sequence in color. The guest exercised tree search, keyboard and pointer selection, Undo of replacement, cancellation, grapheme deletion and Undo, Cut and Paste, and reopening saved UTF-8. Terminal delivered identical UTF-8 to foreground `cat`, displayed the echo, completed a joined sequence emitted across the two input files of a foreground `cat`, and preserved it through right-margin wrap, reflow, overwrite and erasure. Text and emoji selectors chose the expected presentations. The unsupported `A` + joiner + `B` sequence retained both letters. [Editor](emoji-editor-art.png) · [Picker search](emoji-search-tree.png) · [Terminal echo](emoji-terminal-foreground-echo.png) · [Terminal reflow](emoji-terminal-reflow.png) · [Saved document bytes](m40c-document.txt) · [Terminal input bytes](m40c-input.txt)

No physical ThinkPad run was performed. M40c's observable demonstration uses an installed guest.

## Installed boot comparison

Rebuilt accepted M40b in a detached checkout and compared it with the M40c production build. Both installed disks started from identical enrolled data with automatic sign-in disabled. The runner interleaved the images on the same host with KVM, 4 vCPUs, 1 GiB, QEMU 11.1.3 and the same OVMF. It completed five boots per image in five attempts each. Times run from fresh vCPU start through the first graphical sign-in ready marker.

| Median | M40b | M40c | Change |
| --- | ---: | ---: | ---: |
| Total | 9,335.29 ms | 9,331.73 ms | −3.56 ms (−0.04%) |
| Firmware and loader | 5,672.06 ms | 5,662.93 ms | −9.13 ms |
| Kernel and services | 3,646.90 ms | 3,668.80 ms | +21.90 ms |

The boot-time result is within the milestone threshold. The summary includes image hashes, source commits and host configuration. The archive contains each timing sample, serial transcript and stderr log. [Boot summary](boot-summary.json) · [Individual boots](boot-runs.tar.gz)

The candidate is ready for independent review. The implementation and refinements are in `3f2b6625` and `13e8b8eb`. This evidence commit adds the qualification record to the branch.
