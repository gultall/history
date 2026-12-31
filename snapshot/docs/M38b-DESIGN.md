# Persistent application crash history

Init starts `/usr/libexec/crashd` on installed and live system boots with
`/data` mounted. The daemon runs independently of login and is supervised
through a process completion handle. Init checks that handle or retries
startup on a one-second deadline. The inline completion check leaves
init's shared wait-set allocation independent of daemon supervision. Recovery without a mounted data volume has
no crash writer. The kernel identifies crashd by its exact packaged ELF
snapshot, bootstrap parent, absence of login and credential grants, and the
dedicated grant-free startup request. Other launches of the same ELF lack
the crash control role. Init waits for the previous daemon's completion
before starting the next.

## Fault publication and delivery

The loader captures the resolved native path suffix and SHA-256 of the
immutable ELF snapshot actually mapped. A shebang identifies the ELF
interpreter. Changes to the original file or pathname after launch do not
change that identity. For staged main images the loader computes SHA-256 at admission.
For lazy main images the digest worker uses the immutable executable snapshot.
At a fatal PC the kernel tries the VM lock once to identify the executable
region of a library or interpreter. It retains the admitted bytes and slide
for hashing on that same worker. A busy VM lock or an unavailable secondary
digest leaves the main record intact. The worker releases the pins before
publishing the completed event. No address-space reference escapes.

The first terminal cause selected under the process terminal lock owns
publication. Exceptions including unhandled page faults, demand backing
exhaustion and invalid user returns can publish. Deliberate exit,
cancellation and handled demand faults keep their existing behavior. The
producer samples the shared monotonic clock at commitment, projects the
same sample onto the boot UTC anchor when present, and attempts the queue
lock once. The queue has space for 64 fixed-size, boot-resident values.
It drops the incoming event on contention, saturation, or failure to sample
the monotonic clock. The public count can be sampled without taking the
queue lock. Only the bounded digest work queue holds image pins. Process teardown, completion, and other applications
can proceed independently of delivery and persistent I/O.

The service polls at 250 ms while idle, copies the queue head and
acknowledges its exact ID after durable write. It retries a failed storage
attempt once per second while keeping the head queued. Queue state and the
boot ID survive daemon exits. On an uncertain write or daemon restart, the
daemon scans the durable ring. The last record's boot and event ID lets it
acknowledge a committed head without duplicating it. The fault path shares
no sleeping or storage lock with this work.

## Reading the history

Run `cat /data/log/crashes.jsonl` as Administrator. The daemon creates the
file on the first persisted event. The protected primary ext4 binding
allows Administrator reads. Other accounts cannot read it. Name protection
and write checks protect it from replacement or mutation through ordinary
filesystem calls. Call 58 gives crashd access only to fixed-size slots in
this file. The report contains executable paths and instruction addresses,
so it uses the restricted reader policy even when a fault came from an
ordinary account.

Each 2,048-byte slot is one UTF-8 JSON object followed by space padding
and a newline. The file contains up to 64 records (128 KiB). A write replaces
one aligned slot through the native ext4 journal. The writer retains the
latest records by sequence, with sequence 1 in slot 0 and wraps after slot 63.
After wrap, sort by the fixed-width hexadecimal `sequence` field for
chronological write order. An open file read can span multiple writer commits,
so concurrent readers should treat each aligned slot as one record and check
sequence order. A boot ID is the first sequence reserved on this
data volume for that boot. This identity is local to the history and remains
stable across daemon restarts. `event_id` identifies the kernel event within
the boot. The timestamps describe fault commitment even when persistence is
delayed. Monotonic timestamps from different boots have separate epochs.

| Field | Meaning |
| --- | --- |
| `version` | Record schema version, currently 1 |
| `sequence`, `boot_id`, `event_id` | 16-digit hexadecimal IDs as strings |
| `monotonic_ns` | Nanoseconds since the boot monotonic epoch |
| `utc_seconds` | Unix seconds in UTC, or null if the wall clock is unavailable |
| `pid`, `tid` | Boot-local process and faulting thread IDs |
| `reason` | `exception`, `demand-exhaustion`, or `invalid-return` |
| `vector`, `instruction` | x86 vector number and hexadecimal userspace instruction address |
| `image_path`, `path_truncated`, `path_encoding` | Up to 192 bytes from the end of the resolved path. If the suffix is valid UTF-8, decode it normally. Under `bytes`, recover each byte from the corresponding JSON string code point in U+0000–U+00FF. |
| `sha256` | 64 lowercase hexadecimal digits of the main ELF digest |
| `load_bias` | Main ELF relocation slide in hexadecimal, present since M47a |
| `module_bias`, `module_sha256` | Optional slide and digest of a faulting shared library or interpreter |
| `dropped`, `storage_failures` | Boot-local cumulative counters sampled by the daemon before attempting this write |

The public `/sys/crashes` version 1 report gives three numeric counts for
the current boot. `queued` includes a pending or in-flight head, `dropped`
counts events lost at publication, and `storage_failures` counts failed
daemon persistence attempts, including retries. A failed attempt can still
be recovered. Loss information is visible even if persistent storage is
unusable. The queue and live counters are boot-local. Persistent counters
reflect the latest successfully written samples. The ring evicts old
durable records as a matter of retention. A crash of the system itself
can discard notifications still held in RAM. A malformed or unsuitable
history file causes reported storage failures and remains available for
offline inspection. Recovery validates every occupied slot against the
version 1 writer's field order, types, widths, path encoding and framing
before trusting any recovered IDs. A rejected slot leaves the file
untouched and the head queued for retry. This format check detects malformed
records. Version 1 does not include a record checksum.

[Native ABI](SYSCALLS.md#call-58--crash-history-daemon-control-m38b)

## Personal reports and desktop notices (M47a follow-up)

After crashd acknowledges a saved event, the kernel retains a copy for
[call 58, operation 6](SYSCALLS.md#call-58--crash-history-daemon-control-m38b).
A separate lock protects the last 64 acknowledged signed-in events across
accounts. The kernel matches the active login and effective principal UUID
on every read. A slow reader can miss older events. Reading or dismissing
a notice never advances crashd’s queue or changes the protected history.
Signing in again starts a different login and hides earlier events.

The login action `/etc/login.d/crash-notice` runs `crash-report` as the
user. It polls at 250 ms while idle and presents one fault at a time.
An unavailable writer delays notices until persistence succeeds.
An elevated process with another principal does not send a notice to
the underlying account. Administrator retains access to the shared log.

The observer owns the window after the failed process exits. More details
and Fewer details request a client height on the existing window through
`WINDOW_PREFER_HEIGHT` (51). The compositor checks the connection and
window serial, fits the frame to the work area and leaves maximized
windows alone. The report scrolls when space is limited.

On first expansion the observer synchronously opens the recorded image
as the current user. The secondary module path is a bounded hint captured
alongside the admitted module identity. The same LLVM buffer supplies the
digest check and source lookup. A missing, truncated, replaced or stripped
image leaves the raw fault available. The command accepts an explicit path
to an identical binary if the original has moved.

### Faulting thread registers

Call 58 operation 7 extends the personal view. The kernel copies the
winning user trap's general registers, selectors, error code and flags
into the bounded queue. It samples flags before user-return validation
masks them. On page faults the address comes from the entry stub's CR2
snapshot. RIP is already in the event. This takes no additional locks
and needs no inspection of other threads. Neither the daemon's Peek nor
the shared disk log includes these potentially sensitive values.

The desktop uses the extended read and displays two columns in JetBrains
Mono NL. The ordinary UI face remains available if the shipped face fails
to load. Home, End, arrow and page keys scroll the report. The command
continues to use the original operation 6 layout for personal lookups.
