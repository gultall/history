#!/usr/bin/env python3
"""Cross-build the pinned Clang development tools for the system image."""

import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile

import gultall
from build_cache import build_lock


RELEASE = "22.1.0"
ARCHIVE_SHA256 = "25d2e2adc4356d758405dd885fcfd6447bce82a90eb78b6b87ce0934bd077173"
SOURCE_NAME = f"llvm-project-{RELEASE}.src"
CONFIG = gultall.ROOT / "config/toolchains/llvm"
TRIPLE = "x86_64-unknown-gultall"
PROGRAMS = ("clang", "ld.lld", "llvm-ar")


BUILTINS_OPTIONS = [
    "-DCMAKE_BUILD_TYPE=Release", "-DCOMPILER_RT_DEFAULT_TARGET_ONLY=ON",
    "-DCOMPILER_RT_INCLUDE_TESTS=OFF", "-DCOMPILER_RT_BUILD_CRT=OFF",
]
RUNTIMES_OPTIONS = [
    "-DCMAKE_BUILD_TYPE=Release", "-DLLVM_ENABLE_RUNTIMES=libunwind;libcxxabi;libcxx",
    "-DLLVM_INCLUDE_TESTS=OFF", "-DLIBCXX_ENABLE_SHARED=OFF",
    "-DLIBCXXABI_ENABLE_SHARED=OFF", "-DLIBUNWIND_ENABLE_SHARED=OFF",
    "-DLIBCXX_HAS_PTHREAD_API=ON",
    "-DLIBCXX_ENABLE_STATIC_ABI_LIBRARY=ON",
]
TOOLS_OPTIONS = [
    "-DCMAKE_BUILD_TYPE=MinSizeRel", "-DLLVM_ENABLE_PROJECTS=clang;lld",
    "-DLLVM_TARGETS_TO_BUILD=X86", f"-DLLVM_HOST_TRIPLE={TRIPLE}",
    f"-DLLVM_DEFAULT_TARGET_TRIPLE={TRIPLE}",
    "-DGULTALL_LLVM_RUNTIMES={runtimes}", "-DGULTALL_LLVM_BUILTINS={builtins_archive}",
    "-DLLVM_ENABLE_LIBCXX=ON", "-DLLVM_ENABLE_THREADS=OFF", "-DLLVM_APPEND_VC_REV=OFF",
    "-DLLVM_INCLUDE_TESTS=OFF", "-DLLVM_INCLUDE_EXAMPLES=OFF",
    "-DLLVM_INCLUDE_BENCHMARKS=OFF", "-DLLVM_ENABLE_ZLIB=OFF", "-DLLVM_ENABLE_ZSTD=OFF",
    "-DLLVM_ENABLE_LIBXML2=OFF", "-DLLVM_ENABLE_LIBEDIT=OFF", "-DLLVM_ENABLE_LIBPFM=OFF",
    "-DCMAKE_DISABLE_FIND_PACKAGE_Backtrace=ON", "-DCLANG_ENABLE_ARCMT=OFF",
    "-DCLANG_ENABLE_STATIC_ANALYZER=OFF", "-DLLVM_PARALLEL_LINK_JOBS=1",
]


def command(args, **options):
    subprocess.run(args, check=True, **options)


def unpack(archive, work, patches):
    source = work / SOURCE_NAME
    if source.is_dir():
        return source
    # Configure only from a complete, patched tree. An interrupted extraction
    # cannot leave the source at its cache location.
    with tempfile.TemporaryDirectory(dir=work) as temporary:
        temporary = Path(temporary)
        with tarfile.open(archive) as bundle:
            bundle.extractall(temporary, filter="data")
        staged = temporary / SOURCE_NAME
        for patch in patches:
            with patch.open("rb") as stream:
                command(["patch", "--batch", "-p1"], cwd=staged, stdin=stream)
        staged.rename(source)
    return source


def configure(source, output, sysroot, options):
    command(["cmake", "-S", source, "-B", output, "-G", "Ninja",
             f"-DCMAKE_TOOLCHAIN_FILE={CONFIG / 'cross.cmake'}",
             f"-DGULTALL_MLIBC_SYSROOT={sysroot}", "-DCMAKE_SKIP_RPATH=ON", *options])


def build_stage(archive, work, sysroot, jobs, patches, stage):
    source = unpack(archive, work, patches)
    builtins = work / "builtins"
    runtimes = work / "runtimes"
    tools = work / "tools"
    configure(source / "compiler-rt", builtins, sysroot, BUILTINS_OPTIONS)
    command(["cmake", "--build", builtins, "-j", str(jobs),
             "--target", "clang_rt.builtins-x86_64"])
    (builtins_archive,) = builtins.rglob("libclang_rt.builtins-x86_64.a")

    configure(source / "runtimes", runtimes, sysroot, RUNTIMES_OPTIONS)
    command(["cmake", "--build", runtimes, "-j", str(jobs)])

    configure(source / "llvm", tools, sysroot, [
        option.format(runtimes=runtimes, builtins_archive=builtins_archive) for option in TOOLS_OPTIONS
    ])
    command(["cmake", "--build", tools, "-j", str(jobs),
             "--target", "clang", "lld", "llvm-ar", "clang-resource-headers"])

    install_stage(source, tools, runtimes, builtins_archive, sysroot, stage)


def verify_elf(path, *, executable):
    info = subprocess.check_output(["llvm-readelf", "-l", "-d", "-r", "-W", path], text=True)
    interpreter = "Requesting program interpreter: /lib/ld.so" in info
    if interpreter != executable or any(
            f"({tag})" in info for tag in ("RPATH", "RUNPATH", "TEXTREL", "RELR")):
        raise ValueError(f"{path} has dynamic metadata outside the Gultall toolchain ABI")
    supported = {
        "R_X86_64_NONE", "R_X86_64_64", "R_X86_64_RELATIVE", "R_X86_64_GLOB_DAT",
        "R_X86_64_JUMP_SLOT", "R_X86_64_DTPMOD64", "R_X86_64_DTPOFF64",
    }
    if executable:
        supported.add("R_X86_64_TPOFF64")
    invalid = {
        token for line in info.splitlines() for token in line.split()
        if token.startswith("R_X86_64_") and token not in supported
    }
    if invalid:
        raise ValueError(f"{path} contains unsupported relocations {', '.join(sorted(invalid))}")


def install_stage(source, tools, runtimes, builtins_archive, sysroot, stage):
    with tempfile.TemporaryDirectory(dir=stage.parent) as temporary:
        root = Path(temporary) / "root"
        for name in PROGRAMS:
            destination = root / "bin" / name
            destination.parent.mkdir(exist_ok=True, parents=True)
            command(["llvm-strip", "--strip-debug", "-o", destination, tools / "bin" / name])
            verify_elf(destination, executable=True)

        include = root / "usr/include"
        shutil.copytree(sysroot / "include", include, ignore=shutil.ignore_patterns("c++"))
        shutil.copytree(runtimes / "include/c++/v1", include / "c++/v1")

        # Clang's driver and resource query use the installation-relative
        # location and resource major version even when launched as clang++.
        resource = root / f"lib/clang/{RELEASE.split('.')[0]}"
        shutil.copytree(tools / f"lib/clang/{RELEASE.split('.')[0]}/include", resource / "include")
        builtins_file = resource / "lib" / "gultall" / builtins_archive.name
        builtins_file.parent.mkdir(parents=True)
        shutil.copyfile(builtins_archive, builtins_file)

        libs = root / "usr/lib"
        libs.mkdir()
        for name in ("Scrt1.o", "crtbeginS.o", "crtendS.o", "libm.so", "libpthread.so", "libdl.so", "librt.so"):
            shutil.copyfile(sysroot / "lib" / name, libs / name)
        # The same C++ runtime owns the ABI and unwind state of executables
        # and their plug-ins.
        command(["ld.lld", "-shared", "--eh-frame-hdr", "-z", "relro", "-z", "now", "-z", "noexecstack",
                 "--soname", "libc++.so", "--no-undefined", "-L", sysroot / "lib",
                 "-o", libs / "libc++.so",
                 sysroot / "lib/crtbeginS.o", "--whole-archive",
                 runtimes / "lib/libc++.a", runtimes / "lib/libunwind.a",
                 "--no-whole-archive", builtins_archive, sysroot / "lib/libc.so",
                 sysroot / "lib/crtendS.o"])
        verify_elf(libs / "libc++.so", executable=False)
        licenses = root / "usr/share/licenses/llvm"
        licenses.mkdir(parents=True)
        for project in ("llvm", "clang", "lld", "libcxx", "libcxxabi", "libunwind", "compiler-rt"):
            shutil.copyfile(source / project / "LICENSE.TXT", licenses / f"{project}.txt")
        root.rename(stage)


def recipe_key():
    # Bump the layout version for changes to install_stage's output contract.
    recipe = dict(layout=1, release=RELEASE, archive=ARCHIVE_SHA256, triple=TRIPLE,
                  programs=PROGRAMS, builtins=BUILTINS_OPTIONS, runtimes=RUNTIMES_OPTIONS,
                  tools=TOOLS_OPTIONS)
    return hashlib.sha256(json.dumps(recipe, sort_keys=True).encode()).hexdigest()


def cache_key(sysroot, patches):
    digest = hashlib.sha256(recipe_key().encode())
    for tool in ("clang", "clang++", "ld.lld", "llvm-ar", "llvm-ranlib", "llvm-strip"):
        digest.update(subprocess.check_output([tool, "--version"]))
    for root, paths in ((CONFIG, [*sorted(CONFIG.rglob("*.cmake")), *patches]),
                        (sysroot, sorted(sysroot.rglob("*")))):
        for path in paths:
            if path.is_dir() and not path.is_symlink():
                continue
            digest.update(os.fsencode(path.relative_to(root)) + b"\0")
            if path.is_symlink():
                digest.update(b"link:" + os.fsencode(os.readlink(path)) + b"\0")
            else:
                digest.update(b"file:" + hashlib.sha256(path.read_bytes()).digest())
    return digest.hexdigest()


def llvm_stage(sysroot, jobs, archive_provider, *, require_dwarf=False):
    """Reuse a complete SDK or bootstrap it from the verified release."""
    patches = sorted(CONFIG.glob("*.patch"))
    work = gultall.BUILD / "native-llvm" / cache_key(sysroot, patches)
    work.mkdir(parents=True, exist_ok=True)
    stage = work / "stage"
    with build_lock(work):
        if not stage.is_dir() or (require_dwarf and not (work / "tools/lib/libLLVMDebugInfoDWARF.a").exists()):
            print(f"Building LLVM {RELEASE} with {jobs} jobs", flush=True)
            archive = archive_provider(
                f"https://github.com/llvm/llvm-project/releases/download/llvmorg-{RELEASE}/{SOURCE_NAME}.tar.xz",
                ARCHIVE_SHA256)
            if stage.is_dir():
                # Restore missing link-time archives without replacing the installed SDK.
                with tempfile.TemporaryDirectory(dir=work) as scratch:
                    build_stage(archive, work, sysroot, jobs, patches, Path(scratch) / "stage")
            else:
                build_stage(archive, work, sysroot, jobs, patches, stage)
    return stage
