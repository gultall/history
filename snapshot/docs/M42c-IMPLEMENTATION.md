# M42c User Manager

Open User Manager from Menu → Programs or search for it. Add it to Quick
Launch from the program entry's context menu. The app uses the existing
per-window menus, compositor chrome and owned modal dialogs. The [GUI design
guide](../gui_mockups/GUI-DESIGN.md) links to the six original references.

- **New User** enrolls an ordinary account and provisions a private home.
  Initial tags use the same assignment policy as subsequent tag changes.
  Account creation commits first. If a tag assignment fails, the dialog
  keeps the outstanding selections for retry and reports that the account
  already exists.
- **Properties** shows the stable account number and UUID in Identity and
  exposes the display name, current status, automatic-login selection and
  home in General. The username is immutable, and the active indicator is
  read-only. Automatic login selects a single eligible account for the
  next boot.
- **Password** uses the existing current-password check for one's own
  account. An administrative reset reauthenticates the administrator and
  can require password replacement at graphical sign-in. An account that
  needs a replacement skips automatic login until it chooses a different
  password at the greeter.
- **Retire User** preserves the account's name, private home, UUID and
  file ownership. It removes the verifier and rejects subsequent sign-in.
  The machine owner, built-in Administrator and accounts in use follow the
  existing protected retirement policy.

## Account state and authorization

The app sends typed mutations to the active session's account-management IPC
service. Init validates the kernel-supplied sender and owns the account,
membership and credential writes. Reads return a public metadata projection
with no verifier material. A user without account-management authority sees
their own record and their assigned tags. Display names are protected UTF-8
values keyed by the account UUID. The app uses the signed-in settings
endpoint for the machine automatic-login preference.

Administrative tag assignment sends both the account UUID and tag UUID to
init. This binds a pending action to its original identities even if a tag
with the same name was re-created. Each change uses the same committed
membership publication and kernel admission ordering as the existing CLI.

The greeter exchanges credentials over its anonymous sensitive endpoint.
The temporary-password verifier and the requirement to replace it occupy one
checked account record. The greeter worker authorizes a replacement only
after successful comparison and commits the replacement before desktop
admission. See the [temporary password design](M32-DESIGN.md#temporary-passwords-m42c).

## File permissions and FS-013

File Manager Properties → Permissions can add a tag or user rule. The
access, default-file and default-directory editors use the same typed rule
codec as the `acl` command. Use `acl edit PATH --user NAME ALLOW:DENY` for
an access patch and `acl default-file` or `acl default-directory` with
`--user` for defaults. A named user and a tag remain separate even if their
UUID bytes coincide. The owner mask is decisive for the owner. For other
callers, explicit matching denies override all matching allows and the world
mask. Unmentioned rights fall back to the world mask.

Old tag-only ACLs keep their original encoding. The [syscall reference](SYSCALLS.md#call-55-native-acls)
covers typed ACL opt-in and the effects on legacy callers. File Manager
preserves typed ACLs when restoring cross-volume trash. JSON Editor preserves
them during atomic file replacement.

## Repeat the installed demonstration

Build with `just build-system`. Use an enrolled disk created by Bitblast
with the standard fixture accounts `root` and `alice` and automatic login off.
The driver creates a disposable disk from the supplied images and uses guest
keyboard and pointer input. It reads checkpointed filesystem witnesses and
captures the actual guest display.

```sh
just qualify-m42c build/gultall-system.img ENROLLED.img OUTPUT --accel kvm
```
