"""Build the Oniguruma UTF-8 subset for Editor and its host tests."""

import hashlib
from pathlib import Path
import subprocess
import sys
import tarfile

from build_cache import extract_changed, write_changed

ROOT = Path(__file__).resolve().parents[1]
PORT = ROOT / "payloads/lib/oniguruma"
SOURCE = "oniguruma-6.9.10"
ARCHIVE = ROOT / "vendor/oniguruma" / f"{SOURCE}.tar.gz"
REGION_PATCH = ARCHIVE.with_name("region-allocation.patch")
SHA256 = "ad92309d0d13eebc27f6592e875f3efbfa3dda2bf6da5952e00f0a2120c921a8"
MODULES = ("regcomp", "regenc", "regerror", "regext", "regparse",
           "regsyntax", "regtrav", "st", "ascii", "utf8", "unicode",
           "unicode_unfold_key", "unicode_fold1_key", "unicode_fold2_key",
           "unicode_fold3_key")


def build(output, compile_object, flags, include=None):
    if hashlib.sha256(ARCHIVE.read_bytes()).hexdigest() != SHA256:
        raise ValueError("vendored Oniguruma checksum mismatch")
    with tarfile.open(ARCHIVE) as package:
        extract_changed(package, output)
    source = output / SOURCE / "src"
    # Keep the extracted source pristine and preserve the patched file's mtime
    # when its contents are unchanged so the native build can reuse its object.
    regexec = source / "editor-regexec.c"
    patched = subprocess.check_output([
        "patch", "--silent", "--batch", "--forward", "--fuzz=0", "-o", "-",
        source / "regexec.c", REGION_PATCH,
    ])
    write_changed(regexec, patched)
    flags = [*flags, "-I", PORT, "-I", source, "-ffunction-sections", "-fdata-sections"]
    files = [*(source / f"{name}.c" for name in MODULES), regexec, PORT / "regex.c"]
    if include is not None:
        flags += ["-flto=thin", "-isystem", include, "-Wno-unused-parameter", "-Wno-sign-compare", "-Wno-missing-field-initializers",
                  *(f"-D{name}=gultall_onig_{name}"
                    for name in ("malloc", "calloc", "realloc", "free", "strcmp", "strlen"))]
        files.append(PORT / "heap.c")
    objects = []
    for file in files:
        obj = output / f"editor_onig_{file.stem}.o"
        compile_object([*flags, file, "-o", obj])
        objects.append(obj)
    return objects


if __name__ == "__main__":
    output = Path(sys.argv[1])
    objects = build(output, lambda cmd: subprocess.run(cmd, check=True),
                    ["clang", "-c", "-fPIC", "-O2"])
    library = output / "libeditor_oniguruma.a"
    library.unlink(missing_ok=True)
    subprocess.run(["ar", "rcs", library, *objects], check=True)
