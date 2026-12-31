In QEMU, launch from the shell on the `display0` tab, then select `display1`.
In GTK, click inside the scene once to capture the relative mouse. Move the
mouse to move the software pointer. Press the left button to change the color
of the panel. Press Escape to leave, then use Ctrl+Alt+G if QEMU still holds the
mouse. Return to `display0` to continue at the shell prompt.

The program needs a connected graphics device and foreground console input.
If QEMU changes the display geometry during use, the program acquires the
new mode and redraws the scene with the current panel color and pointer
position. It clips the pointer to the new bounds and reports an error if
the display stays unavailable.

Returns status 0 on normal exit, 1 on device, input or rendering failure, and
2 on invalid invocation.
