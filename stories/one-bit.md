# The disk passed inspection. The file was wrong.

The system booted, mounted the disk read-write, accepted a login and shut down cleanly. Even the Linux filesystem checker, `e2fsck`, passed.

All 4,096 bytes of the test data matched the **previous** version of the file.

During M42e the independent reviewer took a disk image captured after the guest had asked for its writes to be made durable. The unmodified image recovered the latest data. On another copy the reviewer changed one bit in the sequence number of the last journal commit.

```text
291 → 290
```

The journal lets the filesystem finish interrupted work on the next boot. It reuses space, so recovery also has to recognize old records. The changed number made the latest commit look old. Recovery stopped there before checking whether the record’s checksum still matched.

The operating system had a perfectly consistent older version of the file. Checking the filesystem structure could never tell the reviewer which bytes the application had been promised. For that, the test needed a known pattern and a readback.

The fix checked the record before accepting it as stale. The new regression test required recovery to reject the damaged image without changing it.

[Comparison boots](../snapshot/MILESTONE_REVIEW.md?plain=1#L17756-L17759) · [R42E-02](../snapshot/MILESTONE_REVIEW.md?plain=1#L17806-L17816) · [Fix and regression test](../snapshot/MILESTONE_HANDOFF.md?plain=1#L6875-L6884)

## What did durability cost?

An earlier [M42b performance study](../snapshot/docs/M42b-PERFORMANCE.md?plain=1#L400-L410) counted 6,998 flushes in one complete I/O trial, including setup and reporting. QEMU spent about 30 seconds servicing them. The [change list](../snapshot/MILESTONE_HANDOFF.md?plain=1#L7276-L7282) includes a commit removing three flushes from each synchronous ext4 transaction. Those measurements cover a different workload and don’t establish a count per file deletion.

[All stories](README.md)
