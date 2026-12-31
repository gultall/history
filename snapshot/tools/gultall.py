#!/usr/bin/env python3
"""Build and observe Gultall; guest functionality is never implemented by this tool."""
import argparse
from concurrent.futures import ThreadPoolExecutor
from functools import partial
from datetime import datetime, timezone
import gzip
import hashlib
import json
import os
from pathlib import Path
import re
import secrets
import stat
import time
import subprocess
import shutil
import tarfile
import tempfile
from uuid import uuid4

import editor_oniguruma
import hosted_rust
from build_cache import PayloadBuild, build_lock, extract_changed, file_state, write_changed
import boot_configuration
import command_metadata
import disk_layout
import pci_names
import timezone_data

ROOT = Path(__file__).resolve().parent.parent
BUILD = ROOT / "build"
SYSTEM_IMAGE = BUILD / "gultall-system.img"
FIXTURE_IMAGE = "gultall-fixture.img"
FIXTURE_PORT = "0a.0"
_payload_build = None
LEGACY_DESKTOP_FIXTURES = ROOT / "qualification/fixtures/desktop"
FIRMWARE = Path(os.environ.get("GULTALL_OVMF", "/usr/share/edk2/ovmf/OVMF_CODE.fd"))

def call(args, **kwargs):
    subprocess.run(list(map(str, args)), cwd=ROOT, check=True, **kwargs)

# The linked payload inventory supplies the ext4 staging tree.
PAYLOAD_INVENTORY = {}
TOYBOX_APPLETS = {
    "cksum": ("cksum", ()), "crc32": ("cksum", ("TOYBOX_CRC32",)),
    "dirname": ("path", ()), "basename": ("path", ("TOYBOX_BASENAME",)),
    **{name: (name, ()) for name in
       ("which", "unlink", "base64", "strings", "rev", "uniq", "sort", "sha256sum", "file")},
}
COMMANDS = ("man pager disk format df du fsck ansidemo printenv cat dmesg echo ls write cp mv find grep ln rm mkdir rmdir head tail wc cmp stat sleep test true false clear now cal cowsay pwd pointerdemo shutdown reboot remount-root automatic-login repair-sign-in acl quarantine passwd useradd userdel tag administrator runas whoami id uptime".split()
            + list(TOYBOX_APPLETS))
MAN_ALLOCATION_CASES = [0, 3, 4, 6, 7, 8, 12, 68]
MAN_ALLOCATION_PAYLOADS = {f"man_alloc{n}" for n in MAN_ALLOCATION_CASES}
MAN_OUTPUT_PAYLOADS = {f"man_output{n}" for n in range(1,5)}
MAN_INPUT_PAYLOADS = {f"man_input{n}" for n in range(1,5)}
MAN_TEST_PAYLOADS = MAN_ALLOCATION_PAYLOADS | MAN_OUTPUT_PAYLOADS | MAN_INPUT_PAYLOADS
SBASE_SUPPORT = tuple(f"vendor/sbase/libutil/{name}.c" for name in (
    "ealloc", "eprintf", "eregcomp", "fshut", "reallocarray", "strlcat", "strlcpy", "strtonum",
)) + tuple(f"vendor/sbase/libutf/{name}.c" for name in (
    "rune", "utf", "runetype", "isdigitrune", "isspacerune",
))
AWK_GENERATED = BUILD / "awk"
GZIP_SOURCES = ("payloads/commands/hosted/gzip.c",) + tuple(
    f"vendor/zlib/{name}.c" for name in
    ("adler32", "crc32", "deflate", "inflate", "inftrees", "inffast", "trees", "zutil")
)
HOSTED_TOOLS = {
    **{name: (f"vendor/sbase/{name}.c", *SBASE_SUPPORT) for name in ("sed", "expr")},
    "awk": tuple(f"vendor/onetrueawk/{name}.c" for name in
                 ("b", "lex", "lib", "main", "math", "parse", "run", "tran")) +
           (AWK_GENERATED / "awkgram.tab.c", AWK_GENERATED / "proctab.c"),
    **{name: (f"payloads/commands/hosted/{name}.c",) for name in ("xargs", "patch", "tar")},
    "gzip": GZIP_SOURCES,
    "gunzip": GZIP_SOURCES,
    **{name: (f"vendor/toybox/hosted/{name}.c",) for name in
       ("tee", "cut", "seq", "nl", "fold", "touch", "xxd")},
    "tr": ("vendor/openbsd/tr/tr.c", "vendor/openbsd/tr/str.c"),
    "diff": tuple(f"vendor/openbsd/diff/{name}.c" for name in
                  ("diff", "diffdir", "diffreg", "xmalloc")),
    **{name: (f"payloads/commands/hosted/{name}.c",) for name in
       ("readlink", "realpath", "tree", "time", "watch", "fortune")},
}
MLIBC_PROBES = ("mlibc_probe", "mlibc_copy", "mlibc_posix_probe")
CARD_GAMES = {"pine_pairs": "pine-pairs", "summit_stacks": "summit-stacks", "scopa": "scopa"}
BOARD_GAMES = {"checkers", "minesweeper"}
DESKTOP_APPS = {"checkers": "checkers", "minesweeper": "minesweeper",
               "sunday_drive": "sunday-drive", "sand_sparks": "sand-sparks",
               "appearance": "appearance", "clipboard_prefs": "clipboard-preferences", "clipboard_viewer": "clipboard", "image_viewer": "image-viewer", "pdf_viewer": "pdf-viewer", "font_viewer": "font-viewer",
               "json_editor": "json-editor", "hex_editor": "hex-editor", "calculator": "calculator", "paint": "paint", "stickers": "stickers",
               "resource_monitor": "resource-monitor", "file_manager": "file-manager", "user_manager": "user-manager",
               "date_time_settings": "date-time-settings", "association_settings": "file-associations",
               "control_panel": "control-panel", "system_properties": "system-properties",
               "keyboard_settings": "keyboard-settings", "mouse_settings": "mouse-settings",
               "automatic_login_settings": "automatic-login-settings", "power_settings": "power-settings"}
DOCUMENTED_PAYLOADS = set(COMMANDS) | {"fetch", "lspci", "lsusb", "folder_action", "open", "command_fixture", "shell", "terminal", "editor", "bitblast", "surfacedemo"} | MAN_TEST_PAYLOADS | set(MLIBC_PROBES) | HOSTED_TOOLS.keys() | CARD_GAMES.keys() | DESKTOP_APPS.keys()
FONT_ASSETS = {
    "JetBrainsMonoNL-BoldItalic.ttf": "vendor/jetbrains-mono/JetBrainsMonoNL-BoldItalic.ttf",
    "JetBrainsMonoNL-Italic.ttf": "vendor/jetbrains-mono/JetBrainsMonoNL-Italic.ttf",
    "JetBrainsMonoNL-Bold.ttf": "vendor/jetbrains-mono/JetBrainsMonoNL-Bold.ttf",
    "JetBrainsMonoNL-Regular.ttf": "vendor/jetbrains-mono/JetBrainsMonoNL-Regular.ttf",
    "LiberationSans-Regular.ttf": "vendor/liberation-sans/LiberationSans-Regular.ttf",
    "JetBrainsMono-OFL.txt": "vendor/jetbrains-mono/OFL.txt",
    "SourceSans3-Regular.ttf": "vendor/source-sans-3/SourceSans3-Regular.ttf",
    "SourceSans3-OFL.txt": "vendor/source-sans-3/OFL.txt",
    "Inter-Regular.ttf": "vendor/inter/Inter-Regular.ttf",
    "Inter-OFL.txt": "vendor/inter/OFL.txt",
    "NotoSans-Regular.ttf": "vendor/noto-sans/NotoSans-Regular.ttf",
    "NotoSans-OFL.txt": "vendor/noto-sans/OFL.txt",
    "LiberationSans-OFL.txt": "vendor/liberation-sans/OFL.txt",
    "FTL.TXT": "vendor/freetype/FTL.TXT",
    "DejaVuSans.ttf": "vendor/dejavu-sans/DejaVuSans.ttf",
    "DejaVuSansMono.ttf": "vendor/dejavu-sans/DejaVuSansMono.ttf",
    "DejaVuSansMono-Bold.ttf": "vendor/dejavu-sans/DejaVuSansMono-Bold.ttf",
    "DejaVuSerif.ttf": "vendor/dejavu-sans/DejaVuSerif.ttf",
    "DejaVuSans-LICENSE.txt": "vendor/dejavu-sans/LICENSE",
}
NORMAL_PAYLOADS = set(COMMANDS) | HOSTED_TOOLS.keys() | {"fetch", "lspci", "lsusb", "folder_action", "open", "shell", "ipc_coordinator", "ipc_worker", "filesystem", "filesystem_rust", "keyboard", "init", "compositor", "desktop_shell", "terminal", "editor", "find_window", "greeter"} | CARD_GAMES.keys() | DESKTOP_APPS.keys()
SESSION_PAYLOADS = {"login_actions": "/usr/libexec/login-actions", "runasd": "/usr/libexec/runasd",
                    "mountd": "/usr/libexec/mountd",
                    "fat_volume": "/usr/libexec/fat-volume",
                    "crashd": "/usr/libexec/crashd", "welcome": "/etc/login.d/welcome"}
INSTALLER_FILES = {"/bin/bitblast"}
APPLICATION_ICONS = {
    "bitblast": "installer", "editor": "editor", "surfacedemo": "teal-demo",
    "terminal": "terminal", "welcome": "welcome", "find_window": "find",
    **DESKTOP_APPS,
    **CARD_GAMES,
    "clipboard_prefs": "appearance",
    "clipboard_viewer": "text-file",
    "date_time_settings": "date-time-settings",
    "association_settings": "file-associations",
    "automatic_login_settings": "automatic-login",
    "keyboard_settings": "keyboard",
    "mouse_settings": "mouse",
    "power_settings": "power",
}
# These M9c programs are included in qualification images.
SYSTEM_PAYLOADS = NORMAL_PAYLOADS - {"filesystem", "filesystem_rust"}
SYSTEM_PAYLOADS.add("pdf_render")
C_FLAGS = ["clang", "-c", "-target", "x86_64-none-elf", "-Os", "-ffreestanding",
           "-fno-stack-protector", "-fno-pic", "-mno-red-zone", "-Wall", "-Wextra", "-Werror"]


def version_label(raw):
    """Validate version bytes; return unknown rather than inventing a label."""
    def unique(pairs):
        result = {}
        for key, value in pairs:
            if key in result:
                raise ValueError("duplicate version key")
            result[key] = value
        return result
    try:
        data = json.loads(raw, object_pairs_hook=unique)
        if (isinstance(data, dict) and set(data) == {"version", "label"}
                and type(data["version"]) is int and data["version"] == 1
                and isinstance(data["label"], str) and 1 <= len(data["label"]) <= 40
                and all(32 <= ord(c) <= 126 for c in data["label"])):
            return data["label"]
    except (ValueError, TypeError, UnicodeError):
        pass
    return None


def payload_basename(stem):
    if stem in {"find_window", "desktop_shell", "folder_action"}:
        return stem.replace("_", "-")
    return DESKTOP_APPS.get(stem, CARD_GAMES.get(stem, stem))


def kernel_release(label):
    milestone = re.fullmatch(r"Milestone ([0-9]+)([a-z]?)", label or "")
    if milestone is None:
        return None
    number, suffix = milestone.groups()
    patch = ord(suffix) - ord("a") + 1 if suffix else 0
    return f"0.{int(number)}.{patch}"


def link_payload(stem, rust=False, objects=(), ui_sysroot=None):
    if stem in UI_APPS - {"open"} or stem in {"bitblast", "calculator", "surfacedemo"}:
        objects = (*objects, BUILD / "gui_marker.o")
    if stem in APPLICATION_ICONS:
        icons = LEGACY_DESKTOP_FIXTURES / "icons" if stem == "surfacedemo" else ROOT / "config/icons"
        icon = icons / f"{APPLICATION_ICONS[stem]}.png"
        assembly, obj = BUILD / f"{stem}_icon.S", BUILD / f"{stem}_icon.o"
        write_changed(assembly, f'.section .gultall.icon,"",@progbits\n.incbin "{icon}"\n'.encode())
        payload_tool(["clang", "-c", "-target", "x86_64-none-elf", assembly, "-o", obj], inputs=(icon,))
        objects = (*objects, obj)
    if ui_sysroot is None:
        flags = ["-T", "payloads/link.ld"]
        entry = BUILD / "entry.o"
        libraries = []
    else:
        flags = ["-pie", "-T", "payloads/ui-pie.ld", "-z", "relro", "-z", "now",
                 "-z", "stack-size=262144", "--dynamic-linker", "/lib/ld.so"]
        entry = ui_sysroot / "ncrt1.o"
        libraries = [BUILD / f"{UI_SONAME}.elf", ui_sysroot / "ld.so"]
    payload_tool(["ld.lld", *flags, "-o",
          BUILD / f"{stem}.elf", entry, BUILD / f"{stem}.{'a' if rust else 'o'}"] +
         ([BUILD / f"{name}{'_allocation' if stem in MAN_TEST_PAYLOADS else ''}.o" for name in ["manual", "manual_elf", "manual_plain", "markdown", "manual_output", "manual_pager"]] if stem == "man" or stem in MAN_TEST_PAYLOADS else []) +
         ([BUILD / "command_metadata_allocation.o", BUILD / f"{stem}_allocation.o"] if stem in MAN_TEST_PAYLOADS else []) +
         (([BUILD / "command_metadata.o"] if stem not in MAN_TEST_PAYLOADS else []) + [BUILD / f"{stem}_definition.o", BUILD / f"{stem}_manual.o"] if stem in DOCUMENTED_PAYLOADS else []) +
         ([BUILD / "command_runtime.o"] if stem in DOCUMENTED_PAYLOADS or stem in {"shell_probe", "shell_environment_probe", "clock_probe", "scroll_probe"} else []) +
         (["--defsym=image_start=0x410020"] if stem.startswith("elf_probe") else []) +
         (["--strip-debug"] if stem in {"compositor", "desktop_shell", "surfacedemo", "terminal", "editor", "bitblast", "cowsay", "welcome", "find_window"} or stem in CARD_GAMES or stem in DESKTOP_APPS else []) +
         (["--gc-sections"] if rust or stem in {"cowsay", "now", "cal"} else []) + list(objects) + libraries)
    if stem in DOCUMENTED_PAYLOADS:
        command_metadata.check_elf(BUILD / f"{stem}.elf")
    category = "bin" if stem in NORMAL_PAYLOADS or stem == "surfacedemo" or f"/bin/{stem}" in INSTALLER_FILES else "tests"
    executable = payload_basename(stem)
    PAYLOAD_INVENTORY[stem] = SESSION_PAYLOADS.get(stem, f"/{category}/{executable}")


def prepare_command(stem, defines=(), c_flags=C_FLAGS):
    if stem in DOCUMENTED_PAYLOADS:
        definitions = LEGACY_DESKTOP_FIXTURES / "commands" if stem == "surfacedemo" else ROOT / "payloads/commands/definitions"
        definition = definitions / f"{'man' if stem in MAN_TEST_PAYLOADS else stem}.jsonc"
        bundle, dependencies = command_metadata.compile_definition(definition)
        if stem in MAN_TEST_PAYLOADS:
            bundle["commands"][0]["aliases"].append(stem)
            defines = [*defines, "GULTALL_SYSCALL_TEST"]
        if not any(payload_basename(stem) in [c['id']] + c['aliases'] for c in bundle['commands']):
            raise ValueError(f"{definition}: packaged basename does not match bundle")
        raw = command_metadata.encode(bundle)
        (BUILD / f"{stem}.manual.json").write_bytes(raw)
        # Re-read the definition and all referenced prose before reuse.
        (BUILD / f"{stem}.manual.dependencies.json").write_text(json.dumps([str(definition), *map(str, dependencies)]))
        tables = BUILD / f"{stem}_definition.c"
        write_changed(tables, command_metadata.generate_c(bundle).encode())
        payload_tool(c_flags + (["-DGULTALL_SYSCALL_TEST"] if stem in MAN_TEST_PAYLOADS else []) + ["-I", "payloads/lib", tables, "-o", BUILD / f"{stem}_definition.o"])
        assembly = BUILD / f"{stem}_manual.S"
        write_changed(assembly, ('.section .gultall.command,"",@progbits\n.balign 1\n' +
                            '\n'.join('.byte ' + ','.join(map(str, raw[i:i+64])) for i in range(0,len(raw),64)) + '\n').encode())
        payload_tool(["clang", "-c", "-target", "x86_64-none-elf", assembly, "-o", BUILD / f"{stem}_manual.o"])
        if next(c for c in bundle['commands'] if c['id'] == bundle['default'])['parser'] == 'generated':
            defines = [*defines, "GULTALL_GENERATED_COMMAND", "payload_main=command_main"]
    return defines


def c_payload(stem, source, defines=(), objects=()):
    defines = prepare_command(stem, defines)
    payload_tool(C_FLAGS + [f"-D{name}" for name in defines] +
         [f"payloads/{source}.c", "-o", BUILD / f"{stem}.o"])
    settings = (BUILD / "settings_c.a",) if stem in {"ls", "now", "cal"} else ()
    link_payload(stem, objects=settings + objects)



def build_mlibc(jobs):
    """Build the pinned static and shared sysroot from local sources under build_lock."""
    source = ROOT / "vendor/mlibc"
    cross = ROOT / "config/toolchains/mlibc-x86_64.ini"
    meson = os.environ.get("GULTALL_MESON", "meson")
    options = (
        "--wrap-mode=nodownload", "--force-fallback-for=frigg,libsmarter,freestnd-c-hdrs,freestnd-cxx-hdrs",
        "--prefix=/", "--libdir=lib", "--buildtype=release", "-Ddefault_library=both",
        "-Dposix_option=enabled", "-Dglibc_option=disabled", "-Dlinux_option=disabled",
        "-Dbsd_option=disabled", "-Duse_freestnd_hdrs=enabled", "-Dlibgcc_dependency=false",
    )
    if os.environ.get("GULTALL_M46A_TESTS") == "1":
        options += ("-Dgultall_rtld_tests=true",)
    digest = hashlib.sha256(json.dumps(options).encode())
    for path in sorted((*source.rglob("*"), cross, ROOT / "payloads/lib/gultall.h")):
        digest.update(str(path.relative_to(ROOT)).encode() + b"\0")
        if path.is_symlink():
            digest.update(os.readlink(path).encode() + b"\0")
        elif path.is_file():
            digest.update(hashlib.sha256(path.read_bytes()).digest())
    for name in (meson, "ninja", "clang", "clang++", "ld.lld", "llvm-ar", "llvm-strip"):
        path = shutil.which(name)
        if path is None:
            raise FileNotFoundError(f"mlibc build requires {name}")
        digest.update(json.dumps((path, file_state(Path(path)))).encode())

    directory = BUILD / "mlibc" / digest.hexdigest()
    obj, sysroot = directory / "obj", directory / "sysroot"
    stamp = directory / "installed.json"
    required = {"lib/crt1.o", "lib/Scrt1.o", "lib/ncrt1.o", "lib/crtbeginS.o",
                "lib/crtendS.o", "lib/ld.so", "lib/libc.a", "lib/libc.so", "include/stdio.h"}
    if stamp.is_file():
        try:
            entries = json.loads(stamp.read_text())
            if (isinstance(entries, dict) and required <= entries.keys()
                    and all(file_state(sysroot / name) == state for name, state in entries.items())):
                return sysroot
        except (OSError, ValueError):
            pass
    directory.mkdir(parents=True, exist_ok=True)
    # A failed or damaged output can be reconstructed from its pinned inputs.
    shutil.rmtree(obj, ignore_errors=True)
    shutil.rmtree(sysroot, ignore_errors=True)
    call([meson, "setup", obj, source, "--cross-file", cross, *options])
    call([meson, "compile", "-C", obj, "-j", jobs])
    call([meson, "install", "-C", obj, "--no-rebuild", "--destdir", sysroot])
    entries = {str(path.relative_to(sysroot)): file_state(path)
               for path in sorted(sysroot.rglob("*")) if path.is_file()}
    if missing := required - entries.keys():
        raise ValueError(f"mlibc did not install {', '.join(sorted(missing))}")
    write_changed(stamp, json.dumps(entries, sort_keys=True).encode())
    return sysroot


def prepare_awk():
    source = ROOT / "vendor/onetrueawk"
    AWK_GENERATED.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=AWK_GENERATED) as scratch:
        work = Path(scratch)
        subprocess.run(
            ["bison", "--no-lines", "-d", "-o", "awkgram.tab.c", source / "awkgram.y"],
            cwd=work, check=True,
        )
        call(["clang", "-I", work, source / "maketab.c", "-o", work / "maketab"])
        table = subprocess.check_output([work / "maketab", work / "awkgram.tab.h"])
        for name in ("awkgram.tab.c", "awkgram.tab.h"):
            write_changed(AWK_GENERATED / name, (work / name).read_bytes())
        write_changed(AWK_GENERATED / "proctab.c", table)


def mlibc_payload(stem, sources, sysroot, *, console=None):
    prepare_command(stem)
    elf = BUILD / f"{stem}.elf"
    lib = sysroot / "lib"
    flags = [flag for flag in C_FLAGS if flag != "-ffreestanding"]
    flags += ["-D_GNU_SOURCE" if console else "-D_POSIX_C_SOURCE=200809L",
              "-I", sysroot / "include"]
    if console:
        flags += ["-fno-builtin"]
    if stem == "awk":
        flags += ["-I", "vendor/onetrueawk", "-I", AWK_GENERATED,
                  "-Wno-unused-parameter", "-Wno-sign-compare"]
    if stem in ("sed", "expr"):
        flags += ["-Wno-unused-parameter", "-Wno-sign-compare"]
    objects = []
    for source in sources:
        obj = BUILD / f"{stem}_{Path(source).stem}.o" if console else BUILD / f"{stem}.o"
        payload_tool(flags + [source, "-o", obj])
        objects.append(obj)
    if console:
        objects.append(console)
    if stem in DOCUMENTED_PAYLOADS:
        objects.append(BUILD / f"{stem}_manual.o")
    payload_tool(["ld.lld", "--gc-sections", "-T", "payloads/mlibc.ld", "-o", elf,
                  lib / "crt1.o", *objects, lib / "libc.a"])
    if stem in DOCUMENTED_PAYLOADS:
        command_metadata.check_elf(elf)
    PAYLOAD_INVENTORY[stem] = f"/{'bin' if stem in HOSTED_TOOLS else 'tests'}/{stem}"


def dynamic_fixtures(sysroot):
    lib = sysroot / "lib"
    sdk = "payloads/qualification"
    bind_now = ["-z", "relro", "-z", "now"]

    def obj(stem, *, cpp=False, pie=False, source=None, defines=()):
        compiler = [*C_FLAGS]
        compiler.remove("-fno-pic")
        args = ["-fPIE", "-fno-direct-access-external-data"] if pie else ["-fPIC"]
        if pie:
            args += ["-fstack-protector-strong"]
        if cpp:
            args += ["-x", "c++", "-fno-exceptions", "-fno-rtti"]
        output = BUILD / f"{stem}.o"
        extension = "cpp" if cpp else "c"
        payload_tool(compiler + args + ["-D_GNU_SOURCE", "-I", sysroot / "include",
                                        *defines, f"{sdk}/{source or stem}.{extension}", "-o", output])
        return output

    def dso(name, source, libraries, *, flags=(), artifact=None):
        output = BUILD / f"{artifact or name}.elf"
        payload_tool(["ld.lld", "-shared", *bind_now, *flags, "-soname", f"{name}.so", "-o", output,
                      lib / "crtbeginS.o", source, *libraries, lib / "crtendS.o"])
        return output

    def pie(stem, entry, source, libraries, *, flags=()):
        payload_tool(["ld.lld", "-pie", *bind_now, *flags, "--gc-sections", "--dynamic-linker", "/lib/ld.so",
                      "-o", BUILD / f"{stem}.elf", lib / entry, lib / "crtbeginS.o", source,
                      *libraries, lib / "crtendS.o"])
        PAYLOAD_INVENTORY[stem] = f"/tests/{stem}"

    native = dso("libm46a_native", obj("m46a_native_dso"), [])
    syslib = BUILD / "libm46a_syscall.rlib"
    rust = ["rustc", "--edition=2024", "--target", "x86_64-unknown-none",
            "-C", "panic=abort", "-C", "opt-level=s", "-C", "relocation-model=pic",
            "-C", "no-redzone=yes"]
    payload_tool(rust + ["--crate-type=rlib", "--crate-name", "gultall_syscall",
                        "payloads/lib/gultall.rs", "-o", syslib])
    native_probe = BUILD / "m46a_native.a"
    payload_tool(rust + ["--crate-type=staticlib", "--extern", f"gultall_syscall={syslib}",
                        f"{sdk}/m46a_native.rs", "-o", native_probe])
    pie("m46a_native", "ncrt1.o", native_probe, [native, lib / "ld.so"])
    c_payload("m46a_native_spawner", "qualification/m46a_native_spawner")
    c_payload("m46a_syscalls", "qualification/m46a_syscalls", ["PAYLOAD_NORMAL"])
    libc = lib / "libc.so"
    ctor_obj = obj("m46a_hosted_ctor")
    ctor = dso("libm46a_hosted_ctor", ctor_obj, [libc])
    missing = dso("libm46a_hosted_missing", ctor_obj, [libc])
    child = obj("m46a_hosted_child", pie=True)
    pie("m46a_hosted_child", "Scrt1.o", child, [ctor, libc])
    pie("m46a_hosted_peer", "Scrt1.o", child, [ctor, libc])
    pie("m46a_hosted_missing", "Scrt1.o", child, [missing, libc])
    mlibc_payload("m46a_hosted_spawner", [f"{sdk}/m46a_hosted_spawner.c"], sysroot)
    tls = dso("libm46a_hosted_tls", obj("m46a_hosted_tls_plugin", cpp=True), [libc])
    pie("m46a_hosted_tls", "Scrt1.o", obj("m46a_hosted_tls", pie=True), [libc])
    pie("m46a_introspection", "Scrt1.o", obj("m46a_introspection", pie=True), [libc])
    pie("m46a_tls_churn", "Scrt1.o", obj("m46a_tls_churn", pie=True), [libc, lib / "ld.so"])
    # Bootstrap A with the final SONAME so B records A as a dependency.
    def cycle_member(member, value):
        return obj(f"m46a_cycle_{member}", source="m46a_cycle",
                   defines=(f"-DM46A_MEMBER=m46a_cycle_{member}", f"-DM46A_VALUE={value}"))

    a, b, c = (cycle_member(member, value) for value, member in enumerate("abc", 1))
    bootstrap = dso("libm46a_cycle_a", a, [], artifact="libm46a_cycle_bootstrap")
    cycle_b = dso("libm46a_cycle_b", b, [bootstrap])
    cycle_c = dso("libm46a_cycle_c", c, [])
    cycle_a = dso("libm46a_cycle_a", a, [cycle_b, cycle_c])
    malformed = BUILD / "libm46a_malformed.elf"
    write_changed(malformed, b"\x7fELF")
    PAYLOAD_INVENTORY[malformed.stem] = "/lib/libm46a_malformed.so"
    registration = dso("libm46a_tls_register", obj("m46a_tls_register"), [libc])
    unresolved = dso("libm46a_unresolved", obj("m46a_unresolved"), [])
    unsupported = dso("libm46a_unsupported", c, [],
                      flags=("--disable-new-dtags", "-rpath", "/lib"))
    poison = dso("libm46a_poison", obj("m46a_poison"), [libc])
    origin_dep = dso("libm46a_origin_dep", obj("m46a_origin_dep"), [native],
                     flags=("-rpath", "$ORIGIN"))
    pie("m46a_origin_startup", "Scrt1.o",
        obj("m46a_origin_startup", source="m46a_origin_dep", pie=True,
            defines=("-DM46A_ORIGIN_MAIN",)),
        [native, libc], flags=("-rpath", "$ORIGIN"))
    for case in ("malformed", "unsupported", "denied", "fallback"):
        dep_stem = f"m46a_origin_dep_{case}"
        shutil.copyfile(origin_dep, BUILD / f"{dep_stem}.elf")
        PAYLOAD_INVENTORY[dep_stem] = f"/tests/m46a_origin/{case}/libm46a_origin_dep.so"
        app_stem = f"m46a_origin_startup_{case}"
        shutil.copyfile(BUILD / "m46a_origin_startup.elf", BUILD / f"{app_stem}.elf")
        PAYLOAD_INVENTORY[app_stem] = f"/tests/m46a_origin/{case}/m46a_origin_startup"
    for case, candidate_elf in (("malformed", malformed), ("unsupported", unsupported)):
        cand_stem = f"m46a_origin_cand_{case}"
        shutil.copyfile(candidate_elf, BUILD / f"{cand_stem}.elf")
        PAYLOAD_INVENTORY[cand_stem] = f"/tests/m46a_origin/{case}/libm46a_native.so"
    pie("m46a_loader_errors", "Scrt1.o", obj("m46a_loader_errors", pie=True), [libc, lib / "ld.so"],
        flags=("--export-dynamic-symbol=m46a_record",))
    pie("m46a_protected", "Scrt1.o", obj("m46a_protected", pie=True), [libc])
    for library in (native, ctor, tls, cycle_a, cycle_b, cycle_c, registration, unresolved,
                    unsupported, poison, origin_dep):
        PAYLOAD_INVENTORY[library.stem] = f"/lib/{library.stem}.so"


def build_posix():
    obj = BUILD / "gultall_posix.o"
    archive = BUILD / "libgultall_posix.a"
    payload_tool(C_FLAGS + ["payloads/lib/posix/gultall_posix.c", "-o", obj])
    payload_tool(["llvm-ar", "rcs", archive, obj])
    payload_tool(["rustc", "--edition=2024", "--crate-type=rlib", "--target", "x86_64-unknown-none",
          "--crate-name", "gultall_posix", "-C", "opt-level=2",
          "payloads/lib/posix/gultall_posix.rs", "-o", BUILD / "libgultall_posix.rlib"])
    return archive


def posix_probes(archive, stem="posix_probe", source="posix_probe"):
    c_payload(stem, source, objects=(archive,))
    rust_stem = stem + "_rust"
    payload_tool(["rustc", "--edition=2024", "--crate-type=staticlib", "--target", "x86_64-unknown-none",
          "-C", "panic=abort", "-C", "opt-level=2", "-C", "relocation-model=static",
          "-C", "no-redzone=yes", "--extern", f"gultall_posix={BUILD / 'libgultall_posix.rlib'}",
          "--extern", f"gultall_syscall={BUILD / 'libgultall_syscall.rlib'}",
          f"payloads/{source}.rs", "-o", BUILD / f"{rust_stem}.a"])
    link_payload(rust_stem, rust=True, objects=(archive,))


FT_MODULES = ("base/ftbase", "base/ftdebug", "truetype/truetype", "sfnt/sfnt", "smooth/smooth")
FONT_PORT = ("freetype/platform.c", "freetype/jump.S", "font.c", "font_config.c")
DESKTOP_RUST = ["rustc", "--edition=2024", "--target", "x86_64-unknown-none", "-C", "panic=abort",
                "-C", "opt-level=2", "-C", "relocation-model=static", "-C", "no-redzone=yes"]


PIC_C_FLAGS = [flag for flag in C_FLAGS if flag != "-fno-pic"] + ["-fPIC"]
DESKTOP_PIC = ["relocation-model=pic" if flag == "relocation-model=static" else flag
               for flag in DESKTOP_RUST]


def build_text():
    payload_tool(DESKTOP_PIC + ["--crate-type=rlib", "--crate-name=unicode_segmentation",
                   "vendor/unicode-segmentation/src/lib.rs", "-o", BUILD / "libunicode_segmentation.rlib"])
    payload_tool(DESKTOP_PIC + ["--crate-type=rlib", "--crate-name=gultall_text", "payloads/lib/text.rs",
                   "-o", BUILD / "libgultall_text.rlib"])
    archive = ROOT / "vendor/freetype/freetype-2.15.0.tar.gz"
    digest = "87c7f1f8699b91e89f773f7dcfa505b044e1dae67f62a55d4e29c3afdcac4fb8"
    if hashlib.sha256(archive.read_bytes()).hexdigest() != digest:
        raise ValueError("vendored FreeType checksum mismatch")
    source = BUILD / "freetype-VER-2-15-0"
    with tarfile.open(archive) as package:
        extract_changed(package, BUILD)
    port = ROOT / "payloads/lib/freetype"
    flags = PIC_C_FLAGS + ["-ffunction-sections", "-fdata-sections",
                       '-DFT_CONFIG_OPTIONS_H="options.h"', "-I", port, "-I", source / "include"]
    sources = [source / "src" / (name + ".c") for name in FT_MODULES]
    for file in sources:
        payload_tool(flags + ["-DFT2_BUILD_LIBRARY", "-Wno-unused-variable", "-Wno-unused-function", "-include", port / "platform.h", file,
                      "-o", BUILD / f"font_{file.stem}.o"])
    for file in (port.parent / name for name in FONT_PORT):
        payload_tool(flags + [file, "-o", BUILD / f"font_{file.stem}.o"])
    return [BUILD / f"font_{Path(name).stem}.o" for name in FT_MODULES + FONT_PORT]


def launcher_png_objects(encode=False):
    flags = PIC_C_FLAGS + ["-I", "vendor/lodepng", "-I", "payloads/lib/launcher_port",
        *[f"-DLODEPNG_NO_COMPILE_{part}" for part in
          ("ALLOCATORS", "DISK", "ANCILLARY_CHUNKS", "ERROR_TEXT")]]
    flags += ["-DGULTALL_PNG_ENCODER"] if encode else ["-DLODEPNG_NO_COMPILE_ENCODER"]
    sources = ["vendor/lodepng/lodepng.c", "payloads/lib/launcher_png.c"]
    if encode:
        sources.append("payloads/lib/png_encode.c")
    objects = []
    for source in sources:
        suffix = "_encode" if encode else ""
        obj = BUILD / f"{Path(source).stem}{suffix}.o"
        payload_tool(flags + [source, "-o", obj])
        objects.append(obj)
    return objects


def prepare_image_decoder():
    source = (ROOT / "vendor/wuffs/wuffs-v0.4.0-alpha.12.c.gz").read_bytes()
    digest = "0b0fe14ca37e5d9e6f0e2ab4d7c2c2b2ccb0696782fccb935dcbfc946dbd3331"
    if hashlib.sha256(source).hexdigest() != digest:
        raise ValueError("vendored Wuffs checksum mismatch")
    directory = BUILD / "wuffs"
    directory.mkdir(exist_ok=True)
    write_changed(directory / "wuffs-v0.4.c", gzip.decompress(source))


def thumbnail_objects():
    sources = ["payloads/lib/thumbnail.c", "vendor/tjpgd/tjpgd.c"]
    sources += [f"vendor/zlib/{s}.c" for s in ("adler32", "crc32", "inflate", "inftrees", "inffast", "zutil")]
    objects = []
    for source in sources:
        obj = BUILD / f"thumbnail_{Path(source).stem}.o"
        payload_tool(PIC_C_FLAGS + ["-DZ_SOLO", "-Ivendor/zlib", "-Ivendor/tjpgd",
                                    "-Ipayloads/lib/image_port", source, "-o", obj])
        objects.append(obj)
    return objects


def image_decoder_object():
    prepare_image_decoder()
    obj = BUILD / "image_decode.o"
    payload_tool(PIC_C_FLAGS + ["-ffunction-sections", "-fdata-sections", "-I", BUILD / "wuffs",
                   "-I", "payloads/lib/image_port", "payloads/lib/image_decode.c", "-o", obj])
    return obj


UI_APPS = {*BOARD_GAMES, *CARD_GAMES, "welcome", "control_panel", "system_properties",
           "terminal", "keyboard_settings", "mouse_settings", "power_settings", "automatic_login_settings", "clipboard_prefs", "clipboard_viewer",
           "desktop_shell", "stickers", "sunday_drive", "sand_sparks", "editor", "paint", "find_window", "image_viewer", "pdf_viewer", "font_viewer",
           "json_editor", "hex_editor", "appearance", "date_time_settings", "file_manager", "resource_monitor", "open", "association_settings", "user_manager"}


# The kernel's protected login service admission requires a static desktop-shell.
DYNAMIC_UI_APPS = UI_APPS - {"desktop_shell", "welcome"}
UI_SONAME = "libgultall_ui.so.1"


def build_ui(text_objects):
    common = DESKTOP_PIC + settings_extern() + [
        "--crate-name=gultall_ui",
        "--extern", f"gultall_syscall={BUILD / 'libgultall_syscall.rlib'}",
        "--extern", f"gultall_text={BUILD / 'libgultall_text.rlib'}",
        "payloads/lib/ui.rs",
    ]
    payload_tool(common + ["--crate-type=rlib", "-o", BUILD / "libgultall_ui.rlib"])
    payload_tool(common + ["--crate-type=rlib", "--cfg", "ui_client", "-o", BUILD / "libgultall_ui_client.rlib"])
    archive = BUILD / "libgultall_ui_provider.a"
    payload_tool(common + ["--crate-type=staticlib", "--cfg", "ui_shared", "-o", archive])
    payload_tool(["ld.lld", "-shared", "--no-undefined", "--gc-sections", "--strip-debug",
                  "-z", "relro", "-z", "now", "--version-script=payloads/lib/ui/exports.map",
                  "-soname", UI_SONAME, "-o", BUILD / f"{UI_SONAME}.elf",
                  "--whole-archive", archive, "--no-whole-archive", *text_objects])
    PAYLOAD_INVENTORY[UI_SONAME] = f"/lib/{UI_SONAME}"


def desktop_payload(stem, qualification, objects, link_objects=(), sysroot=None):
    dynamic = sysroot is not None and stem in DYNAMIC_UI_APPS and os.environ.get("GULTALL_STATIC_UI") != "1"
    c_flags = PIC_C_FLAGS if dynamic else C_FLAGS
    rust_flags = DESKTOP_PIC if dynamic else DESKTOP_RUST
    ui_archive = "libgultall_ui_client.rlib" if dynamic else "libgultall_ui.rlib"
    defines = prepare_command(stem, c_flags=c_flags)
    if stem == "editor":
        entry = BUILD / "editor_entry.o"
        payload_tool(c_flags + [f"-D{name}" for name in defines] +
             ["payloads/editor_entry.c", "-o", entry])
        parser = BUILD / "markdown_preview_parser.o"
        payload_tool(c_flags + ["payloads/lib/markdown_preview/parser.c", "-o", parser])
        objects = (*objects, entry, parser,
                   *editor_oniguruma.build(BUILD, payload_tool, c_flags, sysroot / "include"))
    else:
        assert not defines
    source = stem
    if stem in {"surfacedemo", "tray_probe", "task_action_probe", "panel_probe", "stat_v6_probe"}:
        source = f"qualification/{stem}"
    elif stem in CARD_GAMES:
        source = "card_games"
    elif stem in BOARD_GAMES:
        source = "board_games"
    payload_tool(rust_flags + ["--crate-type=staticlib",
          *(["--cfg", stem] if stem in CARD_GAMES else []),
          *(["--cfg", f"{stem}_app"] if stem in BOARD_GAMES else []),
          *(["--extern", f"unicode_segmentation={BUILD / 'libunicode_segmentation.rlib'}"]
            if stem == "editor" else []),
          *(["--extern", f"gultall_text={BUILD / 'libgultall_text.rlib'}"] if objects else []),
          *(["--cfg", "m19a_test"] if stem == "surfacedemo" and objects
            and os.environ.get("GULTALL_M19A_TESTS") == "1" else []),
          *(["--cfg", "m17_test"] if qualification else []),
          *(["--cfg", "desktop_shell_payload"] if stem == "desktop_shell" else []),
          *(["--cfg", "m37a_runas_audit_test"] if stem == "runasd"
            and os.environ.get("GULTALL_M37A_RUNAS_AUDIT_TESTS") == "1" else []),
          *(["--cfg", "m37a_runas_native_test"] if stem == "runasd"
            and os.environ.get("GULTALL_M37A_RUNAS_NATIVE_TESTS") == "1" else []),
          *(["--cfg", "m37a_runas_small_ring_test"] if stem == "runasd"
            and os.environ.get("GULTALL_M37A_RUNAS_SMALL_RING_TESTS") == "1" else []),
          *(["--cfg", "m32a_recovery_test"] if stem in {"compositor", "greeter"}
            and os.environ.get("GULTALL_M32A_RECOVERY_TESTS") == "1" else []),
          *(["--cfg", "m34d_confinement_test"] if stem == "greeter"
            and os.environ.get("GULTALL_M34D_CONFINEMENT_TEST") == "1" else []),
          *(["--cfg", "m38c_stale_decision_test"] if stem == "bitblast"
            and os.environ.get("GULTALL_M38C_STALE_DECISION_TEST") == "1" else []),
          *(["--cfg", "m38c_install_review_test"] if stem == "bitblast"
            and os.environ.get("GULTALL_M38C_INSTALL_REVIEW_TEST") else []),
          *(["--cfg", "m38c_prompt_retry_test"] if stem == "greeter"
            and os.environ.get("GULTALL_M38C_PROMPT_RETRY_TESTS") == "1" else []),
          *(["--cfg", "m38c_lifecycle_test"] if stem in {"compositor", "crashd", "runasd"}
            and os.environ.get("GULTALL_M38C_LIFECYCLE_TESTS") == "1" else []),
          *(["--cfg", "m44b_panel_test"] if stem == "compositor"
            and os.environ.get("GULTALL_M44B_PANEL_TESTS") == "1" else []),
          *(["--cfg", "m38c_crash_replacement_test"] if stem == "crashd"
            and os.environ.get("GULTALL_M38C_CRASH_REPLACEMENT_TEST") == "1" else []),
          *(["--cfg", "m39d_paging_test"] if stem == "crashd"
            and os.environ.get("GULTALL_M39D_PAGING_TESTS") == "1" else []),
          *(settings_extern() if objects or stem in {"crashd", "folder_action", "mountd"} else []),
          *(["--extern", f"gultall_ui={BUILD / ui_archive}"] if stem in UI_APPS else []),
          "--extern", f"gultall_syscall={BUILD / 'libgultall_syscall.rlib'}",
          f"payloads/{source}.rs", "-o", BUILD / f"{stem}.a"])
    if stem == "find_window":
        walker = BUILD / "find_window_walk.o"
        payload_tool(c_flags + ["-DGULTALL_FIND_WINDOW", "payloads/commands/find.c", "-o", walker])
        objects = (*objects, walker)
    if stem in {"open", "folder_action"}:
        link_objects = (*link_objects, BUILD / "command_error_text.o")
    link_payload(stem, rust=True, objects=(*objects, *link_objects),
                 ui_sysroot=sysroot / "lib" if dynamic else None)


def build_command(name, posix_archive, graphics_tests):
    if name == "pointerdemo" and not graphics_tests:
        return
    if name in {"whoami", "id"}:
        defines = ["GULTALL_WHOAMI"] if name == "whoami" else []
        c_payload(name, "commands/identity", defines)
        return
    if name in {"shutdown", "reboot"}:
        c_payload(name, "commands/local_power", ["GULTALL_LOCAL_REBOOT"] if name == "reboot" else [])
        return
    if name in {"automatic-login", "repair-sign-in"}:
        c_payload(name, "commands/sign_in_settings", ["GULTALL_REPAIR_SIGN_IN"] if name == "repair-sign-in" else [])
        return
    if name in {"passwd", "useradd", "userdel", "tag", "administrator"}:
        operation = {"passwd": 1, "useradd": 2, "userdel": 3, "tag": 4, "administrator": 11}[name]
        defines = [f'GULTALL_ACCOUNT_COMMAND="{name}"', f"GULTALL_ACCOUNT_OPERATION={operation}"]
        if name == "administrator" and os.environ.get("GULTALL_M37A_BROKER_TESTS") == "1":
            defines.append("GULTALL_M37A_BROKER_TEST")
        if name == "administrator" and os.environ.get("GULTALL_M37A_ACCOUNT_TESTS") == "1":
            defines.append("GULTALL_M37A_ACCOUNT_TEST")
        c_payload(name, "commands/account_admin", defines)
        return
    if name == "cowsay":
        render = BUILD / "cowsay_render.a"
        payload_tool(DESKTOP_RUST + ["--crate-type=staticlib", "--extern",
                             f"gultall_syscall={BUILD / 'libgultall_syscall.rlib'}",
                             "vendor/rust-cowsay/render.rs", "-o", render])
        c_payload(name, "commands/cowsay", objects=(render,))
        return
    if name == "pager":
        c_payload(name, "commands/pager", objects=(BUILD / "manual_output.o", BUILD / "manual_pager.o"))
        return
    if name in TOYBOX_APPLETS:
        source, defines = TOYBOX_APPLETS[name]
        c_payload(name, "../vendor/toybox/" + source, defines, objects=(posix_archive,))
        return
    defines = ["GULTALL_M16_TESTS"] if graphics_tests and name == "pointerdemo" else []
    if name in ("runas", "remount-root") and os.environ.get("GULTALL_M37A_RUNAS_NATIVE_TESTS") == "1":
        defines.append("GULTALL_M37A_RUNAS_NATIVE_TEST")
    c_payload(name, "commands/" + name, defines)


def build_password_hash():
    archive = ROOT / "vendor/argon2/phc-winner-argon2-20190702.tar.gz"
    digest = "daf972a89577f8772602bf2eb38b6a3dd3d922bf5724d45e7f9589b5e830442c"
    if hashlib.sha256(archive.read_bytes()).hexdigest() != digest:
        raise ValueError("vendored Argon2 checksum mismatch")
    with tarfile.open(archive) as package:
        extract_changed(package, BUILD)
    source = BUILD / "phc-winner-argon2-20190702"
    port = ROOT / "payloads/lib/argon2"
    flags = C_FLAGS + ["-ffunction-sections", "-fdata-sections", "-DARGON2_NO_THREADS",
                       "-I", port, "-I", source / "include"]
    sources = [source / "src" / name for name in ("argon2.c", "core.c", "ref.c", "blake2/blake2b.c")]
    objects = []
    for file in (*sources, port / "password.c"):
        object_file = BUILD / f"password_{file.stem}.o"
        payload_tool(flags + [file, "-o", object_file])
        objects.append(object_file)
    return objects


def settings_extern():
    return ["--extern", f"gultall_settings={BUILD / 'libgultall_settings.rlib'}",
            "-L", f"dependency={BUILD}"]


def build_settings():
    args = DESKTOP_PIC + ["--extern", f"gultall_syscall={BUILD / 'libgultall_syscall.rlib'}",
                           "payloads/lib/settings.rs"]
    payload_tool(args + ["--crate-type=rlib", "--crate-name=gultall_settings",
                 "-o", BUILD / "libgultall_settings.rlib"])
    payload_tool(args + ["--crate-type=staticlib", "--cfg", "settings_c",
                 "-o", BUILD / "settings_c.a"])


def payload_tool(args, *, inputs=()):
    if _payload_build is None:
        # Standalone qualification probes can link against an existing stage.
        call(args)
    else:
        _payload_build.execute(args, inputs=inputs)


def payloads(qualification=False, system=False):
    with build_lock(BUILD):
        prepare_version()
        return build_payloads(qualification, system, build_jobs())


def available_cpus():
    return len(os.sched_getaffinity(0)) if hasattr(os, "sched_getaffinity") else os.cpu_count() or 1


def build_jobs():
    jobs = int(os.environ.get("GULTALL_BUILD_JOBS", min(8, available_cpus())))
    if jobs < 1:
        raise ValueError("GULTALL_BUILD_JOBS must be positive")
    return jobs


def native_jobs():
    if "GULTALL_BUILD_JOBS" in os.environ:
        return build_jobs()
    # Allow 2 GiB per C++ compilation and reserve 4 GiB for linking.
    try:
        memory = next(int(line.split()[1]) * 1024 for line in Path("/proc/meminfo").read_text().splitlines()
                      if line.startswith("MemAvailable:"))
    except (OSError, StopIteration, ValueError):
        return build_jobs()
    cgroup = Path("/sys/fs/cgroup")
    try:
        limit = int((cgroup / "memory.max").read_text())
        memory = min(memory, limit - int((cgroup / "memory.current").read_text()))
    except (OSError, ValueError):
        pass
    return max(1, min(available_cpus(), (memory - (4 << 30)) // (2 << 30)))


def build_payloads(qualification, system, jobs, kernel=None):
    # All build entry points hold build_lock while these shared outputs are in use.
    global _payload_build
    _payload_build = PayloadBuild(ROOT, BUILD, call)
    try:
        return stage_payloads(qualification, system, jobs, kernel)
    finally:
        _payload_build = None


def prepare_about(label):
    """Rasterize bundled launcher artwork once, outside the window event loop."""
    from PIL import Image
    release = kernel_release(label)
    version = "Gultall" + (f" {release}" if release else "")
    lines = [f'const SYSTEM: &str = {json.dumps(version)};',
             f'const BUILD: &str = {json.dumps(label or "")};']
    for path in sorted((ROOT / "config/icons").glob("*.png")):
        with Image.open(path) as image:
            rgba = image.convert("RGBA").resize((32, 32), Image.Resampling.LANCZOS)
            write_changed(BUILD / f"about-{path.stem}.rgba", rgba.tobytes())
    write_changed(BUILD / "about.rs", ("\n".join(lines) + "\n").encode())


def prepare_version():
    # Snapshot once: early handoff, /etc and native fixtures read the same build input.
    version_path = Path(os.environ.get("GULTALL_VERSION_CONFIG", ROOT / "config/version.jsonc"))
    raw = version_path.read_bytes() if version_path.exists() else b""
    write_changed(BUILD / "version.jsonc", raw)
    label = version_label(raw)
    prepare_about(label)
    epoch = int(os.environ.get("SOURCE_DATE_EPOCH", time.time()))
    build_date = datetime.fromtimestamp(epoch, timezone.utc).strftime("%Y.%m.%d")
    release_json = json.dumps(kernel_release(label))
    write_changed(BUILD / "version.rs", ("pub const LABEL: Option<&str> = " +
        ("Some(" + json.dumps(label) + ")" if label is not None else "None") + ";\n" +
        f'pub const BUILD_DATE: &str = "{build_date}";\n' +
        f'pub const KERNEL_RELEASE_JSON: &str = {json.dumps(release_json)};\n').encode())



def stage_payloads(qualification, system, jobs, kernel=None):
    PAYLOAD_INVENTORY.clear()
    payload_tool(["clang", "-c", "-target", "x86_64-none-elf",
                  "payloads/gui_marker.S", "-o", BUILD / "gui_marker.o"])
    payload_tool(C_FLAGS + ["payloads/entry.c", "-o", BUILD / "entry.o"])
    if qualification:
        c_payload("user_progress", "qualification/user_progress")
    for role in ["coordinator", "worker"]:
        c_payload("ipc_" + role, "ipc", [role.upper()])
    if os.environ.get("GULTALL_M48A_TESTS") == "1":
        c_payload("format_probe", "qualification/format_probe")
        PAYLOAD_INVENTORY["format_probe"] = "/bin/format_probe"
    c_payload("filesystem", "filesystem")
    filesystem_rust()
    sysroot = build_mlibc(jobs)
    compiler = hosted_rust.build_std(jobs)
    hosted_rust.compile_program(compiler, sysroot,
                                ROOT / "payloads/qualification/rust_std.rs",
                                BUILD / "rust_std.elf", cached=True)
    PAYLOAD_INVENTORY["rust_std"] = "/tests/rust_std"
    for library in ("ld", "libc"):
        stem = f"m46a_{library}"
        shutil.copyfile(sysroot / "lib" / f"{library}.so", BUILD / f"{stem}.elf")
        PAYLOAD_INVENTORY[stem] = f"/lib/{library}.so"
    if os.environ.get("GULTALL_M46A_TESTS") == "1":
        dynamic_fixtures(sysroot)
    for stem in MLIBC_PROBES:
        mlibc_payload(stem, (f"payloads/qualification/{stem}.c",), sysroot)
    if os.environ.get("GULTALL_M42B_PROFILE") == "1":
        mlibc_payload("perf_m42b", ("payloads/qualification/perf_m42b.c",), sysroot)
    console = BUILD / "hosted_command_console_input.o"
    payload_tool(C_FLAGS + ["-ffunction-sections", "-fdata-sections",
                           "payloads/commands/hosted/console_input.c", "-o", console])
    prepare_awk()
    for stem, sources in HOSTED_TOOLS.items():
        mlibc_payload(stem, sources, sysroot, console=console)
    c_payload("tls_probe", "qualification/tls_probe")
    posix_archive = build_posix()
    posix_tests = os.environ.get("GULTALL_M31F_TESTS") == "1"
    if posix_tests:
        posix_probes(posix_archive)
    build_settings()
    c_payload("keyboard", "keyboard_line", ["SEAT_CONSUMER"])
    payload_tool(PIC_C_FLAGS + ["payloads/commands/runtime.c", "-o", BUILD / "command_runtime.o"])
    if system:
        fat_includes = ["-I", "vendor/fatfs", "-I", "payloads/fat_volume"]
        fat_fixture = os.environ.get("GULTALL_M45A_FS_TESTS") == "1"
        if fat_fixture:
            fat_includes.append("-DGULTALL_M45A_FS_TESTS")
            c_payload("fat_isolation_probe", "qualification/fat_isolation_probe")
        fat_objects = []
        for source in ("vendor/fatfs/ff.c", "vendor/fatfs/ffunicode.c",
                       "payloads/fat_volume/disk.c", "payloads/fat_volume/string.c"):
            output = BUILD / f"fat_volume_{Path(source).stem}.o"
            payload_tool(C_FLAGS + fat_includes + [source, "-o", output])
            fat_objects.append(output)
        payload_tool(C_FLAGS + fat_includes + ["payloads/fat_volume/server.c",
                                               "-o", BUILD / "fat_volume.o"])
        link_payload("fat_volume", objects=(*fat_objects, BUILD / "command_runtime.o"))
    payload_tool(PIC_C_FLAGS + ["payloads/lib/command.c", "-o", BUILD / "command_metadata.o"])
    for module in ["manual", "manual_elf", "manual_plain", "markdown", "manual_output", "manual_pager"]:
        payload_tool(C_FLAGS + [f"payloads/lib/{module}.c", "-o", BUILD / f"{module}.o"])
    graphics_tests = os.environ.get("GULTALL_M16_TESTS") == "1"
    desktop_tests = os.environ.get("GULTALL_M17_TESTS") == "1"
    legacy_desktop = (desktop_tests or os.environ.get("GULTALL_LEGACY_DESKTOP_PROBES") == "1"
                      or os.environ.get("GULTALL_M19A_TESTS") == "1")
    if graphics_tests and desktop_tests:
        raise ValueError("legacy graphics diagnostics and protected desktop tests require separate images")
    # Each shared library or object has a single producer. Wait for these
    # futures before scheduling the applications that consume their results.
    with ThreadPoolExecutor(max_workers=jobs) as pool:
        if not desktop_tests:
            decoder_build = pool.submit(image_decoder_object)
            text_build = pool.submit(build_text)
            encoder_build = pool.submit(launcher_png_objects, encode=True)
        png_build = pool.submit(launcher_png_objects)
        password_build = pool.submit(build_password_hash)
        text_objects = () if desktop_tests else text_build.result()
        password_objects = password_build.result()
        shared = {"compositor": png_build.result()}
        if not desktop_tests:
            encoder, decoder = encoder_build.result(), decoder_build.result()

    if not desktop_tests:
        import pdf_render
        pdf_render.build(sysroot, jobs)
        PAYLOAD_INVENTORY["pdf_render"] = "/usr/libexec/pdf-render"
        build_ui(text_objects)

    programs = [("compositor", text_objects)]
    if legacy_desktop:
        programs.append(("surfacedemo", text_objects))
    if not desktop_tests:
        shared.update(control_panel=shared["compositor"], system_properties=shared["compositor"], desktop_shell=[*encoder, decoder], paint=[*encoder, decoder], stickers=[*encoder, decoder],
                      image_viewer=[*encoder, decoder], clipboard_viewer=[decoder], resource_monitor=[decoder], file_manager=[decoder, *thumbnail_objects()],
                      find_window=[decoder], open=[decoder])
        for name in ("desktop_shell", "terminal", "editor", "find_window", "open", *DESKTOP_APPS, *CARD_GAMES):
            programs.append((name, text_objects))
        if system:
            programs.extend([("greeter", text_objects), ("login_actions", ()), ("runasd", ()),
                             ("mountd", ()),
                             ("crashd", ()), ("welcome", text_objects),
                             ("bitblast", (*text_objects, *password_objects))])
    programs.extend([("fetch", ()), ("folder_action", ())])
    payload_tool(PIC_C_FLAGS + ["payloads/commands/error_text.c", "-o", BUILD / "command_error_text.o"])
    syscall = hosted_rust.syscall_library(compiler)
    for stem in ("lspci", "lsusb"):
        prepare_command(stem)
        elf = BUILD / f"{stem}.elf"
        hosted_rust.compile_program(compiler, sysroot, ROOT / f"payloads/{stem}.rs", elf,
                                    cached=True, syscall=syscall, stack_bytes=65536, strip=True,
                                    objects=(BUILD / f"{stem}_manual.o", BUILD / "command_error_text.o"))
        command_metadata.check_elf(elf)
        PAYLOAD_INVENTORY[stem] = f"/bin/{stem}"
    # Shared inputs are complete. Each task now owns its outputs and sidecars.
    work = [partial(desktop_payload, name, desktop_tests and name in {"compositor", "surfacedemo"},
                    objects, shared.get(name, ()), sysroot) for name, objects in programs]
    work.extend(partial(build_command, name, posix_archive, graphics_tests) for name in COMMANDS)
    with ThreadPoolExecutor(max_workers=jobs) as pool:
        pending = [pool.submit(task) for task in work]
        for future in pending:
            future.result()
    if os.environ.get("GULTALL_M38A_TESTS") == "1":
        c_payload("m38a_probe", "qualification/m38a_probe")
    if os.environ.get("GULTALL_M40B_TRAY_TESTS") == "1":
        desktop_payload("tray_probe", False, ())
    if os.environ.get("GULTALL_M47G_ACTION_TESTS") == "1":
        desktop_payload("task_action_probe", False, ())
    if os.environ.get("GULTALL_M44B_PANEL_TESTS") == "1":
        desktop_payload("panel_probe", False, ())
    if os.environ.get("GULTALL_M44C_STAT_TESTS") == "1":
        desktop_payload("stat_v6_probe", False, ())
    if os.environ.get("GULTALL_M38B_TESTS") == "1":
        c_payload("m38b_probe", "qualification/m38b_probe")
    if os.environ.get("GULTALL_M38C_POWER_PROBE") == "1":
        c_payload("power_request_probe", "qualification/power_request_probe")
    if os.environ.get("GULTALL_M33_PROBE") == "1":
        c_payload("acl_probe", "acl_probe")
    if os.environ.get("GULTALL_M33_TESTS") == "1":
        c_payload("m33_probe", "m33_probe")
    if os.environ.get("GULTALL_M29A_CONTROL_TESTS") == "1":
        c_payload("block_control_probe", "block_control_probe")
    if os.environ.get("GULTALL_M29B_TESTS") == "1":
        c_payload("storage_probe", "storage_probe")
    if os.environ.get("GULTALL_M32A_PASSWORD_TESTS") == "1":
        payload_tool(DESKTOP_RUST + ["--crate-type=staticlib", "--extern",
                             f"gultall_syscall={BUILD / 'libgultall_syscall.rlib'}",
                             "payloads/password_probe.rs", "-o", BUILD / "password_probe.a"])
        link_payload("password_probe", rust=True, objects=password_objects)
    if os.environ.get("GULTALL_M23_TESTS") == "1":
        c_payload("m23_probe", "m23_probe")
        c_payload("m23_child", "m23_probe", ["CHILD"])
    if os.environ.get("GULTALL_M22_TESTS") == "1":
        c_payload("klog_probe", "klog_probe")
    if os.environ.get("GULTALL_M19B_TESTS") == "1":
        c_payload("terminal_probe", "terminal_probe")
    if graphics_tests:
        c_payload("graphics_probe", "graphics_probe")
        payload_tool([
            "rustc", "--edition=2024", "--crate-type=staticlib",
            "--target", "x86_64-unknown-none", "-C", "panic=abort", "-C", "opt-level=2",
            "-C", "relocation-model=static", "-C", "no-redzone=yes",
            "--extern", f"gultall_syscall={BUILD / 'libgultall_syscall.rlib'}",
            "payloads/graphics_probe.rs", "-o", BUILD / "graphics_probe_rust.a",
        ])
        link_payload("graphics_probe_rust", rust=True)
    if os.environ.get("GULTALL_M15E_TESTS") == "1":
        c_payload("console_probe", "console_probe")
        c_payload("input_authority_probe", "input_authority_probe")
        payload_tool(["rustc", "--edition=2024", "--crate-type=staticlib", "--target", "x86_64-unknown-none", "-C", "panic=abort", "-C", "opt-level=2", "-C", "relocation-model=static", "-C", "no-redzone=yes", "--extern", f"gultall_syscall={BUILD / 'libgultall_syscall.rlib'}", "payloads/console_probe.rs", "-o", BUILD / "console_probe_rust.a"])
        link_payload("console_probe_rust", rust=True)
    if os.environ.get("GULTALL_M15B_TESTS") == "1":
        c_payload("command_fixture", "command_fixture")
        c_payload("console_geometry_c", "console_geometry")
        payload_tool(["rustc", "--edition=2024", "--crate-type=staticlib", "--target", "x86_64-unknown-none", "-C", "panic=abort", "-C", "opt-level=2", "-C", "relocation-model=static", "-C", "no-redzone=yes", "--extern", f"gultall_syscall={BUILD / 'libgultall_syscall.rlib'}", "payloads/console_geometry.rs", "-o", BUILD / "console_geometry_rust.a"])
        link_payload("console_geometry_rust", rust=True)
        for module, source in [("command_metadata", "command"), ("manual", "manual"), ("manual_elf", "manual_elf"), ("manual_plain", "manual_plain"), ("markdown", "markdown"), ("manual_output", "manual_output"), ("manual_pager", "manual_pager")]:
            payload_tool(C_FLAGS + ["-DGULTALL_SYSCALL_TEST", f"payloads/lib/{source}.c", "-o", BUILD / f"{module}_allocation.o"])
        for budget in MAN_ALLOCATION_CASES:
            stem = f"man_alloc{budget}"
            payload_tool(C_FLAGS + [f"-DMAN_FAIL_AFTER={budget}", "payloads/man_allocation_fixture.c", "-o", BUILD / f"{stem}_allocation.o"])
            c_payload(stem, "commands/man")
        for fault in range(1,5):
            stem=f"man_output{fault}"
            payload_tool(C_FLAGS + [f"-DMAN_OUTPUT_FAULT={fault}", "payloads/man_output_fixture.c", "-o", BUILD / f"{stem}_allocation.o"])
            c_payload(stem,"commands/man")
        for fault in range(1,5):
            stem=f"man_input{fault}"
            payload_tool(C_FLAGS + [f"-DMAN_INPUT_FAULT={fault}", "payloads/man_input_fixture.c", "-o", BUILD / f"{stem}_allocation.o"])
            c_payload(stem,"commands/man")
        raw = (BUILD / "command_fixture.elf").read_bytes()
        old = b'"version":1'
        assert raw.count(old) == 1
        write_changed(BUILD / "command_fixture_bad.elf", raw.replace(old,b'"version":2'))
        PAYLOAD_INVENTORY['command_fixture_bad'] = '/tests/command_fixture_bad'
    prepare_command("shell")
    payload_tool(DESKTOP_RUST + ["--crate-type=staticlib",
          "--extern", f"gultall_syscall={BUILD / 'libgultall_syscall.rlib'}",
          *settings_extern(), "payloads/shell.rs", "-o", BUILD / "shell.a"])
    link_payload("shell", rust=True, objects=(BUILD / "command_error_text.o",))
    if os.environ.get("GULTALL_M31A_TESTS") == "1":
        c_payload("m31a_output", "m31a_output")
    if os.environ.get("GULTALL_M31C_TESTS") == "1":
        c_payload("job_probe", "job_probe")
    if os.environ.get("GULTALL_M31D_TESTS") == "1":
        c_payload("stream_probe", "stream_probe")
    if os.environ.get("GULTALL_SHELL_TESTS") == "1":
        c_payload("shell_probe", "shell_probe")
        c_payload("shell_environment_probe", "shell_environment_probe")
    if os.environ.get("GULTALL_M14_TESTS") == "1":
        c_payload("clock_probe", "clock_probe")
        c_payload("scroll_probe", "scroll_probe")
    init_test = os.environ.get("GULTALL_INIT_TEST", "")
    login_tests = os.environ.get("GULTALL_M32A_LOGIN_TESTS") == "1"
    if init_test in {"exit", "crash", "last_thread", "oom"}:
        c_payload("init", "service_probe", ["INIT_PROBE_" + init_test.upper()])
    elif init_test in {
        "", "missing_directory", "disappeared", "file_allocation", "job_allocation",
        "race_before", "race_after", "race_construct", "race_publish", "equal_deadlines",
        "unreadable", "unreadable_directory", "seat_held",
    }:
        configs = [f"init_{init_test}"] if init_test else []
        if os.environ.get("GULTALL_M38C_LIFECYCLE_TESTS") == "1":
            configs.append("m38c_lifecycle_test")
        if os.environ.get("GULTALL_M38C_PROTECTED_OOM_TEST") == "1":
            configs.append("m38c_protected_oom_test")
        if os.environ.get("GULTALL_M37A_ACCOUNT_TESTS") == "1":
            configs.append("m37a_account_test")
        if os.environ.get("GULTALL_M37A_RUNAS_SMALL_RING_TESTS") == "1":
            configs.append("m37a_runas_small_ring_test")
        if os.environ.get("GULTALL_M37A_EXECUTABLE_TESTS") == "1":
            configs.append("m37a_executable_test")
        if os.environ.get("GULTALL_M37A_BROKER_TESTS") == "1":
            configs.append("m37a_broker_test")
        if os.environ.get("GULTALL_M37A_PROVISION_CUTS") == "1":
            configs.append("m37a_provision_cuts")
        if login_tests:
            configs.append("m32a_login_test")
            c_payload("login_probe", "login_probe")
        if os.environ.get("GULTALL_M32A_POWER_TESTS") == "1":
            configs.append("m32a_power_test")
        if os.environ.get("GULTALL_M32A_RECOVERY_TESTS") == "1":
            configs.append("m32a_recovery_test")
        if init_test in {"file_allocation", "job_allocation"}:
            configs.append("init_storage_test")
        if os.environ.get("GULTALL_SERVICE_TESTS") == "1":
            configs.append("init_observe_wait")
        if graphics_tests:
            configs.append("m16_test")
        if desktop_tests:
            configs.append("m17_test")
            if os.environ.get("GULTALL_M17_INIT_FAULT", "0") not in {"0", "1", "2"}:
                raise ValueError("unknown M17 init fault")
        payload_tool(DESKTOP_RUST + ["--crate-type=staticlib",
              *[arg for config in configs for arg in ("--cfg", config)],
              "--extern", f"gultall_syscall={BUILD / 'libgultall_syscall.rlib'}",
              *settings_extern(), "payloads/init.rs", "-o", BUILD / "init.a"])
        link_payload("init", rust=True, objects=password_objects)
    else:
        raise ValueError("unknown GULTALL_INIT_TEST fixture")
    if os.environ.get("GULTALL_SERVICE_TESTS") == "1":
        c_payload("startup_probe", "startup_probe")
        c_payload("seat_service", "seat_service")
        common = ["rustc", "--edition=2024", "--target", "x86_64-unknown-none", "-C", "panic=abort", "-C", "opt-level=2", "-C", "relocation-model=static", "-C", "no-redzone=yes"]
        payload_tool(common + ["--crate-type=staticlib", "--extern", f"gultall_syscall={BUILD / 'libgultall_syscall.rlib'}", "payloads/startup.rs", "-o", BUILD / "startup_rust.a"])
        link_payload("startup_rust", rust=True)
        c_payload("service_probe", "service_probe", ["SERVICE_RACE_TEST"] if init_test.startswith("race_") else [])
    if os.environ.get("GULTALL_M38C_SERVICE_TESTS") == "1":
        c_payload("service_probe", "service_probe")
    if qualification:
        c_payload("elf_probe", "elf_probe")
        c_payload("elf_probe_nx", "elf_probe", ["ELF_DATA_NX"])
        c_payload("elf_probe_ro", "elf_probe", ["ELF_TEXT_WRITE"])
        c_payload("loader_control", "loader_control")
        c_payload("process_probe", "process_probe")
        c_payload("environment_probe", "environment_probe")
        c_payload("seat_probe", "seat_probe")
        c_payload("keyboard_line_test", "keyboard_line", ["LINE_TEST"])
        language_payloads()
        demand_payloads()
        for name in ["semaphore", "sem_cancel", "ipc_tests", "ipc_probe", "sync_probe", "attach_probe", "heap_probe", "vfs_probe", "fs_errors", "fs_failures", "fs_races", "fs_cancel", "device_probe", "keyboard_probe"]:
            c_payload(name, name)
        for name in ["counter", "cancel", "shared", "close", "grant"]:
            stem = f"m6_{name}"
            c_payload(stem, "threads", [stem.upper()])
        for name in ["driver", "busy", "peer", "survivor", "pointers", "bad_rsp", "privileged", "kernel_read", "kernel_write", "text_write", "private_read", "private_write", "stack_exec", "migrate", "zero_state", "victim", "parallel0", "parallel1", "exit", "vm_worker", "vm_siblings", "vm_surface", "vm_retire", "vm_churn", "vm_reuse", "vm_exhaust_exit", "vm_unmapped", "vm_unmapped_local", "vm_reserved", "vm_ro", "vm_nx", "vm_rx", "vm_protect_write", "vm_protect_exec"]:
            c_payload(name, "vm" if name.startswith("vm_") else "tests", [name.upper()])

        c_payload("vm_image_admission", "qualification/m46a_image_admission")
        c_payload("vm_image_fill", "qualification/m46a_image_fill")
        image_fixture = BUILD / "vm_image_source.elf"
        fixture_object = BUILD / "vm_image_source.o"
        payload_tool([flag for flag in C_FLAGS if flag != "-fno-pic"] + [
            "-fPIC", "payloads/qualification/m46a_native_dso.c", "-o", fixture_object])
        payload_tool(["ld.lld", "-shared", "-z", "relro", "-z", "now", "-soname",
                      "vm_image_source.so", "-o", image_fixture, fixture_object])
        PAYLOAD_INVENTORY[image_fixture.stem] = "/tests/vm_image_source.so"

    system_files = {"/etc/version.jsonc": BUILD / "version.jsonc"}
    if UI_SONAME in PAYLOAD_INVENTORY:
        system_files["/usr/include/gultall/ui.h"] = ROOT / "payloads/lib/ui.h"
        for name in ("form.c", "lanterns.c", "controls.c", "README.txt"):
            system_files[f"/usr/share/examples/{name}"] = ROOT / "payloads/examples" / name
    if system:
        for header in ("gultall.h", "gultall_format.h"):
            system_files[f"/usr/include/gultall/{header}"] = ROOT / "payloads/lib" / header
        system_files["/etc/mountd.jsonc"] = ROOT / "config/mountd.jsonc"
        if os.environ.get("GULTALL_M44C_IO_TRACE") == "1" and os.environ.get("GULTALL_M44C_ATTRIBUTION") == "1":
            system_files["/etc/trace"] = ROOT / "tools/m45a-snapshot.sh"
    system_files["/usr/share/licenses/toybox/LICENSE"] = ROOT / "vendor/toybox/LICENSE"
    system_files["/usr/share/licenses/openbsd/NOTICE"] = ROOT / "vendor/openbsd/NOTICE"
    system_files["/usr/share/fortune/fortunes"] = ROOT / "config/fortunes.txt"
    if "stickers" in PAYLOAD_INVENTORY:
        for asset in sorted((ROOT / "config/stickers").glob("*/*.png")):
            system_files[f"/usr/share/stickers/{asset.parent.name}/{asset.name}"] = asset
    if system or "sunday_drive" in PAYLOAD_INVENTORY:
        kit = ROOT / "vendor/kenney-car-kit"
        system_files["/usr/share/licenses/kenney-car-kit/License.txt"] = kit / "License.txt"
        system_files["/usr/share/car-kit/License.txt"] = kit / "License.txt"
        for name in ("README.md", "vehicles.rgba", "boat.rgba", "roadblock.rgba"):
            system_files[f"/usr/share/car-kit/{name}"] = ROOT / "config/car-kit" / name
        # Ship one complete model format, preserving the material and texture paths.
        models = kit / "Models/OBJ format"
        for asset in sorted(models.rglob("*")):
            if asset.is_file():
                system_files[f"/usr/share/car-kit/models/{asset.relative_to(models)}"] = asset
    if "welcome" in PAYLOAD_INVENTORY:
        system_files["/usr/share/welcome/tips.txt"] = ROOT / "config/welcome-tips.txt"
    system_files["/usr/share/licenses/argon2/LICENSE"] = ROOT / "vendor/argon2/LICENSE"
    system_files["/usr/share/licenses/lodepng/LICENSE"] = ROOT / "vendor/lodepng/LICENSE"
    if "pdf_viewer" in PAYLOAD_INVENTORY:
        system_files["/usr/share/documents/Guide.pdf"] = ROOT / "config/pdf-guide.pdf"
        system_files["/usr/share/licenses/pdf-render/NOTICES"] = BUILD / "pdf-licenses.txt"
    if "image_viewer" in PAYLOAD_INVENTORY:
        wallpapers = {
            "granite-lake.jpg": "config/wallpapers/granite-lake.jpg",
            "painted-desert.jpg": "config/wallpapers/painted-desert.jpg",
            "mountain-lake-sunset.png": "gui_mockups/Cinematic Sunset Over a Mountain Lake.png",
            "README.md": "config/wallpapers/README.md",
            "LICENSE": "LICENSE",
        }
        for name, source in wallpapers.items():
            path = f"/usr/share/wallpapers/{name}"
            system_files[path] = ROOT / source
        for name in ("LICENSE-APACHE", "LICENSE-MIT"):
            path = f"/usr/share/licenses/wuffs/{name}"
            source = f"vendor/wuffs/{name}"
            system_files[path] = ROOT / source
    if "editor" in PAYLOAD_INVENTORY:
        grammars = ROOT / "vendor/textmate-grammars"
        for name in ("C", "JSON", "Lua", "Python", "JavaScript"):
            source = ROOT / "config/editor/grammars" if name in ("Python", "JavaScript") else grammars
            system_files[f"/usr/share/editor/grammars/{name}.tmLanguage.json"] = source / f"{name}.tmLanguage.json"
        for name in ("LICENSE-C", "LICENSE-JSON", "LICENSE-LUA", "LICENSE-VSCODE"):
            system_files[f"/usr/share/licenses/editor-grammars/{name}"] = grammars / name
        system_files["/usr/share/licenses/oniguruma/LICENSE"] = ROOT / "vendor/oniguruma/LICENSE"
    if "font_viewer" in PAYLOAD_INVENTORY:
        path = "/usr/share/licenses/unicode-blocks/LICENSE"
        source = "vendor/unicode-blocks/LICENSE"
        system_files[path] = ROOT / source
    if "system_properties" in PAYLOAD_INVENTORY or "lspci" in PAYLOAD_INVENTORY:
        pci_names.generate(BUILD)
        system_files["/usr/share/hwdata/pci.bin"] = BUILD / "pci.bin"
        system_files["/usr/share/licenses/pci-ids/LICENSE"] = ROOT / "vendor/pci-ids/LICENSE"
    cow_vendor = Path("vendor/rust-cowsay")
    cow_assets = {"/usr/share/licenses/rust-cowsay/LICENSE": cow_vendor / "LICENSE"}
    cow_assets.update({f"/usr/share/cowsay/cows/{name}": cow_vendor / "cows" / name
                       for name in ("default.cow", "otter.cow", "pine.cow")})
    for path, source in cow_assets.items():
        system_files[path] = ROOT / source
    system_files["/usr/share/cal/events.jsonc"] = ROOT / "config/cal-events.jsonc"
    system_files.update(timezone_data.stage(BUILD))
    card_assets = ROOT / "vendor/playing-cards"
    for name in ("french.deck", "neapolitan.deck", "README.md", "LICENSE-french.txt"):
        system_files[f"/usr/share/cards/{name}"] = card_assets / name
    if os.environ.get("GULTALL_M19A_TESTS") == "1":
        write_changed(BUILD / "m19a-malformed.ttf", b"\x00\x01\x00\x00\xff\xff" + bytes(6))
        system_files["/tests/m19a-malformed.ttf"] = BUILD / "m19a-malformed.ttf"
    for name, source in FONT_ASSETS.items():
        system_files[f"/usr/fonts/{name}"] = ROOT / source
    for dependency in ("sbase", "onetrueawk", "zlib", "tjpgd"):
        system_files[f"/usr/share/licenses/{dependency}/LICENSE"] = ROOT / "vendor" / dependency / "LICENSE"
    system_files["/usr/share/licenses/sbase/NOTICE"] = ROOT / "vendor/sbase/NOTICE"
    if "rust_std" in PAYLOAD_INVENTORY:
        system_files["/usr/share/licenses/rust/COPYRIGHT-library.html"] = (
            compiler.parents[1] / "share/doc/rust/COPYRIGHT-library.html")
    if "mlibc_probe" in PAYLOAD_INVENTORY:
        vendor = ROOT / "vendor/mlibc"
        system_files["/usr/share/licenses/mlibc/LICENSE"] = vendor / "LICENSE"
        system_files["/usr/share/licenses/mlibc/compiler-rt.LICENSE"] = (
            vendor / "sysdeps/gultall/compiler-rt/LICENSE.TXT")
        for dependency in ("frigg", "libsmarter"):
            system_files[f"/usr/share/licenses/mlibc/{dependency}.LICENSE"] = (
                vendor / "subprojects" / dependency / "LICENSE")
        for dependency in ("freestnd-c-hdrs", "freestnd-cxx-hdrs"):
            for notice in ("COPYING", "COPYING3", "COPYING.RUNTIME"):
                system_files[f"/usr/share/licenses/mlibc/{dependency}/{notice}"] = (
                    vendor / "subprojects" / dependency / notice)
    if "editor" in PAYLOAD_INVENTORY:
        vendor = ROOT / "vendor/noto-emoji"
        system_files["/usr/share/emoji/atlas.rgba"] = vendor / "atlas.rgba"
        for name in ("ARTWORK-LICENSE", "FLAGS-LICENSE", "UNICODE-LICENSE", "README.md"):
            system_files[f"/usr/share/licenses/noto-emoji/{name}"] = vendor / name
        for name in ("COPYRIGHT", "LICENSE-APACHE", "LICENSE-MIT"):
            system_files[f"/usr/share/licenses/unicode-segmentation/{name}"] = (
                ROOT / "vendor/unicode-segmentation" / name)
    if os.environ.get("GULTALL_M19A_TESTS") == "1":
        system_files["/usr/fonts/Invalid.ttf"] = BUILD / "m19a-malformed.ttf"
    for name in ("fonts", "compositor", "desktop", "shell", "editor", "terminal", "clipboard", "ls", "file-associations"):
        setting = name.upper().replace("-", "_")
        source = Path(os.environ.get(f"GULTALL_{setting}_CONFIG", ROOT / f"config/{name}.jsonc"))
        write_changed(BUILD / f"{name}.jsonc", source.read_bytes())
        system_files[f"/etc/{name}.jsonc"] = BUILD / f"{name}.jsonc"
    launcher_assets = [
        *[(f"/usr/launcher/{file.name}", file) for file in sorted(Path("config/launcher").glob("*.jsonc"))],
        ("/usr/images/launcher/screenshot.png", Path("config/icons/screenshot.png")),
        *[(f"/usr/icons/{name}.png", Path(f"config/icons/{name}.png"))
          for name in ("folder", "text-file", "program", "sand-sparks", "sunday-drive")],
        *[(f"/usr/icons/{file.name}", file) for file in sorted(Path("config/icons/files").glob("*.png"))],
    ]
    if legacy_desktop:
        fixtures = LEGACY_DESKTOP_FIXTURES.relative_to(ROOT)
        launcher_assets.extend((f"/usr/launcher/{file.name}", file)
                               for file in sorted((fixtures / "launcher").glob("*.jsonc")))
        launcher_assets.extend((f"/usr/images/launcher/{name}.png", fixtures / "icons" / f"{name}.png")
                               for name in ("font-demo", "teal-demo", "amber-demo"))
    for path, source in launcher_assets:
        system_files[path] = ROOT / source
    if "perf_m42b" in PAYLOAD_INVENTORY:
        for size, count in ((4096, 64), (65536, 16)):
            # Separate extents make the first read of each workload independent.
            data = bytes(((i * 29) ^ (i >> 9) ^ (i >> 15) ^ 42) & 255
                         for i in range(size * count))
            for order in range(2):
                name = f"perf-{size}-{order}"
                source = BUILD / name
                write_changed(source, data)
                system_files[f"/tests/{name}"] = source
    for stem, path in sorted(PAYLOAD_INVENTORY.items()):
        if path in INSTALLER_FILES or stem in SESSION_PAYLOADS:
            system_files[path] = BUILD / f"{stem}.elf"
            continue
        if (not system or stem in SYSTEM_PAYLOADS or stem in MLIBC_PROBES
                or stem == UI_SONAME or stem.startswith(("m46a_", "libm46a_")) or stem in {
            "surfacedemo", "m38a_probe", "m38b_probe", "power_request_probe", "tray_probe",
            "task_action_probe", "panel_probe", "stat_v6_probe", "block_control_probe", "storage_probe", "perf_m42b",
            "fat_isolation_probe", "format_probe",
            "password_probe", "login_probe", "m31a_output", "job_probe", "stream_probe",
            "posix_probe", "posix_probe_rust", "tls_probe", "m23_probe", "acl_probe", "m33_probe",
            "clock_probe", "scroll_probe", "service_probe", "terminal_probe", "rust_std",
        }):
            system_files[path] = BUILD / f"{stem}.elf"
    if "/bin/disk" in system_files and "/bin/shell" in system_files:
        for name in ("mount", "unmount"):
            system_files[f"/bin/{name}"] = ROOT / "payloads/commands" / name
            PAYLOAD_INVENTORY[name] = f"/bin/{name}"
    if "m46a_loader_errors" in PAYLOAD_INVENTORY:
        # Omitted from PAYLOAD_INVENTORY so populate_system_acls assigns 0644 (no execute right).
        system_files["/tests/m46a_origin/denied/libm46a_native.so"] = BUILD / "libm46a_native.elf"
    config = Path(os.environ.get("GULTALL_INIT_CONFIG", ROOT / "config/init"))
    for file in sorted(config.iterdir()):
        if file.is_file() and (not system or "GULTALL_INIT_CONFIG" in os.environ
                               or file.name in {"desktop.jsonc", "shell.jsonc", "crashd.jsonc",
                                                "runasd.jsonc", "greeter.jsonc", "desktop-shell.jsonc",
                                                "login-actions.jsonc", "maintenance-shell.jsonc",
                                                "mountd.jsonc"}):
            if not re.fullmatch(r"[A-Za-z0-9_.-]+", file.name):
                raise ValueError("unsupported packaged config filename")
            system_files[f"/etc/init/services/{file.name}"] = file
    for file in sorted((config / "targets").glob("*.jsonc")):
        if not re.fullmatch(r"[A-Za-z0-9_.-]+", file.name):
            raise ValueError("unsupported packaged target filename")
        system_files[f"/etc/init/targets/{file.name}"] = file
    if os.environ.get("GULTALL_M29B_TESTS") == "1":
        service = BUILD / "qualification-storage-fixture.jsonc"
        write_changed(service, (json.dumps({
            "version": 2,
            "path": "/tests/storage_probe",
            "args": ["storage_probe"],
            "wait": "once",
            "grants": [{"name": "qualification-storage-fixture"}],
        }) + "\n").encode())
        system_files["/etc/init/services/qualification-storage-fixture.jsonc"] = service
    if system:
        import developer_image
        import crash_report
        # The long native build can use the kernel's workers once Cargo exits.
        if kernel is not None:
            kernel.result()
        stage = developer_image.build_tools(sysroot, native_jobs())
        add_developer_tools(stage, system_files, PAYLOAD_INVENTORY, crash_report.build(sysroot, native_jobs()))
        PAYLOAD_INVENTORY["crash_notice"] = "/etc/login.d/crash-notice"
        system_files["/etc/login.d/crash-notice"] = ROOT / "config/crash-notice"
        if UI_SONAME in PAYLOAD_INVENTORY:
            with tempfile.TemporaryDirectory(dir=BUILD) as scratch:
                temp = Path(scratch)
                cc, _ = developer_image.cross_compilers(temp, sysroot, stage)
                (temp / "gultall").mkdir()
                shutil.copyfile(ROOT / "payloads/lib/ui.h", temp / "gultall/ui.h")
                for name, source in (("greeting", "form"), ("lanterns", "lanterns"), ("controls", "controls")):
                    binary = BUILD / f"example-{name}.elf"
                    call([cc, "-g", "-O0", "-I", temp, ROOT / f"payloads/examples/{source}.c",
                          BUILD / f"{UI_SONAME}.elf", "-o", binary])
                    PAYLOAD_INVENTORY[binary.stem] = f"/bin/{name}"
                    system_files[f"/bin/{name}"] = binary
    (BUILD / "payload_inventory.json").write_text(json.dumps(PAYLOAD_INVENTORY, sort_keys=True, indent=2) + "\n")
    return system_files


def filesystem_rust():
    common = ["rustc", "--edition=2024", "--target", "x86_64-unknown-none", "-C", "panic=abort", "-C", "opt-level=2", "-C", "relocation-model=static", "-C", "no-redzone=yes"]
    payload_tool(DESKTOP_PIC + ["--crate-name", "gultall_syscall", "--crate-type=rlib", "payloads/lib/gultall.rs", "-o", BUILD / "libgultall_syscall.rlib"])
    payload_tool(common + ["--crate-type=staticlib", "--extern", f"gultall_syscall={BUILD / 'libgultall_syscall.rlib'}", "payloads/filesystem.rs", "-o", BUILD / "filesystem_rust.a"])
    link_payload("filesystem_rust", rust=True)

def language_payloads():
    c_payload("example_c", "example")
    common = ["rustc", "--edition=2024", "--target", "x86_64-unknown-none", "-C", "panic=abort", "-C", "opt-level=2", "-C", "relocation-model=static", "-C", "no-redzone=yes"]
    measured = BUILD / "libgultall_syscall_environment_metrics.rlib"
    payload_tool(common + ["--cfg", "gultall_environment_metrics", "--crate-name", "gultall_syscall",
                   "--crate-type=rlib", "payloads/lib/gultall.rs", "-o", measured])
    for source, stem in [("environment", "environment_rust"), ("seat", "seat_rust"), ("process", "process_rust"), ("example", "example_rust"), ("binding", "binding_rust"), ("sync_binding", "sync_binding_rust"), ("attach_binding", "attach_binding_rust"), ("device", "device_rust"), ("keyboard", "keyboard_rust")]:
        library = measured if source == "environment" else BUILD / "libgultall_syscall.rlib"
        payload_tool(common + ["--crate-type=staticlib", "--extern", f"gultall_syscall={library}", f"payloads/{source}.rs", "-o", BUILD / f"{stem}.a"])
        link_payload(stem, rust=True)


DEMAND_PAYLOADS = ["worker", "retire", "copy", "copy_oom", "ro_write", "ro_present", "nx",
                   "nx_present", "rx", "released", "boundary", "oom", "survivor"]


def demand_payloads():
    for name in DEMAND_PAYLOADS:
        stem = f"demand_{name}"
        c_payload(stem, "demand", [stem.upper()])

def host_share_tag():
    tag = os.environ.get("GULTALL_HOST_SHARE_TAG", "gultall-host")
    if tag and re.fullmatch(r"[A-Za-z0-9_.-]{1,36}", tag) is None:
        raise ValueError("GULTALL_HOST_SHARE_TAG must be empty or 1–36 letters, digits, dots, dashes or underscores")
    return tag


def set_limine_timeout(config, seconds):
    updated, count = re.subn(r"^timeout:[ \t]*[0-9]+[ \t]*$", f"timeout: {seconds}", config, flags=re.M)
    if count != 1:
        raise ValueError("expected one numeric Limine timeout")
    return updated


def boot_config(diagnostics=False, firmware_desktop=False, trackpad_diagnostics=False, volumes=None, *, fixture=False):
    # USB boots keep the loader visible so pre-kernel failures can be reported.
    menu = "timeout: 1\nverbose: yes\ninterface_branding: Gultall hardware boot\n" if diagnostics else "timeout: 0\n"

    disks = [(profile, os.environ[f'GULTALL_{profile.upper()}_DISK'])
             for profile in ('m23', 'm24') if f'GULTALL_{profile.upper()}_DISK' in os.environ]
    if volumes and not fixture:
        disks.append(("system", "auto"))
        menu = "timeout: 1\n"
    if len(disks) > 1:
        raise ValueError("select one disk profile")
    for profile, disk in disks:
        if profile == "system" and disk == "auto":
            continue
        if re.fullmatch(r"[0-9a-fA-F]{2}:[01][0-9a-fA-F]\.[0-7]", disk) is None:
            raise ValueError(f"GULTALL_{profile.upper()}_DISK must be a PCI bus:slot.function such as 00:05.0")

    case = os.environ.get("GULTALL_M23_CASE", "0") if os.environ.get("GULTALL_M23_TESTS") == "1" else "0"
    if re.fullmatch(r"[0-9]+", case) is None:
        raise ValueError("GULTALL_M23_CASE must be a nonnegative integer")

    host_share = host_share_tag() if volumes else None

    def entry(title, option=None):
        config = f"\n/{title}\n    protocol: limine\n    path: boot():/gultall\n    paging_mode: 4level\n    resolution: 1920x1080x32\n"
        disk_option = f"{disks[0][0]}-disk={disks[0][1]}" if disks else None
        volume_options = []
        if volumes:
            disk, root, data, data_disk = volumes
            volume_options = [f"system-gpt-id={disk}", f"system-partuuid={root}"]
            if fixture:
                volume_options.append(f"fixture-root=00:{FIXTURE_PORT}")
            else:
                volume_options += [f"data-disk={data_disk}", f"data-partuuid={data}"]
        options = [word for word in (option, disk_option, *volume_options,
                                     f"host-share={host_share}" if host_share else None,
                                     f"m23-test={case}" if case != "0" else None) if word]
        return config + (f"    cmdline: {' '.join(options)}\n" if options else "")

    desktop = entry("Gultall", "firmware-desktop")
    trackpad = entry("Gultall trackpad diagnostics", "trackpad-diagnostics")
    if trackpad_diagnostics:
        return menu + trackpad + desktop
    if firmware_desktop:
        return menu + desktop + (trackpad if diagnostics else "")
    return menu + entry("Gultall")


def build(qualification=False, diagnostics=False, device_only=False, keyboard_only=False, line_only=False,
          process_only=False, ipc_only=False, seat_only=False, vm_only=False, firmware_desktop=False, trackpad_diagnostics=False,
          system=False, system_output=None, split_data=None):
    with build_lock(BUILD):
        return build_image(qualification, diagnostics, device_only, keyboard_only, line_only,
                           process_only, ipc_only, seat_only, vm_only, firmware_desktop,
                           trackpad_diagnostics, system, system_output, split_data)


def build_image(qualification, diagnostics, device_only, keyboard_only, line_only,
                process_only, ipc_only, seat_only, vm_only, firmware_desktop, trackpad_diagnostics,
                system, system_output, split_data):
    prepare_version()
    args = ["cargo", "build", "--release", "--target", "x86_64-unknown-none", "-p", "gultall-kernel"]
    if not qualification and os.environ.get("GULTALL_SERVICE_TESTS") == "1":
        args += ["--features", "init-tests"]
    if os.environ.get("GULTALL_M23_TESTS") == "1":
        args += ["--features", "m23-tests"]
    if os.environ.get("GULTALL_M29B_TESTS") == "1":
        args += ["--features", "m38c-storage-fixture"]
    if os.environ.get("GULTALL_M38C_INSTALL_REVIEW_TEST") == "close-race":
        args += ["--features", "m38c-install-close-test"]
    if os.environ.get("GULTALL_M39D_PAGING_TESTS") == "1":
        args += ["--features", "m39d-paging-tests"]
    if os.environ.get("GULTALL_M39E_MAPPING_TESTS") == "1":
        args += ["--features", "m39e-mapping-tests"]
    if os.environ.get("GULTALL_M33_TESTS") == "1":
        args += ["--features", "m33-tests"]
    if os.environ.get("GULTALL_M38A_REPORT_TESTS") == "1":
        args += ["--features", "m38a-report-tests"]
    if any(os.environ.get(flag) == "1"
           for flag in ("GULTALL_M37A_BROKER_TESTS", "GULTALL_M37A_RUNAS_NATIVE_TESTS")):
        args += ["--features", "m37a-broker-tests"]
    if os.environ.get("GULTALL_M32A_POWER_TESTS") == "1":
        args += ["--features", "m32a-power-tests"]
    if os.environ.get("GULTALL_M32A_KEYBOARD_TESTS") == "1":
        args += ["--features", "m32a-keyboard-tests"]
    if os.environ.get("GULTALL_M22_TESTS") == "1":
        args += ["--features", "block-tests"]
    if any(os.environ.get(flag) == "1"
           for flag in ("GULTALL_M15E_TESTS", "GULTALL_M38C_PROTECTED_OOM_TEST")):
        args += ["--features", "console-tests"]
    if os.environ.get("GULTALL_M16_TESTS") == "1":
        args += ["--features", "legacy-graphics-diagnostics"]
    if (os.environ.get("GULTALL_M17_TESTS") == "1"
            or os.environ.get("GULTALL_M36I_FAULT") == "interrupt"
            or os.environ.get("GULTALL_M36J_RENDER_PIN") == "1"
            or os.environ.get("GULTALL_M36J_SESSION_PIN") == "1"
            or os.environ.get("GULTALL_M36J_REVOKE_PROBE") == "1"):
        args += ["--features", "graphics-tests"]
    if os.environ.get("GULTALL_LED_TESTS") == "1":
        args += ["--features", "input-led-tests"]
    if os.environ.get("GULTALL_TRACKPOINT_TESTS") == "1":
        args += ["--features", "trackpoint-tests"]
    if os.environ.get("GULTALL_M42B_KERNEL_BENCH") == "1":
        args += ["--features", "m42b-kernel-bench"]
    elif os.environ.get("GULTALL_M42B_PROFILE") == "1":
        args += ["--features", "m42b-profile"]
    if os.environ.get("GULTALL_M46C_VM_PROFILE") == "1":
        args += ["--features", "m46c-vm-profile"]
    if os.environ.get("GULTALL_M46C_TESTS") == "1":
        args += ["--features", "m46c-image-tests"]
    if os.environ.get("GULTALL_TRACKPAD_HANDOFF_TRACE") == "1":
        args += ["--features", "trackpad-handoff-trace"]
    if os.environ.get("GULTALL_M27_HANDOFF_PROBE") == "1":
        args += ["--features", "m27-handoff-probe"]
    if os.environ.get("GULTALL_M27_VTD_TESTS") == "1":
        args += ["--features", "m27-vtd-tests"]
    if os.environ.get("GULTALL_M27_S5_TESTS") == "1":
        args += ["--features", "m27-s5-tests"]
    if os.environ.get("GULTALL_M44B_PANEL_TESTS") == "1":
        args += ["--features", "m44b-panel-tests"]
    if os.environ.get("GULTALL_M44C_ATTRIBUTION") == "1":
        args += ["--features", "m44c-attribution"]
    if os.environ.get("GULTALL_M44C_IO_TRACE") == "1":
        args += ["--features", "m44c-io-trace"]
    if os.environ.get("GULTALL_M45C_INTERRUPT_TESTS") == "1":
        args += ["--features", "m45c-interrupt-tests"]
    if not qualification and os.environ.get("GULTALL_M45F_NVME_TESTS") == "1":
        args += ["--features", "m45f-nvme-tests"]
    if not system:
        args += ["--features", "disk-fixtures"]
    if qualification:
        args += ["--features", "vm-tests-only" if vm_only else "seat-tests-only" if seat_only else "ipc-tests-only" if ipc_only else "process-tests-only" if process_only else "line-tests-only" if line_only else "keyboard-tests-only" if keyboard_only else "device-tests-only" if device_only else "qualification"]
    jobs = build_jobs()
    kernel_jobs = max(1, jobs // 2)
    acpi_jobs = max(1, kernel_jobs // 2)
    # The ACPICA script already occupies one Cargo job. Reserve its extra
    # workers separately so independent Rust code generation can also run.
    cargo_jobs = kernel_jobs - acpi_jobs + 1
    kernel_env = {**os.environ, "GULTALL_ACPI_JOBS": str(acpi_jobs)}
    kernel = partial(call, [*args, "--jobs", str(cargo_jobs)], env=kernel_env)
    if jobs == 1:
        system_files = build_payloads(qualification, system, 1)
        kernel()
    else:
        with ThreadPoolExecutor(max_workers=1) as pool:
            compiling = pool.submit(kernel)
            system_files = build_payloads(qualification, system, jobs - kernel_jobs, compiling)
            compiling.result()
    image = BUILD / "gultall-system-esp.img"
    config = BUILD / "boot-entries.txt"
    volumes = (uuid4(), uuid4(), uuid4(), "00:08.0" if split_data else "same")
    config.write_text(boot_config(diagnostics, firmware_desktop, trackpad_diagnostics, volumes,
                                  fixture=not system))
    # Keep full debug information on the host. The loader stages the ELF
    # before copying its loadable segments into their owned backing.
    boot_kernel = BUILD / "gultall.boot.elf"
    call(["llvm-objcopy", "--strip-debug", "target/x86_64-unknown-none/release/gultall", boot_kernel])
    build_esp(image, config, boot_kernel, 64)
    if system:
        return build_system_image(image, system_files, system_output or SYSTEM_IMAGE,
                                  volumes, split_data, boot_kernel=boot_kernel,
                                  executables=frozenset(PAYLOAD_INVENTORY.values()))
    return build_fixture_image(image, system_files, BUILD / FIXTURE_IMAGE, volumes,
                               frozenset(PAYLOAD_INVENTORY.values()))


def build_esp(image, config, kernel, mib):
    with image.open("wb") as stream:
        stream.truncate(mib << 20)
    call(["mformat", "-i", image, "-F", "::"])
    call(["mmd", "-i", image, "::/EFI", "::/EFI/BOOT"])
    call(["cargo", "build", "--release", "--target", "x86_64-unknown-uefi", "-p", "gultall-loader"])
    loader = "target/x86_64-unknown-uefi/release/gultall-loader.efi"
    call(["mcopy", "-i", image, loader, "::/EFI/BOOT/BOOTX64.EFI"])
    call(["mcopy", "-i", image, "vendor/acpica/LICENSE.BSD-3-Clause", "::/ACPICA.TXT"])
    if config.suffix == ".jsonc":
        call(["mcopy", "-i", image, config, boot_configuration.FILE])
    else:
        boot_configuration.store(image, boot_configuration.from_text(config.read_text(), diagnostics=True))
    call(["mcopy", "-i", image, kernel, "::/gultall"])


def acl_value(directory, mode, owner=bytes(16)):
    """Encode a system image ACL with the native M33 built-in defaults."""
    def rights(bits):
        return ((bits & 4) >> 2) | (bits & 2) | ((bits & 1) << 2)

    owner_rights = rights(mode >> 6) | 8
    world = rights(mode)
    world_rights = world | (8 if world else 0)
    access = bytes((owner_rights, world_rights, 0, 0))
    defaults = bytes((11, 9, 0, 0, 15, 9, 0, 0)) if directory else b""
    return bytes((1, int(directory), 0, 0)) + owner + access + defaults


def populate_system_acls(tree, output):
    work = tree.parent
    commands = []
    templates = {}
    for path in (tree, *sorted(tree.rglob("*"))):
        mode = path.lstat().st_mode
        directory = stat.S_ISDIR(mode)
        perms = 0o755 if stat.S_ISLNK(mode) else stat.S_IMODE(mode)
        guest_path = "/" + path.relative_to(tree).as_posix() if path != tree else "/"
        if any(ord(ch) in (10, 34, 92) for ch in guest_path):
            raise ValueError(f"unsupported ACL image path {guest_path!r}")
        key = (directory, perms)
        if key not in templates:
            value = work / f"system-acl-{int(directory)}-{perms:03o}"
            value.write_bytes(acl_value(directory, perms))
            templates[key] = value.name
        # mke2fs -d turns all-zero pages into holes. Reserve their blocks
        # so ext4 can demand-page large executables instead of eagerly
        # staging a private copy on every spawn (accept_executable_locked).
        if stat.S_ISREG(mode) and perms & 0o111 and path.stat().st_size:
            last = (path.stat().st_size - 1) // 4096
            commands.append(f'fallocate "{guest_path}" 0 {last}')
        commands.append(f'ea_set -f {templates[key]} "{guest_path}" trusted.gultall.acl')
    script = work / "system-acls.debugfs"
    script.write_text("\n".join(commands) + "\n")
    result = subprocess.run(["debugfs", "-w", "-f", script, output], cwd=work,
                            check=True, capture_output=True)
    if len(result.stderr.splitlines()) != 1:
        raise ValueError(result.stderr.decode(errors="replace"))


def build_ext4(tree, output, mib):
    with output.open("wb") as stream:
        stream.truncate(mib * 1024 * 1024)
    features = "none,filetype,extent,sparse_super,large_file,extra_isize,metadata_csum,has_journal,ext_attr"
    call(["mke2fs", "-q", "-F", "-t", "ext4", "-b", 4096, "-I", 256,
          "-O", features, "-E", "lazy_itable_init=0,no_copy_xattrs", "-d", tree, output])
    populate_system_acls(tree, output)
    commands = tree.parent / "journal.conf"
    commands.write_text("journal_open -c -v 3\njournal_close\n")
    call(["debugfs", "-w", "-f", commands, output])
    call(["e2fsck", "-fn", output])


def release_archive(tree, output):
    """Pack parent-first entries using the installer's restricted USTAR profile."""
    with tarfile.open(output, "w", format=tarfile.USTAR_FORMAT) as archive:
        for path in sorted(tree.rglob("*")):
            name = path.relative_to(tree).as_posix()
            entry = archive.gettarinfo(str(path), name)
            if not (entry.isdir() or entry.isreg() or entry.issym()):
                raise ValueError(f"unsupported release archive entry: {name}")
            entry.uid = entry.gid = entry.mtime = 0
            entry.uname = entry.gname = ""
            if entry.isreg():
                with path.open("rb") as contents:
                    archive.addfile(entry, contents)
            else:
                archive.addfile(entry)


def live_account(data, partition, work):
    # The image ships a public credential. Build the verifier with the pinned
    # implementation and the same database encoder used by Bitblast.
    source = BUILD / "phc-winner-argon2-20190702"
    modules = ("argon2", "core", "encoding", "ref", "blake2/blake2b")
    objects = []
    for module in modules:
        stem = Path(module).name
        object_file = work / f"live_{stem}.o"
        call(["clang", "-c", "-O2", "-fPIC", "-DARGON2_NO_THREADS", "-I", source / "include",
              source / "src" / f"{module}.c", "-o", object_file])
        objects.append(object_file)
    helper = work / "live_accounts"
    call(["rustc", "--edition=2024", "-O", "tools/live_accounts.rs", "-o", helper,
          *[arg for obj in objects for arg in ("-C", f"link-arg={obj}")]])

    def ext4(command, write=False):
        result = subprocess.run(["debugfs", *(["-w"] if write else []), "-R", command, data],
                                cwd=work, check=True, capture_output=True)
        if len(result.stderr.splitlines()) != 1:
            raise ValueError(result.stderr.decode(errors="replace"))
        return result.stdout

    def bind_home(name, uid, identity):
        path = f"/home/{name}"
        ext4(f"set_inode_field {path} uid {uid}", write=True)
        ext4(f"set_inode_field {path} mode 040700", write=True)
        home = ext4(f"stat {path}").decode()
        match = re.search(r"Inode:\s*(\d+)\s+Type: directory\s+Mode:\s*0700", home)
        generation = re.search(r"Generation:\s*(\d+)", home)
        if not match or not generation or not re.search(rf"User:\s*{uid}\b", home):
            raise ValueError(f"invalid live home metadata for {name}")
        (work / "live_home.acl").write_bytes(acl_value(True, 0o700, identity.bytes))
        ext4(f"ea_set -f live_home.acl {path} trusted.gultall.acl", write=True)
        return match[1], generation[1]

    admin_uuid, user_uuid = uuid4(), uuid4()
    assert admin_uuid != user_uuid
    for field in ("uid", "gid"):
        ext4(f"set_inode_field /state {field} 0", write=True)
    user_home = bind_home("user", 1000, user_uuid)
    ext4("ea_set -f live_home.acl /home/user/etc trusted.gultall.acl", write=True)
    ext4("mkdir /home/Administrator", write=True)
    admin_home = bind_home("Administrator", 1, admin_uuid)
    database = subprocess.check_output([helper, partition.bytes_le.hex(), *user_home,
                                        secrets.token_hex(16), admin_uuid.hex, user_uuid.hex,
                                        *admin_home])
    (work / "live_accounts.bin").write_bytes(database)
    policy = json.dumps({"version": 1, "rules": [{
        "identity": str(user_uuid), "target": str(admin_uuid), "action": "*",
        "require_direct_login": True, "authentication": "timeout", "timeout_seconds": 300,
    }]}, separators=(",", ":")).encode()
    (work / "live_runas.jsonc").write_bytes(policy)
    (work / "live_state.acl").write_bytes(acl_value(False, 0o600))
    for source, name, contents in (("live_accounts.bin", "accounts", database),
                                   ("live_runas.jsonc", "runas.jsonc", policy)):
        path = f"/state/{name}"
        ext4(f"write {source} {path}", write=True)
        ext4(f"set_inode_field {path} mode 0100600", write=True)
        ext4(f"ea_set -f live_state.acl {path} trusted.gultall.acl", write=True)
        if ext4(f"cat {path}") != contents:
            raise ValueError(f"live state readback mismatch for {name}")
    # Fund the protected launch ring on fresh live media. A sparse file or
    # unwritten extents would still require the first command to journal
    # 8 MiB of zeros. Keep installation archives and existing data untouched.
    audit = "/log/runas/launches"
    size = 8 * 1024 * 1024
    blocks = size // 4096
    ext4("mkdir /log/runas", write=True)
    ext4(f"write /dev/null {audit}", write=True)
    ext4(f"set_inode_field {audit} mode 0100600", write=True)
    ext4(f"ea_set -f live_state.acl {audit} trusted.gultall.acl", write=True)
    commands = work / "fund-launches.cmd"
    commands.write_text("".join(f"bmap -a {audit} {i}\n" for i in range(blocks))
                        + f"set_inode_field {audit} size {size}\n")
    result = subprocess.run(["debugfs", "-w", "-f", commands, data],
                            check=True, capture_output=True)
    if (len(result.stderr.splitlines()) != 1
            or len(ext4(f"blocks {audit}").split()) < blocks
            or ext4(f"cat {audit}") != bytes(size)):
        raise ValueError("could not allocate the empty live launch audit ring")
    call(["e2fsck", "-fn", data])


def set_directory_modes(tree, overrides=None, default=0o755):
    """Set explicit directory modes independent of the host umask."""
    overrides = overrides or {}
    for path in (tree, *sorted(tree.rglob("*"))):
        if path.is_symlink() or not path.is_dir():
            continue
        rel = "" if path == tree else path.relative_to(tree).as_posix()
        path.chmod(overrides.get(rel, default))


def stage_file(tree, path, source, executables):
    target = tree / path.removeprefix("/")
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, target)
    target.chmod(0o755 if path in executables else 0o644)


def add_developer_tools(stage, files, inventory, report):
    """Include the same SDK, tools and manuals on live media and in the installer."""
    definitions = ROOT / "payloads/commands/definitions"
    programs = ("clang", "ld.lld", "llvm-ar", "crash-report", "samu", "lua", "luac", "qjs", "micropython", "re2c",
                "byacc", "yacc", "lemon", "flex", "m4")
    for name in programs:
        if name != "crash-report" and not (stage / "bin" / name).is_file():
            raise ValueError(f"incomplete developer tools, missing {name}")
    for source in [report, *sorted(stage.rglob("*"))]:
        if not source.is_file():
            continue
        path = "/bin/crash-report" if source == report else "/" + source.relative_to(stage).as_posix()
        if path in files or path == "/bin/clang++":
            raise ValueError(f"developer toolchain conflicts with system file {path}")
        if source == report or (source.parent == stage / "bin" and source.name in programs):
            name = "byacc" if source.name == "yacc" else source.name
            bundle, _ = command_metadata.compile_definition(definitions / f"{name}.jsonc")
            manual = BUILD / f"{name}.manual.json"
            write_changed(manual, command_metadata.encode(bundle))
            target = BUILD / f"hosted-{source.name}.elf"
            call(["llvm-objcopy", "--add-section", f".gultall.command={manual}", source, target])
            inventory[target.stem] = path
            source = target
        elif path.endswith(".so"):
            inventory[source.name] = path
        files[path] = source


def stage_system_tree(tree, files, executables, *, fixture=False):
    directories = ["bin", "dev", "sys", "tmp", "etc/init/services",
                   "usr/fonts", "usr/man", "usr/images", "usr/launcher"]
    directories += ["mount", "tests"] if fixture else ["data", "mnt/host"]
    for directory in directories:
        (tree / directory).mkdir(parents=True, exist_ok=True)
    if not fixture:
        (tree / "home").symlink_to("/data/home")
        (tree / "usr/local").symlink_to("/data/local")
    for path, source in files.items():
        if path not in INSTALLER_FILES:
            stage_file(tree, path, source, executables)
    if not fixture and "/bin/clang" in files:
        (tree / "bin/clang++").symlink_to("clang")
    if "/bin/unmount" in files:
        (tree / "bin/umount").symlink_to("/bin/unmount")
    set_directory_modes(tree)


def build_fixture_image(esp, files, output, volumes, executables):
    """Assemble a disposable GPT boot disk with an ext4 fixture root."""
    with tempfile.TemporaryDirectory(dir=BUILD) as work:
        work = Path(work)
        tree, native = work / "root", work / "system.ext4"
        stage_system_tree(tree, files, executables, fixture=True)
        # The fixture includes the desktop assets in addition to test payloads.
        build_ext4(tree, native, 192)
        disk, root, _, _ = volumes
        return disk_layout.create_image(output, disk, [
            (disk_layout.ESP, uuid4(), "Gultall EFI", esp),
            (disk_layout.LINUX, root, "Gultall fixture", native),
        ])


def build_system_image(esp, files, output, volumes, split_data=None, *, boot_kernel, executables):
    with tempfile.TemporaryDirectory(dir=BUILD) as work:
        work = Path(work)
        tree = work / "root"
        stage_system_tree(tree, files, executables)
        data_tree = work / "data"
        home = "home/user" if "/bin/greeter" in files else "home/root"
        for directory in (home + "/etc", "local/bin", "local/launcher", "etc/init/services", "etc/init/targets",
                          "state", "cache", "log", "lost+found", "shared"):
            (data_tree / directory).mkdir(parents=True, exist_ok=True)
        (data_tree / ".trash").mkdir(mode=0o700)
        set_directory_modes(data_tree, {
            home: 0o700,
            home + "/etc": 0o700,
            "lost+found": 0o700,
            "state": 0o700,
            "shared": 0o777,
            ".trash": 0o1777,
        })
        data = work / "data.ext4"
        # Initial image capacity is independent of kernel resource limits.
        build_ext4(data_tree, data, 64)
        if "/bin/greeter" in files:
            live_account(data, volumes[2], work)

        # The native formatter creates .trash before either archive is extracted.
        release_archive(tree, work / "gultall.install")
        (tree / ".trash").mkdir(mode=0o700)
        if "/bin/greeter" in files:
            pairing = tree / "etc/live-runas-data"
            pairing.write_bytes(volumes[2].bytes_le)
            pairing.chmod(0o600)
        live_only = INSTALLER_FILES & files.keys()
        for path in live_only:
            stage_file(tree, path, files[path], executables)
        artifacts = tree / "usr/lib/bitblast"
        artifacts.mkdir(parents=True)
        shutil.move(work / "gultall.install", tree / "gultall.install")
        shutil.rmtree(data_tree / home)
        (data_tree / ".trash").rmdir()
        release_archive(data_tree, artifacts / "data.tar")
        template = work / "gultall.jsonc"
        # The guest replaces the allocated configuration sectors and both FAT
        # boot records' hidden-sector fields. The FAT and directories are fixed.
        template.write_bytes(b"// Gultall installer configuration slot\n".ljust(2048, b" "))
        # FAT32 needs at least 65,525 clusters. With 512-byte clusters the
        # 36 MiB baseline leaves room for both FATs and normal boot metadata.
        # Larger kernels can grow the image without changing the ESP profile.
        esp_mib = max(36, (boot_kernel.stat().st_size + (3 << 20) - 1) // (1 << 20))
        build_esp(artifacts / "esp.img", template, boot_kernel, esp_mib)
        release = [tree / "gultall.install", artifacts / "data.tar", artifacts / "esp.img"]
        manifest_path = artifacts / "SHA256SUMS"
        with manifest_path.open("w", encoding="ascii") as manifest:
            for path in release:
                with path.open("rb") as source:
                    digest = hashlib.file_digest(source, "sha256").hexdigest()
                manifest.write(f"{digest}  /{path.relative_to(tree).as_posix()}\n")
        for path in (*release, manifest_path):
            path.chmod(0o644)
        set_directory_modes(tree, {".trash": 0o1777})
        root = work / "system.ext4"
        # The live system contains the unpacked tree as well as its installer
        # archive. Size against the final staged files, including block rounding.
        block = 4096
        staged_bytes = sum(
            (path.stat().st_size + block - 1) // block * block
            for path in tree.rglob("*") if not path.is_symlink() and path.is_file()
        )
        increment = 16 << 20
        # Leave room for directory/inode metadata, reserved blocks and the journal.
        required = staged_bytes + staged_bytes // 10 + increment
        live_mib = 16 * ((required + increment - 1) // increment)
        build_ext4(tree, root, live_mib)

        disk, root_id, data_id, _ = volumes
        partitions = [(disk_layout.ESP, uuid4(), "Gultall EFI", esp),
                      (disk_layout.LINUX, root_id, "Gultall system", root)]
        data_partition = (disk_layout.LINUX, data_id, "Gultall data", data)
        if split_data:
            disk_layout.create_image(split_data, uuid4(), [data_partition], exclusive=True)
        else:
            partitions.append(data_partition)
        return disk_layout.create_image(output, disk, partitions)


def replace_system(image, replacement):
    """Replace the EFI and system spans of an offline regular image atomically."""
    if image.is_symlink() or not image.is_file() or not replacement.is_file():
        raise ValueError("system replacement requires two regular, offline images")
    if image.samefile(replacement):
        raise ValueError("replacement must differ from the installed image")

    options = ("system-disk", "system-gpt-id", "system-partuuid", "data-disk", "data-partuuid")

    def read_config(path, esp):
        location = f"{path}@@{esp.first * disk_layout.SECTOR}"
        raw = boot_configuration.native(location)
        native = json.loads(raw.stdout) if raw.returncode == 0 else None
        contents = ("\n".join(entry["options"] for entry in native["entries"])
                    if native is not None else boot_configuration.read_text(location))
        selectors = {}
        for key in options:
            found = set(re.findall(rf"(?m)\b{key}=([^\s]+)", contents))
            if len(found) != 1:
                raise ValueError(f"missing or inconsistent boot selector {key}")
            selectors[key] = found.pop()
        data_ids = set(re.findall(r"(?<!\S)data-gpt-id=(\S+)", contents))
        if len(data_ids) > 1 or (not data_ids and selectors["data-disk"] in ("gpt", "nvme", "virtio")):
            raise ValueError("missing or inconsistent boot selector data-gpt-id")
        if data_ids:
            selectors["data-gpt-id"] = data_ids.pop()
        return native, contents, selectors

    with tempfile.TemporaryDirectory(dir=image.parent) as work:
        work = Path(work)
        config = work / "boot-entries.txt"
        staged = work / "system.img"
        shutil.copyfile(image, staged)
        with staged.open("rb") as current, replacement.open("rb") as incoming:
            current_layout = disk_layout.read_layout(current)
            installed = disk_layout.system_partitions(current_layout)
            incoming_layout = disk_layout.read_layout(incoming)
            updated = disk_layout.system_partitions(incoming_layout)
            if any(old.blocks != new.blocks for old, new in zip(installed, updated, strict=True)):
                raise ValueError("replacement boot partition capacities differ")
            _, _, previous = read_config(staged, installed[0])
            native, contents, _ = read_config(replacement, updated[0])
            if (previous["system-gpt-id"] != str(current_layout.identity) or
                    previous["system-partuuid"] != str(installed[1].identity)):
                raise ValueError("installed boot selectors do not name this system")
            def replace_selectors(text):
                for key in options:
                    value = previous[key]
                    text = re.sub(rf"(?m)\b{key}=[^\s]+", lambda _: f"{key}={value}", text)
                text = re.sub(r"(?<!\S)data-gpt-id=\S+[ \t]*", "", text)
                if "data-gpt-id" in previous:
                    text = re.sub(r"(?<!\S)data-partuuid=\S+",
                                  lambda match: f'{match[0]} data-gpt-id={previous["data-gpt-id"]}',
                                  text)
                return text
            if native is None:
                config.write_text(replace_selectors(contents))
            else:
                for entry in native["entries"]:
                    entry["options"] = replace_selectors(entry["options"])
            with staged.open("r+b") as output:
                for old, new in zip(installed, updated, strict=True):
                    output.seek(old.first * disk_layout.SECTOR)
                    incoming.seek(new.first * disk_layout.SECTOR)
                    remaining = old.blocks * disk_layout.SECTOR
                    while remaining:
                        chunk = incoming.read(min(remaining, 1024 * 1024))
                        if not chunk:
                            raise OSError("short replacement partition read")
                        output.write(chunk)
                        remaining -= len(chunk)
                if installed[0].first != updated[0].first:
                    raise ValueError("replacement EFI partition offset differs")
        esp_offset = installed[0].first * disk_layout.SECTOR
        if native is None:
            boot_configuration.store_text(f"{staged}@@{esp_offset}", config)
        else:
            boot_configuration.store(f"{staged}@@{esp_offset}", native)
        shutil.copymode(image, staged)
        with staged.open("rb") as complete:
            os.fsync(complete.fileno())
        os.replace(staged, image)
        directory = os.open(image.parent, os.O_RDONLY | os.O_DIRECTORY)
        try:
            os.fsync(directory)
        finally:
            os.close(directory)


def esp_volume(image):
    """Return an mtools image argument addressing a GPT disk's EFI partition."""
    with image.open("rb") as stream:
        efi = disk_layout.read_layout(stream).parts[0]
    if efi.kind != disk_layout.ESP:
        raise ValueError("expected the EFI partition at the start of the image")
    return f"{image}@@{efi.first * disk_layout.SECTOR}"


def ext4_disk_options(image):
    # QEMU doubles literal commas inside a key-value option.
    filename = str(image.resolve()).replace(",", ",,")
    return ["-drive", f"if=none,id=ext4,format=raw,readonly=on,file={filename}",
            "-device", "virtio-blk-pci,disable-legacy=on,drive=ext4,addr=07.0"]


def command(cpus, ram, log, debug=False, display="none", keyboard=False, ps2=False, graphics=False,
            ext4_image=None, system_image=None, host_share_socket=None, share_tag=None, data_image=None,
            fixture_image=None):
    args = ["qemu-system-x86_64", "-machine", "q35" if ps2 else "q35,i8042=off", "-accel", "kvm", "-cpu", "qemu64,+nx,+fxsr,+sse,+sse2", "-smp", str(cpus), "-m", str(ram),
            "-drive", f"if=pflash,format=raw,readonly=on,file={FIRMWARE}",
            "-display", display, "-serial", log, "-monitor", "none", "-no-reboot",
            "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04"]
    if system_image is not None:
        # Native GPT installation generates new disk and partition identities.
        args[args.index("-cpu") + 1] += ",+rdrand"
        filename = str(system_image.resolve()).replace(",", ",,")
        args += ["-drive", f"if=none,id=system,format=raw,cache=writeback,file={filename}",
                 "-device", "virtio-blk-pci,disable-legacy=on,drive=system,addr=07.0,bootindex=1"]
    else:
        filename = str((fixture_image or BUILD / FIXTURE_IMAGE).resolve()).replace(",", ",,")
        args += ["-drive", f"if=none,id=fixture,format=raw,snapshot=on,file={filename}",
                 "-device", f"virtio-blk-pci,disable-legacy=on,drive=fixture,addr={FIXTURE_PORT},bootindex=1"]
    if data_image is not None:
        filename = str(data_image.resolve()).replace(",", ",,")
        args += ["-drive", f"if=none,id=data,format=raw,cache=writeback,file={filename}",
                 "-device", "virtio-blk-pci,disable-legacy=on,drive=data,addr=08.0"]
    if host_share_socket is not None:
        tag = host_share_tag() if share_tag is None else share_tag
        if system_image is None or re.fullmatch(r"[A-Za-z0-9_.-]{1,36}", tag) is None:
            raise ValueError("host sharing requires a system disk and a nonempty valid mount tag")
        path = str(host_share_socket.resolve()).replace(",", ",,")
        size = str(ram)
        if size.isdecimal():
            size += 'M'
        args[args.index('-machine') + 1] += ',memory-backend=gultall-shared-ram'
        args += ['-object', f'memory-backend-memfd,id=gultall-shared-ram,size={size},share=on',
                 '-chardev', f'socket,id=gultall-host,path={path}',
                 '-device', f'vhost-user-fs-pci,chardev=gultall-host,tag={tag}']
    if graphics:
        args += ["-vga", "none", "-device", "VGA,id=display0",
                 "-device", "virtio-gpu-pci,id=display1",
                 "-device", "virtio-keyboard-pci,id=kbd0,display=display0",
                 "-device", "virtio-keyboard-pci,id=kbd1,display=display1",
                 "-device", "virtio-mouse-pci,id=mouse,display=display1"]
    elif keyboard:
        args += ["-device", "virtio-keyboard-pci"]
    if ext4_image is not None:
        args += ext4_disk_options(ext4_image)
    if debug:
        args += ["-gdb", "tcp:127.0.0.1:1234", "-S"]
    return args


def interactive_display(graphics, frontend, env):
    """Select an interactive frontend with relative pointer capture on Wayland."""
    wayland = env.get("WAYLAND_DISPLAY") or env.get("WAYLAND_SOCKET")
    if frontend == "auto":
        frontend = "gtk"
        if graphics and wayland:
            backends = subprocess.check_output(
                ["qemu-system-x86_64", "-display", "help"], text=True)
            if "sdl" in backends.splitlines():
                frontend = "sdl"
            elif env.get("DISPLAY"):
                # GTK can recenter a relative pointer through X11/Xwayland.
                env.setdefault("GDK_BACKEND", "x11")
    if frontend == "sdl" and wayland:
        env.setdefault("SDL_VIDEODRIVER", "wayland")
    return "gtk,show-tabs=on" if graphics and frontend == "gtk" else frontend


DEVICE_REQUIRED = [
    "M11A_TEST races PASS reservation=1 removal=1 shared-order=1 close=1 vm-unmap=1 prefix=1 zero-free=1",
    "M11A Rust ioctl PASS",
    "M11A_TEST calls PASS c=1 rust=1 namespace=1 isolation=1 blocking=1 rights=1 pointers=1 fifo=1 exhaustion=1 rollback=1",
    "M11A_TEST cancellation PASS shared-open=1 blocked-peer=1 prefix=1 fifo=1 exact=1",
    "M11A_TEST complete PASS",
]


def validate_device_guest(text, focused=False):
    # Full qualification deliberately runs isolation/permission fault probes.
    if "FATAL" in text or (focused and "USER_FAULT" in text) or re.search(r"M11A[^\n]*FAIL",text):
        raise ValueError("device guest failure")
    for token in DEVICE_REQUIRED:
        if text.count(token) != 1:
            raise ValueError(f"missing/duplicate device evidence: {token}")
    registration = re.findall(r"M11A_TEST registration PASS failure-sites=(\d+) publication=1 frames=1 slabs=1",text)
    if len(registration)!=1 or int(registration[0])<6:
        raise ValueError("missing/incomplete registration rollback evidence")


EXECUTABLE_REQUIRED = [
    "M10_TEST ELF execution PASS multipage=1 bss=1 private-data=1 relative=1 mounted=1",
    "M10_TEST permissions PASS data-nx=1 text-ro=1",
    "M10_TEST snapshot lifetime PASS truncate=1 unlink=1 executed=1",
    "M10_TEST snapshot chunks PASS intermediate=1 immutable=1",
    "M10_TEST cancellation PASS unpublished=1",
    "M10_TEST cleanup PASS exact=1",
]


def validate_executable_guest(transcript):
    for token in EXECUTABLE_REQUIRED:
        if token not in transcript:
            raise ValueError(f"missing executable evidence: {token}")
    if not re.search(r"M10_TEST allocation rollback PASS sites=[1-9][0-9]* exact=1 unpublished=1", transcript):
        raise ValueError("missing executable rollback evidence")


def validate_heap_guest(transcript):
    for token in [
        "M9A_TEST layouts PASS packing=64 align=1 boundaries=1 zero=1 tokens=1 typed=1 segmented=1 exact=1",
        "M9A_TEST failures PASS refill=1 page=1 segment-sites=6 init-rollback=1 exact=1",
        "M9A_TEST races PASS reservation=1 rollback=1 detach=1 nonfinal-reuse=1 simultaneous-refill=1 exact=1",
        "M9A_TEST cancellation PASS zero-free=1 stack-cleanup=1 exact=1",
        "M9A_TEST concurrency PASS workers=4 cycles=80 batch=48 barrier=1 intact=1 exact=1",
    ]:
        if token not in transcript:
            raise ValueError(f"missing allocator evidence: {token}")
    if not re.search(r"M9A_TEST exhaustion PASS real=1 objects=[1-9][0-9]* zero-free=1 iterative=1 exact=1", transcript):
        raise ValueError("missing allocator exhaustion evidence")


VFS_REQUIRED = [
    "M9B_TEST namespace PASS paths=1 identities=1 detached=1 enumeration=1 sparse=1 reuse=1 truncate=1 exact=1",
    "M9B_TEST mounts PASS instances=3 nested=1 parent=1 protected=1 aliases=1 hidden=1 exact=1",
    "M9B_TEST failures PASS create-rollback=1 index-rollback=1 short-write=1 retry=1 zero-free=1 exact=1",
    "M9B_TEST metadata-failures PASS constructors=5 locations=2 create-sites=6 mount-sites=4 radix-sites=14 identity=1 cookie=1 exact=1",
    "M9B_TEST cancellation PASS prefix=512 preserved=1 cleanup=1 exact=1",
    "M9B_TEST retirement PASS depth=1200 width=300 iterative=1 exact=1",
    "M9B_TEST races PASS exclusive=1 lookup=1 attachment=1 removal=1 create=1 workers=4 shared-io=1 exact=1",
    "M9B_TEST complete PASS",
]

def validate_vfs_guest(transcript):
    if "FATAL" in transcript or "FAIL" in transcript:
        raise ValueError("contradictory filesystem evidence")
    for token in VFS_REQUIRED:
        if token not in transcript:
            raise ValueError(f"missing filesystem evidence: {token}")


IPC_STORAGE_CONCURRENCY = "M9D_TEST concurrency PASS workers=4 cycles=40 handles=24 grants=48 sync=1 reuse=1 exact=1"

def validate_ipc_storage_guest(transcript):
    if "FATAL" in transcript or "FAIL" in transcript or IPC_STORAGE_CONCURRENCY not in transcript:
        raise ValueError("missing IPC storage concurrency evidence")
    result = re.search(r"M9D_TEST populations PASS count=32 endpoint-frames=(\d+) batch-frames=(\d+) name-frames=(\d+) alignment=1 exact=1", transcript)
    if not result or any(not 0 < int(value) < baseline for value, baseline in zip(result.groups(), [224, 96, 96])):
        raise ValueError("missing packed IPC populations or frame-consumption improvement")


FILESYSTEM_DEMO = ["M9C C filesystem PASS", "M9C Rust filesystem PASS"]
FILESYSTEM_REQUIRED = FILESYSTEM_DEMO + [
    "M9C_TEST errors PASS rights=1 handles=1 descriptors=1 pointers=1 alias=1 prefix=1 long-path=9000",
    "M9C_TEST failures PASS create-rollback=1 radix=1 short-write=1 retry=1 zero-free=1 exact=1",
    "M9C_TEST races PASS pinned-close=1 cwd-snapshot=1 shared-cwd=1 cleanup=1",
    "M9C_TEST cancellation PASS before-create=1 after-create=1 prefix=512 retirement=1 zero-free=1 peer=1 exact=1",
    "M9C_TEST complete PASS",
]

def validate_filesystem_guest(transcript, demo=False):
    if "FATAL" in transcript or "FAIL" in transcript:
        raise ValueError("contradictory userspace filesystem evidence")
    for token in FILESYSTEM_DEMO if demo else FILESYSTEM_REQUIRED:
        if token not in transcript:
            raise ValueError(f"missing userspace filesystem evidence: {token}")


def memory_size(value):
    """QEMU memory notation: an integer in MiB, or an explicit M/G suffix."""
    if not re.fullmatch(r"[1-9][0-9]*[MG]?", value):
        raise argparse.ArgumentTypeError("RAM must be positive MiB or use M/G units (for example 4G)")
    return value

def host_tool_versions():
    """Record available tool versions for evidence without enforcing a baseline."""
    commands = {
        "clang": ["clang", "--version"],
        "lld": ["ld.lld", "--version"],
        "llvm-ar": ["llvm-ar", "--version"],
        "llvm-objcopy": ["llvm-objcopy", "--version"],
        "mtools": ["mformat", "-V"],
        "qemu": ["qemu-system-x86_64", "--version"],
        "rust": ["rustc", "--version"],
    }
    versions = {}
    for name, command in commands.items():
        try:
            result = subprocess.run(command, cwd=ROOT, text=True, errors="replace",
                                    stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        except OSError:
            versions[name] = None
        else:
            versions[name] = result.stdout.strip() if result.returncode == 0 else None
    return versions


REQUIRED = ["firmware-mapping", "construction-failures", "userspace-preemption", "isolation-copy", "fault-survivors", "kernel-preemption", "preemption-guards", "migration-state", "population-teardown", "idle-wakeup"]

def validate_guest(transcript, cpus, ram):
    if "FATAL" in transcript or "M0_GUEST_PASS" not in transcript:
        raise ValueError("guest did not pass (inspect serial transcript)")
    if f"CPUS discovered={cpus} online={cpus}" not in transcript:
        raise ValueError("CPU inventory mismatch")
    for case in REQUIRED:
        if f"TEST {case} PASS" not in transcript:
            raise ValueError(f"missing guest evidence: {case}")
    users = re.findall(r"USER label=([ABC]) id=(\d+) cpu=(\d+) cpl=3 cr3=(0x[0-9a-f]+)", transcript)
    if len(users) != 3 or {row[0] for row in users} != set("ABC") or len({row[3] for row in users}) != 3:
        raise ValueError("missing independent CPL3/address-space evidence")
    survived = re.findall(r"SURVIVOR_PROGRESS label=([ABC]) id=(\d+) after_faults=(\d+)", transcript)
    if len(survived) != 3 or {row[0] for row in survived} != set("ABC") or any(int(row[2]) != 8 for row in survived):
        raise ValueError("missing A/B/C progress after malicious process faults")
    cpu_results = re.findall(r"CPU_RESULT cpu=(\d+) ticks=(\d+) switches=(\d+) idle=(\d+)", transcript)
    if len(cpu_results) != cpus or any(int(row[1]) == 0 or int(row[3]) < 3 for row in cpu_results):
        raise ValueError("missing timer/idle evidence")
    wakes = re.findall(r"CPU_RESULT cpu=(\d+).* sleep_wakes=(\d+)", transcript)
    if {int(row[0]) for row in wakes} != set(range(cpus)) or any(int(row[1]) < 3 for row in wakes):
        raise ValueError("missing observed post-HLT interrupt frames")
    if ram == 128 and "TEST real-exhaustion PASS" not in transcript:
        raise ValueError("missing real low-memory exhaustion evidence")
    if cpus > 1 and "PARALLEL_DONE workers=2 progress0=100000000 progress1=100000000" not in transcript:
        raise ValueError("missing shared-page worker progress")
    return {"users": users, "cpus": cpu_results}

def validate_vm_guest(transcript, cpus):
    for token in ["VM_TEST mechanisms PASS", "VM_TEST rollback PASS existing=false",
                  "VM_TEST rollback PASS existing=true", "VM_TEST faults PASS",
                  "VM_TEST reaper-preempt PASS", "VM_TEST sparse-rollback PASS", "VM_TEST stress PASS",
                  "VM_TEST pressure-recovery PASS", "VM_TEST cross-process-reuse PASS",
                  "VM_TEST churn-overlap PASS", "VM_TEST operation-preemption PASS", "VM_TEST ownership PASS"]:
        if token not in transcript:
            raise ValueError(f"missing M3 guest evidence: {token}")
    if cpus > 1 and ("VM_TEST reaper-races PASS" not in transcript or "VM_TEST independent-vm PASS" not in transcript):
        raise ValueError("missing M3 reaper race evidence")
    surface = ["VM_TEST shared surface PASS"]
    if cpus > 1:
        surface += ["VM_TEST surface ABI PASS", "VM_TEST shared surface SMP PASS"]
    for marker in surface:
        if marker not in transcript:
            raise ValueError(f"missing shared surface evidence: {marker}")
    result = re.search(r"VM_PARALLEL_DONE progress=(\d+) migrations=(\d+) timer_preempt=(\d+) allocation_failures=(\d+) baseline=(\d+)", transcript)
    if not result or int(result[1]) != 48 * min(cpus, 4) or any(int(result[i]) == 0 for i in [2, 3, 5]):
        raise ValueError("incomplete M3 concurrency evidence")
    if cpus > 1 and int(result[4]) == 0:
        raise ValueError("missing M3 physical pressure failures")


SEMAPHORE_DEMO = "SEMAPHORE: produced=1000 consumed=1000 sum=500500 PASS"
SHARED_SYNC_DEMO = "SHARED_SYNC: named mutex/semaphore transactions=100 sum=338350 PASS"
ATTACH_DEMO = "ATTACH: private reply and shared mutex/semaphore delegation PASS"
IPC_DEMO = "IPC: independent processes verified 100 jobs; sum=338350 PASS"
MUTEX_DEMO = "MUTEX: threads=8 counter=800 joined=8 PASS"
THREAD_REQUIRED = ["M6_TEST construction PASS", "M6_TEST userspace PASS counter=800 threads=8",
                   "M6_TEST shared-fault PASS threads=8 faults=1 resident=1",
                   "M6_TEST close-wait PASS detached=1 busy=1 nonowner=1 abandoned=1",
                   *[f"M6_TEST cancellation PASS mode={mode} vm-owner=1 vm-waiter=1 mutex-waiter=1 zero-free=1" for mode in [1, 2, 6]],
                   "M6_TEST cancellation PASS mode=3 demand-oom=1 mutex-waiter=1 survivor=1 zero-free=1",
                   *[f"M6_TEST cancel-grant PASS mode={mode}" for mode in [4, 5]]]

def validate_ipc_guest(transcript):
    tokens = ["M8A_TEST allocation PASS", "M8A_TEST abi PASS", "M8A_TEST teardown PASS", "M8A_TEST binding PASS",
              *[f"M8A_TEST reservation PASS slots={slots} stage={stage}" for slots in [1, 2] for stage in [1, 2, 3]],
              "M8A_TEST reservation PASS slots=2 stage=6", "M8A_TEST reservation PASS slots=2 stage=7"]
    tokens += [
        'M8A_TEST descriptor PASS boundary=1 absent=1 zero-free=1 preserved=1 c=1 rust=1',
        'M8A_TEST receiver-fifo PASS registered=2 served=2 exact=1',
        *[f'M11B_TEST nested-wait PASS lock={lock} cancel={cancel} fifo=1 zero-free=1 exact=1'
          for lock in ['vm', 'graph'] for cancel in [0, 1]],
        'M8A_TEST peer-death PASS last-receiver=1 sender-epipe=1 unrelated=1 foreign-handle=1',
        'M8A_TEST wait-cancel PASS mode=1 parking=0 publications=0 zero-free=1 exact=1',
        'M8A_TEST wait-cancel PASS mode=1 parking=1 publications=1 zero-free=1 exact=1',
        'M8A_TEST wait-cancel PASS mode=4 parking=0 publications=0 zero-free=1 exact=1',
        'M8A_TEST wait-cancel PASS mode=4 parking=1 publications=1 zero-free=1 exact=1',
    ]
    if "FATAL" in transcript or "FAIL" in transcript or any(token not in transcript for token in tokens):
        raise ValueError("missing IPC allocation, ABI, reservation or teardown evidence")


ATTACH_REQUIRED = [
    "M8C_TEST transactions PASS constructor-sites=9 send-sites=6 duplicates=1 rights=1 identity=1 unbound=1 retry=1 queued-receive=1 zero-free=1 exact=1",
    "M8C_TEST graph PASS self=1 mutual=1 indirect=1 zero-message=1 chain=384 zero-free=1 iterative=1 exact=1",
    "M8C_TEST publication PASS pending-invisible=1 rollback=1 fresh-ids=1 partial-close=1 exact=1",
    *[f"M8C_TEST delivery-race PASS stage={stage} kind={kind} zero-free=1 exact=1" for stage,kind in [(1,"pending-cancel"),(2,"output-cancel"),(3,"committed-close-slot-reuse"),(4,"id-exhaustion"),(8,"committed-receiver-death"),(9,"pending-table-neighbors")]],
    *[f"M8C_TEST sender-race PASS stage={stage} kind={kind} exact=1" for stage,kind in [(0,"sender-death"),(5,"export-close"),(7,"cancelled-graph-owner-retirement")]],
    "M8C_TEST binding-cycle PASS stripped=1 directory-to-destination=1 zero-free=1 exact=1",
    "M8C_TEST concurrent-cycle PASS accepted=1 rejected=1 exact=1",
    "M8C_TEST rust-binding PASS zero-bytes=1 zero-free=1 reduced=1 exact=1",
    "M8C_TEST syscall-cleanup PASS resident=1 repeated-close=64 queued-grant=1 exact=1",
    "M8C_TEST cleanup PASS exact=1 baseline=",
]

def validate_attachments_guest(transcript):
    if "FATAL" in transcript or "FAIL" in transcript or any(not allocation_marker_present(token, transcript) for token in ATTACH_REQUIRED):
        raise ValueError("missing attachment transaction, race, cycle or cleanup evidence")


SHARED_SYNC_REQUIRED = [
    *[f"M8B_TEST abi PASS type={kind} rights=1 stale=1 wrong-type=1 publish-sites=3 open-sites=2 exact=1" for kind in [1,3]],
    "M8B_TEST rust-binding PASS types=2 rights=1 unlink=1 exact=1",
    *[f"M8B_TEST contention PASS type={kind} fifo=1 cancelled-peer=1 unlink=1 close=1 zero-free=1 exact=1" for kind in [1,3]],
    "M8B_TEST lifetime PASS publisher-exit=1 close-owned=1 owner-death=1 reopen-abandoned=1 zero-free=1 exact=1",
    "M8B_TEST semaphore-death PASS publisher=1 consumer=1 no-restored-permits=1 overflow=1 zero-free=1 exact=1",
    *[f"M8B_TEST parking PASS type={kind} cancellation=1 peer-progress=1 publications=2 zero-free=1 exact=1" for kind in [1,3]],
    *[f"M8B_TEST cancelled-release PASS type={kind} live-peer=1 zero-free=1 exact=1" for kind in [1,3]],
    *[f"M8B_TEST retirement PASS grant-first={order} no-cancel=1 empty-final-drain=1 lock=1 try-lock=1 exact=1" for order in [0,1]],
    *[f"M8B_TEST directory-teardown PASS type={kind} pinned-wait=1 existing-handle=1 zero-free=1 exact=1" for kind in [1,3]],
    "M8B_TEST cleanup PASS exact=1 baseline=",
]
SHARED_SYNC_SMP_REQUIRED = [f"M8B_TEST handoff-retirement PASS grant-first={order} detached-old-owner=1 completed-drain=1 no-late-owner=1 exact=1" for order in [0,1]]

def allocation_marker_present(token, transcript):
    # Logical slab reservations and physical refills are both fallible sites.
    # Keep every assertion field while accepting the measured positive count.
    pattern = re.sub(r"sites=\d+", "sites=[1-9][0-9]*", re.escape(token))
    return re.search(pattern, transcript) is not None


def validate_shared_sync_guest(transcript, cpus):
    tokens = SHARED_SYNC_REQUIRED + (SHARED_SYNC_SMP_REQUIRED if cpus > 1 else [])
    if "FATAL" in transcript or "FAIL" in transcript or any(not allocation_marker_present(token, transcript) for token in tokens):
        raise ValueError("missing shared synchronization ABI, lifetime, cancellation or retirement evidence")


def validate_semaphores_guest(transcript):
    if "FATAL" in transcript or "FAIL" in transcript or SEMAPHORE_DEMO not in transcript:
        raise ValueError("missing successful semaphore producer-consumer demonstration")
    result = re.search(r"M7_TEST userspace PASS fifo=1 close-wait=1 overflow=1 rights=1 rollback=2 spurious=1 grants=(\d+) baseline=(\d+)", transcript)
    if not result or int(result[1]) < 8:
        raise ValueError("missing semaphore FIFO, lifetime or failure evidence")
    rows = re.findall(r"M7_TEST cancellation PASS mode=(\d+) zero-free=1 acquire-release=1 baseline=(\d+)", transcript)
    if len(rows) != 3 or {int(row[0]) for row in rows} != {7, 8, 9} or any(row[1] != result[2] for row in rows):
        raise ValueError("missing semaphore cancellation or consistent reclamation evidence")


def validate_threads_guest(transcript, cpus=1):
    if "FATAL" in transcript or MUTEX_DEMO not in transcript:
        raise ValueError("missing successful userspace thread/mutex demonstration")
    for token in ["PAYLOAD C PASS", "PAYLOAD Rust PASS"]:
        if token not in transcript:
            raise ValueError(f"missing language wrapper evidence: {token}")
    for token in THREAD_REQUIRED:
        if token not in transcript:
            raise ValueError(f"missing M6 guest evidence: {token}")
    rows = re.findall(r"M6_TEST .*?baseline=(\d+)", transcript)
    if len(rows) != len(THREAD_REQUIRED) or len(set(rows)) != 1:
        raise ValueError("M6 reclamation baselines missing or inconsistent")
    parking = re.search(r"M6_TEST parking PASS pending=(\d+) blocked=(\d+)", transcript)
    if not parking or any(int(n) == 0 for n in parking.groups()):
        raise ValueError("missing both sides of the M6 parking race")
    if cpus > 1:
        for field in ["remote-flushes", "shootdown-migrations"]:
            value = re.search(fr"{field}=(\d+)", transcript)
            if not value or int(value[1]) == 0:
                raise ValueError(f"missing M6 SMP evidence: {field}")
    grants = re.search(r"fifo-grants=(\d+) contention=(\d+)", transcript)
    if not grants or any(int(n) == 0 for n in grants.groups()):
        raise ValueError("missing contended direct handoff evidence")


def vcpu_runtime(pid):
    result = {}
    for path in Path(f"/proc/{pid}/task").glob("*"):
        try:
            if re.fullmatch(r"CPU \d+/KVM", (path / "comm").read_text().strip()):
                result[path.name] = int((path / "schedstat").read_text().split()[0])
        except (FileNotFoundError, ProcessLookupError):
            pass
    return result

DEMAND_REQUIRED = ["DEMAND_TEST mechanisms PASS", "DEMAND_TEST permissions PASS",
                   "DEMAND_TEST copy PASS", "DEMAND_TEST copy-exhaustion PASS sites=5",
                   "DEMAND_TEST fault-rollback PASS sites=4", "DEMAND_TEST exhaustion PASS zero-free=1 process-local=1 survivor=1 reclaimed=1"]

def validate_demand_guest(transcript, cpus):
    if "FATAL" in transcript:
        raise ValueError("fatal demand guest failure")
    for token in DEMAND_REQUIRED:
        if token not in transcript:
            raise ValueError(f"missing M4 evidence: {token}")
    match = re.search(r"DEMAND_TEST smp PASS workers=(\d+) faults=(\d+) timers=(\d+) migrations=(\d+) independent=(\d+) state-preserved=1 baseline=(\d+)", transcript)
    if match is None:
        raise ValueError("missing demand SMP evidence")
    workers, faults, timers, migrations, independent, baseline = map(int, match.groups())
    if workers != min(cpus, 4) or faults != 128 * (workers + 1) or timers == 0 or baseline == 0:
        raise ValueError("incomplete demand population/preemption evidence")
    if cpus > 1 and (migrations == 0 or independent != 1):
        raise ValueError("missing concurrent demand/migration evidence")
    if f"DEMAND_TEST exhaustion PASS zero-free=1 process-local=1 survivor=1 reclaimed=1 baseline={baseline}" not in transcript:
        raise ValueError("demand exhaustion did not restore the baseline")


COMMIT_PRESSURE = "COMMIT_TEST pressure PASS pages=257 untouched=1 zero-free=1 failure=-12 preserved=1 recovered=1 accounting=1"
COMMIT_DEMO = "COMMIT: 16 pages zero/read/write/release PASS; commitment failure=-12; prior data intact"

def validate_commit_guest(transcript, cpus):
    for token in [COMMIT_PRESSURE, "COMMIT_TEST accounting PASS smp=1 rollback=1 release=1 retirement=1", "TEST boot-snapshot PASS rollback-sites=",
                  f"TEST boot-handoff PASS delayed-aps={cpus - 1} poisoned=1"]:
        if token not in transcript:
            raise ValueError(f"missing M5 evidence: {token}")
    reclaim = re.findall(r"BOOT_RECLAIM pages=(\d+) bytes=(\d+) online=(\d+) loader-references=0", transcript)
    if len(reclaim) != 1:
        raise ValueError("missing/duplicate loader reclamation")
    pages, size, online = map(int, reclaim[0])
    if pages == 0 or size != pages * 4096 or online != cpus:
        raise ValueError("inconsistent loader reclamation")
    if "FATAL" in transcript:
        raise ValueError("fatal committed-memory guest failure")


def validate_commit_demo(transcript):
    if COMMIT_DEMO not in transcript or "FATAL" in transcript or "demonstration FAIL" in transcript:
        raise ValueError("missing/failed committed-memory demonstration")


def validate_demand_demo(transcript):
    for token in ["VM: reserve/allocate, zero/read/write, release PASS; ordinary allocation failure=-12",
                  "DEMAND: reserved 1 TiB; touching 256 sparse pages",
                  "DEMAND: verified 256 pages; sparse release PASS"]:
        if token not in transcript:
            raise ValueError(f"missing demand demo evidence: {token}")
    if re.search(r"^DEMAND base=", transcript, re.MULTILINE):
        raise ValueError("unexpected routine demand-fault console output")
    if "FATAL" in transcript or "demonstration FAIL" in transcript or "USER_FAULT" in transcript:
        raise ValueError("demand demo guest failed")


def qualify_case(cpus, ram):
    directory = BUILD / "qualification"
    directory.mkdir(exist_ok=True)
    log = directory / f"cpu{cpus}-ram{ram}.log"
    log.write_text("")
    args = command(cpus, ram, f"file:{log}")
    started = time.monotonic()
    max_overlap = 0.0
    overlap_samples = []
    previous = None
    vm_previous = None
    vm_overlap = 0.0
    vm_samples = []
    timed_out = False
    with (directory / f"cpu{cpus}-ram{ram}.stderr").open("wb") as errors:
        with subprocess.Popen(args, cwd=ROOT, stdout=errors, stderr=errors, env={**os.environ, "TMPDIR": str(BUILD)}) as proc:
            while proc.poll() is None:
                # Disk-backed executable acquisition adds I/O to the long
                # stress suite. Individual guest deadlines remain in force.
                if time.monotonic() - started > 240:
                    timed_out = True
                    proc.kill()
                    break
                transcript = log.read_text(errors="replace")
                if "PARALLEL_BEGIN" in transcript and "PARALLEL_DONE" not in transcript:
                    stamp = time.monotonic_ns()
                    runtime = vcpu_runtime(proc.pid)
                    if previous is not None and stamp - previous[0] >= 100_000_000:
                        elapsed = stamp - previous[0]
                        deltas = {tid: value - previous[1].get(tid, value) for tid, value in runtime.items()}
                        # Sum of actual CPU execution time > wall time proves
                        # overlapping vCPU execution. Runnable flags do not.
                        ratio = sum(deltas.values()) / elapsed
                        if len([d for d in deltas.values() if d > 0]) >= 2:
                            max_overlap = max(max_overlap, ratio)
                            overlap_samples.append({"wall_ns": elapsed, "runtime_ns": deltas, "ratio": ratio})
                        previous = (stamp, runtime)
                    elif previous is None:
                        previous = (stamp, runtime)
                if "VM_PARALLEL_BEGIN" in transcript and "VM_PARALLEL_DONE" not in transcript:
                    stamp = time.monotonic_ns()
                    runtime = vcpu_runtime(proc.pid)
                    if vm_previous is not None and stamp - vm_previous[0] >= 100_000_000:
                        elapsed = stamp - vm_previous[0]
                        deltas = {tid: value - vm_previous[1].get(tid, value) for tid, value in runtime.items()}
                        ratio = sum(deltas.values()) / elapsed
                        if len([d for d in deltas.values() if d > 0]) >= 2:
                            vm_overlap = max(vm_overlap, ratio)
                            vm_samples.append({"wall_ns": elapsed, "runtime_ns": deltas, "ratio": ratio})
                        vm_previous = (stamp, runtime)
                    elif vm_previous is None:
                        vm_previous = (stamp, runtime)
                time.sleep(0.02)
            returncode = proc.wait()
    transcript = log.read_text(errors="replace")
    record = {"command": args, "cpus": cpus, "ram_mib": ram, "returncode": returncode,
              "elapsed_seconds": time.monotonic() - started, "overlap_ratio": max_overlap,
              "overlap_samples": overlap_samples, "vm_overlap_ratio": vm_overlap,
              "vm_overlap_samples": vm_samples, "status": "failed"}
    try:
        if timed_out:
            raise ValueError("infrastructure timeout (distinct from guest assertion)")
        if returncode != 33:
            raise ValueError(f"unexpected QEMU exit {returncode}")
        record["guest"] = validate_guest(transcript, cpus, ram)
        if cpus > 1 and max_overlap <= 1.05:
            raise ValueError("parallel guest progress passed; concurrent host vCPU execution UNVERIFIED")
        validate_vm_guest(transcript, cpus)
        validate_demand_guest(transcript, cpus)
        validate_threads_guest(transcript, cpus)
        validate_semaphores_guest(transcript)
        validate_ipc_guest(transcript)
        validate_shared_sync_guest(transcript, cpus)
        validate_attachments_guest(transcript)
        validate_device_guest(transcript)
        validate_executable_guest(transcript)
        validate_heap_guest(transcript)
        validate_ipc_storage_guest(transcript)
        validate_vfs_guest(transcript)
        validate_filesystem_guest(transcript)
        validate_commit_guest(transcript, cpus)
        if ram == 128 and "VM_TEST zero-free-retire PASS" not in transcript:
            raise ValueError("missing M3 zero-free-frame retirement evidence")
        if cpus > 1 and vm_overlap <= 1.05:
            raise ValueError("concurrent VM host execution UNVERIFIED")
        record["status"] = "passed"
    except ValueError as error:
        record["error"] = str(error)
    (directory / f"cpu{cpus}-ram{ram}.json").write_text(json.dumps(record, indent=2) + "\n")
    print(f"{cpus} CPU / {ram} MiB: {record['status']} (host vCPU overlap {max_overlap:.3f})", flush=True)
    if record["status"] != "passed":
        raise SystemExit(record["error"] + f"; see {log}")
    return record

def main():
    os.chdir(ROOT)
    parser = argparse.ArgumentParser()
    parser.add_argument("action", choices=["build", "run", "qualify", "payloads", "replace-system", "mlibc"])
    parser.add_argument("--cpus", type=int, choices=range(1, 257), default=4)
    parser.add_argument("--ram", type=memory_size)
    parser.add_argument("--debug", action="store_true")
    parser.add_argument("--graphics", action="store_true", help="run the two-head virtio graphics profile")
    parser.add_argument("--display", choices=["auto", "gtk", "sdl"], default="auto",
                        help="interactive QEMU frontend (run only)")
    parser.add_argument("--ext4-image", type=Path, help="attach a read-only ext4 disk at 00:07.0 (run only)")
    media = parser.add_mutually_exclusive_group()
    media.add_argument("--system", action="store_true", help="select the production GPT image (default)")
    media.add_argument("--fixture", action="store_true", help="build or run the disposable qualification GPT image")
    parser.add_argument("--split-data", type=Path,
                        help="build or attach the configured separate GPT data disk with --system")
    parser.add_argument("--host-share-socket", type=Path,
                        help="connect to an explicitly configured virtiofsd socket (run --system only)")
    profile = parser.add_mutually_exclusive_group()
    profile.add_argument("--firmware-desktop", action="store_true",
                         help="use the firmware framebuffer for the desktop (build only)")
    profile.add_argument("--trackpad-diagnostics", action="store_true",
                         help="keep ELAN probe diagnostics visible in text mode (build only)")
    parser.add_argument("--qualification", action="store_true")
    parser.add_argument("--single", action="store_true", help="qualify only --cpus/--ram")
    parser.add_argument("--system-image", type=Path, help="alternate production disk image")
    parser.add_argument("--replacement", type=Path, help="boot image for replace-system")
    args = parser.parse_args()
    if args.action == "replace-system":
        if args.system_image is None or args.replacement is None:
            parser.error("replace-system requires --system-image and --replacement")
        replace_system(args.system_image, args.replacement)
        return
    if args.replacement is not None:
        parser.error("--replacement requires replace-system")
    if args.fixture and args.action not in {"build", "run"}:
        parser.error("--fixture requires build or run")
    args.system = args.action in {"build", "run"} and not args.fixture
    if args.system_image is not None and (not args.system or args.action not in {"build", "run"}):
        parser.error("--system-image requires build or run --system")
    if args.system and args.ext4_image is not None:
        parser.error("--ext4-image requires the fixture profile")
    if args.split_data is not None:
        if not args.system or args.action not in {"build", "run"}:
            parser.error("--split-data requires build or run --system")
        if args.action == "build":
            if args.split_data.exists():
                parser.error("--split-data build destination must be new to preserve existing data")
            if args.split_data.resolve() == (args.system_image or SYSTEM_IMAGE).resolve():
                parser.error("system and data image paths must be distinct")
        if args.action == "run" and not args.split_data.is_file():
            parser.error("--split-data must be a regular GPT image")
    if args.host_share_socket is not None:
        if args.action != "run" or not args.system:
            parser.error("--host-share-socket requires run --system")
        if not args.host_share_socket.is_socket():
            parser.error(f"host share socket does not exist: {args.host_share_socket}")
        if not host_share_tag():
            parser.error("host sharing requires a nonempty GULTALL_HOST_SHARE_TAG")
    if (args.firmware_desktop or args.trackpad_diagnostics) and args.action != "build":
        parser.error("boot profile options require build")
    if args.ext4_image is not None:
        if args.action != "run":
            parser.error("--ext4-image requires run")
        if not args.ext4_image.is_file():
            parser.error(f"ext4 image must be a regular file: {args.ext4_image}")
    if args.action == "run":
        args.ram = args.ram or "4G"
    else:
        if args.ram is not None and not args.ram.isdecimal():
            parser.error("qualification --ram is specified in MiB without a suffix")
        args.ram = int(args.ram or 128)
    if args.action == "mlibc":
        with build_lock(BUILD):
            print(build_mlibc(build_jobs()))
        return
    if args.action == "payloads":
        payloads(args.qualification)
        return
    if args.action == "run":
        image = args.system_image or (SYSTEM_IMAGE if args.system else BUILD / FIXTURE_IMAGE)
        if not image.is_file():
            parser.error(f"OS image missing: build {image} first")
        env = {**os.environ, "TMPDIR": str(BUILD)}
        graphics = args.graphics or args.system
        display = interactive_display(graphics, args.display, env)
        launch = command(args.cpus, args.ram, "stdio", args.debug, display=display,
                         keyboard=True, ps2=not graphics, graphics=graphics,
                         ext4_image=args.ext4_image, system_image=image if args.system else None,
                         host_share_socket=args.host_share_socket, data_image=args.split_data)
        launch.remove("-no-reboot")
        call(launch, env=env)
        return
    build(args.action == "qualify", firmware_desktop=args.firmware_desktop,
          trackpad_diagnostics=args.trackpad_diagnostics, system=args.system,
          system_output=args.system_image, split_data=args.split_data)
    if args.action == "qualify":
        cases = [(args.cpus, args.ram)] if args.single else [(c, r) for c in [1, 2, 4] for r in [128, 512, 2048]]
        source = {"source_commit": subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip(),
                  "source_tree": subprocess.check_output(["git", "rev-parse", "HEAD^{tree}"], text=True).strip(),
                  "source_dirty": bool(subprocess.check_output(["git", "status", "--porcelain"], text=True))}
        records = [qualify_case(c, r) for c, r in cases]
        manifest = {**source, "results": records, "qemu": subprocess.check_output(["qemu-system-x86_64", "--version"], text=True),
                    "rust": subprocess.check_output(["rustc", "--version"], text=True),
                    "host_affinity": sorted(os.sched_getaffinity(0)),
                    "host_tools": host_tool_versions(),
                    "python": subprocess.check_output(["python3", "--version"], text=True),
                    "sha256": {str(p.relative_to(ROOT)) if p.is_relative_to(ROOT) else str(p): hashlib.sha256(p.read_bytes()).hexdigest()
                               for p in [FIRMWARE, BUILD / FIXTURE_IMAGE, ROOT / "target/x86_64-unknown-none/release/gultall"]}}
        (BUILD / "qualification/manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")

if __name__ == "__main__":
    main()
