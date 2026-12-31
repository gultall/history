# M42e durable ext4 commits

Founder-approved architecture for implementation. The accepted base is M42d at
`a96a16cc2c999884f323897cc5ea1c88f4bc80eb`.
[Milestone](../milestones/42/42e.md) · [Current I/O](EXT4-IO.md) ·
[FS-006](../qualification/debt/FS-006.md) · [FS-011](../qualification/debt/FS-011.md)

## Recovery profile

Keep the internal, single-user JBD2 v2 journal with CRC32C v3 tags,
one descriptor per transaction, 32-bit home addresses and full-block
file-data and metadata images. Retain existing feature, geometry, UUID,
checksum and protected-destination checks. Support a nonzero start
anywhere in the data ring and consecutive wrapping 32-bit sequence
numbers. Bound a scan by the declared ring length and reserve a stopping
block in the writer. Revoke records, additional descriptors in the same
transaction, external journals and other unsupported features require
offline Linux recovery on an unmounted copy. Installed recovery must
explain when it lacks write authority and direct the operator to authorized
live media. [JBD2 format](https://docs.kernel.org/filesystems/ext4/journal.html)

Scan and validate committed records before any replay writes. A second pass
replays the validated prefix in sequence with constant block workspace,
rechecking reads and checksums. On replay error keep the journal published.
Repeated home writes are safe, including when a later transaction updates
the same block. Preserve journal placement and the ext4 primary-superblock
backup needed to restart after a torn home write. Publish an empty journal
only after all replayed home blocks are stable. The read-only checker uses
the validation pass and issues no repair writes.

At a transaction boundary a zero block or a stale sequence can end the
committed prefix. An incomplete final transaction has no published commit
record. A valid matching commit requires a valid descriptor, valid tags
and payloads, and legal home addresses. Fail closed on a recognizable
matching commit with a bad checksum, an unsupported expected record, or
an ambiguous damaged tail. The journal superblock's nonzero start must
identify a complete transaction. A tail candidate with a damaged descriptor
must be checked for a matching commit within the bounded remaining span
before any incomplete-tail diagnosis. Preserve and report the offending
sequence and block for supported diagnostics. Test this policy on both the
Gultall format and the FS-011 copy before changing the accepted profile.

## Publication, checkpoint and retirement

The existing per-volume checkpoint gate owns transaction order. The mounted
volume keeps the rolling journal cursor and outstanding transactions. Each
transaction owns immutable admitted images and its ring interval until
retirement. Plan and fund the images, queue record and submission workspace
before issuing a journal write. Keep the gate across each publication and
retirement transition. The volume worker checkpoints bounded batches through
the same gate. Disk waits on one volume introduce no filesystem-wide lock.

Before opening an empty journal, prepare the ext4 recovery flag with the
existing primary-superblock backup protocol. While the ring is live, keep
the flag set in every checkpoint image. To publish the first transaction on
an empty ring (`start == 0`), write and flush its descriptor, payload, zeroed
commit slot and zeroed next marker, then write and flush the commit record,
then write and flush the JBD2 superblock start and sequence (three foreground
flushes). For subsequent transactions on a live ring, first write and flush
the payload blocks, zeroed commit slot and zeroed next marker while the
previous stopping block remains all zeros on media; then write and flush the
descriptor; then write and flush the commit record (three steady-state
foreground flushes, excluding any required superblock backup ordering or
pressure-induced checkpoint). Pre-zeroing the commit slot before writing the
descriptor prevents reused non-zero payload slots from pairing with a newly
written descriptor across power cuts or split submissions, while preserving
fail-closed rejection of genuinely corrupted commit records. Benchmark both
cases.

Use the device's logical-sector tear model already required by the
superblock protocol. Place commit publication bytes within one logical
sector of the pre-zeroed block. A cut can leave a missing commit or a
complete commit. Keep checksum validation for actual corruption. Reused
space must come from the durable free interval. In particular, the next
marker and prepared commit slot must not overwrite an unretired record.
Split descriptor and payload submissions at ring wrap and at device
transfer limits. The shared block interface preserves partial-write error
handling across those splits. Measure batching with unchanged durability
boundaries before measuring the effect of deferring checkpoint.

Checkpoint oldest first. Write and flush the home images, preserve the
primary-superblock backup ordering, then write and flush the JBD2
superblock naming the next outstanding transaction or an empty journal.
Only after the tail update is stable may the worker release the retired
images and return their log blocks to the allocator. A mounted volume can
retain the ext4 recovery flag between batches. Clear it at a clean drain
once the journal is empty and existing orphan rules permit it. The
recovery flag and an empty journal are already a supported boot state.
A crash before retirement leaves a replayable transaction. A crash
after retirement leaves stable home images.

## Cache ownership and pressure

The dirty cache is shared within the mounted volume. A reader's current
block comes from the accepted dirty batch, then the newest committed image,
then the clean home cache or media. Metadata and file-data paths use the
same precedence and take the same checkpoint gate while observing related
blocks. Transaction planning uses that view. Only boot and offline
recovery, log I/O, and explicitly audited recovery metadata paths bypass
it. Replace or invalidate clean entries when newer images become visible.
Invalidate home-cache entries during checkpoint before retiring the
overlay. Reclaiming a block and allocating it to another inode uses the
same ordered stream, so checkpoint writes to the block follow its
allocation history.

Bound open dirty batches and retained committed images by a per-volume
byte budget. Also charge transaction staging, descriptors and temporary
submission buffers. Keep the total able to fund the largest supported
single transaction and the workspace required for progress. Reserve log
space from verified geometry with a stopping block. Under pressure,
publish the open batch or checkpoint the oldest committed records and
retry admission. Keep the existing chunked write prefix semantics if a
one-block request still fails. Cache admission may fall back to the
synchronous path on a volume without dirty-cache capacity. Keep already
accepted images owned by the volume worker across errors, process exit and
cancellation.

The VM-facing file-page key is the mounted backing instance, retained
inode incarnation and page offset. The raw home-block cache can continue
to use physical block addresses for its own indexing. A clean-page
pin holds a reference to immutable page bytes and the exact backing
incarnation. Mutation, truncation and allocation reuse remove the old
result from future lookups. An existing pin keeps its bytes through the
invalidation. Preserve existing M39d write exclusion and the orphan
registry's storage lifetime, so an unlinked or replaced executable remains
distinct from the inode at its former name. M39e private mappings retain
existing live first-touch behavior and private page ownership. Sharing
frames in user mappings remains M46c work.
[Executable snapshots](M39d-IMPLEMENTATION.md) · [Private file mappings](M39e-DESIGN.md)

## Durability and drains

Ordinary regular-file writes accept visible dirty bytes. A native
`FS_SYNC` write completes each successful prefix only after its data,
inode size and allocation metadata are durably recoverable. Call 68
continues to support a native file or directory handle and can publish
the whole admitted batch on that volume to cover the requested handle.
Preserve durable success of create, rename and other namespace or
security mutations by returning after their ordered journal transaction
commits. Preserve the existing synchronous policy of installer,
account-owner audit, crash and runas writers. A transient prepublication
allocation failure keeps the accepted images available for retry. Any
indeterminate I/O error fences mutation, leaves the recovery flag and
unretired log for reboot, and surfaces through a later sync.

Split the current write checkpoint into a mutation gate, a commit
boundary, and an explicit gated drain. Append resolves EOF under the
mutation gate. Truncate and orphan reclamation order prior accepted writes
before changing block or inode ownership. The internal drain publishes
accepted images, checkpoints all committed work, finishes applicable
recovery-flag cleanup, and flushes the device while keeping new writers
excluded. Existing uses of `Volume::power_flush` for manual unmount,
shutdown and installer sealing retain that stronger boundary. Any
read-only transition or safe device detach must drain before completing.
Unexpected loss fences the mount and wakes waiters with an I/O error.
Order namespace, ACL, and file mutations that currently call
`write_checkpoint` against the overlay. Verify administrative raw readers, offline repair
admission and installer readback against this distinction.

## Verification

First qualify the reader on synthetic repeated-block histories, ring and
sequence wrap, incomplete tails, corrupt committed images, and the
identified FS-011 USB copy. Cut replay and verify read-only inspection,
last committed bytes and a clean offline consistency check. Then exercise
ordered publication and retirement with operation-level power cuts,
write-through and writeback devices, bounded-space pressure and delayed
I/O failures. Verify cross-open visibility, append, truncate, atomic
replacement with a pinned executable, interrupted writers, and each
explicit drain. Retain the native ABI and SDK signatures and update their
durability documentation where behavior changes.

Repeat the M42b installed KVM workload and Linux `data=journal` control
on the matched disposable raw fixture. Retain all three runs, byte checks,
p50 and p95, request and foreground flush counts, source identities, QEMU
settings and results under wrap and pressure. Run the specified ThinkPad
recovery and safe-removal demonstration before acceptance.
[Baseline and method](EXT4-IO.md#synchronous-commit-latency)
