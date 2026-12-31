# M48a interpreted languages

The standard image provides three interpreters. Try these in Terminal.

| Language | Command | Native API |
|---|---|---|
| [Lua 5.4.9](M48a-LUA.md) | `lua -e 'print(6 * 8)'` | Lua C headers and `-llua` |
| [QuickJS 2026-06-04](M48a-QUICKJS.md) | `qjs -e 'print(6 * 8)'` | `quickjs.h` and `-lquickjs` |
| [MicroPython 1.26.1](M48a-MICROPYTHON.md) | `micropython -c 'print(6 * 8)'` | Command line only |

Each command accepts a script path and arguments. Running it without
arguments opens its Terminal prompt. Ctrl+D finishes input. See `man lua`,
`man luac`, `man qjs` and `man micropython` for the supported options.
The [source pins](../config/toolchains/developer/sources.json), patches
and [build recipe](../tools/developer_image.py) supply the same runtimes
and licenses to live and installed systems.

## Write and run a script

In Terminal, run `cd ~`, then `editor example.js`. Enter and save these lines.

```js
#!/bin/qjs
print("Hello", scriptArgs[1])
```

Run `qjs example.js Gultall`. To launch it directly, run
`acl edit example.js --owner rwxm` followed by `./example.js Gultall`.
The other interpreters accept `#!/bin/lua` and `#!/bin/micropython`.
Scripts run with the account, environment, working directory and streams
of an ordinary application. Only execute trusted programs and modules.

## File Manager and Find

Double-click a source document to open Editor with syntax highlighting.
Right-click and choose **Run** to start it in Terminal in the script's
directory. Paths are passed as literal arguments. The prompt stays open
with the program's exit status in `$?`.

| Suffix | Default type | Run command |
|---|---|---|
| .lua | text/x-lua | lua |
| .py | text/x-python | micropython |
| .js, .mjs | text/javascript | qjs |

Suffix matching ignores letter case. QuickJS runs `.mjs` files in module
mode even without static imports or exports. The path passed to the script
retains its original spelling.

Executable files take precedence over suffixes. Give executable scripts
a valid shebang. Double-click and Run both use native execution, with
the [GUI marker](UI-METADATA.md#launching-a-graphical-executable)
selecting how to display the program. Use Open With to edit such scripts.

## Native embedding and package launch

The [Lua](../qualification/m48a/lua/lua-host.c) and
[JavaScript](../qualification/m48a/quickjs/qjs-host.c) examples demonstrate
named event callbacks, structured arguments, preserved filenames and source
lines, and another successful call after a script exception. These are
independent examples. M48b retains the language, form API and package format
decisions.

For binary packages, [calls 75 and 76](SYSCALLS.md#calls-7576-and-registered-executable-formats-m48a)
let an administrator associate a binary prefix with a native launcher and
let that launcher read the original matched bytes by offset. Include
`<gultall/gultall_format.h>` for the C interface. Registration lasts until
removal or reboot. No associations are installed automatically. A signature
identifies a format and conveys no trust in the content.

The kernel uses the existing executable acquisition and child publication
paths. It matches at most 32 bytes in the already acquired header. A
fallibly allocated AVL index supports exact lookups at each prefix length
without scanning all registrations. The selected path has shared ownership
until copied into the launch arguments. The private child takes ownership
of the matched input before publication. Pre-publication failures discard
that input with the other private state. No registry lock is held while
opening a file or reading a snapshot. See the [native probe](../payloads/qualification/format_probe.c)
for a complete registration, launch and removal sequence.

## Reproduce qualification

For the three runtimes on the standard image, use
`just build-system` and
`just qualify-m48a --only lua --only quickjs --only micropython`.
Run `just qualify-m48a-files` to check highlighting and Run for all
four extensions, an executable shebang and renamed console and GUI programs.
It also checks [MIME icons](UI-METADATA.md#file-icons), a custom folder,
both games' world files, PNG and JPEG previews, and damaged JPEG fallback.
For all checks including the test-only format launcher, use a separate image.

```sh
GULTALL_M48A_TESTS=1 python3 tools/gultall.py build --system --system-image build/m48a-probe.img
just qualify-m48a
```

The driver stages sources and a sample package on a disposable disk copy.
It checks splash pixels, fetch, /sys/summary and guest results under
`build/m48a-qualification`. The editor check creates, edits and runs a Lua
script entirely inside the guest. The format check uses the live user for
the denied operation and the authenticated Administrator for updates.
It removes the rule and renames the package before releasing the handler
through its input pipe, then checks the handler's output, error and status.
