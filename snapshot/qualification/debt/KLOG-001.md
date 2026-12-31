# KLOG-001 · Bounded kernel log and dmesg

**Status** — Closed by independent M22 review. The shipping Terminal displayed timestamped boot and disk geometry records. One- and four-CPU guests verified whole-record wrap and ordered replay under concurrent writers. Shared-open fault and cancellation retries retained the exact staged suffix. The ring holds 1,985 records in its 1 MiB budget and starts after BSP boot-clock initialization. [Independent validation](../../MILESTONE_REVIEW.md)

Provide a native `dmesg` command that prints retained kernel log messages when
run from the shell. Keep the log in a bounded circular buffer in RAM. A few
MiB is an example capacity. Record the chosen capacity and the earliest boot
stage it can capture. When the buffer fills, evict the oldest records to make
room for new ones.

Replay the retained records from oldest to newest. Use a Linux-style format
with a bracketed timestamp in seconds since boot, followed by the message.
Record the time when the kernel logs the message. For example:

```text
[    1.234567] virtio-blk: discovered block device
```

Before M22 acceptance, run `dmesg` from the guest shell and verify that it
shows boot and block-device messages. Force the buffer to wrap and verify
that newer records survive, replay stays ordered, and concurrent logging
does not produce partial or garbled records in the output.
