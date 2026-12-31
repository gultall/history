# AUTH-001 · Administrator authority includes machine-owner authority

**Resolved in independent [M42a review](../../MILESTONE_REVIEW.md).** Installed
administration now admits both the direct machine owner and effective
Administrator. Direct Administrator verifies its own credential and delegated
Administrator verifies the originating login through the trusted prompt when
fresh authentication is required. Independent installed tests covered account
and tag changes, sign-in settings, policy, audit, remount, clock and power
authority, ordinary denials and audit attribution.
[Current contract](../../docs/M42a-IMPLEMENTATION.md#machine-administration) ·
[Installed qualification](../../tools/qualify_m42a_administration.py)

## Original finding and closure requirements

Administrator must be able to perform every administrative operation
available to the designated machine owner. Administrator may have additional
privileges. The owner designation identifies an account and gives it a set of
administrative grants. It must never give the owner exclusive authority over
an operation that Administrator cannot perform under equivalent conditions.

The M37a policy currently reserves account enrollment and retirement, tag and
membership changes, automatic-login settings, Administrator sign-in settings,
and delegation policy for a directly signed-in machine owner. For example,
`runas Administrator tag add foo` can launch `tag` successfully and still
return `EACCES` from the account service on an installed system. Administrator's
filesystem privileges do not satisfy the service's direct-owner check.
[Current authorization policy](../../docs/M37a-DESIGN.md#authorization-across-a-delegated-launch) ·
[Account service](../../payloads/init/account_admin.rs) ·
[Direct-owner check](../../payloads/init/login.rs)

Review every machine-owner authorization gate across the kernel, services,
and user-facing commands. Give authenticated Administrator authority wherever
the machine owner has it. Define admission and reauthentication requirements
for direct and delegated Administrator sessions, and carry the corresponding
updates through the design, code, and command documentation. Preserve the
operation's state checks, audit requirements, and credential protections.

Qualify every owner operation under both principals on an installed system.
Include `runas Administrator tag add foo`, tag membership changes, Administrator
sign-in settings, and delegation policy. Verify ordinary users without the
required grant remain denied.
