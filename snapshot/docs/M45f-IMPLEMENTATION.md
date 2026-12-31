# M45f NVMe queues

The native NVMe driver funds I/O queue pairs before activation because the
shared DMA platform installs their mappings at PCI handoff. It targets one
pair per discovered CPU, limited by the BAR's doorbell aperture and a 1 MiB
per-controller budget for I/O rings and bounce pages. The driver reserves
two ring pages per pair and up to eight commands' worth of payload pages.
Each command slot has a controller-readable write buffer and a separate
controller-writable read buffer. The admin queue and its DMA pages are
reserved before the first I/O pair. Funding can stop at a smaller depth or
pair count once one usable pair exists. Unused pages from partial funding
or a smaller negotiated grant belong to the domain until retirement.

The Set Features Number of Queues completion supplies separate SQ and CQ
grants. The driver creates only the pairs it both funded and was granted.
Each I/O queue has one more ring entry than it has command slots and honors
CAP.MQES. A controller rejection while creating an additional pair keeps
the successfully created pairs. When SQ creation fails, the driver deletes
the unmatched CQ before continuing. An ambiguous admin completion fails
activation and takes the controller stop path. The boot log records the
requested count, both grants, the active count and each active depth.

## Command ownership and durability

Callers select active queues in round-robin order and reserve a CID under a
controller-local sleeping gate. The CID denotes a slot and can differ from
the SQ tail. Each slot belongs to its submitting continuation until it
consumes the result, even if another continuation drained the CQ.
Completions use the SQID and CID, and CQ phase determines when the device
has published an entry. A completion's SQ head must be in range. There are
at most depth minus one live slots, so the number of unconsumed SQ entries
cannot fill the ring. Reuse of a read buffer waits for a successful
completion and the submitting continuation's copy into the destination.

The gate covers copies, ring updates and retirement. The issuing continuation
releases it while waiting, first polling briefly and then using a funded
timer in its shared task object. Sleep after submission remains available
on cancellation. A cancelled continuation still consumes the command or
observes controller retirement and releases the same resources before
returning. Admitted ext4 commits retain mandatory I/O admission. Request
and buffer ownership require no allocation on the I/O path.

A flush serializes with other flushes on that namespace. It bars new I/O
command admission and waits for previously submitted writes on all active
queues before submitting the NVMe Flush command. Admission resumes after
its completion or failure. Callers still wait for the full write operations
they depend on before flushing, because a concurrent multi-command write may
have a later chunk that has yet to be submitted. A completed write command
makes a later flush possible. The block interface provides durability only
after a successful dependent flush.

## Failure and retirement

An explicit command rejection completes that slot with an I/O error.
Other commands remain live. Errors after publishing a write preserve the
block layer's potentially-written result. A timed-out or malformed
completion, fatal controller status, or DMA fault discovered during a
stall closes the controller to new commands before revoking its DMA
domain. The same gate excludes every CPU ring or buffer access while
retirement runs. Pending callers return device loss and abandon their
slots. Uncertain backing stays pinned even when revocation succeeds.
Normal shutdown follows the existing reset, bus-master disable and
verified retirement path.

The driver uses polling and continues to support one active 512-byte LBA
namespace per controller, with up to one page transferred per command.
The block interface, ioctls, syscall reference and C and Rust wrappers
retain their existing ABI.

## Qualification

Build the ordinary system image with `just build-system`, then save it
and build a diagnostic image with `GULTALL_M45F_NVME_TESTS=1 just build-system`.
The diagnostic image runs kernel workers against a disposable disk selected
by a reserved QEMU fixture serial. Run
`just qualify-m45f` with the diagnostic image, a fresh output directory
and `--production` pointing to the ordinary image. Use `--baseline` for
a diagnostic image with the original M45e-era NVMe driver and the same
guest workload. The harness compares identical QEMU controller settings
and validates the raw disk bytes after the writes and flush. It also
exercises smaller queue grants, flush admission during a held write,
explicit command errors, concurrent timeouts with late release and an
independently live controller, and production native-root boot and shutdown.

[NVM Express Base Specification, queue and completion fields](https://nvmexpress.org/wp-content/uploads/NVM-Express-Base-Specification-2.0e-2024.07.29-Ratified.pdf)
