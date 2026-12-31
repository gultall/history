# M46b shared desktop dialog library

The native desktop applications that use the M39b file picker or message box
link to `/lib/libgultall_ui.so.1` by default. A PIE needs this SONAME and
`ld.so`, and enters through M46a's native startup CRT. It retains the native
startup grants, Call 52 streams and native thread entry path. A package only
needs the app ELF and its own assets. The OS supplies the dialog library.

The system's protected `desktop-shell` login service uses static linkage. It
uses the removable-volume helpers and the kernel admits it through the
protected static-service path. This is the proposed static exception for
founder approval. The build also produces `build/libgultall_ui.rlib` for
static Rust consumers. `GULTALL_STATIC_UI=1` selects the static dialog
implementation for a verification build of all existing UI clients.

## Version 1 contract

The installed [C header](../payloads/lib/ui.h) declares the x86-64 System V
ABI. The SONAME and `gultall_ui_v1_*` entry point names identify version 1.
The link exports only those names. This version covers file pickers and
message boxes, including clipboard edits, overwrite confirmation, focus,
rendering, and the progress callback during directory operations. Local
painting and removable-device helpers outside a dialog remain Rust source
interfaces. A future ABI can add entry points while preserving these
signatures and semantics. An incompatible change requires a new version.

The caller provides counted buffers and retains its compositor client.
The library owns picker and message state and returns opaque handles. The
caller destroys all handles on the UI continuation that created them. It
serializes access to a dialog and does not reenter it from progress or font
callbacks. Normal Rust clients use the adapter in
[`client.rs`](../payloads/lib/ui/client.rs), which manages those lifetimes.
Neither Rust layouts nor closures enter the ABI. All buffers specified as
borrowed must remain alive and unchanged for their documented lifetime.
Selection handles own independent path storage, so a result survives
destruction of the originating picker.

The callback table renders through the caller's existing font instance.
Metrics and advances use signed 26.6 values. Glyphs lend coverage for the
duration specified by the header. The provider draws into the application's
XRGB8888 storage and does not acquire a font, own a window, or create a worker.
Window ownership, clipboard transport, heartbeat scheduling, and readiness
stay in the existing modal adapter.

The library continues to use the process's native VFS permissions. Selection
returns counted bytes and explicit overwrite intent. It transfers no file
handle or authority. An application enforces the eventual create, read, or
write policy using the actual opened handles. Dismissal leaves application
state intact. Errors use the native negative codes and all allocation remains
fallible, including allocating the dialog and a completed selection.

The loader preserves executable ACL checks for the installed shared library.
The build strips debugging information from the provider, seals its RELRO
on load, keeps app command and icon metadata, and uses a guarded dynamic
entry stack. Existing native C and Rust syscall interfaces are reused
without ABI changes.

## Qualification

The M39b UI unit tests apply to the static implementation used as the shared
provider. The combined M46a and M46b guest check uses a built-in Editor and
separately staged Paint. It uses the existing window input, file creation and
discard confirmation paths and checks live Run As success and cancellation
with Terminal, another window, and a running background job.
