From the machine owner's direct login or as Administrator on an installed
system, run `runas Administrator /bin/remount-root`. The command needs an
applicable Run As rule and always requires a fresh password comparison.
For delegated Administrator, enter the password of the originating login.
The broker records the authorized launch in the audit journal.

The command remounts the current boot's system volume. Administrator can edit
its files and ACLs while it is writable. Ordinary accounts remain subject to
their file permissions. The next boot mounts the system volume read-only.
