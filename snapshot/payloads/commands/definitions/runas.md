Use `runas TARGET PROGRAM [ARG ...]` on an installed system or on live media
booted with the data volume prepared for that image. TARGET is the
canonical account name. A program pathname is resolved using the caller's
namespace and permissions. Bare names search `/bin` and then
`/usr/local/bin`. The selected target starts in its home directory with
the caller's standard streams. The command waits for the program and
returns its exit status.

The live `user` account can launch as Administrator with its live password
(initially `password`). On an installed system, the directly signed-in
machine owner and Administrator can use
`runas Administrator /bin/remount-root` to make the system volume writable.
This command always requires a fresh password comparison. When requested
by delegated Administrator, the comparison uses the originating login.

When policy requires verification, the trusted graphical prompt displays
the effective caller whose password is required, the target and the resolved
absolute location of the executable or script.
Escape cancels the request. Timeout rules can reuse a successful comparison
for eligible requests in the same Terminal. Always rules prompt for each
request. Never rules waive the password.

For graphical Run As, right-click an application in Menu or its desktop
shortcut and select **Run As…**. Enter the target account name. The same
policy applies. Timeout rules require fresh verification because the request
comes from outside a Terminal.

If communication fails after submission, runas checks the existing request
and reattaches to its original completion when available. It prints the
request ID if the outcome or exit status cannot be recovered.

Use `runas --forget` from an active Terminal to
invalidate delegated-launch verification for that Terminal. Other Terminal
instances keep their own verification state. The command reports failure
when the requesting process has no live hosted Terminal or the session
broker is unavailable.
