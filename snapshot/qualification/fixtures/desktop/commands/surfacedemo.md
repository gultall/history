Launch Teal Demo, Amber Demo or Font Demo from the desktop Menu. Each activation starts
an independent process with a lookup-only grant to the desktop session.
The `teal` and `amber` modes select the colors of the animated client area.
The `font` mode displays a specimen at three sizes, including a missing
character. Use the dropdown to choose **System default** or a font file under
`/usr/fonts`. Open it with a click, Enter or Space. Use the mouse or the
arrow keys and Enter to select. Escape closes the list. The previous font
stays visible if the selected file cannot be loaded.

Click the window to focus it. In the animated demos, printable keys toggle
the first indicator.
Left clicks and wheel motion toggle the second indicator. Pointer motion
marks the position inside the client area. Drag a border or corner to resize
the window in its normal state. Maximize fills the area above the taskbar.
Restore returns to the previous size and position. Double-click the title
bar to toggle Maximize and Restore. Minimize hides the window.
Its task button makes it visible and focuses it again. Clicking the active
task button also minimizes the window. Close or middle-clicking the task
button asks the demo to exit. Q exits the focused demo directly.

The demo tries to reopen its window if the compositor is replaced. Required
compositor replies have a two-second deadline. Status 1 indicates failure
to obtain session access, maintain the watchdog, connect to the desktop, or
load and render the demonstration font.
Status 2 indicates invalid arguments.
