# M29c multi-partition GPT editor

Run `disk list` to identify the disk by model, serial and capacity. Open it
with `disk edit DEVICE`. The editor keeps one table on screen on both the
boot console and graphical Terminal. Up and Down select a row. Page Up
and Page Down move by a screen. Left and Right scroll the table and entry
details horizontally. Use L to redraw after changing the Terminal window size.
The screen needs at least 32 columns and 9 rows. On exit the editor clears its
display and restores the cursor for the shell. The current terminals do
not have an alternate screen buffer.

| Selection | Actions |
| --- | --- |
| Free region | N stages a partition of the specified size. F fills the region from its first 1 MiB aligned start. |
| Partition | D deletes the entry. R grows or shrinks it from the end. T changes the type. M changes the name. I sets or generates a PARTUUID. |
| Any row | B stages an empty GPT. U undoes the most recent staged operation. W reviews the changes. Q quits. |

For N, `24 MB` means 24,000,000 bytes, `0.04 GB` means 40,000,000 bytes,
and `65536 LBA` means exactly 65,536 logical blocks. A bare integer also
means blocks. The disk header and selected-row details show decimal
capacity, and the table retains inclusive LBAs and effective block counts.
An MB or GB request first rounds up to a logical block. When it fits in
the selected region, a new partition also rounds up to a 1 MiB boundary
so the next partition can start immediately after it. When that padding
would extend beyond the region, the logical-block size is used. Explicit
LBA counts remain exact and can leave an alignment gap before the next
partition. The selected partition detail line also shows exact bytes
when representable.

For R, enter a delta such as `+500 MB` or `-2048 LBA`. Resize rounds
decimal deltas up to a logical block. Growth uses
adjacent free space and shrink returns trailing blocks to free space.
The start LBA remains fixed. Changes affect GPT metadata only. The operator
is responsible for preparing any filesystem before changing the boundary.
A shrink can cut off its allocated data or metadata. Deleting a partition or
starting blank also leaves the old partition data bytes in place.

Type presets are `linux`, `esp`, `swap` and `basic`. The editor accepts
a custom nonzero GPT type GUID. Names entered in the TUI are printable ASCII
and can be up to 36 characters. Existing names are preserved byte-for-byte
unless edited. A new PARTUUID can break boot or mount references. Use
`format -T ext4 PARTITION` separately on a Linux filesystem partition.

If field input exceeds its limit, the editor discards surplus characters
and keeps the field active. Backspace removes the last retained character
and allows correction. Escape cancels the field and preserves earlier edits.

W shows every partition in the final layout, with before-and-after rows
for changes and original rows for deletions. Y confirms. Enter, N
or Escape declines and returns to editing. Quitting discards staged changes.
Only the explicit confirmed write reaches the kernel. On a disk without a
verified GPT, the editor shows the supported initialization bounds. A
confirmed write in that state initializes the disk with a GPT and protective
MBR. On a verified GPT, B removes its partition entries while retaining the
disk GUID and existing usable bounds. B followed by F stages the M29a
one-partition whole-disk layout.

## Ownership and failure handling

The command owns the staged table and undo history and keeps the selected
whole-disk handle through confirmation. Undo storage grows with edits.
Allocation failure leaves the current stage intact.

The kernel snapshots the complete proposed table, then under the per-disk
sleeping gate rechecks mounted children and the approval revision and
compares both on-disk copies against the published map. It validates all
entries, their bounds, alignment, and identities before retiring partition
nodes. An unchanged entry stays byte-for-byte intact. An existing PARTUUID
cannot move to another slot or start LBA. Only GPT metadata sectors are
written. The kernel flushes the alternate copy before the primary and
publishes a new node generation only after exact readback. Handles from a
retired generation return ESTALE.

An interruption during the writes can leave the copies inconsistent and
the partition nodes absent. Use `disk rescan DEVICE` to revalidate and
publish both copies once they agree. Rescan does not repair a GPT. The
supported profile remains 512-byte logical blocks and 128 entry slots.
[Syscall contract](SYSCALLS.md#native-block-device-ioctls-37-m29d)

## Qualification

```sh
just build-system
GULTALL_M29A_CONTROL_TESTS=1 python3 tools/gultall.py build --system --system-image build/gultall-m29c-tui-probe.img
just qualify-m29c --output build/m29c-tui-qualification --probe-image build/gultall-m29c-tui-probe.img
```

The observer drives the production editor on USB-booted Gultall and in graphical
Terminal. It checks the version splash, data preservation, confirmation and
cancellation, both GPT copies, refreshed nodes, malformed requests and
independently mounted ext4 partitions. It also checks resize in both
directions, delete, metadata edits, start-blank, fill, changed-media rejection
and an injected alternate-copy flush failure. The optional payload exercises
Append and Write rejections, successful direct Append with a refreshed
partition generation, and Replace rejecting changed media at the current
revision while preserving the disk and published partition nodes.
