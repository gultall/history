# DESKTOP-012 — Editor and Terminal need in-app settings

**Resolved in independent [M43a review](../../MILESTONE_REVIEW.md).** Editor and Terminal expose in-app Settings commands (`App → Settings`) that display effective values and personal/inherited provenance, save personal overrides to `~/etc/editor.jsonc` and `~/etc/terminal.jsonc` while preserving comments and unrelated keys (including Terminal's optional bold face), and support independent inheritance restoration for Editor tab width and font as well as Terminal font. Installed KVM qualification and reviewer-chosen scenarios verified persistence across reopen, invalid-draft rejection, comment and unrelated-key preservation, independent restoration, and second-account isolation.

## Original finding

Editor and Terminal read layered preferences at startup. Changing them currently requires editing JSONC by hand. Add a Settings command to each application's menu. Editor must expose tab width and default monospace font. Terminal must expose its default monospace font.

Show the effective value of each preference. Save changes to the signed-in user's `~/etc/editor.jsonc` or `~/etc/terminal.jsonc`, preserving comments and unrelated settings, including Terminal's optional bold face. Let the user restore inheritance for each setting by removing its personal override. This lets later changes to inherited defaults take effect.

Verify through the menus that saved choices survive reopening each app and leave a second account's preferences intact. Restore one Editor setting while keeping the other overridden, then reopen and check both values. Repeat the restore check for Terminal's font.

[Layered font settings](../../config/README.md)
