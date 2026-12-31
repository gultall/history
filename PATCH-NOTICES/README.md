# Toolchain patch notices

Gultall contributors modified the upstream projects below for the Gultall operating system. The 18 linked diffs show the changes exactly as archived at M48a. Each date is the most recent change to that patch in the original repository through M48a. These notices accompany the patches and preserve the terms for the upstream material they contain. The archive's root license does not override those terms.

The [developer source pins](../snapshot/config/toolchains/developer/sources.json), [LLVM recipe](../snapshot/tools/native_toolchain.py) and [Rust toolchain file](../snapshot/rust-toolchain.toml) identify the inputs. Upstream archives and compiled executables are outside this collection.

## Terms and modifications

| Component | Gultall changes | Upstream terms and attribution |
|---|---|---|
| Berkeley Yacc | Interrupt handling and temporary files | [Public domain and warranty notice](byacc.txt) |
| Flex | Starting filter processes | [Flex terms](flex.txt) and [source notices](flex-headers.txt) |
| LLVM project | Target support, host integration, code generation, locale and output handling | Apache-2.0 with LLVM exceptions. See [LLVM](llvm-llvm.txt), [Clang](llvm-clang.txt), [LLD](llvm-lld.txt) and [libc++](llvm-libcxx.txt) for full notices and additional terms |
| Lua | Interrupts and console input | [Lua.org and PUC-Rio notice from lua.h](lua.txt) |
| GNU M4 | Standard I/O compatibility and interruption handling | [File notices](m4-headers.txt), [GPLv3](m4.txt) and [LGPLv2.1](m4-LGPL-2.1.txt). See scope below |
| MicroPython | Gultall console, files and runtime support | [MIT license](micropython.txt) and [file notices](micropython-headers.txt) |
| QuickJS | Gultall runtime and I/O support | [MIT license](quickjs.txt) and [file notices](quickjs-headers.txt) |
| Rust standard library | Gultall platform, file and process support | [Rust contributor credits and exceptions](rust-COPYRIGHT-library.html), [Apache-2.0](rust-Apache-2.0.txt) or [MIT](rust-MIT.txt). The backtrace changes also have [Apache-2.0](backtrace-LICENSE-APACHE.txt) and [MIT](backtrace-LICENSE-MIT.txt) notices |
| Samurai | Shell invocation and host support | [Samurai license](samurai.txt) |

### GNU M4 file scope

The changes to GNU M4's `src/m4.c` and `lib/fpending.c` are distributed under GPL-3.0-or-later. The changes to `lib/freadahead.c`, `lib/freading.c`, `lib/fpurge.c`, `lib/fseterr.c` and `lib/getlocalename_l-unsafe.c` are distributed under LGPL-2.1-or-later. Gultall modified these files for its native runtime. The dated patches below identify the changes. No warranty is offered.

## Archived changes by upstream release

### [byacc-20260126](https://invisible-island.net/archives/byacc/byacc-20260126.tgz)

- [byacc-01-native-interrupts.patch](../snapshot/config/toolchains/developer/byacc-01-native-interrupts.patch) · 2026-12-26
- [byacc-02-temp-mode.patch](../snapshot/config/toolchains/developer/byacc-02-temp-mode.patch) · 2026-12-26

### [flex-2.7.26](https://github.com/westes/flex/releases/download/v2.7.26/flex-2.7.26.tar.gz)

- [flex-01-spawn-filters.patch](../snapshot/config/toolchains/developer/flex-01-spawn-filters.patch) · 2026-12-26

### [llvm-project-22.1.0.src](https://github.com/llvm/llvm-project/releases/download/llvmorg-22.1.0/llvm-project-22.1.0.src.tar.xz)

- [01-gultall-target.patch](../snapshot/config/toolchains/llvm/01-gultall-target.patch) · 2026-12-26
- [02-gultall-host.patch](../snapshot/config/toolchains/llvm/02-gultall-host.patch) · 2026-12-26
- [03-gultall-close.patch](../snapshot/config/toolchains/llvm/03-gultall-close.patch) · 2026-12-26
- [04-gultall-codegen.patch](../snapshot/config/toolchains/llvm/04-gultall-codegen.patch) · 2026-12-26
- [05-gultall-output.patch](../snapshot/config/toolchains/llvm/05-gultall-output.patch) · 2026-12-26
- [06-gultall-libcxx.patch](../snapshot/config/toolchains/llvm/06-gultall-libcxx.patch) · 2026-12-26
- [07-gultall-link-cleanup.patch](../snapshot/config/toolchains/llvm/07-gultall-link-cleanup.patch) · 2026-12-26

### [lua-5.4.9](https://www.lua.org/ftp/lua-5.4.9.tar.gz)

- [lua-01-native-interrupts.patch](../snapshot/config/toolchains/developer/lua-01-native-interrupts.patch) · 2026-12-26
- [lua-02-console-input.patch](../snapshot/config/toolchains/developer/lua-02-console-input.patch) · 2026-12-26

### [m4-1.4.20](https://ftp.gnu.org/gnu/m4/m4-1.4.20.tar.xz)

- [m4-01-mlibc-stdio.patch](../snapshot/config/toolchains/developer/m4-01-mlibc-stdio.patch) · 2026-12-26
- [m4-02-native-interrupts.patch](../snapshot/config/toolchains/developer/m4-02-native-interrupts.patch) · 2026-12-26

### [micropython-1.26.1](https://codeload.github.com/micropython/micropython/tar.gz/refs/tags/v1.26.1)

- [micropython-gultall.patch](../snapshot/config/toolchains/developer/micropython-gultall.patch) · 2026-12-27

### [quickjs-2026-06-04](https://bellard.org/quickjs/quickjs-2026-06-04.tar.xz)

- [quickjs-gultall.patch](../snapshot/config/toolchains/developer/quickjs-gultall.patch) · 2026-12-27

### [Rust 1.99.0](https://github.com/rust-lang/rust/tree/1.99.0/library)

- [library.patch](../snapshot/tools/rust_std/library.patch) · 2026-12-26

### [samurai-1.2](https://github.com/michaelforney/samurai/releases/download/1.2/samurai-1.2.tar.gz)

- [samurai-01-host.patch](../snapshot/config/toolchains/developer/samurai-01-host.patch) · 2026-12-26
