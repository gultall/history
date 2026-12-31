**Usage**

`nl [-b MODE] [-n STYLE] [-s SEPARATOR] [-v START] [-w WIDTH] [FILE...]`

Use `-b a` for all lines, `-b t` for nonempty lines (the default), or `-b n` for none. Use `-n ln`, `-n rn` (default), or `-n rz` for left alignment, right alignment, or zero padding. The defaults are a tab separator, first number 1, and width 6. Read standard input when there are no operands or when a file is `-`. Numbering continues across files.
