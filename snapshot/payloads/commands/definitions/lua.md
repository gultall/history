Run `lua` in Terminal for the interactive prompt. Enter an expression
and press Return to see its value. Backspace corrects the current line.
Press Ctrl+D to leave the prompt.

Use `lua -` to read a script from standard input. In Terminal, press
Ctrl+D to finish the script and run it. Both `lua` and `lua -` accept
scripts from files and pipes, for example `echo 'print(42)' | lua`.

Run `lua script.lua arg` to pass arguments to a script, or use
`lua -e 'print(6 * 7)'` to evaluate a statement. Use `lua -v` to
print the version. Run bytecode from luac with `lua script.luac`.

Use `require("example")` to load a Lua module from `./example.lua` or
a native module from `./example.so`. Build a C module that exports
`luaopen_example` with `clang -fPIC -shared example.c -o example.so`.
Run only trusted scripts and modules. They use your access to files
and can launch commands with `os.execute` and `io.popen` through
`/bin/shell`. Process CPU timing with `os.clock` is unavailable.

To embed Lua 5.4, include `<lua/lua.h>`, `<lua/lauxlib.h>` and
`<lua/lualib.h>`. Link with `clang host.c -llua -o host`. Add
`-Wl,--export-dynamic` if your host loads C modules that use Lua symbols.

License and attribution in `/usr/share/licenses/developer/lua.html`.
