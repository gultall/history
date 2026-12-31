# DESKTOP-040 — Gultall Help Center

**Open · Unassigned.** Deferred from the former M47a graphical manual viewer.
The [terminal manual reader](../../payloads/commands/definitions/man.md)
already exposes command documentation. Desktop users need a searchable
place to discover commands and get help with the application in focus.

## Closure criteria

- Launch Gultall Help Center from **Menu → Programs**. Provide a
  Windows 95 Help-style topic browser with search, keyboard navigation
  and history. Follow the [desktop visual guidelines](../../gui_mockups/GUI-DESIGN.md).
- Read installed commands' [embedded manuals](../../milestones/15/15b.md)
  without executing them. Use the same lookup and external documentation
  fallback as `man`. Compare both embedded and external topics with terminal
  output, including options, examples and keyboard shortcuts where present.
- Reuse the [shared graphical layout](../../docs/M40f-DESIGN.md) while
  preserving the existing manual grammar and validation. A missing or
  malformed topic should leave other documentation accessible.
- Open application-specific help with F1 from a participating application.
  Verify the relevant topic opens and that returning to the application
  preserves focus and unsaved work.
