# EDITOR-002 — Editor fails to open or save paths starting with `~/`

**Resolved in M39b.** Independent installed-guest validation exercised typed
home-relative Open, first Save and Save As under Alice's permissions. Shell
readback verified the edited file. Cancelling overwrite preserved the original
contents. [Independent review](../../MILESTONE_REVIEW.md#m39b-final-independent-review--shared-graphical-open-and-save-dialogs)

The founder reports that entering a path such as `~/notes.txt` in Editor's
Open or Save prompt fails. Editor passes the entered bytes directly to its
file operations, so its prompts skip the shell's home-directory expansion.
[Editor path handling](../../payloads/editor.rs)

The founder reported the same Open and Save failures again during M32a
validation on 2026-11-25.

## Reproduction and verification

1. Create `notes.txt` in the signed-in user's home directory. Open it in
   Editor by entering `~/notes.txt`.
2. In a new or edited document, enter `~/editor-save-test.txt` in Save or
   Save As. Verify that the file appears in the same user's home directory
   and contains the text entered in Editor.
3. In M39b, verify that typed `~/` paths in the shared dialogs resolve against
   the requesting user's home, using ordinary VFS permission checks. Exercise
   Open, first Save, and Save As, and check that cancellation leaves files intact.
