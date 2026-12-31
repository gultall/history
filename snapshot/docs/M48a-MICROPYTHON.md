# MicroPython on Gultall

The [developer tool source list](../config/toolchains/developer/sources.json)
pins MicroPython v1.26.1 by SHA-256. The image installs the upstream MIT
license at `/usr/share/licenses/developer/micropython` and the interpreter
at `/bin/micropython`. The [command manual](../payloads/commands/definitions/micropython.md)
covers script files, standard input, the prompt, modules and options.

## Port

[The build helper](../tools/micropython_port.py) uses the Unix port's make
rules, compiler, bytecode VM, garbage collector, command line, import
machinery and POSIX VFS. The minimal make variant avoids Unix libraries
that require sockets, termios, libffi or threads. The
[Gultall configuration](../payloads/micropython/mpconfigvariant.h)
selects the extra language features, double precision floats, arbitrary
precision integers and standard modules. The interpreter is a hosted PIE
with a 1 MiB guarded stack. The VM's ordinary recursion checks run within
that reservation. GC uses setjmp to save registers for conservative root
scanning on this Clang target.

The [platform adapter](../payloads/micropython/gultall.c) connects time,
sleep, prompts and output to mlibc. The [upstream patch](../config/toolchains/developer/micropython-gultall.patch)
routes Terminal reads through the same line editor as Lua and preserves
file and pipe input. The built-in `input()` reads through the same stream
as `sys.stdin.readline()` so alternating calls consume consecutive lines
from Terminal, files and pipes. Input errors while reading scripts propagate to the
interpreter. The shell handles cancellation at process level. In a REPL
an uncaught Python exception returns to the prompt.

File operations use the caller's access rights and working directory.
File writes are unbuffered. Flush has no durability guarantee. The hosted
descriptor API rejects append opens. There is no POSIX signal handling,
thread module, native code emitter, raw memory module or network stack in
this port. Scripts are ordinary user programs with the authority of the
interpreter process. The port does not provide a sandbox.

## Qualification

Run `just qualify-m48a --only micropython` after building the
system image. The [guest checks](../qualification/m48a/micropython)
exercise the installed manual, script and module loading, arguments,
environment, integer and floating point operations, JSON file round trip,
collection, allocation failure, pipes, exit status and line diagnostics.
