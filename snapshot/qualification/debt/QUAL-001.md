# QUAL-001: migrate historical native seat-sharing qualification

**Open. Assigned to M62.**

Status: open; newly recorded M15e qualification maintenance, subject to independent
review. This record changes no acceptance criterion or input-authority guarantee.

`tools/qualify_m12d.py`, `payloads/seat_probe.c`, `payloads/seat_races.h` and
`payloads/seat.rs` predate the approved M15e domain model. Their native launch
fixtures assume manager rights 9, ambient raw opens, version-2 input grants and
shared recipient queues. Current production paths deliberately reject those
ambient opens/grants and derive recipient-led diagnostic domains with fresh
queues. Running the old native profile unchanged cannot qualify the new contract.
It was not run or reported as passing for M15e.

The production M15e suite exercises authorized diagnostic raw opens and seats,
ordinary-client denial, child-domain revocation and parent-domain independence.
The real-keyboard C/Rust and line-consumer fixtures have been migrated and run.
Internal seat race mechanisms still compile, and exact-resource fixtures now
include deferred process destruction, but this does not establish that the full
historical native seat profile passes.

Restore that additional profile before citing it as qualification evidence:

- Bootstrap explicit diagnostic domains and authorized open-v2 descriptors.
- Use spawn-v3 plans and verify startup-v4 roles and actual manager masks.
- Replace old cross-domain shared-queue expectations with fresh recipient queues,
  preserving same-object sharing tests where the current contract permits it.
- Preserve controlled source-removal, reservation/SYNC, binding, LED, cancellation,
  allocation-failure and exact-resource checks; drive real guest operations.
- Run the migrated profile on one and multiple CPUs and inspect its evidence.

This is disclosed as a nonblocking historical-harness gap, not a runtime exception
or a waiver of M15e's required demonstrations. The independent reviewer may
require additional coverage for M15e. M17's protected compositor, retained-handle,
concurrency and replacement qualification gate remains fully required. No debt
closure or new milestone deadline is declared by the implementation agent.

## Independent M15e review checkpoint (2026-11-17)

R15E-02 in MILESTONE_REVIEW.md identifies missing mandatory M15e coverage that
this historical-harness debt cannot waive. Supply equivalent focused coverage
before M15e acceptance; migration of this particular harness is optional for
that purpose. Restore it before citing its results again. Resolve its remaining
input-authority/replacement coverage gap no later than M17 acceptance, consistent
with that milestone's existing qualification gate. This debt remains open; no
runtime defect or mandatory current validation is accepted for deferral.

## Independent corrective review (2026-11-17)

Review of `d8cc9ef` independently executed the expanded M15e one-CPU virtio and
four-CPU PS/2 authority matrix, including populated-queue copy/commit windows,
shared console delegation, open/grant publication, observed parked readers,
pending LED drain and session failure/retry/closure. This resolves R15E-02's
specific missing coverage; see `qualification/evidence/m15e-rereview/` and
MILESTONE_REVIEW.md. It does not qualify or repair the historical harness.
QUAL-001 remains open with the existing conditions and M17 deadline. The later
founder instruction “assume thinkpad approval” resolves R15E-04 by an explicit
acceptance exception; it does not change this debt or claim a new hardware run.

## Independent M17 disposition

The M17 input-authority and replacement coverage gate is satisfied at `a62af90`. Protected desktop, keyboard/PS2 and pointer runs on one and four CPUs exercised fresh input, old endpoint closure, domain withdrawal, in-flight operation and grant checks, and LED drain. The historical harness remains open and requires migration before its results can be cited. The separate M17 graphics grant finding is tracked in the milestone review. [Independent evidence](../evidence/m17-review/results.json)
