# BUILD-001 — Full system builds take more than 40 seconds

**Resolved at M38c acceptance.** Independent profiles met the 70% incremental rebuild improvement target. Five default-budget production builds passed after the parallel validator correction. [Independent review](../../MILESTONE_REVIEW.md)

During M38a development, the founder reported that a full host build of the
installed Gultall image takes more than 40 seconds. This slows down the
edit, build, and guest-test cycle. The reported time has yet to be broken
down by build stage.

Reproduce with `python3 tools/gultall.py build --system`. Record host
configuration and elapsed wall time for clean builds, no-change rebuilds,
and builds after editing a single payload.
Measure payload compilation and linking, kernel compilation, and image
packaging separately. Use those measurements to identify avoidable work
and verify that any improvement still rebuilds affected outputs after
source or configuration changes.

[M38c scope and demonstration](../../milestones/38/38c.md) · [Host build entry point](../../tools/gultall.py)

M38c recorded the clean and incremental build timings, added dependency-based
reuse, and removed the RAM-root seed inventory dependency. See the
[measured results](../evidence/m38c/README.md#host-build) for independent review.
