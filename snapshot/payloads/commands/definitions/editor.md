Open Editor from the desktop Menu, or run `editor [--] PATH` to open a
specific file. Quote paths that contain spaces. The File menu provides New
(Ctrl+N), Open (Ctrl+O), Save (Ctrl+S), and Save As (Ctrl+Shift+S).
Use Alt+F to open File with the keyboard. App → Exit and Alt+F4 ask
before closing a modified document. New and Open also protect unsaved edits.
Browse in Open, first Save, and Save As, or type a path. `~/` starts at your
home directory. Save As asks before replacing an existing file. Escape or
window Close dismisses the dialog. Editor accepts UTF-8
documents and US keyboard input. Use the arrow keys, Home, End, Page Up
and Page Down to navigate, or click to position the caret.

Use Ctrl+T, the + button or a double-click on empty tab space to open a tab.
Switch with Ctrl+Page Up or Ctrl+Page Down. Use the arrows to reach more
tabs. Click a tab's close button or press Ctrl+W to close the active tab.
Each tab keeps its own document, selection, undo history and scroll position.
The window checks every modified document before closing.

Choose Edit → Undo or press Ctrl+Z to restore the preceding edit,
including its caret and selection. Undoing back to the saved revision clears
the modified indicator. Cut uses Ctrl+X, Copy uses Ctrl+C, and Paste uses Ctrl+V.
Choose Edit → Insert Emoji… to
search for an emoji, then press Enter or choose Insert to use it. Escape
closes the picker. Navigation and deletion use Unicode grapheme boundaries.

Opening `.md` or `.markdown` shows the editable Markdown source next to
a live read-only preview. Choose **View → Markdown Preview** to hide or
show it. Scroll the pane under the pointer, and use the preview's bottom
scrollbar for wide tables and code. Links are displayed as text and image
descriptions appear in the preview. Saving writes the source bytes.
Save As suggests `.md` for a Markdown document.

Editor highlights C source and headers (`.c`, `.h`), JSON (`.json`,
`.jsonc`), Lua (`.lua`), Python (`.py`) and JavaScript (`.js`, `.mjs`) by
filename. The status line shows the current syntax. Choose a language or
**Plain Text** under **View → Highlight** to override it for the open
document. **Automatic** restores filename detection.
When highlighting is unavailable, Editor shows Plain Text and you can
continue to edit and save.

The vertical scrollbar supports arrows, track paging and thumb dragging.
A wheel or two-finger swipe scrolls through the document. When replacing a
native ext4 file, Editor stages the complete document in the same directory
and publishes it atomically with the existing access policy. Other hard links
to the original still name the original file. If a save fails, Editor reports
the error and keeps the draft editable. On volumes without safe replacement,
choose Save As and enter a new name.

Tabs occupy space up to the next tab stop and remain literal tabs in the
document. Hold Tab to insert a tab on each repeat. Open **App → Settings** to enter a tab width from 1 to 32, or
choose **Use inherited** next to tab width to load the system or machine
value. Choose **Apply** to save and update the current window, **OK** to save
and close the dialog, or **Cancel** to discard the draft.
The shipped width is 4. Machine
settings go in `/data/etc/editor.jsonc`. Personal settings come from
`$HOME/etc/editor.jsonc` and take precedence for tab width.

Run `editor --set-tab-width COLUMNS` at the shell to save a personal width
without opening a window. This pins a width even when it equals the current
machine default. Run `editor --inherit-tab-width` to remove the pin. Reopen
Editor to see the new width.

In **App → Settings**, enter an absolute path to a supported monospaced
TrueType face or restore the inherited font independently of tab width.
The next Editor window reads the layered setting.
Markdown Preview uses the bundled JetBrains Mono NL Bold, Italic and Bold
Italic faces with the default font. For a custom font, use the optional
`bold_font`, `italic_font`, and `bold_italic_font` paths to configure
compatible faces. Editor opens each style face when the preview first
needs it. The preview can slant and thicken glyphs when a face is
unavailable or incompatible.
