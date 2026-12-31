# Gultall POSIX source compatibility

For hosted C programs using standard headers and integer file descriptors,
see the [static mlibc SDK](M41a-IMPLEMENTATION.md). This document describes
the native compatibility archive.

Gultall builds `build/libgultall_posix.a` for C and `build/libgultall_posix.rlib`
for Rust. Run `just build` or `just build-system` to produce both.
Include `payloads/lib/posix/gultall_posix.h` from C and link the C archive
with the Gultall entry object and payload linker script. For Rust, pass the
rlib as `--extern gultall_posix=...` and add the C archive to the final link.
The C implementation is the only implementation of this API. The Rust
binding can be used in a `no_std` payload.

The subset uses POSIX operation names and semantics where the underlying
contracts align. Symbols have a `gultall_posix_` prefix. The C ABI returns
native negative errno values directly, including the underlying VFS or
process error, and has no global `errno`. Descriptors are caller-owned
state with a native capability and, for files, a sequential cursor. An
adapter that expects integer POSIX descriptors or a conventional libc ABI
needs its own translation. No Linux binary ABI is supplied.

## Files and streams

| Interface | Success and ownership | Errors and scope |
| --- | --- | --- |
| `open` | Initializes an owned file state with offset zero. `RDONLY` (Rust `Mode::Read`) requests native READ, `WRONLY` (`Mode::Write`) requests WRITE, and `RDWR` (`Mode::ReadWrite`) requests both. Each also requests METADATA to establish regular-file type. | EINVAL for invalid mode, EISDIR for a directory, EOPNOTSUPP for a device reached by the open, and native path/access/stat errors. It opens an existing file and keeps its size. |
| `read`, `write` | Return a byte count and advance only by the delivered prefix. Zero on read denotes EOF for a nonempty request. | Native descriptor, I/O, range, cancellation and memory errors. Zero-length I/O retains native access validation. No cursor advance on error. |
| `close` | Releases the handle and clears it from the caller's state. | EBADF for closed or stale state. Closing does not flush or synchronize storage. |
| `stat_path` | Follows symlinks, reports instance ID, inode, native kind and size, then releases its temporary metadata handle. | Native path and metadata errors. Directory lookup can retry after EISDIR; concurrent namespace updates can change the resolved entry. Outputs supply native type and identity, without synthesized ownership or mode bits. |
| `unlink` | Removes a nondirectory name, including a final symlink. An already-open file stays pinned. | Native mutation/access errors, including ENOENT, EISDIR and EROFS where applicable. Submitted virtio-fs mutations retain their native transport semantics. |
| `getcwd` | Writes a NUL-terminated physical path and returns the length excluding NUL. | EINVAL for size zero, ERANGE for insufficient storage and ENOENT for a detached cwd/ancestor. See the native call for transport errors. |
| `stream_read`, `stream_write` | Return the prefix transferred through the existing standard stream. For reads the console binding exposes seat records, and file and pipe bindings expose bytes. | Native stream access, I/O, cancellation and memory errors. Selecting a direction other than stdout or stderr for writing returns EBADF. |

Output records are initialized only on success. The C caller provides live
NUL-terminated strings and valid, resident buffers, with exclusive access
to output storage. Initialize each file or child output into unused state.
Keep one owner per file or child. Serialize changes to cursor or ownership
against every operation using the same state. Distinct opens have distinct
cursors and issue independent native operations. The Rust `File` requires
a mutable borrow for transfers, and its destructor closes the handle. Rust
slices can still encounter native output residency errors. The Rust API
returns `Err(negative_errno)`.

## Processes

`spawn` starts one program by a path in the caller's native VFS context,
including the native shebang behavior. The caller supplies counted vectors
of NUL-terminated argument and environment strings. Include argv[0] where
the program requires it. Empty environment means empty. Output is an
owned WAIT-only completion capability. Launch retains the caller's job
membership. Each stream may inherit the available direction or use an
explicitly opened regular file with the matching right. The child pins
each binding and starts redirected file I/O at offset zero. It can
continue using that binding after the caller closes its copy. No unrelated
handles, grants, or console rights are added. The call supplies no PATH
search, executable replacement, or fork semantics.

`spawn` returns EBADF for a closed supplied file state, EOVERFLOW for
unrepresentable vector storage, ENOMEM for allocation failure and native
spawn errors for invalid environment, missing/invalid paths and stream
access. The argument snapshot is fallibly allocated and released after
every returning call. Failures publish no child or completion capability.

`wait` waits indefinitely and reports kind, status and native detail
separately. A terminal outcome may be read repeatedly, including by
concurrent waiters if the capability remains owned. Native wait can return
EBADF, EACCES, EFAULT, EINVAL, ENOMEM or ECANCELED as applicable.
`child_close` releases the observation capability and clears the state.
The child continues independently. Rust represents this capability as
`Child` with a shared borrow for waiting and automatic release on drop.

The implementation uses native calls 13, 27, 29–31, 34, 36, 38, 39 and 52
and the native eager allocation wrappers. The existing syscall ABI,
reference, and C/Rust wire wrappers describe the same kernel contracts.
[Native syscall reference](SYSCALLS.md)

## File-backed memory

The C SDK exposes `gultall_posix_mmap`, `gultall_posix_munmap`, and
`gultall_posix_msync`. Rust exposes `File::mmap`, `munmap`, and `msync`.
Use `PROT_READ | PROT_WRITE` and `MAP_SHARED` on a read/write native ext4
file to share file pages. Use `PROT_READ` and `MAP_PRIVATE` for
private file data. Offsets are page-aligned byte counts. Mapping leaves
the file cursor alone and survives closing the file. C wrappers return
negative errno on failure. Rust returns a raw pointer on success. Coordinate
shared accesses and unmap, and keep accesses within the requested length.

The Gultall mlibc port exposes the same shared-file subset through
`mmap`, `munmap`, and `msync`, with the usual libc errno conversion.
`msync` accepts `MS_SYNC` for a range wholly within one shared admission.
Wait for it before relying on journal recovery. Synchronize again after
racing stores. Mapping past EOF reserves addresses without growing the file.
Coordinate resize with all users. Whole pages past EOF fault even after a
shrink of resident data (the hosted wait status reports `SIGSEGV`). Growth
makes newly backed pages available in place and clears old EOF padding.
[Native mapping contract](SYSCALLS.md#calls-60-and-61--private-mappings) ·
[Native synchronization contract](SYSCALLS.md#call-74--synchronize-shared-file-mappings)

## Native development tools

The system image uses the hosted mlibc runtime for Clang and LLD.
`access` queries the calling subject's native VFS policy. Native
`pread` and `pwrite` use explicit offsets on ordinary file descriptions
and preserve the shared sequential cursor. Writable regular-file opens
can truncate through the same pinned native handle. Absolute paths and
current-directory paths support `unlinkat`.

`mkdir` and exclusive file creation apply an explicit owner/world ACL
before publication. Native tagged and per-user rules have no POSIX
group equivalent. Mode requests admit group bits equal to zero or to
world, and reject special mode bits. `chmod` and `fchmod` patch the owner
and world masks while preserving named ACL rules and directory defaults.
Nonexclusive `open(O_CREAT)` continues to use the parent creation policy.

Every thread in a process sees the same positive `pid_t` from `getpid()`.
The parent receives that ID through `posix_spawn` or `posix_spawnp` and
`waitpid`. The kernel reserves each hosted ID until the process and its
completion references have gone away. IDs can then be reused. Native APIs
such as `gultall_native_process_id()` expose a separate 64-bit identity.
Use the matching API for each namespace. Neither number grants authority.

LLVM waits for linker children with `waitpid`. Native process faults continue
to use the kernel crash service. The linker's ordinary
output path writes a temporary file and renames it using the VFS.
[Native build workflow](M46d-TOOLCHAIN.md)
