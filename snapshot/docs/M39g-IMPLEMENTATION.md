# M39g Folder actions

Place a regular `.folder.jsonc` in an album directory. This example opens
the visible regular files in filename-byte order.

```jsonc
{
  "actions": [
    {
      "name": "View album",
      "command": "/bin/image-viewer",
      "args": [{"files": true}],
      "default": true
    }
  ]
}
```

Right-click a folder for **Open Contents** and its **Actions** submenu. Use
`folder-action list PATH` to see the declared actions, the default and the
quarantine restriction. Use `folder-action execute --name NAME PATH` or
`folder-action execute --default PATH` to request execution explicitly.
The command waits for completion and passes its standard streams to the child.

The `folder_actions_on_double_click` string in
`~/etc/file-manager.jsonc` selects `never` (initial policy), `fixed`,
`ask`, or `always`. In fixed mode, removable and unknown mounts open
for browsing. Ask identifies the folder, action and command and offers
**Run**, **Open Contents** and **Cancel**. Marked folders open for browsing
when double-clicked and deny explicit actions. Quarantine I/O and permission
errors prevent execution and appear in the File Manager status or command
diagnostic. Open and Save dialogs continue to navigate into folders.

The entire action table is validated before use. Names are unique and
nonempty, and at most one action is the default. A malformed action table
does not alter the icon field. Strings are literal arguments. A file selector
names a single non-symlink regular child. A folder selector contributes the
folder path. A files selector skips hidden names, directories and symbolic
links and contributes zero arguments in an empty directory. Absolute
arguments name paths the child opens under its own ordinary permissions.
Filesystem changes after argument expansion can affect later child opens.

File Manager and the CLI keep the selected directory open while reading its
manifest, enumerating local files and launching. Local opens and executable
lookup resolve against that directory handle. The application re-reads the
manifest before launch and dismisses the selection on mismatch, including
when the user confirms an old prompt. Each request owns its parser, argument
storage and directory reference, with fallible allocation and no fixed argv
count or byte ceiling. Allocation failure before spawn or before child
publication leaves no child.

At kernel admission, ext4 reader checkpoints cover participating volumes
once each in address order. That covers the executable, the script for
shebang dispatch, and the retained directory. Non-ext4 executable bytes are
captured before checking ext4 companion objects. Unrelated volumes can
continue independently. Failed opens and admissions drop retained references
and any private staging. See the call reference for native ABI details.
