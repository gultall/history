# M14 founder physical validation confirmation

During independent review on 2026-11-16, the reviewer asked whether there was
additional ThinkPad evidence beyond the committed R8 report for R9
display/scrolling, Num Lock indicators, environment/PATH commands, clock
rate/idle/SMP behavior, unchanged echo, startup-failure diagnostics and repeat
boots. The founder replied: “I approve of the ThinkPad validation”.

The reviewer explicitly distinguished confirmation of performed checks from a
waiver: “are you confirming that you performed and passed all the listed pending
ThinkPad checks, or explicitly waiving those remaining physical acceptance checks
for M14?” The founder answered: **“I performed and passed all listed checks”.**

Disposition: founder-performed physical checks confirmed passed, not a waiver
and not reviewer-operated hardware. This closes the pending physical checklist
reported in the implementation handoff, including the shell/keyboard path,
environment/PATH, UTC RTC/local-time and elapsed-time behavior, idle/SMP,
startup/version/failure displays, echo, indicator behavior and repeat boots.
The checklist and target are described in `docs/M14-HARDWARE-TEST.md`.

No new photographs, numerical reference readings, flashing readback hashes or
per-boot transcripts were supplied with this confirmation. Do not invent those
details or describe the reviewer as having operated the ThinkPad. The R9 image
hashes are independently checked in the QEMU review, not a measurement of the
physical USB contents. Earlier R2/R7/R8 observations remain historical evidence;
their pending status is superseded by this explicit founder confirmation.
