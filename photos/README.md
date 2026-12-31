# Debugging by phone

[How Gultall got built](../README.md) · [Engineering stories](../stories/README.md)

Five photos from the ThinkPad. Dates and times come from the camera clock. Follow each heading to the full-size photograph.

## [November 18, 2026, 19:14 — The trackpad goes offline](trackpad-reset.jpg)

![A text console ending at the pingu prompt. The ELAN driver reports an unexpected HID reset.](trackpad-reset.jpg)

The driver announced that the trackpad was ready, discarded a frame and then took the device offline. The shell kept running. The [M20 diagnostic image](../snapshot/docs/M20-IMPLEMENTATION.md#pointer-failure-diagnostics) deliberately left the console visible. The [driver change](../snapshot/docs/M20-IMPLEMENTATION.md#unsolicited-attention-and-diagnostic-console) kept the device attached when an empty report arrived without a pending reset.

## [November 18, 21:49 — Changing fingers mid-drag](trackpad-trace.jpg)

![Editor showing a table of ELAN contact reports, timestamps and pointer motion.](trackpad-trace.jpg)

Two and a half hours later, Editor was displaying the trackpad’s own event log. The [M21 test](../snapshot/docs/M21-IMPLEMENTATION.md#thinkpad-click-drag-diagnostics) called for dragging a window, putting a second finger down, then lifting the first while holding the click. The log lived in RAM. The photograph outlived the boot.

## [November 19, 22:43 — Photograph these lines](photograph-these-lines.jpg)

![The last line of the M27 handoff probe asks the operator to photograph the display and power off.](photograph-these-lines.jpg)

The machine stopped exactly where the [kernel code](../snapshot/kernel/src/m27_handoff.rs#L153) told it to. The [M27 procedure](../snapshot/docs/M27-HARDWARE-CAPTURE.md) asked for the last visible screen even if the probe stopped early.

## [November 25, 19:38 — The keyboard disconnects](keyboard-recovery.jpg)

![Terminal showing a keyboard reply timeout, failed recovery and disconnection.](keyboard-recovery.jpg)

The last three lines match the [M32a investigation](../snapshot/qualification/debt/KEYBOARD-002.md). This was the controlled reproduction. [Read how the keyboard recovered](../stories/the-keyboard.md). The screen reflection is blurred and a partition identifier is covered in this copy.

## [December 16, 21:20 — The USB stick says no](usb-flush.jpg)

![The ponderosa shell showing a rejected USB storage flush and an ext4 journal setup error.](usb-flush.jpg)

Two searches of the boot log connected the USB error to the filesystem failure. [How a battery milestone turned into a storage investigation](../stories/the-replacement-usb-stick.md).
