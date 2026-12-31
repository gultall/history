Run `lemon -q unit.y` to generate unit.c and unit.h without a parser
report. Compile the generated source and link it with the program that
feeds tokens to the parser. The SQLite Lemon template ships as
/bin/lempar.c.

License and attribution in `/usr/share/licenses/developer/lemon.md`.
