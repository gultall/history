# M31b shell and utilities

The accepted M31a design selects the native Rust shell at both entry points.
Directory stack and aliases belong to the invoking shell. This milestone
implements the external commands `mv`, `find` and `grep` in Gultall's command
library with generated parsing and embedded manuals.

## Toolkit assessment

| Delivery | Initial work | Ongoing cost |
| --- | --- | --- |
| Configured BusyBox 1.37 or Toybox 0.8.12 multicall build | Port the launcher, build configuration, libc and OS adapters. Install multicall links or dispatch with an explicit applet argument. Provide a Gultall manual entry for each installed applet. | Shared infrastructure reduces the cost of subsequent applets when their dependencies overlap. Rebase build and runtime patches and qualify the enabled applets when updating. |
| Selected applets and shared helpers | Compile individual applets, replace or port their libc-facing traversal, option, output and error helpers, and attach per-executable metadata. | Less initial platform work. Each new applet can introduce another part of the compatibility and helper closure. Divergence complicates comparison and updates. |
| Native Gultall commands | Use the existing generated command library, VFS handles and console output. Implement a shared search walk, byte glob matching and fixed-string search. | Maintain and test these scoped interfaces locally. Each new command is an independent implementation, with common VFS, traversal and command metadata available to reuse. |

BusyBox's `find` uses libbb's recursive walker and matching helpers. Its GNU
GPLv2 distribution requires corresponding source for the distributed port,
including the applicable patches and build inputs. Toybox's 0.8.12 project
license is 0BSD. Review file-level notices when importing sources and keep
applicable notices and attribution with a port. Both approaches need a
pinned version, local patch history, release monitoring and per-applet tests.
[BusyBox releases](https://www.busybox.net/) · [BusyBox find source](https://sources.debian.org/src/busybox/1%3A1.37.0-6/findutils/find.c/) · [Toybox license](https://raw.githubusercontent.com/landley/toybox/0.8.12/LICENSE)

In Toybox 0.8.12, multicall dispatch initializes option state before entering
`find_main`. It separates roots from expressions, calls `do_find` to validate
them, and then calls `dirtree_flagread` with `do_find` as the visitor. The tree
library uses `fstatat` with `AT_SYMLINK_NOFOLLOW`, `readlinkat`, `openat`,
`fdopendir`/`readdir`, `closedir` and `close`. The visitor uses basename
and `fnmatch` for `-name`, stat modes for `-type` and libc output for the
implicit print action. Even this path requires libc strings, allocation,
errno and stream output, and initialization queries the argument budget and
wall clock. The full applet also includes tests/actions using POSIX file mode
and ownership, process execution, and descriptor-relative directory changes.
[Dispatch](https://www.landley.net/toybox/code.html) · [find](https://raw.githubusercontent.com/landley/toybox/0.8.12/toys/posix/find.c) · [tree helpers](https://raw.githubusercontent.com/landley/toybox/0.8.12/lib/dirtree.c)

Gultall has counted path opens and stat, per-open directory cookies, VFS
traversal and rights checks, and native process exit statuses. It lacks a POSIX
libc with errno/stdio, descriptor-relative open/stat and POSIX uid/mode
authority semantics. A POSIX traversal adapter cannot be a direct wrapper
around a Gultall directory handle. Native search uses the path VFS, separate
metadata/enumerate/read rights, and checks directory identity along the
active walk. Traversal is subject to concurrent namespace changes. The native
commands run through the same PATH as other utilities. Use `man mv`,
`man find` and `man grep` to read their generated interfaces. A later
multicall port would need one embedded bundle with applet identities, or
per-applet executables with distinct bundles.

Select native implementations for all three commands. The search subset
needs neither regex nor the full upstream expression grammar, and native
rename already provides same-mount replacement. M31a identified similar
libc/descriptor gaps in shell ports. No new syscall is needed.

## Interactive shell

Both init recovery and Terminal still launch `/bin/shell`. The image
build packages the Rust implementation for that path, including the editor,
prompt, grammar, scope, history and foreground evaluator. The old C
fixtures remain available for the accepted behavioral reference. The
M31a staging flag applied to the M31a tree.

One shell continuation owns its environment snapshots, alias table,
directory stack, editing and history state, seat inventory and completion
handles. Growth uses fallible page-backed arrays. A temporary command scope
is dropped after execution. Persistent variable updates build both snapshots
before committing. The shell funds the directory-stack slot before changing
the working directory, and failed navigation preserves the stack. Paths in
the stack are saved absolute directory names and may become stale if moved
or removed. `dirs` lists the current directory followed by saved entries.
`pushd DIR` saves the current directory and changes to DIR. `pushd` exchanges
the two leading entries and `popd` returns to the most recently saved path.

Alias definitions are single-command source text. Substitution occurs in
unquoted command position after leading assignment words and before word
expansion. Re-lexing preserves the original trailing arguments and checks
syntax before any command runs. An alias may call its own underlying command to supply default arguments.
A cycle through multiple aliases reports ELOOP. `alias` prints reusable definitions, `alias NAME`
prints one definition, and `unalias -a` clears the table.

Tab uses the editor's cursor and the lexer word spans. In command position,
it offers builtins, session aliases and PATH candidates. When the original
word suppresses alias substitution, completion skips aliases and preserves
that suppression in its edit. The PATH walk uses
the same component interpretation as execution, including temporary prefix
assignments and empty components. Commands with slashes use the ordinary
pathname directly. Candidate executables must be accessible regular files
with a native ELF header. Launch still validates the complete private image.
For virtio-fs, the kernel stages the observed file length before validation
or child construction. All mappings are populated from that private image.
The host may change the source while it is being read. A short or failed
transfer aborts spawn and releases the staging storage. Argument completion
offers accessible entries, including directory targets for explicit path
navigation. A leading dot opts into hidden
names. Completion quotes insertable printable ASCII bytes for the existing
editor, with slash on a unique directory and a space after a unique final
file or command. Multiple matches list the candidates and extend only the
common prefix. A missing match preserves both line and cursor.

The shell validates an entire seat report before editing. It keeps the
already-read suffix's key state separate from the newly synchronized FIFO
inventory after ordinary foreground return. An isolated return discards the
suffix. Advanced loss generation discards the unfinished edit and resets
locks. Child completion and loan controller handles have independent scoped
owners. This uses the existing console, filesystem, process, and IPC ABI.
The C and Rust wrappers and living syscall reference still describe the
same calls and wire structures.

`mv` uses native rename. Cross-mount moves return EXDEV with the source
intact. The shared utility pathname view retains the spelling, basename and
directory requirement. `mv` sends the requirement through call 46 so ext4
checks the actual source entry under its namespace writer lock. Virtio-fs
cannot enforce that condition atomically and rejects the flagged request.
A destination resolving to a directory still receives the source basename.
A bare looping final link can be replaced if metadata lookup without following
it succeeds. Search keeps one enumeration handle per active directory, and grows
its path and traversal storage on demand. Each path failure is reported
before traversal continues where possible. The final entry uses NOFOLLOW
and must itself be a directory when spelled with a trailing slash. Directory
identities detect active-ancestor cycles. Native VFS resolves
intermediate components by path, so concurrent renames can affect results.
`grep -l` carries a fixed-string matcher across read chunks and closes a file
on its first match. Line output needs storage proportional to the current
line. Allocation and I/O errors produce grep status 2, including after a
match in another file.
