# M14 physical validation sheet

Status: **partial physical results; checklist incomplete**. Target: ThinkPad P16 Gen 2
`21FACTO1WW`, BIOS `N3TET55W` 1.55, 28 logical CPUs. Founder confirmed US
keyboard layout and default Fn/Ctrl settings for this session. Record any
firmware/configuration changes, AC/battery state and actual online CPU count.
Linux captures and QEMU results do not qualify these checks.

## Latest physical result (2026-11-16)

In the R7 follow-up, the founder reports Caps Lock, commands and shell working,
but the framebuffer remains 3840x2400. The 1920x1200 request is present in the
prepared image; physical mode selection did not achieve it. Firmware fallback
is a likely explanation, pending a firmware graphics-mode inventory. Num Lock
indicators and the remaining detailed checks below are not established by this
short report. See [the recorded report](../qualification/evidence/m14/physical/r7-founder-report.md).

The subsequent R8 [physical photograph and report](../qualification/evidence/m14/physical/r8-mode-catalog.md)
confirm revision 1, one display and 11 modes, with current 3840x2400x32.
1920x1200 is absent; 1920x1080x32 is listed. Mode logging is physically verified,
but selecting a different listed mode is not. The founder also reports a pause
at BOOT 5; shadow allocation/device snapshot is the likely cause, without measured
physical stage timings. Remaining checklist requirements stay open.

## Images and flashing

For the current session, **R9 is the current candidate** at
`build/m14-hardware-r9/`. Earlier candidates remain in their original directories.
R2 fixes controller configuration versus early-key ordering; R3 additionally
recognizes the target BIOS despite its incorrect FADT 8042 flag. R3 keyboard
input worked physically, but scrolling flashed slowly. R4 adds a RAM shadow to
remove per-scroll framebuffer reads and skip unchanged writes. R4 was physically
better but remained slow. R5 uses indexed shadow lookup and preserves the
protocol WC framebuffer mapping with per-lock store fences. R6 uses the same
kernel and requests `1920x1200x32` in Limine, as requested by the founder.
R7 adds the founder-approved LED-output extension: shell Caps/Num policy now
requests physical indicators through explicit seat OUTPUT authority. Confirm the
actual reported mode: unsupported requests may fall back. R8 additionally prints
Limine's mode inventory immediately before processor startup. R9 requests the
physically listed `1920x1080x32` mode at the founder's request. Use the R9 paths
below for physical validation. Its shell image SHA-256 is
`14158c4327f85ef1208b86ffd770f7a6a10835aeb030db576a32a1594a3ec396`.
Source/kernel/image hashes for every variant are in its `manifest.json`.


`just prepare-m14-hardware` builds three diagnostic-menu USB images under
`build/m14-hardware/`; `manifest.json` records their source commit and hashes.
`just qualify-m14-usb` boots the exact files in QEMU before physical handoff.
To reproduce into a separately identified directory, use
`just prepare-m14-hardware build/m14-hardware-r9` and
`just qualify-m14-usb build/m14-hardware-r9`; rebuilding changes artifact hashes,
so use the already prepared files while a physical test is underway.
These are the ordinary production kernel, init, input/seat APIs and applications;
only init configuration differs. They also include an optional native clock
probe under `/tests/clock_probe`. No host supplies command results.

Use the disposable, unmounted **whole USB disk** you select, with the existing
flash safeguards. Substitute its actual path for `/dev/sdX`:

```sh
just flash-image /dev/sdX build/m14-hardware-r9/shell.img
```

This operation replaces that USB disk's contents; the tool displays its identity,
image hash, and explicit confirmation, then verifies readback. No internal disk
is a test destination. Safely eject and select UEFI USB boot. Current images
give you one second to interrupt the loader countdown. Press Down during the
countdown to keep the menu open. Archived M14 images used five seconds.
Secure Boot must permit the unsigned image.

## Framebuffer mode catalog (R8 onward)

Record a boot video or photographs around `BOOT 9`. Look for:

- `FRAMEBUFFER inventory revision=1 displays=...`
- `FRAMEBUFFER modes display=... current=... count=...`
- Every `FRAMEBUFFER mode display=... index=...` line for the built-in display.

Each mode line gives width x height x bpp, pitch, memory model and RGB masks.
Confirm whether the current mode is 1920x1080x32, and capture the full list
of alternatives if it falls back. If it scrolls out of view, use the boot video. An older-response
or unavailable-array diagnostic is useful evidence too. The list is what Limine
reports; even a listed mode may fail firmware mode selection. R9 uses the
1920x1080x32 request and does not change modes after bootloader handoff.

## Caps Lock and Num Lock indicators (R7 onward)

At a fresh shell prompt both policies and indicators should be off. Toggle Caps
Lock: confirm its indicator tracks the toggle and `abc` types as `ABC`. Holding
Caps Lock must not repeatedly toggle it. Clear the pending text with Backspace,
then turn Caps Lock off. Toggle Num Lock and check its indicator and the existing
numeric-keypad behavior. Test both on together, independent toggles, and several
rapid toggles; the final indicators must match the final userspace policy and
ordinary typing must remain usable. Asynchronous updates may briefly coalesce.

Leave both on, then press Ctrl+D at an empty prompt. Init should restart the
shell with Caps/Num policy and both indicators off. Run `echo test` and `now`
afterwards. Record photos/results, any indicator that differs from policy, and
any `I8042 LED commands disabled until reboot` or indicator-unavailable diagnostic.
Command timeouts are best effort and must preserve ordinary keyboard input;
report them rather than treating QEMU ACKs as physical qualification. The echo
image deliberately has no OUTPUT authority and does not update indicators.

## First shell boot

Record a short boot video or photos showing the `Milestone 14` splash, real
startup stages, transition to text, and initial prompt. Capture the last BOOT or
FATAL line if it fails. Record `CLOCK source=ACPI_PM`, its port/width, CMOS UTC
anchor, i8042 initialization/registration, online CPU count and init's default
seat keyboard count from the boot diagnostics where visible.

Use **only the built-in keyboard**. Execute:

```sh
echo "ThinkPad Shift!"
/bin/echo explicit-path
cat /etc/version.jsonc
ls /devices
write /m14 "native file"
cat /m14
export M14_VALUE="owned environment"
printenv M14_VALUE
M14_VALUE=temporary printenv M14_VALUE
printenv M14_VALUE
unset M14_VALUE
echo "x${M14_VALUE}y"
PATH=/missing:/bin echo path-search
unknown-m14-command
echo $?
sleep invalid
echo $?
now
/tests/clock_probe
now
/tests/scroll_probe 170
```

Expect `/devices/keyboard-i8042`, the written file, durable/temporary/durable
environment values, `xy`, PATH success, unknown-command error/status 127, invalid
sleep usage/status 2, and return to the prompt after each command. Probe prints
`M14 clock PASS` after approximately eight seconds. The scroll probe must reach the bottom, preserve rows in order and print
`M14 scroll complete`, with responsive output after subsequent Enter/commands.
Photograph output in small
batches; scrollback is not supplied. Exercise left/right Shift, Caps Lock, Ctrl,
Alt, backspace, arrows/history and key releases. Firmware Fn special functions
and non-ASCII characters are not promised; Fn/Ctrl swapping is firmware policy.

Execute `now`, wait against an independently synchronized UTC reference for at
least 120 seconds, then `now` again. Record both reference and Gultall readings.
Compare the elapsed interval (target <=1% error plus one-second date-display
quantization). `sleep 120` must finish against that reference within two seconds
plus measured command/observation latency. Test once idle and once during
repeated command/probe execution; this exercises periodic maintenance. The target uses 32 bits; QEMU and core tests also cover 24-bit wraps. Verify UTC
RTC interpretation against current UTC and America/Denver local time, including
MST/MDT and numeric UTC offset. At this date local time is MST/UTC-07:00.
Do not change the RTC or reinterpret Linux's former timezone as Gultall evidence.

Repeat command execution, then `exit 7`: init must report status 7, delay and
respawn the same shell with a usable prompt. Run `now` and another command.
Repeat at least one cold boot and one boot after the machine has been idle.
Record responsiveness and whether input/time continue after idle. CPU migration
is supported by the single shared hardware counter; physical SMP stability and
rate still require these tests with all 28 CPUs online. Suspend is not supported.

## Unchanged echo application

Flash `build/m14-hardware-r9/echo.img` using the same `just flash-image` procedure.
Init grants the same seat to the existing `/bin/keyboard` application, whose
source is unchanged. Its echo is deliberately deferred until Enter. Type several
lines, Shift/capital/punctuation combinations, backspace corrections, and repeated
press/release transitions. Verify complete lines and no stuck modifiers. Capture
startup/version and output. This isolates driver verification from shell parsing.

## Intentional startup failure

Flash `build/m14-hardware-r9/failure.img` with the same procedure. It selects a required
one-shot `/bin/false` and the deferred shell, omitting unrelated demo services
so concurrent diagnostic output cannot interleave the failure message. Expect actual service failure and visible
`init: FATAL startup completion failed`; no shell may start. Capture both the
startup failure display and retained diagnostic text. This failure is intentional.
Finally restore `shell.img` and verify another working boot.

## Return evidence

Provide the image hash/variant for each boot, firmware/CPU/keyboard settings,
photos/video and command results, independent clock reference/readings/interval,
and any failure or omitted check. Retain original files under a dated physical
subdirectory of `qualification/evidence/m14/` when available. Results remain
unverified until executed and inspected; independent review owns acceptance.
