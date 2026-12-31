# Hosted Rust on Gultall

M46i adds a host cross-build for Rust programs using the standard library.
Run these commands from the repository root with the usual image dependencies,
GNU patch, and the components in `rust-toolchain.toml`.

```sh
python3 tools/hosted_rust.py hello.rs -o build/hello.elf
just build-system
just qualify-m46i build/gultall-system.img build/m46i-check
```

The first command compiles a Rust 2024 crate root to a static Gultall ELF.
It accepts ordinary modules. The image build separately packages the
[integration program](../payloads/qualification/rust_std.rs) at
`/tests/rust_std`. To exercise it from Terminal, run
`cd ~ && /tests/rust_std "two words"`. Qualification uses a fresh output
directory, boots a disposable copy in KVM and checks version pixels, release,
exit status and both output streams. Pass `--accel tcg` for emulation.

## Target and build ownership

* [The target](../config/toolchains/x86_64-unknown-gultall.json) is an
  x86-64 Unix-family target with `target_os = "gultall"`, native ELF TLS,
  64-bit atomics, no red zone, static relocation and aborting panics.
  LLD uses `payloads/mlibc.ld`, the [M41a SDK](M41a-IMPLEMENTATION.md)
  startup object and libc archive, and a 2 MiB guarded hosted main stack.
  No host libc or unwinder is linked. Backtrace collection is disabled.
  Existing freestanding programs still use `x86_64-unknown-none`.
* [The cross-builder](../tools/hosted_rust.py) checks the installed Rust
  1.99.0 compiler revision. It uses that binary throughout. Rustup provides
  the matching rust-src component and its vendored crates. The build runs
  Cargo offline and locked against a private copy of the library workspace.
  Only these subprocesses enable bootstrap support for the library's internal
  features, Cargo checksum freshness and custom JSON targets. No compiler
  sources, global Cargo configuration changes or nightly installation are
  required.
* [The patch](../tools/rust_std/library.patch) selects the Unix implementations
  and replaces the workspace's libc 0.2.189 dependency with a local copy at
  the same version. Its [target bindings](../tools/rust_std/libc.rs) cover the
  subset used by std. They were derived with bindgen 0.73.2 on the mlibc
  sysroot headers under `--target=x86_64-none-elf -nostdinc -D_GNU_SOURCE`.
  Pointer-sized aliases, mode and directory constants, all-zero pthread
  initializers and wait macros follow the Gultall ABI. On an SDK update
  recheck these, especially the 64-byte, 8-aligned mutex and condvar,
  pointer-sized spawn actions, stat timestamps and dirent. On a Rust update,
  revise the commit check, library patch, locked dependency and bindings
  together. The Rust library license inventory is packaged under
  `/usr/share/licenses/rust`.
* The normal build lock protects staging and image assembly. Under
  `build/rust-std`, the compiler identity, source location and patch digest
  select the source copy. Updated port files are copied only on content
  changes. Cargo retains its own target directory across patch changes,
  checks source checksums, target and flags, and reports the current rlibs
  through its JSON artifact stream. Only that graph is installed in
  `lib/rustlib/x86_64-unknown-gultall/lib`. A manifest tracks both sides
  of each copy and repairs missing or altered installed files. Old hashes
  are pruned. The probe, inventory commands and hosted syscall bindings
  have separate stamps. Each records rustc module dependencies, command,
  compiler, target, rlibs and output state. Executables also track linker,
  script, crt1, libc and any manual and diagnostic objects.
  Changing mlibc relinks the executables. Kernel, account, job-count and unrelated
  payload changes leave the hosted libraries alone. Explicit command-line
  builds always compile the requested application.

## Inventory commands

[lsusb](../payloads/lsusb.rs) and [lspci](../payloads/lspci.rs) use hosted
startup, OS arguments, locked stdout, stderr and process exit codes. They
retain the native inventory readers shared with System Properties. The
kernel exposes these reports as devices, which the regular file interface
cannot open. The PCI database still uses the same validation and numeric
fallback. Both commands keep their 64 KiB stacks and embedded manuals.

On the M46i build, stripping symbols from both baselines for comparison
gave the following ELF file sizes in bytes.

| Command | Native | Hosted |
| --- | ---: | ---: |
| lsusb | 37,456 | 954,232 |
| lspci | 38,240 | 958,392 |

Static linking adds about 1.75 MiB across the pair. The original packaged
lsusb still contained debug data, so the actual increase in packaged ELF
bytes was about 1.03 MiB. Image allocation granularity increased the disk
image by 16 MiB. These figures measure storage, not resident memory.
For further migrations, favor programs that can replace substantial custom
I/O or process management code with std. Measure the cost of static linking
before converting more small inventory tools.

## Runtime boundaries

mlibc supplies allocation including over-aligned storage, descriptor I/O,
directory iteration, errno, clocks, startup vectors, pthreads and TLS
destructors. The runtime reserves missing standard slots with EOF pipe ends
before other opens can reuse the numbers. Pipe writes report errors without
SIGPIPE handling. File operations inherit mlibc's supported flags and VFS
permissions. Unsupported operations such as append opens can fail. The
current executable path is unavailable. The target uses Rust's unsupported
random backend, whose address-based HashMap seeds provide no entropy
guarantee.

`std::fs` accepts permissions read from metadata in both path and file
operations. It discards the file type before passing the mode to mlibc.
Native ACLs represent owner and world permissions. Group bits must be zero
or match the world bits, and special mode bits return Unsupported. Named
ACL rules and directory defaults remain subject to native policy.
`std::fs::copy` checks the source mode before opening the destination.
Through a private mlibc hook, it clears the world mask on the opened
inode before truncating, which requires ACL edit authority. The existing
owner and named rules govern descriptor I/O during the copy. The source
mode is applied after all bytes have been transferred. If truncation or
transfer fails, the copy returns the error with the world mask cleared
and the destination may contain old or partial bytes. The final ACL edit
can also fail after the bytes are copied. Callers must coordinate
concurrent changes to the destination's data or ACL.
`std::fs::remove_dir_all` returns Unsupported until descriptor-relative
traversal is available. Empty-directory removal remains available through
`std::fs::remove_dir`.

[Command](../tools/rust_std/spawn.rs) keeps Rust's argument and environment
validation, stream ownership and wait-status handling. It uses mlibc's
`posix_spawn` for explicit paths and `posix_spawnp` for ordinary PATH
search. An overridden child PATH is searched explicitly with spawn, so the
parent environment stays unchanged. The environment read lock covers
inherited pointers and PATH lookup. Child-only chdir and dup2 file actions
are destroyed on success or failure. There is no fork path. In-place exec,
pre-exec callbacks, credential and session changes return Unsupported.

Pipe pairs use atomic close-on-exec. Default input for output capture is a
pipe with its writer closed. Null output is unsupported because there is
no null device. With both outputs piped, a [scoped reader](../tools/rust_std/output.rs)
drains stderr while the caller drains stdout. This permits either stream
to exceed pipe capacity before the other produces a byte. Failure to start
the reader drops the endpoints. Capture returns I/O failures after waiting
for the child. Explicitly spawned children must be waited on to release
their completion records, as with other hosted programs.

Until M49c, TCP, UDP, hostname and DNS use Rust's Unsupported backends.
Pure address parsing remains available. Socket descriptor conversions and
Unix-domain sockets are absent. No syscall contract or native wrapper changes
are needed.
