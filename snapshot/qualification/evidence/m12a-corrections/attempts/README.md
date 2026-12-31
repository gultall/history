# Development attempts

These logs retain development failures and intermediate dirty-tree passes. They
are not final-source qualification. cpu4.log is the partial first SMP fixture
which stalled because the waiter/child/reaper placement was not constrained; it
was interrupted. Its stale preexisting result JSON was deliberately not archived.
The initial local QMP startup was denied by the sandbox; an approved local-socket
retry ran the guest tests. Other failures were fixture compilation, a device
CONTROL test missing required WRITE authority, and a demand-OOM fixture touching
a reserved rather than demand page or needing fewer frames than eager allocation.
The corrected OOM fixture faults in a distant unpopulated page-table subtree.
Later logs preserve intermediate passes; final clean-source evidence is archived
separately after all required reruns. No independent review evidence was changed.
