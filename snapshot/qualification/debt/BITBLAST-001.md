# BITBLAST-001 — Storage layout promises review before account setup

**Resolved in independent M32a corrective review of 15480fd.** Reported during M32a validation. [M32a debt gates](../../milestones/32/32a.md) · [Bitblast storage controls](../../payloads/bitblast/ui.rs) · [Installer page selection](../../payloads/bitblast.rs)

Start a fresh install and choose a valid partition layout. The storage
page's primary button says **Review layout**. The custom partitioning
page uses **Review**. Advancing a fresh install opens account setup, with
review available after account enrollment.

Verify that the primary action on each storage page names the next screen.
Exercise both fresh install routes and the keep-data route, which can
proceed to review without enrolling users.

## Correction submitted

In `c0b1dcb`, the suggested and custom storage pages say **Set up
accounts** before enrollment. The custom editor opened from an approved
review says **Back to review**. An invalid proposal can still reach the
blocked review to explain why installation is unavailable.

QEMU/KVM exercised both fresh routes and return to an approved review.
Its label assertion failed on the earlier image with **Review**. The
same-disk keep-data guest proceeded directly to review and preserved the
retained partition digest. Independent disposition remains pending.

## Independent disposition

The independent KVM run observed setup from both fresh storage routes, the return from the custom editor to approved review, and direct review for enrolled keep-data installs on both layouts. Both preserved the retained partition byte for byte.
