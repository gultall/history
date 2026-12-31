# EXEC-001 — Registrable executable format handlers

**Resolved in independent review of M48a at b36ba1c6.**
[M48a debt gate](../../milestones/48/48a.md)

M31e handles one native shebang interpreter directly in process spawn. It
supports an absolute interpreter path written in the script itself. Other
interpreted or foreign formats need a way to associate file signatures with
userspace launchers.

Deliver a native interface for registering and removing bounded signature
matches and their userspace launchers. Define registration authority and
scope, precedence, concurrent updates and removal, launch failure, and
chain termination. Preserve native ELF and shebang dispatch, the caller's
execution authority, explicit grants, standard streams, cancellation and
transactional process publication. Give the launcher a read-only view of the
same staged or snapshotted file bytes used for matching. Document lifetime,
ownership, errors and the C and Rust bindings.

Demonstrate a registered non-shebang format launching a real userspace
program through ordinary native spawn. Verify the bytes, arguments, streams
and status observed by the launcher, and verify behavior after removing the
registration. Cover denied registration, overlapping matches, malformed
input, unavailable launchers and recursive dispatch. Foreign runtime
compatibility belongs to the selected runtime or a later milestone.

## Independent closure

[Calls 75 and 76](../../docs/SYSCALLS.md#calls-7576-and-registered-executable-formats-m48a)
provide Administrator registration and removal plus offset reads of the
immutable input held by a launcher process. ELF and shebang precedence,
longest-prefix selection, a single native launcher and ordinary spawn
authority preserve the existing execution model.

The [guest probe](../../payloads/qualification/format_probe.c) passed on
four-CPU KVM. The child read the admitted bytes after deregistration and
rename, verified arguments, streams and a mutex grant, then exited 48.
The parent verified status and dispatch after removal. Denied, duplicate,
overlapping, malformed, missing and recursive cases passed. See the
[M48a independent review](../../MILESTONE_REVIEW.md#m48a--interpreted-language-runtime--independent-corrective-review).
