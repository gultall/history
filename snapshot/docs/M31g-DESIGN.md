# M31g job suspension

M31g extends the existing console job and pipeline supervisor. The console
router requests a stop on the active lease's job at complete keyboard-report
publication, using the same authority boundary as M31c Ctrl+C. The original
lender observes a stop through its job controller. Final retirement still
uses the completion capability. A job can stop repeatedly before it exits.

## Execution and retirement

A stop closes execution admission for the job and covers its pipeline
supervisor and ordinary descendants, regardless of stream bindings. The
scheduler counts active continuations under the job's execution lock. It
releases an active count after leaving the task stack and address space.
Dispatch rechecks the same lock before executing a continuation and retains
stopped runnable continuations in an intrusive job queue. Resume splices that
queue into a CPU run queue. Selection routes each held continuation back to
its prior CPU before dispatch. These transitions require no allocation and
impose no population limit.

The lender's `JOB_WAIT_STOP` returns a stopped event after every admitted
thread is quiescent and the console input route has returned to the lender.
Threads reach a safe boundary when preempted in user mode, at the end of a
syscall or page fault, or while waiting at an audited blocking point.
Scheduler ownership transfer and the execution lock prevent a concurrent
wake from escaping the stop.
An in-flight spawn can still publish an ordinary descendant into the same
job. A stopping job cannot publish a separately scoped job.

A pipe waiter has dropped its VM and pipe guards when it parks. The wait
and staged write bytes stay owned by the original continuation. Readiness
may arrive while stopped. The waiter can consume nothing from the pipe
until execution admission reopens. The same scheduling rule applies to
the supervisor waiting for a stage completion. Pipe data, endpoint
references and stage-indexed results survive stops.

Other stop-safe sites include console input and output, device-event
readers, IPC waits, thread completion and userspace synchronization waits.
An IPC receiver retains its FIFO position. A stopped thread also retains
its existing userspace mutex ownership and semaphore grants. Programs
sharing those application resources can wait until the stopped job resumes
or retires. In-flight work that owns shared kernel resources must drain to a
safe boundary. Ext4 writes, for example, hold the checkpoint write guard
during block I/O. A kernel log follower releases its shared cursor lock
before waiting for a new record and checks both the ring and the cursor
again on wake.

Terminal cancellation takes priority over suspension. The existing I/O worker
delivers cancellation to each member. A terminal job retains its held
continuations until cancellation delivery covers the batch. Cancelled tasks
can run existing unwinding and retirement. Committed terminal results still
win. Stopping preserves completions and membership. Stop and teardown
allocate no backing storage after launch.

## Console authority and shell

The session serializes stop handback with release, replacement acceptance,
exit recovery, session close and foreground selection. The lender recovers
presentation and input while the outgoing branch stays suspended. The job's
launch controller and controllers returned by accepted replacements share
handback state for the original lender, parent lease and recipient. Handback
identifies the currently selected direct branch by its job and recipient and
retains its leaf, including a nested loan. Foreground resumption restores that
leaf or its nearest live suspended ancestor below the lender before opening
the execution gate. Background resumption keeps the lender's input. Successful
acceptance clears any handback retained from the prior loan. Job control can
span replacement loans while endpoints, reclaim and offer operations continue
to address their individual leases.

The session's published job members retain access to their handback state
until member retirement. Direct regrant admission checks the active ancestry
and each retained branch, including nested loans on that branch. Suspension
and background resumption preserve lease liveness. Release, revocation or a
terminal ancestor removes the branch's authority for admission purposes.

The founder approved resuming a console read across `fg`. The parked
continuation retains its endpoint. On resumption it rechecks input authority
before consuming from the new route. A route change can invalidate the
seat-reader snapshot, which uses the existing EOVERFLOW/SYNC mechanism.
The standard command input adapter synchronizes and retries. An operation
with a committed positive prefix returns that prefix under its existing
rules. Background reads retain Gultall's EACCES behavior. Permanent release,
revocation and session close retain their existing failure rules.

The shell reserves job storage and display text before launching interactive
commands. A stopped job is reported and retained without allocating the
record. `wait` reports 148 for a stopped job and keeps it available to
resume. `fg` waits for either another stop or the final completion. The
pipeline supervisor still returns the last stage's exit status.

[Syscall contract](SYSCALLS.md#m31g-console-job-stop-and-resume)
