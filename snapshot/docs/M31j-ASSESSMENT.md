# M31j practical scripting and Dash assessment

The two scripts use the installed Rust shell and existing commands. Copy
them to a writable Gultall directory and run them from Terminal or recovery.
`shell SCRIPT ...` and the native `#!/bin/shell` entry point both work.
[Workflow scripts](../tools/fixtures/m31j)

## Source audit

```sh
shell source-audit.sh '/home/root/source tree' 'TODO stage' > audit.txt
```

The script enters the supplied tree and lists each file containing the
literal once. Recursive grep skips directory symlinks. Keep the output
outside the searched tree. Status 0 means at least one match, 1 can mean
no match or a failed `cd`, and 2 indicates a grep error. A failed `cd`
prints a diagnostic and exits before the search. A grep error can leave
records for readable files in the output, so check the status before using
the report.

## Staging manifest

```sh
shell stage-manifest.sh '/home/root/source tree' 'nested/main file.c' -flags > manifest
cd '/home/root/source tree' && sha256sum -c /absolute/path/to/manifest
```

The two named inputs represent a source file and its build flags. The
script emits digest records in argument order with names relative to the
supplied working directory. Use a separate output path and verify from
the same directory. Keep the output as a draft until the script succeeds.
Redirection opens the draft before the interpreter starts. When a later
input is missing, the earlier digest can remain in the draft and the
diagnostic goes to stderr. A caller can gate its next action with `&&`.

For these fixed workflows, quoting and a single-line status guard suffice.
The manifest script uses two explicit operands. The shell can forward
`"$@"` but has no `shift` to strip the directory operand for variadic
forwarding. A multi-command branch such as selecting a default for an
empty input is also awkward. The tested `if test -n "$1"; then …`
script fails native parsing with status 2, and calling `test` on its own
returns 127. Chaining `&&` and `||` can gate individual commands but
does not distinguish a false predicate from a failed command in the
success branch. Neither workflow needs a pipeline for error handling.
The native last-stage status would hide an upstream error if a report
were piped directly to a successful formatter.
[Native script contract](M31e-IMPLEMENTATION.md)

## Pinned comparison

The candidate is upstream Dash **0.5.12**, using Debian's unmodified
`dash_0.5.12.orig.tar.gz`, SHA-256
`6a474ac46e8b0b32916c4c60df694c82058d3297d8b385b74508030ca4a8f28a`.
Build the host reference with `./configure --without-libedit` and `make`.
Its `COPYING` identifies BSD-3-Clause terms for the core and separately
identifies the GPL-licensed `mksignames.c` generator. Review its generated
output, per-file terms and distribution notices before any import. This
assessment contains two original shell scripts and no Dash source or binaries.
[Pinned archive](https://deb.debian.org/debian/pool/main/d/dash/dash_0.5.12.orig.tar.gz)

| Workflow edge | Dash 0.5.12 source path | Gultall integration needed |
| --- | --- | --- |
| Start and read the script | `main.c`, `input.c` and `redir.c` use libc startup, allocation, script open/read/close, error handling with `setjmp`/`longjmp` and signal setup. | Gultall starts at a counted native startup record. The M31f SDK maps regular-file operations but uses caller-owned descriptors and negative errno. A port needs a target C runtime and native entry, argument/environment translation, allocator and exception support. |
| Select the tree and run grep or sha256sum | `cd.c` calls `chdir`. `eval.c:evalcommand` uses `exec.c:find_command` for PATH lookup. The external-command path uses `jobs.c:vforkexec` and `exec.c:shellexec`/`tryexec`, ultimately `execve`. A final command can take the replacement path directly. | Native VFS supports cwd and file access. The SDK spawns a new executable and returns a WAIT capability. It lacks PATH resolution, `fork`/`vfork` and executable replacement. A restricted port must adapt both external launch paths, preserve the inherited job and independently selected streams, and apply the native executable and shebang rules. |
| Observe success, failure and redirected output | `jobs.c:waitforjob` collects wait status through the Unix child path, with `wait3` in this Linux build. `redir.c:sh_open` and its save/restore paths use create/truncate, numbered descriptors, `fcntl`, `dup2` and `close`. `trap.c` uses signal masks and dispositions. | Native waits use owned handles and return kind/status/detail. The current SDK's file opens lack create/truncate, though native VFS has both. Native stdio bindings can be selected at spawn. A compatible descriptor layer must preserve saved bindings, shared offsets and EOF behavior, or a scoped port must adapt redirection in the evaluator. Native console jobs provide cancellation and stopping through their own authority, with no corresponding Unix signal API. |
| Extend to pipelines or substitutions | `evalpipe` and `evalbackcmd` connect a pipe with `dup2` and use `forkshell` to resume evaluation of an existing syntax tree in a child. | Native pipes and stream bindings cover the transport. Spawn alone does not copy evaluator continuations, functions, variables or trap state. Supporting these paths with native spawn entails an explicit child-evaluation representation, or additional process semantics under a separate design. |

The prototype check compiled the upstream host executable and inspected its
ELF and imports. The host binary requests `/lib64/ld-linux-x86-64.so.2`
and imports glibc process, signal, descriptor and runtime interfaces.
An `x86_64-none-elf` freestanding compile of `src/eval.c` with the
generated build headers and the Gultall SDK include directory failed on
`stdlib.h`. Supplying a header would still leave the runtime and process
paths above. A parser-only exercise would skip the two essential external
commands. There is no Dash guest comparison for these workflows.
[M31f compatibility contract](POSIX.md)

## Options for the founder

| Option | Expected work | Tradeoff |
| --- | --- | --- |
| Keep the current evaluator for these workflows | Use the two scripts and keep output provisional until success. | Both workflows already run in Gultall. Optional and variadic inputs still need workarounds. |
| Target the native scripting gaps | Estimate a few engineer-days for a focused `test`/argument-handling increment. Budget one to two additional weeks for structured conditionals with streaming script parsing, source locations, fallible allocation and focused host/guest regressions. | Reuses native PATH, shebang, job cancellation and standard streams. Gultall owns the language semantics and maintenance. |
| Prototype a separate noninteractive Dash | Budget several weeks for a target runtime, descriptor translation, a spawn-based simple-command path, status and cancellation tests. Budget separately for pipelines, substitutions, broader shell behavior and upstream update work. | Dash already has structured grammar and builtins. The prototype would carry local edits in startup, execution, jobs and redirection even with interactive editing disabled. Review and retest that patch surface with each upstream update. |

The recommendation for these workflows is to retain the current evaluator
and address native gaps if more scripts need them. Reconsider a separate
Dash interpreter if a corpus of intended scripts needs more of its language
and the runtime work can serve other ports. The founder owns the decision.

## Reproduction

```sh
just build-system
just qualify-m31j --output build/m31j/workflows --accel kvm
```

The qualification runner types the scripts and fixture data into the guest,
checks the boot label in serial and splash pixels, then checks produced
bytes, diagnostics and statuses. To repeat the reference comparison, invoke
the built Dash executable with the same scripts and fixture data on a POSIX
host with GNU grep and sha256sum. The host comparison exercises the pinned
evaluator with host utilities. It does not qualify a Dash port.
