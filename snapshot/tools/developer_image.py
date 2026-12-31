#!/usr/bin/env python3
"""Build the hosted development utilities and combine them with the LLVM SDK."""

import hashlib
import json
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import tarfile
import tempfile
import urllib.request
import zipfile

import quickjs_port
import micropython_port
import native_toolchain
import gultall
from build_cache import build_lock
from native_toolchain import command, verify_elf


CONFIG = gultall.ROOT / "config/toolchains/developer"
SOURCES = CONFIG / "sources.json"


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def get_archive(cache, url, expected):
    archive = cache / url.rsplit("/", 1)[1]
    if not archive.is_file():
        with tempfile.TemporaryDirectory(dir=cache) as directory:
            download = Path(directory) / archive.name
            with urllib.request.urlopen(url, timeout=60) as response, download.open("wb") as output:
                shutil.copyfileobj(response, output)
            if digest(download) != expected:
                raise ValueError(f"checksum mismatch for {archive.name}")
            download.rename(archive)
    if digest(archive) != expected:
        raise ValueError(f"checksum mismatch for {archive}")
    return archive


def extract(work, archive, source_name, patches):
    source = work / source_name
    if source.is_dir():
        return source
    with tempfile.TemporaryDirectory(dir=work) as directory:
        directory = Path(directory)
        if archive.suffix == ".zip":
            with zipfile.ZipFile(archive) as bundle:
                for name in ("tool/lemon.c", "tool/lempar.c", "LICENSE.md"):
                    bundle.extract(f"{source_name}/{name}", directory)
        else:
            with tarfile.open(archive) as bundle:
                bundle.extractall(directory, filter="data")
        extracted = directory / source_name
        for patch in patches:
            with patch.open("rb") as stream:
                command(["patch", "--batch", "--forward", "-p1"], cwd=extracted, stdin=stream)
        extracted.rename(source)
    return source


def cross_compilers(work, sysroot, llvm):
    builtins, = llvm.glob("lib/clang/*/lib/gultall/libclang_rt.builtins-x86_64.a")
    libs = sysroot / "lib"
    common = ["--target=x86_64-none-elf", f"--sysroot={sysroot}",
              "-isystem", str(sysroot / "include"), "-D__gultall__", "-D_GNU_SOURCE",
              "-mno-red-zone", "-fpie", "-fno-direct-access-external-data"]
    for name in ("clang", "clang++"):
        compile_args = common.copy()
        runtime = []
        if name == "clang++":
            compile_args = ["-nostdinc++", "-isystem", str(llvm / "usr/include/c++/v1"), *common]
            runtime.append(str(llvm / "usr/lib/libc++.so"))
        linker = ["-nostdlib", "-fuse-ld=lld", "-Wl,-pie,-Bdynamic,-z,relro,-z,now,-z,noexecstack,"
                  "-z,nocopyreloc,--eh-frame-hdr,--dynamic-linker=/lib/ld.so",
                  f"-L{libs}", str(libs / "Scrt1.o"), str(libs / "crtbeginS.o")]
        libraries = [*runtime, str(libs / "libc.so"), str(builtins), str(libs / "crtendS.o")]
        driver = shlex.join([name, *compile_args])
        wrapper = work / name
        wrapper.write_text("#!/bin/sh\n"
                           "for arg do\n"
                           "  case \"$arg\" in\n"
                           "    -c|-S|-E|-M|-MM|-fsyntax-only|--version|-dumpmachine|-print-*)\n"
                           f"      exec {driver} \"$@\" ;;\n"
                           "  esac\n"
                           "done\n"
                           f"exec {driver} {shlex.join(linker)} \"$@\" {shlex.join(libraries)}\n")
        wrapper.chmod(0o755)
    return work / "clang", work / "clang++"


def configure_make(source, output, cc, cxx, jobs, directories, options):
    output.mkdir(exist_ok=True)
    env = os.environ | {"CC": str(cc), "CXX": str(cxx), "AR": "llvm-ar",
                         "RANLIB": "llvm-ranlib", "CFLAGS": "-O2", "CXXFLAGS": "-O2"}
    command([source / "configure", "--host=x86_64-unknown-none",
             "--prefix=/usr", *options], cwd=output, env=env)
    for directory in directories:
        command(["make", "-C", output / directory, "-j", str(jobs), "all"])


def install_binary(source, stage, name):
    output = stage / "bin" / name
    command(["llvm-strip", "--strip-debug", "-o", output, source])
    output.chmod(0o755)
    verify_elf(output, executable=True)


def add_samurai(source, work, cc, stage):
    target = work / "samu"
    inputs = sorted(source.glob("*.c"))
    command([cc, "-O2", "-std=c99", *inputs, "-o", target])
    install_binary(target, stage, "samu")

    installed = stage / "usr/share/samurai"
    installed.mkdir()
    for file in [*inputs, *sorted(source.glob("*.h"))]:
        shutil.copyfile(file, installed / file.name)
    path = "/usr/share/samurai"
    dependencies = " ".join(f"{path}/{source.name}" for source in inputs)
    headers = " ".join(f"{path}/{header.name}" for header in sorted(source.glob("*.h")))
    (installed / "rebuild.ninja").write_text(
        "rule build_samu\n"
        "  command = clang -D_GNU_SOURCE -std=c99 -O2 $in -o $out\n"
        f"build samu-rebuilt: build_samu {dependencies} | {headers}\n")


def add_lua(source, cc, stage, jobs, console, lines):
    # Select POSIX I/O and native extension loading without readline.
    command(["make", "-C", source / "src", "-j", str(jobs), "generic",
             f"CC={cc}", "AR=llvm-ar rcu", "RANLIB=llvm-ranlib",
             "MYCFLAGS=-DLUA_USE_POSIX -DLUA_USE_DLOPEN", "MYLDFLAGS=-Wl,--export-dynamic",
             f"MYLIBS={console} {lines}"])
    for name in ("lua", "luac"):
        install_binary(source / "src" / name, stage, name)
    shutil.copyfile(source / "src/liblua.a", stage / "usr/lib/liblua.a")
    include = stage / "usr/include/lua"
    include.mkdir()
    for name in ("lua.h", "luaconf.h", "lauxlib.h", "lualib.h", "lua.hpp"):
        shutil.copyfile(source / "src" / name, include / name)


def add_byacc(source, work, cc, stage):
    inputs = ("closure", "error", "graph", "lalr", "lr0", "main", "mkpar", "mstring",
              "output", "reader", "yaccpar", "symtab", "verbose", "warshall")
    target = work / "byacc"
    version = (source / "VERSION").read_text().strip()
    command([cc, "-O2", "-DHAVE_GETOPT=1", "-DHAVE_MKSTEMP=1", f"-DYYPATCH={version}",
             *(source / (name + ".c") for name in inputs), "-o", target])
    install_binary(target, stage, "byacc")
    os.link(stage / "bin/byacc", stage / "bin/yacc")


def add_lemon(source, work, cc, stage):
    target = work / "lemon"
    command([cc, "-O2", source / "tool/lemon.c", "-o", target])
    install_binary(target, stage, "lemon")
    shutil.copyfile(source / "tool/lempar.c", stage / "bin/lempar.c")


def add_re2c(source, work, cc, cxx, stage, jobs):
    output = work / "re2c-build"
    command(["cmake", "-S", source, "-B", output, "-G", "Ninja",
             "-DCMAKE_SYSTEM_NAME=Generic", "-DCMAKE_BUILD_TYPE=Release",
             f"-DCMAKE_C_COMPILER={cc}", f"-DCMAKE_CXX_COMPILER={cxx}",
             "-DCMAKE_SKIP_RPATH=ON", "-DRE2C_BUILD_TESTS=OFF"])
    command(["cmake", "--build", output, "-j", str(jobs), "--target", "re2c"])
    install_binary(output / "re2c", stage, "re2c")


def add_flex(sources, work, cc, cxx, stage, jobs):
    m4 = work / "m4-build"
    configure_make(sources["m4"], m4, cc, cxx, jobs, ("lib", "src"),
                   ("--disable-nls", "--disable-dependency-tracking",
                    "--disable-rpath", "--without-libsigsegv"))
    install_binary(m4 / "src/m4", stage, "m4")

    flex = work / "flex-build"
    configure_make(sources["flex"], flex, cc, cxx, jobs, (".",),
                   ("--disable-nls", "--disable-bootstrap", "--disable-shared", "--enable-static"))
    install_binary(flex / "src/flex", stage, "flex")
    shutil.copyfile(flex / "src/.libs/libfl.a", stage / "usr/lib/libfl.a")
    shutil.copyfile(flex / "src/FlexLexer.h", stage / "usr/include/FlexLexer.h")


def build_tools(sysroot, jobs):
    """Build the standard system tools under the caller's image build lock."""
    sources_dir = gultall.BUILD / "developer-sources"
    sources_dir.mkdir(parents=True, exist_ok=True)
    llvm = native_toolchain.llvm_stage(
        sysroot, jobs, lambda url, expected: get_archive(sources_dir, url, expected))
    # Link the native seat adapter only into the command-line front ends.
    # PayloadBuild tracks its transitive headers. The SDK library stays generic.
    console = gultall.BUILD / "developer_console_input.o"
    lines = gultall.BUILD / "developer_line_input.o"
    gultall.payload_tool(gultall.PIC_C_FLAGS + [
        "payloads/commands/hosted/console_input.c", "-o", console])
    gultall.payload_tool(gultall.PIC_C_FLAGS + [
        "-D_GNU_SOURCE", "-I", sysroot / "include",
        "payloads/commands/hosted/line_input.c", "-o", lines])
    lock = hashlib.sha256(str(llvm).encode())
    for path in (Path(__file__), SOURCES, console, lines, *quickjs_port.INPUTS,
                 *micropython_port.INPUTS, *sorted(CONFIG.glob("*.patch"))):
        lock.update(path.read_bytes())
    work = gultall.BUILD / "developer-tools" / lock.hexdigest()
    work.mkdir(parents=True, exist_ok=True)
    with build_lock(work):
        stage = work / "stage"
        if not stage.is_dir():
            recipes = json.loads(SOURCES.read_text())
            sources = {}
            with build_lock(sources_dir):
                for name, (url, sha256, directory) in recipes.items():
                    archive = get_archive(sources_dir, url, sha256)
                    patches = sorted(CONFIG.glob(f"{name}-*.patch"))
                    sources[name] = extract(work, archive, directory, patches)
            cc, cxx = cross_compilers(work, sysroot, llvm)
            with tempfile.TemporaryDirectory(dir=work) as directory:
                root = Path(directory) / "stage"
                shutil.copytree(llvm, root, copy_function=os.link)
                add_samurai(sources["samurai"], work, cc, root)
                add_lua(sources["lua"], cc, root, jobs, console, lines)
                quickjs_port.build(sources["quickjs"], work, cc, root, console, lines, install_binary)
                micropython_port.build(sources["micropython"], work, cc, root, console, lines, install_binary, jobs)
                add_byacc(sources["byacc"], work, cc, root)
                add_lemon(sources["lemon"], work, cc, root)
                add_re2c(sources["re2c"], work, cc, cxx, root, jobs)
                add_flex(sources, work, cc, cxx, root, jobs)
                licenses = root / "usr/share/licenses/developer"
                licenses.mkdir()
                for name, filename in (("quickjs", "LICENSE"), ("micropython", "LICENSE"),
                                       ("samurai", "LICENSE"), ("lua", "doc/readme.html"),
                                       ("byacc", "LICENSE"), ("lemon", "LICENSE.md"),
                                       ("re2c", "LICENSE"), ("flex", "COPYING"), ("m4", "COPYING")):
                    shutil.copyfile(sources[name] / filename, licenses / (name + Path(filename).suffix))
                root.rename(stage)
    return stage
