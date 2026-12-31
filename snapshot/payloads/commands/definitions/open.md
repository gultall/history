Open one local regular file using the current desktop session. Quote a
pathname containing spaces when entering it in the shell. The entire
operand is a pathname. Open launches graphical executables directly.
Console programs and executable console scripts open in a new Terminal.
The terminal remains open after the command finishes. For documents, it uses the default application or
offers the desktop's Open With chooser. This command uses your directly
signed-in desktop identity. Use File Associations to manage your defaults
and extension exceptions.

Exit status is 0 as soon as the application or Terminal launches. Open does not
wait for the application to exit or finish reading the file. Status 1
means the chooser was cancelled, the desktop session was unavailable,
or lookup or launch failed. An incorrect number of operands returns 2.
