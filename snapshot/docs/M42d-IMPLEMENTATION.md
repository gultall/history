# M42d Graphical Run As

The desktop shell offers **Run As…** on executable entries in Programs and
Menu search and on desktop application shortcuts that resolve to such entries.
The account selector accepts a canonical local account name. The desktop shell
pins the launcher snapshot while the selector is open. The worker reopens
the descriptor and rejects a missing registration or a changed name,
executable, or argument list. It passes the executable and descriptor
arguments as counted arguments. The ordinary
launch path continues to use the current desktop account.

The shell's work thread starts the packaged `/bin/runas` client as an ordinary
member of the signed-in session. The client talks to the M37a broker with its
kernel-authenticated identity and waits for the delegated process to finish.
The broker owns policy, trusted password entry, audit, and publication. The
target gets its own effective identity and home, and it can connect to the
originating compositor. Its lifetime stays tied to the waiting client and
origin login. A graphical invocation has no hosted terminal, so a timeout
rule requires a new password comparison. The selector handles only an account
name. It uses normal shell input capture and is dismissed when that capture is
reset. The trusted prompt uses init's existing exclusive seat and display
handoff. [Broker and trusted prompt](M37a-DESIGN.md) ·
[Administrator authorization](M42a-IMPLEMENTATION.md#machine-administration)

The packaged desktop shell invokes the CLI with `runas-graphical` as
`argv[0]` and a single startup grant carrying `SEND | SHUTDOWN` on a private receipt
endpoint. The CLI sends one signed little-endian 64-bit admission result,
zero on successful publication with a completion handle and a negative errno
on failure. If sending the receipt fails, the client shuts down the endpoint
so the shell can report that the outcome is unavailable. The desktop shell polls
the receipt and the client completion without waiting for the delegated app.
If the client retires without a receipt, the shell reports a launch failure.
One graphical admission can be pending in the shell at a time. Closing the
receipt after admission leaves the client and application running.

There are no kernel or syscall contract changes. The syscall reference and
both SDKs still describe the same endpoint, process launch, and wait
operations used by this path.

Run `just qualify-m42d SYSTEM ENROLLED OUTPUT --accel kvm` to exercise the
user interface with an enrolled fixture disk and a disposable installed image.
