# QUAL-005 — Identify the scratch disk in the Bitblast ABI probe

**Open. Assigned to [M61a](../../milestones/61/61a.md).** (Nonblocking for M30a.) The native installer file probe opens
`/dev/vd1`, `/dev/vd1p1` and `/dev/vd1p2` without verifying which
disk the guest assigned that name. The guest enumerates virtio devices
by their workers' interrupt-vector slots. One independent run returned
EBUSY during fixture setup. Its diagnostic combines reservation, format
and private mount, and the transcript lacks the guest disk listing, so the
specific operation and cause cannot be determined from that run.

A repeat passed the complete file and ESP ABI check. In eight additional
four-vCPU boots the guest identified the scratch disk at vd1 and passed
the same probe. Bitblast itself discovers eligible devices and reviews
their identity before admission. These runs establish the ABI coverage
needed for M30a while leaving a test reliability issue.

Before relying on this fixture for the next installer ABI change, select
the disposable target by its prepared GPT identity, verify the expected
partition roles and report the operation and target if setup fails.
Exercise both device orders. [Native fixture](../../payloads/install_file_probe.c) ·
[Qualification driver](../../tools/qualify_m30a_corrections.py)
