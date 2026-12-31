Use `llvm-ar rcs libmaths.a add.o mul.o` to create or update an archive
and its symbol index. Use `llvm-ar t libmaths.a` to list members and
`llvm-ar x libmaths.a` to extract them into the current directory.

Link with `clang main.o libmaths.a -o main`. The archive supplies objects
for the native dynamic executable.

License and attribution in `/usr/share/licenses/llvm/llvm.txt`.
