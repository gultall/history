# M46d native C and C++ toolchain

The founder selected Clang and LLD for native C and C++ development.
The standard system image places `clang`, `clang++`, `ld.lld` and `llvm-ar`
in `/bin`. Clang supplies the X86 integrated assembler and compiler
headers. The SDK supplies the mlibc headers and startup objects, compiler-rt
builtins, and one shared libc++ with libc++abi and libunwind. The compiler
selects `x86_64-unknown-gultall`, the mlibc startup objects, eager
binding, RELRO and the M46a interpreter at `/lib/ld.so`. Packaged tools
use the system library directories. It emits PIE
executables and ELF shared libraries. LLD writes regular outputs through an
exclusive temporary file and publishes them by rename with the requested
output permissions. The previous file stays available if preparation fails.
Clang leaves publication and cleanup of the final link output to native LLD.
[Accepted dynamic ABI](M46a-DESIGN.md)

## Build the system image

`just build`, `just build-system` and `just flash` use the same system
build. The live system and the install archive both include the tools.
The first build downloads the pinned sources to `build/developer-sources/`,
verifies their SHA-256 hashes and cross-builds against the system mlibc
sysroot. For an offline bootstrap, put `llvm-project-22.1.0.src.tar.xz`
and the seven archives named in the developer source pins in that directory.
Subsequent builds reuse completed stages under `build/`. The host needs
CMake, Ninja, Make, patch, GNU m4 and the Clang/LLVM tools.

[LLVM 22.1.0 source release](https://github.com/llvm/llvm-project/releases/tag/llvmorg-22.1.0)
[Developer tool source pins](../config/toolchains/developer/sources.json)

```sh
just build
just qualify-m46d
just qualify-m46d --tools-only --output build/developer-tool-qualification
```

The image is `build/gultall-system.img`.
The tool build enables only the X86 code generator. The SDK's initial
libc++ configuration includes the pthread API, C++ ABI and unwind runtime.
The locale messages facet uses libc++'s fallback for platforms without
POSIX message catalogs. Hosted compiler-driver links target dynamic PIE and
shared libraries. The existing host build still supplies static Gultall
binaries.

## Native build and code generation tools

| Commands | Use in Gultall |
| --- | --- |
| `samu` | Run incremental `build.ninja` builds through the native shell. The current port runs one job at a time. |
| `lua`, `luac` | Run Lua or compile scripts to bytecode. The SDK also provides headers in `/usr/include/lua` and `/usr/lib/liblua.a`. |
| `re2c`, `flex` | Generate scanners from re2c specifications or Lex/Flex `.l` files. Flex calls the bundled GNU `m4`. |
| `byacc`, `yacc`, `lemon` | Generate C parsers from Berkeley Yacc or Lemon grammars. |

The image build bootstraps the binaries so they are available at first boot.
To compile Samurai from its installed source in Gultall, run these commands
from a writable directory.

```sh
samu -f /usr/share/samurai/rebuild.ninja
./samu-rebuilt --version
```

The developer-tool qualification also uses Samurai to generate, compile and
run parsers and checks that changing one lexer specification rebuilds only
its scanner and client. The Lua check compiles and executes bytecode.

## Compile and link in Gultall

Run these commands from a writable directory containing `main.c`,
`widgets.c` and `inspect.cpp`.

```sh
clang -c main.c -o main.o
clang -fPIC -shared widgets.c -Wl,-soname,libwidgets.so -o libwidgets.so
clang main.o -L. -lwidgets '-Wl,-rpath,$ORIGIN' -o main
./main
clang++ -std=c++20 inspect.cpp -o inspect
./inspect
```

A compile-and-run configuration probe can use the existing shell's
`clang conftest.c -o conftest && ./conftest`. Use `test`, `shift` and multiline `if` for conditional builds or staging.
See the [shell manual](../payloads/commands/definitions/shell.md) for the
script grammar and argument forwarding rules.
[Shell milestone](../milestones/46/46f.md)

The native `gultall_native_process_id()` function in `<sys/gultall.h>`
returns the current boot-local process ID. Use `getpid()` from `<unistd.h>`
for the hosted ID that matches `posix_spawn()` and `waitpid()` in the parent.
Use `man clang`, `man lua` and `man samu` for the installed port manuals.
[POSIX-001](../qualification/debt/POSIX-001.md)
[DOC-003](../qualification/debt/DOC-003.md)

## API-001 inventory

Call 38 version 1 and the corresponding version 2 startup record are
retired. Native callers that need no environment entries pass an empty
environment in the version 2 spawn descriptor. C environment getters borrow
the common environment prefix of a validated v3 or v4 startup record. Rust
environment import and the native shell also require a live v3 or v4 record.
Qualification sends the
retired header at a page boundary and expects EINVAL before the kernel
reads anything beyond that header. An accepted version at the same address
expects EFAULT when the remainder is absent.
[Spawn and startup contracts](SYSCALLS.md#call-38-explicit-process-spawning-m12a)

The following layouts have distinct live clients or persisted-format
obligations:

| Family | Retained dependency |
| --- | --- |
| Call 38 v2 | `desktop.rs` uses environment and explicit startup grants for process launch. This layout also supplies the v3 startup record with no explicit standard roles. |
| Call 38 v3 and startup v4 | Terminal opens the interactive shell with explicit console grants and job control. Startup v4 supplies the console handles after the v3 environment prefix. |
| Call 38 v4 | Shell pipelines and `init/runasd.rs` bind independent standard streams. |
| Call 38 v5 and v6 | Init gives the greeter or login desktop its selected session with v5. Init's service launch path uses v6 to assign a protected role. |
| Call 38 v7 and v8 | File Manager folder actions use v7 to start in an already opened directory. Hosted mlibc uses v8 for its descriptor table and optional directory adoption. |
| Call 27 v1 and v2 | Standard pathname opens in `payloads/lib/fs.rs` use v1. `payloads/keyboard.rs` uses v2 with raw input authority. |
| Call 27 v3 and v4 | `payloads/lib/staged_file.rs` and hosted creation pass an explicit ACL in v3. Folder actions open a regular child of a retained directory in v4. |
| Call 27 v5 and v6 | File Manager Trash selects the native mount of a retained handle in v5. Hosted descriptor and spawn file actions use v6 for relative directory lookup with a shared cursor. |
| Call 31 v1 | Native `payloads/lib/fs.rs` reads the 32-byte identity, kind and size layout for ordinary handles. |
| Call 31 v2 and v3 | The native `stat` command reads the 40-byte executable hint layout. File Manager Properties uses the 64-byte timestamp layout through `timed_stat`. |
| Call 31 v4 | File Manager watches directory changes using generation and cancellation operations. |
| Call 31 v5 and v6 | Hosted mlibc `fstat` consumes the 96-byte POSIX stat layout. Native settings watchers request the 24-byte content revision in v6. |
| Call 32 v1 | Shell directory iteration, `cp`, and `du` use the 32-byte explicit-cookie result. |
| Call 32 v2 and v3 | Native `ls` uses the 40-byte explicit-cookie result with the executable hint. Hosted mlibc uses the same result width in v3 with a kernel-owned shared directory cursor. |
| Call 34 v1, v2 and v3 | Native pathname removal uses v1. File Manager's identity-checked deletes use v2. Staged-file cleanup uses v3 to remove only the pinned original entry. Its named v3 fallback handles confined removable filesystems that cannot remove by handle alone. |
| Call 36 v1, v2 and v3 | Shell and mlibc `getcwd` inspect the current working directory with v1. File Manager folder actions ask for the name of a retained directory with v2. Hosted mlibc `realpath` resolves a supplied counted pathname with v3. |
| Call 46 v1 and v2 | Ordinary pathname rename uses v1. Editor publication and settings replacement use v2 for identity checks and destination ACL preservation. |
| ACL wire v1/v2 and ext4 persistent metadata | Tag-only values and typed user rules both occur in stored ACLs. Access, replacement and migration must preserve their owner, defaults and named rules. The package and existing volumes use the current decoders. |
| Kernel loader handoff, static ELF and dynamic startup | Boot loader and kernel share the current private handoff version. Static ELF uses the ordinary native startup. Dynamic startup passes ELF auxiliary vectors and a pointer to a current native startup record. |
| Seat synchronization v1 and v2 | C command stdin and Pointer Demo use v1 through `seat_synchronize`. The shell uses v2 to read loss generation with the same seat state. |
| Call 53 v1 and v2 | The native identity wrapper queries the caller via v1. Init's login and account services use v2 to validate or provision a home using its account UUID and to create the login. |
| Call 53 v3 and v4 | `runasd` validates a proposed launch in v3 and submits audited launch with the request sequence in v4. |
| Graphics and UI formats | The compositor's surface protocol, dynamically linked UI picker and message client, and static UI consumers use their accepted, independently versioned contracts. |
| On-disk GPT, ext4/JBD2, FAT/exFAT and project JSONC schemas | Persistent or externally specified formats have independent versioning and need their own migration decisions. |

Independent review owns acceptance and disposition of the remaining inventory.
[API-001](../qualification/debt/API-001.md)
