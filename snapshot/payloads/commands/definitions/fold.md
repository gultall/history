**Usage**

`fold [-bs] [-w WIDTH] [FILE...]`

The default width is 80 display columns. Use `-b` to count bytes or `-s` to break at whitespace when possible. Display mode measures UTF-8 characters, expands tabs to eight-column stops, and accounts for backspace and carriage return. Read standard input when there are no operands or when a file is `-`.
