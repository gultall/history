# M26 shutdown and reboot

M32a supersedes the local request interface described here. The storage
and firmware transition remains in use. [Local power ABI](SYSCALLS.md#call-54-local-power-and-logout-m32a)

`shutdown` and `reboot` are shell builtins without operands. The graphical
Menu presents Shutdown and Restart below the application list. Pointer and
keyboard navigation share menu layout. The divider is decorative. The power
rows use the approved dark reference's red power and blue restart symbols.
A preflight error is printed by the shell or shown on the desktop Menu button.
The desktop logs the signed error for diagnosis.

## Authority and service ownership

Init creates a private, one-slot IPC endpoint. The slot bounds one pending
physical transition request. Its listener sleeps in the normal receive path.
Init retains RECEIVE and grants SEND to the foreground shell and desktop. The
desktop also delegates SEND to its Terminal, which supplies it to its shell.
The shell keeps the handle within its process. Ordinary programs launched by
the shell or desktop get their existing grants. The endpoint has no published
name. This is a development policy for the current single session. M32a defines
system permissions and account policy, applies that policy to authenticated
sessions and replaces the shell builtins with standalone commands. M40b
requalifies the graphical power controls under the session policy.
[System-permission gates](ARCHITECTURE.md#system-permissions-and-account-policy)

The little-endian message is an action word (1 shutdown, 2 reboot) with a
SEND | SHUTDOWN attachment to a fresh one-slot reply endpoint. The caller
retains RECEIVE. For a rejected request, init sends the signed preflight errno
and closes its handle. If the send fails before enqueue, init shuts down the
reply endpoint before closing its handle. Shutdown needs no staging allocation
and wakes the caller even if it was already waiting. An empty, shut-down
endpoint returns EPIPE (-32). The shell prints error -32, and the desktop shows
its power failure state and logs -32. In this case the preflight errno is
unavailable. The caller releases its reply handle and can submit another
request with a fresh endpoint. The listener serializes attempts, and the
syscall enforces init ownership independently of IPC grants.
[Native ABI](SYSCALLS.md#call-47-power_transition-m26)

In a pre-M32a checkout, build a separate test disk with
`GULTALL_INIT_TEST=power_reply_fault just build-system`, then use
`just qualify-m26 --reply-fault-only` against that disk. The fixture rejects
the first EIO reply send with a deliberately invalid buffer before enqueue.
The test checks EPIPE, continued native I/O, and a successful retry. Current
images deliver the result in the kernel and use the M32a flush fixtures.

## Native storage and service retirement

Before committing, init places its supervisor in a suspended state and asks
the kernel to check the firmware action, fund its drain continuation and
flush writable native volumes in root, data and manual mount order. The
flush acquires each checkpoint writer gate, finishes pending transactions
and commits captured shared mapped bytes before the device flush. A failed
preflight releases the gates and leaves the session usable. Forced preflight
can proceed past volume EIO, with possible data loss. A dirty mapped hole
can return ENOSPC (-28), and an update beyond the journal transaction
capacity can return E2BIG (-7), for either power policy. The transition
keeps the acquired gates after successful preflight. There is no dirty ramfs writeback, and
virtio-fs has no guest dirty cache. Acknowledged host writes retain the M25b
visibility guarantee. Host power-loss durability still requires host sync.

The kernel closes new process publication when preflight succeeds. An
intrusive registry pins processes through their existing member-task
ownership. The short registry lock covers publication and retirement, and
cancellation runs after releasing it. Each published process receives a
cancellation request. The kernel waits for quiescence and deferred retirement
using the existing scheduler and reapers. On ext4 volumes that flushed
successfully during preflight, a second mapped writeback pass captures
stores that raced the first snapshot. A failure at this stage is reported
on the emergency framebuffer and serial console. Ordinary power halts
and forced power proceeds to firmware. Kernel
workers stay available to complete device I/O and cleanup. The ext4 gate
defers any newly retired orphan cleanup. Its committed on-disk orphan entries
remain recoverable at next mount. Only the active transition retains the
checkpoint. Preflight failures preserve the running session.

Applications must save their own unsaved documents before requesting
shutdown. The milestone has no general cooperative service stop protocol.
The kernel uses the existing process cancellation and I/O settlement rules.

## Platform

QEMU q35 uses firmware-described ACPI S5 PM1 control and the FADT reset
register. Gultall obtains the S5 sleep type from AML during boot and accepts
supported System I/O register layouts. Platforms requiring runtime `_PTS`,
hardware-reduced sleep or a different register address space fail preflight.
The phase after commit has an emergency framebuffer and serial diagnostic
if firmware returns without performing the transition.

The ThinkPad capture advertises a 16-bit PM1a System I/O control register at
0x1804 and an 8-bit System I/O reset register at 0xcf9 with value 0x06.
Its S5 types are 7 and 7. Its `_PTS(5)` can reach Lenovo embedded-controller
fields, whose host handler is absent. Native S5 therefore reports unsupported
on that firmware. ThinkPad reboot remains unverified. QEMU qualification is
sufficient for M26 acceptance. Physical power-off and reboot on the ThinkPad
are required for M27 acceptance.
[Hardware planning record](THINKPAD-HARDWARE.md#m26-and-m43-power-transitions)

## Disk-backed launch latency

[FS-005](../qualification/debt/FS-005.md) blocks M26 acceptance. Native
multi-chunk ext4 reads use a fallible private buffer sized to one filesystem
block. Each window reads once through the retained file's normal backend
and reuses the bytes for successive 512-byte delivery units. A unit crossing
a filesystem block boundary is read on its own so a disk error within that
unit cannot expose a partial unit.

The ext4 checkpoint guard is held only during staging. Userspace destination
validation and copyout use the VM guard afterwards. The syscall returns the
same confirmed prefix if a later read, mapping validation, or cancellation
fails. Each staging window has its own checkpoint admission. A waiting writer
can proceed between windows, and no staged data is kept across syscalls.
The buffer allocation happens before any copyout and reports ENOMEM on
exhaustion. The existing read and write paths continue to serve ramfs,
virtio-fs and devices. The syscall descriptor, errors and C/Rust wrappers
retain their existing contract.
[Native read reference](SYSCALLS.md#filesystem-calls-2736-m9c)

`just qualify-m26 --launch-only --output build/m26-launch` measures time from
a real Menu click to each application's first window and usable content.
It checks QEMU's block request count against the original image's measurements.

## Window admission

The compositor previously reserved space for twelve connections and allowed
16 MiB across all client surfaces. Desktop Menu checked the connection cap
before spawning an app, so it could return `-12` while the system still had
available memory. Menu now uses ordinary process admission. The compositor funds
each connection and image through fallible allocations governed by available
memory. Per-surface validation, bounded IPC queues, and the 16 MiB limit for
one software scanout frame still apply.

The listener grows the scene tables and funds replacement renderer workspaces
under the scene mutex before publishing a new slot. Growth tries to double
capacity, then tries allocating just enough for the new slot if that fails.
An unsuccessful reservation leaves the existing indices and render workspace
usable. The renderer takes ownership of the replacement at its next scene
snapshot and releases the old workspace outside the scene mutex. Painting uses
the prefunded arrays and pins committed images only through composition.
An unsuccessful surface update leaves the latest committed image visible.

A connection slot is reusable once maintenance has joined the worker and
released its handles. Retired slots keep their indices for reuse while any
connection remains. When the last connection retires, the tables are released
and the renderer retires its workspace at the next snapshot. The task strip
shares the finite width of the display among managed windows independently of
whether the compositor can admit another connection.
