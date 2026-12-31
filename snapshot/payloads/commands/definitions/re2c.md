Run `re2c -o scan.c scan.re` to turn a C source template with re2c
rules into a C scanner. Compile it with `clang -c scan.c -o scan.o`
and link it with your parser and input routines.

License and attribution in `/usr/share/licenses/developer/re2c`.
