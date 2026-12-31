# QuickJS on Gultall

The [developer source pins](../config/toolchains/developer/sources.json)
identify the QuickJS 2026-06-04 release by URL and SHA-256. The standard
image installs `/bin/qjs`, `/usr/include/quickjs.h`, `/usr/lib/libquickjs.a`
and the upstream MIT license at `/usr/share/licenses/developer/quickjs`.
See [the command manual](../payloads/commands/definitions/qjs.md) for
examples, supported imports and omitted Unix facilities.

## Runtime and shell

The [build helper](../tools/quickjs_port.py) links upstream QuickJS,
Unicode, regular expression, decimal conversion and utility sources into
the SDK. The [Gultall shell](../payloads/commands/hosted/qjs.c) adds the
upstream standard module and module loader. The shell uses the hosted
line editor in Terminal. Pipes and redirected input use ordinary mlibc
streams. Batch input is fully read before execution, including on pipes.
A failed read aborts execution. Scripts inherit the interpreter process's
working directory, environment and file permissions. Cancellation belongs
to the shell's process control.

The [port patch](../config/toolchains/developer/quickjs-gultall.patch)
records allocation sizes in aligned prefixes because the Gultall mlibc
configuration omits `malloc_usable_size`. This keeps runtime memory and
garbage collection accounting available. A module that still awaits a
promise after the last runnable job reports an error. The shell has no
external event sources that could wake it.

## Native embedding

The SDK exposes the QuickJS engine. Each host owns its runtime and
contexts and supplies the callbacks and modules it needs. Keep each
runtime on one thread at a time. Release owned values before freeing the
context, then free the runtime. A host calling `JS_Call` owns the result
and keeps ownership of the function and arguments. On `JS_EXCEPTION`,
retrieve the exception with `JS_GetException` and release that value after
reading its diagnostics. Supply a source filename to `JS_Eval`, including
for in-memory source.

The default interpreter stack budget in the SDK is 32 KiB to leave room
on the default 64 KiB hosted stack for startup and native frames. Hosts
needing deeper recursion should reserve a larger stack at link time and
set the budget to fit available space. The shell reserves 2 MiB of
demand-paged user stack and permits QuickJS to use 1 MiB.

## Guest checks

After building the image run `just qualify-m48a --only quickjs`.
The [guest fixtures](../qualification/m48a/quickjs) cover file I/O,
arguments, imports, jobs, recursion checks, script errors and shell input.
The [native host](../qualification/m48a/quickjs/qjs-host.c) builds with
`clang qjs-host.c -lquickjs -o qjs-host` inside Gultall. It looks up
`onClick`, passes three event objects and catches the second call's
exception at `handlers.js:2`. The final call verifies recovery in the
same context.
