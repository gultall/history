# SHELL-001 / SHELL-003 correction evidence

Implementation `781cea3`, local `milestone_13a_dev`, based on accepted M12d
`254846e`. Independent closure remains pending; SHELL-002 is not implemented.

Reproduction: `python3 tools/qualify_m13a.py --cpus 4 --startup-only --no-build`
on the pre-fix normal image failed its before-any-input framebuffer assertion.
The final lines included the prompt followed by init's IPC-completion diagnostics,
then `SPLASH complete`, with no idle prompt at the bottom. `before.log` and
`before.ppm.gz` preserve that failure; no key or clear command was needed to see it.

Correction: dedicated `config/init/shell.jsonc` explicitly selects optional
`start: after-startup`. Schema-v1 callers omitting start retain immediate launch.
Init finishes required startup jobs and the actual splash completion call before
deferred job eligibility. Their launch intent is logged before spawn, eliminating
the parent/child success-log race. The shell's ordinary prompt code, consume-only
seat grant and delayed respawn remain unchanged. Circular completed/after-startup
configurations and malformed/duplicate fields are rejected. Failed deferred
spawn remains fatal; required startup failure prevents deferred launch entirely.
No kernel/syscall/wrapper contract changes, timers, polling loops, or new editor
state were introduced. Background writes still share the global console.

Executed and inspected:

| Check | Result |
| --- | --- |
| Normal build, then `--startup-only --no-build` on one and four CPUs | PASS: initial prompt is the final visible line before any input; shell service identity appears once, exact consume grant works, echo executes, 100 ms delayed exit-7 respawn leaves a fresh prompt visible; guest stat confirms old keyboard config absent and shell config present. |
| `--startup-phase delay --cpus 4` | PASS: required one-shot sorted after shell still finishes before splash completion, shell launch and initial prompt. Uses real guest sleep. |
| `--startup-phase failure --cpus 4` | PASS: real false utility makes required startup fail; fatal diagnostics retained, no shell start or prompt. |
| `python3 -m unittest discover -s tools -p 'test_*.py'` | 41 passed; includes actual C service-parser defaults/phase/schema/circularity/duplicate validation and existing allocation failures. |
| `just test-shell` | Parser/expansion ASan/UBSan and explicit allocation cleanup passed. |
| `just fmt`, `just lint` | Passed, including complete configured Clippy matrix and freestanding C qualification builds. No Rust source changes. |
| `python3 tools/qualify_init.py --cpus 4 --case parse_order all_completed respawn_zero` | All three actual-init regressions passed, preserving immediate-service behavior, terminal completion/failure handling and delayed respawn. |
| `python3 tools/qualify_m12d.py --cpus 4 --mode normal` | Retained two-keyboard echo fixture passed after explicitly replacing shell config with its keyboard config. |
| `python3 tools/qualify_m13a.py --cpus 4 --startup-only` | Final default-image build and no-input/respawn checks passed after other fixtures. |
| `python3 tools/qualify_m13a.py --cpus 4 --live-echo-only --no-build` | Final default image immediate echo/wrapped Backspace/no duplicate execution passed. |

Final artifacts are from the restored normal image. Per-boot serial/results,
command logs, final source/artifact hashes and compressed PPM captures are retained.
No new broad guest CPU/RAM matrix or physical testing was performed. This is
implementation evidence for independent closure, not milestone acceptance.
