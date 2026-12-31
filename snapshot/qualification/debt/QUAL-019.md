# QUAL-019 · Process fixture cleanup accounting

**Open.** Resolve before relying on the full process suite for reclamation
evidence or before M62 release qualification, whichever comes first.

The final comparison in `kernel/src/process_tests.rs:422` fails after
the process and environment checks. M46d independent KVM runs with
128 MiB on one and four CPUs returned three fewer free frames than at
baseline, with identical live heap counts and commitments. The accepted
M46c one-CPU log shows the same delta. Both M46d guests exited 35.
The cause is unresolved. This masks later regressions in the suite.

Separate, passing operation-level rollback checks and the pre-existing
delta permit separate investigation. This does not waive changed-path
recovery checks. Identify the three frames and their ownership, correct
any leak or adjust fixture lifetime accounting based on evidence, and
restore exact cleanup on one and four CPUs. Do not add a tolerance.
