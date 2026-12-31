# M15b: Command definitions and plain manuals

M15b adds self-contained executable manuals and a generated native argument
parser, entirely in ordinary userspace. It awaits independent review. The founder
released implementation on 2026-11-16 and permitted documentation-only integration
when a command's grammar cannot be represented faithfully. M15c/M15d remain on
hold; no rich rendering, geometry extension, pager or foreground-input change is
included here.

## Authoring and build integration

Native utility definitions live in `payloads/commands/definitions/<name>.jsonc`.
Their Markdown files are resolved relative to that definition, canonicalized and
restricted to the source tree. `tools/command_metadata.py` is the build-time
validator/generator. `compile_definition(path)` returns a normalized private
bundle and its prose dependencies; `encode(bundle)` returns deterministic UTF-8
ordinary JSON; `generate_c(bundle)` emits parser tables and a native entry adapter.
`tools/gultall.py` compiles all three products together and records a dependency
manifest under `build/<name>.manual.dependencies.json`. Every build rereads all
referenced prose, so changed, missing or unreadable input cannot leave stale
embedded documentation. No third-party package is required.

Source and wire contracts follow the approved [focused design](M15b-PREIMPLEMENTATION.md).
The explicit parser-policy field is named `policy`, beside the `parser` selector.
The selector is `generated` or `documentation-only`; policy contains
`option_mode`, `double_dash`, `unknown_option`, and `short_clusters`. Source arrays
and `repeatable` receive their documented defaults; emitted bundles include them.
Runtime accepts omitted `repeatable` as false as well. Unknown fields, duplicate
keys, invalid scalars/UTF-8/NUL, incompatible defaults, invalid cardinalities,
duplicate identities/spellings and unsatisfiable option dependencies are rejected.
JSON nesting is bounded at 64 containers and interface nesting at 16 levels,
exactly the version-1 format limits. Population and byte sizes use checked
arithmetic and available storage, without fixed file/option/command ceilings.

Sources accept comments outside strings, but never trailing commas. Embedded
and external bundles accept strict JSON only. JSON syntax diagnostics retain
line/column; semantic errors identify the definition and field path. Prose lookup
errors also identify the field and filesystem cause. Markdown syntax interpretation
and diagnostics remain M15c work.

All 23 native utilities, including man, have embedded definitions. Echo retains
its original parser and uses documentation-only metadata: only an initial `-n`
is special, and `--` is text. This is the founder-directed exception rather than
a new grammar mode. Its English manual describes those rules. Other utilities
use generated tables; head/tail take effective `-n` values from the tables, and
wc uses explicit flag counts. Existing command operation code remains responsible
for filesystem effects, semantic checks such as sleep deadline overflow and
printenv identifier validity, and operation-specific statuses. Existing direct
utility unit tests still compile their original entry paths; separate generated
entry tests and guest command probes cover the integrated paths.

A generated command subtree must use generated interfaces throughout; when an
upstream or ad-hoc subtree cannot use that grammar, select documentation-only
for the enclosing command. A documentation-only executable still embeds the same
complete bundle and uses the same manual validator and identity rules. Source
ports must preserve applicable upstream attribution and licensing in their prose;
binary-only programs may use external fallback.

## ELF storage and inspection

The assembler emits `.gultall.command` with no section flags. The common linker
script uses `KEEP` and `:NONE`. Every documented payload has a post-link check for
one SHT_PROGBITS section, flags zero, byte alignment one and no file overlap with
PT_LOAD. Full prose is not part of each program's mapped image; only the parser's
needed tables are mapped. Stripping must preserve `.gultall.command`.

`manual_elf.c` reads via a positional-reader callback. Production man supplies
ordinary filesystem reads; host tests supply real short file reads. It validates
ELF64 little-endian x86-64 ET_EXEC headers, table sizes and checked extents, names
and their termination, extended counts/indexes through section zero, metadata
uniqueness/type/flags/alignment and overlap with section/name tables or loadable
segments. Section entries are traversed sequentially and the name table is cached;
there is no whole executable read or repeated scan from offset zero. A valid ELF
without sections can still select an external fallback. The loader remains
independent of documentation and takes its existing immutable executable snapshot.

`manual.c` decodes an owned JSON buffer in place and retains indexed nodes in a
fallible buffer. It rejects duplicate keys before schema validation. Strings are
borrowed only from that private input, never kernel memory. Schema validation
matches the build validator, including identity uniqueness and transitive
constraint feasibility. No external source file is needed at runtime. Concurrent
file changes may cause validation failure; man promises no filesystem snapshot.

## Generated parsing and ownership

`command.h` documents the result/table lifetime contract. A caller initializes a
result to zero, parses borrowed argv using validated generated tables, consumes
the result, and clears it on every outcome. Instance buffers own operands, option
counts/effective values, and parent scopes. Option strings remain borrowed from
argv or immutable tables. Repeated value options expose their count and last
effective value. Defaults never set explicit presence, trigger exclusion, or
satisfy a dependency. Constraints are checked before the command body runs.

Generated native entry code preserves version-2/3 startup fields, grants and the
full version-3 environment while constructing a NUL-terminated operand argv.
Defaults and options are taken from the same definition that man documents.
Invalid invocation returns 2; entry allocation and diagnostic-output failures
use `command_failure_status`, defined by the native consumer (1 by default in
`common.h`, overridden to 2 by cmp). The parser library itself retains its 0/1/2
result API. Successful validation calls the utility's existing operation code. Diagnostics identify
option spellings and sanitize untrusted argument bytes. They require no heap
allocation. Utility-specific operation statuses are preserved, including cmp's
0/equal, 1/different, 2/error and false's intentional status 1.

Subcommand selection occurs once required parent positionals have been collected,
at an eligible positional matching a child name. Parent cardinality and option
constraints are checked before switching. Parent scopes remain owned in
outermost-first order in `result.ancestors`; their options are not inherited by
the selected child. `command_scope_get` reads their values. Consumers can inspect
both parent and selected-child results. Generated applet entry tables can be
selected by an argv[0] basename or alias; an unrelated argv[0] uses the executable's
default runtime parser. This execution convenience never weakens man's separate
strict documentation identity check.

Library parser/document instances are independent and need caller synchronization
if shared. The native entry uses one process-local result for each single-threaded
utility. No kernel lock or process-global allocator is introduced. All growth is
fallible through the existing native eager allocation interface. Partial parsing,
JSON construction, dependency-closure checks, invocation-path generation and
plain output preparation unwind owned storage without allocation.

## Guest man and lookup

Invocation at this stage is `man --plain [--applet NAME] [--] COMMAND`.
The generated parser accepts flags in intermixed order. An absent `--plain`
reports that rich output/paging is unavailable and returns 2. No input grant or
input read is used, and no terminal control syscall or escape sequence is emitted.

`command_lookup.h` supplies one borrowed PATH iterator to both shell and man.
Unset PATH supplies no candidates; empty PATH/components mean cwd. Explicit paths
bypass PATH. The shell retains its spawn/status/snapshot behavior. Man opens
regular readable ELF candidates and stops at the first selected executable, even
if it has no manual. Invalid selected metadata never resumes PATH search or falls
back to an external manual. Allocation failure stops lookup immediately.

The requested basename must match a bundle ID or declared alias. Bundle default
is not an implicit identity match. Explicit applet selection first requires a
matched dispatcher, then an applet ID or alias. Embedded and external bundles
share `manual_select`, and headers show requested aliases and dispatcher context.
External fallback is `/usr/man/<requested-identity>/manual.json`, only when the
selected executable has no metadata or a bare name has no executable candidate.
Explicit paths must identify an installed executable. Alias fallback directories
use the requested alias, with no canonical-name retry. External-only manuals are
labelled; valid embedded documentation takes precedence.

`manual_plain.c` prepares generated NAME/SYNOPSIS/DESCRIPTION, argument/option/
constraint/subcommand sections and attached prose before emitting any manual
bytes. Nested synopses include parent invocation arguments. Attached sections are
labelled “Markdown source”; markup stays visible. ESC, disallowed C0/C1 and DEL
are escaped; tabs become four spaces, newlines and valid UTF-8 remain. This applies
to every output field. Failure before emission produces only a bounded static
error message; output failure returns 1 and releases all resources. Positive
short writes are retried; zero progress and negative writes fail. Read handles
close on all paths. No terminal state changes or restoration are attempted;
prior shared terminal state can still affect appearance. Rich cleanup/restoration,
forced-termination recovery and pager behavior belong to later milestones.

## Qualification and debt

Reproduction commands and inspected evidence are in the milestone handoff.
`GULTALL_M15B_TESTS=1` enables `/tests/command_fixture` and a deliberately malformed
bundle in an otherwise valid ELF. These are ordinary guest files/programs, not
kernel implementations of manual functionality. Guest-only `man_alloc*` builds
link the same man/parser/reader/renderer sources through a native syscall adapter
that injects -12 after selected allocation counts (0, 3, 4, 6, 7, 8 and a successful
12-allocation budget). All other calls, including release, file I/O and output,
reach the production kernel. These exercise parser, lookup, ELF storage, JSON and
output-preparation failures, without adding a kernel test interface or claiming
actual system-wide memory exhaustion. Host adapters used by sanitizer
tests never enter the image. The fixture has defaults, exclusion/dependency rules,
a subcommand, applet aliases and hostile prose; the host only types commands and
inspects real guest output/pixels.

No syscall is added or modified. Calls 0, 3/4, 13, 27, 29 and 31 retain their
existing arguments, descriptors, errors and ownership in `SYSCALLS.md` and both
C/Rust wrapper libraries. The startup adapter consumes their existing version-3
environment contract. Those artifacts were inspected for consistency and need
no edits; the implementation changes no register, memory, rights or safety ABI.

The debt register and accepted M15a findings were reviewed. No M15b blocker or
earlier pressure trigger was reached. ALLOC-002/HANDLE-001 remain due before M17,
FS-002 before M23, ENV-001/002/003 before M27 and API-001 before M47b. No debt is
unilaterally closed. Global terminal state and forced-termination limitations
remain visible for M15e; plain output introduces no presentation mutation.
Physical M15b behavior is unverified and is not an acceptance prerequisite under
the founder's QEMU-only qualification decision.
