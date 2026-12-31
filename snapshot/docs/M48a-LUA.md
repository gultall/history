# Lua on Gultall

The [M46d toolchain](M46d-TOOLCHAIN.md) already ships the upstream Lua
5.4.9 interpreter, bytecode compiler, headers and static library. The
[developer tools build](../tools/developer_image.py) compiles all of the
core and standard library objects from the [pinned release](../config/toolchains/developer/sources.json).
The license is in `/usr/share/licenses/developer/lua.html`.

## Run scripts and modules

In Terminal, create `answer.lua` with `echo 'return 47' > answer.lua`.
Open `editor answer.lua`, change 47 to 48, save and close. Run
`lua -e 'print(require("answer"))'` from the same directory. Use
`luac -p answer.lua` to check syntax. For executable scripts, start with
`#!/bin/lua` and give the owner execute permission with
`acl edit script.lua --owner rwxm`. See `man lua` and `man luac`.

The M48a build uses Lua's POSIX support for shell operations and
temporary files. This enables `io.popen` and lets `os.execute` decode the
wait status returned by Gultall's hosted C library. Both run commands
through `/bin/shell`. Library loading uses the M46a dynamic loader.
The interpreter exports its symbols so C modules can use the same Lua
state. Build [an example](../qualification/m48a/lua/lua-module.c) with
`clang -fPIC -shared lua-module.c -o example.so` and run
`lua -e 'print(require("example"))'`. Scripts and native modules execute
with the process's permissions.

The Terminal front ends use Gultall's console input and process cancellation.
The port omits the Unix SIGINT hook. The hosted C library lacks process
CPU time and append opens. Lua's `os.clock()` therefore returns a negative
value and `io.open` with append mode can fail.

## Embed Lua

Compile [the native host](../qualification/m48a/lua/lua-host.c) with
`clang lua-host.c -llua -o lua-host`. Put [handlers.lua](../qualification/m48a/lua/handlers.lua)
in the working directory and run `./lua-host`. It opens the standard
libraries and loads the script as text in a single owned Lua state.
Each protected invocation looks up a named function, allocates an event
table and checks the result or error. On the second call the host verifies
`handlers.lua:5: read-only document`. A third event confirms that the
state still works and retained its previous updates. The host removes
each result or diagnostic from the stack before continuing and closes
the state on exit. This is a sample embedding, with no GUI API dependency.

After `just build-system`, run `just qualify-m48a --only lua`. The
[guest tests](../qualification/m48a/lua) also exercise script editing,
the interactive prompt, redirected input, bytecode, module loading,
binary file operations, shell status and the standard libraries.
