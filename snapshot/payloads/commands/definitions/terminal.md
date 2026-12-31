Open Terminal from the desktop Menu. Each window starts the Gultall shell
with its own working directory, environment, command history and foreground
input. Type into the focused window. Resize the window to change the
reported rows and columns. Close it, or use the shell's exit command, to
end the session. Run `terminal [--] PATH` to start the shell in a specific
directory. With no path, the shell inherits the caller's working directory.
Quote paths that contain spaces.

Use `terminal --run DIRECTORY PROGRAM [ARG ...]` to start a command in
the first tab. Arguments are passed literally. After the job ends, Terminal
shows its status and leaves an interactive prompt. New tabs start normally.

Double-click empty space on the tab bar or use Terminal → New Tab
(Ctrl+Shift+T) to open another independent shell.
Click the tab or press Ctrl+Tab to switch. Ctrl+Shift+W closes the active
tab. Ctrl+Shift+N opens a new window.
Use + to open a tab, the arrows to reach hidden tabs and the close button
on a tab to end its session. Ctrl+Page Up and Ctrl+Page Down switch tabs.
By default a new shell starts in the active shell's working directory.
Turn this off in Terminal → Settings to use the normal startup directory.
That directory is also used if the shell's current folder is unavailable.
Alt+F4 closes the window and all of its tabs.

Terminal displays UTF-8 text, including supported color emoji, and implements wrapping, scrolling,
destructive Backspace, tabs, line breaks, carriage return and the native
clear operation. Terminal interprets ANSI bold, normal and bright
16-color text and backgrounds, cursor positioning and visibility, and
line and display erasure. Try `ansidemo split` or open the rich manual
with `man terminal`. Extended colors and full VT emulation are outside
the supported subset. Launching Terminal requires membership in a graphical session or the
desktop's session-directory lookup grant.

One displayed emoji sequence takes one column, including flags, keycaps,
skin-tone modifiers and joined sequences. Text presentation selects the
ordinary font. Paste carries the original UTF-8 to the foreground program.

Use **Terminal → Settings** and check **Allow command-like pastes** to allow line
breaks in pasted text. Choose OK to save, or Cancel to discard edits.
The preference applies to all Terminal windows in the login session.
Ctrl+Alt+Shift+V allows line breaks for one paste.

Use Tools → Clear Screen to clear the visible grid and return to live
output. The shell, foreground job, and scrollback remain available.
Use App → Exit or Alt+F4 to close the window.

The vertical scrollbar browses recent output. Use the arrows for one row,
click the track for a page, or drag the thumb. A wheel or two-finger swipe
also scrolls. Return to the bottom to follow live output. A key press
returns the view to the live screen before reaching the shell.

In **Terminal → Settings**, enter an absolute path to a supported monospaced
TrueType face or choose **Use inherited**. Apply or OK saves the choice in
`$HOME/etc/terminal.jsonc`. Reopen Terminal to use the saved font. The optional
`bold_font` can be set in the same file and must match the regular cell
geometry. The paste preference in this dialog applies to the current session.
