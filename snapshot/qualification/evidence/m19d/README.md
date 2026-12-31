# M19d implementation evidence

The accepted baseline is annotated `milestone_19c` at
`16f271bf4c3693bc245db0eab7d7e6b2705970fc`. The M19d graphics and compositor
implementations are `6199c45` and `aeeb01f`. The measured standard builds
use the tagged M19c source and the M19d implementation without any
verification or trace toggles. The host was an AMD Ryzen AI 9 HX PRO 370
running QEMU 11.1.3. Both images used x86-64 q35, multi-thread TCG, OVMF,
1024 MiB and the same 1280×800 virtio scanout.

## Host-observed echo

Each round booted an ordinary desktop and launched the existing shell using
Menu → Terminal. The test sent 24 isolated physical-key events per window
size, CPU count and version. The second round reversed version order.
Latency starts before QMP key injection and ends when QMP scanout first
shows the new glyph and advancing cursor, including host capture overhead.
p95 is nearest-rank. There were 48 observations per table cell and lower
median and p95 in every separate round.

| Guest CPUs | Terminal size | M19c median | M19d median | M19c p95 | M19d p95 |
| --- | --- | ---: | ---: | ---: | ---: |
| 1 | Windowed | 47.7 ms | 17.9 ms | 70.1 ms | 20.4 ms |
| 1 | Maximized | 74.4 ms | 28.1 ms | 89.3 ms | 38.2 ms |
| 4 | Windowed | 56.8 ms | 21.8 ms | 68.3 ms | 27.3 ms |
| 4 | Maximized | 69.5 ms | 28.6 ms | 84.3 ms | 31.5 ms |

Every accepted/candidate pair also matched across all 3,072,000 pixel bytes
in the initial prompt and final echo captures. These comparisons use the
baseline full-frame path and cover both window sizes and the pointer at
its final position. [Individual samples](echo/) · [Scanout hashes](echo-scanout.json)

Replay the comparison with
`python3 tools/qualify_m19d.py --baseline BASELINE.img --candidate CANDIDATE.img`.
Build the baseline from an archive of the accepted tag and the candidate with
`just build`. Keep the images separate when switching build profiles.

## Guest instrumentation

`PONDEROSA_M19D_TRACE=1` records seat arrival and receipt, successful window
delivery, client image cloning and commit, composition start and end,
submission start, fenced return, rectangle count, composited pixels and
transferred bytes. For the diagnostic M19c comparison apply the
[instrumentation-only patch](m19c-tracing.patch) in an accepted-source archive
with `git apply --unidiff-zero` before building. The normal baseline includes
no instrumentation. Pass the two diagnostic images via
`--baseline-trace-image` and `--trace-image`.
Foreground stage samples come from isolated windowed echo.
Synchronous serial tracing affects guest timing, so the stage measurements
and the standard-build host echo measurements describe separate runs.

| Diagnostic workload | CPU count | M19c | M19d |
| --- | ---: | ---: | ---: |
| Presents during 1.25 seconds of idle desktop | 1 and 4 | 0 | 0 |
| Presents over eight isolated Terminal keys | 1 and 4 | 16 | 8 |
| Composited pixels over eight isolated Terminal keys | 1 and 4 | 16,384,000 | 3,520 |
| Transferred BGRX bytes over eight isolated Terminal keys | 1 and 4 | 65,536,000 | 14,080 |
| Local Teal keyboard-marker present | 1 and 4 | 1,024,000 pixels / 4,096,000 bytes | 260 pixels / 1,040 bytes |
| Presents over five Terminal keys with Demo animation | 1 | 16 | 13 |
| Presents over five Terminal keys with Demo animation | 4 | 20 | 9 |

Each localized Terminal frame covered 440 pixels and transferred 1,760 bytes.
Both versions still copy 515,840 bytes for each windowed Terminal patch
when cloning the immutable backing image, or 4,126,720 bytes across the
eight inputs. M19d clone medians were 0.133 ms on one CPU and 0.127 ms on
four CPUs. Reported clone times cover the copy after allocation. Region
sizes account for pixels of successful submissions and exclude command
metadata. The raw records also retain sample counts and median and p95
durations from input source to receipt, receipt to delivery, delivery to
commit, composition and display submission to completion.
[One-CPU M19c](1-trace-m19c.json) · [One-CPU M19d](1-trace-m19d.json) · [Four-CPU M19c](4-trace-m19c.json) · [Four-CPU M19d](4-trace-m19d.json)

## Scanout and integration regression

The damage verifier independently repaints the same scene into a second
full frame and compares every pixel with the retained result. The QEMU
tests also inspect actual scanout. Both CPU counts covered the native
M19c ANSI scenario, including styled scrolling and reflow, and the M18b
scenario for overlapping windows, pointer motion, move, resize, maximize,
minimize, restore, restack and close. A ten-key unpaced sequence and a
subsequent edit with the window clipped against the left screen edge
reached scanout on both CPU counts. ANSI and burst scenarios matched the
firmware splash pixels for `Milestone 19d`.
[ANSI 1 CPU](1-ansi.json) · [ANSI 4 CPU](4-ansi.json) · [Windows 1 CPU](1-windows.json) · [Windows 4 CPU](4-windows.json) · [Burst and clipping 1 CPU](1-burst.json) · [Burst and clipping 4 CPU](4-burst.json)

The four-CPU copied-frame graphics regression passed native C and Rust
region descriptor probes, leases and zero-free-frame retirement, display
refresh, malformed completion and transport timeout.
[Leases](4-m16-leases.json) · [Refresh](4-m16-refresh.json) · [Malformed completion](4-m16-malformed.json) · [Timeout](4-m16-timeout.json)

The scanout regression used the following diagnostic commands.

```sh
PONDEROSA_M19B_TESTS=1 PONDEROSA_M19D_VERIFY_DAMAGE=1 python3 tools/ponderosa.py build
python3 tools/qualify_m19c.py --no-build build/ponderosa.img --version 'Milestone 19d'
python3 tools/qualify_m18b.py --no-build --ram 1024 --cpus 1 --cpus 4
python3 tools/qualify_m19d.py --verify-image build/ponderosa.img
PONDEROSA_M19D_VERIFY_DAMAGE=1 python3 tools/qualify_m17.py \
  --case patch --case transactions --case pin --case refresh --case timeout --cpus 4 --ram 1024
```

The first combined serial-trace and ANSI run missed a burst-dependent pixel
check. The ANSI and window tests use full-frame verification with serial
tracing disabled. A default 128 MiB window test stalled before kernel entry.
The target 1 GiB window run passed. During the first legacy fixture attempt
the expanded snapshot path exhausted the initial stack. Both renderer
profiles now start on a funded worker stack.

Four-CPU M17 diagnostics with full-repaint verification passed invalid
rectangle rejection, short patch and full-image commit rejection, recovery
after injected allocation failure, snapshot pinning through client replacement
and disconnect, display generation refresh, and timeout recovery to the
text shell. The patch probe checked every pixel of the test surface against
its previous image plus the committed rectangle.
[Patch](4-m17-patch.json) · [Transactions](4-m17-transactions.json) · [Pin](4-m17-pin.json) · [Refresh](4-m17-refresh.json) · [Timeout](4-m17-timeout.json)

## Final standard image

The standard image of `ebb4ced` displayed `Milestone 19d` on the firmware
splash in both runs. `cmp config/version.jsonc build/version.jsonc` passed.
Host-observed latency was measured again without tracing while Teal Demo
animated in a separate, visible window. Each row compares 12 Terminal keys
before and 12 keys during animation in the same boot. Both Demo palette
phases appeared in the Terminal echo captures during the active samples.

| Guest CPUs | Before animation median / p95 | During animation median / p95 |
| --- | ---: | ---: |
| 1 | 45.1 / 78.7 ms | 44.1 / 46.9 ms |
| 4 | 46.3 / 122.7 ms | 48.0 / 49.6 ms |

Final image SHA-256
`cb168412e4ce9c0b9c3e5aa8c63e6a42b4148f0abe4fb78969b22ed74e77702b`.
Run `python3 tools/qualify_m19d.py --animated-image IMAGE` to reproduce.
[One CPU](1-animation.json) · [Four CPUs](4-animation.json)

The full build, rustfmt, configured Clippy, all 19 window and damage tests,
and all eight Terminal grid and parser tests passed. ThinkPad graphics and
physical refresh validation are scheduled for M20.
