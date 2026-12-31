Open a regular file with File → Open or Ctrl+O. Click a byte or use arrows,
Home, End and Page Up or Down. Ctrl+Home and Ctrl+End move to the first
and last bytes. Tab switches between hex and ASCII. Type two hex digits
or one printable ASCII character to overwrite the outlined byte, even
with a selection. Escape cancels a
pending digit. Ctrl+Z undoes a completed edit.

Hold Shift to extend a selection. Ctrl+C copies spaced hex pairs or
printable ASCII according to the active pane. Ctrl+V overwrites from the
selection start in that format. A paste cannot extend the file.

Ctrl+F searches hex pairs, Ctrl+Shift+F searches exact ASCII and Ctrl+N
repeats with wraparound. Ctrl+G takes a decimal offset or 0x-prefixed hex.
Press Enter to apply or Escape to cancel.

Ctrl+S replaces an owned native file after checking permissions and
original contents. Ctrl+Shift+S saves a copy. New names without an
extension receive .bin. Replacement needs directory write access and
leaves other hard links on the previous inode.
