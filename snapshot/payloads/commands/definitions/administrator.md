Use this command on an installed system from the machine owner's direct login
or as Administrator. Operations requiring fresh authentication use the
owner's current password in a direct owner session. If running as
Administrator, the trusted graphical prompt verifies the Administrator
password for a direct session or the originating login's password for a
delegated session.
Enabling a disabled account also prompts for a new Administrator password and
its confirmation. If direct sign-in is already enabled, sign in as
Administrator and use passwd to change its password.

Direct sign-in starts disabled. Disabling it clears the verifier and closes
any direct Administrator session. Administrator is ineligible for automatic
sign-in. The delegation policy is stored independently.

Use `administrator sign-in status`, `administrator sign-in enable`, or
`administrator sign-in disable` to manage direct sign-in.

`administrator runas status` reports whether the broker is published and
whether delegation policy is available, missing, invalid, empty, or configured.
`administrator runas policy get FILE` saves the exact stored JSONC bytes under
the caller's filesystem permissions. Use `administrator runas policy set FILE`
to submit a complete replacement after fresh authentication.
A rejected edit preserves the existing policy. A valid empty rules array
disables delegation across reboots.

To require launch audit records to reach storage before Run As proceeds, set
the top-level `"require_persistent_audit": true` field using the same policy
edit command. The default is `false`, including when the field is omitted.
In that mode, audit records are staged for normal ext4 writeback and recent
entries may be lost if power is interrupted before writeback completes.

`administrator runas audit` prints the retained launch and denial records,
including executable paths, identities, authentication and outcomes. Entries
appear oldest first within each journal. For interactive navigation, use
`administrator runas audit | pager`. If a journal changes during collection,
the command reports the change and a new attempt can collect a fresh report.

Use `administrator audit launches SLOT` or `administrator audit denials SLOT`
to read one raw 512-byte journal cell. Slot zero holds the checksummed rotation
cursor. A read beyond the present file produces no output. Read the cursor
again after inspecting multiple cells if the broker may have rotated the
journal during inspection.

`administrator runas recover-audit` requires fresh authentication and
restores physical capacity for new launch records after space becomes
available. Ordinary ring rotation continues automatically. Audit and policy
inspection use the account service and remain available independently of the
launch broker.
