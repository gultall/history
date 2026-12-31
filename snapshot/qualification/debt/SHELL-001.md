# SHELL-001: shell prompt is not visible on startup

Status: resolved by independent M13a review (2026-11-15), implementation through
`5ec96c1e5dc22093877bcda4cc46f3652609fa05`.
Subsystem: shell startup, console presentation and init startup integration.

The founder reports that the shell does not print its prompt on startup. The
initial interactive session must visibly present `gultall:<cwd> $ ` without requiring
keyboard input, Enter, or `clear`. Earlier implementation evidence observed a
prompt in automated boots; that does not resolve the founder's reported behavior
or establish its cause. No new reproduction or diagnosis is claimed here.

**Deadline: resolved before M13a (Initial interactive shell) acceptance.**

Closure requires correcting the startup behavior and verifying that the initial
prompt remains visible when boot/service startup completes, before any input.
Verify a fresh shell after init's normal delayed respawn too. Retain the existing
prompt/cwd, input echo, startup diagnostics and failure behavior. Independent
review verifies closure against the reported issue.

Recorded at the founder's explicit request. Do not fix as part of this debt-only
change; investigation and implementation are deferred to subsequent work.

## Fix submitted at the founder's subsequent request

The later explicit assignment to fix SHELL-001 and SHELL-003 supersedes the
recording-only restriction above. Init now supports optional `start: after-startup`
and the default `/etc/init/shell.jsonc` uses it. Required startup work and splash
completion precede shell launch. Deferred launch intent is logged before spawn,
avoiding a parent/child console race. The existing default-seat grant and 100 ms
respawn policy remain intact; the echo fixture selects its own keyboard service.

A no-input framebuffer test reproduced the old hidden/buried prompt. Corrected
initial and respawned prompts passed on one/four CPUs, with actual shell service
diagnostics, working input, and no `/etc/init/keyboard.jsonc` in the default
namespace. Delayed and failing required startup work were exercised on four
CPUs. See [evidence](../evidence/m13a/startup-service/README.md) and
[contracts](../../docs/M13a-IMPLEMENTATION.md). Independent review must verify
closure; this implementation does not close the finding unilaterally.

## Independent closure

The reviewer independently observed the initial and respawned prompt in actual one/four-CPU framebuffer captures without prior input. Delayed required work withheld shell launch; failed required work stopped startup without a shell. Prompt/cwd, immediate echo, wrapping and ordinary command/respawn checks passed.

See [M13a review](../../MILESTONE_REVIEW.md) and
[independent evidence](../evidence/m13a-review/README.md). Earlier open/submitted
statements above are historical; this closes this specific debt, not the remaining
milestone review or publication obligations.
