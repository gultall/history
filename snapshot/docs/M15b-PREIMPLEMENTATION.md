# M15b–M15d approved focused designs: command documentation

Status: **M15b and M15c released for implementation by the founder on 2026-11-16;
M15d released for implementation by the founder on 2026-11-16**. The founder instructed:
“Mark M15b,c and d approved for implementation. Do not begin implementing yet.”
The designs below, including the reviewed identity, allocation-failure and checked
restoration contracts, are approved. The later M15b and M15c releases are recorded below; M15d was subsequently released as recorded below. This is design approval,
not independent milestone acceptance. M15e's detailed architecture is not approved.

**Qualification decision:** The founder permits independent acceptance of M15b
and M15c on QEMU only. Physical execution of those milestones is not a prerequisite
to acceptance and must not be claimed without evidence. M15d and M15e require
QEMU qualification and explicit ThinkPad approval based on physical validation.
M15d's physical run must exercise the integrated M15b/M15c documentation/rendering
path as part of paging; earlier QEMU results do not establish hardware qualification.

Initial preimplementation assignment: M15b, Command definitions and plain manuals. Local branch:
`milestone_15b_dev`. Accepted base:
`d20d19a25fa44dcb9ba0da5eacfa18fbb10b4034` (`milestone_15a`). Fetch and direct
remote inspection verified master and the peeled remote annotated tag at that
commit; tag object `74fcf5c71e1e52f0cd0932048f0ead70d349ac59`.
The initial working tree was clean. At that capture no implementation, version
advancement, milestone tag, integration or publication had occurred. Current
implementation and validation are recorded in [M15b implementation](M15b-IMPLEMENTATION.md)
and the milestone handoff.

## M15d implementation release

After accepted milestone_15c, the founder replied “authorized” to the explicit
M15d hold clarification in the 2026-11-16 implementation session. This releases
M15d implementation only; physical validation/approval and independent acceptance
remain required. M15e still requires architecture approval.

## M15c implementation release

After accepted milestone_15b, the founder explicitly responded “approved to
implement” to the M15c hold clarification in the 2026-11-16 implementation
session. This released M15c only; at that time M15d remained on hold. The later M15d
release above supersedes that hold. M15e still needs its own architecture approval. Independent M15c acceptance remains required.

## M15b implementation release and parser exception

The founder lifted the M15b implementation hold in the implementation session
on 2026-11-16. This releases M15b only, without accepting or publishing it.
The founder also directed that commands whose syntax cannot be expressed by the
approved grammar may retain their parser and use documentation-only metadata,
with constraints described in English prose. Do not add ad-hoc grammar complexity
for such commands. In particular, echo recognizes only its first argument as -n,
which the approved modes cannot express; its definition is documentation-only.
The generated parser policy object uses the field `policy`, alongside the
`parser` selector (`generated` or `documentation-only`). This names the policy
object already specified below; it adds no grammar mode.

## Approved subdivision and designs; implementation hold

The founder directed splitting the original combined M15b into independently
accepted M15b (command definitions and plain manuals), M15c (rich manual rendering)
and M15d (interactive manual paging), with proper console/input handling moved
to M15e. The subsequent express approval above approves the M15b–M15d designs
while withholding permission to begin implementation. Feedback alone remains
insufficient to approve future changes.
The existing filename is retained so earlier review links remain valid; sections
below explicitly identify their implementation stage.

| Stage | Scope of this proposal | Excluded until later stages |
| --- | --- | --- |
| M15b | Command/bundle schema, parser generation, ELF embedding/inspection, identity/lookup/fallback, native utility migration and plain guest man | Rich layout/ANSI rendering, geometry extensions, paging and foreground input grants |
| M15c | Semantic Markdown validation, layout/tables/styles, rich and semantic plain output, geometry and checked restoration | Paging and foreground input grants |
| M15d | Pager navigation, temporary explicit foreground input grants, shell handoff and recovery | General console ownership/input isolation, delivered at M15e |

M15b's initial man requires `--plain`; reject rich/pager requests as unsupported
without terminal mutation. Its plain output emits generated sections and sanitized
attached Markdown source, preserving readable content without interpreting markup
or emitting controls. Source markup may therefore remain visible; document this
stage's limit. At M15c the shared semantic parser removes supported markup from
plain output and enables nonpaged rich output. At M15d rich output can page when
input and geometry are available; plain mode remains noninteractive throughout.
M15b validates bundle structure and safe text handling; full supported-Markdown
syntax diagnostics and semantic validation are M15c work.

## Existing contracts and approved boundary

Authorities: VISION.md; milestones/ M15b and its M15a/M14 prerequisites;
git_for_gultall.md; ARCHITECTURE.md's M15b manual-format decisions;
M15a-IMPLEMENTATION.md; SYSCALLS.md calls 0, 27–38, 42 and 44; the accepted
M15a independent review; and the debt register.

The current native utilities are separate C ELF files built by tools/gultall.py,
with shared helpers in payloads/commands/common.h. Their argument policies are
handwritten, including deliberate exceptions such as echo treating `--` as text.
payloads/link.ld supplies three PT_LOAD segments. The kernel ELF loader does not
need command documentation to execute a program and must remain independent of
it. Shell executable search lives in payloads/shell/execute.c. Terminal ANSI
state is global and persists after process exit. Call 44 currently only clears;
there is no terminal-size query. The shell receives one seat subscription with
CONSUME|OUTPUT (20) and passes no grants to commands. Independent seat subscriptions
already exist; no terminal input protocol, PTY or new kernel input object is needed.

Approved placement: Python build tooling validates JSONC, incorporates Markdown,
and emits ordinary JSON and native C parser descriptions. A shared freestanding
userspace library implements argument parsing, JSON/ELF inspection, semantic
manual parsing/layout and terminal rendering. `man` is an ordinary VFS executable.
M15b needs no new kernel interface. M15c adds terminal geometry queries;
M15d input delegation uses existing seat and spawn operations. No command
metadata becomes executable kernel policy. Reuse the same parsed manual semantics in the later graphical
viewer; do not embed terminal escape bytes in documentation.

## M15b: Command-definition and bundle contract, version 1

Source definitions are UTF-8 JSONC: ordinary JSON plus line/block comments outside
strings; trailing commas are rejected. Duplicate keys, unknown fields, invalid
UTF-8 and embedded NUL are errors. Embedded and external bundles are strict
ordinary JSON, not JSONC. Root fields are `version:1`, `default` (command ID),
and nonempty `commands` (array). Command IDs and aliases match
`[A-Za-z0-9][A-Za-z0-9_.+-]*`; identities and aliases are unique across the bundle.

Each command entry has `id`, `summary`, `kind`, `aliases`, `parser`,
`arguments`, `options`, `constraints`, `subcommands`, and `prose`. Optional arrays
default to empty in sources and are emitted explicitly. `kind` is `program`,
`dispatcher` or `applet`; `parser` is `generated` or `documentation-only`.
The ID is the canonical invocation identity used in generated usage; aliases
declare other invocation identities for that same entry. There is no independent
`name` field with competing selection semantics. Matching is exact and
case-sensitive, with no extension stripping or normalization. An alias cannot
equal any other alias or ID, including its own entry's ID.

The default refers to an ID, never an alias. A standalone program has exactly one
`program` entry, which is its default. A multi-tool has exactly one `dispatcher`
entry, which is its default, and one or more `applet` entries for its enabled
applets. Other kind combinations are invalid. Default identifies the bundle's
primary interface; it is not a fallback for an unmatched requested identity.
Subcommands are nested command interfaces, not bundle entries or applets.
They use local names and the same argument/option/constraint/prose fields.

Arguments contain `id`, `metavar`, `summary`, `type`, `min`, `max`, and optionally
`default`. `type` is `string` or `u64`; `max:null` means unbounded repetition.
Only the final positional may repeat or be optional; a positional default is
allowed only for a single optional value. Numeric values are checked decimal
u64; bounds and defaults must agree. Names and metavariables are documentation,
never code fragments interpolated without escaping.

Options contain stable local `id`, optional one-character `short`, optional
`long`, `summary`, `type` (`flag`, `string`, `u64`), optional `metavar`, `default`,
and `repeatable` (default false). At least one spelling is required, spellings
are unique per interface, and a flag default is boolean. Value-option defaults
have the declared type. Requiredness is represented by constraints or positional
cardinality, not inferred from a default. Generated results expose an explicit
occurrence count separately from effective/default values.

Constraints are objects of either `exclusive:[id,...]` (at most one explicitly
present) or `requires:{option:id,all:[id,...]}`. All references are local option
IDs. Reject duplicate/self references, groups shorter than two, unknown IDs and
statically impossible dependency/conflict combinations. Repetition counts as
presence, even if the value equals its default. Defaults neither trigger conflicts
nor satisfy dependencies. Evaluate constraints after scanning, before command
side effects; diagnostics identify the option spellings and missing/conflicting
requirements. Generate the options and constraint prose from these same objects.

Parser policy is an explicit per-interface object: `option_mode` is `leading`,
`intermixed` or `literal`; `double_dash` is `terminator` or `operand`;
`unknown_option` is `error` or `operand`; `short_clusters` is boolean.
Value options accept a following token, long `--name=value`, and attached short
values only when clusters are enabled. A lone `-` is always an operand. Duplicate
nonrepeatable options are errors. Subcommands select a named child at the first
eligible positional and then use that child's scope; there is no implicit option
inheritance. No implicit `--help` is added to existing programs. Source definitions
must reproduce current command behavior, including echo's special handling and
head/tail's leading `-n` policy; the generator needs explicit grammar fixtures for
those cases before migrating them. A policy mismatch is a design issue to resolve,
not permission to silently change a command.

`prose` is an ordered array of `{heading,path}` in sources, becoming
`{heading,markdown}` in bundles. Paths resolve relative to the JSONC file, must
remain inside the source tree after canonicalization, and are tracked build
dependencies. Missing/unreadable files and invalid schema fail the build with
definition path, field/source location and cause. M15c additionally rejects
invalid supported markup with equivalent diagnostics. Generated section
order is NAME, SYNOPSIS, DESCRIPTION (summary), ARGUMENTS, OPTIONS, CONSTRAINTS,
SUBCOMMANDS, then the attached prose sections in order. Empty generated sections
are omitted. Prose cannot replace generated usage or options. Native utilities
use generated parsing; documentation-only integration embeds the same schema and
manual without replacing an upstream dispatcher/parser. Attribution and licensing
belong in included prose and remain part of the bundle.

Emit deterministic UTF-8 JSON without BOM or terminating NUL. Object order is
stable; arrays retain source order. Runtime validation uses the same constraints
as generation, with shared valid/invalid fixtures to prevent drift. JSON syntax
nesting is limited to 64 as a version-1 format limit, checked before descent;
command hierarchy is limited to 16 levels. These are explicit parser stack/work
bounds, not command/option/file population limits. Other populations and text
lengths are limited by checked arithmetic and available memory, not fixed arrays.

## M15b: ELF storage, inspection and lookup

Use exactly one `.gultall.command` SHT_PROGBITS section with flags 0 and byte
alignment 1, containing the complete bundle. It is not SHF_ALLOC and is excluded
from PT_LOAD: documentation is readable from the file without consuming every
program's mapped memory. The linker script explicitly retains it with KEEP and
`:NONE`; generation/link checks verify these properties. Stripping rules must
preserve this named section. No section means noncompliant, not unexecutable.

`man` inspects ELF64 little-endian x86-64 ET_EXEC files through ordinary file
reads, never spawn. Validate ELF header/table sizes, checked offsets/extents,
section name termination, SHT_STRTAB, unique metadata section, flags/type and
bundle schema. Support the standard extended section count/string-table-index
encoding through section zero. Reject a metadata section intersecting the section
table or name table. Read into private fallible storage, treating every byte as
untrusted; concurrent file modification can produce a validation error and does
not confer a coherent filesystem snapshot guarantee. Parse only the owned bytes,
retain no borrowed kernel memory, and close every handle on every outcome.
There is no executable-size or section-count ceiling. Sequential table traversal
and cached reads avoid repeated scans from file offset zero (ELF-001 precedent).

Invocation: `man [--plain] [--applet NAME] [--] COMMAND`.
Define the requested executable identity E as COMMAND for a bare name, or its
final pathname component for an explicit path. The selected executable's pathname
locates bytes; it does not establish that those bytes document E. Neither a PATH
directory prefix nor a bundle default changes E. Validate E against the ID grammar
before bundle selection or external path construction. A trailing slash supplies
no executable basename and is an error.

Use exactly the same identity-selection algorithm for embedded and external
bundles:

1. Match E to exactly one command ID or declared alias. No match is an identity
   mismatch, even when the bundle is structurally valid and has a valid default.
2. Without `--applet`, show that matched entry. It may be the standalone program,
   the dispatcher, or an installed applet invocation. The default is never
   substituted for E.
3. With `--applet A`, require E to match the dispatcher entry, then match A to an
   `applet` ID or alias in that same bundle. An unknown A, a match to a program or
   dispatcher, or E matching an applet instead of the dispatcher is an error.
   This is an explicit dispatcher-to-applet selection, not an exception allowing
   an unrelated executable identity to use the default.

Nested subcommands appear within their parent's manual; they are not applet
selectors. Plain output does not page, does not read input, and emits no terminal
control sequences. Renamed executable distributions must explicitly add the new
basename as an alias or change the canonical ID when generating their metadata.

COMMAND containing `/` names an explicit path. Other names use the caller's
environment PATH, with unset PATH supplying no candidates and empty components
meaning cwd. Extract a common userspace candidate iterator for shell and man;
keep shell spawning, statuses and definitive immutable executable snapshot
unchanged. For man, choose the first regular readable executable candidate with
valid ELF identity; a valid ELF lacking documentation is still the selected
executable. Skip missing/non-directory candidates and remember access failures;
ENOMEM is immediately fatal. Diagnose malformed selected metadata or an identity
mismatch without silently choosing another program of the same name.

If the selected executable lacks the section, or a bare command has no installed
candidate, try `/usr/man/<E>/manual.json`. E is the requested executable identity
defined above, never the default ID, selected canonical ID, or `--applet` value.
An alias request uses its own fallback directory; there is no second lookup under
its canonical ID. A present but malformed or identity-mismatched embedded bundle
is an error, not fallback. External bundles must pass the exact same selection
algorithm, including the dispatcher identity check before applet selection; their
directory location does not establish an identity match. An external-only
manual is allowed for an uninstalled command and is labelled as external.
No external bundle overrides valid embedded metadata. Native manuals need no
runtime source files or `/usr/man` installation.

Identity examples (each rule applies equally to embedded and external bundles):

| Request | Bundle identities | Result |
| --- | --- | --- |
| `man foo` or `man /bin/foo` | program/default `bar`, no `foo` alias | Identity mismatch; never show bar implicitly |
| `man foo` | program/default `bar`, alias `foo` | Show bar's interface, identifying foo as its alias |
| `man tools` | dispatcher/default `tools`, applets `ls`, `cat` | Show tools dispatcher |
| `man ls` | dispatcher/default `tools`, applet `ls` | Show ls applet, if this bundle belongs to the selected ls executable or its allowed fallback |
| `man --applet cat tools` | dispatcher `tools`, applet `cat` | Show cat applet |
| `man --applet cat foo` | dispatcher/default `tools`, applet `cat`, no `foo` alias on dispatcher | Identity mismatch; existence of cat does not document foo |
| `man --applet cat ls` | dispatcher `tools`, applets `ls`, `cat` | Reject: explicit applet selection requires the dispatcher invocation |

Show canonical identity, requested alias when applicable, and dispatcher context
for applets in the rendered header so an intentional alias is visible to readers.
Generation verifies that each native packaged executable basename matches its
program/dispatcher/applet entry or declared alias; runtime repeats identity
validation for arbitrary executables and external bundles.

## M15c: Markdown semantics and rendering

Version-1 blocks: ATX headings levels 1–6; paragraphs with soft newlines becoming
spaces; flat ordered/unordered lists; fenced code with triple backticks and an
optional literal language label; and pipe tables with a required delimiter row.
Blank lines delimit blocks. Table edge pipes are optional, escaped pipes are
literal, each row has the header's column count, and delimiter colons specify
left/right/center alignment. Lists contain inline content, not nested blocks.
Images, raw HTML, reference links and other Markdown extensions are not parsed;
their literal text remains readable. Unclosed supported constructs and malformed
attributes/tables are generation errors and runtime validation errors.

Inline constructs: `**bold**`, single-backtick code, `[label](target)` links,
and `[content]{.class fg=color bg=color}` spans. Backslash escapes punctuation;
code contents are literal. Inline nesting is limited to 16 levels; code is never
recursively parsed. Links render label plus a parenthesized destination when it
differs, with no OSC hyperlink controls. Supported semantic classes are `.tip`
(cyan), `.warning` (bold bright-yellow) and `.error` (bold bright-red).
One semantic class per span; explicit fg/bg override its colors, then enclosing
style supplies unspecified properties. Named colors and `default` are exactly
the accepted ANSI palette. Restore the enclosing style at span end. Unknown
classes/attributes preserve enclosed content without applying those properties;
malformed attribute syntax is rejected. Do not infer arbitrary HTML/CSS behavior.

All textual fields, paths, labels and prose are subject to output sanitization:
ESC, DEL and disallowed C0/C1 controls become visible escaped text, never output
controls, including inside code and diagnostic messages. Tabs expand to spaces;
newlines are layout boundaries. Preserve UTF-8 content in plain output. The M15a
terminal remains ASCII-only: rich output substitutes `?` per non-ASCII scalar and
measures the substituted cells; do not claim Unicode font support. Graphical
rendering can later use the original Unicode content.

Layout produces owned rows of text/style runs with checked fallible storage.
Wrap paragraphs/lists at word boundaries and split overlong words. Wrap code at
cell boundaries without deleting characters. For tables, first attempt natural
column widths, then wrap cells to fit minimum widths. If separators plus one cell
per column cannot fit, render rows as labelled vertical fields. Plain mode uses
80-column layout and textual headings/list/table structure, removing all styles
while preserving content. 80 is a formatting policy, not an input-size limit.
All rendering traversals must make progress on very narrow widths.

M15c deliberately permits retaining the full parsed manual and owned layout in
memory. Memory use grows with input and laid-out content; no promise of streaming
or a fixed memory budget is made. Every allocation and size calculation is
fallible/checked, including row indexes, style runs, table wrapping and output
scratch space. Construct the layout privately and publish it to the pager only
when complete. A failed allocation releases all partially constructed storage
and open handles, reports `man: insufficient memory` and returns status 1.
Do not silently truncate a manual or retry an allocation failure as plain output.

Complete layout and fund rendering/status scratch buffers before emitting any
rich-output control sequence, clearing the screen or hiding the cursor. A failure
during this preparation emits only a plain diagnostic: no terminal controls or
partial manual, and no pager state to restore. The diagnostic may advance the
cursor normally; style and cursor visibility must remain unchanged by man.
Use a static diagnostic and bounded direct writes with partial-write handling
so reporting an allocation failure does not require another allocation.

## Approved M15c geometry and M15d foreground input

### Scheduling feedback and temporary scope

The founder directed adding **M15e: Proper console and input handling** after
M15d and before M16, where pointer input joins keyboard input. milestones/ and
git_for_gultall.md record that sequence. M15e replaces call 44 with a proper kernel
console object and evaluates a userspace input manager that can route into or
alongside the compositor. This instruction establishes the milestone and its
goal. The later express approval at the top approves the M15b–M15d designs,
including their temporary mechanism, while keeping implementation on hold.
M15e still requires its own architecture approval.

The subscription mechanism below is approved temporary scaffolding for the current
single-console, synchronous foreground-command model. It does not establish
exclusive foreground ownership: independent subscriptions receive the same seat
events, and a surviving child retaining its subscription can continue reading
after its parent shell resumes. Closing the shell's temporary handle does not
revoke that access. Shell suspension and queue flushing are coordination policy,
not input isolation. The founder approved this bounded temporary mechanism for
M15d; M15e must replace it. The subsequent M15d release recorded above lifts its implementation hold.

M15e's required design should establish keyboard and
pointer routing together: session/seat/terminal ownership boundaries; foreground
transfer and restoration; revocation across retained/delegated handles and
in-flight operations; process/descendant exit and failure behavior; queue and
held-state boundaries; and the distinction between terminal foreground selection
and later graphical window focus. Replace the temporary M15d handoff through
production interfaces and demonstrate isolation and recovery. Design pointer
semantics there without claiming physical pointer delivery before M16's drivers.
Preserve the existing event model and explicit capability ownership.

M15e must explicitly reconcile the accepted M17 input-authority gate:
identify enforcement brought forward and leave M17's compositor/client integration
and replacement qualification intact. It must also preserve M18's window/focus
scope. The M17 protection goals remain in force. The new M16 predecessor and Git
naming are recorded in the milestone plan/workflow; exact contracts and any
amendment to M17's enforcement placement remain subject to explicit design
approval. M15e must replace this temporary handoff before its own acceptance.

### M15c: Geometry

Extend call 44 with operation 1 returning visible text columns and operation 2
returning usable text rows as positive signed scalars. RDI is the operation;
RSI/RDX remain ignored. Operation 0 is unchanged. Rows exclude any current
splash-reserved area. Geometry comes from Text's validated layout under the
existing framebuffer lock; no allocation, user pointer, new lock order or display
mutation occurs. Serial-only/no usable grid returns EOPNOTSUPP (-95), as does an
unknown operation. Physical modes do not resize at runtime today; query both
before layout. Update SYSCALLS.md and C/Rust wrappers and focused ABI payloads
in the implementation change. Do not hardcode framebuffer dimensions in man.

### M15d: Approved foreground handoff and pager

Keep the shell's existing slot-0 subscription/right mask 20. Add slot 1: default
seat control with SUBSCRIBE|DELEGATE (10), supplied explicitly by init. This grants
neither binding management nor additional output authority. Shell creates a fresh
subscription with CONSUME|DELEGATE (12) before each foreground external spawn,
passes it as child slot 0 with only CONSUME (4), then closes its private temporary
handle. Fund subscription and spawn before publication; failures close all private
resources and leave the shell usable. Child input and shell input have independent
queues; the shell blocks in process_wait while the child runs. No command-name
test or metadata-dependent capability grant is introduced. Programs ignoring
input can ignore the standard optional grant; man validates it before paging.
Document this foreground-program startup convention in both language libraries
and the init/shell contracts. Nested interactive shells and later background jobs
need explicit control delegation policy; M15d does not grant children SUBSCRIBE,
OUTPUT or DELEGATE by default.

The init JSONC grant name is `default-seat-control`, accepting only rights 10
in this milestone. Its source is init's existing default-seat control handle;
it does not create a new seat or subscription. Existing `default-seat` names and
right masks 4/20 keep their meanings. Update init's schema validation, fresh
subscription provisioning and grant ordering checks together; the new control
grant must never be mistaken for a subscription that init should replace.

On return from any spawned foreground command, shell commits seat SYNC and
discards its pending report/held-key translation state before printing the next
prompt. Keys typed while that child ran are discarded rather than replayed as
shell commands. This deliberately changes current buffered typeahead policy and
is included in the founder's design approval. Builtins retain their current input behavior. Refactor
the Enter path so no stale report suffix or pre-SYNC sequence state can overwrite
the new snapshot, and prompt emission follows successful resynchronization.
Preserve loss diagnostics and Caps/Num indicator consistency.

The pager consumes its standard grant through ordinary call-29 record reads and
seat SYNC, reusing report validation/overflow recovery from the existing consumer.
It never discovers raw devices, obtains manager rights or creates a second seat.
Enter only after successful layout, geometry and input initialization. Missing
input/unsupported geometry selects readable plain output without waiting.
For fewer than two usable rows, also select plain output.

Reserve the last screen row for status; render at most rows-1 content rows, using
absolute positioning/erase and M15a colors/bold. Space/Page Down advance one page,
Page Up returns one page, arrows move one row, q quits. Clamp at ends; ignore held
keys until release after initial SYNC to avoid the launching Enter acting as a
pager command. Overflow/membership changes trigger SYNC and report assembly
reset. Detachment/read/validation/allocation failure exits via one cleanup path.
The process owns layout buffers, report storage, handles and scroll position;
there is no shared userspace mutable pager state.

Painting an already prepared page and its status line performs no allocation.
Input resynchronization may still need fallible storage if seat membership grows;
failure after terminal entry follows the same cleanup path as other active-pager
errors. Record terminal entry before attempting its first control write, since
even a partial write can alter parser state. Terminal cleanup and its diagnostic
must use pre-funded/static storage and bounded direct writes, never the failed
allocator or a buffered output path that may allocate. Attempt CAN/reset/show
and leave a clean prompt line before reporting an active-pager allocation error
and returning status 1. Release owned resources regardless of cleanup-write
success; preserve the existing explicit limitation for failed output devices.
If restoration itself fails, the restoration-failure status below takes precedence
over status 1; retain both the original error and the restoration outcome.

### M15c–M15d: Checked presentation restoration

Before any rich output, send CAN, SGR reset and cursor-show to recover the shared
stream. Hide cursor only while painting. On completion/error attempt CAN/reset/
show, clear the pager status row when paging, and place the cursor on a clean
line, flushing before return. Nonpaged M15c rendering needs the same checked
style/visibility cleanup without pager screen management. Restoration means
documented default styling/visible cursor, not a saved
screen or prior arbitrary ANSI state: M15a has no alternate-screen/save-state
contract. Output failure still attempts a direct bounded cleanup write and returns
failure; it cannot guarantee visibility on a failed device. Concurrent unrelated
writers can disrupt the shared console; kernel diagnostics remain independent.
Forced termination retains M15a's existing limitation; no terminal revocation or
automatic kernel restoration is claimed.

**Presentation-state invariant:** Every man code path that changes terminal
presentation state must either restore the documented default state or explicitly
report that restoration failed. Successful process exit alone is not evidence
of successful restoration. This applies to initialization/recovery controls,
page and status painting, style transitions and all normal/error exits, including
partial output writes. Mark presentation dirty before the first attempted control
write and keep all exits routed through checked, allocation-free restoration.
An attempt to clean up is not itself a successful restoration.

Track operation result and restoration outcome separately (`not-needed`,
`restored`, `failed`). Mark restored only after the complete cleanup sequence has
been accepted through the ordinary output interface, retrying positive short
writes over the remaining suffix and treating zero/error as failure. Do not
ignore buffered flush failures or overwrite a failed cleanup result with the
original successful operation result. Call 0 acknowledges bytes accepted by at
least one sink; this is the current transport guarantee, not a display readback
or an acknowledgement from every mirrored sink. Qualification must inspect actual
terminal state in addition to process status; concurrent writers remain outside
man's restoration guarantee.

Man's documented exit statuses are 0 for successful operation with presentation
unchanged or restored, 1 for an operation failure with presentation unchanged or
restored, 2 for invalid invocation before presentation changes, and 3 when terminal
restoration failed, taking precedence over any earlier operation result. For
status 3, attempt a static plain diagnostic `man: terminal restoration failed`
using allocation-free direct writes and preserve any primary error diagnostic.
Do not retry cleanup indefinitely. If the output interface also rejects the
diagnostic, its visibility cannot be guaranteed; status 3 must still reach the
parent through process completion. Keep these meanings in man's command
definition/manual so callers do not equate successful manual rendering with
successful restoration.

Forced termination, faults or OOM that prevent userspace cleanup remain explicit
technical debt of the shared M15a terminal. Such abnormal completion is not a
restoration success and cannot satisfy the invariant through a nonexistent
cleanup/report path. Document this exception in the implementation handoff and
manual; do not declare it resolved by normal cleanup. M15e's console ownership,
owner-failure and revocation design must address recovery responsibility.

## Implementation increments and qualification

The original design approval held implementation pending explicit releases.
The subsequent M15b–M15d releases are recorded above. Each stage uses its own
local implementation branch, commits, demonstration and independent acceptance. M15b and
M15c may be accepted on QEMU only; M15d additionally requires ThinkPad physical
validation and approval. Do not implement or qualify all stages as one milestone.

- M15b increments: schema/build validator and prose dependencies; metadata
  embedding and C parser generation/runtime; ELF/bundle validation and shared
  executable lookup; plain man and native utility migration. Preserve utility
  grammar/status behavior and inspect actual section flags/absence from PT_LOAD.
- M15c increments: semantic Markdown validation and layout; geometry ABI with
  both wrappers/reference; rich renderer and checked, allocation-free restoration.
  Verify plain semantic output and fault injection before nonpaged guest demos.
- M15d increments: explicit input grants and shell handoff; pager navigation;
  input-loss/failure handling and final guest/hardware paging demonstrations.

Each stage advances config/version.jsonc to its own suffix and verifies its
packaged value and actual splash. M15e replaces the temporary M15d handoff;
its kernel console object and any userspace input manager require the separate
required architecture phase. No M15e implementation belongs to these stages.

The coverage below spans the three approved designs. Select tests for the assigned
stage and affected prior behavior; future-stage tests are not acceptance criteria
for M15b. Host/guest coverage of metadata/parser/identity/plain output belongs to
M15b, markup/layout/geometry/restoration to M15c, and paging/foreground handoff to
M15d. Preserve prior-stage regression coverage as each successor is implemented.

Focused host tests must exercise defaults versus explicit presence; conflicts,
dependencies, numeric bounds, repeated options, `--`, echo exceptions, subcommands
and applets; malformed JSON/ELF/offsets/UTF-8/markup; depth boundaries; missing
prose dependencies; unsafe control bytes; narrow/wide tables; nested style reset;
and fallible allocation cleanup. Run C parsing/layout with ASan/UBSan and injected
allocation failure. Sweep allocation failures through partial layouts, table/run
growth, output preparation and active-pager input resynchronization. Verify exact
resource cleanup, status 1 when restoration succeeds and an allocation-independent
diagnostic; before terminal entry assert no controls/partial manual were emitted, and after entry
assert allocation-free cleanup attempts reset/show even when the allocator stays
failed. Inject short writes, zero progress and output errors at each presentation
and cleanup boundary, including buffered flush and the first recovery control.
Verify operation and restoration outcomes separately, status 3 and the explicit
restoration diagnostic on cleanup failure, preservation of the primary error,
and termination with status 3 even if diagnostic output also fails. Check that
no presentation-changing early return bypasses checked cleanup. Check large
command/section/manual populations for growth
and traversal cost, without fixed ceilings. Compare migrated commands against
their accepted grammar/status/error fixtures, not just generated code.

Guest tests use real init/shell, guest manual inspection, guest layout/paging and
ordinary terminal writes. Host harnesses only type keys and inspect serial/pixels.
Cover man ls/cat/gultallsay, long-manual paging in both directions/q, plain mode,
PATH/cwd and explicit paths, dispatcher/applet fixtures, external fallback,
renamed executables with and without declared aliases, mismatched default IDs,
alias collisions, dispatcher identity checks and identical embedded/external
selection results (including no PATH or external fallback after a mismatch),
noncompliant/malformed executables that must never run, allocation failure,
missing input/geometry and return to shell with no replay of pager keystrokes.
Verify reset on success and errors, startup/version, existing shell editing,
environment, now, ansidemo, and both virtio/PS2 input on one/four CPUs.
Include a large-manual layout allocation failure and an active-pager allocation
failure through the production guest paths; inspect cursor visibility/default
style as applicable and execute a subsequent shell command to verify recovery.
Run configured formatting/lint and full-system build before implementation handoff;
select broader suites only where the syscall/input integration risk warrants.

M15b/M15c acceptance may use QEMU alone. At M15d, prepare identified USB images
and physically exercise built-in keyboard, integrated manuals/rendering/paging/
reset, startup/version and shell/environment/clock on the designated ThinkPad.
Obtain explicit ThinkPad approval based on actual physical results; QEMU alone
cannot qualify M15d or M15e. Physical behavior remains unverified until those
results are supplied and assessed; no hardware run is implied by design approval.

## Debt and decision gate

Open debt deadlines remain ALLOC-002/HANDLE-001 before M17, FS-002 before M23,
ENV-001/002/003 before M27, API-001 before M47b, with their existing earlier
pressure triggers. This proposal adds no long-lived IPC service and does not
itself demonstrate those triggers. Reassess memory/handle behavior during actual
tests; do not close or weaken records. ELF-001 is resolved, but its sequential
inspection principle applies. PAYLOAD-001's continuing reference/both-wrapper
obligation applies to the approved M15c call-44 extension. The accepted M15a persistent
terminal-state observation is addressed for ordinary normal/error paths by checked
cleanup and explicit restoration-failure reporting above. Forced termination
without cleanup remains unresolved and must stay visible through M15e's design;
this design approval does not claim that debt is closed.

## Approval and hold record

M15b, M15c and M15d are approved for implementation, with the explicit instruction
not to begin yet. Wait for a subsequent founder instruction to start; then implement
only the assigned milestone on its corresponding local branch from its accepted
predecessor. M15b and M15c may receive independent acceptance on QEMU only.
M15d and M15e require ThinkPad physical validation and approval in addition to
QEMU. M15e's detailed design remains pending its required architecture review.
No milestone is accepted, integrated, tagged or published by this design approval.
