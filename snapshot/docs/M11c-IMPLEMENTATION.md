# M11c: userspace keyboard line input and synchronization

M12a supersedes the bootstrap/startup integration below: userspace init selects
services from `/etc/init`, process entry uses the version-2 startup ABI, and the
reader selects the first discovered supported source when no explicit source is
requested. See [M12a contracts](M12a-IMPLEMENTATION.md). Reader-owned translation,
loss recovery and discard-through-Enter remain unchanged. Short completed lines
and diagnostics now use one bounded console transfer via allocation-free buffering;
long lines retain chunked output without a length cap. The console syscall and
both native wrapper contracts are unchanged.

Implementation branch: `milestone_11c_dev`, based on accepted M11b
`ed17e02c168d22626f9afe6c4aacfb15bd3fd7c8`. The founder authorized the consumer
proposal with the 2026-11-13 amendments: omit A/B/C from normal boot and report
keyboard discovery count, selection and absence. This is implementation
information, not independent acceptance. Executed validation belongs in the
milestone handoff and evidence directory.

## Integration and source selection

`/bin/keyboard` is a freestanding C ELF, seeded into ordinary ramfs by the common
build inventory. The M10 VFS loader and unchanged 40-byte startup record carry the
bootstrap-selected source ID as the u64 workload argument. Bootstrap selects the
first successfully activated, connected source (zero for absence). This is an
explicit temporary direct-source policy before M12d seats and M12a init/spawn.

The program enumerates `/devices`, queries INPUT_INFO/CAPS on device opens and
retains only its selected source. It counts supported, connected, openable
keyboards, prints that count, prints the selected pathname and stable source ID,
and reports an error if none exist or the selected source is absent. Names are
boot-local discovery names, not identity. It never silently switches source.
Enumeration/name storage grows fallibly on ERANGE without a name or device-count
ceiling; discovery failure is diagnosed separately from successful empty discovery.
Candidate handles, enumeration backing and directory handle are cleaned up.

Normal boot omits A/B/C. The finite C/Rust filesystem and IPC/shared-synchronization
workloads remain; they complete independently while keyboard reads block. A/B/C
remain built and run in inherited opt-in qualification, preserving regression
coverage without continuously obscuring normal keyboard output.

## Consumer contract

One process continuation exclusively owns its open, held-key bitmap, lock toggles,
report accumulator and line storage. Independent readers open separate queues;
no seat aggregation or global input lock is added. All device operations use the
existing READ|METADATA file handle and ordinary file/ioctl wrappers.

Initial INPUT_SYNC installs only successful observed state. Snapshot-held keys
are not replayed. EAGAIN ignores failed outputs and retries with PAUSE; the retry
is preemptible and no yield syscall exists. ENODEV or unexpected errors terminate
with diagnostics and cleanup. Silent virtio transport loss can leave observed
state stale: this consumer does not claim authoritative physical synchronization.

Single-record reads explicitly exercise split-report assembly. Report backing is
fallibly provisioned from the advertised source capacity with checked arithmetic.
A report has no editing or echo effects until SYN_REPORT arrives and validation
succeeds: source, sequence continuity, timestamp monotonicity, type/code/value,
flags and transition modifier coherence are checked. Complete reports update
reader-local held state in order. Unfinished reports and lines are discarded on
known loss, malformed framing or removal.

EOVERFLOW discards pending report/text and requires successful resynchronization.
An active allocation-failure discard obligation survives both loss and malformed-
report recovery, including repeated recovery. Only a subsequently observed Enter
ends it; an Enter lost before synchronization cannot satisfy that boundary.
The new snapshot installs held keys and resets Caps/Num off; diagnostics state
both the loss and toggle reset. This cannot recover missed lock-toggle history.
Device disappearance is terminal, wakes blocking reads and closes the reader;
there is no automatic source replacement or reconnect polling.

## US ASCII layout and line ownership

Letters use Shift XOR Caps; number-row and punctuation keys use US shifted
characters. Space, Enter/keypad Enter and Backspace are supported. Ctrl/Alt/Meta
combinations emit no text. Num enables keypad digits/decimal; keypad arithmetic
operators print independently of Num. Function/navigation/compose keys are ignored.
No cursor editor, escape sequences or generated repeat timer is implemented.

Caps and Num start off and toggle only on a fresh observed down. Snapshot-held
locks must be released before another down toggles them. Releases, duplicate
downs and explicit repeats never toggle locks. Printable/editing actions use
fresh downs or explicit repeats of held keys. Backspace removes one ASCII byte,
including safely doing nothing at empty. These policies live only in userspace.

Eagerly committed private page mappings fund line storage, initially 4096 bytes.
Geometric growth checks overflow, allocates replacement, copies the initialized
prefix and releases the exact old region. No fixed line-length ceiling exists.
Failure retains the old allocation, discards the partial line and suppresses text
through Enter while continuing key/modifier tracking. That Enter emits no
truncated line; subsequent input reuses backing and can retry growth. Initial
storage failure exits cleanly. Known loss still resynchronizes during discard.

Enter writes only completed lines plus newline, including empty lines, through
console_write. The caller loops over successful prefixes (at most 256 bytes per
call); output error/zero progress ends processing without duplicating accepted
bytes. Existing SMP console interleaving is preserved; a complete long line is
not promised to be atomic with other writers. Diagnostics can appear before
Enter, but typed line contents cannot. Normal exits close handles and release
all owned mappings; cancellation reclaims them through ordinary process retirement.

## ABI, debt and qualification boundaries

No syscall number, descriptor, rights, error or register/clobber contract changes.
Calls 0, 3, 4, 13, 27, 29, 32 and 37 were compared with SYSCALLS.md and both
native libraries: existing wrappers already express every operation used here.
Consequently no syscall-reference or C/Rust wrapper edit is needed. The new C
consumer is focused payload coverage of those unchanged interfaces. ELF command
metadata infrastructure is M14; this milestone adds no parallel schema.

DEVICE-001 and R11B-01 retain their accepted M11b resolutions. No wait-queue or
kernel input translation change is needed. ELF-001 remains due before M12a,
FS-001 before M13, FS-002 before M23, HANDLE-001 and ALLOC-002 before M17 or
recorded earlier workload triggers. No debt closure is claimed here.

`just qualify-m11c` runs opt-in one/four-CPU tests with two real virtio keyboards.
The test consumer is the same source with timing/allocation checkpoints enabled.
Hooks pause consumption, inject a task-specific allocator failure, observe real
committed sequence boundaries, and request production transport teardown. They
do not inject records or translated text. The host provides QMP input and captures
actual framebuffer pixels, decoding them against the existing console font.
Inherited qualification remains separate. Physical integration belongs to M15.
