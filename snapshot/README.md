# Gultall

## Boot the production system on QEMU

```sh
just build-system
just run-system
```

The build uses `mke2fs`, `debugfs`, and `e2fsck` from e2fsprogs. It creates
`build/gultall-system.img` with GPT partitions for the EFI loader, read-only
ext4 root, and writable ext4 at `/data`. Open Editor or Terminal from the
desktop Menu. Save persistent files under `/home/root` or elsewhere on
`/data`. The shell starts at `/`, and `cd ~` changes to your home.
`/tmp` is writable RAM storage in an ordinary signed-in session.
The build also uses Meson, Ninja, and Clang C++23 for the static hosted
C sysroot, and Bison for the AWK parser. [Hosted C build instructions](docs/M41a-IMPLEMENTATION.md)
The [hosted Rust target](docs/M46i-RUST.md) uses GNU patch and the pinned
Rust toolchain with rust-src. Compile a standalone program with
`python3 tools/hosted_rust.py hello.rs -o build/hello.elf`.

To build and boot a separate data disk, choose new image paths.

```sh
python3 tools/gultall.py build --system --system-image build/split-system.img --split-data build/split-data.img
python3 tools/gultall.py run --system --system-image build/split-system.img --split-data build/split-data.img
```

During startup, the panorama shows the processor count, usable memory,
current phase, progress and build. Press **Esc** to reveal the boot log.

Starting the split image without its data disk reports the mount failure.
Press **R** for the recovery shell at `/` or **X** to reboot and try again.
Esc shows the expected data partition UUID and details without dismissing
the choice. Reattach the data disk and reboot to start the desktop again.

If no keyboard is available, startup failures go directly to text diagnostics.
A kernel panic during graphical startup shows a short panic message and
instructions for a manual restart. The full report goes to serial. Early
panics before keyboard detection and panics in text mode use text diagnostics.

## Launch desktop programs

Open **Menu** from the taskbar, with Ctrl+Escape, or by tapping the Windows key.
Choose **Programs** or type the program name. Right-click a program for **Add
to Desktop** or **Add to Quick Launch**. Middle-click or right-click a Quick
Launch shortcut to remove it. Shortcuts are saved for the signed-in account.
The [launcher guide](docs/M34a-IMPLEMENTATION.md#register-a-program) covers
program registration and icons.

Hover over a window button for half a second to preview the active tab,
even if the window is covered or minimized. Right-click the button for
**Restore**, **Minimize**, **Maximize** and **Close**. Press Escape or click
outside to dismiss the menu. Choosing **Close** brings the window forward
so you can respond to any unsaved-work prompt.
Left-click switches to a window or minimizes
the active one. Middle-click asks the application to close the window,
including its usual prompts for unsaved work.

Drag a file or folder from File Manager onto the desktop to create a shortcut
in `~/Desktop`. Double-click a shortcut to use the target's usual File Manager
action. Right-click empty desktop space to arrange icons, create a folder, or
open Appearance and show or hide Trash, Home, or Filesystem.

In File Manager, **Delete** moves the selected item to Trash. **Shift+Delete**
asks for confirmation before permanent deletion. Double-click **Trash** on
the desktop to restore or permanently delete individual items. If Restore
cannot use the original location, pick another folder. **Trash → Empty** asks
for confirmation. Holding **Shift** while choosing **Empty** skips confirmation.

Editor, Paint, Terminal and File Manager share [tab controls](docs/M47e-IMPLEMENTATION.md).
Use Ctrl+Page Up and Ctrl+Page Down to switch tabs.

The system image bundles **PDF Viewer**, **Image Viewer**, **Font Viewer**, **JSON Editor**,
[**Hex Editor**](docs/M47c-IMPLEMENTATION.md), **Calculator**, and **Screenshot**. Open them from Programs or Menu search.
Screenshot saves a PNG to the signed-in user's home. Print Screen uses the
same capture path.

To view monochrome emoji, select **DejaVuSans** in
Font Viewer's left pane, then select **Emoticons** in the alphabetical
middle pane. The right pane shows the glyphs.
[Terminal and Editor font settings](config/README.md#terminal-and-editor-fonts)

## Make a picture with Stickers

Open **Stickers** from Programs or type `stickers` in Terminal. Drag a
picture onto the page or click a picture and then click the page. Use
the arrows beside **Vehicles** to find more sheets, including **Words**.
The four little landscapes at the bottom change the background. **Save PNG**
exports the picture while keeping the pieces movable until you close the window.

To add your own sheet, create a folder such as `~/Stickers/Dinosaurs`, put
small PNGs inside it, and reopen Stickers. To ship a sheet in the system
image, put it under `config/stickers/<theme>/` and run `just build-system`.
See the [Stickers manual](payloads/commands/definitions/stickers.md) for
keyboard controls and image limits.

## Play Checkers or Minesweeper

Launch **Checkers** or **Minesweeper** from Menu. In Checkers, select an
ivory piece to see its legal destinations. Take a capture if one is
available and follow any additional jumps with the same piece. **Game →
High Scores** shows completed matches.

In Minesweeper, left-click to reveal a tile or right-click to flag it.
Left-click a revealed number with the right number of neighboring flags
to reveal its other neighbors. **Game** lets you start a new board, change
difficulty, or view the fastest win at each difficulty. Both games store
results in your home directory.

## Play Sand & Sparks

Open **Sand & Sparks** from Menu or run `sand-sparks` in Terminal. Pick a
material from the sidebar and drag on the canvas. Scatter **Soil**, plant rows
of trees, flowers, or backpacks, or mix **Slime** with other materials.
Open **Scenes** from the
**World** menu for a forest fire, a dam break, or a volcano. Double-click
**Water** or **Lava** to place springs or vents that keep pouring. Click the
same material again to switch back to painting. Use **Undo** to rewind to
before your last stroke.

Resize or maximize the window for a larger canvas. **Save World** in the
**World** menu uses the standard file dialog to save a `.sparks` file.
Open a saved world from **World → Open World** or double-click the file in
File Manager. It opens paused so you can look around before pressing **Play**.

## Edit Markdown

Open a `.md` or `.markdown` file in Editor to see its source and live preview
side by side. **View → Markdown Preview** toggles the right pane. Scroll the
pane under the pointer and use the bottom scrollbar to read wide tables or
code blocks. Save writes the edited UTF-8 source.

## Read PDFs

Double-click a PDF in File Manager or choose **Menu → Programs → PDF Viewer**
and press **Ctrl+O**. Try `/usr/share/documents/Guide.pdf`. Use **Page Up**
and **Page Down** to turn pages or **Ctrl+G** to enter a page number. Zoom
with **+** and **−**. **Reader View** fits the width and scrolls continuously.
**Page View** fits one whole page. Use the wheel or Up and Down arrows to
scroll in small steps or turn pages when a whole page fits in Page View.
See [PDF support and limits](docs/M47b-IMPLEMENTATION.md) or run
`man pdf-viewer` in Terminal.

## View images

Open **Image Viewer** from Programs or search, or run `image-viewer PATH`
in Terminal. The viewer opens PNG, JPEG, BMP, GIF and WebP files and shows
their original dimensions. The **View** menu has zoom controls and
shortcuts. Scroll to zoom around the pointer and drag to pan. **Ctrl+O**
opens another path. Try the sample images in `/usr/share/wallpapers`.
[Image Viewer guide](docs/M36c-IMPLEMENTATION.md)

## Control Panel and hardware

Open **Menu → Settings → Control Panel**. The icons are grouped by task.
Double-click an icon or select it with the arrow keys and press Enter.
Narrowing the window wraps the icons within each group. Scroll to see
the remaining entries. Closing Control Panel leaves its applets open.

Choose **System → Hardware** to see the device inventory. Click a category
or select it and press Enter to expand or collapse it. PCI names are
looked up offline. Numeric IDs and bus addresses help distinguish similar
devices. A name alone does not indicate that a driver is active.

In Terminal, run `lspci` for names, `lspci -nn` for names with IDs or
`lspci -n` for IDs alone. System and `lspci` use the same offline database
at `/usr/share/hwdata/pci.bin`. If the file is missing or invalid, both
still show class descriptions and numeric IDs in their standard views.

In Hardware, expand **USB devices** for devices on the native USB host.
Press F5 to refresh. Run `lsusb` in Terminal to see the same USB identities.

[System and settings guide](docs/M43b-IMPLEMENTATION.md) · [USB input and device identification](docs/M45b-USB-INPUT.md)

## Switch between open windows

Task buttons show the application icon and window title. Click a minimized
window’s button to restore it. Ctrl+Alt+Shift+Esc restarts the panel and
launcher while open application windows stay in place.

Hold Alt and press Tab to highlight the previously active window. Keep Alt
held and press Tab or Shift+Tab to cycle. Release Alt to activate the selected
window, including minimized windows, or press Escape to cancel. See the
[window switching guide](docs/M34b-IMPLEMENTATION.md).

Right-click a window button to use its [application commands](docs/M47g-IMPLEMENTATION.md).
**New Document** adds an Editor tab. In Terminal, **New Terminal** opens
another window and **New Tab** uses the selected window’s directory setting.
File Manager’s **Open Home** and **Open Trash** open separate windows.
If the original window was minimized, click its task button to see a new tab.

## File Manager

Open **File Manager** from Menu → Programs or search. Double-click folders
to browse in the current window, or choose **New Window** to browse in
parallel. Right-click an item to transfer it, inspect Properties, or
choose an application with **Open With**. Properties shows ownership and
edits ACLs, including per-tag rules and folder defaults. Folders can also
declare actions such as viewing an album. See the
[Folder Actions guide](docs/M39g-IMPLEMENTATION.md).
[File Manager guide](docs/M39a-IMPLEMENTATION.md)

## Find files or folders

Open **Menu → Find → Files or Folders…**. Enter a starting directory and
a filename pattern, then press Enter or choose **Find**. Use **Browse…** to
choose the starting folder. Stop a running search
to keep the matches already found. Select a result to open Terminal at that
location, open it with its associated application, or edit a regular file. [Find guide](docs/M34c-IMPLEMENTATION.md)

## Open and Save dialogs

Use **Open**, **Save** on a new document, or **Save As** to browse the
filesystem. Type a file name in the current folder, an absolute path, or
a path starting with `~/`. Save asks before replacing an existing file.
Escape or title-bar Close dismisses the dialog.
[Shared dialogs guide](docs/M39b-IMPLEMENTATION.md)

## Use the graphical clipboard

Use **Edit → Copy** and **Edit → Paste** to transfer text or images between
applications. Editor, File Manager, Paint text drafts, and dialog text fields
use Ctrl+X for Cut. Font Viewer copies
the selected character. File Manager and Find offer **Copy Path** for a full
pathname. Open **Clipboard Viewer** from Programs to inspect or clear
history. Set the history size under **Menu → Preferences → Clipboard**.
Choose **App → Settings** in Terminal to configure multiline paste. [Clipboard guide](docs/M39c-IMPLEMENTATION.md)

## Undo edits and insert emoji

In Editor, choose **Edit → Undo** or press **Ctrl+Z**. Undo restores
the previous text, caret and selection. If Undo returns to the last saved
revision, the modified indicator clears. Holding Tab inserts a literal tab
on each repeat in the document pane.

Choose **Edit → Insert Emoji…** and search by name. Use the arrow keys and
Enter, or select a result with the pointer and choose **Insert**. Escape
closes the picker. Editor treats each grapheme as one unit for navigation
and deletion, and preserves UTF-8 when copying or saving. [Editor and emoji design](docs/M40c-DESIGN.md)

## Lock the desktop

Press **Ctrl+Alt+Del** and choose **Lock computer**. Enter the signed-in account's
password to return to the same windows and running jobs. The same dialog
offers **Log out**, **Shut down**, **Restart**, and **Cancel**.
[Session locking guide](docs/M34d-IMPLEMENTATION.md)

## Manage Administrator sign-in

On an installed machine, the designated owner can run
`administrator status` from their direct login. Run
`administrator enable-sign-in` to verify the owner's password and enroll the
initial Administrator password. The Administrator login can edit machine
files on the primary data volume and install launchers under
`/usr/local/launcher`. Run `administrator disable-sign-in` from the owner's
login to clear the built-in verifier. Keep the launch policy separately with
`administrator set-policy FILE`. [Command manual](payloads/commands/definitions/administrator.md)

## Run an application as another account

Right-click an application in Menu's Programs list or search results, or
right-click its desktop shortcut. Choose **Run As…**, enter the target's
account name, and choose **Run**. When policy requires a password, the
trusted prompt identifies whose password to enter and which program it
will authorize. Press Escape to cancel either dialog.

The application opens in the current desktop with the target's file access
and home directory. Ordinary launches continue to use the signed-in account.
Timeout rules require a fresh password comparison for each graphical launch.

## Install from the graphical desktop

Boot the release image and open **Installer** from Menu’s Programs list and select **Continue**. On QEMU,
attach the release image and the target as separate virtio-blk disks. On the
ThinkPad, boot the release from USB and select an internal NVMe target.

Choose the system disk and the disk that will supply `/data`. Set sizes in
MB, GB, MiB or GiB, or open **Custom partitioning** to edit the partition
table and assign roles. Review everything that will be deleted or formatted,
then check the acknowledgement and select **Install Gultall**. Use **Find existing
Gultall** to replace Gultall while keeping an identifiable data partition.
During writes, **Stop at safe point** requests a stop after the active stage. Detach
the installer before booting the target. Bitblast is available only on the
live installer image.

The [ThinkPad installer test](docs/M30a-INSTALLER-TEST.md) covers flashing the live image, both layouts, and USB-free boot.
The release archives and target selection are described in the
[M30a design](docs/M30a-PREIMPLEMENTATION.md).

## Update an offline build image

A fresh build initializes a new installation. To update an existing QEMU
installation, shut it down and build the replacement at a different path.

```sh
python3 tools/gultall.py build --system --system-image build/replacement.img
python3 tools/gultall.py replace-system --system-image build/gultall-system.img --replacement build/replacement.img
```

Replacement updates the EFI and system partitions of the offline image while
preserving partition identities, boot selectors, and data. It requires matching
EFI and system partition capacities. The same command updates the system image
of a split installation.

`just flash /dev/disk/by-id/usb-…` builds and flashes a fresh self-contained
production USB image after the whole-disk confirmation. It replaces the target's
existing partition table and files. The installed namespace and supported
boot selectors are in the [filesystem layout](docs/fs_layout.md).

### Use symbolic links

Run `ln -s TARGET LINK` in the shell to create a link on writable ext4.
A relative target is interpreted from the link's containing directory.
File access, `cd`, and command execution follow links. Use `rm LINK` to
remove the link while keeping its target. The default interactive PATH searches
`/bin` followed by `/usr/local/bin`. [Link behavior](docs/fs_layout.md#m28a-native-symbolic-links)

### Inspect file ownership and permissions

Run `acl get PATH` to see the owner UUID and native permissions. Use
`acl set PATH --owner MASK --world MASK` to replace the access policy on your own file.
For example, `acl set script --owner rwxm --world none` makes an owner-only script executable.
Use `acl edit PATH --world none` to clear world permissions while preserving
the other rules.
Use `acl default-file` or `acl default-directory` to set permissions for
future children. A new file inherits its directory default. The built-in
default grants the owner read and write and grants world read. Both receive
metadata access. See `man acl` for rule syntax.

Use `/data/shared` to create directories for sharing. On a secondary volume,
owner and tag UUIDs determine access across installations. The optional
virtio-fs export uses the host server's access for its mapped guest identity.
M33 requires a fresh installation on a target running the M32 account format.

### Manage local accounts and tags

Run `passwd` in a foreground Terminal to change your password. The machine
owner can enroll and retire accounts with `useradd USER` and `userdel USER`.
Retirement keeps the home and reserves the login name.

The owner can create a tag with `tag add TAG`, grant membership with
`tag assign TAG USER` and revoke it with `tag unassign TAG USER`. Use
`tag show TAG` to look up the UUID for an ACL rule. For example,
`acl set notes --owner rwm --world none --tag "$(tag show project)" r:none` gives members of
`project` read access to your file.

### Navigate and search from the shell

Use `pushd DIR` to save the current directory and move to DIR, `popd` to
return, and `dirs` to inspect the stack. Plain `cd` continues to change
directories without pushing. To define a session shortcut, run
`alias up='cd ..'` and then `up`. Use `alias` to list definitions and
`unalias up` to remove the shortcut.

Press Tab in Terminal or recovery to complete a command or pathname. A
unique match inserts the escaped spelling. Multiple matches list the
choices and extend the common prefix.

Use `mv SOURCE DESTINATION` for a same-mount move,
`find . -type f -name '*.c'` to locate source files, and
`grep -r -l -F SYMBOL .` to list files containing a literal string.
See `man mv`, `man find` and `man grep` for syntax and exit statuses.

### Use the Toybox applets

Gultall ships `basename`, `dirname`, `which`, `unlink`, `cksum`, `crc32`,
`sha256sum`, `base64`, `strings`, `rev`, `uniq`, and `sort` as external
commands. For example, run `cksum source.c` to record a checksum and byte
count, `sha256sum -c manifest` to verify hashes, or `sort -u names` to
produce a sorted list without duplicates. Run `man COMMAND` for the supported
options. The source release and license are recorded with the port.
[Port sources and notices](vendor/toybox/README.md) · [C and Rust compatibility SDK](docs/POSIX.md)

### Compose Terminal utilities

Use `seq 1 10 | nl | tee numbers.txt` to save a numbered stream while
displaying it. `tr`, `cut`, and `fold` transform or select text in a
pipeline. Inspect a directory with `tree`, check a link with `readlink`
or `realpath`, and use `xxd` to inspect bytes or `diff -u` to compare
edits. `touch` creates a file or updates its timestamps.

Use `whoami` and `id` to see the effective account in a Run As command.
`uptime` reports time since boot, `time` measures elapsed command time,
and `watch` repeats a command until interrupted. `fortune | cowsay`
uses the bundled fortune collection and any local collections. Run
`man COMMAND` for invocation details and supported options.

### Process text and exchange files from Terminal

Use `sed -n '2,5p' file` to select lines, `awk -F : '{print $1}' file`
to select fields, and `expr 3 + 4 '*' 2` to evaluate an expression.
For paths without whitespace, `find source -type f | xargs -n 1 sha256sum`
runs one checksum command per file. Use `xargs -0` with NUL-delimited
input when names contain whitespace.

Create a unified patch with `diff -u old new >change.patch`, then
apply it to a second copy with `patch -i change.patch copy`. Use
`patch -C` to check the hunk context before writing.

```sh
tar -c source | gzip >source.tar.gz
gzip -t source.tar.gz
mkdir restored
gunzip -c source.tar.gz | tar -x -C restored
sha256sum source/file restored/source/file
```

The tar port exchanges ustar files and directories under native ACLs.
Use `man COMMAND` for the supported formats, options, and exit statuses.
[Hosted command implementation and qualification](docs/M41d-IMPLEMENTATION.md)

### Run shell jobs

Append `&` to a command such as `sleep 30 &` to run it in the background.
`jobs` lists job numbers and statuses in the current shell.
`fg %1` gives job 1 the foreground and waits for its status.
`bg %1` resumes a stopped job while the shell retains input.
`wait %1` collects its status without transferring input.
`fg` selects the latest tracked job and `wait` considers tracked jobs in
launch order. Waiting on a stopped job reports 148 and keeps it available to
resume. Completed jobs remain listed until collected. Check the latest status
with `echo $?`.

Press Ctrl+C to interrupt the foreground job and return to the current prompt
with status 130. Ctrl+Z stops the foreground job, including its pipeline
stages, and returns the prompt with status 148. Resume it with `fg` or `bg`.
Background jobs can write output. Their console input is
available once they are brought into the foreground. Each Terminal window has
its own jobs, and closing it terminates those jobs. Recovery uses the same
shell commands. [Shell job stops and resumption](docs/M31g-DESIGN.md)

### Edit and recall shell commands

Use Up and Down to recall commands or Ctrl+R to search backward. In search,
Enter accepts the match for editing and Escape restores the draft.
Ctrl+Left and Ctrl+Right move by word, and Home and End move to the ends of
the edit. At the prompt, Ctrl+C clears the draft. A `> ` prompt asks for
more input after an open quote, trailing backslash, or unfinished pipeline.
Press Escape or Ctrl+C to abandon a continuation.

History follows the shell's startup home and survives a restart when the
user data volume is available. Recovery can recall commands in the current
shell. [History profiles](config/README.md#shell-history-profiles)

### Run shell scripts

Write a text file with one command list per line and run
`shell SCRIPT [ARG ...]`. Use `"$@"` to forward arguments with their
original boundaries, including empty arguments. Use `&&` to continue after
success and `||` to continue after failure. In a pipeline, the last stage
supplies the status. Start a script with `#!/bin/shell` to run it directly
as `./SCRIPT [ARG ...]` or by name from PATH. Run `man shell` for the script
grammar or configure a one-shot script for the next normal session.
[Login startup configuration](config/README.md#login-startup)

### Remount, shut down, or restart

Run `remount-root` in the owner's interactive shell to enable writes to
the system volume until reboot. The data volume is writable at startup
when mounted. [Filesystem layout](docs/fs_layout.md#m28c-live-root-remount-and-durability)

Use **Menu → Shutdown** or **Menu → Restart**. In the interactive shell, use
`shutdown` or `reboot`. Both paths ask init to coordinate the transition.
A failed native storage flush leaves the session running and reports an error.
Files in `/tmp` are lost when the machine restarts. The optional host share
retains its host-side durability rules described below.

[Implementation and platform support](docs/M26-IMPLEMENTATION.md)

### Share a host folder with QEMU

On Linux, choose one directory writable by your host account. Start
virtiofsd in a terminal with an owner-only socket directory. Use the
installed executable path if `virtiofsd` is outside PATH.

```sh
share_dir=/absolute/path/to/the/export
socket_dir=$(mktemp -d)
printf '%s\n' "$socket_dir/host.sock"
virtiofsd --shared-dir "$share_dir" --socket-path "$socket_dir/host.sock" \
  --sandbox namespace --cache never --no-announce-submounts \
  --inode-file-handles=never --modcaps=-dac_override:-dac_read_search:-fowner \
  --uid-map ":0:$(id -u):1:" --gid-map ":0:$(id -g):1:"
```

In another terminal, run the system image with the printed socket path.

```sh
python3 tools/gultall.py run --system --host-share-socket /path/printed/above/host.sock
```

Open Terminal and run `ls /mnt/host`, or open a shared text file in
Editor. The default mount tag is `gultall-host`. Set
`GULTALL_HOST_SHARE_TAG` to the same value at build and run time to select a
different tag. Omit the socket option for an ordinary disk boot.
Host changes are visible on a fresh lookup, and guest writes that the
daemon acknowledged survive a QEMU restart. If virtiofsd disconnects,
share I/O returns EIO and the native system volume remains available.
Reboot with a live daemon to resume sharing.
[Permission mapping, visibility, and flush contract](docs/M25b-IMPLEMENTATION.md)

Gultall is a freestanding x86-64 Rust kernel, booted by the native Gultall UEFI loader. It discovers RAM
and processors, owns page tables and physical frames, and preemptively schedules
separate ring-3 A/B/C programs on per-CPU queues. Each program computes between
console writes through the native syscall interface, mirrored to a firmware
framebuffer and serial. The Gultall splash presents boot progress before graphical sign-in or text recovery.
The framebuffer layout is discovered at boot. Idle CPUs use `STI; HLT`.
M3 adds private userspace reserve/eager allocate/release syscalls and a preemptible
kernel reaper. A reports real VM read/write/release checks and an ordinary -12
allocation failure before continuing its original workload. See
[M3 contracts](docs/M3-IMPLEMENTATION.md) and [approved design](docs/M3-DESIGN.md).
M4 adds explicit demand allocations, sparse release and preemptible page-fault
population. A reserves 1 TiB, touches and verifies 256 sparse pages, then reports
that it released the region. Qualification separately checks actual fault and
resident-page counts. Demand-fault exhaustion terminates
only the faulting process. See [M4 contracts](docs/M4-IMPLEMENTATION.md).

M5 defines call 3 as fully committed allocation: all data and table backing is
owned before success. Commitment accounting covers success, rollback, release
and retirement. A verifies prior committed contents across a real failed
commitment and continues the earlier demonstrations. Bootloader RAM is reclaimed
only after every CPU adopts owned startup state. The opt-in qualification also
verifies untouched committed pages at zero free frames while a separate demand
victim dies and an unaffected process continues. See [M5 contracts](docs/M5-IMPLEMENTATION.md).

M6 adds shared-process userspace threads, join/exit and anonymous non-recursive
mutex handles with blocking FIFO handoff, owner-death errors and close semantics.
The normal A workload launches eight threads and verifies exactly 800 synchronized
updates, preserving COMMIT, VM, demand and A/B/C. Shared address spaces use sleeping
VM locks and acknowledged SMP TLB invalidation before frame reuse. See
[M6 contracts and ABI](docs/M6-IMPLEMENTATION.md).

M7 adds anonymous counting semaphores with blocking FIFO acquisition and
single-permit release. A's producer and consumer threads transfer 1,000 ordered
values through four slots, verify sum 500500 and report progress. Counts, overflow,
handle lifetime and cancellation are defined in [M7 contracts](docs/M7-IMPLEMENTATION.md).
Run `just qualify-m7` for semaphore errors, close during wait, allocation rollback,
zero-memory cancellation and inherited regressions. Observe the normal guest:

```sh
just build
python3 tools/demo_m1.py --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 4 --ram 128 --seconds 0 --output build/m7-demo
```

The founder approved QEMU-only acceptance for M7 during independent review.
No M7 ThinkPad run is claimed; see [the review](MILESTONE_REVIEW.md).

M8a adds bounded byte-message endpoints and scoped object-directory rendezvous.
A coordinator and two independent workers exchange 100 numbered jobs, verify
sum 338350, and shut down through messages. Calls 17–23 and both language bindings
are documented in [the syscall reference](docs/SYSCALLS.md); ownership, locking and
qualification history are in [M8a contracts](docs/M8a-IMPLEMENTATION.md). M8a was
independently accepted under the founder's QEMU-only exception; ThinkPad validation
remains unverified. Publish/open provide publication-aware handles for
allocation-free unlink, with unlink authority granted separately from endpoint rights.

```sh
just qualify-m8a
just build
python3 tools/demo_m1.py --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 4 --ram 128 --seconds 0 --output build/m8a-demo
```

M8b extends named publication/open to the existing mutex and semaphore objects.
Independent workers use a named mutex and semaphore to serialize message-backed
resource transactions and service admission, verifying 100 results and sum 338350.
Object-local conditions, per-thread ownership and cancellation/admission locks
preserve FIFO handoff and abandonment across processes. See
[M8b contracts](docs/M8b-IMPLEMENTATION.md) and [the ABI](docs/SYSCALLS.md).
The local implementation awaits independent review; ThinkPad preservation is
unverified and no M8b hardware exception is assumed.

```sh
just qualify-m8b
just build
python3 tools/demo_m1.py --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 4 --ram 128 --seconds 0 --output build/m8b-demo
```

M8c adds ordered message handle attachments for endpoints, mutexes and semaphores.
A client delegates an unpublished reply endpoint and synchronization objects to a
service with reduced rights; the service replies and uses the same objects after
sender close. Receive installs complete batches atomically without allocating,
and queued endpoint cycles fail explicitly. See [M8c contracts](docs/M8c-IMPLEMENTATION.md)
and [calls 24–26](docs/SYSCALLS.md). The local implementation awaits independent
review; M8c ThinkPad qualification remains unverified.

```sh
just qualify-m8c
just build
python3 tools/demo_m1.py --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 4 --ram 128 --seconds 0 --output build/m8c-demo
```

M9a supplies fallible kernel byte/object storage with reclaimable size-class slabs,
opaque allocation ownership, fallible typed construction, and segmented large
buffers. Guest tests call the production allocator on one/four CPUs, including
controlled release races and real exhaustion. See [allocator contracts](docs/M9a-IMPLEMENTATION.md).
Run `just qualify-m9a`. Independently accepted with founder-authorized QEMU-only
validation; see [the review](MILESTONE_REVIEW.md). ThinkPad preservation is not claimed.

M9b supplies the kernel VFS and writable ramfs: retained namespace locations,
absolute/relative traversal, enumeration, sparse files, truncation and multiple
mounted instances. Guest test threads exercise the production interfaces on one
and four CPUs. Run `just qualify-m9b`; see [contracts](docs/M9b-IMPLEMENTATION.md).
Userspace filesystem handles/syscalls follow in M9c. Independently accepted with
founder-authorized QEMU-only validation; see [the review](MILESTONE_REVIEW.md).
ThinkPad preservation is not claimed.

M9c integrates process cwd and typed filesystem handles with calls 27–36 and both
native libraries. Normal boot runs real C/Rust callers across the root and
`/mount` ramfs instances. Run `just qualify-m9c` for pointer/error/rollback,
close/cwd race, cancellation and inherited regression checks. See
[contracts](docs/M9c-IMPLEMENTATION.md) and [ABI](docs/SYSCALLS.md).
Local implementation awaits independent review; ThinkPad preservation is unverified.

```sh
just build
python3 tools/demo_m1.py --expect-filesystem --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 4 --ram 128 --seconds 0 --output build/m9c-demo
```

M9d moves IPC/synchronization control nodes, ordinary and prepared handles, and
queue metadata to the existing fallible slab allocator. Send-funded receive and
allocation-free close/retirement retain their contracts. Run `just qualify-m9d`
for one/four-CPU packed-population measurements, concurrent reuse, rollback,
zero-memory and inherited regressions. See [allocation ownership and inventory](docs/M9d-IMPLEMENTATION.md).
Independently accepted under the founder’s M9d-only QEMU validation exception;
ThinkPad preservation remains unverified. See [the review](MILESTONE_REVIEW.md).

M10 loads independently linked static ELF64 programs from ordinary ramfs paths.
A/B/C and normal filesystem/IPC workloads live in `/bin`; qualification callers
live in `/tests`. All launches use the same VFS resolver and immutable file
snapshot, with private ELF-derived mappings and no raw-image fallback. Normal
filesystem callers inspect readable ELF files and enumerate A/B/C. Run
`just qualify-m10`; see [loader contracts and handoff](docs/M10-IMPLEMENTATION.md).
Independently accepted under the founder’s M10-only QEMU validation exception;
ThinkPad preservation remains unverified. See [the review](MILESTONE_REVIEW.md).
[ELF-001](qualification/debt/ELF-001.md) records parser scaling work due before M12a.

M11a adds a distinct `/devices` backend, retained device open instances, blocking
record reads and `ioctl(handle, op, arg)` (call 37). Normal images mount an empty
`/devices`; the loopback device is qualification-only. Run `just qualify-m11a`
for one/four-CPU C/Rust guest transactions, error paths, removal/cancellation races
and zero-memory cleanup. See [contracts](docs/M11a-IMPLEMENTATION.md) and
[ABI](docs/SYSCALLS.md#device-files-and-ioctl-call-37-m11a).
Implementation awaits independent review; physical integration follows at M14.

M11b adds boot-discovered virtio keyboard sources under `/devices/keyboardN`,
independent event subscriptions, observed key-state synchronization and explicit
reader-overflow recovery. `just run` supplies one keyboard; the text reader arrives
at M11c. Run `just qualify-m11b` for two real QEMU keyboards and C/Rust guest probes.
See [contracts and limitations](docs/M11b-IMPLEMENTATION.md) and
[the event ABI](docs/SYSCALLS.md#native-input-sources-m11b-ioctl-call-37).
Silent virtio transport loss can leave observed modifier/key state stale.
Implementation awaits independent review; no physical validation is claimed.

Run `just qualify-m6` for 1/4-CPU shared-fault, lifetime, rollback, cancellation,
zero-memory and prior VM/reaper/commitment regressions. Observe the normal guest:

```sh
just build
python3 tools/demo_m1.py --expect-mutex --expect-commit --expect-demand --cpus 4 --ram 128 --seconds 0 --output build/m6-demo
```

ThinkPad preservation for M6 remains unverified; the founder explicitly authorized
QEMU-only acceptance for M6 during independent review. The qualification hooks control timing and observe guest results;
all application synchronization and thread operations use the native kernel ABI.

M6 was independently accepted under that exception; see [the review](MILESTONE_REVIEW.md).
See
[the vision](VISION.md), [milestones](milestones/README.md), [architecture](docs/ARCHITECTURE.md),
[implementation contracts](docs/M0-IMPLEMENTATION.md), and [Git workflow](git_for_gultall.md).

Run `just qualify-m5` for committed/OOM and loader-ownership checks plus
1/4-CPU demand, exhaustion and existing VM regressions. To observe normal guest output and capture it before continuous
A/B/C output wraps the console:

```sh
just build
python3 tools/demo_m1.py --expect-commit --expect-demand --cpus 1 --ram 128 --seconds 0 --output build/m5-demo
python3 tools/check_framebuffer.py build/m5-demo/framebuffer.ppm build/m5-demo/serial.log --check-vm
```

The serial checker verifies the payload report for sparse-page verification and
release. The qualification suite checks exact hardware-fault and resident-page
counts. The pixel checker
covers the boot rows. `--check-vm` additionally compares all rows through the M3
report, including the preceding COMMIT report and B/C output. SMP glyph ordering
can differ between sinks and requires inspection if this strict comparison fails.
Inspect demand progress in the capture. Physical preservation remains unverified for M5.

The [Gultall skills](.agents/skills/) define the milestone workflows. The
`just` recipes start fresh Codex sessions with the appropriate model and permissions.

| Command | Codex skill mention | Workflow |
| --- | --- | --- |
| `just implement [milestone]` | `$gultall-implement [milestone]` | Implement the specified milestone or infer the next one. |
| `just review` | `$gultall-review` | Independently qualify the current implementation branch for milestone acceptance. |
| `just fixup` | `$gultall-fixup` | Address the current milestone's review findings and hand it back for review. |
| `just critique <path>` | `$gultall-critique <path>` | Research and report design feedback in the session. The recipe launches Codex with a read-only sandbox and search enabled. |

From a session opened in this repository, use
`$gultall-critique docs/M16-PREIMPLEMENTATION.md` in Codex or
`/gultall-critique docs/M16-PREIMPLEMENTATION.md` in Antigravity. In Gemini CLI,
ask it to use `gultall-critique` on that file. Start milestone review in a
fresh session to preserve its independence.

The reviewer collects [milestone metrics](METRICS.md) once the review has
passed and the milestone is ready to publish.

## Build and run

The [system time policy](docs/TIME-POLICY.md) uses a UTC hardware RTC
and defaults to America/Denver local time. The Time Zone tab in Date and
Time Settings changes the machine zone for every account. The Taskbar
Clock tab controls personal display preferences. See
[configuration conventions](config/README.md).

Prerequisites include Rustup, `just` (tested 1.58.0), Python 3 (tested
3.15.0), Clang, LLD, llvm-ar, llvm-objcopy, GNU mtools, and the IANA-compatible `zic` compiler. Ordinary
builds use the installed host tools and report any failures they return.
Rust 1.99.0, Clippy, rustfmt, and the freestanding kernel and UEFI loader
targets are pinned in `rust-toolchain.toml`. Rustup installs them if necessary.

Runs and qualification use the installed host tools, QEMU, and OVMF.
Set `GULTALL_OVMF` to select a firmware image if OVMF is installed
outside `/usr/share/edk2/ovmf/OVMF_CODE.fd`. The boot-time report
records the QEMU version and firmware checksum. Once the prerequisites are
installed and the pinned source archives are cached, builds can run offline.
The first system build also needs CMake, Ninja, GNU Make, patch and GNU m4.
It downloads and cross-builds [the native toolchain](docs/M46d-TOOLCHAIN.md).
Allow extra time and disk space for LLVM on a cold cache.
Desktop builds also use Cargo's registry cache for the PDF renderer.
To prepare it for offline use, run
`cargo fetch --locked --manifest-path payloads/pdf_render/Cargo.toml`.
PDF guest qualification uses Poppler's `pdftoppm` for reference images.

The image builder reuses unchanged payload objects, archives and ELF files
from `build/`. Compiler and linker dependencies, tool and command changes,
and generated inputs determine reuse. Cargo tracks the kernel build. Each
system build packages fresh volumes with the current configuration.
See [host build and boot-time qualification](docs/BUILD-QUALIFICATION.md).

```sh
just build
just run          # 4 CPUs, 4 GiB RAM
just run 4 8G     # 4 CPUs, 8 GiB RAM
```

`build/gultall-system.img` is the production GPT disk for QEMU, USB
and installation. It includes Clang, LLD, Lua, QuickJS, MicroPython, Samurai
and the scanner and parser generators. In Terminal, run `man clang` or
[try the interpreters](docs/M48a-IMPLEMENTATION.md).

`just run [CPU] [RAM]`
boots the existing image with its normal graphical devices and sends COM1
serial output to the host terminal. RAM accepts `G`/`M` suffixes and plain
integers in MiB. The symbol-bearing kernel is
`target/x86_64-unknown-none/release/gultall`. The [boot qualification
guide](docs/BUILD-QUALIFICATION.md) covers installed boot timing and the
disposable GPT fixture image used by older diagnostics.
Capture both guest-rendered screens with:

```sh
python3 tools/gultall.py build --fixture
python3 tools/demo_m1.py --capture-splash --cpus 4 --ram 512 --output build/m3
```

Inspect `splash.ppm` and `framebuffer.ppm`; the capture helper does not qualify the
physical ThinkPad. Validate the boot-summary pixels directly, without relying on image scaling:

```sh
python3 tools/check_framebuffer.py build/m3/framebuffer.ppm build/m3/serial.log
```

The checker uses the actual font and serial summary, compares complete rows through
CPU online (including black padding), and rejects unsuitable or truncated captures.
It supports normal splash-to-console P6 captures. Add `--check-vm` for a strict VM
report comparison. SMP A/B/C can interleave within that report, and serial and
framebuffer ordering can differ; a mismatch requires inspection before diagnosing
pixel loss. The checker does not validate the splash, subsequent runtime output,
or snapshot fidelity. [FB-001](qualification/debt/FB-001.md) records the corrected
analysis of the earlier apparent text loss. M1/M2 physical testing was
founder-confirmed at acceptance.
Preservation and the new VM behavior still require an M3 physical test.

```sh
just test
just fmt
just lint
just qualify-m0      # full existing matrix, now also exercising M3
just qualify-m5      # focused 1/4 CPU, 128 MiB commitment, OOM and regression checks
```

Formatting checks use rustfmt; `cargo fmt --all` applies formatting. Clippy checks
host test targets and both normal/qualification kernel configurations with warnings
denied. `just lint` builds payloads itself, so it works from a clean checkout.

Qualification builds a separate opt-in guest workload, runs the nine combinations
of 1/2/4 CPUs and 128/512/2048 MiB, and saves serial output, commands, per-case
results, artifact hashes and host execution measurements in `build/qualification/`.
128 MiB cases exhaust actual managed RAM and verify recovery while a peer runs.
Each run has a 240-second host timeout; guest assertions, infrastructure failures
and missing parallelism evidence are separate failures. A focused run is:

```sh
python3 tools/gultall.py qualify --single --cpus 2 --ram 128
```

Guest tests and interactive QEMU runs require Linux KVM and read/write access to
`/dev/kvm`. The launcher passes `-accel kvm` explicitly and fails if KVM is unavailable.
The baseline is q35, explicit qemu64 features, xAPIC, calibrated
local APIC timers and pinned OVMF. Execution is concurrent, not deterministic.
Parallel evidence requires summed Linux vCPU execution time greater than elapsed
wall time during both the shared-page worker and M3 VM phases, in addition to
guest progress. M3 adds rollback, permission/fault, reaper wakeup/preemption,
zero-free-frame retirement and concurrent allocation/release checks. Larger guests
skip the dedicated zero-free-frame retirement case; 128 MiB guests must pass it.
The host needs at least two concurrently executing vCPU threads; an oversubscribed
host may fail this evidence check even when guest assertions pass.

For debugging, `python3 tools/gultall.py run --debug` pauses at reset and opens GDB on localhost:1234.
No debugger listener is opened during ordinary runs. Example GDB commands:

```text
file target/x86_64-unknown-none/release/gultall
target remote localhost:1234
break _start
continue
```

## Flash a USB pen drive (Linux)

Identify the USB disk, unmount its partitions, then run this as your normal user:

```sh
lsblk -o NAME,TRAN,SIZE,MODEL,SERIAL,MOUNTPOINTS
just flash /dev/sdX
```

Replace `/dev/sdX` with the **whole USB disk**, not `/dev/sdX1`. A whole-disk
`/dev/disk/by-id/usb-…` path also works. If the desktop mounted a partition, unmount
it first (for example `udisksctl unmount -b /dev/sdX1`), repeating for each mounted
partition. The command rejects mounted filesystems, active swap, mapped consumers,
non-USB disks, read-only targets and unsupported logical sector sizes.

**This erases the selected disk's partition layout and files.** The tool shows
its model, serial, size and image hash, then requires typing `ERASE /dev/sdX`
with the resolved device name. It calls `sudo` only for the write phase; `lsblk`
from util-linux and `sudo` are the additional Linux prerequisites. There is no
unattended confirmation bypass.

`just flash` rebuilds the same `build/gultall-system.img` as `just build`.
To write an already qualified image without rebuilding, use

```sh
just flash-image /dev/sdX build/gultall-system.img
```

Use the path to the qualified artifact if it was saved elsewhere, and
compare the confirmation prompt's SHA-256 to the recorded image digest.
Both commands check target capacity before confirmation, replace the
partition layout, remove stale backup GPT metadata, and flush and verify
the complete image by readback. Unused capacity is left unallocated and
old file contents are not securely erased.

Safely eject the drive and select UEFI USB boot on the ThinkPad. Press Down
during the one-second Gultall boot countdown to pause automatic boot. Use
Up or Down to move the highlight and arrow, and Enter to boot the selected
entry. Bitblast installations and generated system images use the same
loader and `/gultall.jsonc` on the EFI System Partition. If startup stops,
record the last visible BOOT stage or FATAL message. Firmware must permit
the unsigned image.

## Scope and limitations

The C/Rust payload binaries are separately compiled and linked into the kernel with
explicit RX text, RW/NX data and stack mappings. This is M0 bootstrap scaffolding
until M10's VFS ELF loader. There is one initial thread per process; task populations
are limited by available memory, not a fixed table. Console transfers are bounded
at 256 bytes; COM1 uses bounded device polling. Firmware reservations
and owned per-CPU bootstrap resources remain allocated. Complete bootloader-reclaimable
pages return to the allocator after the all-CPU ownership barrier. Kernel text aliases are read-only.

The VFS/ramfs exposes native userspace filesystem calls. M12a adds independent
userspace init and native process_spawn/process_wait interfaces.
M5 qualified low-memory behavior at 128 MiB. Exploratory 64/96 MiB runs failed
inside the supplied bootloader/firmware before kernel entry, so they do not prove
kernel low-memory behavior; the 128 MiB exhaustion test exercises that behavior.
Physical ThinkPad boot is mandatory for M1 acceptance. The initial reported
attempt produced a black panel; retests exposed BOOT 4 address arithmetic and
BOOT 7 ACPI mapping defects, now corrected. Successful full boot remains outstanding.
For repeatable QEMU framebuffer evidence, build normally and run
`python3 tools/demo_m1.py`; inspect its captured guest framebuffer as well as serial.

Gultall source, including the native Rust UEFI loader, is Apache-2.0.
OVMF/QEMU/build tools are host prerequisites, not redistributed in the image;
OVMF's package carries BSD-2-Clause-Patent and component notices, QEMU is GPL-2.0,
LLVM is Apache-2.0 with LLVM exceptions, and mtools is GPL-3.0-or-later. There are no
third-party Rust crates in the workspace; Rust's core/compiler builtins come from
the pinned toolchain under its Apache-2.0/MIT compatible licensing.

Freestanding C and `no_std` Rust qualification payloads are supported. See
[authoring and reproducible runs](payloads/README.md) and the
[living native syscall reference](docs/SYSCALLS.md).

M11c adds `/bin/keyboard`, an ordinary VFS-loaded userspace line reader. Normal
boot starts the configured keyboard service, which selects the first discovered supported source and prints the discovered count
and selected pathname/source ID; no keyboard produces an explicit error. A/B/C
are no longer launched during normal boot, so completed keyboard lines remain
readable. The finite filesystem and IPC/shared-synchronization demos remain.

Type a line and press Enter to echo it to the framebuffer/serial console. The
initial layout is US ASCII with Shift, reader-local Caps/Num Lock and Backspace;
there is no echo before Enter. Each reader consumes one source, with no shared
seat yet. Known input loss discards partial text and resynchronizes observed
state with an explicit lock-reset diagnostic; device disappearance ends that
reader. See [M11c contracts](docs/M11c-IMPLEMENTATION.md), including the inherited
silent virtio transport-loss limitation and fallible line growth policy.

```sh
just run
just qualify-m11c
# Separately build/observe the normal image (two keyboards injected by the tool):
python3 tools/qualify_m11c.py --normal --cpus 1
python3 tools/qualify_m11c.py --normal --cpus 4 --no-build
python3 tools/qualify_m11c.py --normal --no-keyboard --no-build
```

The qualification host supplies key transitions and inspects real framebuffer
captures; character translation and line editing run in the guest. Inherited
qualification retains A/B/C as regression workloads. Physical input integration
remains at M14 under the approved M11–M13c QEMU-only schedule.


M12a starts `/bin/init` as the kernel's only normal initial userspace program.
Init discovers one service per `config/init/*.jsonc`, packaged under `/etc/init/services`.
The filename without `.jsonc` is its service name; valid files launch in sorted
name order. Malformed files are diagnosed and skipped. Each file supplies
`version`, `path`, string `args`, ordered `grants` and a `wait` policy (`ignore`,
`once`, `fatal`, `fatal_nonzero`, `respawn`). Respawn accepts `restart_delay_ms`
(default 1000, minimum 100). Init exit/crash, fatal service outcomes, or exhausting
all monitored processes with no pending restarts fatally stops the system.
The kernel supplies lifecycle mechanisms; this single-threaded userspace loop
owns service policy. No dependency graph, reload or seat routing is added.

To vary the boot services, edit these repository JSONC files and rebuild. For
isolated tests, set `GULTALL_INIT_CONFIG` to another host directory when building;
it replaces the packaged configuration directory. Changes take effect at the
next boot. Multiple service files may run the same executable with different
arguments. See [the approved contracts](docs/M12a-PREIMPLEMENTATION.md) and
[the native syscall reference](docs/SYSCALLS.md#call-38-explicit-process-spawning-m12a).
Run `just qualify-m12a` for C/Rust public process calls and controlled failures;
`just qualify-init` boots the service-policy scenarios, including expected fatal
outcomes. See [implementation details](docs/M12a-IMPLEMENTATION.md).
Independent acceptance is not claimed.

The full-screen Gultall splash displays processor count, usable memory, the
configured build version and real startup phases. When “Press Esc for more
details” appears, press Esc to replay diagnostics and follow live text until
graphical startup takes over.
On an installed system, init advances from services through graphical sign-in
to the desktop. Serial captures the entire boot stream.

The version in `config/version.jsonc` also ships in `/etc/version.jsonc`. The
build derives the early splash label from the same snapshot. Missing or invalid
version data displays “Version unknown” and emits a diagnostic.
[Startup and ThinkPad verification](docs/M35-IMPLEMENTATION.md)

M12d routes the normal keyboard console through init's default seat. Init discovers
and attaches all supported keyboards, then grants independent consumption-only
subscriptions to services selecting `default-seat` with rights 4. M14 adds
explicit rights 20 (CONSUME plus OUTPUT) for the shell so its userspace Caps/Num
policy can update i8042 indicators; the retained echo fixture keeps rights 4.
Consumers synchronize their
own initial state; physical modifiers aggregate across keyboards. No keyboard
is a supported empty seat. Raw-open isolation/revocation remain deferred to M17.
See [seat implementation and qualification](docs/M12d-IMPLEMENTATION.md) and
[the approved LED extension](docs/M14-LED-PROPOSAL.md). `just qualify-m14-leds`
checks real PS/2 command ACKs and shell policy in QEMU; physical lamps require
the [ThinkPad checklist](docs/M14-HARDWARE-TEST.md).

M13a development adds an interactive shell (`gultall:<cwd> $ `) under init through `/etc/init/services/shell.jsonc`, after required startup work.
Use `help` and `ls /bin` to discover builtins and the separate utilities. Input
echoes as typed. On ANSI consoles, Left and Right move within the command, and
Backspace removes the character to the left of the cursor. Up and Down navigate
session command history. Escape clears pending input. [Shell and utility contracts](docs/M13a-IMPLEMENTATION.md)
`just test-shell` checks parsing, expansion and allocation rollback; `just qualify-m13a`
drives the actual guest through native command probes, keyboard input and controlled RTC boots.
The implementation awaits independent review; the development version is not acceptance.


M13b development adds explicit process environment snapshots through spawn/startup
and owned C/Rust runtime APIs. Init starts empty; service launches/respawns and
shell external commands pass their current instance. Shell grammar and fixed
`/bin` lookup retain M13a behavior. Run `just test-environment` and
`just qualify-m13b`; see [the implementation contracts](docs/M13b-IMPLEMENTATION.md)
and [native API reference](docs/SYSCALLS.md#process-environments-m13b).
Independent review and acceptance are still required.


M13c adds local assignments, `export`, `unset`, separate `printenv`, `$NAME` and
`${NAME}` expansion, and PATH lookup (init supplies `/bin`). Unquoted expansion
splits on space/tab/newline; quote values to preserve spaces and empty arguments.
Prefix assignments such as `NAME=value printenv NAME` affect only that command,
including for builtins. See [the complete shell contracts](docs/M13c-IMPLEMENTATION.md).
Run `just test-shell-variables` and `just qualify-m13c` for transaction rollback
and real one/four-CPU keyboard integration. Implementation requires independent
review; the version label does not claim acceptance.

M14 adds the ACPI-declared i8042 built-in keyboard path through ordinary
`/devices/keyboard-i8042`, init/default-seat routing and the existing shell/echo
applications. It also adds an ACPI PM shared monotonic clock so the interactive
system can run without HPET. `just qualify-m14` exercises the real PS/2 controller
on QEMU, including coexistence with virtio; `just prepare-m14-hardware` prepares
identified USB artifacts without writing a disk. Run `just qualify-m14-usb`, then
follow the [ThinkPad test sheet](docs/M14-HARDWARE-TEST.md). Physical M14
qualification remains pending; see [implementation contracts](docs/M14-IMPLEMENTATION.md).

Generated Gultall boot entries request `1920x1080x32`. If the firmware
cannot select that mode, Gultall uses the current supported GOP mode and
its actual dimensions and stride.

M15a adds a terminal-owned ANSI subset to ordinary userspace console output,
including 16 colors, independent Regular/Bold glyphs, cursor movement/visibility
and screen/line erasure. The existing boot/splash/diagnostic font stays available.
The [terminal contracts](docs/M15a-IMPLEMENTATION.md) document recovery, defaults,
wrapping and compatibility limits. Builds now also require Pillow 12.3.0 with
FreeType 2.14.3 to generate masks from the vendored, hash-pinned JetBrains Mono NL
v2.304 sources; no network or runtime font parser is used.

Run `just qualify-m15a` for the actual shell-driven QEMU demonstration on one/four
CPUs with virtio/PS2 input. In Gultall, run `ansidemo` for the palette and
`ansidemo font`, `controls`, `scroll`, `cursor` or `split` for focused views.
The founder has [confirmed ThinkPad validation](qualification/evidence/m15a/physical/founder-confirmation.md)
following the review checklist; independent milestone acceptance remains pending.

M15d builds interactive paging on M15b command metadata and M15c rich rendering.
From the init-started shell use `man ls`, `man cat`, `man cowsay` or the longer
`man man`. Space/Page Down and Page Up move a page, arrows move a row, and `q`
returns to the shell. `man --plain COMMAND` removes supported styles, preserves
UTF-8 at 80 columns, and performs no terminal control or input operation. Default
invocations without usable geometry or the optional foreground grant fall back
to plain output. Paths and `--applet NAME` retain M15b lookup/identity behavior.

`cowsay -l` lists the bundled ASCII animals and any animals in `COWPATH`.
Run `echo hello | cowsay -f pine`, or write a custom template in Editor
and run `cowsay -f ./my-animal.cow -e '^^' hello`. The embedded manual
documents the cowfile format and options.

The shell explicitly grants a fresh input subscription to external foreground
commands, waits for completion, then resynchronizes before printing a prompt.
Keys typed during the child are discarded. This temporary coordination uses
independent subscriptions and provides no exclusive foreground input isolation.
M15e must replace it and address shared ANSI state after forced termination.
See [pager contracts and evidence](docs/M15d-IMPLEMENTATION.md),
[rendering contracts](docs/M15c-IMPLEMENTATION.md) and
[command authoring](docs/M15b-IMPLEMENTATION.md).

```sh
just test-command-metadata
just test-manual-rendering
just test-manual-paging
just qualify-m15d
python3 tools/qualify_m15d.py --cpus 4 --normal
```

Guest qualification fixtures live only in opt-in images under `/tests`; the last
command rebuilds a normal image without them. Historical qualification recipes
for earlier milestones describe their tagged implementation behavior. M15d
requires QEMU qualification **and ThinkPad physical validation/approval**. The
founder has [confirmed ThinkPad validation](qualification/evidence/m15d/physical/founder-confirmation.md)
after receiving the [physical paging checklist](docs/M15d-HARDWARE-TEST.md).
Independent milestone review and acceptance remain pending.


M15e development replaces the temporary pager handoff with handle-addressed
console sessions and exclusive, revocable foreground leases. Init explicitly
binds the console; the shell lends input atomically when spawning each command.
Owner exit, fault, release or reclaim revokes its live descendants and recovers
input to the nearest eligible ancestor. Suspended/revoked readers receive EACCES;
authorized background output remains possible. Recovery cancels partial controls,
restores defaults and a visible cursor, then the shell synchronizes and starts a
clean prompt line. Background writers can still disturb presentation.

Ordinary commands cannot open raw input devices or create seat subscriptions.
Explicit diagnostic services may set `input_authority` (profile mask 25) in init
configuration; seat diagnostic grants require that declaration. The old
`default-seat-control` shell role is rejected. Normal shell configuration uses
`default-console` with rights 63. See [M15e contracts](docs/M15e-IMPLEMENTATION.md)
and the [current syscall extensions](docs/SYSCALLS.md#m15e-console-and-input-capability-extensions).

Run `python3 tools/qualify_m15e.py --cpus 1` and
`python3 tools/qualify_m15e.py --cpus 4 --ps2 --no-build` for guest checks.
The opt-in image includes `/tests/console_probe`; a normal `just build` excludes
that fixture. QEMU evidence does not qualify the ThinkPad. Physical M15e
validation and independent acceptance remain required.

## Graphical output and pointer input

Run `just build` and `just run-graphics`. Select `display1`, click inside it
to capture the mouse, then open **Terminal** or **Editor** from **Menu**. Click
a window to focus it, drag the title bar to move it, and drag any border or
corner to resize it. Use **Alt+F4** or the title-bar **X** to ask the focused
window to close.

Left Ctrl+Left Alt+G releases the mouse. On Wayland, the launcher prefers
QEMU's SDL frontend for relative mouse capture (the `qemu-ui-sdl` package on Fedora). SDL shows
`display1` in its own window. In GTK, select the `display1` tab and use
**View → Grab Input** if needed. If SDL is unavailable and Xwayland is
available, the launcher uses GTK through Xwayland. To explicitly use GTK
through Xwayland, run `GDK_BACKEND=x11 just run-graphics 4 4G gtk`.

If the host pointer leaves the login screen's QEMU window after resizing it
on Wayland, keep the window at a fixed size while captured. To use GTK through
Xwayland, select the graphical `display1` tab and enable **View → Grab Input**.

```sh
GDK_BACKEND=x11 python3 tools/gultall.py run --system \
  --system-image build/gultall-system.img --display gtk
```

At sign-in, Tab or Shift+Tab moves focus to **Shut down** and **Restart**.
Enter activates the focused control.

Inside Gultall, Ctrl+Escape toggles Menu, arrows select an entry and Enter
launches it. The Menu button displays **Launch failed** after a failed
attempt. Click it to reopen Menu. Ctrl+Alt+Escape
exits the compositor for recovery. Init starts one replacement and existing
clients rediscover it. Repeating the recovery chord returns input to the
shell on `display0`.

`just run` boots straight to the text shell. Run `just test-window-policy`
for geometry and input invariants. The earlier M17, M18 and M19a desktop
drivers use opt-in surface and font fixtures. For a prebuilt image used by
those drivers, build with `GULTALL_LEGACY_DESKTOP_PROBES=1` or use the
corresponding milestone image.
[Window and launcher contracts](docs/M18a-IMPLEMENTATION.md)

Each managed window has a task button next to Menu. Click an inactive or
minimized window's button to bring it forward. Clicking the active window's
button minimizes it. Middle-click a task button to ask its window to close.
The title bar has Minimize, Maximize or Restore, and
Close. A maximized window fills the work area above the taskbar, and
restoring it returns it to its previous size and position.
Double-click the title bar to toggle Maximize and Restore.
Run `just qualify-m18b` to exercise window states, task buttons, and launch
failure at full capacity on QEMU.
[Window states and taskbar contracts](docs/M18b-IMPLEMENTATION.md)

## TrueType fonts

Open **Font Viewer** from **Menu** to browse installed fonts. Set the shared
default in `/etc/fonts.jsonc` or a chrome-only override in
`/etc/compositor.jsonc`. The compositor reads it on startup.
[Shared renderer contract](docs/M19a-IMPLEMENTATION.md)

## Graphical Terminal

Choose **Terminal** in the desktop **Menu**. Each window runs the existing
Gultall shell with its own foreground program, prompt, working directory and
history. Keyboard input follows focus. Resize a window to change its
reported columns and rows. Close a window or run the shell's exit command
to end its session. Terminal supports native clear and the M15a ANSI subset
for bold, 16 colors, cursor control and erasure. Try `ansidemo split` from
the shell or use `man terminal` for the rich pager.
Supported color emoji occupy one column each. Clipboard paste delivers the
original UTF-8 bytes to the foreground program.
Run `just qualify-m19c` for the two-session QEMU demonstration at 1 GiB.
[Terminal contract](docs/M19c-IMPLEMENTATION.md)

## QEMU block storage and kernel messages

Run `dmesg` in Terminal to read timestamped boot and storage messages. Each
invocation reads the messages retained when it opens the log. If older messages
are evicted during replay, the command reports the loss and prints the surviving
records. Run `man dmesg` for the command reference.

To attach an existing read-only raw image on the q35 KVM profile, supply QEMU
with `-drive if=none,id=data,format=raw,readonly=on,file=DISK.img` and
`-device virtio-blk-pci,disable-legacy=on,drive=data`. The kernel reports
capacity in logical blocks and the block size in bytes. M22 keeps application
files in ramfs. Run `just qualify-m22` to exercise sector reads, device failure
and the native log reader. [M22 design](docs/M22-DESIGN.md)

## Read-only ext4 on QEMU

Use the GPT qualification image to mount an existing whole-device
image built with the [M23 ext4 profile](docs/M23-DESIGN.md#m23-ext4-profile), run:

```sh
just run-graphics-ext4 path/to/disk.img
```

The recipe rebuilds the boot image with `m23-disk=00:07.0` and attaches the data
disk read-only. To create a small example on the host:

```sh
demo=$(mktemp -d)
mkdir "$demo/files"
printf 'Hello from ext4\n' > "$demo/files/hello.txt"
truncate -s 64M "$demo/disk.img"
mke2fs -q -t ext4 -b 1024 -I 256 \
  -O none,filetype,extent,sparse_super,large_file,extra_isize,metadata_csum \
  -E lazy_itable_init=0 -d "$demo/files" "$demo/disk.img"
just run-graphics-ext4 "$demo/disk.img"
```

Open Terminal and use `cd /mount/disk`, `ls` and `cat` to browse the disk. A
missing or rejected accessory leaves the mount absent and the fixture desktop available.
`dmesg` reports the mount outcome. The selected disk must remain immutable for
the boot, including from the host. Run `just qualify-m23` for the QEMU storage
and desktop checks. See the [filesystem syscall reference](docs/SYSCALLS.md#filesystem-calls-2736-m9c).

## Journaled ext4 development profile on QEMU

Set `GULTALL_M24_DISK` to the PCI address of a dedicated data disk when building
the boot image. The journaled profile replays supported committed transactions
before mounting at `/mount/disk`. Native calls support file and directory
creation, sparse growth, truncation, rename, replacement, and deletion.
Use a 4 KiB logical-block data device backed by storage that provides
failure-atomic aligned 4 KiB writes under the qualified QEMU guest failure
model. Run `just qualify-m24` to build disposable fixtures and exercise replay,
writes and reboot recovery.
The current profile and its remaining limitations are documented in
[M24 implementation](docs/M24-IMPLEMENTATION.md).
