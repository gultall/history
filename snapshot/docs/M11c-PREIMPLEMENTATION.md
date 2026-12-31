# M11c: consumer preimplementation review

Status: implementation authorized with founder amendments on 2026-11-13. The
founder directed normal boot to stop launching A/B/C and required the keyboard
program to report the discovered count, selected device and absence error. This
document is the
concrete review input for milestones/'s M11c architecture gate and
M11-DESIGN.md sections 5 and 7. It does not record milestone acceptance.

Branch: `milestone_11c_dev`. Accepted base:
`ed17e02c168d22626f9afe6c4aacfb15bd3fd7c8` (`milestone_11b`). Fetch and remote
master/peeled annotated-tag verification on 2026-11-12 matched this base.

## Source selection and integration

Build an ordinary independently linked `/bin/keyboard` ELF and seed it through
the existing executable inventory. Bootstrap launches it through the M10 VFS
loader, using the existing startup record's u64 workload argument as the selected
nonzero source ID. No syscall, startup-record layout, init or spawn API is added.
Normal bootstrap explicitly selects the first successfully registered keyboard's
source ID (zero for absence). Userspace reports the discovered keyboard count,
selected pathname/source ID and an explicit error when none are found. Normal
boot no longer launches A/B/C; qualification retains them as regression workloads.
Qualification launches separate readers for explicitly selected IDs.

Each consumer enumerates `/devices` once, opens candidate device nodes with
READ|METADATA, and checks INPUT_INFO and INPUT_CAPS. It retains only the matching
keyboard source, closing other candidates and the enumeration handle. Path
numbering is never treated as identity. Enumeration/name storage grows fallibly
on ERANGE; discovery is not a recurring polling loop. Concurrent disappearance
is handled as a missing/disconnected selection. Never silently select a different
source or reopen a failed source. The selected identity remains in readiness,
loss, allocation-failure and exit diagnostics.

## Synchronization and report consumption

One userspace continuation owns each open, report accumulator, held-key bitmap,
lock toggles and line buffer. It first performs INPUT_SYNC and installs state only
on success. A snapshot supplies observed held keys and the consumed sequence
boundary; held keys are not replayed as typing. EAGAIN retries ignore all failed
outputs and use a preemptible PAUSE retry (there is no yield syscall). ENODEV is terminal. Other unexpected syscall
errors produce a diagnostic and cleanup rather than guessed input state.

Read resident batches of complete 40-byte records through fs_read at offset zero.
Assemble records through SYN_REPORT before applying a report's typing actions.
Check source identity, flags, types/codes/values and consistent report sequence
and timestamp. Reads can split a report; a successful prefix is processed before
the next call. Report storage is fallible and sized from the source's advertised
funded capacity, with checked arithmetic, rather than an unrelated fixed limit.
Invalid framing or an impossible sequence discontinuity discards pending text
and requires synchronization with a diagnostic. Do not echo an unterminated
report. Kernel paths continue to carry raw events only.

On EOVERFLOW discard the unfinished report and partial line, diagnose known loss,
and synchronize again. After success install the new held-key bitmap and reset
Caps/Num Lock off, explicitly reporting that reset. Do not accept characters
between the error and a successful synchronization. Source removal/failure
discards pending text, closes the open and exits; a removed source is not replaced.

These operations recover guest subscription continuity and kernel-observed
state. Under the founder-approved M11b amendment, silent virtio transport loss can
leave this state stale; neither a snapshot nor a reset diagnostic certifies the
physical keyboard state or reconstructs missed lock transitions.

## Layout, editing and framebuffer output

Use a documented US ASCII layout: letters, number row and shifted punctuation,
space, Enter, keypad Enter, and Backspace. Shift XOR Caps selects letter case;
Shift selects punctuation. Left/right Shift are source-local and initialized
from the snapshot. Ctrl/Alt/Meta combinations produce no text initially. Ignore
unsupported function/navigation keys. Num Lock enables keypad digits/decimal;
keypad arithmetic operators remain printable. No terminal escape sequences,
cursor editing, compose processing or cross-source modifier aggregation is added.

Caps and Num start off at first synchronization and after loss. Toggle only on
an observed up-to-down transition. Releases, repeats and duplicate downs never
toggle. A lock held at synchronization must be released before another press
can toggle it. Printable/editing actions occur on a fresh down or an explicit
repeat for a held key; duplicate downs are ignored. No consumer-generated repeat
timer is introduced. Backspace removes one stored ASCII byte, safely at empty.

Enter writes the completed line and newline through ordinary console_write,
including empty lines. No typed line bytes appear before Enter. Diagnostics may
appear independently. Loop over the syscall's bounded successful prefixes;
zero progress or an error terminates with cleanup, without retrying bytes already
accepted. No new console lock or output-atomicity promise is added: existing
workloads may interleave console writes. Qualification must inspect actual
framebuffer captures, including a capture before Enter, and account for that
existing concurrency contract.

## Allocation and cleanup

Use privately owned eagerly committed page-backed line storage through existing
allocate/release calls. Grow geometrically with checked length/page arithmetic;
allocate replacement, copy the initialized prefix, then release old storage.
No arbitrary line-length ceiling is introduced. On growth failure preserve
ownership of the old allocation, discard the partial line, diagnose failure,
and suppress text until the next Enter. Continue tracking keys/toggles during
that discard interval. Enter ends the interval without echoing a truncated line;
the following line can reuse retained backing and retry growth. Overflow while
discarding still requires synchronization and lock reset.

Failure to allocate initial discovery/report/line state closes all acquired
handles and releases private allocations before exit. Normal error/removal exits
do the same. Process cancellation relies on the existing process reaper to
reclaim mappings and handles; it needs no userspace destructor execution.
No shared mutable consumer state or new kernel synchronization mechanism is
needed. Separate readers use independent opens and cannot consume one another's
events or modify one another's toggles/line storage.

## Implementation and qualification plan after approval

1. Add the userspace consumer and focused layout/report/line-state tests. Exercise
   held locks, explicit repeats, duplicate downs, split reports, empty Backspace,
   checked growth, failure/discard recovery and loss reset.
2. Integrate inventory and bootstrap selection; build and run normal Gultall with
   real virtio input before adding focused qualification controls.
3. Extend the existing real-keyboard QEMU harness to run consumer processes on
   one/four CPUs. Host QMP supplies key transitions only. Guest hooks may pause a
   consumer, inject allocation failure and invoke production disconnection, but
   must not inject guest records, translated text or synthetic console results.
4. Demonstrate held Shift/lock keys before open, independent keyboards/readers,
   separate toggle histories, Shift/Caps/Num/Backspace, empty lines, growth past
   initial backing, failed growth and later recovery. Cause actual subscription
   overflow including missed complete lock pairs and locks held across resync;
   check diagnostic and subsequent interpretation. Verify source failure wakes
   the reader, releases its resources and preserves another reader/workloads.
5. Capture and inspect framebuffer output before/after newline and after loss,
   growth and failure. Run affected VFS/device/input and inherited normal
   VM/IPC/synchronization regressions, rustfmt, configured Clippy and full build.
   Record exact results and artifacts; physical integration remains at M15.

No production ABI change is proposed. During implementation verify the living
SYSCALLS.md reference and both C/Rust libraries against calls 0, 3, 4, filesystem
operations and ioctl; document why unchanged contracts need no wrapper edits.
Command metadata infrastructure begins at M14.

## Debt and present validation status

M11b independent review resolved DEVICE-001 and R11B-01. Preserve separate
protocol/internal-lock wait memberships and existing FIFO behavior. ELF-001
remains due before M12a, FS-001 before M13, FS-002 before M23, HANDLE-001 and
ALLOC-002 before M17 or their earlier measured workload triggers. Source
inspection found no new M11c prerequisite requiring those debt items to be
closed now; runtime triggers must be reconsidered during implementation. No
debt closure or new deferral is claimed.

The original ae3f1ca checkpoint changed documentation only. Git/base verification and source,
contract, debt and prior-review inspection were performed. No OS build, tests,
Clippy run, QEMU demonstration or physical validation is claimed. Every M11c
runtime acceptance criterion remains unverified. That original checkpoint awaited approval; the founder amendments above now
authorize implementation of the revised design. Subsequent implementation and
validation are recorded separately.
