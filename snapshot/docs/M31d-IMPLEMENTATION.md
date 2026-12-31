# M31d pipes and redirection

Both recovery and Terminal use the Rust shell. Unquoted `|` connects external
commands. `< FILE` opens a regular file as stdin. `> FILE` opens the destination
for writing and truncates it to zero before launching the stage, or creates it
if missing. Existing entries are opened through ordinary pathname resolution.
A create race retries the ordinary open. A dangling final symlink still fails
when the target is absent. Redirects take effect from left to right and the
last redirect for a direction supplies the binding, overriding that side of
an adjacent pipe. Earlier successful opens and truncations survive a later
stage launch or redirection error. Quoting, escaping, variable expansion,
command prefixes and per-stage aliases retain their existing meaning. A
redirect operand must expand to one nonempty path. Shell-local builtins keep
their interactive scope. Append mode and explicit numbered stream redirection
are outside this syntax.

Tab completion uses the stage containing the cursor. Leading assignments
apply to that stage's command search, and redirect operands use path
completion even when they precede the command.

`cat`, `head`, `wc` and nonrecursive `grep -F` accept stdin with no file
operands or with `-`. Their userspace console adapter retains the existing
physical key mapping and validates complete seat reports. It emits bytes
without line editing or echo, and Ctrl+D marks EOF. Other stdin bindings
provide bytes directly. The shared command runtime, generated parsing
diagnostics and usage/error helpers use stderr. The console write syscall
retains its calling convention and resolves stdout, so existing output
callers participate in redirection. Manual text, pager controls and terminal
restoration sequences use stdout. Manual output and pager failure messages
use stderr, including when stdout rejects the presentation.
[Native ABI](SYSCALLS.md#call-52-standard-stream-io)

## Jobs and ownership

A private invocation of the same shell executable is the M31c job leader.
The interactive shell passes expanded stage arguments, stage search paths,
temporary environment assignments and redirects as counted startup arguments.
The leader borrows foreground input, starts all stages through ordinary
native spawn, and holds no pipe end after its adjacent stages are launched.
Stage processes inherit cancellation membership by the existing runnable
publication transaction. The leader retains the input lease while any
stage is still running. This works whether the direct last stage completes
early or late, and keeps the kernel's existing leader-exit and session
teardown behavior. A background pipeline is one job, with the same inactive
console input rules as a single background command. A delegated console
lease becomes the child's stdin authority when it inherits console input.
Peer stages without a separate loan retain the supervisor's binding.
Foreground selection activates the new lease for reads and seat
synchronization. File and pipe bindings retain their own authority.

The supervisor owns a completion or launch status per stage and waits for
every launched stage before returning the last stage's status. A missing
command or failed redirection closes that stage's endpoints and supplies its
error status. Other stages still run. A supervisor allocation failure
unwinds its local handles and its exit triggers cancellation of any already
published stages through M31c job retirement. The console's Ctrl+C route
covers both the leader and its descendants and returns 130 to the interactive
shell.

Each pipe owns one page of ring data and two directional reference-counted
objects. Standard bindings retain their objects independently of source
handles. The per-pipe lock owns ring data, cursors, closure flags and wait
registrations. The reader acquires resident VM before the pipe lock and
validates the destination before consuming. The writer snapshots a bounded
prefix before waiting. Park registration rechecks the condition and
cancellation under the pipe lock. Neither VM nor the pipe lock stays held
while parked. Notifications claim and publish wakeups outside the ring
transfer and in short critical sections. File bindings retain the ordinary
file object and use a binding-local sleeping lock for a shared sequential
cursor. Neither path introduces a system-wide I/O lock or a fixed pipeline
stage count.

## Environment debt

C and Rust keep a separate ordered byte area and a sorted index of offsets.
Private geometric construction performs an amortized linear number of byte
copies and a single O(N log N) comparison sort, including duplicate
detection. Lookup is allocation-free O(log N) comparisons, with cost per
comparison proportional to the common name prefix. Whole-snapshot mutations
preserve borrowed C inputs, the old snapshot on failure, and enumeration
order. The kernel packs all bytes for one spawn into one segmented buffer.
Per-entry metadata stores an offset, length and name length. A page radix
index resolves offsets without a population walk. The temporary name index
and input descriptors are discarded before child construction, and startup
serialization reads directly from packed segments. Routine environment
calls and their startup layouts retain the documented ABI. Independent
review owns ENV-001, ENV-002 and ENV-003 closure.
