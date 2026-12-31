# QUAL-020 · Editor timing across title-bar changes

**Open.** Resolve before the next comparison across different active
title colors or M62 release qualification, whichever comes first.

During M47a acceptance, the installed M46i reference showed an empty
Editor window, but [the timing probe](../../tools/editor_timing.py)
kept waiting. Its [window locator](../../tools/qualify_m39a.py) accepts
only the current active title color. M46i used #214e98 and M47a uses
#305fa6. A reviewer-local locator accepted either color at the same
point and kept the document and character checks unchanged.

Deferral is appropriate because the current locator recognizes M47a
and the paired comparison can use the same two-color predicate for
both images. Make the tracked timing observer usable across this
transition. Verify both empty and typed frames on both styles, and
reject the pre-click desktop and an inactive Editor.
