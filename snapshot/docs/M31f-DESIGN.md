# M31f selected applet ports

M31f ships upstream-derived Toybox 0.8.12 programs as independent static
ELF images, invoked through the existing PATH and Gultall `man`. The founder
selected `cksum`, `crc32`, `which`, `unlink`, `dirname`, `basename`,
`base64`, `strings`, `rev`, `uniq`, `sort`, and `sha256sum`. The native
shell and the existing native commands keep their current entry points.
See the [compatibility contract](POSIX.md) and [source and notices](../vendor/toybox/README.md).

## Toolkit and delivery choices

| Approach | Dependencies and maintenance |
| --- | --- |
| BusyBox 1.37.0 multicall | Kconfig can restrict the set. The enabled applets still depend on dispatch, startup, libc, `libbb`, and process/environment conventions. The `cksum` applet uses `getopt32`, `open_or_warn_stdin`, `safe_read`, and shared CRC helpers. `which` uses `find_executable`/`file_is_executable` and host permission predicates. A multicall executable needs per-applet manual selection, invocation links or dispatch, and corresponding GPLv2 source distribution including the port and inputs. |
| BusyBox 1.37.0 selected applets | Smaller reachable code, but still needs per-applet `libbb` dependency closure and the same licensing and source-distribution provisions. Smaller applets save runtime work only if their shared helper subset remains small. |
| Toybox 0.8.12 multicall | Kconfig and generation support a limited applet set, but the common startup, globals, parser, and selected shared helpers are built around POSIX libc. Install links or dispatch explicitly, and add multiple command descriptions to one ELF. Upgrade both launcher and applet patches together. |
| Toybox 0.8.12 selected applets | Preserve selected applet logic and common algorithms while using Gultall's static entry shim and parser. Select only the necessary helper paths and carry the adaptations and applicable 0BSD notices. Each executable has one metadata bundle and ordinary PATH lookup. A newer release requires reviewing the individual source changes and rerunning behavior comparisons. |

BusyBox pin SHA-256:
`3311dff32e746499f4df0d5df04d7eb396382d7e108bb9250e7b519b837043a4`.
The Toybox pin and source origins are in the vendor record.
[BusyBox release](https://busybox.net/downloads/busybox-1.37.0.tar.bz2) · [Toybox release](https://landley.net/toybox/downloads/toybox-0.8.12.tar.gz)

## Dependency groups

- Path spelling and mutation. `basename` and `dirname` work on operands.
  `unlink` uses the same VFS rules as native removal. `which` searches
  path components through ordinary VFS resolution and reads the same open
  object it inspects. An ELF or shebang prefix is advisory. Full interpreter
  and ELF validation still occurs at spawn. This does not add an X_OK emulation.
- Streaming formats. `cksum`, `crc32`, `base64`, `strings`, and
  `sha256sum` reuse sequential C compatibility reads, with partial results and
  explicit stderr errors. The native shell console adapter converts seat
  records only when an applet reads the actual console. Pipe and file
  streams transfer bytes. SHA-256 uses the upstream portable compression
  function without an OpenSSL dependency. File digests are not printed after
  an I/O error.
- Record processing. `rev`, `uniq`, `sort`, and SHA-256 manifest
  verification share a buffered delimiter reader. Records use fallible
  storage. `uniq` keeps two records, and checks pinned input and output
  identities before truncating an output. `sort` collects input before
  opening an output, and orders arena offsets with an in-place heap and
  input-position tie breaker. It supports the whole-record options in its
  manual. Allocation exhaustion is reported without a fixed line or file limit.
- Follow-up candidates. `cut`, `comm`, `paste`, and `od` can build on
  the streaming adapters. Full toolkit traversal (`find`, `ls`, `du`)
  needs descriptor-relative open/stat, public readlink, and richer metadata.
  `env` and `xargs` need PATH/environment policy over native spawn.
  `sed` and `awk` need broader text runtimes. M39e schedules `file`
  with native file-backed mapping.

The selected ports use one command continuation and no new shared kernel
state. The C compatibility layer has no global descriptor table or errno.
Each file owns a cursor and an exact native handle. Spawn borrows the stream
handles through the call and the child pins its own bindings. SDK probes
exercise this agreement from C and Rust with real process launches and
three independently selected streams.

## Compiler prioritization

TinyCC 0.9.27 is a candidate for dependency analysis. Its source compilation
path uses open/read/close in `libtcc.c` and `tccpp.c`. The ELF and archive
linker in `tccelf.c` uses seekable reads and writes generated output
via create/truncate and stdio. These workflows prioritize checked read and write,
seekable or positional I/O, metadata, create/truncate, and then a reusable
stdio and allocation layer. A `-run` or shared-library host workflow also
has executable-memory and dynamic-linker requirements, which are separate
from a compiler that emits a native static Gultall ELF. This prioritizes
interfaces without selecting a compiler for M46b.
[TinyCC 0.9.27 release](https://download.savannah.gnu.org/releases/tinycc/tcc-0.9.27.tar.bz2)

## Reproduce comparisons

Build Toybox 0.8.12 on a POSIX host using its `make defconfig` and `make`.
Build a disposable Gultall image with `GULTALL_M31F_TESTS=1 just build-system`.
Pass that image and the host Toybox executable to `just qualify-m31f`.
The production build omits the probe binaries. The host runner drives and
observes the guest. All applet and SDK operations execute within Gultall.
