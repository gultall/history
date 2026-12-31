# EDITOR-005 — Emoji are missing from Editor's Markdown Preview

**Resolved in [M47a](../../milestones/47/47a.md).** See the [independent review](../../MILESTONE_REVIEW.md) for evidence.

## Reproduction

1. Open a Markdown document in Editor and type `Hello ` in a paragraph.
2. Use **Edit → Insert Emoji…** to insert an emoji such as 😀, then type
   ` world` after it.
3. Enable **View → Markdown Preview** and compare the two panes.

**Reported result.** Emoji are missing from the rendered preview, so the
preview does not show all the content in the Markdown source.

**Expected result.** Emoji visible in the source pane also appear in the
preview. Verify representative single-character and multi-code-point emoji
alongside ordinary text, including near a line wrap.

## Source inspection

The Editor source pane looks up emoji sequences and draws their artwork. The
Markdown preview paints individual characters through its font glyph path.
[Editor source rendering](../../payloads/editor.rs#L914) ·
[Preview glyph rendering](../../payloads/lib/markdown_preview.rs#L128)
