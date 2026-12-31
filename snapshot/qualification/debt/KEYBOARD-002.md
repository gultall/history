# KEYBOARD-002 — ThinkPad keyboard stops responding after rapid input

**Closed for M32a by founder confirmation and independent review.**

During M28b testing on the designated ThinkPad, rapid key presses were
followed by loss of keyboard input in every application tried. The mouse
continued working. The tester saw no related `dmesg` output. The exact key
sequence, timing of the log read, and recovery behavior are unknown.

Capture FIFO overflow is one plausible cause. The i8042 keyboard driver
can retire the keyboard source after capture loss or hardware error. Its
`I8042 keyboard disconnected` record identifies the source and first
failure, including FIFO exhaustion, controller parity or timeout, a
keyboard error, or an input report error. The original report did not
establish that this path ran. Distinguish controller errors and capture
loss from stalled event delivery or seat routing.
[i8042 worker](../../kernel/src/i8042.rs) · [Capture policy](../../docs/M14-IMPLEMENTATION.md)

Resolve before M32a acceptance because loss of the built-in keyboard can
prevent graphical login and make the session unusable.
[M32a debt gate](../../milestones/32/32a.md)

## Reproduction and closure

1. On the ThinkPad, record the booted version and reproduce with bursts of
   rapid mixed key presses in Terminal or Editor. After a failure, use the
   pointer to focus another application and check whether ordinary keys
   still work there. Keep a diagnostic capture running before the burst so
   collecting evidence does not depend on the failed keyboard.
2. Determine where events stopped. Capture the source state, controller
   error or overflow reason, and whether the driver or seat detached the
   source. Publish an actionable kernel log record when the keyboard is
   lost or recovery fails.
3. Qualify ordinary rapid typing and recovery from a controlled loss at the
   affected layer. Verify that input resumes without stuck modifiers, that
   pointing input stays usable, and that the user can type again across
   application focus changes. Observe the final behavior on the ThinkPad.

[Live-log diagnostic](KLOG-003.md)

## M32a recovery

Keyboard FIFO overflow, controller parity or timeout, and keyboard error
bytes close the damaged capture epoch. The i8042 worker logs the reason and
source ID, invalidates that source's seat snapshot, and clears its observed
keys. Recovery keeps the translated set 2 established at boot, probes the
command channel with echo, and accepts scan bytes after the enable-scanning
acknowledgment. It discards pre-send bytes before waiting for each new reply.
The decoder never consumes partial sequences left in the discarded epoch.
The separate AUX capture and worker keep servicing the pointer. A failed recovery, a
source report failure or a second loss within one second retires the source
and logs the terminal cause.

Build with `GULTALL_M32A_KEYBOARD_TESTS=1` for controlled capture loss. On
that image the first built-in F12 press marks one keyboard FIFO epoch lost.
Use the firmware's F12 boot menu before entering Gultall normally. In Gultall,
hold Shift and press F12 at the greeter. While Shift is still held, begin
typing a lowercase login name. Release Shift, use the pointer to focus the
password box, and finish signing in. Type again in Terminal and Editor.
Record the source ID and recovery log from `dmesg` or serial capture.
Keep an external USB keyboard available for collecting the retained log
if the built-in keyboard stays unavailable.

`tools/qualify_m32a_keyboard.py` runs the comparable boot and input flow
with an emulated i8042 keyboard as the only keyboard.

## ThinkPad result on 2026-11-25

The founder triggered controlled capture loss with Shift+F12 on the
designated ThinkPad. The built-in keyboard did not recover. The founder
reported these lines from `dmesg`:

```text
I8042 keyboard recovery failed: source=1 reason=FifoFull error=Timeout
I8042 keyboard disconnected: source=1 reason=FifoFull
```

This establishes a physical recovery failure and source retirement after
injected loss. The injected `FifoFull` leaves the cause of the original
rapid-typing failure open. The initial log left the failed exchange
unidentified.

The diagnostic image at `build/m32a-keyboard-diagnostic/thinkpad.img`
has SHA-256
`2eeb5ecfbb21a96bcbc6153b81f5847b8510a0f23bb0afefa30fbeeba40473a0`.
The build, formatting and kernel Clippy passed. Its emulated i8042
recovery passed on QEMU/KVM. On the physical rerun, the photograph
showed:

```text
I8042 keyboard recovery exchange timed out: source=1 command=0x02 expected=0xfa writes=1 waiting_for=keyboard reply
I8042 keyboard recovery failed: source=1 reason=FifoFull error=Timeout
I8042 keyboard disconnected: source=1 reason=FifoFull
```

The timeout occurred after writing the set-2 argument. Boot had already
selected translated set 2 successfully. Capture loss discards host-side
input state and recovery does not require renegotiating the scan set.
The revised recovery uses only `0xee` (echo) and `0xf4` (enable
scanning). Repeat Shift+F12 on the revised image and collect all
`I8042 keyboard recovery` lines and the final resynchronization or
disconnect. An initial echo timeout can be followed by a successful
retry.

The revised image at `build/m32a-keyboard-recovery/thinkpad.img` has
SHA-256 `9de07b1f7b63aaf734f749726345bf34431bf537240c3b0ab239a5a1272cd396`.
Formatting, keyboard-feature kernel Clippy, the system build, and eight
PS/2 host tests passed. The KVM qualification observed exactly the writes
`0xee` and `0xf4`, followed by resynchronization, successful sign-in and
Terminal input.

On the ThinkPad rerun following `d0fbae4`, the founder confirmed that the
built-in keyboard recovered. This records the physical controlled-loss
result. The report gives no additional observations about ordinary rapid
typing, modifier state, or input across application focus changes.

On corrective re-review the founder reported that neither they nor their
son using Editor could reproduce the regression, and explicitly accepted
KEYBOARD-002 as resolved for M32a. This supplements the earlier physical
controlled-loss result. The reviewer independently reran the i8042 KVM
qualification on the corrected recovery image and observed burst typing,
the echo/enable exchange, cleared Shift state, pointer-directed focus,
successful sign-in and subsequent Terminal input. The detailed modifier
and focus observations came from QEMU.

## M46h field report and follow-up test

The ThinkPad log shows source 1 resynchronizing after `KeyboardError` at
855.339712 s and disconnecting with the same reason at 855.772060 s.
The second loss fell inside the old one-second retirement window. The log
does not distinguish 0x00 from 0xff or establish why the device sent it.

The candidate fix uses that second as a quiet interval to reset backoff.
The first probe is immediate. Further probes wait 25, 50, 100, 200, 400
and then 800 ms per attempt. New capture errors during an exchange retry
within the same input gap. Three timed-out probes in one gap still retire
the source. Bytes during the gap are discarded, so held keys may need to
be released and pressed again.

Run the PS/2-only guest regression with a separate diagnostic image and a
fresh output directory.

```sh
GULTALL_M32A_KEYBOARD_TESTS=1 python3 tools/gultall.py build --system --system-image build/keyboard-test.img
python3 tools/qualify_keyboard_burst.py build/keyboard-test.img build/keyboard-check
```

On this diagnostic image F10 and F11 inject 0x00 and 0xff. F9 injects a
loss and corrupts the next echo response. F12 retains its original one-shot
FIFO loss test. Use an ordinary build for field observation. Collect the
`I8042 keyboard` lines around an incident and check whether typing resumes
with the same source ID and whether the TrackPoint still responds. The
loss record includes the decimal error marker, controller status, queued
byte count, LED activity, time since recovery and planned delay. Ordinary
scan codes are excluded.
