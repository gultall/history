# GREP-001 — Plain and case-insensitive searches of piped input

**Resolved by independent review.** The installed production guest passed the original mount-message pipelines, mixed-case byte comparisons, file and recursive searches, and match, no-match and error status checks at `aed13ca8214c0d485286add479245d7f04fcc9aa`. [Acceptance review](../../MILESTONE_REVIEW.md) · [Guest results](../evidence/grep-001/guest-results.txt)

**Original finding.** During M38c ThinkPad validation the founder reported that both
`dmesg | grep partuuid` and `dmesg | grep -i partuuid` failed.
The command already reads standard input when no path is given. Its
entry point requires an explicit `-F`, and the parser has no `-i`.
Thus both reported forms fail before searching. The current spelling for
the uppercase marker is `dmesg | grep -F PARTUUID`.

Accept a plain pattern with no path, using case-sensitive matching by
default. Support `-i` for case-insensitive matching. Verify in a guest
that piped mixed-case mount messages match with `-i`, that the plain
case-sensitive form selects only exact-case matches, and that output
preserves the original lines. Preserve explicit `-F`, file searches
and match, no-match and error exit statuses. Update command help and
the manual alongside the change.

Deferral is acceptable because the existing fixed-string invocation can
filter mount diagnostics. Resolve before a qualification procedure requires
either reported spelling.

[Command](../../payloads/commands/grep.c) · [Option definition](../../payloads/commands/definitions/grep.jsonc) · [Existing pipeline check](../../tools/qualify_m31d.py)
