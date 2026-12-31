"""Cross-build the MicroPython Unix interpreter for Gultall's hosted runtime."""

from pathlib import Path
import shutil

from native_toolchain import command

PORT = Path(__file__).resolve().parents[1] / "payloads/micropython"
INPUTS = (Path(__file__), *sorted(PORT.glob("*.[ch]")))


def build(source, work, cc, root, console, lines, install_binary, jobs):
    unix = source / "ports/unix"
    for path in INPUTS[1:]:
        shutil.copyfile(path, unix / path.name)
    # The Unix default links host libm and uses POSIX signal and termios APIs.
    # Gultall provides math in libc and a line editor over the native seat.
    command(["make", "-C", unix, "-j", str(jobs), "VARIANT=minimal", "BUILD=build-gultall",
             f"CC={cc}", "STRIP=", "MICROPY_ROM_TEXT_COMPRESSION=0",
             "SRC_C=main.c gccollect.c gultall.c",
             f"LDFLAGS=-Wl,--gc-sections,-z,stack-size=1048576 {console} {lines}",
             f"MICROPY_GIT_TAG=v{source.name.removeprefix('micropython-')}"])
    install_binary(unix / "build-gultall/micropython", root, "micropython")
