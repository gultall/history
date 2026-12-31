# DESKTOP-010 — Middle-clicking a Quick Launch icon should remove it

**Closed at M36a acceptance.** The M34a shell handles left and right clicks on Quick Launch icons and ignores middle clicks. The founder requested that pressing and releasing the middle button on the same icon remove that shortcut from the signed-in user’s Quick Launch strip. M36a moves the strip into the desktop shell and owns this change. [Current input handling](../../payloads/compositor/window.rs) · [M36a desktop shell](../../milestones/36/36a.md)

For acceptance, pin three programs and open a window for the middle one. Middle-click its Quick Launch icon. Verify that the shortcut disappears, the other two shortcuts retain their order, and the same application window remains open with no additional instance. Sign out and back in and verify the two remaining shortcuts retain that order. Pressing on one icon and releasing over another should leave both in place.

Independent KVM review of `83cc8de5` verified same-registration middle-button removal, cross-icon release cancellation, the retained running task, persisted sibling order after relogin and separate account preferences. Repeat the affected checks if corrective work changes routing or task presentation. The overall milestone requires corrections. [Review](../../MILESTONE_REVIEW.md)

Independent corrective review revalidated this gate on production media at `efb0246f`. The complete installed KVM demonstration passed. [Corrective review](../../MILESTONE_REVIEW.md)

The final independent demonstration on the corrected production image passed this gate. [Acceptance review](../../MILESTONE_REVIEW.md)
