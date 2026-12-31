"""Build the pinned QuickJS engine, native SDK and Gultall shell."""

from pathlib import Path
import shutil

from native_toolchain import command


SHELL = Path(__file__).resolve().parents[1] / "payloads/commands/hosted/qjs.c"
INPUTS = (Path(__file__), SHELL)


def build(source, work, cc, root, console, lines, install_binary):
    version = (source / "VERSION").read_text().strip()
    flags = [cc, "-O2", "-std=gnu11", "-fwrapv", "-I", source, f'-DCONFIG_VERSION="{version}"']
    objects = []
    for unit in ("quickjs", "dtoa", "libregexp", "libunicode", "cutils"):
        obj = work / f"qjs-{unit}.o"
        command([*flags, "-c", source / f"{unit}.c", "-o", obj])
        objects.append(obj)

    # The public SDK links only the engine. The shell handles the native
    # console, module search, files and stream ownership.
    library = root / "usr/lib/libquickjs.a"
    command(["llvm-ar", "rcs", library, *objects])
    shutil.copyfile(source / "quickjs.h", root / "usr/include/quickjs.h")
    target = work / "qjs"
    # Keep the upstream shell's 1 MiB recursion budget and reserve equal
    # space for native callbacks and startup on a demand-paged stack.
    command([*flags, "-Wl,-z,stack-size=2097152", source / "quickjs-libc.c",
             SHELL, console, lines, library, "-o", target])
    install_binary(target, root, "qjs")
