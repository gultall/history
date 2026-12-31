# M32a local accounts and sessions and M32b login actions

The founder approved the retained-data, login-action, greeter-failure and local power eligibility policies below and approved the system-permission model for M32a implementation on 2026-11-25.

[M32a](../milestones/32/32a.md) delivers the authenticated desktop through readiness and owns logout and recovery. [M32b](../milestones/32/32b.md) uses that transition to launch login actions.

## Accounts and installation

The installation has a protected account database under `/data/state/accounts`. Each record carries an immutable account ID, a unique login name, a home binding, account status, and a versioned password verifier. The owner designation stores an account ID. The first ordinary account is the owner. Reserve the `Administrator` name and ID separately. Fresh installations create that record disabled with no usable verifier. Live media carry a separate ordinary `user` account with the documented `password` and a live-only default automatic login. Installed images carry neither the live account database nor its automatic-login default.

Bitblast collects fresh-install accounts after the storage layout and before review. The review shows usernames, the owner and any selected automatic-login account. Password and confirmation are masked by default. Each eye control toggles visibility only for its draft field. Keep password bytes out of arguments, environment, logs, and review data. Erase mutable buffers after use. Generate a random salt per verifier using a cryptographically secure source and use a vetted memory-hard password KDF. Store the KDF identifier and parameters with the verifier. Bound runtime KDF resource use and reject malformed or out-of-policy parameters before allocating. Entropy failure, credential provisioning failure, or failure to verify the target data prevents successful completion.

The installer shows the same step rail on each page that has room for it.
Keep-data review and installation mark the account step as retained. The
fresh account page lists enrolled users and their roles alongside the
account details, and provides a separate automatic-login checkbox and
account selector. Returning to storage clears the unfinished credential
draft and retains enrolled accounts for the current installer session.
Fresh storage advances to account setup, and the custom editor opened from
an approved review returns to review. Add Account sits below the entry
fields. Delete Account removes the selected pending
enrollment from the list before installation. The first remaining account
is the owner. Deleting the chosen automatic-login account turns that
option off.

Bitblast populates fresh target data through the existing installation authority. Create the protected parents and verified private home directories before publishing the account database. Publish a complete account database before writing the target EFI boot files. A partially provisioned installation fails closed.

Keep-data reinstall supports enrolled installations from M32a onward according to the on-disk account format version. Pre-M32 installations are unsupported. Reserve all participating disks and extend the [private installer interface](SYSCALLS.md#native-block-device-ioctls-37-m29d) to inspect the selected retained partition under its reservation, including the durable ownership metadata for each bound home. Complete inspection before the first target write, on both same-disk and split-disk layouts. Inspection must issue no writes, including journal replay. If consistent inspection requires recovery, stop and report that condition.

Validate the protected database, account IDs, owner designation, Administrator record and each private home binding against the actual directory and its owner on that volume. Refuse keep-data when the database is missing, corrupt or of an unsupported version, or when a binding fails validation. Report the reason and return to layout selection. On success, preserve the retained partition byte for byte, including credentials, authorized machine overrides and automatic-login configuration. A later release using a supported format follows the same path.

### Account database version 1

`/data/state/accounts` is a UID 0 regular file with mode `0600`. Its `state` parent has UID 0 and mode `0700`. The `home` parent has UID 0 and mode `0755`. Each bound home is the direct directory entry `home/<login>` on that partition, with mode `0700` and an ext4 UID equal to the account ID. Symlinks are forbidden in these bindings. The filesystem inode number and generation must also match the saved home binding.

The 40-byte header starts with `PNGUACCT`, followed by the u32 format version, u32 owner ID, 16 bytes of the GPT partition GUID in on-disk order, u32 record count, and u32 CRC32C. The file must contain exactly that count of 116-byte records in increasing bytewise login-name order. Numeric fields are little-endian. Each CRC32C uses the standard initial and final complement and covers the preceding bytes in its own header or record. The checksums detect damage to stored records.

| Record offset | Field |
| --- | --- |
| 0, 4, 8 | u32 account ID, ext4 home inode number and inode generation |
| 12, 13, 14 | One byte enabled flag (0 or 1), one byte login-name length, two zero bytes |
| 16 | Login name in a 32-byte zero-padded field |
| 48, 52, 56, 60 | u32 verifier scheme, memory in KiB, iteration count and lane count |
| 64, 80 | 16-byte salt and 32-byte verifier |
| 112 | u32 CRC32C |

Scheme 1 is Argon2id version 19 with 65,536 KiB, three passes and four lanes. Scheme 0 has zero parameters, salt and verifier and is reserved for a disabled `Administrator`. Its ID is 1. A disabled `Administrator` may have zero inode and generation for an unprovisioned home. Ordinary IDs start at 1000 and are unique. Ordinary login names begin with a lowercase ASCII letter and contain lowercase ASCII letters, digits, hyphens or underscores. Reserve all case variants of `Administrator`. The owner ID references an enabled ordinary record.

The native password adapter runs the pinned Argon2 reference implementation
with one worker. It owns a private anonymous 64 MiB workspace for a single
call and clears it before release. The caller must serialize attempts, use a
worker with a dedicated stack, and provide exclusively held password bytes.
The adapter clears those bytes even on error. Salt generation checks CPU
support and retries RDRAND a bounded number of times. Provisioning fails if
the CPU lacks the instruction, random generation fails, or VM allocation
fails. Set `GULTALL_M32A_PASSWORD_TESTS=1` when building a test image to include
`/tests/password_probe`, which verifies an Argon2id vector, a mismatch and
password-buffer clearing in the guest.

The live image builder uses the same Argon2 implementation and database
encoder for the public `user` / `password` credential. It binds the record
to the live data partition and its private home. The installed archive and
Bitblast's target-data template carry no live credential records.

## Filesystem and executable identity

Store home ownership in durable filesystem metadata and bind each account to the resulting home on the selected data volume. Protect the account store and machine configuration from ordinary processes. Protect `/data/home` itself from unlink, rename and replacement by an ordinary user. Enforce home isolation at VFS traversal and resource acquisition for both `/home` and `/data/home`, along with parent operations, enumeration, namespace changes, and transfer of previously acquired handles. Apply checks to the actual objects after symlink and mount resolution. Review cross-boundary links, raw disk access, inherited current directories, and handles attached through IPC. The protection applies to shell history without requiring a history-specific access check. General ACL administration remains scheduled for M33.

The primary data volume reserves its `state` entry and the subtree beneath it
for the kernel and bootstrap init. Kernel-authorized access is explicit and
does not propagate across spawn or with a file handle. File I/O, executable
loading and block-admin destination paths use the current caller's access
class. The machine configuration directory `/data/etc` is readable by
ordinary applications and protected against their writes and replacement.
The installer exercises its separate namespace under a disk
reservation. Ordinary callers cannot replace `/data/home` or modify its
direct bindings. Unauthenticated processes cannot open or traverse an
enrolled home. Boot classifies the live installer once from the regular
`/gultall.install` file in its read-only system image. The installed archive
omits that file, so installed init's remount request returns EACCES.

Use the kernel-validated identity of the executed image for privileged program requests. Establish trusted identity from authenticated system-image provenance, or an equivalent integrity check over the bytes actually loaded. An argv string, a process-supplied name, or lookup of a writable `/bin` pathname cannot establish trust. A trusted image must not hand power or service authority to user-selected scripts or executable plugins. Service launch definitions and account records are part of the same trust boundary.

Withhold ambient system-root remount authority from ordinary installed processes, including the owner's shell. M37a adds a separate freshly verified, owner-authorized remount executable. Preserve the offline recovery and installation path on explicitly booted live media. Keep the installed missing-data console useful for diagnostics with a constrained identity and without raw disk writes, system-root remount, or service creation authority. Limit the live raw-target grant to trusted Bitblast under its existing installation protocol. This treats physical control of boot media and offline disk access as outside the protection provided by M32 local account isolation. [M37a authorization](M37a-DESIGN.md#launch-path)

The kernel compares the private executable snapshot it will map with the
Bitblast image embedded at build time. Private installer operations require
that identity in an active live login. Process spawn independently verifies
each executable. Installed missing-data boot grants disk inspection through
the existing metadata interface and rejects disk control operations.

## Session authority

Init retains machine service authority and controls session creation. The kernel supplies an immutable account identity and a unique, revocable graphical session identity before the first user task runs. Children inherit both identities by default. Userspace arguments and environment are presentation data. Init passes the authenticated home as the initial working directory and sets the login environment from trusted account data. Preserve boot-only service supervision outside the user session.

The greeter runs as a distinct trusted principal with only the graphical input and display leases and the operations needed to submit a login attempt or local power request. Authenticated user code never receives its handles. Use a fresh protected compositor directory and seat lease per authenticated session. Permit ordinary descendants to connect to the compositor according to membership even when they lack power eligibility. Editor and Terminal use this same path whether launched from Menu or from the shell. A text-only process without graphical membership receives a clear error on connect.

Init owns verification against the protected account database. Admit one in-flight verification for the local greeter. Limit failed retry rate using monotonic time and return the same error message for an unknown name, a disabled account, or a wrong password. Keep the KDF and any throttling wait out of the graphical input loop and outside session locks. Discard a late result after greeter revocation. A successful comparison is valid only for the attempt and greeter generation that submitted it.

Kernel startup identifies the installed, live, and missing-data disk boot
profiles to init. Installed sign-in starts a separate greeter process with
direct display and seat grants and two anonymous message endpoints. The
credential endpoint scrubs consumed and discarded kernel copies and holds one
record. Init owns one verifier worker for that generation. On replacement it
closes credential admission and waits for both process retirement and worker
completion. Wrong credentials leave the greeter running and impose a minimum
450 ms response interval. No packet contains an account ID supplied by the UI.

The greeter follows the [login reference](../gui_mockups/login%20screen.png).
The renderer scales the dialog and hit targets together. It draws the fields,
masked entry, focus, and status messages from live state. The forest scene
and icon crops are packaged from the reference artwork. The title bar
contains only the monitor icon and title.
Run `python3 tools/prepare_greeter_art.py` with Pillow to regenerate the
packaged artwork after editing the reference.

The protected machine JSON setting at `/data/state/automatic-login.json`
stores `version` 1 and `account_id`, the stable ordinary account ID. An
absent file means automatic login is off. The owner and a future authorized
administrator can update it through checked service authority. Init consumes
the boot decision once before starting either the greeter or the desktop.
Missing, disabled and privileged account IDs select the greeter. The same
session construction path serves automatic and manual login. Greeter or
compositor restart cannot rerun the boot decision.

On an installed desktop, the owner runs `automatic-login set USER` or
`automatic-login off`. Init compares the authenticated account ID with the
protected owner record and publishes its settings endpoint only in that
generation. The kernel restricts use and transfer to members of that generation.
Init checks that a replacement targets an enabled ordinary account and
publishes the complete JSON through a same-directory atomic rename. Turning
the setting off removes the file. Logout closes admission and init joins the
worker before the next generation starts. This version has no enabled
administrator delegation interface.

At logout or session-ending compositor failure, close the session to new processes and requests, revoke its domains and IPC bindings, retire all members including background jobs, and wait for graphical/input leases to be released before activating the greeter. Closing Terminal retires that Terminal and its associated work via the existing terminal/job contracts. Session transitions need a kernel-owned lifetime boundary because proving termination from a userspace list of child PIDs races with spawn and misses descendants. Serialize state transitions per session. File I/O, process retirement, display shutdown and seat drainage can block outside its state lock.

The kernel links each member during spawn publication. Closing admission
invalidates scoped IPC access and requests termination outside the session
lock. Init waits for the reaper to release process storage, including the
handles holding display and seat access. A session-scoped endpoint can be
published or attached only within its session scope. VFS checks the current
account at both home aliases and on acquired objects. Atomic rename within a
mount checks mutation authority on both parents, including moves into and out
of an enrolled home. Subsequent lookups use the new parent chain. If a retained
directory location has a detached ancestor, pathname traversal and enumeration
also check the directory's current ext4 ancestry. A new file open or create
captures its effective home binding under the primary data volume's namespace
writer, which also orders rename. Metadata and I/O check that frozen binding
against the account using the handle, including after transfer. An open whose
selected leaf detaches before acquisition returns ENOENT. Already-open files
retain their acquisition-time binding across rename and unlink.

Session members may open the compositor directory with LOOKUP alone.
Editor and Terminal request that handle at launch in authenticated desktops.


### Temporary passwords (M42c)

The machine owner or an authorized administrator may reset an eligible
ordinary account's password after reauthentication. A reset can set a
required-change flag at byte 14 of the existing 132-byte account record.
The flag and new verifier are committed together under the credential update
fence. Existing records have zero in this byte. A prior release rejects
records containing the flag. Disabled and built-in Administrator records
cannot carry it.

When the flag is set, automatic sign-in leaves the configured account
selection in place and opens the greeter. After the temporary password is
verified, the same greeter generation offers two masked replacement fields.
Init holds the verified account ID for up to two minutes, with no retained
temporary password. Escape or greeter retirement discards the proof. The
replacement must differ from the temporary password. Init durably commits
its verifier and clears the flag before admitting the account. Authorization
and unlock prompts use the UUID verifier path and reject a temporary
password.

## Login actions and Welcome

At desktop readiness after manual or automatic login, launch a session process with the signed-in account's authority, home working directory and graphical membership. It discovers named actions in the shipped system directory `/etc/login.d`, the protected machine directory `/data/etc/login.d` and the account's `~/login.d`. An absent directory contributes no actions. Merge entries by filename before launching any of them. Personal entries override machine and shipped entries of the same name. Machine entries override shipped entries. Failure of the selected action does not launch a lower-priority entry. A user can suppress a default with a same-name script that exits successfully.

Launch each selected action once through native spawn as a program or shebang script. Start actions independently so a long-lived application cannot delay another launch. An action can put dependent steps in a single script. Report individual launch failures and continue. Actions and their descendants belong to the session and retire at logout. Closing an application leaves it closed. Boot service supervision stays with init.

Ship a system action at `/etc/login.d/welcome` that launches a small Windows 95-style **Welcome** window. Show a tip from a shipped plain-text tips-and-tricks file, with one tip per nonempty line. Advance the per-account tip position when a tip is displayed and wrap at the end. Provide a **Don’t show Welcome again** checkbox. When checked, save the suppression preference through the [personal settings layer](fs_layout.md#configuration-and-service-definitions). Read it on every launch before creating a window. If set, exit successfully and silently. If saving fails, report the error in the open window. Keep the window dismissible and treat an unavailable tips file or unwritable preference as local to Welcome. A personal `~/login.d/welcome` can replace or suppress it.

Init starts `/usr/libexec/login-actions` on the first readiness observation for an admitted account. The runner walks the personal directory relative to the home working directory supplied by login admission. It builds a fallibly allocated list of raw filenames, then sorts by filename and decreasing precedence. An absent directory contributes no entries. A discovery error abandons the pass because the runner may have missed higher-priority entries. Spawn resolves the selected path through the ordinary VFS under the account's authority. The filename selection does not pin file contents against concurrent edits. The runner reports spawn errors to the diagnostic console and releases each process completion immediately. Actions inherit diagnostic stdout and stderr and session membership. They start without a console input lease.

Welcome reads `/usr/share/welcome/tips.txt`. Starting in M43a it stores the
boolean `suppress` and zero-based `next_tip` in `~/etc/welcome.jsonc`. If
the unified file lacks `next_tip`, Welcome carries forward the position from
an older `~/etc/welcome-position.jsonc` file. The old file remains available
for downgrade. Welcome advances after publishing the tip frame, and each edit
retries against a newer settings snapshot if another writer won publication.
Overlapping instances can display the same tip. They preserve suppression
and advance a shared displayed position at most once before wraparound.
The automatic runner starts at most one Welcome per session.

## Installed graphical failure and maintenance

If the authenticated compositor fails during startup or a running compositor exits, init ends that session and returns to a fresh greeter. Treat a startup deadline with a still-running child as a teardown request. Desktop readiness commits session startup. M32b uses this transition once per session. Keep automatic login consumed through recovery.

Init retries failures of the trusted greeter itself, including launch failure, exit during sign-in and failure to reach readiness. Use a bounded retry policy that also catches a greeter that repeatedly becomes ready and immediately exits. Rejected credentials, normal greeter retirement after authentication, logout and compositor failure do not count toward escalation. Before assigning the local keyboard and display to another principal, invalidate the old greeter generation and any pending verification, revoke old leases and bindings, retire any partial session and confirm exclusive console ownership. A timeout alone cannot establish that the old process released its seat.

After repeated greeter failure on an installed system, init opens a local maintenance shell under a distinct privileged recovery identity. In M32a this requires no credential. Anyone physically present at that point can exercise the shell's repair privileges. Start it at `/` with system tools and skip login actions. Limit its additional authority to repairing protected machine configuration that prevents graphical sign-in. The built-in `Administrator` account retains its configured state. Missing-data boot continues to use the constrained diagnostic console described above.

Init budgets three failed greeter generations. A greeter that starts and
exits still consumes one attempt. The budget resets on successful greeter
authentication. Init waits for the verifier and all member handles to retire
before restoring text routing. The maintenance shell is a fixed system
program under reserved account ID 2. Its private settings endpoint accepts
only `repair-sign-in`. The command removes `/data/etc/greeter.jsonc`, an
optional JSONC version-1 object with a `device` field naming a native
`/dev/graphics-` device. The file may occupy up to 128 bytes. Init reads it
for every installed greeter launch.
Without it, init uses the first connected display discovered at boot. Restart
the workstation after the repair. Reboot authority, protected account data,
and automatic-login changes remain outside the maintenance service.

M58a will add an explicit maintenance boot option and recovery-key verification. Both explicit boot and repeated greeter failure should then reach a masked key prompt before granting the privileged shell. M58a owns key enrollment, rotation, verifier storage and reinstall behavior, including enrollment for installations created before recovery keys exist.

## Local power permission

Allow local shutdown and reboot at the active greeter and for every signed-in local user in the active session, including requests made through the trusted commands by scripts and background jobs. Services outside an eligible session cannot gain this permission by launching the command. Revisit remote-session eligibility when SSH arrives.

Replace the two shell builtins with native `/bin/shutdown` and `/bin/reboot`, generated manuals, and a shared power-request client used by them and the desktop and greeter controls. The trusted executable requests the narrow permission under its verified image identity. Bind the resulting grant to the requesting process and its current session, without delegation or inheritance. At acceptance, recheck the caller, requested action, account eligibility and session generation using kernel-authenticated state. Init's current anonymous SEND endpoint cannot carry authority on its own.

Logout closes admission and invalidates queued requests under the same session state used for acceptance. Initiating a machine transition and closing the session must have a defined order. A validated request that wins the transition must still pass the existing filesystem flush preflight. If the preflight fails, return the error, release the power fences, and keep the session usable. Init owns the machine transition. The existing root-remount capability is separate from local shutdown and reboot.

Future `runas` establishes a fresh audited identity transition authorized by the system and must recompute eligible permissions for its resulting identity and session. It cannot carry grants across the transition. Disabled `Administrator` cannot authenticate, be selected for automatic login, or receive a session.

The kernel broker owns one pending or conducting machine request. It captures
the caller's immutable verified image, process lifetime and login generation
when the caller submits the action. Init waits for broker notification and
consumes the record through [call 54](SYSCALLS.md#call-54-local-power-and-logout-m32a).
M37a replaces the anonymous live remount endpoint with an owner-authorized
command. The greeter
submits local power requests from a worker and shows any failure on the
sign-in form. The desktop's Log out action closes admission in the kernel.

## M32a validation gates

Run production and opt-in qualification through `just qualify-m32a PHASE`.
Pass `--help` after a phase to see its required inputs. Use new output
directories to preserve prior captures and disk fixtures. The `install` phase
drives Bitblast, and `installer-faults` runs destructive-stage failure tests
on disposable disks. The `accounts`, `login`, `greeter`, `settings`,
`retained`, `power` and `keyboard` phases cover the paths below.
Run `just test-greeter-input` for snapshot retry, capacity growth and
whole-report staging.

Run the five [M32a guest demonstrations](../milestones/32/32a.md) on the production installer and installed images. Include failed provisioning, a nonowner automatic-login update, and attempts to cross protected home and session boundaries via inherited or transferred resources. Verify the existing failed-flush recovery behavior and that queued requests become invalid when logout precedes acceptance. Verify the boot splash reports the authoritative M32a version.

The focused login probe uses a system image built with
`GULTALL_M32A_LOGIN_TESTS=1`. Run
`just qualify-m32a login SYSTEM ENROLLED OUTPUT` against a disk
containing the Bitblast test accounts with automatic login set to Alice.
The runner copies the enrolled partition with its original GPT identity
into a disposable image. It checks the splash, native password verification,
descendant membership and retirement, and Terminal access to Alice's home.
For the detached production boot, pass `--installed` and the targets from
`just qualify-m32a install --automatic --phase fresh`. Pass the system target as both
arguments for a same-disk install. The runner boots copies of the original
targets with their installer-written GPT tables and boot configuration.

Run `just qualify-m32a greeter SYSTEM DATA OUTPUT` with a production
two-account Bitblast install whose automatic login is off. The guest test
checks focus, masking, credential rejection, both desktops, persistent history,
Menu logout with an active background job, and sign-in after compositor exit.
With `--live`, pass the live image as both inputs to test automatic login,
manual sign-in after logout, and a fresh automatic login after reboot.
`--automatic` runs the same sequence against Bitblast targets configured
to open Alice's desktop on boot.

Run `just qualify-m32a power SYSTEM OUTPUT --data DATA` against a detached
split installation with automatic login off. Select `--case prelogin`,
`--case desktop`, `--case flush`, `--case command-flush` and `--case outside`
to exercise firmware reset and power-off, standalone commands, the two graphical
controls, failed storage preflight, and missing-session denial. The opt-in
`GULTALL_M32A_POWER_TESTS=1` image pauses init before acceptance and before
starting storage preflight for an accepted request. The `revoked` and
`accepted` cases use that image with Alice automatically signed in to
exercise both orderings of logout and power acceptance.

Exercise keep-data reinstall in both disk layouts. Compare the retained partition digest before reinstall and before first boot. After detached boot verify the original credentials, owner designation, Administrator state, private homes and authorized machine overrides. Repeat with an absent database, a corrupt database, an unknown format version and a home with mismatched ownership. Each refusal must leave the root, EFI and data partition digests unchanged.

On an installed image with healthy data, exercise a transient greeter failure, repeated launch failures, a greeter lost during verification, and a compositor that holds input but stalls before readiness. Check which principal receives the next keystroke. A retired greeter's verification result must be discarded. Wrong passwords and a user compositor crash must never trigger maintenance. Repeated greeter failure must reach the privileged console only after old processes and input leases are retired. Repair a protected sign-in configuration there, reboot to normal sign-in, and verify the next successful session reaches a usable desktop. Separately boot with missing data and verify the diagnostic console retains its constrained privileges.

Run `just qualify-m32a settings SYSTEM DATA OUTPUT` against a detached
two-account split installation with automatic login initially off. The test
uses the native commands to change the setting and repair a bad display
override, and checks an ineligible persisted account with a disposable fixture.
The `lost-verifier` and `desktop-timeout` cases use an installed image built
with `GULTALL_M32A_RECOVERY_TESTS=1` and add their own protected fixture marker.

For [KEYBOARD-002](../qualification/debt/KEYBOARD-002.md), capture keyboard-controller, capture-FIFO, source, and seat observations before stress on the designated ThinkPad. Inspect the i8042 worker's source ID and failure reason after retirement. Distinguish FIFO overflow, controller parity or timeout, and source report errors before attributing the observed failure. Qualify rapid typing at the greeter and resynchronization after controlled loss. Confirm held modifiers clear, pointer input remains usable, and keyboard input works again across focus changes. A QEMU test of the recovery state machine is supplementary.

## M32b validation gates

On a fresh installation, keep Welcome open while a personal action starts. Verify each action runs once, a failing action leaves the others usable, dismissal persists for that session, and logout retires a running action. Log in again to observe the next tip. Check the suppression box, sign out and back in, and verify Welcome exits successfully without creating a window while other login actions run. Sign in as a second user and verify Welcome still appears. Use two accounts to verify independent tip positions and that a personal override of `welcome` affects only its owner.

Exercise the three [M32b guest demonstrations](../milestones/32/32b.md), including all three precedence layers and keep-data replacement of M32a. Verify the M32b splash and the shipped Welcome action on the replaced system.

Use `python3 tools/qualify_m32b.py PHASE SYSTEM DATA OUTPUT --accel kvm`. The `sessions` and `precedence` phases use fresh, two-account Bitblast fixtures with Alice selected for automatic login. The `retained` phase uses a detached keep-data installation with automatic login disabled. Pass the system image twice for a same-disk fixture. The driver copies every input before boot or fixture preparation. Run the `enrolled` case of `tools/qualify_m32a_retained.py` with M32b as the replacement image to verify the retained digest before the detached boot.
