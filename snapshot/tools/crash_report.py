"""Link the guest post-mortem reader against the pinned LLVM build."""
from pathlib import Path
import hashlib
import tempfile

import developer_image
import native_toolchain
import gultall
from build_cache import build_lock


def build(sysroot, jobs):
    sources = gultall.BUILD / "developer-sources"
    llvm = native_toolchain.llvm_stage(
        sysroot, jobs, lambda url, expected: developer_image.get_archive(sources, url, expected),
        require_dwarf=True)
    report = gultall.ROOT / "payloads/commands/hosted/crash_report.cpp"
    notice = report.with_name("crash_notice.c")
    ui = gultall.BUILD / f"{gultall.UI_SONAME}.elf"
    key = hashlib.sha256(str(llvm).encode())
    for path in (Path(__file__), Path(developer_image.__file__), report, notice, notice.with_suffix(".h"), ui,
                 gultall.ROOT / "payloads/lib/ui.h", gultall.ROOT / "payloads/lib/gultall.h"):
        key.update(path.read_bytes())
    work = gultall.BUILD / "crash-report" / key.hexdigest()
    work.mkdir(parents=True, exist_ok=True)
    target = work / "crash-report"
    with build_lock(work):
        if not target.is_file():
            with tempfile.TemporaryDirectory(dir=work) as directory:
                tmp = Path(directory)
                cc, cxx = developer_image.cross_compilers(tmp, sysroot, llvm)
                native_toolchain.command([cc, "-Os", "-c", notice, "-o", tmp / "notice.o"])
                native_toolchain.command([
                    cxx, "-std=c++17", "-Os", "-DNDEBUG", "-fno-rtti", "-fno-exceptions",
                    "-I", llvm.parent / "tools/include",
                    "-I", llvm.parent / native_toolchain.SOURCE_NAME / "llvm/include",
                    report, tmp / "notice.o", ui, "-Wl,--gc-sections",
                    *sorted((llvm.parent / "tools/lib").glob("libLLVM*.a")),
                    "-o", tmp / "report"])
                (tmp / "bin").mkdir()
                developer_image.install_binary(tmp / "report", tmp, "crash-report")
                (tmp / "bin/crash-report").rename(target)
    return target
