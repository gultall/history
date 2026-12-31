# Milestone metrics

Only the independent reviewer collects these metrics. Start after all regular
acceptance checks have passed, blocking findings are resolved, and the final
reviewed implementation is otherwise ready to publish. Collect once in the
final pre-publication session and include the results in `MILESTONE_REVIEW.md`
before integration, tagging, and publication. Keep the raw evidence associated
with the measured commit and image. Reuse it if publication alone is retried.

Use the final reviewed normal installed image, enrolled data, a fresh QEMU
snapshot per trial, and a quiet host. Record the source commit, image hash, host,
accelerator, QEMU and firmware versions, vCPU and RAM settings, graphics and
input devices, and installed data state. Report individual durations and the
median in milliseconds, with failed attempts and the reasons they failed.

## Boot time

Measure from the start of the fresh VM's vCPUs to the first graphical sign-in
ready marker. Use the host monotonic clock and record kernel entry as an
intermediate checkpoint. Install the image before the trials and disable
automatic sign-in.

Use the [installed boot comparison](docs/BUILD-QUALIFICATION.md#boot-time-comparison)
to collect at least five successful boots per image. Compare the candidate to the
immediately preceding accepted milestone on matched settings. Record both
commits, both medians, the delta, and the per-attempt evidence. The tool confirms
a candidate median increase of at least **10% and 250 ms** with a fresh
interleaved run. Report a confirmed regression to the founder with the affected
boot phase, where known, and record its effect on publication.

## Editor launch time

Measure from clicking **Editor** in the desktop **Menu** to the first visible
Editor frame that demonstrates the application can receive input. Use the
[Editor comparison](docs/BUILD-QUALIFICATION.md#editor-launch-comparison)
with the same installed reference and candidate as the boot comparison.
Collect at least five successful first launches per image. Interleave
the images, alternating which runs first in each pair. Use a fresh snapshot
and signed-in desktop for every attempt.

1. Start with the desktop idle and Editor closed. Dismiss any welcome window,
   open the Menu, locate Editor, and move the pointer over its entry. Do this
   before starting the timer.
2. Capture a host monotonic timestamp immediately before submitting the QMP
   click on the Editor entry. Observe guest framebuffer captures for the
   foreground Editor window with its empty document visible.
3. As soon as the document is visible, send a single printable keystroke to
   Editor. Take the end timestamp when the first framebuffer capture showing
   the character in the document is available. This provides observable
   evidence of both rendering and input handling. Record the first visible
   frame time separately, and keep the probe and capture cadence consistent.
4. Retain the timestamps and the two witness frames. Record a failed trial if
   the window or the response to the keystroke cannot be verified. Discard
   changes with the snapshot after the trial.

Report the individual timings and both images' medians for each endpoint,
with candidate minus reference in milliseconds and percent. Use the reference
measured in this session to account for changes in host load. Record the
capture cadence because the measured endpoint includes the latency of the
input probe and framebuffer observation.
