# M37a design — Administrator and runas

**Approved by the founder on 2026-11-29. Ready for implementation.**

[M42a extends the installed machine-owner authorization policy](M42a-IMPLEMENTATION.md#machine-administration)
to direct and delegated Administrator. This document records the M37a design.

M37a lets a signed-in user launch one program as another account. The desktop and invoking shell keep their current identity. The agreed authentication scope is one terminal. The shipping policy allows delegation to Administrator independently of direct Administrator sign-in.

## Administrator on an installed machine

The installation reserves the Administrator name, local ordinal and account UUID. Direct sign-in starts disabled, with no usable password verifier. The install policy lets the designated machine owner run a program as Administrator from their own active local login after verifying the owner's password. This works before anyone sets an Administrator password. The owner can therefore install a machine-wide launcher without opening a second desktop or enabling another password at the greeter.

In account management, the directly signed-in owner selects **Enable Administrator sign-in**, verifies their own password, and sets the initial Administrator password. Init validates the home bound during first provisioning and publishes the verifier and sign-in state together. First provisioning also gives a delegated process a valid home while direct sign-in is disabled. Disabling sign-in clears the verifier, closes new direct admissions and retires any existing direct Administrator session through normal session teardown. Administrator processes delegated from another login continue with that login. Future delegated launches follow the current policy. Administrator remains ineligible for automatic login. Delegation is controlled separately by the runas policy. The UI should show both settings.

This refines M32's disabled-account rule specifically for the built-in Administrator. A delegated process runs in the originating login session under a new effective identity. Removed or disabled ordinary accounts remain ineligible targets. [M32 account and session design](M32-DESIGN.md) · [M33 account identity and home binding](M33-DESIGN.md#accounts-and-commands)

## Administrative authority

Administrator has a reserved identity and a reproducible set of grants. Give the built-in account machine-wide file administration on the installed data volume, including traversal of private homes and creation, replacement and removal of entries under service and machine directories. Check the relevant grant at the filesystem operation, including through public aliases such as /usr/local. Another principal with the same grant receives the same file authority. The owner's ordinary processes continue to use their existing ACLs and account-management grants.

The protected account database, launch policy and audit store require service-mediated changes, including protection against replacement through their parent directories. This qualifies the broad data-volume access described in the filesystem layout. The file grant includes persistent service definitions and overrides under `/data/etc/init`. At boot init validates the effective definitions and starts services with the grants their configuration permits. Keep init's runtime service creation, system-root remount, raw-device access and M58a maintenance admission separately authorized. M37a defers the optional secondary-volume recovery override. Ordinary secondary mounts continue to enforce stored ACLs. [Filesystem layout](fs_layout.md) · [M37a scope](../milestones/37/37a.md)

## Authorization across a delegated launch

Today the kernel login session holds one account, home and tag snapshot. Init's account worker captures the login account and owner flag once, and the account protocol trusts endpoint scope. M37a must migrate these consumers before enabling the first delegated spawn. Review each kernel authorization check and each session-directory service that acts for a client, including existing request opcodes. [Kernel login session](../kernel/src/login.rs) · [Account worker](../payloads/init/account_admin.rs) · [Directory and account ABI](SYSCALLS.md)

Each process carries a kernel-authenticated effective principal with its account ordinal, UUID, validated home binding and reference to that account's current authorization state. Direct login initializes it from the admitted account. Ordinary spawn inherits it. Delegated spawn installs the target credentials on the child before publication and records the transition in its ancestry. The parent and siblings retain their credentials. Task credentials in Linux give a precedent for identifying the subject of an operation. [Linux task credentials](https://docs.kernel.org/security/credentials.html#task-credentials)

| Decision | Authority used at admission |
| --- | --- |
| Desktop, seat, terminal and session-scoped directory lifetime | Origin session generation. Lock and logout apply to the desktop and all its members, including delegated descendants. Preserve existing caller and trusted-image checks for requesting logout or power. |
| File operations and home access | Effective principal of the process performing the operation. Use its validated home for private-home traversal and its UUID for ownership on creation. Derive the child's initial working directory and home environment from that binding. |
| Password change, tag lookup, and delegated launch | Kernel-authenticated sender of this request. A password change verifies and updates that sender's account. Delegation uses the sender's effective UUID and transition history. |
| Enrollment, retirement, tag or membership edits, automatic-login settings, Administrator sign-in settings and delegation policy | Require a direct login of the designated owner in the active installed session. Verify effective owner UUID, origin and absence of a delegated hop on every request. Apply each operation's existing or specified reauthentication requirement. Maintenance retains its separate recovery handler. |
| Other protected services and system permissions | Evaluate the operation's grant for the effective caller, together with any required trusted image, service identity, handle rights or active-session eligibility. Recompute permissions at a transition. |

Extend the service receive ABI to bind kernel-authenticated sender credentials and origin/transition context to the individual queued message at send time. Carry that binding through asynchronous work to the final admission check. A directory lookup, inherited or transferred endpoint, reply handle, and owner-only endpoint publication all require the same receiver-side authorization on use. Reject privileged requests missing authenticated sender context. Revalidate mutable eligibility when committing queued work.

For path resolution, exec, open, enumeration, inode I/O and mutations, use the effective account's live tag membership. Publish membership updates by account UUID across all its processes. Order the final handle-rights, ACL, home-boundary and membership check against publication. Retry admission if the relevant generation changed during the check. A successful revocation applies to the next operation on a retained or transferred descriptor, including one opened by a different principal. Work admitted before publication may finish. [M33 operation admission](M33-DESIGN.md)

Serialize account retirement with direct and delegated admission. Reserve the target UUID before accepting a pending admission, then convert that reservation to a live reference when publishing the child. Release the reservation on every failed or canceled path and track inheriting descendants until retirement. Reject removal as busy while any direct login, pending admission or live process uses that account. If retirement wins the race, subsequent admission observes the tombstone. Existing protections for the owner and Administrator still apply. [M33 removal contract](M33-DESIGN.md#accounts-and-commands)

The broker's target selector is a canonical account name. The kernel reads the protected account and tag stores, checks the home binding, and returns the UUID and a session-local reservation. Verifiers stay in the protected store. The account worker brackets its tag update while it selects affected live principals, replaces the tag store and publishes new memberships. A new reservation links before that scan or retries against the new store.

## Launch path

Init starts a separate Rust `/usr/libexec/runasd` process when it admits an installed login and publishes the broker's send endpoint in the session directory. Manual and automatic login use the same admission path. Each invocation of `/bin/runas` connects to that endpoint. The account-management worker retains enrollment, retirement, password and policy edits. Broker startup failure leaves delegation unavailable for that session. At logout init closes broker admission and waits for the daemon to retire before the next login. Pending verifications, timeout entries and unpublished reservations die with the broker incarnation.

Live images also ship a bound Administrator home, a disabled direct
Administrator login, and a five-minute timeout rule for the direct live
`user` account. Its initial password is the public live password. The
kernel admits live delegation only when the mounted data partition matches
the pairing stored in the boot image. This keeps the live delegation policy
and audit journal on the paired data volume. Bitblast's installed archive
has its own provisioning path.

On installed and paired live images, the directly signed-in owner can
authorize `runas Administrator /bin/remount-root`. This command must be
permitted by the delegation policy and always requires a new trusted password
comparison. The kernel checks the machine owner and the protected native
executable witness and grants that process one remount attempt. Administrator
can edit system files and ACLs while the root volume is writable. Reboot
returns the volume to read-only. The launch journal records authorization and
publication, and the kernel reports the remount result with its request ID.

Init supervises the daemon's completion and replaces a retired instance with a new authenticated endpoint. The private prompt grants stay with the login's seat worker across that replacement. The verification epoch advances before admission reopens. A client reopening the directory can recover the original wait handle from a committed launch in the same boot using its authenticated process identity.

Executable capture uses the broker's scoped receive grant and a target reservation in the same login. Lookup runs with the live caller's namespace and permissions. Execute and interpreter access run with the target's effective principal, including its current tags. The daemon can revalidate the resulting private witness while the sender and scope are live.

Final publication checks the membership generation sampled before executable revalidation. The shared login lock orders runnable insertion against the account writer's tag update. A pending or intervening update invalidates the attempt. Native file reads run outside the login lock.

Executable revalidation samples the native filesystem instances consulted by lookup and access checks, the mount topology, and the caller's working directory for a relative path. Publication checks and pins those revisions through runnable insertion. Native mutation markers cover the visible updates, including partial failure, without holding an I/O lock at publication. An in-progress or intervening mutation on a consulted instance can make admission stale even when the executable's bytes are identical. Other filesystem instances can continue mutating.

A brokered script runs the captured native ELF interpreter. Its script
argument is `/dev/fd/runas-script`, a read-only file open resolved by the
interpreter's filesystem context. The kernel retains the captured bytes for
the interpreter and its existing opens. Other processes and newly spawned
descendants receive no such path binding. The interpreter receives the
ordinary optional shebang word and the caller's argument tail. Its
standard streams remain those of the invoking client. Policy and audit
continue to identify the requested source pathname.

Init grants the daemon only the authority needed for that login. The grant set covers authenticated request receive, live sender and target queries and reservations, reads of policy and nonsecret account metadata, the private prompt interface, protected launch-audit I/O, and brokered spawn. Account mutations and the verifier store remain with the account service. The daemon has no bootstrap identity, desktop input lease, or install and power authority. Session-scoped broker authority is tied to the daemon and is neither transferable through IPC nor inherited by its children. The public directory publishes only SEND on the request endpoint. Service creation selects the packaged Rust image from the read-only system root.

1. An ordinary client invokes `runas TARGET PROGRAM [ARG ...]`. It submits the target, executable and arguments to `runasd`. The same operation will serve graphical Run As in M42d.
2. The service obtains the effective caller, originating login, transition history, session and terminal instance from trusted state. It resolves the target against the account store and the executable against policy. A client-supplied UUID, environment variable, terminal name or process ID cannot establish the caller's authority.
3. The service applies the matching rule and, when needed, requests the effective caller's password through a trusted prompt identifying the caller, target and executable. Reuse init's verifier and retry throttling. Bind the result to this request and recheck the live session, accounts, executable and policy generation before admitting the launch.
4. A restricted kernel spawn operation starts the authorized executable as the target and attaches the process to the originating session's lifetime. Only the trusted service can request this transition. Recompute grants for the target, set its home and login environment, and attach the child to the invoking job as specified below. Exclude privileged handles and caller-controlled startup hooks from the launch context. Descendants inherit the new effective identity and transition history. Logout retires them with the session.

## Command lifetime, job control and desktop access

The invoking shell launches /bin/runas through its ordinary command or pipeline path. The client remains the shell's child (or a pipeline stage) and waits for the target. `runasd` brokers admission. A successful spawn acknowledges only that the program started. The client returns the target's exit code on normal exit, including nonzero codes, and maps abnormal completion using the shell's existing wait-status convention. Admission or exec failure reports a diagnostic and a failing command status. A foreground shell returns to its prompt on a quiescent stop or command completion. For a pipeline, the shell's existing last-stage status rule still applies. [Shell foreground wait](../payloads/shell/session.rs) · [Shell command contract](../payloads/commands/definitions/shell.md)

An interactive shell launched with the borrowed console can run foreground commands and pipelines with the same lease. The outer lending shell owns job control. The borrowed shell's input grant permits reading and the console query confirms it lacks lending authority.

Extend brokered spawn to derive a one-use launch context from the authenticated requesting process. At publication, link the target to the same cancellation and stop domain as the client and bind its console to the invoking job's current borrower route. Preserve foreground, background and suspended state. The invoking shell retains its lender-owned controller and its existing wait, stop, foreground and background operations. `runasd` runs outside the invoking job. The waiting client consumes no terminal input while the target runs. Where the invocation has no console job, preserve its stream and completion contract without manufacturing a foreground lease. [Console job launch and controller ABI](SYSCALLS.md#m31c-console-job-launch)

Order publication against stop, interrupt, client exit, job closure and session teardown. If stop wins while admission is pending, cancel the uncommitted launch before reporting the job quiescent. An already published target stops with the client and resumes through the same controller. Foreground resume restores its route, while background resume preserves the existing input restriction. Interrupt or loss of the waiting client cancels pending verification and retires any still-running target and its delegated descendants. Tie that lifetime to the client in the kernel from publication, including the interval before a spawn reply is received. If a reply is lost while the client is alive, it reattaches to the same request and waits for its original completion as described below. Client death still cancels the job. Cancellation cannot undo work the target already performed. Job cancellation and session teardown must finish retiring delegated work before the shell observes the job as finished. A stopped job retains its completion for the eventual wait.

Give the target the client's actual stdin, stdout and stderr bindings after shell redirections, preserving pipe ends, file offsets, direction and rights. Close transient broker copies once installed so that pipeline EOF and broken-pipe behavior work normally. The shell opens redirection paths under its own credentials before the launch. Subsequent file I/O on an inherited or redirected handle checks the target's effective authority under M33. An unredirected interactive stream follows the job's console lease. Password collection always uses init's confined handoff. Start the program in the target's validated home with HOME set to that home. Relative target file arguments resolve there. Shell redirections still resolve in the invoking shell's working directory.

A CLI-launched graphical application joins the origin desktop as a session member. Supply the startup layout expected by `application_directory`. With zero explicit application grants, the target obtains a LOOKUP-only session directory via LOGIN_LOOKUP_DIRECTORY. If the launch supplies explicit grants, slot zero must be that directory with LOOKUP only. Keep stream bindings in their designated startup fields. Editor can then look up and connect to the session compositor and save through its own effective filesystem credentials. Directory publication, compositor management and the shell's controller stay with their existing owners. The same waiting client reports completion when Editor closes. M37a covers this CLI entry point. The Menu and shortcut Run As action belongs to M42d. [Application directory lookup](../payloads/desktop.rs) · [Editor startup](../payloads/editor.rs) · [M42d scope](../milestones/42/42d.md)

## Machine policy

The machine policy file is `/data/state/runas.jsonc`. The directly signed-in machine owner submits edits through account management after fresh password verification. The service validates and atomically replaces the complete policy. A validated empty rules array durably revokes all delegation. Report a successful edit only after the replacement contents and directory entry are durable.

The direct owner uses `administrator sign-in` for sign-in state and
`administrator runas` for delegation controls. The account worker services
`policy get FILE` using the protected policy reader and returns the stored
bytes through a private, single-message carrier. The command opens the
destination under the requesting caller's ordinary filesystem rights.
`policy set FILE` uses the same validated replacement and password check
as the original command.

The kernel orders policy replacement against child publication with a boot-local generation. The account writer advances it and suspends admissions after staging the replacement and before publishing the name. A confirmed durable rename reopens admission at the advanced generation. An uncertain rename keeps admission suspended until a new confirmed replacement or native recovery at reboot. Validation and staging failures leave the existing generation in force. `runasd` samples the generation with the policy bytes and presents it again at publication. No policy lock spans disk I/O.

The example uses illustrative UUIDs. Installation writes the actual UUIDs.

```jsonc
{
  "version": 1,
  "require_persistent_audit": false,
  "rules": [
    {
      "identity": "b65b7709-26cc-43b8-92d1-529e1cc62538", // machine owner
      "target": "d4d19131-62f6-44fe-be30-8adca0cd7628",   // Administrator
      "action": "*",
      "require_direct_login": true,
      "authentication": "timeout",
      "timeout_seconds": 300
    }
  ]
}
```

`require_persistent_audit` is an optional top-level boolean. It defaults to
false for both existing and new policies. The direct machine owner can enable
it with the protected policy replacement command described above.

| Field | Meaning |
| --- | --- |
| `identity` | Effective caller's account UUID, or `"*"` for any eligible human account in an active local login session. |
| `target` | One exact target account UUID. |
| `action` | `"*"` for any program or an absolute path to one protected executable. Bind the authorization to the image actually launched. Reject a narrow rule if the caller can replace the executable or redirect its path. Arguments are unrestricted. A shell, interpreter, or editor with shell escapes grants the corresponding ability to run other code. |
| `require_direct_login` | Defaults to false. When true, the caller must belong to its own direct login with no intervening identity transition, including a round trip back to the original UUID. |
| `authentication` | `"always"` requires a fresh password check. `"never"` waives the check. `"timeout"` permits reuse as described below. |
| `timeout_seconds` | Required integer from 1 through 3600 seconds inclusive for `"timeout"`. Reject this field on other modes. |

Rules grant access. An empty rule list or no matching rule denies the request. Apply the direct-login condition while matching. Across matches, require the strictest authentication mode in the order always, timeout, never. Among timeout matches use the shortest duration. Rule order has no effect. A broad grant cannot express an exclusion for one user or program. Reject unknown fields, duplicate keys and invalid values before publishing an edit. A rejected edit leaves the current policy in force.

## First provisioning and recovery

Use the protected account database as the durable witness for first provisioning. The M37a account header revision 3 adds a checksummed provisioning version (initially 1) and phase, either pending or ready. Preserve the M33 records and their UUIDs. A pending header and its records form the intent. They identify the data partition, designated owner and reserved Administrator, and pin the version of the initial policy to generate. All account writers must preserve these fields. A valid M33 revision 2 header is the only supported legacy starting state. A missing database, unknown revision, corrupt header or missing policy alone cannot establish eligibility for first provisioning. [Account codec](../core/src/account.rs) · [M33 durable enrollment](M33-DESIGN.md#protected-store-and-publication)

Revision 3 preserves the first 36 bytes of the revision 2 header, changing
the format word at offset 8 to 3. The little-endian u32 at offset 36 is the
provisioning version and the u32 at offset 40 is the phase (1 pending, 2 ready).
The CRC32C at offset 44 covers bytes 0 through 43. The first unchanged
132-byte account record begins at offset 48. Revision 2 retains its 40-byte
header and starts its first record at offset 40.

Run the following steps under init's exclusive account mutation authority on the first detached installed boot, before opening delegation or admitting policy edits. Use the same path for a fresh account installation. Recover any existing M33 enrollment intent first. Each numbered write must reach stable storage before advancing. For a file replacement this includes the complete new contents and the journaled rename in the parent directory. For a created home it includes its directory entry, inode, ownership and ACL. After an uncertain commit, recover the filesystem and read back the durable state before retrying.

| Durable state at boot | Next action and permitted recovery |
| --- | --- |
| Valid revision 2, no M37a policy | Validate the partition, account records, owner and reserved UUID, and any existing home binding. Reject an unexpected policy or a preexisting directory at an unbound Administrator home path before migration. Atomically replace the account database with revision 3, version 1 pending, preserving all records. This write precedes home creation and policy creation. |
| Pending, Administrator home unbound | Init requests creation or recovery of the single reserved home. Flush and validate the home, then atomically commit the same reserved record bound to the returned inode and generation. A crash after directory creation resumes by validating that same home. Keep the existing UUID, verifier and sign-in state. |
| Pending, Administrator home bound | Validate the recorded binding. Generate the version 1 initial policy deterministically from the recorded owner and Administrator UUIDs. Publish it durably at the policy path with create-if-absent semantics. If already present, require the exact expected contents and protected file metadata. A mismatch requires repair. After confirming durability, atomically publish the same database with phase ready. |
| Ready | Load and validate the owner's current policy, including an empty rule list. Missing, malformed or unprotected policy denies delegation pending direct-owner repair. Repair publishes an explicitly supplied policy while keeping the ready marker. Ready never transitions back to pending. |

Reject inconsistent phase/record combinations, binding mismatches, or a policy present in the unbound pending phase. Keep delegation closed throughout recovery. A valid pending intent permits only the writes for its phase. A newer implementation resuming version 1 uses the version 1 policy template. The ready commit is the earliest point at which a policy edit or delegated launch can succeed.

During uninterrupted first provisioning, init pins the protected revision 3
inode it just published. Its binding update journals the checksummed reserved
record in one synchronous write. The ready update journals the checksummed
header in another. Both fixed ranges fit in the first ext4 block, so each
checkpoint keeps its existing recovery boundary without replacing the
database inode or rewriting ordinary account records. A boot resuming an
existing pending witness uses the reserved-stage replacement path.

Extend the bootstrap-init-only home provisioning ABI with a reserved-record variant. Today's operation 11 accepts ordinary IDs only. Init must first verify the exact Administrator record in the pending account database on the active data partition. Bind the reserved request to that partition, ordinal 1, canonical name, and the UUID from that record. Permit creation only for its unbound home. On replay validate the direct directory, private mode, local owner and native ACL owner UUID. Once recorded, require the same inode and generation. Reject collisions, aliases and wrong UUIDs without changing the existing directory. Keep ordinary enrollment and its existing intent format intact. [Provisioning restriction](../kernel/src/login.rs) · [Existing recovery path](../payloads/init/account_admin.rs)

Keep-data inspection remains read-only. Accept a valid legacy revision 2 volume for migration on detached boot, or a ready volume with valid bindings and policy (including empty). Refuse pending enrollment or provisioning, invalid bindings and inconsistent ready state before target writes. A successful keep-data reinstall preserves the retained partition byte for byte. Bitblast neither creates the home nor seeds or repairs policy during inspection or reinstall. [Installer account inspection](../kernel/src/block/admin/install/accounts.rs) · [M33 retained-data contract](M33-DESIGN.md)

## Password prompt and pending verification

Init owns credential collection and verification. `runasd` submits one immutable launch request to init's seat handoff with its preallocated launch request ID, origin session, authenticated caller UUID, target UUID and resolved executable identity. Init supplies the corresponding display names and executable path to a confined prompt. The prompt identifies whose password is required and what it will authorize. On Alice's desktop a shell running as Bob prompts for Bob's password. Init resolves Bob's current verifier from the protected store. It returns a single-use verification result bound to the launch and its live generations. Passwords and verifier data stay within init's credential handoff. Unlock uses a separate request purpose and continues to verify Alice.

The prompt uses the absolute VFS location from the same witness that owns
the executable snapshot. This uses the resolved membership chain, including
mounts and symlink traversal, and identifies the script source for a brokered
script. The private handoff carries counted bytes, which the greeter escapes
for display. Revalidation compares the captured location and pins the native
ancestor revisions through publication alongside the existing binding and
byte checks. Policy selection and audit still use the selected request pathname.

Reuse M34d's exclusive seat and display handoff. Park desktop input, conceal the desktop, suspend its seat subscription and discard queued events before granting the confined prompt its own display and input subscription. Keep ordinary Terminal and text-console input suspended during entry. The helper returns the password only through its request-private sensitive channel. Init scrubs credential buffers, closes the helper and its grants, drains input and suppresses held keys before restoring the desktop. Lock takes precedence over a launch prompt and proceeds directly to the locked handoff. A missing trusted prompt fails the request. [M34d handoff and verifier](M34d-IMPLEMENTATION.md) · [Unlock ABI](SYSCALLS.md) · [Windows secure desktop precedent](https://learn.microsoft.com/en-us/windows/security/application-security/application-control/user-account-control/how-it-works#securing-the-elevation-prompt)

Give every pending verification a single-use request record with a monotonic deadline. The deadline is two minutes from request acceptance, including prompt setup, entry, hashing and admission. It is independent of the five-minute reuse window. Cancellation, requester exit, loss of the handoff or deadline expiry consumes the request. An expired prompt closes and the user can submit a new command. Run hashing outside admission locks so lock, terminal teardown and forget can invalidate an in-flight comparison immediately.

## Per-terminal authentication

Use a fixed interval measured by the service's monotonic clock. With the shipped five-minute default, verification at 10:00 covers a matching launch at 10:03 and expires at 10:05 regardless of activity. Every invocation checks authorization. Cache only successful timeout verification, keyed to the terminal instance, session generation, caller, target, transition context and matching rule set in the current policy generation. Always and never rules neither create nor extend a cache entry.

Define a terminal instance by the kernel-owned virtual-console object bound to the sending process and a lifetime generation that changes on closure or replacement. Resolve it from trusted console state for the individual request. Descendant shells in the same terminal share that instance. A reused window title, device name, PID or numeric handle cannot recreate it. Only init's verifier can establish reusable verification. On every reuse, check the live terminal binding and the full cache key. A client without a trusted terminal binding needs fresh verification for each timeout launch. [Kernel console bindings](../kernel/src/console_session.rs) · [OpenBSD terminal verification precedent](https://man.openbsd.org/tty.4#TIOCSETVERAUTH)

Track a revocation generation for the session and each terminal context. At the start of lock, invalidate every pending request and cached verification for the session, even though the login remains active. Unlock never restores that generation. Terminal closure or replacement invalidates its instance. An authenticated `runas --forget` advances the requesting terminal's generation and clears its pending requests and entries before acknowledging success. Logout, policy replacement and credential changes invalidate affected outstanding requests and entries as well. Preserve the new generations even when the cache was empty.

At final admission, consume the request exactly once. Order deadline, request, generation and policy checks, child publication and any timeout-cache insertion against invalidation as one commit. Apply the same ordering to cached launches. A verifier result arriving after invalidation or expiry is discarded, even if the password was correct and the desktop is unlocked again. It can neither start a child nor create a cache entry. A failed spawn creates no reusable entry.

## Chaining

Suppose Alice may launch /bin/shell as Bob. From that shell Bob is the effective caller and Alice is the originating login. Evaluate Bob's rule for Administrator on the second invocation.

| Bob's matching rule | Result in Alice's delegated shell |
| --- | --- |
| Always or timeout | The first invocation prompts for Bob's password. Bob's verification from another context cannot satisfy the request. |
| Never | The launch proceeds without a second prompt. Giving Alice a shell as Bob lets her exercise Bob's passwordless delegation. |
| Direct login required, with no other applicable grant | Deny before prompting. The shipped owner-to-Administrator rule requires this condition. |

A direct-login condition protects this service's launch decision. Giving Alice a shell as Bob also gives her write access to Bob's ordinary files, including startup scripts that Bob might execute on a later direct login. A narrowly scoped administrative task should grant a bounded tool when that wider authority is inappropriate.

## Audit and acceptance

M32 requires audited transitions. `runasd` owns the persistent launch audit under `/data/log/runas`. Record the boot and event time, session and terminal instances, originating and effective caller UUIDs, requested target and executable, policy generation, authentication disposition and outcome. Link each nested request to its parent transition. Distinguish launch success, policy denial, failed or canceled verification, and spawn failure. Omit passwords, verifiers, environment and command arguments. The account-management service retains its separately bounded configuration records for policy replacements and Administrator sign-in state changes. Restrict reading to authorized administration and enforce writer and parent-directory protections on active and rotated logs. Direct-owner inspection and repair remain available when `runasd` is unavailable.

### Admission, outcome and reply loss

Define audit success as kernel publication of one child. The child may run immediately and exit before `runasd` writes the outcome. A confirmed launch says nothing about its exit status or application side effects. The shell gets exit status from process completion. [Kernel process publication](../kernel/src/process.rs) · [Existing settings reply-loss contract](SYSCALLS.md)

1. Before submitting a launch, the client obtains an opaque request ID from `runasd`. Scope it to a fresh service incarnation and a monotonically allocated sequence that never wraps or repeats within it. Bind the ID to the kernel-authenticated requesting process and one immutable request. ID allocation alone cannot launch a program. Concurrent submissions of that ID share one admission decision. Reject attempts to change the request or claim it from another process.
2. After authorization and any verification, reserve storage for both the admission and its outcome. Append the admission, including the ID, parent transition ID and audit fields, before publishing the child. With `require_persistent_audit` enabled, each audit write waits for a recoverable journal commit and storage flush. With it disabled, the broker can proceed after ext4 accepts the write for normal writeback. In either mode a failed or uncertain admission write withholds publication. Perform storage I/O outside job and session locks, then revalidate deadline, credentials, policy, job and revocation generations at publication.
3. Only the worker that claimed the ID may submit the one-shot publication operation. Record **not launched** with its reason or **launched** with the kernel child identity. Acknowledge launch only after ext4 accepts the outcome write in buffered mode or makes it durable in persistent mode. Denial records use the same write mode and remain best effort. A lost acknowledgment or uncertain outcome write never triggers a second publication.
4. Recovery validates committed records. An admission without a committed outcome from an interrupted incarnation is **indeterminate**. Buffered entries may be absent after a crash or power loss. A durably recorded outcome remains available even if no reply was delivered. Never replay launch admissions during recovery.

For a transport retry, the waiting client uses the same ID to query or reattach to the existing request. If still running, it waits on the original completion. If finished, it receives the retained result. Keep that completion available until client acknowledgment or client retirement. After service replacement or reboot, old IDs are query-only, including after their audit records age out. An unknown, expired or unissued ID cannot create a launch. The duplicate guarantee is **at most one child per request ID**. Starting the command again with a fresh ID is an explicit new launch and can repeat an earlier program's effects. Surface uncertainty to the operator and never automatically issue a fresh ID to recover a lost reply.

Limit the total on-disk audit allocation to 16 MiB, including active and rotated logs, denial accounting and all reserves. Keep denial traffic in a separately bounded, rotating allocation within that budget. When denials exceed it, coalesce overflow into a counter with a time range. Preallocate protected admission/outcome capacity independently of denials. Reclaim the oldest complete records first within each allocation, age launch admissions and their outcomes out together, retain unresolved current admissions, and keep a reserved allocation for direct-owner audit inspection and repair events. If a new admission and outcome cannot be funded, refuse the launch before publication. Direct-owner inspection and space recovery remain available independently of runas.

The native slot interface limits launch records to 8 MiB and denial records to 4 MiB in separate protected files. The remaining 4 MiB is available for configuration records, repair and reserves. The broker materializes every block of the launch allocation before admission. The native slot interface allows denial writes only after that reservation succeeds for the current launch binding. Reservation uses recoverable native transactions and preserves existing records on retry.

Installed init funds a separate 64 KiB owner log at `/data/log/runas/owner`
before sign-in. Its sole writer is the account worker. It commits a numbered,
checksummed 512-byte cell in place before starting a settings, inspection, or
repair operation, then updates the same cell with the result. An interrupted
attempt leaves a pending record. At wrap the worker reuses the oldest cell.
Init preserves earlier `sign-in` history at its original path. A previously
unfunded volume needs enough space to establish this reserve once. If funding
fails at boot, the account service retries on the next audited request.

The journal stores distinct 512-byte admission and outcome cells. Counted
executable path cells follow them. The broker writes the path before exposing
the admission. In persistent mode those writes are flushed in order. The
admission includes the boot ID, broker
incarnation, request sequence, credentials, policy and event times. Its path
checksum covers the exact recorded bytes. The outcome references the same
request ID and admission checksum. Recovery validates both checksums and the
counted path. An empty outcome for a committed admission is indeterminate.
A corrupt or mismatched outcome fails recovery. A valid outcome records either
a published child PID or a definitive pre-publication errno.

Cell zero is a checksummed cursor for each circular allocation. It exposes only
completed record extents. The writer updates it to retire an extent before
reusing any part of that extent and to expose an admission before publication.
Buffered ext4 batches preserve that ordering when committing to the journal.
Outcome write failures retain the original kernel evidence while available.
Admission waits for any unresolved outcome from the current writer to settle.
The denial cursor includes a saturating overflow count and boot-qualified
monotonic times. Refusal records omit passwords and command arguments. The
direct owner's account service reads raw journal cells and can restore physical
launch funding after space becomes available. These owner operations are
available through `administrator audit` and `administrator recover-audit`.

`administrator runas audit` stages a decoded report of the retained launch
and denial rings. It checks cursor and head stability during collection,
validates each counted path and outcome, and accounts for the operation once
in the funded owner history. A concurrent ring change fails the report with a
retryable diagnostic. The broker can continue to publish while the owner
views the report. Use `administrator runas audit | pager` in a Terminal.
The pager keeps piped stdin as its data source and uses a separate
revocable handle on the active job's terminal for navigation.

### Audit failure acceptance

- In default buffered mode, verify that launches and denials enter the audit
  stream and survive normal writeback. Enable `require_persistent_audit` through
  the owner policy command before exercising the durable boundaries below.
- Fill the audit store through rotation and verify the oldest complete records age out first, unresolved current admissions survive, and total allocation stays within 16 MiB. Flood the denial allocation, check its overflow accounting and verify an authorized launch still has admission and outcome capacity. Then exhaust admission capacity or inject a flush failure. Verify the target never starts, the client receives a storage failure, and the directly signed-in owner can inspect and restore capacity.
- Interrupt separately after durable admission but before publication, after publication but before durable outcome, and after durable outcome but before reply. On reboot the first two IDs must report indeterminate, the third confirmed launched. Verify no automatic replay, including on a second reboot. Exercise a definite spawn failure and verify its durable outcome says not launched.
- Drop a success reply after a target increments a fixture counter and exits with status 37. Reattach twice with the original ID. Verify the shell receives 37, the counter remains one, and the audit contains one admission and one launched outcome. Repeat with concurrent duplicates while the target is running. After restart and after retention expiry, submit the old ID and verify neither attempt starts a child.

### Mixed-identity acceptance

1. From the owner's desktop, launch a shell as Bob. From that shell create a file in Bob's home, inspect its stored owner UUID, and verify it is Bob's. Keep the owner's shell running.
2. Have Bob look up account-management again in the session directory and request enrollment or a tag edit. Require access denied and verify account and tag state is unchanged. Repeat from a delegated shell transitioned back to the owner's UUID and require the same denial. From the directly signed-in owner's shell exercise the same owner-only operation successfully.
3. Give Bob read access to an owner-owned file solely through a tag. Have Bob open it and successfully read a byte. Revoke his membership from the owner's shell and wait for success. Bob's next read of another byte through the same handle must fail with access denied. Repeat with a readable handle transferred from the owner. The owner's shell must still be able to read the file.
4. Attempt to retire Bob during a pending delegated admission and while a delegated descendant remains alive. Require busy in both cases. End Bob's last process and verify the directly signed-in owner can retire Bob in the same session once all references drain. In a separate run, log out with both shells and a delegated descendant still running and verify all retire before the next login.

### Prompt isolation and late-result acceptance

1. On Alice's desktop, request Administrator from Bob's delegated shell with a fresh password check. Observe the trusted prompt identifying Bob, Administrator and the resolved executable. With distinct account passwords, Alice's password must fail and Bob's must succeed. Instrument ordinary Terminal input and the text-console queue across handoff and restoration. Neither may receive password bytes or replayed keystrokes.
2. In separate runs, pause a valid verification result after comparison and before admission. While it is held, (a) lock and unlock Alice's desktop, (b) close the requesting terminal and create a replacement, (c) change Bob's password, (d) replace the policy with one that still permits the request, or (e) complete an authenticated `runas --forget` from the same terminal context using a previously started helper. Release the held result after each invalidation. Assert zero child launches and zero cache insertions, then repeat the command in the surviving or replacement context and require a fresh prompt.
3. Hold a valid result past the request deadline and repeat the same assertions. Cancel a prompt while a key is held and verify desktop input resumes only after the handoff drains.

### Shell and graphical launch acceptance

1. From an interactive shell, launch a target that waits for input and then exits with status 37. Verify the shell waits and reports 37 on completion. Run a filter through runas with piped stdin and separate stdout and stderr redirections. Check both destinations and timely EOF. From a different working directory, verify a relative file opened by the target resolves in its home.
2. Start an interactive target, type Ctrl+Z, and verify the shell regains input and lists one stopped job. Resume with bg and verify the target cannot consume shell input. Use fg, interact with the target, then interrupt with Ctrl+C while it has a delegated descendant. Verify the shell observes the normal interrupt status, regains the foreground and finds neither process alive. Repeat cancellation during admission and on waiting-client death.
3. From an ordinary shell run graphical Editor as Administrator against a machine file the shell cannot modify. Verify Editor connects to the original desktop, edit and save a recognizable value, and confirm the foreground shell resumes only after Editor closes. From that same shell attempt an overwrite and verify access denied and the saved value intact.

### First-provisioning acceptance

1. Start with a supported pre-M37a snapshot. Cut power before and after each durable boundary, from the pending header through home creation, bound home record, initial policy publication and ready header. Include uncertain completion at each replacement. Reboot from each cut. Require the original UUIDs, one correctly bound home and the same initial policy, or denial of delegation pending repair. A persisted home must retain its inode and generation. Verify sign-in stays disabled and policy edits cannot race pending recovery.
2. Inject a mismatched home owner, bound inode/generation or pending policy. Verify recovery refuses the conflict without overwriting it or issuing a grant. Verify the reserved ABI rejects an ordinary record or a substituted UUID.
3. On a ready fixture install an empty policy through account management, wait for success, and reboot. Verify the rule list remains empty and the owner cannot delegate. On a disposable copy remove the policy file and reboot twice. Verify the header stays ready, the file stays absent and the same owner request is denied. Repair with an explicitly empty policy and repeat.
4. Compare retained partition digests before and after installer inspection and successful keep-data reinstall of both valid legacy and ready fixtures, before detached boot. Inspect interrupted pending fixtures and verify refusal leaves the bytes unchanged. Then boot the legacy fixture detached and exercise migration.

### Additional installed-machine checks

- With direct sign-in disabled, deny greeter login and allow the directly signed-in owner to launch an editor as Administrator. Enable sign-in, verify direct login, then disable it from the direct owner's account-management path. Verify new direct sign-in fails, an existing delegated Administrator process continues, and the next authorized delegation succeeds. With the single local login slot, exercise retirement of an already-active direct Administrator session at the disable-commit boundary in a controlled fixture.
- From both administrative paths edit a protected machine file. As an ordinary user edit a home file and fail to overwrite or replace the machine file through its parent. Install a launcher under /usr/local/launcher and verify it appears in Programs and Menu search and launches with the next ordinary user's authority. With the same file grant, install a persistent service definition under `/data/etc/init` and verify init starts the configured service after reboot.
- Accept policy timeouts of 1 and 3600 seconds and reject 0 and 3601 while preserving the current policy. Repeat a timeout launch in one terminal, in a second terminal, at expiry, and after lock and policy replacement. Verify a revoked rule denies the next launch even during its former timeout.
- Exercise all three chaining cases above. Read the linked audit events after reboot and verify that the origin, effective identity, result and authentication disposition distinguish the two hops.
- Exercise an invalid policy edit, an executable replacement during admission, and logout during verification. Verify that no unauthorized child starts.
