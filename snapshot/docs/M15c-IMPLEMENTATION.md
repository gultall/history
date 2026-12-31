# M15c: Rich manual rendering

M15c extends accepted M15b with semantic Markdown, nonpaged rich manuals and
semantic plain output. Implementation is local on `milestone_15c_dev`, based on
accepted M15b `b50fc090a928a57578d4cf67bb7cb0ab0f3c8680`. The founder explicitly
released the implementation hold in this session. Independent acceptance remains
required; M15d remains on hold and no paging or input delegation is included.

## Integration and authoring

From init's ordinary shell, `man ls`, `man cat` and `man gultallsay` inspect the
selected executable through the existing VFS/ELF path and emit width-aware ANSI
output. `man --plain COMMAND` uses the same semantic parser with 80-column plain
layout and preserved UTF-8. Neither mode spawns the documented program or reads
input. Embedded/external identity rules, PATH lookup, generated command parsing,
bundle version and ELF section placement remain M15b's contracts. Native manual
prose now uses headings, code, tips and a status table; generated usage, options,
argument and constraint information still comes from the command definition.

`payloads/lib/markdown.c` implements the approved version-1 grammar and layout.
The build validator compiles that exact parser with a small host allocation/I/O
adapter in a private temporary directory, then validates each prose dependency.
There is no second Python Markdown grammar, third-party dependency, runtime host
service or guest dependency on source paths. Diagnostics identify the definition,
prose field/path, source byte offset (paragraph errors identify the paragraph
start), and static cause. Existing JSON/schema diagnostics remain unchanged.
Runtime man validates all prose, including unselected applets, before output.

Supported blocks are ATX headings (1–6), paragraphs with soft newlines, flat
ordered/unordered lists, triple-backtick fenced code and pipe tables with a
required delimiter row. Inline constructs are bold, single-backtick code, links
and attributed spans. Backslash escapes punctuation; code is literal. Links show
a parenthesized destination when it differs from the label, without OSC output.
Table edge pipes are optional; escaped pipes and inline-code pipes are literal.
Unescaped pipes outside code introduce table syntax and require its delimiter.
Unsupported images, HTML and reference links remain literal text. Unknown classes
and attributes retain their content without applying unknown styles. Malformed
supported constructs, attributes, colors, table delimiters/row shapes and inline
nesting beyond 16 are rejected at generation and runtime.

Semantic classes are tip (cyan), warning (bold bright-yellow), error (bold
bright-red). One class is permitted per span. Explicit foreground/background
colors override class colors; unspecified properties inherit from the enclosing
style. ANSI names include all 16 colors and default. Nested spans restore the
actual enclosing style, not merely default. The bundle retains original Unicode
and Markdown for future graphical consumers; rich text uses one question mark
per non-ASCII scalar and measures that substitution because M15a is ASCII-only.
ESC, DEL and disallowed C0/C1 controls in prose, code and all structured fields
become visible escapes. Tabs expand to four spaces; newlines delimit layout.
Input-dependent diagnostics never echo unsafe bytes.

## Layout, lifetime and allocation

Parsing creates owned glyph/style cells in fallible buffers; block/table storage
and the final encoded rows grow with actual content. Word wrapping prefers word
boundaries and splits overlong words. Code wraps without deleting literal cells,
including spaces. Lists retain prefixes and indent continuation lines when the
width allows it. Tables first use natural widths, then shrink/wrap cells with
alignment; when separators and one cell per column cannot fit, rows become
labelled vertical fields. Even width one consumes input and makes progress.

Man owns decoded JSON, parsed nodes, candidate path and completed output. Nodes
borrow the owned JSON; glyph cells own their scalar bytes/styles. Temporary
paragraph/table/layout buffers release on every success/error path; no buffer or
handle is shared with another process. Public headers document borrowed lifetimes,
caller cleanup and synchronization. Individual renderers share no mutable state.
All storage uses existing checked `user_buffer` operations and fallible native
allocation. There is no manual/row/column/command population ceiling. The format's
16-level inline limit is distinct from resource populations. Whole-manual memory
use is intentional under the approved design; streaming is not promised.

The final ANSI rows are fully prepared before output. Rendering scratch is
stack-owned and bounded by the call-0 transfer limit, so no allocation remains
once presentation changes. Preparation failure discards partial output and emits
a static plain insufficient-memory diagnostic (generated entry preparation keeps
its existing allocation-failed diagnostic). There is no silent plain fallback.

## Geometry ABI and output restoration

Call 44 operation 1 returns positive text columns, operation 2 positive usable
rows excluding splash reservation, or -95 without a usable grid. Operation 0 is
unchanged. Man queries both before rich layout. The framebuffer reads Text's
validated layout under its existing lock: no mutation, allocation, user pointer,
new lock order or fixed framebuffer dimensions. Runtime mode resizing is absent.
The living syscall reference, C/Rust wrapper contracts and focused native probes
are updated together; all other syscall layouts, registers, clobbers, rights,
errors and safety requirements remain unchanged.

`manual_output.c` performs bounded direct synchronous writes, checking every
positive short transfer and rejecting zero, negative or oversized results. It
marks presentation dirty before the first attempted recovery sequence, sends
CAN/reset/show, hides the cursor while painting, then attempts CAN/reset/show
and a clean newline on every dirty path. There is no output buffer needing a
fallible late flush. Cleanup, resource release and static diagnostics allocate
nothing and do not retry failed devices indefinitely.

Operation success and restoration outcome (unchanged/restored/failed) are separate
values. Restoration succeeds only when the complete cleanup sequence is accepted.
Exit statuses are 0 operation success with unchanged/restored presentation,
1 operation failure with unchanged/restored presentation, 2 invalid invocation,
and 3 restoration failure taking precedence. Output errors preserve their primary
static diagnostic; restoration failure adds its own static diagnostic. Diagnostic
failure cannot replace status 3. Man's definition/prose document this contract.

These guarantees are the ordinary call-0 acceptance contract (at least one sink),
not display readback or acknowledgements from all mirrored sinks. Concurrent
writers can disrupt the shared stream. Defaults mean normal styling and visible
cursor, not a saved screen or arbitrary prior style. Forced termination, faults
and OOM preventing userspace cleanup remain the accepted persistent-global-ANSI
limitation for M15e; this milestone does not claim revocation or automatic kernel
restoration. Guest tests inspect pixels and the cursor as well as process status.

## Validation and debt

Reproduction:

```
python3 -m unittest discover -s tools -p 'test_markdown.py'
python3 -m unittest discover -s tools -p 'test_man.py'
python3 -m unittest discover -s tools -p 'test_command_metadata.py'
python3 tools/qualify_m15c.py --cpus 1
python3 tools/qualify_m15c.py --cpus 4 --ps2 --no-build
python3 tools/qualify_m15c.py --cpus 4 --normal
```

`--geometry-only --no-build` runs just the C/Rust probes in an already prepared
fixture image. `--restoration-only --no-build` checks default prompt and cursor
pixels immediately after injected rendering errors, before a recovery command.
Qualification uses real init/shell/guest inspection/layout/output;
the host types keys and observes serial and pixels. Test-only shims intercept
selected allocation/output failures but forward ordinary calls to the production
syscall. `/tests/man_alloc68 man` targets late rich-layout preparation after the
native manual's generated sections; early budgets cover partial construction.
Output fixtures fail recovery, rendering or cleanup once, or enforce short
writes. Normal images omit these fixtures. Qualification invalidates previous
success before building/booting so a failed rerun cannot reuse old evidence.

ASan/UBSan tests sweep allocation failures through large manuals, table/row/run
growth and output preparation, assert exact tracked allocation/handle recovery,
and forbid allocation after the first output write. LeakSanitizer's ptrace-based
exit scan is unavailable in the sandbox; explicit live counters supplement ASan
and UBSan. Fault sweeps cover short/zero/error writes at recovery, paint and
cleanup boundaries, diagnostic failure, primary-error preservation and status 3.
See the handoff and archived evidence for actual commands/results and limits.

Open ALLOC-002/HANDLE-001 (before M17), FS-002 (before M23), ENV-001/002/003
(before M27) and API-001 (before M47b) were inspected. This synchronous one-shot
manual introduces no long-lived IPC/client population, new directory scaling
workload or demonstrated pressure trigger. No gate was weakened or debt declared
closed. Resolved ELF-001's sequential inspection principle is preserved.
PAYLOAD-001's continuing reference/both-wrapper obligation is satisfied for the
call-44 extension. No additional blocking debt was identified. Physical ThinkPad
behavior is unverified and is not required for M15c's permitted QEMU acceptance;
M15d must qualify the integrated physical path under its existing criteria.

Actual implementation qualification passed: 46 core tests, 31 focused host tests,
configured formatting/lint, one/four-CPU guest suites (68 commands each), immediate
error-restoration pixel checks, and a normal four-CPU image (29 commands). See
[archived evidence](../qualification/evidence/m15c/README.md) and
[the handoff](../MILESTONE_HANDOFF.md) for hashes, results and unverified hardware.
