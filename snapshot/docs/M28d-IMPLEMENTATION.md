# M28d Rust init

The production system and the legacy ramfs build link the Rust supervisor
into `/bin/init`. The common ELF entry shim checks the startup header and
hands the kernel's startup record to Rust. The four bootstrap grants are,
in order, the system directory and session directory (LOOKUP|PUBLISH), the
input manager (MANAGE|DELEGATE|RAW), and the console control. The same kernel
loader and critical-process policy apply. The recovery argument remains
`--recovery`.

Init imports the kernel-provided environment. In normal boots it supplies
`PATH=/bin:/usr/local/bin` and `HOME=/home/root`. In recovery it supplies
`PATH=/bin` and the shipped image has no `HOME`. Each spawn snapshots the
environment and its arguments. Recovery reads only the shipped
`/etc/init/shell.jsonc` and starts the ordinary shell at `/`.

## Service definitions

M28e extends discovery to the machine directory in normal boots and adds
`enabled` to the effective schema. See the current
[configuration rules](fs_layout.md#configuration-and-service-definitions).

Init processes regular files with a nonempty basename and a `.jsonc` suffix
in unsigned byte order. Version 1 requires `version`, a nonempty executable
`path`, a full `args` array (including argv[0]), `wait`, and an ordered
`grants` array. Comments and trailing commas are accepted. Unknown or
duplicate fields, malformed Unicode, embedded NUL, unknown grant names,
and unauthorized rights invalidate a file.

- `wait` accepts `ignore`, `once`, `fatal`, `fatal_nonzero`, or `respawn`.
  The latter defaults to 1000 ms and accepts an explicit
  `restart_delay_ms` of at least 100 ms that fits in a nanosecond duration.
- `start` defaults to `immediate`. Use `after-startup` for services that
  launch after startup reporting completes. `startup: "completed"` is
  allowed for immediate `once` and `fatal_nonzero` services. It requires a
  normal zero exit before startup completes.
- `system` and `session` grants may request a subset of the corresponding
  directory's rights. `default-console` with rights 63 selects the native
  foreground console loan. The ordinary shell receives SEND on init's
  power endpoint. Other non-foreground services get the existing console
  output grant.
- `input_authority` is an optional subset of the bootstrap input-manager
  rights. The derived manager follows the configured startup grants. A
  diagnostic `default-seat` grant requires this field and rights
  4 or 20. Init gives each launch a fresh subscription and retains its
  local handle until the next launch. The consumer must synchronize its
  queue before receiving events.
- A `desktop: "compositor"` service uses `once`, `after-startup` and an
  empty grant list. The first such definition owns the desktop role.
  A `desktop: "client"` uses `respawn`, `after-startup` and exactly the
  session LOOKUP grant. Both roles omit `input_authority`. Init uses the
  existing compositor START handshake, gives it explicit display, seat,
  session, startup and power handles, and waits for its published binding.
  If a ready compositor exits, init revokes its input domain and retires
  its binding before one replacement. An unsuccessful launch or an exit
  without a remaining replacement returns routing to the text console.

The supervisor applies completions in file order before choosing another
launch. It prefers eligible first launches, then the earliest eligible due
restart, using file order for ties. Wait-any and the earliest deadline
wake the supervisor for another ordered pass. Configuration read, parse
and per-file storage failures are logged and skipped. Directory or job-list
failure is fatal, as are failed ordinary spawns and a supervisor with no
processes or deadlines left. The kernel's normal terminal handling applies
if the critical init process itself exits or faults.

## Ownership and syscall boundary

The main continuation owns the service table, completion handles, input
devices, seat, and desktop session. Fallible page-backed storage grows on
demand. File and parser state is dropped together when configuration fails.
The parser decodes strings inside the owned file buffer and records offsets.
After parsing, argument descriptors name bytes in that immutable mapping.
The ABI adapter keeps the job alive through synchronous spawn. Startup,
device and I/O descriptors use the Rust syscall library, and temporary
handles close through ownership.

A dedicated worker receives the existing action word and one reply
capability. Remount requests call the M28c transition directly. For shutdown
and reboot, a release/acquire flag and a semaphore pause supervision during
the kernel's flush and retirement sequence. A returnable error clears the
flag and wakes the supervisor. Failed reply delivery shuts down the reply
endpoint to wake the requester. The worker and supervisor own separate
diagnostic buffers. The power flag and resume semaphore are the
supervisor's synchronization with the worker.

The kernel, startup record, syscall reference, C/Rust syscall libraries and
service JSONC format use the existing M28c contracts. Qualification-only
build options still select the init fault hooks and the substitute
critical-process probes for exit, crash, last-thread exit, and OOM.

[Production qualification procedure](fs_layout.md#m28d-rust-init)
