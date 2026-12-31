Run `reboot` with no operands from the active local graphical session.
Scripts and background jobs in that session may also run it. The system
flushes native storage and retires running processes before it restarts it.

A rejected request or failed storage flush reports an error and leaves the
system running. Jobs outside the active local graphical session lack this
permission.

Use `reboot --force` to request a restart after a persistent storage
I/O failure. The system attempts to flush each volume and reports
failures in the kernel log. Recent writes to a failed volume may be lost.
