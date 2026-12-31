Creates or replaces a file with exactly TEXT, without adding a newline.
Use `write --append PATH TEXT` to add text at the end of a file.
A write failure can leave partial contents.

Returns status 0 on success, 1 on operation or output failure, and 2 on invalid invocation.
