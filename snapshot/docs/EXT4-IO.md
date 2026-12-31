# Native ext4 read caching and writeback

Native system volumes use a clean cache shared by all opens and by the
filesystem reader used for executable mappings. Each raw cache entry
identifies a physical block within one mounted volume. A file read still
verifies its inode, mapping and ACL. The cache holds private block images
and copies them to callers. The executable pager uses this same reader to
populate clean VM image frames. Ordinary private file mappings continue to
use their existing inode leases and private pages.

The VM clean-image key is `(mounted instance, leased inode number, file-page
offset)`. Executable admission excludes content mutation, and the inode lease
prevents number reuse while an image admission or a clean-page pin survives.
Namespace replacement therefore selects a new key without affecting old
mappings. A refault on the old admission still uses its pinned extent tree.

The boot root sizes its clean cache at mount in 2,048-block increments.
With 4 KiB blocks it budgets one sixteenth of free RAM, rounded down to
8 MiB increments with an 8 MiB minimum and 256 MiB maximum. The kernel
allocates entries on demand. Frame pressure can detach whole sets and
free their backing before reclaiming mapped image pages. Other cached
volumes retain their 2,048-block limit. A failed cache allocation leaves
ordinary I/O available.

On a read-only volume, an executable lease can remember up to 32 verified
consecutive 4 KiB blocks within one extent and block group. Each block
must pass the allocation and metadata checks. Full-page hits copy cached
bytes directly to the faulting frame. A cache miss repeats the mapping
checks. The reader checkpoint excludes a concurrent remount, and writable
volumes always go through the overlay-aware reader.

The checkpoint writer invalidates each
modified home block. Readers check for accepted dirty images before looking
in the clean cache. Recovery sectors bypass the clean cache. Aligned file
reads can fetch eight verified consecutive blocks together. Virtio-blk uses
an indirect descriptor chain when negotiated and the ordinary block path
handles devices with smaller limits. Failed speculative reads fall back to
the requested block. The file syscall retains its exact user-copy prefix
rules.

Native ext4 I/O stages up to sixteen data blocks in a transaction and
reduces the batch if journal capacity, free space or allocation requires it.
The writeback queue holds up to 32 journal images per volume. It contains
the data, inode and allocation metadata together, so other opens see the
accepted size and bytes and new writers see reserved blocks. A full queue
checkpoints before admitting more data. The volume worker allows 20 ms for
short writes to join a batch before checkpointing. The worker keeps its
volume alive independently of the original writer.

Call 68, `fsync`, publishes the mounted volume's accepted writes to the
rolling JBD2 journal so crash recovery can replay them. Call 27's `FS_SYNC`
flag requests a durable journal commit before returning each positive write
prefix on a regular file. Native stage and temporary opens, account-owner
audit cells and internal installer, crash and runas storage writes retain
synchronous completion. Namespace updates and truncation commit after
earlier accepted writes; `Volume::power_flush` (manual unmount, shutdown
and installer sealing) drains all committed journal records to their home
blocks, clears the recovery flag when orphan rules permit it, and flushes
the device. A live mounted volume retains the recovery flag between batches
until a clean drain. If allocation fails before the first journal write can
reach the device, the dirty images stay visible and the foreground caller or
volume worker can retry. An indeterminate publication or checkpoint error
fences the volume and surfaces through `fsync`. Multi-transaction JBD2
recovery validates and replays consecutive committed transactions in order,
including across ring and sequence wraparound.
[Native filesystem ABI](SYSCALLS.md#call-68--synchronize-native-file-data-and-metadata).

## Writable shared mappings

Native ext4 keeps a VM-facing cache indexed by inode incarnation and page
offset within the mounted volume. Pages are initialized from the accepted
ext4 read view, which includes pending journal images. An ordinary write
updates a resident page after its byte prefix is accepted. Ordinary reads
use resident bytes in preference to journal or home images. The raw block
cache and rolling journal still handle storage reads and publication.

A mapping admission holds a VFS location and a writable inode grant. A
resident translation holds its own frame reference. The volume counts
cache pins separately from VFS references in the inode registry. When mappings
are removed, frames stay pinned through the acknowledged TLB shootdown.
The checkpoint writer serializes ordinary mutations, cache insertion and
writeback capture. VM faults and synchronization release the VM lock before
taking the checkpoint. A concurrent unmap cannot retarget an admitted fill or
synchronization to a different file.

Mapped writes use coherent machine memory accesses. The writeback worker and
explicit sync capture live bytes and compare them against the last accepted
storage image. A page with a live VM reference remains eligible on every pass,
including when a new store lands during publication of an older snapshot.
A page can leave the cache after successful processing only when it had no
VM or fill pins before capture. The checkpoint writer excludes a new pin at
that point. Writeback uses the existing journal transaction builder including
extent allocation, timestamps, and clearing set-ID on content changes.
Only bytes below EOF enter a transaction. Allocation failure can be retried
without dropping data for a linked inode or an unlinked inode still in use.
Under the checkpoint writer, an exclusive cached page can be discarded when
the current inode has zero links and no VFS references. The writer excludes
new fills and inode reuse. Outstanding mappings, fills and range syncs hold
VFS references, and a translation retains its frame through shootdown.
Releasing the last cache pin lets the orphan worker reclaim blocks even
if writing a dirty page would require free space on a full volume.
[M46h](M46h-DESIGN.md) allows resize under live mappings. The checkpoint
writer revokes affected pages through the VM before size publication. A
busy pin causes a retry outside the writer. A shrink can release blocks
without first writing discarded bytes. After commit, retire whole pages
past EOF and clear the retained tail. On growth, clear old padding before
copying accepted bytes into the cache. A failed precommit preserves bytes.

Each volume charges every resident shared data page against 1/1024 of
managed RAM (minimum one page). Below 1/32 free RAM, even a smaller
nonempty cache must recycle a page on a miss. These thresholds reserve
headroom for journal transactions, other mounts and ordinary allocation.
A fault funds eviction by draining buffered writes, revoking a victim,
and publishing it through normal mapped sync before reuse. Busy victims
and retryable space errors allow another victim. If no page can be freed,
the fault reports exhaustion or a backing error. Dirty bytes remain pinned.
Indeterminate journal failures
use the existing volume fence. Content revision queries return EBUSY
during writable admission or while shared pages await retirement. The
shutdown path keeps the checkpoint writer through process retirement and
runs a final mapped-page drain after every userspace translation is
quiescent. This captures stores that raced the initial power preflight.

[Mapping syscall contract](SYSCALLS.md#calls-60-and-61--private-mappings) ·
[Mapped range synchronization](SYSCALLS.md#call-74--synchronize-shared-file-mappings)

Exercise the installed workload with `just qualify-m46h SYSTEM ENROLLED OUTPUT`.
For the additional writeback failpoints and frame-lifetime checks, build with
`GULTALL_M39E_MAPPING_TESTS=1 GULTALL_M23_TESTS=1` and pass
`--instrumented`. The probe is compiled in the guest through the shipped
mlibc toolchain. The harness reboots the disposable disk without a guest
shutdown before verifying mapped bytes.

## Qualification

The ext4 test uses the native open, write, read and sync interfaces. It
checks the accepted output prefix after Ctrl+C on a redirected foreground
process, exact input-copy prefixes, visibility across independent opens,
data retained after close and synchronous writes. A one-shot allocation
failure at the first checkpoint write verifies that foreground fsync returns
ENOMEM, another open still reads the accepted data and fsync succeeds on
retry. A separate case leaves both attempts to the worker and verifies the
bytes offline. The device fault case injects a completion error during checkpoint,
checks the delayed error, then restarts from the same disk and verifies
the journaled contents with an offline ext4 consistency check.

```sh
GULTALL_M23_TESTS=1 GULTALL_M42B_PROFILE=1 python3 tools/gultall.py build --system --system-image build/ext4-io.img
python3 tools/qualify_fs006.py --image build/ext4-io.img --enrolled ENROLLED_IMAGE --output build/ext4-io-test
just profile-m42b build/ext4-io.img ENROLLED_IMAGE build/ext4-io-perf --commit SOURCE_COMMIT --mode bench --suite io --runs 3
```

The storage benchmark reports synchronous and buffered transfers separately,
times the final buffered `fsync`, and closes and reopens the source between
read passes. It verifies every byte in each I/O workload.

Three installed KVM runs at source commit `6594739e` used the reassessment's
four vCPUs, 1 GiB and the same enrolled disk. The baseline measured durable
writes through the hosted wrapper. The rerun explicitly requested native
synchronous writes and added a buffered series with a final `fsync`.

| Sequential workload | Reassessment median (MiB/s) | Updated median (MiB/s) |
| --- | ---: | ---: |
| First read, 64 KiB requests | 2.52 | 52.76 |
| Repeat read, 64 KiB requests | 2.53 | 137.57 |
| Durable write, 64 KiB requests | 0.061 | 0.874 |
| Buffered write, 4 KiB requests, including final fsync | — | 0.643 |
| Durable write, 4 KiB requests | 0.060 | 0.063 |

The 1 MiB repeat sequential read through a fresh open used one to two device
requests across the runs, down from 1,698. The repeated random read had zero
device requests in all three runs. Device totals include concurrent guest
activity. The [follow-up archive](../qualification/evidence/m42b/follow-up/README.md)
retains these trials under `ext4-committed-bench`, including each buffered
write and final sync observation.

## Synchronous commit latency

On a native 512-byte system volume with no pending writes, an aligned
4 KiB synchronous write issues eight device flushes when it grows a file
and seven when it overwrites an allocated block. The previous path issued
eleven and ten. Each transaction follows the same barriers, with one
additional flush when it checkpoints the primary ext4 superblock.

The first flush of the unpublished JBD2 transaction makes the ext4
recovery flag, descriptor, payload, commit block and terminating block
stable together. A separate flush publishes the journal start. Home
blocks are still checkpointed and flushed before journal retirement.
The final recovery flag clear reuses the already stable superblock
backup. If a published transaction changed the primary superblock,
that backup holds the journal's new image. The primary is stable
before the backup is invalidated. Successful synchronous writes still
return with a clean checkpoint and an empty journal.

The installed KVM test verifies the flush count for both write types.
It cuts each sector of the recovery flag set, primary checkpoint and
recovery flag clear during file growth, and each sector of the final
flag clear during an overwrite. All eight cases rebooted, recovered
the expected file bytes and passed offline `e2fsck -fn`. The existing
buffered writeback, cancellation and injected checkpoint error tests
also passed. The JBD2 host test cuts at every commit and replay
operation with writes both retained until flush and written through.
The standard image completed first provisioning and graphical sign-in.

```sh
python3 tools/qualify_fs006.py --image IMAGE --enrolled ENROLLED_IMAGE --output build/ext4-sync
python3 tools/qualify_fs006.py --image IMAGE --enrolled ENROLLED_IMAGE --output build/ext4-sync-cuts --superblock-cuts
```

The timing series compares Gultall `829770d4` and `6409eac7` in
three installed KVM runs per image. The Linux control boots Fedora kernel
7.3.8 in a minimal guest and uses the same GPT disk image, file offsets,
write sizes, and verification pattern. Both guests use four vCPUs, 1 GiB
of RAM, virtio-blk and file-backed raw QEMU disks with `cache=writeback`.
Linux uses `O_SYNC` with `data=ordered` and `data=journal` in separate
series of three runs. The Linux control has no graphical workload.

| Median per-write latency | Gultall control | Gultall updated | Linux ordered | Linux data journal |
| --- | ---: | ---: | ---: | ---: |
| 4 KiB, growing file | 62.88 ms | 48.90 ms | 9.37 ms | 13.49 ms |
| 4 KiB, random overwrite | 53.12 ms | 38.88 ms | 8.96 ms | 13.66 ms |
| 64 KiB, growing file | 69.16 ms | 57.03 ms | 9.38 ms | 13.64 ms |
| 64 KiB, random overwrite | 66.36 ms | 51.72 ms | 9.07 ms | 13.44 ms |

Each value is the median of the three run medians. The complete
Gultall storage suite used a median 2,483 device flushes before the
change and 1,772 after it. One updated 64 KiB overwrite run had a
141.66 ms median and the suite spent 14.79 s in flushes in that VM, versus
7.72–7.81 s in the other two. All trials passed byte verification and
are included. Gultall's synchronous path still waits for home-block
checkpointing and journal retirement. Comparing the cost of those
phases with journal publication is the next step in explaining the
remaining difference.

The [follow-up archive](../qualification/evidence/m42b/follow-up/README.md)
retains the Gultall trials in `durable-before` and `durable-after` and
the Linux control source, driver and serial timing logs in `linux`.

## M42e rolling commits and batched journal writes

M42e replaces per-transaction synchronous home checkpointing with a rolling
JBD2 journal and batched contiguous log submission (`Device::write_batch`
over virtio-blk indirect descriptor chains). On an empty ring (`start == 0`),
publication writes and flushes descriptor, payload, zeroed commit slot and
stopping block in batched requests, writes and flushes the commit record, and
then writes and flushes the JBD2 superblock start (three foreground flushes).
On a live ring, steady-state publication first writes and flushes the batched
payload blocks, zeroed commit slot and zeroed stopping block while the prior
stopping block remains all zeros on media, then writes and flushes the
descriptor, then writes and flushes the commit record (three steady-state
foreground flushes). This ordering ensures reused ring slots and sector cuts
cannot pair a newly written descriptor with stale payload bytes, while
recovery validates CRC32C checksums on stale-header candidates and fails
closed with zero mutations on corrupted commit or descriptor headers.
The volume worker checkpoints committed images oldest-first and advances
the journal tail in the background (paced at 60 ms below half the rolling
budget so active synchronous writers are not serialized behind every retired
transaction), retaining committed images in the volume overlay until
retirement. Clean drains (`Volume::power_flush`) checkpoint all committed
transactions and clear the ext4 recovery flag using the primary-superblock
backup protocol.

Three byte-verified installed KVM runs at source commit `f82a8d4f` on the
matched 4-vCPU, 1 GiB RAM, raw virtio-blk (`cache=writeback`, host flushes
enabled) fixture met the M42e 25 ms gate for both 4 KiB synchronous write
workloads ([raw evidence](../qualification/evidence/m42e/README.md)):

| Median per-write latency | M42b Gultall | M42e Gultall (p50 / p95) | Linux `data=journal` (p50 / p95) |
| --- | ---: | ---: | ---: |
| 4 KiB, growing file | 48.90 ms | 15.43 ms / 81.56 ms | 13.63 ms / 14.20 ms |
| 4 KiB, random overwrite | 38.88 ms | 15.33 ms / 49.71 ms | 13.50 ms / 14.41 ms |
| 64 KiB, growing file | 57.03 ms | 16.23 ms / 177.14 ms | — |
| 64 KiB, random overwrite | 51.72 ms | 23.37 ms / 83.57 ms | — |

Per-run 4 KiB medians were `15.20, 16.71, 15.43 ms` for growth (p95:
`81.56, 83.41, 64.20 ms`) and `15.30, 15.33, 16.59 ms` for overwrites (p95:
`49.30, 49.71, 51.97 ms`). Full Gultall storage suite QMP deltas were
`3,172 / 1,307`, `3,174 / 1,311`, and `3,160 / 1,300` write requests / device
flushes (down from `1,772` flushes in M42b).

### Separate batching attribution and wrap/pressure events

Holding rolling checkpoint timing constant on the same `f82a8d4f` image
(`m23_probe A 0` batched vs. `m23_probe A 1` unbatched, 3 runs × 64 ops each):

| Workload (64 × 4 KiB sync ops) | Batched (p50 / log writes / flushes) | Unbatched (p50 / log writes / flushes) | Batching delta |
| --- | ---: | ---: | ---: |
| 4 KiB, growing file | 15.44 ms / 228 / 264 | 16.97 ms / 614 / 268 | −1.53 ms, −62.9% log writes |
| 4 KiB, random overwrite | 16.01 ms / 221 / 250 | 16.09 ms / 411 / 246 | −0.08 ms, −46.2% log writes |

Deferring home checkpointing accounts for the majority of the latency drop
(M42b `48.90 / 38.88 ms` to M42e unbatched `16.97 / 16.09 ms`), while
contiguous batching removes 46–63% of journal log write requests and saves
1.53 ms on multi-block growth transactions.

Event-specific measurements under forced checkpoint pressure (`m23_probe P`,
138 synchronous 4 KiB growth writes with background checkpointing held):

- **Steady state (n=49):** median `16.63 ms`, `3` log write requests/op, `3` foreground flushes/op.
- **Foreground checkpoint pressure (n=89):** median `32.41 ms` (max `43.13 ms`), `4` log write requests/op, `5` foreground flushes/op.
- **Journal ring wrap (op 137, concurrent with foreground checkpoint, n=1):** `43.13 ms`, `5` log write requests, `5` foreground flushes.
