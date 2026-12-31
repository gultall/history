**Usage**

`diff [-u] [-q] [-r] [-i] [-b] [-w] FILE1 FILE2`

The default displays a normal line comparison. Use `-u` or `-U LINES` for unified output, `-q` for a brief result, `-r` to recurse across directories, `-i` to ignore case, `-b` to fold runs of blanks, and `-w` to ignore whitespace. Use `-` to compare standard input against a file. Standard input is buffered in memory. Exit status is 0 for equal inputs, 1 for differences, and 2 for errors, even if differences were also found. Adapted from OpenBSD.
