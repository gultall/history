Run `acl get PATH` to display the owner UUID and all policies on an inode.

Use `acl set PATH --owner MASK --world MASK` to replace the access policy.
Repeat `--tag UUID ALLOW:DENY` for tags or `--user NAME ALLOW:DENY` for
individual accounts. Both masks are required. A replacement clears rules
omitted from its arguments.

For example, give the owner read, write and metadata access and grant read
access to members of the project tag:

```sh
acl set notes --owner rwm --world none --tag "$(tag show project)" r:none
```

Use `acl edit PATH` with one or more options to change the existing access
policy. Omitted masks and unmentioned rules keep their values. Use `--owner`
or `--world` to replace one mask, `--tag UUID ALLOW:DENY` to add or replace
one tag rule, `--user NAME ALLOW:DENY` to add or replace one user rule,
and `--remove-tag UUID` or `--remove-user NAME` to remove a rule. Use
`--user-uuid UUID ALLOW:DENY` or `--remove-user-uuid UUID` when a local
name is unavailable. Removing an absent rule
succeeds. Mention each typed UUID at most once per invocation. The kernel applies
the edits atomically against the current policy.

Use `acl default-file PATH --owner MASK --world MASK` or
`acl default-directory PATH --owner MASK --world MASK` to replace a
directory's defaults for new files or subdirectories. Both accept repeatable
user and tag rules just like `acl set`. Existing children keep their permissions.
New subdirectories also receive their own copies of both defaults.

A mask is any subset of `rwxm` or the word `none`. On files the rights
mean read, write, execute and metadata access. On directories they mean
list entries, modify entries, search by name and metadata access. Specify
tags as 32 hexadecimal UUID digits. Each right can appear at most once in
a mask. The owner mask applies to the owner. For other callers a matching
user or tag deny wins, followed by a matching allow and finally the world mask.
Names resolve to stable UUIDs. Inspection displays user names when available.

Use `--nofollow` before the operation to select the final symlink itself.
Use `--` before a path beginning with a dash. The older positional
replacement syntax `PATH OWNER WORLD [UUID:ALLOW:DENY ...]` remains
available for scripts. ACL changes require reachable ownership and a
writable native filesystem. Virtio-fs uses the server's permissions.

Exit status is 0 on success, 1 on operation or output failure and 2 on
invalid invocation.
