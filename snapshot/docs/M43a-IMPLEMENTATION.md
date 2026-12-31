# Control Panel and settings infrastructure

**Menu → Settings → Control Panel** opens a directory of six applets.
The directory launches the same native executables as the direct routes.
An applet owns its window and remains usable after the directory closes.
The directory reports a failed process launch and keeps the current selection.
The Appearance command and Taskbar Clock flyout retain their own routes.

## Personal settings

The system layer is under `/etc`, the machine layer under `/data/etc`, and
the personal layer under the signed-in account's `$HOME/etc`. Each app
declares which keys its personal layer may override. The dialogs show the
effective value and its personal or inherited source.

The settings library edits JSONC token spans from the personal file.
Unchanged fields retain their original spelling and surrounding comments.
Object-level settings update only their owned members. Restore deletes the
members or scalar being inherited. Edits to multiple keys in one file are
published together through a staged same-directory replacement. The library
pins the read inode, checks source and destination identity at publication,
and preserves the destination ACL. A writer that loses publication re-reads
the winning snapshot and retries. After eight collisions it returns EAGAIN.
Applications using direct in-place writes need separate coordination.

The desktop shell polls the logged-in account's Appearance and Taskbar Clock
files for replacement and repaints after a successful read. Existing
interface fonts refresh on reopening applications or signing in again.
Editor updates tab width in the current window after a successful save.
Editor and Terminal load their monospace fonts when a window opens. Terminal
retains its existing compositor-owned paste policy with a separate save
acknowledgment. An error saving that policy can follow a completed font save.
File Associations retains its existing application-specific settings flow.

Session processes own their drafts and die at logout. The next session reads
its own layers. Welcome migrates legacy tip positions on demand. It advances
after publishing a tip frame and uses conditional replacement to compose tip
and suppression changes across overlapping instances. When preference setup
fails, Welcome shows an owned error and a fallback tip without advancing the
position. A save failure after a successful load has its own error.

## Machine settings

Date and Time Settings retains the existing authenticated RTC write path.
Taskbar Clock preferences are personal display choices.

Automatic Login uses the installed session's init-owned sign-in settings
endpoint. Init authorizes the authenticated caller again for each request
and validates that the stable account ID still refers to an enabled ordinary
account that can sign in and has a valid enrolled home. An unavailable stored
selection stays visible and can be replaced or switched Off. The protected
machine record contains a version and an account ID. Off removes the record.
The applet stores no password. Init still evaluates automatic login once at
boot, and logout returns to manual sign-in.

No syscall contract changed. The syscall reference and C and Rust wrappers
continue to describe the existing spawn, file, rename, and authenticated IPC
operations used here.

## Guest validation

Build the production image with `just build-system`. Supply an installed
fixture containing the two standard qualification accounts and automatic
login initially Off. Each phase makes a disposable copy of the fixture.

```sh
just qualify-m43a build/gultall-system.img ENROLLED OUTPUT --phase launches --accel kvm
```

The phases are `launches`, `failure`, `icons`, `apps`, `personal`,
`automatic`, `welcome`, and `rtc`. Use a fresh output directory for each run.
