# DESKTOP-007 — An active manual keeps its old page size when Terminal is maximized

**Resolved in the combined debt qualification, 2026-12-05.** In the installed
800×600 QEMU guest, `man acl` reflowed as soon as Terminal was maximized and
painted its status at the bottom. Restoring returned to rows 11–20/150.
Page Down advanced by 21 rows while maximized. After a second restore,
quitting returned to a working shell.

The founder reported this while reading `man acl`. Independent review reproduced it in an 800×600 installed desktop on both the M34a candidate and the production image qualified for accepted M33. With the manual open in an ordinary Terminal window, maximizing the window enlarged its client area. The pager still displayed **rows 1–10/150** and left its status line near mid-window. Page Down displayed **11–20/150** at the same position. Quitting and reopening the same manual in the maximized Terminal displayed **1–22/121**, with wider wrapping and the status line at the bottom. [M34a review](../../MILESTONE_REVIEW.md)

On resize, the running pager should lay out the same manual for the new column and row counts, retain the reader's place, and paint the status line at the bottom of the new grid without waiting for a key. Page navigation should then use the new height. Verify maximize and restore while reading partway through a manual, followed by paging and a clean return to the shell.

The command queries console dimensions before formatting the manual. The pager receives that formatted text and those dimensions, indexes the text once, and reuses them for painting and navigation. Reopening the manual obtains the updated geometry. [Command layout](../../payloads/commands/man.c#L37) · [Pager loop](../../payloads/lib/manual_pager.c#L75)

**Implementation.** A hosted resize wakes the pager so it can query the new
grid and reflow the same parsed manual. The reading position follows the
logical text block and cell offset. In tables it follows the logical data
row across column and vertical layouts.
