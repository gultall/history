# M33 architecture

**Status** · Founder approved the M33 design for implementation on 2026-11-26. The
base is accepted M32b at `115a23eb417705fced2ed3d71e2be1136d775930`.

## File authority

Use the inode's full owner UUID for ownership. Ordinary creation assigns
the effective user's UUID before publishing the directory entry. Kernel and
init creation use system ownership unless provisioning an account home or
acting under an explicit ownership rule. A rename preserves the inode, owner
and ACL. When `cp` creates a destination it assigns the caller's UUID and
the destination directory's default file ACL. When it overwrites an existing regular file it
truncates and writes the same inode, preserving its owner, ACL and open handles.
Cross-mount `mv` uses the same rules for regular-file copies. A failed copy
retains the source and may leave partial destination bytes. If source removal
fails after copying, report the failure and keep both files.

The ACL has owner rights, world rights and a sparse set of tag entries. Each
tag entry names one tag by its full UUID and has disjoint allow and deny
masks. A tag applies through membership in the account database. Evaluate each
requested right independently in this order.

1. The owner uses the owner mask.
2. For other callers, any matching explicit tag or user deny wins. If no
   matching rule denies the right, a matching allow grants it.
3. When no matched rule mentions the right, use the world mask.

M42c stores each rule as a typed stable UUID. The signed-in user's UUID
matches user rules and its membership snapshot matches tag rules. Version 1
ACL values retain their original tag-only encoding. Values with any user
rules use version 2. No migration is needed to read existing values. Earlier
kernels reject version 2 values. See [call 55](SYSCALLS.md#call-55-native-acls)
for compatible inspection and edit behavior.

Separate regular-file read, write and execute from directory enumeration,
search and entry modification. Give each kind a metadata right. Loading a
native image or script requires read and execute, including on its resolved
interpreter. Check search on each directory traversed, including during
symlink resolution. Knowing a name allows lookup with search alone. Check
the requested operation on the selected inode. Reading file bytes requires
read, listing directory entries requires enumerate, and requesting ordinary
inode metadata requires metadata. Keep protected-namespace checks active
throughout lookup independently of those ACL rights. Directory entry
modification and search authorize creation and removal. Rename checks both
parents, including the destination when replacing an entry. An inode's write
right controls its bytes. On shared system-owned scratch and exchange roots,
add the sticky-directory rule so callers may create names but removal or
replacement also requires ownership of the entry or parent. Covering an
existing entry with a mount applies the same ownership check. World rights
do not confer ownership on an unscoped caller, including for a system-owned
entry. Kernel and init retain provisioning authority. A reachable
inode's owner can inspect and edit its ACL even with an empty owner mask.
Other callers need metadata access to inspect it. Read-only mounts prohibit
edits, and protected-namespace rules apply to both operations. ACL inspection
and editing follow the final symlink by default. Provide the same explicit
no-follow selection for both operations, using the existing pathname rules
for intermediate links and trailing separators. Authorize and perform the
operation on the same selected inode.

Each native directory has an access ACL for the directory itself and a
default ACL for new children. The default distinguishes file rights from
directory rights. The built-in default grants file owners read and write
and grants world read. For directory children it grants the owner
enumeration, entry modification and search (directory rwx), and grants
world enumeration (directory r). For both kinds the built-in default also
grants metadata to owner and world. Custom ACLs may grant read and metadata
independently. The built-in default has no tag entries.
Directory search is distinct from regular-file execute.

Access policy edits merge optional owner and world masks and selected tag
rules against the current inode policy under the same lock as replacements.
Directory defaults are replaced independently. The persisted format is the
same for merged and replaced policies.

At creation, copy the applicable default masks and tag entries to the new
inode, with the creator as owner. A new subdirectory also gets its own copy
of the parent's default for future children. Later changes to either parent
ACL leave existing children and their defaults intact. The owner can inspect
and edit the access ACL and the default ACL independently through the ACL
command. The same reachability, ownership and protected-namespace checks
apply to default ACL administration as to access ACL administration.

A creator can supply a complete access ACL in the native creation request.
It replaces the inherited access ACL, including when its masks are empty.
Keep the ordinary creation entry points usable without an ACL argument.
Validate the requested ACL, or snapshot the directory default under the
ordering used for creation, and install the chosen ACL before publishing
the name. A failed native create leaves no entry. Directory defaults govern
initial permissions and confer no authority to create in the directory.

Regular files receive execute only from an explicit grant. A compiler can
request it on a program output, the installer grants it on known programs
and scripts, and an owner can grant it later on a file. A directory owner
may explicitly grant file execute in the default ACL for future files.
Private homes and protected machine state retain their namespace and
provisioning rules.

Provide `/data/shared` as a system-owned, sticky exchange root where users
can create their own shareable directories. Apply sticky semantics to `/tmp` with ramfs ownership
and ACLs lasting until reboot. Keep the root of `/data` and machine trees
system-owned with world read and search as applicable. Retain the existing
hard boundaries on private homes, account state, machine configuration,
system-root remount, raw disks and privileged startup. ACLs can further
restrict these boundaries. The machine owner has only the explicit account
management grant described below. General administrative file authority
belongs to M37a.

An ordinary user may request a mount of an eligible secondary native volume.
Apply the same per-inode UUID comparisons on every ordinary mount. An unknown
owner or tag matches no local principal. Evaluate the remaining entries and
world rights normally. Only the protected account store establishes the
caller's identity and memberships. Files on one volume may name principals
from several installations. Creating a file records the caller's UUID even
when the volume came from another installation. Keep active system and data
volume reservations and raw-device grants in force. Any administrative
recovery override is a separate M37a policy decision.

Use one kernel authorization path for resolution, exec, open, inode I/O,
enumeration and mutations. Require both handle rights and current caller
authority on each operation through a retained or transferred file handle.
Retain M32's acquired private-home binding and retained-directory ancestry
checks. An ACL or membership change applies at the admission of the next
operation, including on open handles. Admission is the final successful
check of handle rights, inode ACL and current caller membership before the
operation proceeds. Order admission against ACL and membership publication.
If the membership snapshot changes before admission, retry authorization.
Work already admitted may finish. After a membership edit returns success,
every newly admitted operation uses the published change or a later edit.
Descriptor transfer never increases rights. Keep namespace changes and their
checks ordered by the existing namespace writer or directory lock. Give ACL
publication the same ordering as affected inode and namespace authorization.
Use referenced immutable membership snapshots and validate their publication
generation around authorization where ACL and membership can both change.
Never hold a global account guard across filesystem I/O or password hashing.

## Persistence and compatibility

Store the native ACL as one versioned `trusted.gultall.acl` ext4 attribute on
the inode, including the full owner UUID, the UUID of each tag entry and, for a
directory, its default ACL.
Use inline attribute storage when it fits and an exclusively owned
attribute block when it does not. Keep the encoded ACL within one ext4 block
and report exhaustion without committing part of an edit. The bound comes
from the storage representation. Inline-only storage would tie the number of
rules to the free bytes in each 256-byte inode. A separate path-indexed store
would need its own crash protocol for rename, unlink and inode reuse.
Use the existing journal for inode, attribute, allocation, and reclamation
updates. Complete exclusive attribute-block support in inode accounting, the
offline checker and orphan recovery before enabling writing. Existing paths
in `ext4/namespace.rs`, `ext4/orphans.rs` and `ext4/check.rs` reject external
attribute blocks. Report unsupported external sharing or other unsupported
storage features explicitly. Treat a malformed recognized ACL as an I/O
error and never fall back to default permissions for that inode.

The version-one attribute value starts with a version byte, a directory
byte (0 or 1), two reserved zero bytes and the 16-byte owner UUID. It is
followed by the access policy and, on directories, the default file policy
then the default directory policy. Each policy begins with the one-byte owner
and world masks and a little-endian 16-bit rule count. Each 20-byte rule has
the tag UUID, the one-byte allow and deny masks, and two reserved zero
bytes. Tags are strictly ordered by their UUID bytes. The nil UUID identifies
the system owner and is invalid as a tag. Rights occupy the low four bits
in the order read, write, execute and metadata, with the directory meanings
specified above. The native value has no additional padding between policies.
An external attribute block uses the ext4 block checksum and entry hash.
The native writer supports an exclusive external block containing only the
native attribute and rejects edits that would overwrite foreign attributes.
[Ext4 attribute layout](https://www.kernel.org/doc/html/latest/filesystems/ext4/attributes.html)

Use native ACL metadata on supported ext4 and ramfs. The optional virtio-fs
export is shared by guest accounts under the single guest identity mapped by
the host server. Document this in the mount description. Callers who can
reach the export receive the access the server permits that identity. Report
native ACL inspection and editing on the export as unsupported. Leave device
and IPC authorities with their existing grants.
Provision both live and installed system images with explicit read and
execute rights for intended callers of shipped programs, interpreters and
login actions. Apply ordinary data-file rights to shipped data.

M33 starts a new installed-data format. Fresh installation provisions the
UUID account store, bound private homes and shared exchange root. When
keep-data inspection finds an M32 account volume, Bitblast reports that
fresh installation is required and returns to layout selection before the
first target write. Fresh installation requires the operator's usual
explicit selection and confirmation. Booting an M33 root with M32 data
must report the unsupported format and refuse account admission.

## Accounts and commands

The protected account header keeps the 40-byte framing of M32 and sets the
version to 2. The 132-byte user records extend the previous fields with the
16-byte UUID at offset 112, followed by the record CRC32C at offset 128.
The local u32 account ordinal remains in the login and home-binding ABI.
It is local bookkeeping. Filesystem ACLs compare the UUID. A home binding
checks the partition, direct directory, ordinal, mode, inode, generation
and ACL owner UUID before admission or retained-data validation.

Use a versioned protected account store. Generate a fresh UUID for each
independently enrolled user and tag. Names resolve through the protected
store. Recreating a retired tag name assigns a fresh UUID. Retired UUIDs
are never reissued. Only UUIDs establish owner and tag matches for native
ACL checks. For M33 keep-data reinstall, validate the account snapshot,
partition and home bindings without writing. Preserve the original UUIDs,
ACLs, owner designation, automatic-login selection and password verifiers.
Refuse unsupported versions or a pending inconsistent update.

Use one init-owned mutation service with trusted kernel caller identity.
The active local machine owner can create and remove ordinary users and set
their tags. Any signed-in user can change their own password after proving
knowledge of the current password. Reserve removal of the owner and changes
to Administrator for separate approved policies. Publish password changes
without modifying automatic login. Removing its selected account makes the
existing selection ineligible, causing the next boot to use the greeter.
Keep removed users' home bindings and a non-authenticating tombstone. Their
login names stay reserved and their files keep the retired owner UUID. This
makes removal non-destructive and prevents reassignment by recreating the
name. Only init can admit sessions. Reject removal of a record with a live
session or pending admission.

Serialize account edits with authentication and admission where they touch
the same record. Stage user creation with a durable intent that reserves the
UUID and authorizes provisioning exactly one private home. Validate the home
binding before publishing the complete account record. Recover a pending
intent before login or further mutations. Atomically replace the protected
database using the native journal, and expose the committed membership
snapshot to the kernel before returning success. Preallocate the snapshot
and any state needed for publication. Define recovery for uncertain device
completion and fail closed if the committed state cannot be established.

Expose add/remove, password change, membership administration, and ACL
inspection/editing as native commands with embedded manuals generated from
their definitions. Collect passwords through a foreground masked prompt,
clear owned buffers and protected IPC copies, and exclude password bytes
from argv, environment, history and diagnostics. Reuse the serialized Argon2
worker and protected credential transfer from M32. Reject unauthorized
requests before expensive work. Update the syscall reference and both native
wrappers alongside any ABI changes.

### Protected store and publication

Init serializes updates for the exclusive local session. Each greeter
loads a fresh protected snapshot, and its verifier joins before init
starts the signed-in account update worker. The worker sends replies through
the matching kernel session scope. It completes or retires before another
greeter starts.

The protected `state/accounts` file holds the account records.
`state/account-intent` temporarily holds a complete enrollment record with
an unbound home marker. Recovery is idempotent. It checks for collisions,
provisions or verifies the matching private home, atomically replaces the
account records and removes the intent. An incomplete enrollment prevents
login or further mutations until recovery establishes its state. Keep-data
inspection refuses a pending intent without writing to the partition.

The protected `state/tags` file holds the tag registry and membership records.
An absent file represents an empty registry. Its version-one header carries
the tag and membership counts and a CRC32C. UUID-ordered tag records retain
retired names and UUIDs. Membership records are ordered by user UUID then
tag UUID. Each record has a CRC32C. The installer and init reject malformed
records, duplicate active tag names and UUID references missing from the
protected store. Init prepares a replacement kernel snapshot before
committing a tag update. Publishing consumes that snapshot without
allocation. An uncertain store error revokes the active session instead
of continuing authorization with a potentially stale snapshot.

A standalone format of an eligible secondary ext4 partition assigns its
new root to the authenticated formatter's UUID. Format performed by Bitblast
assigns the system UUID. Root directories are initially searchable and
readable by world. For an older supported native inode with no ACL attribute,
the compatibility policy uses a system owner, world read and metadata, and
world search on directories. Execute still requires an explicit ACL. The
production greeter and unscoped diagnostic callers receive world rights.
Kernel and init retain provisioning authority. The legacy ramfs boot
qualification profile preserves its existing diagnostic access context.

## Qualification

Install and boot a production image with the M33 splash. Use the guest CLI to
create two users and a tag. Grant and deny access on shared files and exercise
the results through `cat`, shell redirects, executable and shebang launch,
directory traversal, and rename. Exercise multiple matching tags, owner and
world access, ACL changes through retained or transferred handles, private-home
isolation, and denied modification of machine files. Verify both accounts and
file ACLs after reboot. Change a password without changing automatic login.
Remove an account, reject its old credentials, and verify that its home and
file ownership persist. Attempt keep-data reinstall with M32b data and verify the
unsupported-format diagnostic and unchanged EFI, system and data partition
digests. For an enrolled M33 volume, compare retained bytes before reinstall
and before first boot. Verify the original credentials, home bindings and ACLs
after boot. Exercise allocation and storage
failure during account and ACL mutations and inspect recovered state after an
interruption. Use the existing M32 login, file-binding and installer fixtures
for regressions.

On two independent installations, create the same login and tag names and
verify their UUIDs differ. On a secondary volume, give the first installation's
tag read access to a file with no world rights. On the second installation,
verify the same-named user cannot edit its ACL or read it via the same-named
tag. Verify a world-readable file remains readable. In a directory granting
world creation and search, create a file and verify it retains the second
user's owner UUID when returned to the first installation. After keep-data
reinstall of the first system, verify the original owner can edit the ACL and
a different member of the original tag can again read the protected file.

### Creation defaults and overrides

In a reachable directory with the built-in default, create a valid shebang
script by shell redirection. Verify the owner can read and write, another
account can read and stat the file, and direct launch by the owner fails
for lack of execute. Copy it as the second account into a writable
directory and verify successful creation under the destination default.
Set a tag grant and owner execute in the directory's default file ACL, then
create a second script. Verify the second script launches, the tag grant
was copied and the first script's ACL is unchanged. Create a third file
with an explicit owner-only read/write ACL in the same directory. Verify
it has neither the tag grant nor execute. Submit an invalid ACL on create
and verify no name was published.

Create a subdirectory, change the parent's default, then create a file
inside the subdirectory. Verify it receives the subdirectory's saved
default. Change that default through the ACL command and verify only
subsequent children receive it. After reboot, verify the stored ACLs and
defaults. Launch a shipped command and login action and verify a compiler
or native creation client can explicitly produce an executable in a
directory using the built-in default.

### Copy and cross-mount move

Give Alice write and metadata access to Bob's existing destination. Hold a
read handle open while Alice overwrites it with `cp`, then repeat with a
cross-mount `mv`. Verify the new bytes through the old handle and check the
destination inode, owner and ACL after each overwrite. Repeat with absent
destinations and verify Alice's UUID and the destination directory's default file ACL. Deny source
removal after a permitted cross-mount copy and verify nonzero status, the
intact source and the complete destination.

### Lookup and ACL administration

Grant a second account search alone on a directory and read alone on a
file inside it. Verify `cat` by known name succeeds, directory enumeration
fails, and a metadata request on the file fails. Remove search and verify
both direct and symlink lookup of the file fail. Have the owner clear the
file's owner mask, inspect its ACL and restore read access through a
reachable path. Give a final symlink and its target distinct ACLs. Inspect
and edit each through the link pathname using the two selection modes and
verify that only the selected inode's ACL changes.

### Shared host export

Use two successive guest logins with the same host export. Verify each can
read and update a server-writable file and see the other's update. Have both
attempt a write the server denies to its mapped identity. Verify the bytes
are intact and native ACL inspection and editing return unsupported.

### Membership revocation

Give the machine owner read access to another user's shared file solely
through a tag. Open it and transfer a readable handle to another process
in the same session. With the file ACL fixed, pause one read immediately
after admission and remove the reader's tag membership through the owner
command. Once the command succeeds, resume the admitted read and verify it
can finish. Fresh reads on both handles must return access denied. Repeat
with a read paused before admission so publication wins that ordering.
After reboot, verify the unchanged file ACL, absent membership and denied
read through a fresh open.
