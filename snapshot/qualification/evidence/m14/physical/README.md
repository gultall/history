# M14 physical observations

The founder booted the R2 candidate after the provided flash/UEFI instructions
and reported “no keyboard input appears to work on the ThinkPad.” Original photo
is retained as `r2-no-keyboard.png`. R2 image/source hashes are recorded in
`../hardware-r2-manifest.json`. The founder supplied a photo after R2 instructions;
the actual flashed media hash was not independently returned/verified.

Observed: OS version Milestone 14, ACPI PM registration at port 0x1808 (32 bits,
3,579,545 Hz), RTC UTC anchoring, MADT/online population 28, i8042 route IRQ1/GSI1
vector66, filesystem/IPC services, real init startup completion and shell prompt.
The driver logged “I8042 unavailable: firmware declaration or IRQ route absent”;
init reported zero keyboards. Shell input and all interactive acceptance checks
**failed/unverified**. A boot photo does not establish timer rate or advancing
wall-clock correctness, and no `now` output exists from this attempt.

Focused inspection of the already supplied Linux capture archive found:

- FACP: length276, revision6, OEM `LENOVO`, table `TP-N3T  `, OEM revision0x1550.
- IA-PC boot architecture bytes at109: `01 00`: legacy devices, 8042 bit clear.
- DSDT: Device KBD_ around byte130765; _HID method chooses LEN0071 or PNP0303;
  static _CID is EISAID PNP0303 (`41 d0 03 03`); _CRS Buffer contains I/O small
  descriptors for 0x60 length1 and 0x64 length1, IRQ descriptor mask0x0002.
- This agrees with the retained Linux PNP/serio resource capture.

The raw FACP is retained as a focused core test fixture (276 bytes); it contains
fixed hardware addresses/OEM identification, no machine licensing/serial data.
The full DSDT and other raw tables remain outside Git as described by the hardware
capture index. A narrow FADT firmware-identity quirk addresses this mismatch;
new-candidate physical verification remains required.

Physical US layout/default Fn/Ctrl was confirmed by the founder before testing.
No physical echo, failure-display, environment/PATH, wall-time/rate/idle or repeat
boot checks have passed yet. Do not promote this partial observation to acceptance.


The founder subsequently reported working keyboard input on the R3 retry, but
bottom-of-display newlines made all lines flash before new command output was
displayed. The founder clarified that output eventually appeared, correcting the
initial impression of no new output. This confirms basic physical keyboard input
but exposes unacceptable high-resolution scrolling latency/visible redraw. No
new photo, exact media hash, command transcript, timing reference or full physical
checklist results were supplied. A RAM-shadow correction is under implementation;
its physical validation remains required. Do not describe the R3 keyboard as
still failing or describe this as an indefinitely stuck shell.


On R4, the founder reported “the performance is better but it is still rather
slow to scroll line by line. numlock / caps lock work but do not turn the
corresponding light or on off”. Basic lock translation is therefore confirmed
by the report; hardware indicator output remains absent. Current work replaces
shadow-cursor walking with bounded page indexing and preserves Limine's WC
framebuffer mapping with per-lock store ordering. LED authority/API work has a
separate proposed contract awaiting founder decision; no LED implementation or
hardware qualification is claimed yet.
