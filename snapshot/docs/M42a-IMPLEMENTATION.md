# M42a file ownership and Administrator authority

## Transferring ownership

In File Manager, open Properties, choose Change Owner on the General tab,
enter the canonical account name and select Transfer. An active ordinary
user can give an inode they own to another enabled ordinary local account.
Administrator can also transfer items covered by the existing volume
administration grant. The machine-owner designation carries its existing
account-management authority.

Call 55 uses a retained native filesystem handle and compares the owner UUID
from Properties against the current ACL. The handle forces the operation to
address the selected inode even when its path is reused. An already detached
selection or ancestor route fails. The existing Permissions controls edit the same retained
selection. The account resolver pins the recipient's protected UUID
against account retirement while the operation runs. The VFS checks current
ownership, mount write authority, ancestry and protected namespace under the
same writer used for ext4 namespace and ACL mutations. Ramfs uses the parent
and inode mutation locks. Mount roots, protected account and audit stores,
reserved storage and Trash roots, and account home and Trash bindings retain
their protection.

The update stores a single amended ACL value. It preserves the owner mask,
world mask, tag rules and directory defaults. The recipient gets owner rights
on subsequent authorization, and the former owner uses their remaining ACL
rights. Files already open are checked under current authority at the next
operation admission. Directory transfers apply to the selected inode. The
original namespace and home traversal rules remain in force.

Native ext4 journals the ACL update alongside its normal inode and attribute
changes. Recovery follows the native filesystem transaction rules. If a
storage error leaves completion uncertain, reopen Properties and inspect the
owner before retrying. Cancellation while editing the recipient field makes
no filesystem request. Ordinary transfer uses the filesystem journal and
does not add a persistent audit stream.

## Machine administration

On an installed system, init admits the authenticated direct machine owner
and effective Administrator to enrollment, retirement, tag changes,
automatic login, Administrator sign-in settings, delegation policy and
audit inspection and repair. Maintenance uses its own handler. A delegated
Administrator remains eligible with direct sign-in disabled. Direct
Administrator must belong to the admitted enabled login. The account service
validates the authenticated sender on use and repeats live admission checks
before protected updates.

Operations that already require fresh authentication keep that requirement.
The directly signed-in machine owner uses their current password. For an
Administrator request, init sends a private prompt with a single-use reply
endpoint to the trusted seat worker. A direct session verifies Administrator's
password. A delegated session verifies the original login's password. The
account worker retains the exact request and its inputs. The comparison
applies to that request and is rechecked against the sender, session,
terminal and job generations at admission. Existing audit funding, recording,
atomic policy replacement and session retirement apply.
The existing 512-byte administrative audit cells now populate bytes
96 through 111 with the originating account UUID and bytes 112 through
119 with the little-endian transition ID. Earlier records have zeroes in
these slots and keep their existing checksum and sequence format.

Clock changes use the same account admission before bootstrap submits the
RTC update. The trusted remount executable keeps its brokered one-shot
grant and always requires fresh verification. An Administrator remount
can use the configured machine-owner rule when no rule matches its own
principal. The audit continues to record the real effective and originating
identities. Local power transitions retain credential and session rechecks.
An installed delegated Administrator can request them with direct sign-in
disabled.
