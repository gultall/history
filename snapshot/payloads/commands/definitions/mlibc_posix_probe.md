Run `mlibc_posix_probe LINK` with a symbolic link whose target is `target`.
The probe checks full and truncated link targets, regular-file and directory
errors, monotonic sleep and invalid sleep durations. It also checks native
futex wake, timeout, word mismatch and invalid addresses, then exercises
working directories, symlink creation, rename, path resolution, and directory
enumeration, metadata, timestamp updates, and shared descriptor cursors and
pipe lifetime, pthread synchronization and static TLS, and the hosted
spawn, wait, system and popen paths. Run
from a fresh writable ext4 directory. The probe creates scratch links and
prints a success marker or returns a nonzero status with a diagnostic.
