# M19d review corrections

The reviewed implementation was `93b6cad7ed08b62aecb6cf6115f7c3b181af9ad1`.
`d3aed12` corrects R19D-01 and R19D-02 on `milestone_19d_dev`.
The accepted base remains M19c at `16f271bf4c3693bc245db0eab7d7e6b2705970fc`.
The original qualification remains in the parent directory.

## Deadline regressions

The test profile delays the first compositor maintenance wake to ten seconds.
It exercises production IPC, scheduling, rendering and virtio paths. Keyboard
and pointer reports come through QMP, and the observer checks guest scanout.
The corrected image had SHA-256
`6e7583c04070e51f1749b0a8803365877e9195f057b60e845337807371242302`.

| Check before any maintenance wake | 1 CPU | 4 CPUs |
| --- | ---: | ---: |
| One recorded 24-transition keyboard report, all 12 characters echoed in order | 175.3 ms | 173.0 ms |
| First visible Teal palette change after the initial capture, with no input | 187.1 ms | 173.3 ms |
| Pointer-motion reports during the active sample | 550 | 575 |

Both Demo palette phases and both alternating pointer-marker positions
appeared during the 1.1-second motion sample. The dispatcher unit test models
a single wake with a full 24-entry mailbox and a permanently blocked peer.
The draining peer finishes in six fair passes. The blocked peer sees seven
attempts with increasing backoff. The QEMU run also exercises Terminal's
consumption of output notifications during transaction replies. An interim
dispatcher-only build echoed 11 of 12 characters on one CPU while Terminal
waited with already-consumed readiness. The corrected client rechecks that
state before sleeping.
[Dispatch 1 CPU](1-dispatch.json) · [Dispatch 4 CPUs](4-dispatch.json) · [Animation 1 CPU](1-animation.json) · [Animation 4 CPUs](4-animation.json)

Reproduce the diagnostic runs with the following commands.

```sh
PONDEROSA_M19D_DEADLINE_TEST=1 python3 tools/ponderosa.py build
python3 tools/qualify_m19d_corrections.py build/ponderosa.img
```

For negative controls, archive `93b6cad`, apply the
[observer-only patch](93b6cad-deadline-observer.patch) using
`git apply --unidiff-zero`, and build that archive normally. The patch delays
maintenance by the same interval and logs the keyboard report size. Run each
case separately with `--case dispatch --cpus 1` or
`--case animation --cpus 1`.

On one CPU, the reviewed image showed seven of the twelve characters at
the dispatch deadline despite recording all 24 transitions in one report.
Its quiet Demo also failed to advance within the 0.9-second observation
window. [Negative controls](negative.json)

## Corrected-image regression

The production build, rustfmt, configured Clippy, 20 window/damage tests,
and eight Terminal grid/parser tests passed. Packaged version configuration
matched the authoritative `Milestone 19d` source. The production image SHA-256
was `8a7fabcf84c54ff7b18378345361d02d9c2c3cee7a491b02fa3b9a5e55dc2c80`.

The corrected full-repaint verification image passed ANSI scanout, scrolling,
reflow and session isolation on both CPU counts and the window transition
scenario on four CPUs. The original QEMU graphics ABI and allocation
evidence covers the same kernel, display and transaction code.
[ANSI 1 CPU](1-ansi.json) · [ANSI 4 CPUs](4-ansi.json) · [Windows 4 CPUs](4-windows.json)

The completed one-CPU windowed comparison paired 24 standard-build samples
per version. Median and p95 were 49.9 and 60.5 ms for M19c, and 17.4 and
20.0 ms for corrected M19d. The ready and final echo captures both matched
byte for byte. The independent reviewer reported completing the corrected
echo matrix, animation, tracing and scanout checks and requested the
handoff without further repetition. The duplicate implementation-side
benchmark then stopped during its next workload.
[M19c samples](1-windowed-1-m19c.json) · [M19d samples](1-windowed-1-m19d.json) · [Scanout hashes](echo-scanout.json)
