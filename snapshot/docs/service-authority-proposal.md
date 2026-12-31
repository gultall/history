# Service registration and delegated authority

**Design review closed. Approved for the second M38c implementation round.**
This round changes the authority contracts for system services, local power
requests, root remounting and installation. Its acceptance checks are part
of the [M38c milestone](../milestones/38/38c.md).

## Registration

Use the existing init service records for the following jobs. The same
supervisor owns child start, completion, backoff and stop for every record.

| Job | Activation and lifetime | Exit policy |
| --- | --- | --- |
| `crashd` | Start during normal system startup, with one instance per boot. | Respawn with backoff. |
| `runasd` | Start for each eligible admitted login. Stop on logout. | Respawn with backoff while that login is active. |
| `greeter` | Start one instance per trusted request for graphical sign-in, unlock or a credential prompt. Bind it to the seat and verification request. | Report completion to the requester. The sign-in policy owns retry and fallback. Cancel a prompt when its request or session ends. |
| `desktop-shell` | Start in the graphical session once its compositor can accept the private attachment. Stop when that session or compositor instance ends. | Respawn a retired shell while the same compositor instance is active. |
| `shell` | Keep the existing text-console registration. The maintenance path can select a protected shell record to run within the restricted maintenance session. | Preserve the existing text-console respawn and maintenance exit behavior. |
| `login-actions` | Start once per admitted login after its graphical desktop is ready. Run with that user's environment and session identity. Stop the runner and its remaining session-owned descendants at logout. | Run once. Record a failure without rerunning the job or ending the login. |

The compositor already has a configured executable. Keep its record and
make its readiness available to the other graphical jobs it coordinates.
Init retains sign-in, seat ownership, credential verification and the
decision to enter maintenance. For maintenance it obtains a restricted
session from the kernel before launching the configured shell.

### Configuration model

The registration table describes the policy shipped in service and target
records. Init implements how to start a child, observe completion, respawn
while the owning scope is active, resolve named grants and retire dependents.
The effective record selects which of those behaviors apply to each job.
For example, a login event can start both a respawning broker with its
scoped endpoint and a one-shot job that receives no broker authority.
Ending the login prevents either job from acquiring new authority in it.
A trusted protocol handler can authenticate the event and prepare the
endpoint. The launch path delegates it only when the effective record
requests it and the kernel authorizes it for that live scope.

The current format has a path, arguments, a start phase, an exit policy,
restart delay and named grants. Extend it with an instance scope, an
activation event and a way to wait for readiness within the same scope.
For example, `login-actions` uses login scope and the desktop-ready event
for that login. A greeter uses request scope and a trusted activation
that supplies the seat and a reference to the verification request.
Readiness comes from a trusted protocol signal and is tied to the
instance that produced it. The compositor's private attachment channel
can be available before it publishes its public desktop binding. The
desktop shell uses the first condition, and login actions use the second.

Use human-readable grant names in the `grants` list. An indivisible grant
such as `greeter-request` is expressed by its name alone. When a capability
supports selectable permissions, express each requested operation by name.
Init validates those names for the capability and translates them to native
rights bits internally. An unknown or inapplicable operation invalidates
the service record. Init receives or requests capabilities
from the kernel and delegates the named grants through its spawn
interface. A grant can resolve against the active boot, login, seat or
request. Resource-specific code creates or revokes the capability and
performs protocol handoffs, such as installing the private compositor
attachment. The supervisor works with the configured grants and
completion handles without dispatching on executable names.

For `system` and `session`, specify `operations` with `lookup`
(open existing names) and/or `publish` (create names). The diagnostic
`default-seat` subscription requires `consume` (read events) and permits
`output` (use the seat's output operations) alongside it.
The indivisible names are `default-console`, `crash-history-consumer`,
`runas-broker`, `greeter-request`, `desktop-shell-channel` and the
qualification-only `qualification-storage-fixture`. They take no
`operations` field. For example:

```jsonc
"grants": [
  { "name": "session", "operations": ["lookup", "publish"] },
  { "name": "default-console" }
]
```

The greeter grant selects the trusted seat and verifier protocol.
Its configured respawn delay applies after an unexpected failure. Init
retires the old verifier and seat ownership before a replacement launch.
Lock and credential requests recheck their lifetime during
backoff. Successful verification or approval, explicit cancellation and
session closure end the corresponding request. Sign-in and unlock retain
the bounded recovery budget that guards the seat after repeated failures.

Additional request jobs can use the same activation and run within the
request's restricted kernel session with no verifier or power grant.
Maintenance jobs start only after obtaining the restricted maintenance
session. A configured console grant selects the foreground shell.
The session supervisor retains its completion and any other selected
maintenance jobs until that session closes.

Use a versioned extension for scope, activation and readiness. Track
one-shot execution by scope identity so repeated readiness signals cannot
launch it twice.

Init discovers service records under `/etc/init/services` and
`/data/etc/init/services`. The sibling `targets` directories hold target
records in both trees. Check the machine file's boolean `override` key before merging.
The following rules apply to all service record versions.

| Machine file | Same filename in the OS directory | No matching OS file |
| --- | --- | --- |
| `override` absent or `false` | Ignore the machine file, log the collision and use the OS record. | Validate the machine file as a standalone service. |
| `"override": true` | Merge the machine fields over the OS record and validate the effective service. | Skip the machine file and log the missing base. |

An explicit override inherits omitted fields, including values introduced
by future OS updates. Arrays such as `args` and `grants` replace the
entire lower array when supplied. To disable a shipped service, use
`{"override": true, "enabled": false}`. An existing machine file containing
only `{"enabled": false}` now leaves the shipped service enabled if its
OS record enables it. Name the file and the required marker in the
collision diagnostic.

Administrators may override privileged service policy. The marker records
intent. A privileged override requires the same administrative protection
for its record and executable as the OS registration. Continue to enforce
the existing read-only system-volume policy. Updates can ship a new
executable under the protected system path without rebuilding the kernel.

Before an authority-bearing launch, resolve the executable from the
approved system namespace. Verify that unprivileged callers cannot
redirect any traversed binding or modify the executable in place. Load
the captured executable snapshot in the same spawn transaction that
installs the grants. A failed check or allocation aborts publication and
drops the grants. An ELF role note could declare the expected interface
and version for diagnostics. The protected registration and init's
explicit delegation confer authority.

### Targets and dependencies

A target names a state init is trying to reach within a particular boot,
login or request. Init selects targets in response to trusted events.
Multiple target instances can coexist, such as a boot target and a
graphical target for an admitted login. Use the existing service
lifecycle for individual members.

Keep these relationships explicit.

- `members` selects services or other targets to activate in the target's
  scope. A member starts once per instance even if several targets select
  it. Shared members remain active while another active target needs them.
- `ready_after` lists the readiness conditions required for the target to
  be ready. Other members can start independently and fail according to
  their own policy. The supervisor reports an unmet required condition
  on failure or timeout. Init's policy decides whether to retry or fall back.
- A service's `after` delays startup until its named readiness conditions
  hold for the matching instance. `binds_to` ties a running service's
  lifetime to a provider instance. If that provider retires, stop the
  dependent and wait for the replacement's readiness before starting it
  again, subject to the dependent's scope and restart policy.

For example, init activates the following target for an admitted login.
The compositor record is named `desktop` in this example.

```jsonc
// /etc/init/targets/graphical-session.jsonc
{
  "version": 2,
  "scope": "login",
  "members": ["desktop", "desktop-shell", "login-actions"],
  "ready_after": [{ "service": "desktop", "ready": "public-desktop" }]
}
```

`desktop-shell` waits for the compositor's private attachment channel and
binds to that compositor. `login-actions` waits for the graphical target's
public readiness and runs once per login. Target membership activates a
job without adding a readiness dependency, so the graphical target can
become ready before `login-actions` starts.

The optional login target `graphical-startup` is selected alongside
`graphical-session` when a login begins. Init releases that startup
selection on the first public desktop readiness from the live
compositor. A member still reachable through the session target keeps
its existing instance. A member whose last selection was released
retires through its completion handle. A running job's `after` edges
only gate its launch, while loss of a `binds_to` provider retires it.
A respawning job can start again only when its scope, membership and
bindings permit a new launch.

Start with a fixed set of trusted activation events and readiness
signals. Reject missing references, incompatible scopes and cycles in
activation or readiness dependencies when reading records. Require a
signal to match the live provider instance before it can satisfy a
dependency. On logout or loss of the signed-in compositor, close the
kernel login to new admissions before considering dependency restarts.
Invalidate pending starts, readiness signals and verification for that
generation. Retire all session members, including background jobs. Init
waits for verifier retirement and exclusive seat release before routing
input to the next sign-in greeter. Compositor failure does not count
toward the sign-in greeter's maintenance retry budget. If only the
desktop shell exits, replace it against the same live compositor.
A compositor and a legacy desktop client use the configured completion
policy. Loss of a signed-in compositor closes that login before any
restart could reuse it. A system desktop that reached readiness may
respawn while its scope stays open. Its version 2 record can optionally
limit replacements with `restart_limit`. The shipped record permits one
system-desktop replacement. The limit is inactive under other wait
policies, including when a retained override selects `once`.
The compositor role declares the fixed display, input and startup
protocol. The legacy client role only selects a readiness condition.
Request cancellation retires the request's jobs and invalidates its
pending starts and verification. A lock that preempts a credential
prompt suspends verification before handing the seat to the unlock UI.

Init can select a text-console target at boot. It can also select a
maintenance target after it obtains a restricted maintenance session
from the kernel. A target selects jobs. Session admission and grant
delegation use their own authorization checks.

## Kernel grants

Use kernel-checked capabilities bound to the launched process and its
lifetime. The default exec path starts without these grants. A narrowly
authorized command launch can install one under the rules below.
Descendants and IPC peers cannot inherit or receive these capabilities.
Scope each capability to the resources its recipient needs.

- Crashd gets the single boot-scoped consumer grant and access to its
  bounded crash-history slots. Close or revoke the grant when the consumer
  retires. Keep queue and journal ordering, retry and loss reporting.
  If the writer retires after durable commit but before acknowledgement,
  its replacement matches the queued head's boot and event IDs to the
  committed record and acknowledges that head exactly once.
- Runasd gets a per-login broker grant. Init publishes the client endpoint
  only when its broker is live. Preserve the kernel's checks on client
  identity, launch context, reservations, authentication and audit. On
  logout or broker failure, stop admission and revoke the incarnation
  before starting a replacement. On broker replacement within a live
  login, advance the verification epoch before reopening admission. A
  client whose child was published before the broker could reply can
  reconnect, authenticate and recover the original wait handle.
- The sign-in greeter gets a power request grant bound to its trusted
  pre-login session. On-demand greeters for unlock and credential prompts
  receive only the grants for those requests. The compositor gets a
  separate logout grant for its own signed-in session and uses the
  signed-in power policy below for shutdown and reboot.
- Bitblast starts through an ordinary command launch. It proposes a plan
  and executes the approved plan using the installer authority below.

### Command and qualification grants

- **`remount-root`.** Keep the existing one-use grant on the child
  published by the runas broker. Grant it only for the protected native
  `/bin/remount-root` snapshot after fresh verification from the machine
  owner's direct login with Administrator as the target. Keep the
  executable witness and its revalidation, the live-session check,
  atomic consumption at the remount operation, and audit correlation.
  Preserve the separate bootstrap authorization for live recovery.
- **Qualification storage probe.** Give the guest qualification launcher
  authority in the qualification image to provision a probe with the
  installer capability for its disposable fixture disk. The test uses
  the same native installer operations and checks reservation ownership,
  contention and stale requests. Enforce fixture scope before admitting
  the reservation. An out-of-scope disk returns EACCES. An authorized
  fixture that is already mounted returns EBUSY at the production
  reservation check. Use ordinary live
  installer behavior with this fixture-only provisioning mechanism.
  Production images exclude the provisioning mechanism.

### Process observation and End Process

Assign service roles and observation labels at trusted launch. Preserve
the process report's existing name-visibility rules. Resource Monitor
uses the trusted role to recognize the signed-in compositor even after a
binary update. A process named `compositor` by its caller receives the
ordinary application confirmation.

Permit an authorized caller to end the signed-in compositor, including
while it owns its input domain. This revises M38a's infrastructure
protection for that process. Preserve kernel protection for init and
kernel threads and the existing account and session authorization rules.
Use the same kernel policy for the advisory `can_terminate` report field
and the termination syscall. Recheck authority and the exact live target
when a termination request arrives.

When the user selects End Process for the signed-in compositor, Resource
Monitor asks “End the desktop compositor?” and explains “Ending this
process will sign you out and close the applications and background jobs
in this session. Unsaved work may be lost.” Default to Cancel. On
confirmation, submit the ordinary termination request for the selected PID.
Other authorized clients can use that syscall directly. For protected
init, explain why it must keep running and offer dismissal. Keep the
ordinary confirmation for applications.

Preserve startup-reporting permission independently of termination and
observation roles. Crashd and runasd remain ineligible to report boot
progress. Review the remaining ELF identity checks and remove the embedded
table after its last caller has migrated.

### Local power acquisition

Allow direct principal-based
requests for shutdown and reboot. This supersedes the executable-based
acquisition rule from M32a and M37a when implemented. Keep `shutdown`
and `reboot` as ordinary clients of the same interface available to
other applications. Scripts and background jobs can continue to invoke
either command. The kernel can remove both embedded command ELFs.
[M32a local power policy](M32-DESIGN.md#local-power-permission) ·
[M37a authority matrix](M37a-DESIGN.md) ·
[Current power ABI](SYSCALLS.md#call-54-local-power-and-logout-m32a)

Allow any process in an active local graphical login on installed or
live media to request shutdown or reboot when its kernel-authenticated
effective principal has permission for the action. Default to both
permissions for every signed-in local user. A caller without an
authenticated, enabled effective user principal is ineligible. Check a
delegated process against its own effective principal and the active
origin login generation. The origin user's identity alone confers no
permission. The compositor uses the same signed-in authorization path.

The trusted pre-login sign-in greeter gets its separate scoped grant.
Unlock and credential prompts, maintenance, recovery, and processes
outside an eligible local session cannot request power. Locking a login
keeps its existing background jobs in that login. Preserve the M56a
boundary so a future per-process restriction can deny both power
authority acquisition and use, including across delegation and in
descendants. [M56a sandbox gate](../milestones/56/56a.md)

At queue admission and acceptance, check the caller's authority for the
requested action, caller liveness and the live session generation.
Keep acceptance and logout ordered by the same session state. Logout
that wins cancels the queued request before any transition. Acceptance
that wins holds the session power fence through preflight. On a flush
preflight failure, return the storage error to the caller, release
the fences and leave the session usable.

### Installer approval and reservations

The founder revised the M38c confirmation workflow after the ThinkPad
fresh-install test. Bitblast displays the final plan in its installer
window. The operator's single confirmation there authorizes that plan.
Bitblast proceeds directly to visible installation progress, or displays
the failure and any changes already made. Canceling before confirmation
leaves the target disks untouched.

Bitblast captures the reviewed plan when the operator acknowledges the
layout, before enabling **Install Gultall**. Dropping the acknowledgement
or closing the window releases the capture. The ordinary command launch
admits the packaged native `/bin/bitblast` snapshot from the read-only
system volume in a signed-in live session. The process and its threads
can confirm their own plan. Descendants and unrelated processes cannot
confirm it or use its reservations.

The kernel captures an immutable plan. It binds the
recipient process and live session to the complete set of participating
disk identities and attachment incarnations, their reviewed revisions,
the install mode, the exact GPT edits, and the partition identities,
extents and roles for EFI, root, fresh data and retained data. The review
shows which volumes will be formatted or retained and what partition
table changes will affect each disk. Authorize GPT writes by the
approved edit on the whole disk, including its primary and backup GPT
metadata and the protective MBR when initialization requires it.
The kernel issues an approval for one reservation attempt using that
snapshot. Each
reservation must match its approved disk and plan entry, including the
distinction between fresh and retained data. A changed plan or media
incarnation needs fresh review.

Keep the existing per-open reservations and their disk exclusion.
Attach each successful reservation to the same approval and leave it
provisional until every participating disk is reserved. While all
reservations are held, inspect and seal any retained data using the
existing read-only path. The kernel enables writes only after every
reservation is live, the reviewed revisions still match, and retained
data validation has succeeded. This check covers the first GPT write.
Later writes still require the complete reservation set and the expected
revisions, including revisions advanced by approved installer operations.
Closing a required open, replacing a participating disk, or ending the
session or recipient process invalidates further writes. Preserve the
existing mounted-media, boot-disk and ESP protections.

If any reservation or pre-write check fails, invalidate that approval
and release every reservation acquired for the attempt. The operator
can review the plan again and retry. Failures after writes begin use
the existing partial-installation recovery rules. Keep affected
reservations until admitted I/O quiesces.

[Review screen](../payloads/bitblast.rs#L530) ·
[Execution order](../payloads/bitblast/execute.rs#L362) ·
[Installation ABI](SYSCALLS.md#native-block-device-ioctls-37-m29d)

## Acceptance checks

Load a standalone machine service. Verify an unmarked collision logs the
filename and runs the shipped service, including with a legacy disable-only
file. Verify a marked disable suppresses launch and a marked override with
no base is skipped with a diagnostic. Across an OS update, check that a
marked override inherits a changed grant list when it omits `grants`, and
receives only its own list when it supplies one.

In Resource Monitor, cancel the compositor warning and verify that an open
application and background job continue in the same login. Confirm the
warning and verify both retire and sign-in returns. Check that protected
init gets an explanation, an ordinary same-account application named
`compositor` gets the ordinary confirmation, and an unauthorized direct
termination request gets EACCES. Verify the reported `can_terminate` value
agrees with kernel policy for each target. While boot progress reports are
still accepted from an authorized reporter, verify the kernel rejects
reports from crashd and runasd.

Start the registered jobs through configuration and exercise their
restart, completion and teardown policies. Exercise sign-in, unlock and
credential prompts through the same registered greeter, including canceled
requests and greeter failure. Retire the desktop shell and observe one
replacement in the same login against the same compositor. In a separate
run, retire the compositor during a credential prompt with a background
job alive. Verify the job retires, the old verification result is rejected,
no dependent restarts in the closed login, and only the new sign-in
greeter receives the next keystroke. Verify one execution of login actions after readiness
for each login, no repeat on duplicate readiness, and cancellation on
logout. Check rejection of missing dependencies and cycles, readiness
from a retired provider, and target teardown with a shared member.
Verify that maintenance still requires a restricted session and
that the ordinary text shell still respawns. Keep a service
working after an approved compatible binary replacement with the same
kernel. Verify that a home-directory copy, a self-declared ELF role,
an unprivileged override and a redirected path cannot acquire a
privileged launch grant. Race service stop,
replacement and logout against admitted work. Verify OOM cleanup and
stable handle counts.

Retire crashd after a durable slot write and before queue acknowledgement.
After supervisor replacement, require one durable record for that event
and delivery of the next queued event. Retire runasd after a child is
published and before the client receives its reply. Reconnect through
the replacement endpoint, reject verification from the retired broker,
and recover the original child's wait handle and exit status. Require a
single execution and one audit history correlated to the original launch.

Launch Bitblast normally. Exercise a fresh install and a keep-data reinstall.
Verify that canceling the in-window review preserves the disks and that a
single confirmation there proceeds to installation without another prompt.
Review a split keep-data install with EFI
and root on one disk and retained data on another. In separate runs,
after confirmation, change the data role to fresh, replace the second
disk, and make the second reservation busy after the first succeeds.
Each attempt must require fresh approval or fail before either disk
changes. Check both disks' bytes and confirm that every reservation the
failed attempt acquired is released. Retry normally and boot the result
with the retained data UUID and contents intact. Separately verify that
a closed live session and an unrelated process cannot use the approval.
Repeat native installer data-preservation and boot checks on the
supported media. Verify both local power commands
through the normal launch path, including background invocation. Run
the same direct client from an ordinary local login, a delegated child
in that login, and maintenance. Expect admission in the first two for
a permitted effective principal and EACCES in maintenance. Run the
direct client in an installed session and a signed-in live session.
Also verify denial for an ineligible effective principal and for a
caller in an unlock or credential prompt. Exercise sign-in power
requests and compositor logout through their separate grants.
Verify both orderings of a queued power
request and logout. When logout wins, require cancellation and no
machine transition. When acceptance wins, require logout to report
EBUSY while the attempt is fenced. Inject a storage flush preflight
failure and verify the caller receives the error and the session
remains usable. Verify the remount command's fresh verification,
one-use consumption and audit.
Run the guest probe with a grant for its disposable fixture. Require EACCES
for an out-of-scope disk and EBUSY for the same otherwise eligible fixture
when mounted. Verify neither denial changes the disk. With the fixture
unmounted, exercise stale revision, second-open contention, release by a
nonowner and successful reservation after the owning open closes. On the
production live image, exercise the provisioning request as an ordinary
process and verify it cannot acquire the grant. Verify the fixture issuer
is absent from the production build. Remove the
retired ELF references and verify their absence from the kernel. Edit
one migrated command and one migrated service, verify both changes in
the rebuilt image, and verify Cargo reused the kernel in each rebuild.
