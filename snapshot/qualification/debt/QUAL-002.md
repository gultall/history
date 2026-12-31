# QUAL-002 — Concurrent sends in the native environment fixture

**Open. Assigned to M62.** (Nonblocking for M17.) The environment fixture uses two children with SEND on the same endpoint. Its message helper asserts that each eight-byte send returns eight immediately. The IPC contract allows EAGAIN when another producer has reserved the tail, even with space in the queue. This makes the fixture intermittently report a guest fatal error under SMP. [Native fixture](../../payloads/environment_probe.c#L13) · [IPC contract](../../docs/SYSCALLS.md#L294)

The M17 independent four-CPU process run at `7c8514b` exited 35 after the process/grant/rollback and Rust process ABI markers. The guest logged `ENV_IPC_FAIL r/h/send=fffffffffffffff5/0000000000000002/0000000000000001` and the assertion at line 26. Repeating the same image (SHA-256 `72ba1e3fd99795084ec71f18e8570890225ed6b7f7e782551e156fb205df0a53`) exited 33. This is a test synchronization deficiency. The environment fixture is outside the M17 desktop acceptance gate.

Before relying on this fixture for environment qualification again, handle the specified transient result with bounded retry or coordinate the sends. Preserve the independent child environment and parent mutation assertions. Verify on SMP and retain diagnostics for persistent failure.
