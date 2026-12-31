# POSIX-001 · Hosted process identity

**Resolved after M46d.** [Independent review and guest qualification](../evidence/m46d/README.md#integration-checks)
covered process identity and completion lifetime. The missing mlibc
GetPid sysdep previously terminated callers. It now uses [call 73](../../docs/SYSCALLS.md#call-73--hosted-process-identity).
The kernel assigns positive hosted IDs separately from native IDs and
reserves them through the last completion reference. The parent reads
the child's ID through the completion returned by spawn.

`just qualify-m46d` compiles and runs [the identity probe](../m46d/native_access.c)
twice in the guest. It checks stability across calls and threads, distinct
parent and sibling IDs, agreement with spawn and both forms of waitpid,
invalid completion rejection and the existing native identity API.
