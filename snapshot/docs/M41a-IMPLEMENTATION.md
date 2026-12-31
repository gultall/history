# M41a static hosted C

The x86-64 hosted sysroot uses mlibc v7.0.0 with ANSI and basic POSIX
support. It uses Gultall's native syscall ABI. See the
[dependency revisions and licenses](../vendor/mlibc/GULTALL.md).

## Build and run

Install Meson 1.3 or newer, Ninja, and the LLVM tools used to build
Gultall. The compiler needs C++23 explicit object parameters.
From the checkout root, run:

```sh
sysroot=$(python3 tools/gultall.py mlibc | tail -n1)
clang --target=x86_64-none-elf -D_POSIX_C_SOURCE=200809L \
    -I "$sysroot/include" -fno-pic -fno-stack-protector -mno-red-zone \
    -c hello.c -o hello.o
ld.lld --gc-sections -T payloads/mlibc.ld -o hello \
    "$sysroot/lib/crt1.o" hello.o "$sysroot/lib/libc.a"
```

Meson uses the checked-in cross file. It builds offline from vendored
sources and dependencies, with static archives and an explicit target.
The builder caches installed headers, CRT and libraries under
`build/mlibc` using the source tree, native C SDK, cross configuration and
host tool identities. A failed build or invalid installation is rebuilt.
`GULTALL_MESON` can name a Meson executable outside PATH.

The normal system build installs `/tests/mlibc_probe` and
`/tests/mlibc_copy`. Both use the ordinary VFS executable path and carry
Gultall command metadata. In an installed Terminal, use a fresh writable
scratch filename. The probe requires the environment witness shown below.

```sh
M41A_WITNESS='two words' /tests/mlibc_probe -f ~/mlibc-scratch >~/mlibc-out 2>~/mlibc-err
/tests/mlibc_copy <~/mlibc-scratch | /tests/mlibc_copy >~/mlibc-copy
man --plain /tests/mlibc_probe
```

Native applications continue to use their existing startup and build
paths. The separate [native POSIX SDK](POSIX.md) keeps its capability
types and negative errno convention.

## Runtime contracts

- The ELF loader maps the ordinary read/execute, read-only and read/write
  load segments. The read/execute segment also supplies the ELF header and
  program headers. `PT_TLS` is descriptive metadata for the userspace
  runtime. The linker aligns the variant-II TLS image and keeps the
  constructor and destructor arrays and the non-loadable embedded manual.
- CRT startup creates a managed native stack with guard pages for hosted
  initialization and `main`. Its default size is 64 KiB. A hosted program
  that needs more stack can specify a page-rounded size using
  `--defsym=__gultall_mlibc_stack_bytes=SIZE` at link time. The native
  bootstrap closes the worker join handle and exits its own thread.
  The worker runs hosted initialization and `main`. Stack
  allocation failure reports status 127 on startup. The process-owned
  startup strings and mapped SysV vectors remain available to libc for
  the process lifetime.
- The kernel supplies zero initial FS base and preserves the current base
  with each saved continuation, including scheduler switches and nested
  traps. The CRT installs mlibc's TCB through [call 63](SYSCALLS.md#call-63--tcb_set).
  The kernel neither interprets the TLS layout nor owns its backing.
- The process-local descriptor table grows as needed up to the
  representable `int` descriptor range. Slots reference open descriptions.
  Each regular-file description owns a native capability, access mode and
  shared byte offset. Transfers advance
  that offset by the delivered prefix. `SEEK_END` queries the same pinned
  file. `open` requests metadata with file access so the descriptor can
  seek to end. Creation uses native directory ACL inheritance. File mode
  bits supplied by C do not set native ACLs. Nonexclusive `O_CREAT` uses
  `FS_CREATE_OR_OPEN`, including for spawn open actions relative to the
  retained child directory. A dangling link is followed to its missing
  referent. `O_CREAT | O_EXCL` continues to use exclusive creation at the
  supplied final name. Open-or-create and truncate are separate native calls.
  A truncate failure releases the temporary handle and leaves the descriptor
  slot free. `tee -a` combines `FS_CREATE_OR_OPEN` with a native
  `FS_APPEND` handle, whose writes select EOF under the backend write lock.
- Hosted startup adopts native standard bindings as explicit descriptors.
  File and pipe stdin are byte streams. An input seat delivers native
  event records, so stdio reads from console stdin return EOPNOTSUPP.
  Regular-file bindings retain their shared cursor. Closing the last local
  reference releases the native binding, including a standard-output pipe
  writer. Native authority checks apply to every stream operation.
- Anonymous `mmap` uses exact native anonymous regions rounded up to
  pages. It supports private non-fixed mappings with R, RW, RX, or no
  access. The latter uses a reservation. `munmap` takes the complete
  rounded region. Eager allocation lets the slab allocator return ENOMEM
  on backing exhaustion and lets failed `realloc` retain its old buffer.
  The realtime clock has whole-second precision from the native RTC
  policy. The monotonic clock exposes native nanoseconds.
- The M41b development image adds monotonic `nanosleep` and counted `readlink`
  through native calls 64 and 29, and routes mlibc futex operations through
  process-local call 65. The probe `/tests/mlibc_posix_probe` checks the hosted
  interfaces and exercises the native futex ABI with a managed worker stack.
  Run it on an ext4 data volume after creating a link with `ln -s target LINK`.
- Append opens and file-backed mlibc mmap remain outside this port. Native
  applications can use native threading and file-backed mappings. The native
  POSIX archive continues to use its published call layouts.
- Hosted `symlink`, `rename`, `getcwd` and `chdir` reuse existing VFS calls.
  Hosted `realpath` uses [call 36 v3](SYSCALLS.md#call-36-v3--resolved-absolute-path)
  to resolve relative paths and symlinks with the same namespace and ACL
  checks as native callers. An allocated result grows as needed. With caller
  storage, the application supplies at least `PATH_MAX` bytes.
- Hosted `opendir` and `readdir` hold a native directory capability and use
  its opaque enumeration cookies. Closing the descriptor releases that
  capability. Directory entries use the hosted `struct dirent` format and
  failed reads return errno. The native filesystem enumeration and seek
  contracts are unchanged.
- Hosted `stat`, `lstat` and `fstat` on native file and directory descriptors
  return identity, type, size, and available access and modification times.
  The mode projects native owner and world bits. Native tag checks remain in
  force. UID and GID use the unknown sentinel, link count and block size are
  synthesized, and allocation and change time are unavailable. A captured
  legacy standard regular-file stream queries the pinned backing file when the
  handle carries `FS_METADATA` (and returns `EACCES` when metadata authority
  was omitted or attenuated); captured pipe and console streams synthesize
  their FIFO or character-device mode. Read-only `open` of a directory acquires
  a directory descriptor usable with `fstat` and `fdopendir`, while write opens
  of a directory return `EISDIR`.
- Hosted `utimensat` and `futimens` use [call 66](SYSCALLS.md#call-66--set-file-times).
  They support explicit timestamps, `UTIME_NOW`, `UTIME_OMIT`, and relative
  paths from a retained directory descriptor. The native VFS enforces
  authorization and the stat ABI reports available nanoseconds.
- Hosted `pipe`, `dup`, `dup2` and descriptor `fcntl` use process-local slots
  with independent close-on-exec flags. Pinned operations keep the open
  description alive across concurrent close. Pipe direction and EOF use
  the native pipe objects. Regular-file and directory cursor operations
  serialize only within one native description. The slot table uses sparse blocks
  so a large explicitly requested descriptor does not allocate its gaps.
  `fcntl` supports descriptor flags, duplication, and querying the current
  access mode. Record locks, mutable append and nonblocking I/O are outside
  this static port.
- Hosted pthreads use managed native stacks and a per-thread mapping for
  static TLS, the libc thread control block, and thread-specific keys. Join
  waits for native retirement. Detached threads release their mapping when
  the last reference drops, including on self-exit. The static port supports
  default guards and configured stack sizes. Caller-supplied stacks,
  alternate guards, signal masks, affinity, scheduling attributes, and
  `PTHREAD_PROCESS_SHARED` mutex, condition, barrier, and rwlock attributes
  return `ENOTSUP`.
- `posix_spawn` and `posix_spawnp` snapshot the caller's descriptors, apply
  close, dup2, open, chdir and fchdir actions in order, and omit survivors
  marked close-on-exec. The original descriptors and cwd remain owned by the
  caller. The selected file descriptions, including their current offsets,
  are shared with the child. Like normal POSIX file actions, open or truncate
  effects on the filesystem can precede a failed launch. Gultall ACL and
  inheritance rules govern file creation and access. Signal, credential,
  session and scheduling spawn attributes return ENOSYS.
- `waitpid` consumes a hosted child completion once. It supports a selected
  child, any child, and WNOHANG. A selected-child wait is event-driven.
  Wait-any refreshes its snapshot every 20 ms to include children launched
  by concurrent threads. Process-group waits and stop notifications are
  outside the hosted surface. `system` and `popen` use `shell -c` through
  spawn. Fork, sockets and dynamic objects remain unsupported.
