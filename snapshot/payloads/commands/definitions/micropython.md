**Usage**

`micropython [options] [-c command | -m module | file] [arguments ...]`

Run a Python source file, a command string or an importable module with
MicroPython. With no program, read source from standard input or open the
interactive prompt in Terminal. Use Ctrl-D or `import sys; sys.exit()`
to leave the prompt. Use `-i` to inspect globals after a program finishes.
Use `-h` for the full option list or `--version` to display the version.

For example, `micropython -c 'print(sum(range(10)))'` prints 45.
Use `micropython notes.py example.txt` to run notes.py with example.txt
in `sys.argv[1]`. Executable scripts can start with `#!/bin/micropython`.

Imports search the script directory or current directory first.
Set MICROPYPATH to a colon-separated module path to replace the default
additional search directory /usr/lib/micropython. Use `open` to read or
write files with your account's permissions. Append mode is unavailable.

MicroPython provides a subset of Python and its libraries. This build
supports bytecode execution, arbitrary precision integers, math, JSON,
os, sys and time. Native emitters, threads and networking are unavailable.
The garbage-collected heap defaults to 2 MiB. Use `-X heapsize=8M` for
larger scripts or `-X compile-only` to check a file without executing it.

Uncaught exceptions report the source and line on standard error, and
return status 1. A missing script returns 2. Use `sys.exit(n)` to return
a specific status in the range 0 through 255.
