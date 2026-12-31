# DESKTOP-011 — One managed window per compositor connection

**Open. Assigned to [M48b](../../milestones/48/48b.md).** Every managed window, including an owned modal dialog, has
its own connection and compositor worker. Each connection has separate
update and reply queues. A managed worker has a 32 KiB stack. Window
pixel storage is independent of the connection count and would still
be required with a shared transport. [Compositor admission](../../payloads/compositor.rs)

**Trigger.** Revisit this design when a real workload shows that
connection or worker overhead matters. This item has no milestone
deadline.

Profile the workload to separate connection setup, worker memory and
scheduling, and heartbeat traffic from pixel upload and composition.
If sharing a connection is warranted, preserve window-scoped lifetime,
input, ownership and failure isolation. Check that progress on one
window cannot be held up indefinitely by another window's uploads.
