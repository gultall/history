# QUAL-015 — Clock qualification samples a moving hand

**Resolved in [M47a](../../milestones/47/47a.md).** See the [independent review](../../MILESTONE_REVIEW.md) for evidence.

The installed clock driver observes one pixel on the analog dial to decide whether the flyout opened. In two independent guests at 1:21 the flyout appeared and the minute hand darkened that pixel for the observation interval. Both runs timed out before browsing the calendar. [Driver](../../tools/qualify_m40b_clock_settings.py#L38) · [Guest capture](../evidence/m40b/resubmission-review/flyout-predicate.png)

Deferral is acceptable for M40b. Independent qualification completed using fixed pixels on the close button and settings link, with the original month-change, settings, authority and persistence assertions intact. Correct the tracked observer before its next use as a clock acceptance gate. Verify detection with a hand over the former sample and verify the closed desktop fails the predicate.
