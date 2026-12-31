# SHELL-003: shell is launched by the keyboard.jsonc service

Status: resolved by independent M13a review (2026-11-15), implementation through
`5ec96c1e5dc22093877bcda4cc46f3652609fa05`.
Subsystem: init service configuration and shell startup documentation/tests.

The default shell is currently selected by `config/init/keyboard.jsonc`, packaged
as `/etc/init/keyboard.jsonc`. Reusing the keyboard service identity for the shell
misrepresents the service and leaves startup diagnostics/configuration confusing.
The founder requires this to be corrected within M13a. This debt record does not
rename or change the service now.

**Deadline: resolved before M13a (Initial interactive shell) acceptance.**

Closure requires launching the default shell through an appropriately named shell
service configuration and identity, updating affected documentation and test
fixtures consistently. Verify actual init launch, default-seat consumption grant,
delayed respawn, and service diagnostics under that identity. Preserve the
standalone keyboard echo application's explicit regression fixture; avoid duplicate
default shell launches or stale keyboard-named shell configuration in the image.
Independent review verifies closure.

Recorded at the founder's explicit request. Do not fix as part of this debt-only
change; implementation is deferred to subsequent work.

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

The reviewer independently verified one/four-CPU launch and delayed respawn under service=shell with /etc/init/shell.jsonc, successful seat consumption, and absence of /etc/init/keyboard.jsonc in the default namespace. The explicit two-keyboard echo fixture passed on four CPUs. No duplicate default shell or new grant authority was introduced.

See [M13a review](../../MILESTONE_REVIEW.md) and
[independent evidence](../evidence/m13a-review/README.md). Earlier open/submitted
statements above are historical; this closes this specific debt, not the remaining
milestone review or publication obligations.
