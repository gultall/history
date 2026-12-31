# DESKTOP-001 · Teal Demo preselected on Menu open

**Status** — Resolved by independent M21 review.

During M20 ThinkPad testing, clicking **Menu** immediately showed **Teal Demo**
with a blue highlight, before the user moved to or selected a launcher item.
To reproduce, open Menu with the pointer still over its button and inspect
the Teal Demo row.

The current toggle selects `DEFAULT_APP` when opening Menu. That entry is Teal
Demo. The painter draws it in blue, and the existing desktop test expects the
highlight immediately on open. [Window policy](../../payloads/compositor/window.rs#L803) · [Default app](../../payloads/compositor/desktop_shell.rs#L57) · [Painter](../../payloads/compositor/paint.rs#L324) · [QEMU check](../../tools/qualify_m18a.py#L75)

Before M21 acceptance, verify on the ThinkPad that opening Menu with the
pointer over its button leaves every application row unhighlighted. Verify
that deliberate pointer selection and keyboard navigation still work, including
activation and dismissal. Update the desktop regression check to cover the
initial unhighlighted state and subsequent selection.

## Independent M21 disposition

The one-CPU M18a guest regression and window policy tests passed. Menu now tracks its open state separately from its selected row. In response to the independent review question, the founder confirmed the initial unhighlighted Menu and deliberate pointer and keyboard activation and dismissal on the M21 ThinkPad candidate.
