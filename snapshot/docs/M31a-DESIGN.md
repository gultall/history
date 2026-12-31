# M31a shell direction and feasibility

**Founder decision: Gultall shell ported to Rust.** M31a fixes the input defects
and demonstrates a path from the existing editor to a native Rust evaluator.
M31b delivers the port in Terminal and recovery. Porting before M31c lets the
Rust shell own completion handles and pipe ends as those features arrive.
The founder approved preserving unread typeahead as the default and making
input isolation an explicit choice for interactive programs.

## Options

| Approach | Job control and scripts | Gultall integration and migration cost | Licensing and maintenance |
| --- | --- | --- | --- |
| Port Dash, source version 0.5.12 (Debian 0.5.12-13) | Supplies aliases, jobs, wait, fg, background commands, pipelines, redirection, shell scripts, short-circuit lists and login profiles. Directory-stack built-ins would need local work. | Highest initial cost. Its job and evaluator paths expect Unix process and terminal semantics. Running the parser alone does not qualify an interactive port. A local adapter would also have to preserve recovery and Terminal input, history, prompt layers, native power requests and Gultall command lookup conventions. | Predominantly permissive BSD-family terms. Preserve attribution and audit per-file terms and optional dependencies at import. Maintenance includes upstream releases, compatibility tests and rebasing local adaptations. |
| Extend the native C shell | Build only the scoped job, pipeline and scripting facilities over native authority. Neither M31e feature is present. | Lowest migration cost. Existing lexer, parser, expansion, environment and shell-local built-ins can stay in service. The shell already runs with the same console capabilities in recovery and Terminal. M31c and M31d still need changes to native contracts. | Apache-2.0 in-tree. Maintain the small shell language and its tests locally. |
| Rewrite the native shell in Rust | Same native prerequisites and feature scope as C, plus a behavioral port. Rust helps model owned job and parser state, with fallible allocations required at growth boundaries. | More integration and parity work before feature progress. Reuse the no-std CRT, counted startup arguments, environment and spawn support, console/seat wire types, memory and VFS calls, and settings loader. Reimplement seat report assembly, per-source suppression and keyboard policy, line editing/history, PATH and builtin behavior, prompt schema and rendering, and lexer/parser/expansion. | Apache-2.0 in-tree. Maintenance moves to Rust after cutover. Avoid keeping two live feature implementations. |

Dash's job path sets process groups, changes the controlling terminal's
foreground process group, masks signals around transitions, and waits for Unix
child status. Its pipeline evaluator uses fork-style continuation, pipes,
descriptor reassignment and closure. A port needs C runtime and libc support
for fallible heap allocation, strings, formatted I/O, errno, setjmp/longjmp,
environment, descriptor-based file operations, globbing and process
interaction. Its POSIX path needs fork/vfork and exec or substantial evaluator
adaptation, wait status, groups and signal delivery/masks, TTY byte streams,
foreground selection, and interactive line editing or an adapter to Gultall's
existing editing policy. Native VFS paths, PWD and startup environment are
a starting point. Gultall's spawn creates a new ELF image and grants capabilities,
its completion objects do not provide POSIX child status, and console loans
transfer raw seat reports rather than controlling a TTY via a process group.
M31c supplies scoped native job semantics and M31d supplies native per-process
I/O for pipelines and redirection. Neither scheduled milestone implies a POSIX
libc, general signal delivery, fork-style evaluator execution, or controlling
TTY compatibility. A thin substitution of function names would leave observable
semantics missing. [Dash manual](https://sources.debian.org/src/dash/0.5.12-13/src/dash.1) · [Job implementation](https://sources.debian.org/src/dash/0.5.12-13/src/jobs.c) · [Evaluator](https://sources.debian.org/src/dash/0.5.12-13/src/eval.c)

Debian records BSD-3-Clause for the main Dash sources and GPL terms for a
separate build helper. If choosing a port, review the pinned source and
distribution inputs, including whether to carry that helper and whether to
build optional interactive dependencies. [Debian licensing record](https://sources.debian.org/src/dash/0.5.12-12/debian/copyright/)

## Parser choice and staged migration

Port the existing grammar and expansion behavior to Rust. Brush's MIT-licensed
`brush-parser` 0.4.0 is a standalone POSIX/Bash parser with source spans. Its
public parser requires `std::io::BufRead`. Its tokenizer reads UTF-8 characters,
grows a `String` with `push` and allocates spans with `Arc::new`. Gultall's
freestanding Rust payloads use `no_std`, and its shell lexer tracks byte spans
and reports allocation failure. Reuse would require adapting input and allocation
and checking that unsupported forms are rejected before execution. For M31 the
native grammar is the smaller port. Revisit Brush if broader shell-language
compatibility warrants that work. This assessment is from published source.
[Brush parser API](https://docs.rs/brush-parser/0.4.0/brush_parser/struct.Parser.html) · [Tokenizer source](https://docs.rs/brush-parser/0.4.0/src/brush_parser/tokenizer.rs.html) · [Brush license](https://github.com/reubeno/brush/blob/main/LICENSE) · [Gultall lexer](../payloads/shell/lexer.c) · [Rust runtime](../payloads/lib/gultall.rs)

Use the completed-line callback as the first integration point. Keep the editor
in charge of report assembly while the Rust evaluator returns command status and
whether execution transferred input. In Terminal and recovery, run an external
command with a quoted, expanded argument and check the child receives one
argument and returns the expected status. Then enter a pager, leave it, and
verify a fresh command executes once without replaying pager input.

The opt-in image build uses `GULTALL_M31A_RUST_EVALUATOR=1`. The bridge enters
Rust from the editor, shares the C grammar, scope, built-ins and PATH lookup,
and invokes Rust for external launch and completion status. C-owned counted
arguments and environment entries live through the synchronous spawn call.
Both shell entry points run this same build. The M31b port replaces the shared
C shell layers after the parity checks.

Compare the current C results against the Rust shell on
the same guest fixtures before switching either normal entry point. Cover
quote and variable expansion, per-command assignments, env export, PATH
precedence and exit statuses, CR/Enter, history and cursor editing, CWD and
prompt layers, retained console ownership, nested foreground commands, pager
return, recovery without HOME, and exceptional exits. Exercise allocation and
input-loss paths independently. M31b's directory stack and aliases belong in
the selected shell process with either implementation. External management
utilities use the ordinary VFS executable path and remain subject to the
separate M31b toolkit evaluation.

## Migration sequence

- **M31b** delivers the Rust shell, command and pathname Tab completion, shell-local aliases and a directory stack with fallible
  growth and failure-atomic directory changes. Keep current cd, help, exit,
  variables, power operations, and VFS/PATH lookup. Verify native Terminal
  and recovery-console behavior with the existing shell tests plus the
  navigation and search demonstration.
- **M31c** roots job authority in the session and tracks completion handles per
  job. Extend native foreground lending to represent the foreground job,
  including re-foregrounding a live background job. Define interruption delivery
  while a job is blocked and while completion or session teardown races it.
  Require status 130 and verify isolation of background jobs and other Terminal
  sessions. Plan for multiple process handles in the same job before M31d.
- **M31d** designs owned input/output bindings, pipe ends, failure cleanup and
  per-stage grants. Bind stderr independently so diagnostics remain visible when
  stdout feeds a file or pipe. Report the last stage's status independent of
  exit order, with status 130 for an interrupted foreground pipeline. Pipeline participants share the job's interruption scope.
  Verify EOF, blocked writers, early exit, partial launch, truncation and
  status in the guest. Resolve the three scheduled environment debt gates.
- **M31e** delivers both scripted command execution with short-circuiting and
  configured login startup for the Rust port. Support `shell SCRIPT [ARG ...]`,
  positional parameters, exact argument forwarding with `"$@"` and a status
  usable by the calling shell. Exercise a guest-created
  multiline script with all four success/failure operator cases and observable
  ordering. Treat init's normal system-session launch as the pre-M32 login
  boundary. Qualify a fresh session with a visible startup effect, and verify
  that opening another Terminal or entering recovery does not accidentally
  repeat login startup. Specify the authenticated handoff in M31e design.

M31h extends the native command language, and M31i extends interactive history
and editing. M31j uses practical scripts written and run on Gultall to assess
Dash as a separate noninteractive interpreter. Script execution and configured
login startup belong to the native Rust shell in M31e.
[Later shell milestones](../milestones/31/31h.md)

## Foreground input and presentation

The console keeps one ordered input stream across ordinary direct foreground
loans. Only the current lease can read or synchronize that stream. The
keyboard producer continues queueing reports during launch, execution and
return. The shell and any ordinary child may read the remaining input when
their lease becomes active. Programs need no annotation or declaration.
Records committed to a reader stay consumed, including when that reader
exits abnormally. A partially read report loses its unread suffix when the
reader successfully synchronizes or hands off the lease. Other complete
reports remain queued. The snapshot includes the full effect of the skipped
report and precedes the first complete unread report.

An interactive program may call `ISOLATE_INPUT` using its active console
input handle. The operation clears pending records for a clean start and
marks the lease to discard its remaining records on return, including on
fault or revocation. It applies only to the calling lease and is idempotent.
The program synchronizes after opting in and before taking its first
interactive input. The manual pager and interactive storage prompts use this
operation. A lender can query the policy through the loan controller. The
shell uses the result to decide whether to replay the suffix of the already
read Enter report. On ordinary return, the shell synchronizes with the FIFO
before acting on the suffix. When the stream is coherent, it finishes the
suffix using its saved report state and continues from the new FIFO snapshot.
If the loss generation advanced, it drops the suffix, reports discarded
input, and resets Caps Lock and Num Lock before showing the next prompt.
An isolated return drops the suffix and starts from a fresh baseline.

Each session routes its bounded seat FIFO under the seat core and FIFO locks.
Changing owners invalidates the outgoing read reservation. Read commit and
SYNC recheck route identity, the lease token and generation. The stream
records the held bit before each queued key transition so a successor can
synchronize at the first unread report, even if a previous process consumed
earlier reports. An empty queue or one containing only a partial report
also yields a live snapshot. Queue overflow and device inventory loss require
a live snapshot. SYNC version 2 also returns the FIFO's most recent loss
generation, which survives handoff and another reader's successful SYNC.
Closing, switching sessions and administrative recovery retain
their fresh-input boundaries.

After a child exits, the console orders presentation recovery after its
accepted output and before completion. On Terminal and the framebuffer the
reset cancels incomplete ANSI sequences, restores defaults and cursor
visibility, and preserves cells and cursor position. The shell then starts
its prompt on a clean line. Backend recovery failure follows existing
session failure handling.

## Qualification

Exercise immediate typing after `true` and typing during an ordinary
unmarked child that never reads, on both console modes. Verify exact-once
execution and normal and abnormal return with unfinished output. Exercise
an isolated pager, including unread keys after its quit key. A native hosted
probe covers a child that consumes one report, precise held-state
reconstruction for its successor, exclusive reads, FIFO reset ordering and
host-close cancellation. A shell report fixture exercises both dispositions
for the Enter report's already-read suffix. Verify the physical first-key
case on the designated ThinkPad.
[Native ABI](SYSCALLS.md#m31a-foreground-typeahead-and-isolation)
