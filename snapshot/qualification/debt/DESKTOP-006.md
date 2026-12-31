# DESKTOP-006 — Slow output from `strings /bin/ls` in Terminal

**Resolved in independent M31h review of 47d8f35.** Production Terminal returned the prompt after 2.151 seconds for direct strings output and 0.501 seconds for replay. Framebuffer checks passed for final output, ordered scrollback, resize, close and a concurrent Terminal. Diagnostic guest comparison verified all 375,836 bytes. [Review](../../MILESTONE_REVIEW.md)
[M31h debt gate](../../milestones/31/31h.md)

Open a graphical Terminal and run `strings /bin/ls`. The founder reports
that results advance very slowly, roughly one screenful at a time. Output
should advance promptly and the Terminal should remain responsive while
displaying it.

For reproduction, record the image, machine, Terminal size, time to first
output, delay between visible bursts and total completion time. Run the
same command with stdout redirected to a fresh file under `/tmp` on the
same image. The comparison helps distinguish extraction and input reads
from terminal delivery and rendering. Verify that any correction retains
the complete output, scrollback and interactive responsiveness.

## Reproduction

On the saved M31h production image in QEMU 11.1.3 with KVM, four vCPUs and
1 GiB RAM, guest framebuffer sampling observed first output at about
0.15 seconds and the prompt returned at 17.1 seconds. The visible text
advanced repeatedly during the run. In the same guest,
`strings /bin/ls >/tmp/strings-output` completed in about 0.3 seconds and
`wc -c` reported 375,836 bytes. Local transcript and captures are under
`build/terminal-bug-repro/`.

## Root cause

A second run saved the command's output under `/tmp` in 0.44 seconds.
Replaying that same file with `cat` into the graphical Terminal took
18.98 seconds. Direct `strings /bin/ls` in that guest took 15.31 seconds.
The slow path is shared by graphical output from both commands.

The command output helper flushes each line. The virtual console allocates
one record for each write, including short lines, and blocks the writer
when its 16 records are occupied. Terminal drains up to 16 records per
iteration and redraws and presents the result before draining again.
Scrolling moves text to different screen rows, so many entries in the
position-based cell cache change. A sufficiently large damage rectangle
triggers a full Terminal surface upload. Each upload sends pixel chunks
over IPC and waits for the compositor's commit reply. Frequent uploads
therefore delay console draining and propagate that delay back to
`strings` or `cat`. The number of records, rather than the byte capacity
of the FIFO, controls how much short-line output can queue.
[Line buffering](../../payloads/user_log.h#L19) ·
[Console FIFO](../../kernel/src/console_virtual.rs#L15) ·
[Terminal drain and redraw](../../payloads/terminal.rs#L607) ·
[Pixel upload](../../payloads/desktop_client.rs#L325)

On an instrumented rerun, the prompt returned after 15.56 seconds.
Cumulative counters near the end included setup. They recorded 374,313
drained bytes across 6,905 records. Of 917 drain turns, 418 hit the
16-record limit. Terminal uploaded 411 full surfaces and 151 patches,
sending 221.5 MB of pixels in 223,463 DATA messages. Draining took 0.04
seconds and pixel DATA transfer took 15.11 seconds. Explicit queue-full
retry sleeps accounted for 0.40 seconds within the DATA time. Local
comparison and profiling transcripts are under `build/terminal-bug-repro/`.

## Proposed correction

Decouple draining console output from presenting pixels. Drain and apply
multiple batches to the terminal grid while coalescing screen damage.
During sustained output, submit at most one output-driven update per
display frame. Schedule a final update when a burst ends. Bound the
amount of work per drain turn so input, resize, scrollback and close
events keep getting serviced. Keep FIFO backpressure and retain the
existing ordering of bytes, ANSI state and scrollback.

Rerun `strings /bin/ls` and the byte-identical `cat` replay on the same
QEMU display profile. Compare prompt-return time, upload count and pixel
bytes with the baseline. Verify complete output and scrollback, delivery
of the last pending frame, and responsive input, resize and close during
sustained output. Exercise a second Terminal during the workload.

## Correction submitted

Terminal retains the existing output-notification handshake and drains
at most 16 records per event turn. It keeps accumulating grid changes
while a presentation is pending. A per-window worker sleeps until the
one-shot presentation deadline and posts a local event so the final
update appears even if no more text arrives. The 16.7 ms pacing interval
starts when the previous upload finishes. This gives output a full
drain interval when a synchronous upload takes longer than one frame.
The worker sleeps while idle and joins before its handles are closed.
The console and compositor interfaces retain their existing contracts.
[Terminal loop](../../payloads/terminal.rs#L650)

On QEMU/KVM at four vCPUs and 1 GiB, the same guest driver measured
15.38 s for `strings /bin/ls` and 15.15 s for the byte-identical `cat`
replay before the fix. The corrected production image took 1.11 s and
0.32 s respectively. The corrected profiler recorded 162 uploads and
14.3 MB of pixel data, down from 562 uploads and 221.5 MB. A separate
diagnostic run captured the raw bytes entering the parser. Guest
`cmp` and SHA-256 matched all 375,836 bytes against the source file.

Guest framebuffer checks verified the final output and prompt, ordered
scrollback, resize and close during sustained output, and keyboard
input in a second Terminal while the first was still printing. All
10 terminal-grid tests passed. Local evidence is under
`build/terminal-bug-repro/`. Independent review owns closure.

[Related interrupted-write report](FS-007.md)
