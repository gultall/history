# QUAL-004 — Word recognition in the configured-font taskbar fixture

**Open. Assigned to M62.** (Nonblocking for M19a.) The TrueType branch of chrome_text checks for eight grayscale coverage values in a word-sized region. An incorrect word can meet that condition. The bitmap branch still checks exact glyphs. The independent review supplements the automated assertions with visual inspection. The production painter explicitly supplies the two failure words and the restored Menu label. [Fixture](../../tools/qualify_m18b.py) · [Painter](../../payloads/compositor/paint.rs)

Before relying on the TrueType branch alone as acceptance evidence for the wording of a launcher error or recovery label, add a word-specific reference for the test configuration and show that substituting a different word fails the check.
