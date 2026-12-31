# WELCOME-001 — Store suppression and tip position in one welcome.jsonc

**Resolved in independent [M43a review](../../MILESTONE_REVIEW.md).** Welcome stores both `suppress` and `next_tip` in `~/etc/welcome.jsonc` using conditional inode-matched replacement so overlapping instances compose suppression and tip-position updates without clobbering each other. Legacy `~/etc/welcome-position.jsonc` values migrate on demand while preserving existing suppression. Installed KVM qualification (`welcome` phase) verified legacy upgrade migration, tip advancement and wrap, overlapping instances, suppression on subsequent login, and fresh-account persistence without creating `welcome-position.jsonc`.

## Original finding

Welcome stores the per-account `suppress` boolean in `~/etc/welcome.jsonc`
and the zero-based `next_tip` position in `~/etc/welcome-position.jsonc`.
The original design split the files so saving the next tip could not
overwrite suppression.
[Welcome settings](../../payloads/welcome.rs#L22) ·
[M32 design](../../docs/M32-DESIGN.md#login-actions-and-welcome)

Use `~/etc/welcome.jsonc` as the single settings file for both keys. Carry
forward the saved position from `welcome-position.jsonc` when the unified
file has no `next_tip`. Preserve the existing suppression setting during
migration and preserve the other key when either value is saved, including
when two Welcome instances overlap.

Verify that an existing account with split settings keeps both values on
upgrade, that tips still advance and wrap for an account that shows Welcome,
and that **Don’t show Welcome again** still takes effect on the next login.
On a fresh account, verify that both settings persist in `welcome.jsonc` and
that Welcome does not create `welcome-position.jsonc`.
