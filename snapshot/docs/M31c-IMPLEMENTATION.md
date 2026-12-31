# M31c shell job control

The Rust shell in Terminal and recovery uses the same evaluator and native
job launch path. An unquoted trailing `&` launches one external command,
including one reached through an alias. Shell-local builtins require the
foreground. Job IDs increase within the shell. `jobs` polls each completion
and caches the status once available, then closes the kernel handles for
completed jobs. `wait [%job]` collects one result, or all results in launch
order. Its status is the last result collected (zero with no jobs). `fg
[%job]` selects the named or latest tracked job and collects its result.
A job that already exited reports its status without changing the lease.
A successful background launch returns zero. A missing job reports an error
with status 1. Exit statuses use the existing normal/abnormal shell mapping
with status 130 for kernel job interruption.

A new job requires an active session endpoint whose lease the caller leads.
The session owns the launch relationship and the private controller names
the child lease. An ordinary descendant joins the parent's job automatically
at runnable publication. A deliberate new job, such as a command from a
nested shell, has its own input route and cancellation scope. A job leader's
exit cancels remaining members. Session shutdown and lender death also cancel
the jobs they own, including jobs that have never borrowed input. Each shell
job has one direct completion today. The kernel membership transaction can
link multiple process pins for an interruption scope. M31d still needs a
launch plan for peer stages and stage-indexed completion handling.

A background launch installs the child's endpoint with a suspended input
lease. Writes follow the existing console output policy and can interleave
with the edit. Background console reads fail EACCES. Programs that need input
must handle that result or await foreground selection before reading. The
lender's controller can activate the lease once using the ordinary shared-FIFO
handoff. If release/revocation or exit races foreground selection, the
session and lease checks arbitrate the transition. An exited recipient returns
its completion. The existing route reset, presentation reset, and input
synchronization restore the prompt. Isolated borrowers retain the M31a input
disposition. Ordinary reports, including the physical key transitions in the
chord, retain their held-state and typeahead accounting.

The seat resolves Ctrl+C against its currently routed job at complete keyboard
report publication, independently of shell or command reads. The job membership
lock arbitrates admission against cancellation. The process terminal lock
chooses the first committed terminal record across exit, fault and interruption.
Ordinary kernel task cancellation wakes parked console writers and device
readers. Accepted hosted output stays FIFO-ordered before the recovery marker.
A new foreground job gains interruptible members at runnable publication.
During `wait` the shell keeps its own lease and the waited-on job stays in the
background. Ctrl+Z, stopped jobs and pipelines remain outside M31c.

Session state serializes lease changes and ownership links. The seat locks in
source/core/FIFO order, dropping the short FIFO lock before requesting
cancellation while the core still pins the selected route. Each process has
embedded membership links. Runnable publication adds one retained process pin
under the open job lock. Ordinary retirement unlinks its own pin directly.
Closing the job records the terminal cause and transfers the whole member list
to the I/O worker in a constant number of link updates. Admissions observe the
closure, including a pending lender's request to start a separately scoped job.
The process terminal lock preserves a prior result and checks for a committed
job cause before recording a later exit or fault.

The preemptible I/O worker dequeues one process at a time, releases its queue
lock and applies ordinary termination. It alternates cancellation with pending
I/O recovery when both have work. Final completion waits for all process pins
to be released. The separate session launch pin is removed during I/O recovery.
Hosted or explicit session close detaches the session list before cancelling
its jobs. The shell reserves its job slot and display text before launch.
The common single-completion wait with infinite or zero deadline uses direct-mapped
storage in the existing task frame and can observe exit even with no available heap backing.

[Syscall contracts](SYSCALLS.md#m31c-console-job-launch)
