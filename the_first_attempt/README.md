# The first attempt

On November 3, 2026, the founder asked whether Pingu had native programs yet. On November 6, he logged in and tried to find them.

[Read the shell session and conversation](walkthrough.md#manual-testing) · [Back to the history](../README.md)

## What did the tests cover?

The [original vision](VISION.md) called for a shell, file management and incremental milestones. The [implementation plan](IMPLEMENTATION_PLAN.md.txt#L257-L271) gave M05 responsibility for running commands. [M06](IMPLEMENTATION_PLAN.md.txt#L321-L345) added authenticated sessions and two standalone executables, `bc` and `pingsay`. The [implementation handoff](qualification/m06/continuity-integration-20261106/HANDOFF.md) still listed human testing among the outstanding checks.

The first thing the founder saw was text overwriting itself. Every prompt refresh reset the host terminal’s scrolling margins, which returned the cursor to the first line. The [renderer fix](qualification/m06/console-cursor-20261106/HANDOFF.md) passed [15 tests](qualification/m06/console-cursor-20261106/focused-tests.log). An [automated session](console.log) printed two lines and logged out. Its [result](qualification/m06/console-cursor-20261106/interactive-results.json) records exactly what it checked.

Five minutes after the agent reported that fix, the founder pasted the output of `cd /`, `ls` and `pwd` into the conversation.

## Why couldn't the shell find its own programs?

- [The authenticated shell](service-runtime/src/init/console.rs#L675-L680) printed the same explanation every time someone typed `pwd`. The user’s private files directory served as the root.
- [The supervisor](service-runtime/src/init/capture.rs#L25-L51) recognized a leading `/system/` when launching a program. It removed the prefix and walked a separate volume. Typing `cd /system` in the shell never took that route.
- [The job runner](native/init/job.c) dispatched [common utilities](native/init/utilities.h) such as `ls`. There was no separate `/system/bin/ls` to find. A better example was `/system/bin/bc`. You could run it and still have no way to list the directory containing it.

That evening, the [new vision](../snapshot/VISION.md?plain=1#L45-L47) explicitly required the same namespace for launching programs, listing directories and opening files.

## About these records

The selected source files, test results and handoffs come from Pingu branch `M_06_dev` at `2017478d92a43c619f7e4908d3fbb51adb603c10`, under its [original license](LICENSE). This selection predates the [M48a snapshot](../snapshot/) and omits build dependencies. The plan and storage design use a .txt suffix to preserve references to documents outside the selection.

The conversation contains the founder’s manual session. The separate console log comes from the agent’s automated test. Terminal control sequences and the local checkout prefix were removed from that log. The final KeyboardInterrupt follows logout.
