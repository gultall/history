Run `clang main.c -o main` and then `./main` in a writable directory.
Use `clang++ -std=c++20 main.cpp -o main` for C++ with shared libc++.
Use `-c` to stop after producing an object, `-O2` for optimization,
`-I` for headers and `-L` for libraries. Use `-v` to inspect the link.

The native x86-64 driver uses mlibc, the integrated assembler and LLD.
It produces dynamic PIE programs with /lib/ld.so. Static linking is
unsupported. For a library next to its client, run

`clang -fPIC -shared widgets.c -Wl,-soname,libwidgets.so -o libwidgets.so`

`clang main.c -L. -lwidgets '-Wl,-rpath,$ORIGIN' -o main`

License and attribution in `/usr/share/licenses/llvm/clang.txt`.
