# DESKTOP-009 — Open-window task buttons omit program icons

**Closed at M36a acceptance.** The founder reported during M34a validation that taskbar buttons for running applications lack the program’s icon beside its name. This makes similar task labels harder to distinguish. M36a moves task buttons into the separate desktop shell and owns the fix.

Open Terminal and Editor together. Each open-window task button should display its respective program icon beside its name, including for an application that has no Quick Launch shortcut. Minimize and restore a window, then exercise the M36a shell restart. Verify that each rebuilt button still shows the correct icon and activates the corresponding window. [M36a desktop shell](../../milestones/36/36a.md)

Independent KVM review of `83cc8de5` verified distinct Terminal and Editor icons before pinning, after minimize and after two shell restarts. The rebuilt buttons activated their respective applications. Repeat the affected checks if corrective work changes routing or task presentation. The overall milestone requires corrections. [Review](../../MILESTONE_REVIEW.md)

Independent corrective review revalidated this gate on production media at `efb0246f`. The complete installed KVM demonstration passed. [Corrective review](../../MILESTONE_REVIEW.md)

The final independent demonstration on the corrected production image passed this gate. [Acceptance review](../../MILESTONE_REVIEW.md)
