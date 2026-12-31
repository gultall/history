Read a command manual without executing the documented program. COMMAND uses PATH or an explicit path. An identity must match an ID or alias; `--applet` requires a dispatcher. External fallback uses `/usr/man/COMMAND/manual.json`.

## Output

By default, page ANSI output using the visible terminal width and the foreground console endpoint supplied by the shell. Space or Page Down advances a page, Page Up returns a page, and Up/Down arrows move one row. Press `q` to quit. The last screen row shows position and navigation controls. Held keys at entry are ignored until released. The endpoint must advertise ANSI presentation. A plain hosted endpoint, missing input authority, unavailable geometry or fewer than two usable rows selects plain output. Use `--plain` for noninteractive semantic plain text (no input reads or terminal controls) at 80 columns, retaining UTF-8 and removing supported markup and styles. Rich output substitutes a question mark for each non-ASCII scalar because the current terminal font is ASCII-only. Controls in documentation are printed as visible escapes.

Headings, paragraphs, **bold**, lists, `inline code`, fenced code, links, tables and attributed spans are supported. Wide tables wrap cells; very narrow tables use labelled vertical fields. Images and unknown styling remain readable; no HTML or CSS behavior is implied.

[Tip: quote a command path containing spaces.]{.tip}

| Status | Meaning |
| ---: | --- |
| 0 | Operation succeeded and presentation is unchanged or restored |
| 1 | Operation, allocation, input or output failure; presentation unchanged or restored |
| 2 | Invalid invocation before presentation changes |
| 3 | Terminal restoration failed; takes precedence over operation status |

## Recovery and limitations

Output, row indexing, report storage and initial input snapshot are prepared before terminal state changes. Input loss or membership change resynchronizes the seat and discards partial reports; storage growth failure exits through checked cleanup. On preparation failure, no partial manual or controls are printed. Normal and output-error paths attempt checked cancellation of partial ANSI sequences, default styling, a visible cursor and a clean line. Restoration means documented defaults, not an arbitrary prior style or saved screen. A restoration error is reported separately and returns status 3, even when the diagnostic cannot be displayed. Call 0 acknowledges acceptance by the selected console backend. Presentation can finish later.

[Kernel foreground recovery cancels incomplete controls, resets attributes and shows the cursor after exit, fault or revocation. Independently authorized background writers can subsequently change that shared state or disrupt output.]{.warning}

The kernel lends exclusive foreground input to the command. The shell waits, then establishes a fresh input boundary and a clean prompt line. Suspended and revoked endpoints cannot read the next owner's input; background reads fail with an access error. Authorized background writes remain possible. Nested foreground execution uses the same loan and recovery rules.

## Paging keys

| Key | Action |
| --- | --- |
| Space | Advance one page of content |
| Page Down | Advance one page of content |
| Page Up | Return one page of content |
| Down arrow | Advance one row |
| Up arrow | Return one row |
| q | Quit and restore a usable prompt |

Navigation stops at the first and last full page. Repeating a navigation key at a boundary leaves the page unchanged. A manual shorter than a screen still waits for `q`, making the same controls available for every interactive manual. The status row displays the visible row interval and total row count. It is cleared before returning to the shell.

## Input boundaries

Opening a manual establishes a fresh observed-state boundary. Keys already held at that boundary cannot navigate or quit until released and pressed again. This prevents the Enter used to launch a command, or a held navigation key, from becoming a pager action.

Only complete validated input reports affect navigation. A report can arrive across several reads. Source identity, report sequence, timestamps and aggregate modifier state are validated before any action is applied. Loss and membership changes discard the pending report and establish another observed-state boundary.

Input snapshots describe observed physical state. They cannot reconstruct keys lost by the device transport. A newly attached keyboard may require more snapshot storage; if that allocation fails, the pager reports the error after attempting terminal cleanup.

The native foreground endpoint grants console input, output, geometry, presentation, indicator and nested-transfer rights. It grants neither raw-device access nor permission to create seat subscriptions or delegate the endpoint. The pager uses only its needed input/output and geometry operations. Caps Lock and Num Lock indicators remain shell policy; the shell resets its translation state and updates indicators when it resumes.

## Plain and unattended use

Use `man --plain COMMAND` when input should never be requested. This mode does not query terminal geometry and emits no presentation controls. It remains suitable for serial capture and later command composition.

Without the shell's foreground console endpoint, the default invocation also selects plain output. This is a fallback for unattended launches, not discovery of ambient keyboard authority. Manuals are still read through ordinary filesystem and ELF inspection interfaces, and the documented program is never executed.
