# SHELL-002: session history and Escape evidence

Implementation `de4ca2d`, local `milestone_13a_dev`; preceding task tip `2ff58d3`,
accepted integration base M12d `254846e`. Independent closure remains pending.

Implemented: Up/Down navigate older/newer entries and restore the saved draft
past newest. Enter records and executes edited recalls through the existing
lexer/parser/expander. Escape clears input/draft/navigation without executing or
changing the foreground status. History retains raw nonblank submitted lines
(including failures/duplicates) for one shell process. No persistent history,
fixed command length/count, kernel changes, or syscall/library changes.

Executed and inspected:

| Check | Observed result |
| --- | --- |
| `just test-shell-history` | Actual history module and allocator adapters under ASan/UBSan: navigation boundaries, draft restoration, immutable originals, recorded edited recalls, 700 packed entries crossing multiple buffer pages, 9,000-byte input, every fresh record allocation stage, record-growth failure, draft funding failure, replacement growth failure during initial and active browsing, exact cleanup; keyboard actions include duplicate-down/repeat/release/modifier handling. PASS. |
| `python3 tools/qualify_m13a.py --cpus 4 --history-only --no-build` | Actual virtio keyboard/guest shell/framebuffer: multiple Up/Down, oldest/newest boundaries, raw `$?`, preserved status, draft restoration, edited recall execution, original entry preserved, Escape on draft/recall/wrapped input, 4,505-byte submitted/recalled line, Ctrl+D after Escape, init respawn with empty history. PASS. |
| `python3 tools/qualify_m13a.py --cpus 1 --history-only` | Rebuilt final normal image and repeated all history checks on one CPU. PASS. |
| `--startup-only --cpus 4 --no-build` | Initial/respawn prompt and shell service identity regression. PASS. |
| `--live-echo-only --cpus 4 --no-build` | Before-Enter echo, Backspace, wrapped editing, no duplicate execution. PASS. |
| `python3 tools/qualify_m12d.py --cpus 4 --mode normal` | Retained two-keyboard echo application still preserves its original behavior. PASS. |
| `python3 -m unittest discover -s tools -p 'test_*.py'` | 41 passed, including actual ordinary keyboard layout/report/failure logic and init config. |
| `just test-shell`, `just fmt`, `just lint` | Parser ASan/UBSan, workspace formatting, complete configured Clippy and freestanding normal/qualification C builds passed. |
| `python3 tools/ponderosa.py build` and final history run's normal build | Final system image builds passed; latest build restores the default shell image after the echo fixture. |

History/text buffers are funded before publishing records. Recall funds draft
and replacement storage before committing any navigation/input change. Allocation
failure tests verify old history or current input/navigation survives, and every
cleanup returns the allocator's live counter to zero. LeakSanitizer is disabled
for the sandbox; explicit counters plus ASan/UBSan are used. The long-line guest
case exercises real userspace allocations and process command execution, not host
supplied results. Escape after input allocation discard starts a fresh prompt
without erasing diagnostics; input loss clears browsing/draft but retains entries.
Those combined live loss/OOM editor schedules were inspected, not forced in this
focused guest run. Pure history failures are covered by the unit program.

An early wrapped-line test incorrectly expected the entire viewport to remain
unchanged despite ordinary scrolling during typing. The test baseline was moved
to a cleared console for its exact-pixel comparison; separate long-line checks
allow scrolling and verify complete input clearing/prompt restoration. No
scrollback restoration is claimed. The final one-CPU run follows the last
error-recovery cleanup and status-navigation assertion. Final four-CPU checks
also use those changes. No broad CPU/RAM guest suite or physical test was repeated.

The existing syscall reference and both language libraries were checked unchanged:
all rendering uses the already documented native console byte-8 interface, and
process startup/spawn/wait/exit contracts are unmodified. Prompt cwd controls are
escaped to keep rendered width well-defined; ordinary paths retain their display.
Compressed PPM captures retain actual native console pixels. Source and final
normal-image kernel/shell hashes accompany the raw serial logs and result JSON.
