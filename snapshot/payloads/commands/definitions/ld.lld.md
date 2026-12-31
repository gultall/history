Use `clang main.o -o main` or `clang++ main.o -o main` to supply the
Gultall startup objects, runtime libraries and interpreter. Pass linker
options through the driver with `-Wl,`. For a direct link of independent
position-independent objects, use `ld.lld -shared part.o -o libpart.so`.

The native linker buffers regular output and publishes it by rename.
Use `--no-undefined` to reject unresolved references in a shared library.

License and attribution in `/usr/share/licenses/llvm/lld.txt`.
