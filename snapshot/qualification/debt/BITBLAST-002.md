# BITBLAST-002 — Account setup needs password visibility and clearer controls

**Resolved in independent M32a corrective review of 15480fd.** Reported during M32a validation. [M32a debt gates](../../milestones/32/32a.md) · [Bitblast account form](../../payloads/bitblast/ui.rs)

On the fresh install account setup page, Password and Confirm password
are masked and there is no visibility toggle. **Add account** appears
under the account list, away from the fields it submits. After selecting
an enrolled account, that location instead shows **New account…**.

The founder requested an eye control to reveal and re-mask the password
being entered, with passwords masked by default. Place **Add Account**
below the username and password fields. The founder suggested putting
**Delete Account** by the list so the action operates on the selected
pending enrollment.

Verify that the eye control toggles visibility during entry, that Add
Account submits the draft from below its fields, and that any deletion
control removes only the selected pending enrollment. Exercise deletion
with an automatic-login selection and check that the list and review
remain consistent.

## Correction submitted

In `c0b1dcb`, separate eye controls reveal and re-mask each draft field.
**Add Account** sits below the fields. **Delete Account** beside the
list removes the selected pending enrollment. The first surviving
account becomes owner if the original owner is removed. Surviving
account IDs stay stable, and deleting the automatic-login account
turns that option off.

QEMU/KVM verified masking, each eye toggle, enrollment by clicking
**Add Account**, and deletion of the automatic-login account before
review. The earlier image kept its password masked at the eye-control
location. The target disk digest stayed identical. A separate fresh split
installation provisioned both accounts and booted detached into the
selected automatic-login account. Independent disposition remains pending.

## Independent disposition

The independent KVM run exercised both password visibility controls, draft submission, and deletion of the automatic-login account. In a second scenario the reviewer deleted the first pending account while the second was selected for automatic login. The installed owner, home UID and automatic target all retained the second account’s original ID, 1001. The detached system opened its desktop and Terminal.
