Run `qjs script.js arg` or `qjs -e 'print(6 * 7)'`. For files, the
`scriptArgs` array starts with the script path followed by its arguments.
With `-e` or `--eval`, it contains the arguments after the code. Use
`--` before a filename beginning with a dash. An executable script can
start with `#!/bin/qjs`.

Use `qjs -` to read a whole program from standard input. With no file,
`qjs` runs redirected or piped input, or prompts in Terminal. The prompt
evaluates one line at a time. Press Ctrl+D to finish input.

Use `-m` or `--module` before the file or expression to force module
mode, including for top-level await. Files ending in `.mjs` (in any
letter case) and programs with detected import or export declarations
use module mode automatically.
Relative imports resolve from the script's directory.

Use `print` or `console.log` for output. Import the QuickJS standard
module for file, stream and environment access with your usual permissions.

```js
import * as std from "std";
const out = std.open("answer.txt", "w");
if (!out) throw Error("cannot open answer.txt");
out.puts("42\n");
if (out.close() < 0) throw Error("write failed");
print(std.loadFile("answer.txt"));
```

The Gultall shell drains pending promise jobs. It omits the upstream
`os` module, workers, timers, native module loading and the `std.urlGet`,
`std.popen` and `std.fdopen` functions. Standard streams remain open.
A module waiting with no runnable job reports an error.

Use `--version` to print the release and `-h` or `--help` for usage.
Script errors exit with status 1. Invalid options exit with status 2.

For native embedding, include `<quickjs.h>` and link with `-lquickjs`.
The library provides the engine. The host supplies I/O and module loading.
The SDK starts with a 32 KiB recursion budget on the default 64 KiB host
stack. To match the shell, link with `-Wl,-z,stack-size=2097152` and
call `JS_SetMaxStackSize(rt, 1024 * 1024)` before creating the context.
See `/usr/share/licenses/developer/quickjs` for the upstream license.
